//! Reset to defaults & CSV import/export Tauri commands.
//!
//! The work is in `libretune_backend::csv_io`.

use crate::state::AppState;

/// Reset all tune values to their INI-defined defaults
#[tauri::command]
pub async fn reset_tune_to_defaults(state: tauri::State<'_, AppState>) -> Result<u32, String> {
    Ok(state.reset_tune_to_defaults().await?)
}

/// Export tune data to CSV file
#[tauri::command]
pub async fn export_tune_as_csv(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<u32, String> {
    Ok(state.export_tune_as_csv(path).await?)
}

/// Import tune data from CSV file
#[tauri::command]
pub async fn import_tune_from_csv(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<u32, String> {
    Ok(state.import_tune_from_csv(path).await?)
}
