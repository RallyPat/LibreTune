//! Data logging Tauri commands.
//!
//! The work is in `libretune_backend::data_logging`.

use crate::state::AppState;
use libretune_backend::data_logging::{LoadedLogFile, LogEntryData, LoggingStatus};

#[tauri::command]
pub async fn start_logging(
    state: tauri::State<'_, AppState>,
    sample_rate: Option<f64>,
) -> Result<(), String> {
    Ok(state.start_logging(sample_rate).await?)
}

#[tauri::command]
pub async fn stop_logging(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.stop_logging().await?)
}

#[tauri::command]
pub async fn get_logging_status(
    state: tauri::State<'_, AppState>,
) -> Result<LoggingStatus, String> {
    Ok(state.get_logging_status().await?)
}

#[tauri::command]
pub async fn get_log_entries(
    state: tauri::State<'_, AppState>,
    start_index: Option<usize>,
    count: Option<usize>,
    channels: Option<Vec<String>>,
) -> Result<Vec<LogEntryData>, String> {
    Ok(state.get_log_entries(start_index, count, channels).await?)
}

#[tauri::command]
pub async fn clear_log(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.clear_log().await?)
}

#[tauri::command]
pub async fn save_log(state: tauri::State<'_, AppState>, path: String) -> Result<(), String> {
    Ok(state.save_log(path).await?)
}

/// Load a `.ltlog` / `.mlg` / `.csv` from an arbitrary path for the UI.
///
/// `.ltlog` is downsampled so a long session cannot fill RAM or the webview.
#[tauri::command]
pub async fn load_log_file(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<LoadedLogFile, String> {
    Ok(state.load_log_file(path).await?)
}

// Tooth/composite auto-save and graph-log setup still call these names;
// they go through the same user-folder fence as `commands::file_io`.
#[tauri::command]
pub async fn read_text_file(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    Ok(state.read_file_contents(path).await?)
}

#[tauri::command]
pub async fn write_text_file(
    state: tauri::State<'_, AppState>,
    path: String,
    contents: String,
) -> Result<(), String> {
    Ok(state.write_file_contents(path, contents).await?)
}
