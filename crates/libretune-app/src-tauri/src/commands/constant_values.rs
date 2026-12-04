//! Constant value reading commands and helpers.
//!
//! The work is in `libretune_session::constant_values`.

use crate::state::AppState;
use std::collections::HashMap;

#[tauri::command]
pub async fn get_all_constant_values(
    state: tauri::State<'_, AppState>,
) -> Result<HashMap<String, f64>, String> {
    Ok(state.get_all_constant_values().await?)
}
