//! Stop realtime streaming command.
//!
//! The work is in `libretune_session::realtime_stop`.

use crate::state::AppState;

/// Stops the realtime data streaming task.
#[tauri::command]
pub async fn stop_realtime_stream(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.stop_realtime_stream().await?)
}
