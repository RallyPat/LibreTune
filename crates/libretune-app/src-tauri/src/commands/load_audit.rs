//! The project-load audit; the work is in `libretune_backend::load_audit`.

use crate::state::AppState;
use libretune_core::load_audit::LoadIssue;

/// The issues found when the current project was loaded.
#[tauri::command]
pub async fn get_load_audit(state: tauri::State<'_, AppState>) -> Result<Vec<LoadIssue>, String> {
    Ok(state.load_audit().await)
}
