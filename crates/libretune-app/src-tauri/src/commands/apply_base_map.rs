//! Apply base map command (extracted from lib.rs).
//!
//! The work is in `libretune_session::apply_base_map`.

use crate::state::AppState;

#[tauri::command]
pub async fn apply_base_map(
    state: tauri::State<'_, AppState>,
    base_map: serde_json::Value,
) -> Result<serde_json::Value, String> {
    Ok(state.apply_base_map(base_map).await?)
}
