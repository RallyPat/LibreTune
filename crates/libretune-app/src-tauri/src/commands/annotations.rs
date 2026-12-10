//! Tune annotation Tauri commands.
//!
//! The work is in `libretune_backend::annotations`.

use crate::state::AppState;
use libretune_core::tune::TuneAnnotation;

/// Set an annotation on a constant, table, or cell.
/// Key format: `"constant_name"` for scalars, `"table_name:row:col"` for cells.
#[tauri::command]
pub async fn set_annotation(
    state: tauri::State<'_, AppState>,
    key: String,
    text: String,
    tag: Option<String>,
) -> Result<(), String> {
    Ok(state.set_annotation(key, text, tag).await?)
}

#[tauri::command]
pub async fn get_annotation(
    state: tauri::State<'_, AppState>,
    key: String,
) -> Result<Option<TuneAnnotation>, String> {
    Ok(state.get_annotation(key).await?)
}

#[tauri::command]
pub async fn get_table_annotations(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<Vec<(String, TuneAnnotation)>, String> {
    Ok(state.get_table_annotations(table_name).await?)
}

#[tauri::command]
pub async fn delete_annotation(
    state: tauri::State<'_, AppState>,
    key: String,
) -> Result<bool, String> {
    Ok(state.delete_annotation(key).await?)
}

#[tauri::command]
pub async fn get_all_annotations(
    state: tauri::State<'_, AppState>,
) -> Result<std::collections::HashMap<String, TuneAnnotation>, String> {
    Ok(state.get_all_annotations().await?)
}
