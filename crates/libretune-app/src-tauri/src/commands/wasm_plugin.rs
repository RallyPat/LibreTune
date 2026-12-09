//! WASM plugin Tauri commands.
//!
//! The work is in `libretune_session::wasm_plugin`.

use crate::state::AppState;
use libretune_session::wasm_plugin::{WasmPluginExecutionResult, WasmPluginInfo};

/// Load a WASM plugin from a .wasm file.
///
/// # Arguments
/// * `path` - Path to the .wasm plugin file
/// * `manifest_json` - JSON string with plugin manifest (the permissions the
///   plugin is *requesting*)
/// * `approved_permissions` - The permission names the user actually
///   approved (e.g. via a consent dialog listing the manifest's request).
///   Only permissions present in both this list and the manifest are
///   granted — a manifest can never self-grant a permission the user didn't
///   check.
///
/// Returns: Plugin name on success
#[tauri::command]
pub async fn load_wasm_plugin(
    state: tauri::State<'_, AppState>,
    path: String,
    manifest_json: String,
    approved_permissions: Vec<String>,
) -> Result<String, String> {
    Ok(state
        .load_wasm_plugin(path, manifest_json, approved_permissions)
        .await?)
}

/// Unload a WASM plugin by name.
#[tauri::command]
pub async fn unload_wasm_plugin(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    Ok(state.unload_wasm_plugin(name).await?)
}

/// List all loaded WASM plugins with their info.
#[tauri::command]
pub async fn list_wasm_plugins(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<WasmPluginInfo>, String> {
    Ok(state.list_wasm_plugins().await?)
}

/// Execute a WASM plugin by name against a fresh snapshot of current
/// tune/table/channel data. Any `set_constant` proposal the plugin made
/// (only reachable if `WriteConstants` was granted at load time) is applied
/// afterward via the same [`libretune_session::Session::update_constant`]
/// path a user-driven edit takes; `execute_action` proposals are returned
/// unapplied.
#[tauri::command]
pub async fn execute_wasm_plugin(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<WasmPluginExecutionResult, String> {
    Ok(state.execute_wasm_plugin(name).await?)
}

/// Get info about a specific WASM plugin.
#[tauri::command]
pub async fn get_wasm_plugin_info(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<WasmPluginInfo, String> {
    Ok(state.get_wasm_plugin_info(name).await?)
}
