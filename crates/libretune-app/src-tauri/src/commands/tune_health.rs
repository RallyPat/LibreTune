//! Tune anomaly detection, health scoring, predicted-fill, and dyno overlay commands.
//!
//! The work is in `libretune_backend::tune_health`.

use crate::state::AppState;

/// Get predicted VE table fill values for low-coverage cells.
#[tauri::command]
pub async fn get_predicted_fills(
    state: tauri::State<'_, AppState>,
    table_name: String,
    min_confidence: Option<f64>,
    min_hit_count: Option<u32>,
) -> Result<Vec<libretune_core::autotune::predictor::PredictedCell>, String> {
    Ok(state
        .get_predicted_fills(table_name, min_confidence, min_hit_count)
        .await?)
}

/// Detect anomalies in a VE/fuel table.
#[tauri::command]
pub async fn get_tune_anomalies(
    state: tauri::State<'_, AppState>,
    table_name: String,
    outlier_sigma: Option<f64>,
) -> Result<Vec<libretune_core::autotune::anomaly::TuneAnomaly>, String> {
    Ok(state.get_tune_anomalies(table_name, outlier_sigma).await?)
}

/// Get a tune health report scoring the VE table by region.
#[tauri::command]
pub async fn get_tune_health_report(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<libretune_core::autotune::health::TuneHealthReport, String> {
    Ok(state.get_tune_health_report(table_name).await?)
}

/// Map dyno data onto a table for overlay visualization.
#[tauri::command]
pub async fn get_dyno_table_overlay(
    state: tauri::State<'_, AppState>,
    table_name: String,
    dyno_run: libretune_core::datalog::dyno::DynoRun,
) -> Result<libretune_core::datalog::dyno::DynoTableOverlay, String> {
    Ok(state.get_dyno_table_overlay(table_name, dyno_run).await?)
}
