//! load_tune command (extracted from lib.rs).
//!
//! The work is in `libretune_backend::load_tune`.

use crate::state::AppState;
use libretune_backend::tune_info::TuneInfo;

#[tauri::command]
pub async fn load_tune(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<TuneInfo, String> {
    Ok(state.load_tune(path).await?)
}
