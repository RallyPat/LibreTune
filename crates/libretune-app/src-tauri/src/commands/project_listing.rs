//! Project listing commands: get path, list available projects.
//!
//! The work is in `libretune_session::project_listing`.

use crate::state::AppState;
use libretune_session::project_listing::ProjectInfoResponse;

/// Get the path to the projects directory
#[tauri::command]
pub async fn get_projects_path(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(state.get_projects_path().await?)
}

/// List all available projects
#[tauri::command]
pub async fn list_projects(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ProjectInfoResponse>, String> {
    Ok(state.list_projects().await?)
}
