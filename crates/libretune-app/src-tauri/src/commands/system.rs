//! System / environment Tauri commands.
//!
//! Exposes lightweight info commands like build version and serial port
//! enumeration that don't fit any specific domain.

use libretune_core::protocol::serial::{list_ports, list_ports_unprobed, PortKind};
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
pub async fn get_serial_ports(probe: Option<bool>) -> Result<Vec<String>, String> {
    let ports = if probe.unwrap_or(true) {
        list_ports()
    } else {
        list_ports_unprobed()
    };
    Ok(ports.into_iter().map(|p| p.name).collect())
}

/// One serial port with its transport, for the connection picker.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortEntry {
    pub name: String,
    /// How the OS reports the port is attached: "usb", "bluetooth", "pci" or
    /// "unknown". Bluetooth needs pairing first and has less steady latency
    /// than USB, so the picker labels those ports.
    pub kind: PortKind,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

/// Lists serial ports with their transport. `probe` behaves as in
/// [`get_serial_ports`].
///
/// A separate command rather than a change to `get_serial_ports`: several
/// callers (auto-connect, reconnect, the wizards) only want port names, and
/// their `Vec<String>` contract should not break.
#[tauri::command]
pub async fn get_serial_ports_detailed(
    probe: Option<bool>,
) -> Result<Vec<SerialPortEntry>, String> {
    let ports = if probe.unwrap_or(true) {
        list_ports()
    } else {
        list_ports_unprobed()
    };
    Ok(ports
        .into_iter()
        .map(|p| SerialPortEntry {
            name: p.name,
            kind: p.kind,
            manufacturer: p.manufacturer,
            product: p.product,
        })
        .collect())
}
