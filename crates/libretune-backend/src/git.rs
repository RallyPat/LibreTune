//! Git version control of the open project's folder.

use std::path::PathBuf;

use libretune_core::project::{
    format_commit_message, BranchInfo, CommitDiff, CommitInfo, Project, VersionControl,
};
use serde::Serialize;

use crate::{Backend, BackendError, BackendResult};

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

fn open_repo(project: &Project) -> BackendResult<VersionControl> {
    VersionControl::open(&project.path)
        .map_err(|e| BackendError::failed(format!("Git repository not initialized: {}", e)))
}

/// The tune file a checkout or branch switch rewrites.
fn tune_path(project: &Project) -> PathBuf {
    project.path.join("CurrentTune.msq")
}

impl Backend {
    /// Make the open project a git repository, with everything in it as the
    /// first commit.
    pub async fn git_init_project(&self) -> BackendResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        let vc = VersionControl::init(&project.path)
            .map_err(|e| BackendError::failed(format!("Failed to initialize git: {}", e)))?;
        vc.commit("Initial project commit")
            .map_err(|e| BackendError::failed(format!("Failed to create initial commit: {}", e)))?;
        Ok(true)
    }

    pub async fn git_has_repo(&self) -> BackendResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;
        Ok(VersionControl::is_git_repo(&project.path))
    }

    /// Commit the project folder. Without a `message`, the settings' commit
    /// message format is used, with `{date}` and `{time}` filled in.
    pub async fn git_commit(
        &self,
        message: Option<String>,
        annotation: Option<String>,
    ) -> BackendResult<String> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;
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
            .map_err(|e| BackendError::failed(format!("Failed to commit: {}", e)))
    }

    /// Commit the project's current on-disk state with `message`, for the AI
    /// assistant's apply path after it saves the tune. Fails with
    /// [`BackendError::NoGitRepository`] when the project has none: the
    /// caller then skips the commit, and never creates a repository.
    pub async fn commit_project_state(&self, message: &str) -> BackendResult<String> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Err(BackendError::NoGitRepository);
        }
        open_repo(project)?
            .commit(message)
            .map_err(|e| BackendError::failed(format!("Failed to commit: {}", e)))
    }

    pub async fn git_history(
        &self,
        max_count: Option<usize>,
    ) -> BackendResult<Vec<CommitInfoResponse>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        let history = open_repo(project)?
            .get_history(max_count.unwrap_or(50))
            .map_err(|e| BackendError::failed(format!("Failed to get history: {}", e)))?;
        Ok(history.into_iter().map(CommitInfoResponse::from).collect())
    }

    pub async fn git_diff(&self, from_sha: &str, to_sha: &str) -> BackendResult<CommitDiff> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        open_repo(project)?
            .diff_commits(from_sha, to_sha)
            .map_err(|e| BackendError::failed(format!("Failed to diff commits: {}", e)))
    }

    /// Check out commit `sha` in the project folder, and return the tune file
    /// it rewrote. The caller must reload that tune: until it does, the app
    /// keeps serving, and would re-save, the tune from before the checkout.
    pub async fn git_checkout(&self, sha: &str) -> BackendResult<PathBuf> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        open_repo(project)?
            .checkout_commit(sha)
            .map_err(|e| BackendError::failed(format!("Failed to checkout: {}", e)))?;
        Ok(tune_path(project))
    }

    pub async fn git_list_branches(&self) -> BackendResult<Vec<BranchInfoResponse>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        let branches = open_repo(project)?
            .list_branches()
            .map_err(|e| BackendError::failed(format!("Failed to list branches: {}", e)))?;
        Ok(branches.into_iter().map(BranchInfoResponse::from).collect())
    }

    pub async fn git_create_branch(&self, name: &str) -> BackendResult<()> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        open_repo(project)?
            .create_branch(name)
            .map_err(|e| BackendError::failed(format!("Failed to create branch: {}", e)))
    }

    /// Switch the project folder to branch `name`, and return the tune file
    /// it rewrote. As with [`Backend::git_checkout`], the caller must reload it.
    pub async fn git_switch_branch(&self, name: &str) -> BackendResult<PathBuf> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        open_repo(project)?
            .switch_branch(name)
            .map_err(|e| BackendError::failed(format!("Failed to switch branch: {}", e)))?;
        Ok(tune_path(project))
    }

    /// The current branch, or `None` when the project is not a repository.
    pub async fn git_current_branch(&self) -> BackendResult<Option<String>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Ok(None);
        }
        Ok(open_repo(project)?.get_current_branch_name())
    }

    /// Whether the project has uncommitted changes (`false` when it is not a
    /// repository).
    pub async fn git_has_changes(&self) -> BackendResult<bool> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard.as_ref().ok_or(BackendError::NoProject)?;

        if !VersionControl::is_git_repo(&project.path) {
            return Ok(false);
        }
        open_repo(project)?
            .has_changes()
            .map_err(|e| BackendError::failed(format!("Failed to check changes: {}", e)))
    }
}

/// Checking out a commit or branch rewrites the project's tune file on disk.
impl Backend {
    /// Check out `sha` and reload the tune it restored. Without the reload the
    /// cache, `current_tune` and the UI kept serving the previous tune, and
    /// the next save wrote it back over the restored file. The restored tune
    /// is not what the ECU runs until it is written or burned, so it is
    /// marked modified.
    pub async fn git_checkout_and_reload(&self, sha: &str) -> BackendResult<()> {
        let tune_path = self.git_checkout(sha).await?;
        self.reload_restored_tune(tune_path).await
    }

    /// Switch branch and reload the tune it restored, as
    /// [`Backend::git_checkout_and_reload`] does.
    pub async fn git_switch_branch_and_reload(&self, name: &str) -> BackendResult<()> {
        let tune_path = self.git_switch_branch(name).await?;
        self.reload_restored_tune(tune_path).await
    }

    async fn reload_restored_tune(&self, tune_path: PathBuf) -> BackendResult<()> {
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
    fn session_with_project(dir: &std::path::Path) -> Backend {
        let ini = dir.join("test.ini");
        std::fs::write(&ini, "[MegaTune]\nsignature = \"test\"\n").unwrap();
        let project = Project::create("Git Test", &ini, "test", Some(dir)).unwrap();
        let mut session = Backend::for_test();
        *session.current_project.get_mut() = Some(project);
        session
    }

    #[tokio::test]
    async fn without_a_project_the_commands_say_so() {
        let session = Backend::for_test();
        let err = session.git_has_repo().await.unwrap_err();
        assert_eq!(err, BackendError::NoProject);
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
            BackendError::NoGitRepository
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

    /// Reloading after a checkout or branch switch (see
    /// `reload_restored_tune`): the restored tune must reach the cache and
    /// `current_tune`, and is marked modified.
    mod reload {
        use super::*;
        use crate::cache_read::read_constant_from_cache;
        use crate::events::{Event, TuneSource};
        use crate::test_fixtures::{parse, sample_tune, INI_SYMBOLS, TEST_INI};
        use libretune_core::tune::TuneValue;

        /// Load a tune whose reqFuel is `value` into the open project (which
        /// saves it as the project's CurrentTune.msq).
        async fn load_req_fuel(session: &Backend, dir: &std::path::Path, value: f64) {
            let mut tune = sample_tune(&parse(TEST_INI), Some(8));
            tune.constants
                .insert("reqFuel".into(), TuneValue::Scalar(value));
            let path = dir.join(format!("req-{value}.msq"));
            tune.save(&path).unwrap();
            session
                .load_tune(path.to_string_lossy().into_owned())
                .await
                .unwrap();
        }

        /// reqFuel as the cache and `current_tune` hold it.
        async fn req_fuel(session: &Backend) -> (f64, Option<f64>) {
            let def = session.definition.lock().await;
            let def = def.as_ref().unwrap();
            let cache = session.tune_cache.lock().await;
            let cached = read_constant_from_cache(
                &def.constants["reqFuel"],
                def.endianness,
                cache.as_ref().unwrap(),
            );
            let current = session.current_tune.lock().await;
            let in_tune = match current.as_ref().unwrap().constants.get("reqFuel") {
                Some(TuneValue::Scalar(v)) => Some(*v),
                _ => None,
            };
            ((cached * 10.0).round() / 10.0, in_tune)
        }

        #[tokio::test]
        async fn checking_out_a_commit_reloads_the_tune_it_restored() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, dir) = crate::test_fixtures::session_with_project(TEST_INI).await;
            load_req_fuel(&session, dir.path(), 12.0).await;
            session.git_init_project().await.unwrap();
            let first = session.git_history(None).await.unwrap()[0].sha.clone();
            load_req_fuel(&session, dir.path(), 15.0).await;
            session
                .git_commit(Some("Leaner".into()), None)
                .await
                .unwrap();
            assert_eq!(req_fuel(&session).await, (15.0, Some(15.0)));

            session.git_checkout_and_reload(&first).await.unwrap();

            assert_eq!(req_fuel(&session).await, (12.0, Some(12.0)));
            assert!(*session.tune_modified.lock().await);
            assert_eq!(
                host.events().last(),
                Some(&Event::TuneLoaded(TuneSource::File))
            );
        }

        #[tokio::test]
        async fn switching_branch_reloads_the_tune_it_restored() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, dir) = crate::test_fixtures::session_with_project(TEST_INI).await;
            load_req_fuel(&session, dir.path(), 12.0).await;
            session.git_init_project().await.unwrap();
            let main = session.git_current_branch().await.unwrap().unwrap();
            session.git_create_branch("lean").await.unwrap();
            session.git_switch_branch_and_reload("lean").await.unwrap();
            load_req_fuel(&session, dir.path(), 15.0).await;
            session
                .git_commit(Some("Leaner".into()), None)
                .await
                .unwrap();

            session.git_switch_branch_and_reload(&main).await.unwrap();

            assert_eq!(req_fuel(&session).await, (12.0, Some(12.0)));
            assert!(*session.tune_modified.lock().await);
            assert_eq!(session.git_current_branch().await.unwrap(), Some(main));
        }

        #[tokio::test]
        async fn a_failed_checkout_reloads_nothing() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, dir) = crate::test_fixtures::session_with_project(TEST_INI).await;
            load_req_fuel(&session, dir.path(), 12.0).await;
            session.git_init_project().await.unwrap();
            let events = host.events().len();

            assert!(session
                .git_checkout_and_reload("0000000000000000000000000000000000000000")
                .await
                .is_err());
            assert!(session
                .git_switch_branch_and_reload("no-such")
                .await
                .is_err());

            assert!(!*session.tune_modified.lock().await);
            assert_eq!(host.events().len(), events);
        }
    }
}
