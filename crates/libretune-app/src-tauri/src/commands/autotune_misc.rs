//! Misc AutoTune commands (stop, recommendations, heatmap, send/burn, lock/unlock).
//!
//! The work is in `libretune_session::autotune_misc`.

use crate::state::AppState;
use libretune_session::autotune_misc::{AutoTuneHeatEntry, AutotuneStatus};

#[tauri::command]
pub async fn get_autotune_status(
    state: tauri::State<'_, AppState>,
) -> Result<AutotuneStatus, String> {
    Ok(state.get_autotune_status().await?)
}

#[tauri::command]
pub async fn stop_autotune(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.stop_autotune().await?)
}

/// Retrieves current AutoTune recommendations.
///
/// Returns all accumulated VE correction recommendations with their
/// confidence weights (hit counts).
///
/// Returns: Vector of recommendations per cell
#[tauri::command]
pub async fn get_autotune_recommendations(
    state: tauri::State<'_, AppState>,
    table_name: Option<String>,
) -> Result<Vec<libretune_core::autotune::AutoTuneRecommendation>, String> {
    Ok(state.get_autotune_recommendations(table_name).await?)
}

/// Retrieves AutoTune heatmap data for visualization.
///
/// Returns per-cell data for rendering coverage and change heatmaps.
///
/// Returns: Vector of heatmap entries with weighting and change magnitude
#[tauri::command]
pub async fn get_autotune_heatmap(
    state: tauri::State<'_, AppState>,
    table_name: Option<String>,
) -> Result<Vec<AutoTuneHeatEntry>, String> {
    Ok(state.get_autotune_heatmap(table_name).await?)
}

/// Applies AutoTune recommendations to the VE table.
///
/// Writes the recommended VE corrections to the target table,
/// updating both tune cache and ECU memory.
///
/// # Arguments
/// * `table_name` - Target VE table name
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn send_autotune_recommendations(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<(), String> {
    Ok(state.send_autotune_recommendations(table_name).await?)
}

/// Burns the AutoTune recommendations to ECU flash memory.
///
/// Permanently saves the current table values (including any AutoTune
/// changes) to non-volatile ECU memory.
///
/// # Arguments
/// * `table_name` - Target table to burn
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn burn_autotune_recommendations(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<(), String> {
    Ok(state.burn_autotune_recommendations(table_name).await?)
}

/// Locks specific cells from AutoTune updates.
///
/// Prevents AutoTune from modifying the specified cells during
/// data collection and recommendation generation.
///
/// # Arguments
/// * `cells` - Vector of (x, y) cell coordinates to lock
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn lock_autotune_cells(
    state: tauri::State<'_, AppState>,
    cells: Vec<(usize, usize)>,
    table_name: Option<String>,
) -> Result<(), String> {
    Ok(state.lock_autotune_cells(cells, table_name).await?)
}

/// Unlocks previously locked AutoTune cells.
///
/// # Arguments
/// * `cells` - Vector of (x, y) cell coordinates to unlock
///
/// Returns: Nothing on success
#[tauri::command]
pub async fn unlock_autotune_cells(
    state: tauri::State<'_, AppState>,
    cells: Vec<(usize, usize)>,
    table_name: Option<String>,
) -> Result<(), String> {
    Ok(state.unlock_autotune_cells(cells, table_name).await?)
}
