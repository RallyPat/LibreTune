//! Pre-start checks, surfaced to the user before a session is wasted.
//!
//! The work is in `libretune_session::autotune_preflight`.

use crate::state::AppState;
use libretune_core::autotune::{AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneSettings};
use libretune_session::autotune_preflight::PreflightReport;

/// Check a session before starting it.
///
/// Takes the same arguments `start_autotune` will, so what is checked is what
/// will run - a preflight against different values would be worse than none.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn preflight_autotune(
    state: tauri::State<'_, AppState>,
    table_name: String,
    settings: AutoTuneSettings,
    filters: AutoTuneFilters,
    authority_limits: AutoTuneAuthorityLimits,
    target_afr_table_name: Option<String>,
    lambda_delay_table_name: Option<String>,
    will_write_to_ecu: Option<bool>,
) -> Result<PreflightReport, String> {
    Ok(state
        .preflight_autotune(
            table_name,
            settings,
            filters,
            authority_limits,
            target_afr_table_name,
            lambda_delay_table_name,
            will_write_to_ecu,
        )
        .await?)
}

/// Save the delay model fitted from this session's measurements into the
/// project, so later sessions inherit it without re-running the test.
///
/// The delay is a property of the exhaust and the sensor's position in it. It
/// does not change between drives, and asking for it to be re-measured every
/// session is why the setting sat at a useless default: the cost of getting it
/// right was paid over and over, so it was not paid at all.
#[tauri::command]
pub async fn save_delay_model(
    state: tauri::State<'_, AppState>,
    model: Option<libretune_core::autotune::delay_measure::FlowDelayFit>,
) -> Result<String, String> {
    Ok(state.save_delay_model(model).await?)
}
