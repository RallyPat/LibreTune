//! One copy of LibreTune per project: two would each autosave their own
//! idea of the tune over the other's.
//!
//! The lock is the operating system's, on a small file per project in the
//! app's own folder. It goes away with the process that holds it, so a
//! crash leaves nothing to clean up, and the project folder can be on a
//! drive that has no locks. Where even the app's folder has none, projects
//! open without.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::{Backend, BackendResult};

/// How often, and how many times, to look again: after an update the old
/// copy can still be on its way out.
const AGAIN: Duration = Duration::from_millis(100);
const TRIES: usize = 20;

/// Held as long as this exists. `file` is only kept open.
pub(crate) struct ProjectLock {
    path: PathBuf,
    _file: File,
}

impl Backend {
    /// Lock the project in `folder` for this copy of the app, or say that
    /// another one has it open. `None` if it can't be locked at all. The
    /// project already open here shares the lock it has.
    pub(crate) async fn lock_project(
        &self,
        folder: &Path,
    ) -> BackendResult<Option<Arc<ProjectLock>>> {
        // One folder can be reached by several paths.
        let Ok(folder) = folder.canonicalize() else {
            return Ok(None);
        };
        let locks = self.app_data_dir().join("open-projects");
        let name = libretune_core::safe_file::stable_hash(&folder.to_string_lossy());
        let path = locks.join(format!("{name:016x}.lock"));
        if let Some(held) = self.project_lock.lock().await.as_ref() {
            if held.path == path {
                return Ok(Some(held.clone()));
            }
        }

        let file = std::fs::create_dir_all(&locks).and_then(|()| {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        });
        let file = match file {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!("no lock for the project: {e}");
                return Ok(None);
            }
        };
        for _ in 0..TRIES {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Arc::new(ProjectLock { path, _file: file }))),
                Err(TryLockError::WouldBlock) => tokio::time::sleep(AGAIN).await,
                Err(TryLockError::Error(e)) => {
                    tracing::warn!("no lock for the project: {e}");
                    return Ok(None);
                }
            }
        }
        Err(
            "This project is already open in another copy of LibreTune. Close it there first."
                .into(),
        )
    }
}
