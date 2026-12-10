//! Adaptive timing Tauri commands.
//!
//! The work is in `libretune_backend::adaptive_timing`.

use crate::state::AppState;
use libretune_backend::adaptive_timing::AdaptiveTimingStats;

/// Enable adaptive timing (experimental feature that dynamically adjusts communication speed)
#[tauri::command]
pub async fn enable_adaptive_timing(
    state: tauri::State<'_, AppState>,
    multiplier: Option<f32>,
    min_timeout_ms: Option<u32>,
    max_timeout_ms: Option<u32>,
) -> Result<AdaptiveTimingStats, String> {
    Ok(state
        .enable_adaptive_timing(multiplier, min_timeout_ms, max_timeout_ms)
        .await?)
}

/// Disable adaptive timing (return to INI-specified timing)
#[tauri::command]
pub async fn disable_adaptive_timing(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.disable_adaptive_timing().await?)
}

/// Get adaptive timing statistics
#[tauri::command]
pub async fn get_adaptive_timing_stats(
    state: tauri::State<'_, AppState>,
) -> Result<AdaptiveTimingStats, String> {
    Ok(state.get_adaptive_timing_stats().await?)
}
