//! Output channel info and status-bar defaults.
//!
//! The work is in `libretune_backend::channels`.

use crate::state::AppState;
use libretune_backend::channels::{ChannelInfo, OutputChannelStatusInfo};

/// Get all available output channels from the INI definition
#[tauri::command]
pub async fn get_available_channels(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ChannelInfo>, String> {
    Ok(state.get_available_channels().await?)
}

/// Get comprehensive output channel communication status.
///
/// Returns structural data (INI-derived) plus live stream statistics.
#[tauri::command]
pub async fn get_output_channel_status(
    state: tauri::State<'_, AppState>,
) -> Result<OutputChannelStatusInfo, String> {
    Ok(state.get_output_channel_status().await?)
}

/// Get suggested status bar channels based on user settings, FrontPage, or common defaults
#[tauri::command]
pub async fn get_status_bar_defaults(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<String>, String> {
    Ok(state.get_status_bar_defaults().await?)
}
