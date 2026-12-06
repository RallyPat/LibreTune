//! Curve get/update commands.
//!
//! The work is in `libretune_session::curve_ops`.

use crate::state::AppState;
use libretune_session::curve_ops::CurveData;

#[tauri::command]
pub async fn get_curve_data(
    state: tauri::State<'_, AppState>,
    curve_name: String,
) -> Result<CurveData, String> {
    Ok(state.get_curve_data(curve_name).await?)
}

/// Updates curve X and/or Y bin values in the tune cache and optionally writes to ECU.
#[tauri::command]
pub async fn update_curve_data(
    state: tauri::State<'_, AppState>,
    curve_name: String,
    y_values: Option<Vec<f64>>,
    x_values: Option<Vec<f64>>,
) -> Result<(), String> {
    Ok(state
        .update_curve_data(curve_name, y_values, x_values)
        .await?)
}
