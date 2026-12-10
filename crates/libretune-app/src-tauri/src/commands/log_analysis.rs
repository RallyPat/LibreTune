//! Offline log analysis: distributions, X-Y scatters and expression filters
//! over a recorded log.
//!
//! The work is in `libretune_backend::log_analysis`.

use crate::state::AppState;
use libretune_backend::log_analysis::{LogAnalysis, LogAnalysisRequest};

/// Analyse a saved log file.
///
/// `path` goes through the same fence as every other webview-supplied path:
/// it must be absolute, contain no `..`, and sit under the user's projects,
/// Documents, Downloads, Desktop or app-data folder.
///
/// The request is validated against the log's channel list BEFORE the file is
/// read, so a filter that names a channel the log does not have fails at once
/// with that name, instead of reading a large file first or, worse,
/// silently selecting nothing.
#[tauri::command]
pub async fn analyse_datalog(
    state: tauri::State<'_, AppState>,
    path: String,
    request: LogAnalysisRequest,
) -> Result<LogAnalysis, String> {
    Ok(state.analyse_datalog(path, request).await?)
}
