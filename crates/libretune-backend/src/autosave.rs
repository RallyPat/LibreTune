//! Autosave: the open project's tune goes to its own tune file whenever it
//! has changes not on disk yet (docs/gpui/PLAN.md, "Autosave and history").

use crate::save_tune::save_tune_inner;
use crate::{Backend, BackendResult};

impl Backend {
    /// Write the tune to the open project's tune file if it has changes not
    /// saved yet; returns whether it wrote. It writes nowhere else: a tune
    /// loaded from another file becomes the project's, and that file is
    /// left alone.
    pub async fn autosave_tune(&self) -> BackendResult<bool> {
        // What changed since the last look goes into the change history
        // first, and the history is kept with the tune.
        self.record_history(libretune_core::tune::history::Source::You)
            .await;
        let saved = self.autosave_tune_only().await;
        self.save_history().await?;
        saved
    }

    async fn autosave_tune_only(&self) -> BackendResult<bool> {
        let path = {
            let project = self.current_project.lock().await;
            match project.as_ref() {
                Some(p) => p.current_tune_path(),
                None => return Ok(false),
            }
        };
        if !*self.tune_modified.lock().await || self.current_tune.lock().await.is_none() {
            return Ok(false);
        }
        save_tune_inner(self, Some(path.to_string_lossy().into_owned())).await?;
        Ok(true)
    }

    /// Write a copy of the tune as it is now to `path` (`.msq` or `.json`).
    /// The project keeps its own tune file, and whether it has changes to
    /// save stays as it was.
    pub async fn export_tune(&self, path: String) -> BackendResult<String> {
        let kept_path = self.current_tune_path.lock().await.clone();
        let unsaved = *self.tune_modified.lock().await;
        let written = save_tune_inner(self, Some(path)).await;
        *self.current_tune_path.lock().await = kept_path;
        *self.tune_modified.lock().await = unsaved;
        Ok(written?)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::TuneFile;

    #[tokio::test]
    async fn without_a_project_nothing_is_written() {
        let session = Backend::for_test();
        session.mark_tune_modified().await.unwrap();
        assert!(!session.autosave_tune().await.unwrap());
    }

    #[tokio::test]
    async fn an_edit_is_saved_once_into_the_project_not_the_file_it_came_from() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(TEST_INI).await;
        let project_tune = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path();
        // The tune came from a file outside the project.
        let elsewhere = dir.path().join("from_a_friend.msq");
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0; 16]);
        tune.save(&elsewhere).unwrap();
        let before = std::fs::read(&elsewhere).unwrap();
        *session.current_tune.lock().await = Some(tune);
        *session.current_tune_path.lock().await = Some(elsewhere.clone());
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, vec![0; 16]);

        assert!(
            !session.autosave_tune().await.unwrap(),
            "nothing changed yet"
        );
        crate::table_internals::update_constant_array_internal(
            &session,
            "veRow",
            vec![85.0, 20.0, 30.0, 40.0],
        )
        .await
        .unwrap();
        assert!(*session.tune_modified.lock().await);

        assert!(session.autosave_tune().await.unwrap());
        assert!(!session.autosave_tune().await.unwrap(), "already saved");
        assert!(!*session.tune_modified.lock().await);

        let saved = TuneFile::load(&project_tune).unwrap();
        assert_eq!(&saved.pages[&0][2..6], &[85, 20, 30, 40]);
        assert_eq!(std::fs::read(&elsewhere).unwrap(), before, "left alone");
        assert_eq!(
            session.current_tune_path.lock().await.as_deref(),
            Some(project_tune.as_path())
        );
    }

    #[tokio::test]
    async fn closing_the_project_keeps_what_was_saved() {
        let _symbols = INI_SYMBOLS.lock().await;
        // A project that has its tune when it opens.
        let (_dir, project) = crate::test_fixtures::make_project(TEST_INI);
        let project_tune = project.current_tune_path();
        let mut tune = TuneFile::new(project.config.signature.clone());
        tune.pages.insert(0, vec![0; 16]);
        tune.save(&project_tune).unwrap();
        let session = Backend::for_test();
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        crate::table_internals::update_constant_array_internal(
            &session,
            "veRow",
            vec![85.0, 20.0, 30.0, 40.0],
        )
        .await
        .unwrap();
        assert!(session.autosave_tune().await.unwrap());
        let saved = TuneFile::load(&project_tune).unwrap();
        assert_eq!(&saved.pages[&0][2..6], &[85, 20, 30, 40]);

        session.close_project().await.unwrap();

        let saved = TuneFile::load(&project_tune).unwrap();
        assert_eq!(
            &saved.pages[&0][2..6],
            &[85, 20, 30, 40],
            "closing reverted it"
        );
    }

    #[tokio::test]
    async fn an_export_is_a_copy_that_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(TEST_INI).await;
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0; 16]);
        *session.current_tune.lock().await = Some(tune);
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, vec![0; 16]);
        crate::table_internals::update_constant_array_internal(
            &session,
            "veRow",
            vec![85.0, 20.0, 30.0, 40.0],
        )
        .await
        .unwrap();
        let path_before = session.current_tune_path.lock().await.clone();

        let out = dir.path().join("shared.msq");
        session
            .export_tune(out.to_string_lossy().into_owned())
            .await
            .unwrap();

        let exported = TuneFile::load(&out).unwrap();
        assert_eq!(&exported.pages[&0][2..6], &[85, 20, 30, 40]);
        assert_eq!(*session.current_tune_path.lock().await, path_before);
        assert!(*session.tune_modified.lock().await, "still to be autosaved");
    }
}
