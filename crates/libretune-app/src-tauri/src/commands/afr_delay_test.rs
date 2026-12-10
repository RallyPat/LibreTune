//! Automated AFR transport-delay measurement.
//!
//! The work is in `libretune_backend::afr_delay_test`.

use crate::state::AppState;
use libretune_core::autotune::delay_measure::DelayTable;

/// Request that a running test stop. The current step is restored before the
/// run ends.
#[tauri::command]
pub async fn abort_afr_delay_test(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.abort_afr_delay_test().await?)
}

/// Run an automated series of enrichment steps.
///
/// `step_percent` is clamped to 3..=20 % and forced positive. `hold_ms` is how long the enrichment is applied;
/// `settle_ms` is the pause afterwards for the mixture to return to baseline
/// before the next step.
///
/// Each step now also measures the AFR transport delay: a short pre-roll
/// establishes the baseline, the hold window is sampled live, and the edge is
/// extracted by `detect_delay`. Successful measurements accumulate into the
/// session's rpm×load delay table ([`get_afr_delay_table`]).
#[tauri::command]
pub async fn run_afr_delay_test(
    state: tauri::State<'_, AppState>,
    step_percent: f64,
    hold_ms: u64,
    settle_ms: u64,
    repeats: u32,
) -> Result<String, String> {
    Ok(state
        .run_afr_delay_test(step_percent, hold_ms, settle_ms, repeats)
        .await?)
}

/// The session's accumulated rpm×load delay table, aggregated from every
/// successful step measurement since the last clear.
#[tauri::command]
pub async fn get_afr_delay_table(state: tauri::State<'_, AppState>) -> Result<DelayTable, String> {
    Ok(state.get_afr_delay_table().await?)
}

/// Discard all accumulated delay measurements (e.g. after exhaust or sensor
/// changes that invalidate the map).
#[tauri::command]
pub async fn clear_afr_delay_samples(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.clear_afr_delay_samples().await?)
}
