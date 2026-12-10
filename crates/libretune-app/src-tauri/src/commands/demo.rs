//! Demo mode Tauri commands.
//!
//! The work is in `libretune_backend::demo`; the bundled demo INI is found by
//! `TauriHost::demo_ini_path`.

use crate::state::AppState;

/// Enable or disable demo mode (simulated ECU for UI testing)
/// When enabled, loads a bundled epicEFI INI and generates simulated sensor data
#[tauri::command]
pub async fn set_demo_mode(state: tauri::State<'_, AppState>, enabled: bool) -> Result<(), String> {
    Ok(state.set_demo_mode(enabled).await?)
}

/// Check if demo mode is currently enabled.
///
/// Demo mode simulates ECU data for testing without a real connection.
///
/// Returns: True if demo mode is active
#[tauri::command]
pub async fn get_demo_mode(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.get_demo_mode().await?)
}
