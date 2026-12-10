//! Tune migration & metadata Tauri commands.
//!
//! The work is in `libretune_backend::tune_migration`.

use crate::state::AppState;
use libretune_core::tune::ConstantManifestEntry;
use libretune_core::tune::IniMetadata;
use libretune_core::tune::MigrationReport;

/// Get the current migration report (if any) from loading a tune
#[tauri::command]
pub async fn get_migration_report(
    state: tauri::State<'_, AppState>,
) -> Result<Option<MigrationReport>, String> {
    Ok(state.get_migration_report().await?)
}

/// Clear the current migration report
#[tauri::command]
pub async fn clear_migration_report(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.clear_migration_report().await?)
}

/// Get INI metadata for the currently loaded tune
#[tauri::command]
pub async fn get_tune_ini_metadata(
    state: tauri::State<'_, AppState>,
) -> Result<Option<IniMetadata>, String> {
    Ok(state.get_tune_ini_metadata().await?)
}

/// Get constant manifest for the currently loaded tune
#[tauri::command]
pub async fn get_tune_constant_manifest(
    state: tauri::State<'_, AppState>,
) -> Result<Option<Vec<ConstantManifestEntry>>, String> {
    Ok(state.get_tune_constant_manifest().await?)
}
