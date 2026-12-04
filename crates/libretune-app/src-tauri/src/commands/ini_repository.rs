//! Local INI repository Tauri commands.
//!
//! The work is in `libretune_session::ini_repository`.

use crate::state::AppState;
use libretune_session::ini_repository::IniEntryResponse;

/// Initialize the INI repository for managing ECU definition files.
#[tauri::command]
pub async fn init_ini_repository(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(state.init_ini_repository().await?)
}

/// List INIs in the repository
#[tauri::command]
pub async fn list_repository_inis(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<IniEntryResponse>, String> {
    Ok(state.list_repository_inis().await?)
}

/// Import an INI file into the local repository.
#[tauri::command]
pub async fn import_ini(
    state: tauri::State<'_, AppState>,
    source_path: String,
) -> Result<IniEntryResponse, String> {
    Ok(state.import_ini(source_path).await?)
}

/// Scan a directory for INI files and import them all.
#[tauri::command]
pub async fn scan_for_inis(
    state: tauri::State<'_, AppState>,
    directory: String,
) -> Result<Vec<String>, String> {
    Ok(state.scan_for_inis(directory).await?)
}

/// Remove an INI file from the repository.
#[tauri::command]
pub async fn remove_ini(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    Ok(state.remove_ini(id).await?)
}
