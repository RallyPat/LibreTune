//! Project management commands (close, get, update settings).

use crate::types::{ConnectionSettingsResponse, CurrentProjectInfo};
use crate::{Session, SessionResult};

impl Session {
    /// Close the current project and clear state.
    ///
    /// Closes the project, clears the INI definition and tune from memory.
    /// Should be called before opening a different project.
    ///
    /// Returns: Nothing on success
    pub async fn close_project(&self) -> SessionResult<()> {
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

        Ok(())
    }

    /// Get information about the currently open project.
    ///
    /// Returns project metadata including name, path, signature, tune status,
    /// and connection settings. Returns None if no project is open.
    ///
    /// Returns: Optional CurrentProjectInfo with project details
    pub async fn get_current_project(&self) -> SessionResult<Option<CurrentProjectInfo>> {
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
    ) -> SessionResult<()> {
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
    pub async fn update_project_auto_connect(&self, auto_connect: bool) -> SessionResult<()> {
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
