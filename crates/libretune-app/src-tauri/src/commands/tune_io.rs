//! Tune file I/O commands: list tune files, burn to ECU, execute controller commands.
//!
//! The work is in `libretune_session::tune_io`.

use crate::state::AppState;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

/// Lists all tune files in the projects directory.
///
/// Scans for MSQ and JSON tune files.
///
/// Returns: Sorted vector of tune file paths
#[tauri::command]
pub async fn list_tune_files(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.list_tune_files().await?)
}

/// Burns (writes) tune data from ECU RAM to non-volatile flash memory.
///
/// This is the critical "save to ECU" operation that persists changes.
/// Saves the window state first, in case the burn goes wrong.
///
/// When `force` is not true, overlapping pin assignments abort the burn with
/// a conflict summary (TunerStudio does not catch this; rusEFI reports it only
/// after the fact as a Settings Error).
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn burn_to_ecu(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    force: Option<bool>,
) -> Result<(), String> {
    let _ = app.save_window_state(StateFlags::all());
    Ok(state.burn_to_ecu(force).await?)
}

/// Execute a controller command by name
/// Resolves command chains and sends raw bytes to ECU
#[tauri::command]
pub async fn execute_controller_command(
    state: tauri::State<'_, AppState>,
    command_name: String,
) -> Result<(), String> {
    Ok(state.execute_controller_command(command_name).await?)
}
