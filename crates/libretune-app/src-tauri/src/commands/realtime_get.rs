//! Single-shot realtime data fetch command.
//!
//! The work is in `libretune_session::realtime_get`.

use crate::state::AppState;
use std::collections::HashMap;

/// Polls the ECU for current sensor values and computed channels.
/// Used for gauges, status bar, and table highlighting.
///
/// Returns: HashMap of channel names to current values
#[tauri::command]
pub async fn get_realtime_data(
    state: tauri::State<'_, AppState>,
) -> Result<HashMap<String, f64>, String> {
    Ok(state.get_realtime_data().await?)
}
