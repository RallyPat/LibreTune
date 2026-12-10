//! Dyno (chassis dynamometer) Tauri commands.
//!
//! The work is in `libretune_backend::dyno`.

use crate::state::AppState;
use libretune_core::datalog::dyno::{DynoComparison, DynoRun};

/// Load a dyno CSV file and return the parsed run data
#[tauri::command]
pub async fn load_dyno_run(
    state: tauri::State<'_, AppState>,
    path: String,
    name: String,
) -> Result<DynoRun, String> {
    Ok(state.load_dyno_run(path, name).await?)
}

/// Detect CSV column headers for dyno import
#[tauri::command]
pub async fn detect_dyno_headers(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<String>, String> {
    Ok(state.detect_dyno_headers(path).await?)
}

/// Compare two dyno runs
#[tauri::command]
pub async fn compare_dyno_runs(
    state: tauri::State<'_, AppState>,
    run_a: DynoRun,
    run_b: DynoRun,
) -> Result<DynoComparison, String> {
    Ok(state.compare_dyno_runs(run_a, run_b).await?)
}
