//! Realtime stream start command.
//!
//! The work is in `libretune_session::realtime_stream`.

use crate::AppState;

/// Starts (or restarts) the realtime stream, reading every `interval_ms`.
#[tauri::command]
pub async fn start_realtime_stream(
    state: tauri::State<'_, AppState>,
    interval_ms: Option<u64>,
) -> Result<(), String> {
    Ok(state.start_realtime_stream(interval_ms).await?)
}
