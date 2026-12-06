//! Per-table import/export to TunerStudio's `.table` file format.
//!
//! The work is in `libretune_session::table_file_io`.

use crate::state::AppState;

/// Export one table's current X/Y bins and Z-value grid to a `.table` file.
#[tauri::command]
pub async fn export_table_to_file(
    state: tauri::State<'_, AppState>,
    table_name: String,
    path: String,
) -> Result<(), String> {
    Ok(state.export_table_to_file(table_name, path).await?)
}

/// Import a `.table` file into the named table. The file's dimensions must
/// match the table's *current* size exactly — unlike TunerStudio, this does
/// not resample/interpolate a mismatched grid onto the table's axes, so a
/// resized table's file won't silently apply at the wrong scale.
#[tauri::command]
pub async fn import_table_from_file(
    state: tauri::State<'_, AppState>,
    table_name: String,
    path: String,
) -> Result<crate::TableData, String> {
    Ok(state.import_table_from_file(table_name, path).await?)
}
