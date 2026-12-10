//! Project<->ECU tune sync commands.
//!
//! The work is in `libretune_backend::project_tune_sync`.

use crate::state::AppState;

#[tauri::command]
pub async fn mark_tune_modified(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.mark_tune_modified().await?)
}

/// Write the project tune to ECU
///
/// Loads the tune from the project's CurrentTune.msq, writes all pages, burns
/// once, and restarts the realtime stream it paused — on the failure path too,
/// so a failed write never leaves the app without realtime data. Callers must
/// not burn or restart the stream again.
#[tauri::command]
pub async fn write_project_tune_to_ecu(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.write_project_tune_to_ecu().await?)
}

/// Save the current tune to the project's tune file
#[tauri::command]
pub async fn save_tune_to_project(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.save_tune_to_project().await?)
}
