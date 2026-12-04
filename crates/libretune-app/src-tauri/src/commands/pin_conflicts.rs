//! Pin assignment conflict checks (pre-burn / before pin constant writes).
//!
//! The work is in `libretune_session::pin_conflicts`.

use crate::state::AppState;
use libretune_core::pin_conflict::PinConflictReport;

/// Scan the loaded tune for pins claimed by more than one constant.
#[tauri::command]
pub async fn check_pin_conflicts(
    state: tauri::State<'_, AppState>,
) -> Result<PinConflictReport, String> {
    Ok(state.check_pin_conflicts().await?)
}
