//! Single realtime read diagnostic command.
//!
//! The work is in `libretune_session::debug_realtime`.

use crate::state::AppState;

/// Retrieves current realtime data from the ECU.
///
/// Diagnostic: perform a single realtime read and return raw + parsed info
#[tauri::command]
pub async fn debug_single_realtime_read(
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    Ok(state.debug_single_realtime_read().await?)
}
