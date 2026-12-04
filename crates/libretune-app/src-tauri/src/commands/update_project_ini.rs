//! Update project INI command (extracted from lib.rs).
//!
//! The work is in `libretune_session::update_project_ini`.

use crate::state::AppState;

/// Update the project's INI file and optionally force re-sync
#[tauri::command]
pub async fn update_project_ini(
    state: tauri::State<'_, AppState>,
    ini_path: String,
    force_resync: bool,
) -> Result<(), String> {
    Ok(state.update_project_ini(ini_path, force_resync).await?)
}
