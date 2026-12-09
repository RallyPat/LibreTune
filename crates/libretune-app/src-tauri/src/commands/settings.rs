//! Application settings commands.
//!
//! The work is in `libretune_session::settings`.

use crate::state::AppState;
use crate::Settings;

/// Get application settings
#[tauri::command]
pub async fn get_settings(state: tauri::State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.get_settings().await?)
}

/// Update a single setting
#[tauri::command]
pub async fn update_setting(
    state: tauri::State<'_, AppState>,
    key: String,
    value: String,
) -> Result<(), String> {
    Ok(state.update_setting(key, value).await?)
}

/// Update multiple settings in a single load + save cycle.
#[tauri::command]
pub async fn update_settings(
    state: tauri::State<'_, AppState>,
    updates: Vec<(String, String)>,
) -> Result<(), String> {
    Ok(state.update_settings(updates).await?)
}

/// Update custom heatmap color stops for a context
#[tauri::command]
pub async fn update_heatmap_custom_stops(
    state: tauri::State<'_, AppState>,
    context: String,
    stops: Vec<String>,
) -> Result<(), String> {
    Ok(state.update_heatmap_custom_stops(context, stops).await?)
}

/// `inc` folders of TS installs found in their usual places, for the user to
/// add to the INI include folders.
#[tauri::command]
pub async fn detect_ts_include_dirs(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<String>, String> {
    Ok(state.detect_ts_include_dirs().await?)
}
