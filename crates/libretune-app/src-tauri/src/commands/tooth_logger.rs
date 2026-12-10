//! Tooth logging driven by the INI, and for as long as the user wants.
//!
//! The work is in `libretune_backend::tooth_logger`.

use crate::state::AppState;
use libretune_backend::tooth_logger::CaptureStatus;
use libretune_core::ini::diagnostic_logger::DiagnosticLogger;

/// Start a capture and keep reading until `stop_tooth_capture` is called.
///
/// Records arrive in batches on the `tooth-log-records` event.
#[tauri::command]
pub async fn start_tooth_capture(
    state: tauri::State<'_, AppState>,
    logger_name: Option<String>,
    max_seconds: Option<u64>,
) -> Result<CaptureStatus, String> {
    Ok(state.start_tooth_capture(logger_name, max_seconds).await?)
}

/// Ask a running capture to finish. It stops after the read in flight.
#[tauri::command]
pub fn stop_tooth_capture(state: tauri::State<'_, AppState>) -> bool {
    state.stop_tooth_capture()
}

/// What this INI offers, so a UI can present the choice rather than guess.
#[tauri::command]
pub async fn list_diagnostic_loggers(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DiagnosticLogger>, String> {
    Ok(state.list_diagnostic_loggers().await?)
}
