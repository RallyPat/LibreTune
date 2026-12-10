//! TunerStudio project import preview & import commands.
//!
//! The work is in `libretune_backend::ts_import`.

use crate::state::AppState;
use libretune_backend::ts_import::TsImportPreview;
use libretune_backend::types::CurrentProjectInfo;

/// Preview a TS project before importing
#[tauri::command]
pub async fn preview_tunerstudio_import(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<TsImportPreview, String> {
    Ok(state.preview_tunerstudio_import(path).await?)
}

/// Import a TS project
#[tauri::command]
pub async fn import_tunerstudio_project(
    state: tauri::State<'_, AppState>,
    source_path: String,
) -> Result<CurrentProjectInfo, String> {
    Ok(state.import_tunerstudio_project(source_path).await?)
}
