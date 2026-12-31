//! Project management commands (close, get, update settings).

use crate::types::{ConnectionSettingsResponse, CurrentProjectInfo};
use crate::{Backend, BackendResult};

impl Backend {
    /// Close the project, keeping its change history.
    pub async fn close_project(&self) -> BackendResult<()> {
        self.stop_history().await?;
        self.close_project_inner().await
    }

    /// Close the current project and clear state.
    ///
    /// Closes the project, clears the INI definition and tune from memory.
    /// Should be called before opening a different project.
    ///
    /// Returns: Nothing on success
    async fn close_project_inner(&self) -> BackendResult<()> {
        // Lock order: definition before current_project, matching apply_base_map —
        // avoids an AB-BA deadlock against it.
        let mut def_guard = self.definition.lock().await;

        // Get and close the project
        let mut proj_guard = self.current_project.lock().await;
        if let Some(project) = proj_guard.take() {
            project
                .close()
                .map_err(|e| format!("Failed to close project: {}", e))?;
        }

        // Clear definition
        *def_guard = None;

        // Clear tune
        let mut tune_guard = self.current_tune.lock().await;
        *tune_guard = None;
        drop(tune_guard);
        self.forget_mismatch_on_definition_change().await;

        Ok(())
    }

    /// Get information about the currently open project.
    ///
    /// Returns project metadata including name, path, signature, tune status,
    /// and connection settings. Returns None if no project is open.
    ///
    /// Returns: Optional CurrentProjectInfo with project details
    pub async fn get_current_project(&self) -> BackendResult<Option<CurrentProjectInfo>> {
        let proj_guard = self.current_project.lock().await;
        let tune_modified = *self.tune_modified.lock().await;

        Ok(proj_guard.as_ref().map(|project| CurrentProjectInfo {
            name: project.config.name.clone(),
            path: project.path.to_string_lossy().to_string(),
            signature: project.config.signature.clone(),
            has_tune: project.current_tune.is_some(),
            tune_modified,
            connection: ConnectionSettingsResponse {
                port: project.config.connection.port.clone(),
                baud_rate: project.config.connection.baud_rate,
                auto_connect: project.config.settings.auto_connect,
            },
        }))
    }

    /// Update the serial connection settings for the current project.
    ///
    /// Saves the port name and baud rate to the project configuration file.
    ///
    /// # Arguments
    /// * `port` - Serial port name (e.g., "COM3", "/dev/ttyUSB0")
    /// * `baud_rate` - Baud rate for communication
    ///
    /// Returns: Nothing on success
    pub async fn update_project_connection(
        &self,
        port: Option<String>,
        baud_rate: u32,
    ) -> BackendResult<()> {
        let mut proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_mut()
            .ok_or_else(|| "No project open".to_string())?;

        project.config.connection.port = port;
        project.config.connection.baud_rate = baud_rate;
        project
            .save_config()
            .map_err(|e| format!("Failed to save project config: {}", e))?;

        Ok(())
    }

    /// Update the auto-connect setting for the current project
    pub async fn update_project_auto_connect(&self, auto_connect: bool) -> BackendResult<()> {
        let mut proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_mut()
            .ok_or_else(|| "No project open".to_string())?;

        project.config.settings.auto_connect = auto_connect;
        project
            .save_config()
            .map_err(|e| format!("Failed to save project config: {}", e))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::project::Project;
    use libretune_core::tune::TuneFile;

    /// A project that has its tune when it opens, with one edit made.
    async fn project_with_an_edit() -> (tempfile::TempDir, Backend, std::path::PathBuf) {
        let (dir, project) = crate::test_fixtures::make_project(TEST_INI);
        let tune_path = project.current_tune_path();
        let mut tune = TuneFile::new(project.config.signature.clone());
        tune.pages.insert(0, vec![0; 16]);
        tune.save(&tune_path).unwrap();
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
        (dir, session, tune_path)
    }

    fn saved_ve_row(tune_path: &std::path::Path) -> Vec<u8> {
        TuneFile::load(tune_path).unwrap().pages[&0][2..6].to_vec()
    }

    #[tokio::test]
    async fn closing_keeps_the_tune_as_last_saved() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (_dir, session, tune_path) = project_with_an_edit().await;
        session.save_tune(None).await.unwrap();
        assert_eq!(saved_ve_row(&tune_path), [85, 20, 30, 40]);

        session.close_project().await.unwrap();

        assert_eq!(
            saved_ve_row(&tune_path),
            [85, 20, 30, 40],
            "close reverted the save"
        );
    }

    #[tokio::test]
    async fn closing_keeps_a_tune_saved_to_the_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (_dir, session, tune_path) = project_with_an_edit().await;
        session.save_tune_to_project().await.unwrap();

        session.close_project().await.unwrap();

        assert_eq!(
            saved_ve_row(&tune_path),
            [85, 20, 30, 40],
            "close reverted the save"
        );
    }

    #[tokio::test]
    async fn closing_keeps_a_loaded_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (dir, session, tune_path) = project_with_an_edit().await;
        let mut picked = TuneFile::new("loader test 1");
        picked.pages.insert(0, vec![7; 16]);
        let picked_path = dir.path().join("picked.msq");
        picked.save(&picked_path).unwrap();
        session
            .load_tune(picked_path.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(saved_ve_row(&tune_path), [7, 7, 7, 7]);

        session.close_project().await.unwrap();

        assert_eq!(
            saved_ve_row(&tune_path),
            [7, 7, 7, 7],
            "close reverted the load"
        );
    }

    #[tokio::test]
    async fn with_no_project_open_there_is_nothing_to_report_or_change() {
        let session = Backend::for_test();

        assert!(session.get_current_project().await.unwrap().is_none());
        session.close_project().await.unwrap();
        let err = session
            .update_project_connection(Some("COM3".into()), 115_200)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "No project open");
        let err = session.update_project_auto_connect(true).await.unwrap_err();
        assert_eq!(err.to_string(), "No project open");
    }

    #[tokio::test]
    async fn the_open_project_is_described_and_its_connection_saved_to_disk() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;

        let info = session.get_current_project().await.unwrap().unwrap();
        assert_eq!(info.name, "Fixture");
        assert_eq!(info.signature, "loader test 1");
        assert!(!info.tune_modified);

        session
            .update_project_connection(Some("/dev/ttyUSB0".into()), 57_600)
            .await
            .unwrap();
        session.update_project_auto_connect(true).await.unwrap();

        let info = session.get_current_project().await.unwrap().unwrap();
        assert_eq!(info.connection.port.as_deref(), Some("/dev/ttyUSB0"));
        assert_eq!(info.connection.baud_rate, 57_600);
        assert!(info.connection.auto_connect);
        let saved = Project::open(&info.path).unwrap();
        assert_eq!(
            saved.config.connection.port.as_deref(),
            Some("/dev/ttyUSB0")
        );
        assert_eq!(saved.config.connection.baud_rate, 57_600);
        assert!(saved.config.settings.auto_connect);
    }

    #[tokio::test]
    async fn closing_the_project_drops_its_definition_and_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        *session.current_tune.lock().await = Some(TuneFile::new("loader test 1"));

        session.close_project().await.unwrap();

        assert!(session.current_project.lock().await.is_none());
        assert!(session.definition.lock().await.is_none());
        assert!(session.current_tune.lock().await.is_none());
        assert!(session.get_current_project().await.unwrap().is_none());
    }
}
