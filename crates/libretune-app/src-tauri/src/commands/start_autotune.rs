//! The start_autotune command.
//!
//! The work is in `libretune_backend::start_autotune`.

use crate::state::{AppState, AutoTuneLoadSource};
use libretune_core::autotune::{AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneSettings};

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_autotune(
    state: tauri::State<'_, AppState>,
    table_name: String,
    secondary_table_name: Option<String>,
    load_source: Option<AutoTuneLoadSource>,
    settings: AutoTuneSettings,
    filters: AutoTuneFilters,
    authority_limits: AutoTuneAuthorityLimits,
    target_afr_table_name: Option<String>,
    lambda_delay_table_name: Option<String>,
    strict_lambda_match: Option<bool>,
) -> Result<(), String> {
    Ok(state
        .start_autotune(
            table_name,
            secondary_table_name,
            load_source,
            settings,
            filters,
            authority_limits,
            target_afr_table_name,
            lambda_delay_table_name,
            strict_lambda_match,
        )
        .await?)
}
