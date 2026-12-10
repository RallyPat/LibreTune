//! Online INI repository Tauri commands.
//!
//! The work is in `libretune_backend::online_ini`.

use crate::state::AppState;
use libretune_backend::online_ini::OnlineIniListResponse;

/// Check if we have internet connectivity
#[tauri::command]
pub async fn check_internet_connectivity(
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    Ok(state.check_internet_connectivity().await?)
}

/// Search for INI files online matching a signature.
/// If signature is None, returns all available INIs. Serves the persisted
/// cache when fresh; refreshes from the network when stale or missing.
#[tauri::command]
pub async fn search_online_inis(
    state: tauri::State<'_, AppState>,
    signature: Option<String>,
) -> Result<OnlineIniListResponse, String> {
    Ok(state.search_online_inis(signature).await?)
}

/// Force a network refresh of the online INI listing, bypassing the cache
/// TTL (the dialog's manual Refresh button). Falls back to the stale cache
/// only when the refresh fails and one exists.
#[tauri::command]
pub async fn refresh_online_inis(
    state: tauri::State<'_, AppState>,
) -> Result<OnlineIniListResponse, String> {
    Ok(state.refresh_online_inis().await?)
}

/// Refresh the online INI listing only when the cached one has expired past
/// its TTL. Intended for a periodic background timer: a no-op while fresh.
#[tauri::command]
pub async fn refresh_online_inis_if_stale(
    state: tauri::State<'_, AppState>,
) -> Result<OnlineIniListResponse, String> {
    Ok(state.refresh_online_inis_if_stale().await?)
}

/// Download an INI file from online repository
#[tauri::command]
pub async fn download_ini(
    state: tauri::State<'_, AppState>,
    download_url: String,
    name: String,
    source: String,
) -> Result<String, String> {
    Ok(state.download_ini(download_url, name, source).await?)
}
