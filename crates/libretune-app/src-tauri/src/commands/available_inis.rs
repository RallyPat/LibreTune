//! get_available_inis command (extracted from lib.rs).
//!
//! The work is in `libretune_backend::available_inis`.

use crate::state::AppState;

/// Lists all available ECU INI definition files in the definitions directory.
///
/// Scans the app's definitions directory for .ini files that describe ECU protocols.
///
/// Returns: Sorted vector of INI filenames
#[tauri::command]
pub async fn get_available_inis(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.get_available_inis().await?)
}
