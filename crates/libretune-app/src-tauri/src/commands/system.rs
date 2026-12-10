//! System / environment Tauri commands.
//!
//! The build info is the app's own; serial port listing is in
//! `libretune_backend::system`.

use crate::state::AppState;
use libretune_backend::system::SerialPortEntry;
use serde::Serialize;

#[derive(Serialize)]
pub struct BuildInfo {
    pub version: String,
    pub build_id: String,
}

/// Get application build information (version + nightly build ID).
#[tauri::command]
pub fn get_build_info(app: tauri::AppHandle) -> BuildInfo {
    let version = app.package_info().version.to_string();
    let build_id = option_env!("LIBRETUNE_BUILD_ID")
        .unwrap_or("unknown")
        .to_string();
    BuildInfo { version, build_id }
}

/// Lists serial ports. `probe` (default true) open-checks Windows ghost COMs
/// for the picker; auto-connect passes false so a new port is seen immediately.
#[tauri::command]
pub async fn get_serial_ports(
    state: tauri::State<'_, AppState>,
    probe: Option<bool>,
) -> Result<Vec<String>, String> {
    Ok(state.get_serial_ports(probe).await?)
}

/// Lists serial ports with their transport, for the connection picker.
#[tauri::command]
pub async fn get_serial_ports_detailed(
    state: tauri::State<'_, AppState>,
    probe: Option<bool>,
) -> Result<Vec<SerialPortEntry>, String> {
    Ok(state.get_serial_ports_detailed(probe).await?)
}
