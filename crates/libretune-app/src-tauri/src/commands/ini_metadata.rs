//! INI / protocol metadata Tauri commands.
//!
//! The work is in `libretune_session::ini_metadata`.

use crate::state::AppState;
use libretune_core::ini::{IniCapabilities, VeAnalyzeConfig};
use libretune_session::ini_metadata::{ProtocolCapabilities, ProtocolDefaults};

/// Get protocol timing defaults from the loaded INI definition.
#[tauri::command]
pub async fn get_protocol_defaults(
    state: tauri::State<'_, AppState>,
) -> Result<ProtocolDefaults, String> {
    Ok(state.get_protocol_defaults().await?)
}

/// Return derived protocol capabilities from the loaded INI definition.
#[tauri::command]
pub async fn get_protocol_capabilities(
    state: tauri::State<'_, AppState>,
) -> Result<ProtocolCapabilities, String> {
    Ok(state.get_protocol_capabilities().await?)
}

/// Return the parsed [VeAnalyze] configuration if present.
#[tauri::command]
pub async fn get_ve_analyze_config(
    state: tauri::State<'_, AppState>,
) -> Result<Option<VeAnalyzeConfig>, String> {
    Ok(state.get_ve_analyze_config().await?)
}

/// Return INI-derived feature capabilities for UI gating.
#[tauri::command]
pub async fn get_ini_capabilities(
    state: tauri::State<'_, AppState>,
) -> Result<IniCapabilities, String> {
    Ok(state.get_ini_capabilities().await?)
}
