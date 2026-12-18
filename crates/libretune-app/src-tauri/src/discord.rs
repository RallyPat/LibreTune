//! Tauri commands for Discord Rich Presence.
//!
//! The work is in `libretune_backend::discord`.

use crate::state::AppState;
use libretune_backend::discord::task::DiscordStatus;

#[tauri::command]
pub async fn discord_status(state: tauri::State<'_, AppState>) -> Result<DiscordStatus, String> {
    Ok(state.discord_status())
}

/// Enable or disable Rich Presence, starting or stopping the task.
#[tauri::command]
pub async fn discord_set_enabled(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<DiscordStatus, String> {
    Ok(state.discord_set_enabled(enabled).await?)
}

/// Change how much the status shows ("modest" or "rich").
#[tauri::command]
pub async fn discord_set_detail_level(
    state: tauri::State<'_, AppState>,
    level: String,
) -> Result<DiscordStatus, String> {
    Ok(state.discord_set_detail_level(level).await?)
}
