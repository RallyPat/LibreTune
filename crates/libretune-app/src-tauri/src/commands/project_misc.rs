//! Miscellaneous project commands: MSQ info preview, project deletion.
//!
//! The work is in `libretune_session::project_misc`.

use crate::state::AppState;

/// Get info about an MSQ file without fully loading it (for the open dialog preview)
#[tauri::command]
pub async fn get_msq_info(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<serde_json::Value, String> {
    Ok(state.get_msq_info(path).await?)
}

/// Delete a project and all its files
#[tauri::command]
pub async fn delete_project(
    state: tauri::State<'_, AppState>,
    project_name: String,
) -> Result<(), String> {
    Ok(state.delete_project(project_name).await?)
}
