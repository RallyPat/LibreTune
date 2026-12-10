//! Find matching INIs command (trivial wrapper around lib helper).
//!
//! The work is in `libretune_backend::find_inis`.

use crate::state::AppState;
use libretune_backend::types::MatchingIniInfo;

#[tauri::command]
pub async fn find_matching_inis(
    state: tauri::State<'_, AppState>,
    ecu_signature: String,
) -> Result<Vec<MatchingIniInfo>, String> {
    Ok(state.find_matching_inis(ecu_signature).await?)
}
