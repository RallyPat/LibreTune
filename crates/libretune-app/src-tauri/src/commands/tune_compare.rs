//! Cross-file tune comparison and merge Tauri commands.
//!
//! The work is in `libretune_backend::tune_compare`.

use crate::state::AppState;
use libretune_core::tune::TuneDiff;

/// Compare two tune files (from disk) and return detailed diff
#[tauri::command]
pub async fn compare_tune_files(
    state: tauri::State<'_, AppState>,
    path_a: String,
    path_b: String,
) -> Result<TuneDiff, String> {
    Ok(state.compare_tune_files(path_a, path_b).await?)
}

/// Merge selected constants from another tune file into the current tune
#[tauri::command]
pub async fn merge_from_tune(
    state: tauri::State<'_, AppState>,
    source_path: String,
    constant_names: Vec<String>,
) -> Result<usize, String> {
    Ok(state.merge_from_tune(source_path, constant_names).await?)
}
