//! Tune info & new tune commands.
//!
//! The work is in `libretune_session::tune_info`.

use crate::state::AppState;
use libretune_session::tune_info::TuneInfo;

/// Gets information about the currently loaded tune.
///
/// Returns: TuneInfo with path, signature, and modification status
#[tauri::command]
pub async fn get_tune_info(state: tauri::State<'_, AppState>) -> Result<TuneInfo, String> {
    Ok(state.get_tune_info().await?)
}

#[tauri::command]
pub async fn new_tune(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.new_tune().await?)
}
