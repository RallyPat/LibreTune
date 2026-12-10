//! ECU connection lifecycle commands.
//!
//! The work is in `libretune_backend::connection`.

use crate::state::AppState;
use crate::ConnectionStatus;

/// Disconnects from the ECU. Always succeeds, even mid-read (Issue #71).
#[tauri::command]
pub async fn disconnect_ecu(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.disconnect_ecu().await?)
}

/// The connection's state and signature, the loaded INI, and demo mode.
#[tauri::command]
pub async fn get_connection_status(
    state: tauri::State<'_, AppState>,
) -> Result<ConnectionStatus, String> {
    Ok(state.get_connection_status().await?)
}

/// The INI used last time, if it still exists; loaded on startup.
#[tauri::command]
pub async fn auto_load_last_ini(
    state: tauri::State<'_, AppState>,
) -> Result<Option<String>, String> {
    Ok(state.auto_load_last_ini().await?)
}
