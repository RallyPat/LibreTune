//! Offline log analysis: run a recorded drive through AutoTune.
//!
//! The work is in `libretune_session::analyse_log`.

use crate::state::AppState;
use libretune_core::autotune::replay::{LogChannels, ReplayConfig, ReplayReport};
use libretune_session::analyse_log::LogColumnMap;

#[tauri::command]
pub async fn analyse_log(
    state: tauri::State<'_, AppState>,
    table_name: String,
    log: LogChannels,
    config: ReplayConfig,
    target_afr_table_name: Option<String>,
    lambda_delay_table_name: Option<String>,
) -> Result<ReplayReport, String> {
    Ok(state
        .analyse_log(
            table_name,
            log,
            config,
            target_afr_table_name,
            lambda_delay_table_name,
        )
        .await?)
}

/// Stream a `.ltlog` and run AutoTune on it. Only the named columns are
/// kept in RAM — not the whole 100-channel file.
#[tauri::command]
pub async fn analyse_log_file(
    state: tauri::State<'_, AppState>,
    path: String,
    table_name: String,
    columns: LogColumnMap,
    config: ReplayConfig,
    target_afr_table_name: Option<String>,
    lambda_delay_table_name: Option<String>,
) -> Result<ReplayReport, String> {
    Ok(state
        .analyse_log_file(
            path,
            table_name,
            columns,
            config,
            target_afr_table_name,
            lambda_delay_table_name,
        )
        .await?)
}
