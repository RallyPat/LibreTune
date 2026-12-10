//! save_tune and save_tune_as commands (extracted from lib.rs).
//!
//! The work is in `libretune_backend::save_tune`.

use crate::state::AppState;

#[tauri::command]
pub async fn save_tune(
    state: tauri::State<'_, AppState>,
    path: Option<String>,
) -> Result<String, String> {
    Ok(state.save_tune(path).await?)
}

/// Saves the current tune to a specified path.
///
/// Wrapper around save_tune with a required path argument.
///
/// # Arguments
/// * `path` - File path for saving the tune
///
/// Returns: The path where the tune was saved
#[tauri::command]
pub async fn save_tune_as(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    Ok(state.save_tune_as(path).await?)
}
