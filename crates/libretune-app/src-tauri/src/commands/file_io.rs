//! Reading and writing a user-chosen text file.
//!
//! The work is in `libretune_session::file_io`.

use crate::state::AppState;

/// Write `content` to `path`, creating or replacing it.
#[tauri::command]
pub async fn write_file_contents(
    state: tauri::State<'_, AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    Ok(state.write_file_contents(path, content).await?)
}

/// Read `path` as UTF-8 text.
#[tauri::command]
pub async fn read_file_contents(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    Ok(state.read_file_contents(path).await?)
}
