//! Lightweight read-only commands: get_table_info, get_tune_cache_status.
//!
//! The work is in `libretune_backend::cache_status`.

use crate::state::AppState;
use libretune_backend::cache_status::TuneCacheStatus;
use libretune_backend::ini_meta::TableInfo;

/// Lightweight command to check if a table exists in the definition
/// This is used by the frontend to determine if a panel should render as a table button
#[tauri::command]
pub async fn get_table_info(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<TableInfo, String> {
    Ok(state.get_table_info(table_name).await?)
}

/// Get the current status of the tune data cache.
///
/// Returns information about loaded pages, dirty data that needs saving,
/// and pending burns. Used to show sync/save status in the UI.
///
/// Returns: TuneCacheStatus with page loading and modification info
#[tauri::command]
pub async fn get_tune_cache_status(
    state: tauri::State<'_, AppState>,
) -> Result<TuneCacheStatus, String> {
    Ok(state.get_tune_cache_status().await?)
}
