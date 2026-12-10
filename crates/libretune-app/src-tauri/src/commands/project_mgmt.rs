//! Project management commands (close, get, update settings).
//!
//! The work is in `libretune_backend::project_mgmt`.

use crate::state::AppState;
use libretune_backend::types::CurrentProjectInfo;

/// Close the current project and clear state.
///
/// Closes the project, clears the INI definition and tune from memory.
/// Should be called before opening a different project.
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn close_project(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.close_project().await?)
}

/// Get information about the currently open project.
///
/// Returns project metadata including name, path, signature, tune status,
/// and connection settings. Returns None if no project is open.
///
/// Returns: Optional CurrentProjectInfo with project details
#[tauri::command]
pub async fn get_current_project(
    state: tauri::State<'_, AppState>,
) -> Result<Option<CurrentProjectInfo>, String> {
    Ok(state.get_current_project().await?)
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
#[tauri::command]
pub async fn update_project_connection(
    state: tauri::State<'_, AppState>,
    port: Option<String>,
    baud_rate: u32,
) -> Result<(), String> {
    Ok(state.update_project_connection(port, baud_rate).await?)
}

/// Update the auto-connect setting for the current project
#[tauri::command]
pub async fn update_project_auto_connect(
    state: tauri::State<'_, AppState>,
    auto_connect: bool,
) -> Result<(), String> {
    Ok(state.update_project_auto_connect(auto_connect).await?)
}
