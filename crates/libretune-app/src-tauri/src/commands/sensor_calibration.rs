//! Sensor calibration commands (Speeduino calibration space).
//!
//! The work is in `libretune_backend::sensor_calibration`.

use crate::state::AppState;
use libretune_backend::sensor_calibration::{
    AfrCurve, CalibrationBinsInfo, CalibrationPresets, CalibrationWriteResult,
};

#[tauri::command]
pub async fn get_temperature_calibration_bins(
    state: tauri::State<'_, AppState>,
) -> Result<CalibrationBinsInfo, String> {
    Ok(state.get_temperature_calibration_bins().await?)
}

/// List the calibration presets the loaded INI declares.
///
/// Read from the INI's `[ReferenceTables]` blocks rather than hardcoded, so a
/// different Speeduino build — or a MegaSquirt INI, which declares different
/// tables entirely — brings its own list.
#[tauri::command]
pub async fn list_calibration_presets(
    state: tauri::State<'_, AppState>,
) -> Result<CalibrationPresets, String> {
    Ok(state.list_calibration_presets().await?)
}

/// Evaluate an INI preset, or a two-point custom linear calibration, into a
/// previewable curve. Exactly one of `preset` / `linear` should be given.
#[tauri::command]
pub async fn preview_afr_calibration(
    state: tauri::State<'_, AppState>,
    preset: Option<String>,
    linear: Option<((f64, f64), (f64, f64))>,
    correction: Option<Vec<(f64, f64)>>,
) -> Result<AfrCurve, String> {
    Ok(state
        .preview_afr_calibration(preset, linear, correction)
        .await?)
}

/// Write the 1024-entry O2/AFR transfer curve (AFR per 10-bit ADC count).
///
/// The write is followed by a CRC read-back on the CRC protocol, so the
/// returned `verified` flag means the ECU's stored table really matches what
/// was sent — not merely that the frames were acknowledged.
#[tauri::command]
pub async fn write_afr_calibration(
    state: tauri::State<'_, AppState>,
    afr_values: Vec<f64>,
    transfer_function: Option<String>,
) -> Result<CalibrationWriteResult, String> {
    Ok(state
        .write_afr_calibration(afr_values, transfer_function)
        .await?)
}

/// Write a 32-point CLT or IAT calibration curve to the ECU.
///
/// `temps_c` are °C at the bins reported by
/// [`get_temperature_calibration_bins`].
#[tauri::command]
pub async fn write_temperature_calibration(
    state: tauri::State<'_, AppState>,
    sensor: String,
    temps_c: Vec<f64>,
) -> Result<CalibrationWriteResult, String> {
    Ok(state.write_temperature_calibration(sensor, temps_c).await?)
}

/// Build a 32-point temperature curve from three (temperature °C,
/// resistance Ω) points and a bias resistor, sampled at the bins this
/// connection's protocol will use.
///
/// This is the back end for the thermistor wizard: its Steinhart–Hart fit and
/// the firmware's bin assignment have to agree, or the curve is written to
/// the wrong ADC points.
#[tauri::command]
pub async fn build_thermistor_curve(
    state: tauri::State<'_, AppState>,
    bias_resistor: f64,
    points: Vec<(f64, f64)>,
) -> Result<Vec<f64>, String> {
    Ok(state.build_thermistor_curve(bias_resistor, points).await?)
}
