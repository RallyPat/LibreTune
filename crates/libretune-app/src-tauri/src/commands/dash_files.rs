//! Dashboard file IO commands: load/save/rename/duplicate/delete + validate + create.
//!
//! The work is in `libretune_backend::dash_files`.

use crate::state::AppState;
use libretune_core::dash::{self, DashFile};

/// Load a TS .dash file and return the full DashFile structure
#[tauri::command]
pub async fn get_dash_file(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<DashFile, String> {
    Ok(state.get_dash_file(path).await?)
}

/// Validate a dashboard file and return a detailed report
#[tauri::command]
pub async fn validate_dashboard(
    state: tauri::State<'_, AppState>,
    dash_file: DashFile,
    project_name: Option<String>,
) -> Result<dash::ValidationReport, String> {
    Ok(state.validate_dashboard(dash_file, project_name).await?)
}

/// Save a TS .dash or .gauge file directly to a path
#[tauri::command]
pub async fn save_dash_file(
    state: tauri::State<'_, AppState>,
    path: String,
    dash_file: DashFile,
) -> Result<(), String> {
    Ok(state.save_dash_file(path, dash_file).await?)
}

/// Create a new dashboard file from a template in the user dashboards directory.
#[tauri::command]
pub async fn create_new_dashboard(
    state: tauri::State<'_, AppState>,
    name: String,
    template: String,
) -> Result<String, String> {
    Ok(state.create_new_dashboard(name, template).await?)
}

/// Rename an existing dashboard file.
#[tauri::command]
pub async fn rename_dashboard(
    state: tauri::State<'_, AppState>,
    path: String,
    new_name: String,
) -> Result<String, String> {
    Ok(state.rename_dashboard(path, new_name).await?)
}

/// Duplicate a dashboard file.
#[tauri::command]
pub async fn duplicate_dashboard(
    state: tauri::State<'_, AppState>,
    path: String,
    new_name: String,
) -> Result<String, String> {
    Ok(state.duplicate_dashboard(path, new_name).await?)
}

/// Export a dashboard to a specific path.
#[tauri::command]
pub async fn export_dashboard(
    state: tauri::State<'_, AppState>,
    path: String,
    dash_file: DashFile,
) -> Result<(), String> {
    Ok(state.export_dashboard(path, dash_file).await?)
}

/// Delete a dashboard file.
#[tauri::command]
pub async fn delete_dashboard(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    Ok(state.delete_dashboard(path).await?)
}
