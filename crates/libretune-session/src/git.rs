//! Git version control of the open project's folder.

use std::path::PathBuf;

use libretune_core::project::{
    format_commit_message, BranchInfo, CommitDiff, CommitInfo, Project, VersionControl,
};
use serde::Serialize;

use crate::{Session, SessionError, SessionResult};

/// One commit in the project's history.
#[derive(Debug, Clone, Serialize)]
pub struct CommitInfoResponse {
    pub sha_short: String,
    pub sha: String,
    pub message: String,
    pub annotation: Option<String>,
    pub author: String,
    pub timestamp: String,
    pub is_head: bool,
}

impl From<CommitInfo> for CommitInfoResponse {
    fn from(info: CommitInfo) -> Self {
        Self {
            sha_short: info.sha_short,
            sha: info.sha,
            message: info.message,
            annotation: info.annotation,
            author: info.author,
            timestamp: info.timestamp,
            is_head: info.is_head,
        }
    }
}

/// One branch of the project's repository.
#[derive(Debug, Clone, Serialize)]
pub struct BranchInfoResponse {
    pub name: String,
    pub is_current: bool,
    pub tip_sha: String,
}

impl From<BranchInfo> for BranchInfoResponse {
    fn from(info: BranchInfo) -> Self {
        Self {
            name: info.name,
            is_current: info.is_current,
            tip_sha: info.tip_sha,
        }
    }
}

fn open_repo(project: &Project) -> SessionResult<VersionControl> {
    VersionControl::open(&project.path)
        .map_err(|e| SessionError::failed(format!("Git repository not initialized: {}", e)))
}

/// The tune file a checkout or branch switch rewrites.
fn tune_path(project: &Project) -> PathBuf {
    project.path.join("CurrentTune.msq")
}

impl Session {
    /// Make the open project a git repository, with everything in it as the
    /// first commit.
    pub async fn git_init_project(&self) -> SessionResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        let vc = VersionControl::init(&project.path)
            .map_err(|e| SessionError::failed(format!("Failed to initialize git: {}", e)))?;
        vc.commit("Initial project commit")
            .map_err(|e| SessionError::failed(format!("Failed to create initial commit: {}", e)))?;
        Ok(true)
    }

    pub async fn git_has_repo(&self) -> SessionResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;
        Ok(VersionControl::is_git_repo(&project.path))
    }

    /// Commit the project folder. Without a `message`, the settings' commit
    /// message format is used, with `{date}` and `{time}` filled in.
    pub async fn git_commit(
        &self,
        message: Option<String>,
        annotation: Option<String>,
    ) -> SessionResult<String> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;
        let vc = open_repo(project)?;

        let commit_message = message.unwrap_or_else(|| {
            let format = self.load_settings().commit_message_format;
            let now = chrono::Local::now();
            format
                .replace("{date}", &now.format("%Y-%m-%d").to_string())
                .replace("{time}", &now.format("%H:%M:%S").to_string())
        });
        let commit_message = format_commit_message(&commit_message, annotation.as_deref());

        vc.commit(&commit_message)
            .map_err(|e| SessionError::failed(format!("Failed to commit: {}", e)))
    }

    /// Commit the project's current on-disk state with `message`, for the AI
    /// assistant's apply path after it saves the tune. Fails with
    /// [`SessionError::NoGitRepository`] when the project has none: the
    /// caller then skips the commit, and never creates a repository.
    pub async fn commit_project_state(&self, message: &str) -> SessionResult<String> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Err(SessionError::NoGitRepository);
        }
        open_repo(project)?
            .commit(message)
            .map_err(|e| SessionError::failed(format!("Failed to commit: {}", e)))
    }

    pub async fn git_history(
        &self,
        max_count: Option<usize>,
    ) -> SessionResult<Vec<CommitInfoResponse>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        let history = open_repo(project)?
            .get_history(max_count.unwrap_or(50))
            .map_err(|e| SessionError::failed(format!("Failed to get history: {}", e)))?;
        Ok(history.into_iter().map(CommitInfoResponse::from).collect())
    }

    pub async fn git_diff(&self, from_sha: &str, to_sha: &str) -> SessionResult<CommitDiff> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        open_repo(project)?
            .diff_commits(from_sha, to_sha)
            .map_err(|e| SessionError::failed(format!("Failed to diff commits: {}", e)))
    }

    /// Check out commit `sha` in the project folder, and return the tune file
    /// it rewrote. The caller must reload that tune: until it does, the app
    /// keeps serving, and would re-save, the tune from before the checkout.
    pub async fn git_checkout(&self, sha: &str) -> SessionResult<PathBuf> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        open_repo(project)?
            .checkout_commit(sha)
            .map_err(|e| SessionError::failed(format!("Failed to checkout: {}", e)))?;
        Ok(tune_path(project))
    }

    pub async fn git_list_branches(&self) -> SessionResult<Vec<BranchInfoResponse>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        let branches = open_repo(project)?
            .list_branches()
            .map_err(|e| SessionError::failed(format!("Failed to list branches: {}", e)))?;
        Ok(branches.into_iter().map(BranchInfoResponse::from).collect())
    }

    pub async fn git_create_branch(&self, name: &str) -> SessionResult<()> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        open_repo(project)?
            .create_branch(name)
            .map_err(|e| SessionError::failed(format!("Failed to create branch: {}", e)))
    }

    /// Switch the project folder to branch `name`, and return the tune file
    /// it rewrote. As with [`Session::git_checkout`], the caller must reload it.
    pub async fn git_switch_branch(&self, name: &str) -> SessionResult<PathBuf> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        open_repo(project)?
            .switch_branch(name)
            .map_err(|e| SessionError::failed(format!("Failed to switch branch: {}", e)))?;
        Ok(tune_path(project))
    }

    /// The current branch, or `None` when the project is not a repository.
    pub async fn git_current_branch(&self) -> SessionResult<Option<String>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Ok(None);
        }
        Ok(open_repo(project)?.get_current_branch_name())
    }

    /// Whether the project has uncommitted changes (`false` when it is not a
    /// repository).
    pub async fn git_has_changes(&self) -> SessionResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(SessionError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Ok(false);
        }
        open_repo(project)?
            .has_changes()
            .map_err(|e| SessionError::failed(format!("Failed to check changes: {}", e)))
    }
}

/// Checking out a commit or branch rewrites the project's tune file on disk.
impl Session {
    /// Check out `sha` and reload the tune it restored. Without the reload the
    /// cache, `current_tune` and the UI kept serving the previous tune, and
    /// the next save wrote it back over the restored file. The restored tune
    /// is not what the ECU runs until it is written or burned, so it is
    /// marked modified.
    pub async fn git_checkout_and_reload(&self, sha: &str) -> SessionResult<()> {
        let tune_path = self.git_checkout(sha).await?;
        self.reload_restored_tune(tune_path).await
    }

    /// Switch branch and reload the tune it restored, as
    /// [`Session::git_checkout_and_reload`] does.
    pub async fn git_switch_branch_and_reload(&self, name: &str) -> SessionResult<()> {
        let tune_path = self.git_switch_branch(name).await?;
        self.reload_restored_tune(tune_path).await
    }

    async fn reload_restored_tune(&self, tune_path: PathBuf) -> SessionResult<()> {
        self.load_tune(tune_path.to_string_lossy().into_owned())
            .await?;
        *self.tune_modified.lock().await = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session with a fresh project open in `dir`.
    fn session_with_project(dir: &std::path::Path) -> Session {
        let ini = dir.join("test.ini");
        std::fs::write(&ini, "[MegaTune]\nsignature = \"test\"\n").unwrap();
        let project = Project::create("Git Test", &ini, "test", Some(dir)).unwrap();
        let mut session = Session::for_test();
        *session.current_project.get_mut() = Some(project);
        session
    }

    #[tokio::test]
    async fn without_a_project_the_commands_say_so() {
        let session = Session::for_test();
        let err = session.git_has_repo().await.unwrap_err();
        assert_eq!(err, SessionError::NoProject);
        assert_eq!(String::from(err), "No project open");
    }

    #[tokio::test]
    async fn a_project_can_be_put_under_git_and_committed() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_with_project(dir.path());

        assert!(!session.git_has_repo().await.unwrap());
        assert_eq!(session.git_current_branch().await.unwrap(), None);
        assert_eq!(
            session.commit_project_state("x").await.unwrap_err(),
            SessionError::NoGitRepository
        );

        assert!(session.git_init_project().await.unwrap());
        assert!(session.git_has_repo().await.unwrap());
        assert!(!session.git_has_changes().await.unwrap());

        let project_dir = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        std::fs::write(project_dir.join("notes.txt"), "idle tweak").unwrap();
        assert!(session.git_has_changes().await.unwrap());

        let sha = session
            .git_commit(Some("Idle tweak".into()), None)
            .await
            .unwrap();
        let history = session.git_history(None).await.unwrap();
        assert!(
            history[0].sha.starts_with(&sha),
            "commit returns the short hash"
        );
        assert!(history[0].message.starts_with("Idle tweak"));
        assert!(!session.git_has_changes().await.unwrap());

        // A checkout hands back the tune file it rewrote, for reloading.
        let first = history.last().unwrap().sha.clone();
        let tune = session.git_checkout(&first).await.unwrap();
        assert_eq!(tune, project_dir.join("CurrentTune.msq"));
    }

    /// Without a message the settings' format is used, dated.
    #[tokio::test]
    async fn a_commit_without_a_message_uses_the_settings_format() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_with_project(dir.path());
        session.git_init_project().await.unwrap();
        session.with_settings(|s| s.commit_message_format = "Saved {date}".into());

        let project_dir = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        std::fs::write(project_dir.join("notes.txt"), "change").unwrap();
        session.git_commit(None, None).await.unwrap();

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let history = session.git_history(Some(1)).await.unwrap();
        assert!(
            history[0].message.starts_with(&format!("Saved {today}")),
            "{}",
            history[0].message
        );
    }
}
