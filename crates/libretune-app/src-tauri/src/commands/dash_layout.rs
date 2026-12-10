//! Dashboard discovery, templates, conflict-checking, and import commands.
//!
//! The work is in `libretune_backend::dash_layout`.

use crate::state::AppState;
use libretune_backend::dash_layout::{
    DashConflictInfo, DashFileInfo, DashImportResult, DashboardTemplateInfo,
};

/// List all available dashboard files (.ltdash.xml and .dash for import)
/// List all available dashboard files from the user dashboards directory.
/// Ensures every built-in default dashboard exists, creating any that are
/// missing (fresh install or upgrade) without touching existing files.
#[tauri::command]
pub async fn list_available_dashes(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DashFileInfo>, String> {
    Ok(state.list_available_dashes().await?)
}

/// Reset dashboards to defaults - removes all user dashboards and recreates the 4 defaults
#[tauri::command]
pub async fn reset_dashboards_to_defaults(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.reset_dashboards_to_defaults().await?)
}

/// Check if a dashboard file with the given name already exists
#[tauri::command]
pub async fn check_dash_conflict(
    state: tauri::State<'_, AppState>,
    file_name: String,
) -> Result<DashConflictInfo, String> {
    Ok(state.check_dash_conflict(file_name).await?)
}

/// Import a dashboard file from an external location
/// If rename_to is provided, the file will be saved with that name instead
#[tauri::command]
pub async fn import_dash_file(
    state: tauri::State<'_, AppState>,
    source_path: String,
    rename_to: Option<String>,
    overwrite: bool,
) -> Result<DashImportResult, String> {
    Ok(state
        .import_dash_file(source_path, rename_to, overwrite)
        .await?)
}

/// Get list of available dashboard templates
#[tauri::command]
pub async fn get_dashboard_templates(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DashboardTemplateInfo>, String> {
    Ok(state.get_dashboard_templates().await?)
}
