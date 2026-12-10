//! ECU console (text-command) commands.
//!
//! The work is in `libretune_backend::console`.

use crate::state::AppState;

/// Get the current ECU type (for console and other ECU-specific features).
///
/// Returns the stylized display name: "Speeduino", "rusEFI", "FOME",
/// "epicEFI", "MegaSquirt 2", "MegaSquirt 3", or "Unknown".
#[tauri::command]
pub async fn get_ecu_type(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(state.get_ecu_type().await?)
}

/// Send a console command to the ECU (rusEFI/FOME/epicEFI only).
///
/// For FOME ECUs with `fome_fast_comms_enabled` setting:
/// - Attempts a faster protocol path first (if available)
/// - Falls back to standard console protocol on error
/// - No error propagation for fallback (transparent to user)
///
/// Returns the response from the ECU with trailing whitespace trimmed.
#[tauri::command]
pub async fn send_console_command(
    state: tauri::State<'_, AppState>,
    command: String,
) -> Result<String, String> {
    Ok(state.send_console_command(command).await?)
}

/// Get full console command history.
#[tauri::command]
pub async fn get_console_history(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.get_console_history().await?)
}

/// Clear console command history.
#[tauri::command]
pub async fn clear_console_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.clear_console_history().await?)
}
