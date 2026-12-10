//! SLCAN capture for USB serial CAN adapters.
//!
//! The work is in `libretune_backend::slcan`.

use crate::state::AppState;
use libretune_backend::slcan::SlcanStatus;

/// Open a Lawicel compatible SLCAN adapter, set bitrate, enter CAN mode and stream frames.
#[tauri::command]
pub fn slcan_start(
    state: tauri::State<'_, AppState>,
    port: String,
    baud_rate: u32,
    bitrate: String,
) -> Result<(), String> {
    Ok(state.slcan_start(port, baud_rate, bitrate)?)
}

#[tauri::command]
pub fn slcan_stop(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.slcan_stop()?)
}

#[tauri::command]
pub fn slcan_status(state: tauri::State<'_, AppState>) -> Result<SlcanStatus, String> {
    Ok(state.slcan_status()?)
}
