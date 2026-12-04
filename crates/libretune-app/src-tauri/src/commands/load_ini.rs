//! load_ini command (extracted from lib.rs).
//!
//! The work is in `libretune_session::load_ini`.

use crate::state::AppState;

#[tauri::command]
pub async fn load_ini(state: tauri::State<'_, AppState>, path: String) -> Result<(), String> {
    Ok(state.load_ini(path).await?)
}
