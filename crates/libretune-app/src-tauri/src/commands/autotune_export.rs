//! Saving a tuning session's result so it outlives the session.
//!
//! The work is in `libretune_session::autotune_export`.

use crate::state::AppState;
use libretune_session::autotune_export::SavedProposal;

/// Build the proposal for `table_name` from the session's recommendations.
#[tauri::command]
pub async fn build_autotune_proposal(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<SavedProposal, String> {
    Ok(state.build_autotune_proposal(table_name).await?)
}

/// Write the proposal to `path`.
///
/// The caller supplies the path so this cannot quietly overwrite a tune; the
/// UI puts a timestamp in the name. JSON rather than `.msq` deliberately: an
/// `.msq` is a thing a tool will load and burn, and a proposal is not yet a
/// tune. It carries the current values and the per-cell hit counts alongside,
/// which an `.msq` has no room for and which are exactly what is needed to
/// judge it later.
#[tauri::command]
pub async fn save_autotune_proposal(
    state: tauri::State<'_, AppState>,
    table_name: String,
    path: String,
) -> Result<String, String> {
    Ok(state.save_autotune_proposal(table_name, path).await?)
}
