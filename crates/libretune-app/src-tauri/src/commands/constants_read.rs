//! Constant read commands (metadata + values).
//!
//! The work is in `libretune_session::constants_read`.

use crate::state::AppState;
use libretune_session::types::ConstantInfo;

/// Retrieves constant metadata from the INI definition.
///
/// Gets information about a constant including its type, units, min/max,
/// bit options (for dropdown fields), and visibility conditions.
///
/// # Arguments
/// * `name` - Constant name from INI definition
///
/// Returns: ConstantInfo with metadata for UI rendering
#[tauri::command]
pub async fn get_constant(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<ConstantInfo, String> {
    Ok(state.get_constant(name).await?)
}

/// Retrieves a string constant's current value.
///
/// # Arguments
/// * `name` - String constant name from INI definition
///
/// Returns: The string value
#[tauri::command]
pub async fn get_constant_string_value(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<String, String> {
    Ok(state.get_constant_string_value(name).await?)
}

/// Retrieves a numeric constant's current value.
///
/// Reads from tune file (offline) or ECU memory (online). For PC variables,
/// reads from local cache. Handles bit-field extraction automatically.
///
/// # Arguments
/// * `name` - Constant name from INI definition
///
/// Returns: Current value in display units (scaled/translated)
#[tauri::command]
pub async fn get_constant_value(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<f64, String> {
    Ok(state.get_constant_value(name).await?)
}
