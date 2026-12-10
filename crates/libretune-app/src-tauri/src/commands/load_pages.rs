//! Background page loader command.
//!
//! The work is in `libretune_backend::load_pages`.

use crate::state::AppState;

/// Load all ECU pages into the cache (background operation)
#[tauri::command]
pub async fn load_all_pages(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.load_all_pages().await?)
}
