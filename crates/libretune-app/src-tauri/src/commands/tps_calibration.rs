//! TPS calibration commands.
//!
//! The work is in `libretune_backend::tps_calibration`.

use crate::state::AppState;
use libretune_backend::tps_calibration::TpsCalibrationInfo;

/// Resolve the INI-declared names and current values for the TPS calibration
/// dialog. Read-only; reads current values from the loaded tune (already
/// synced while connected), so no extra ECU traffic.
#[tauri::command]
pub async fn get_tps_calibration_info(
    state: tauri::State<'_, AppState>,
) -> Result<TpsCalibrationInfo, String> {
    Ok(state.get_tps_calibration_info().await?)
}

/// Write the captured endpoints. Sanity is checked here as well as in the
/// dialog, so a stale UI can never write an inverted or implausible span.
/// Goes through `update_constant_internal` — the same path a manual field
/// edit uses.
#[tauri::command]
pub async fn write_tps_calibration(
    state: tauri::State<'_, AppState>,
    min_constant: String,
    min_value: f64,
    max_constant: String,
    max_value: f64,
) -> Result<(), String> {
    Ok(state
        .write_tps_calibration(min_constant, min_value, max_constant, max_value)
        .await?)
}
