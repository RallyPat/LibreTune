//! Menu tree and searchable index commands.
//!
//! The work is in `libretune_backend::menu`.

use crate::state::AppState;
use libretune_core::ini::Menu;
use std::collections::HashMap;

#[tauri::command]
pub async fn get_menu_tree(
    state: tauri::State<'_, AppState>,
    filter_context: Option<HashMap<String, f64>>,
) -> Result<Vec<Menu>, String> {
    Ok(state.get_menu_tree(filter_context).await?)
}

/// Builds a searchable index of all menu targets and their content.
/// Maps target names to searchable terms (field labels, panel titles, etc.)
/// This enables deep search - finding dialogs by their field contents.
#[tauri::command]
pub async fn get_searchable_index(
    state: tauri::State<'_, AppState>,
) -> Result<HashMap<String, Vec<String>>, String> {
    Ok(state.get_searchable_index().await?)
}
