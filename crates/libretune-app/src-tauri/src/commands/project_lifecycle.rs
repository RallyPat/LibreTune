//! create_project and open_project commands (extracted from lib.rs).
//!
//! The work is in `libretune_backend::project_lifecycle`.

use crate::state::AppState;
use libretune_backend::types::CurrentProjectInfo;

#[tauri::command]
pub async fn create_project(
    state: tauri::State<'_, AppState>,
    name: String,
    ini_id: String,
    tune_path: Option<String>,
) -> Result<CurrentProjectInfo, String> {
    Ok(state.create_project(name, ini_id, tune_path).await?)
}

#[tauri::command]
pub async fn open_project(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<CurrentProjectInfo, String> {
    Ok(state.open_project(path).await?)
}
