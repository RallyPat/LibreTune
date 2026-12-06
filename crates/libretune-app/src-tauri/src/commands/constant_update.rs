//! Update constant value command.
//!
//! The work is in `libretune_session::constant_update`.

use crate::state::AppState;

#[tauri::command]
pub async fn update_constant(
    state: tauri::State<'_, AppState>,
    name: String,
    value: f64,
) -> Result<(), String> {
    Ok(state.update_constant(name, value).await?)
}

/// Write an array-valued constant, e.g. `taeBins` or `taeRates`.
///
/// Curves go through `update_curve_data`, but not every array is a curve: the
/// accel-enrichment bins and rates are plain array constants, so there was no
/// exposed way to write them at all and they could only be edited by hand in
/// another tool.
#[tauri::command]
pub async fn update_constant_array(
    state: tauri::State<'_, AppState>,
    name: String,
    values: Vec<f64>,
) -> Result<(), String> {
    Ok(state.update_constant_array(name, values).await?)
}
