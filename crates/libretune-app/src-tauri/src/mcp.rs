//! Tauri commands for the local MCP server (read-only tune tools for
//! external agents).
//!
//! The work is in `libretune_backend::mcp`.

use crate::state::AppState;
use libretune_backend::mcp::control::McpStatus;

#[tauri::command]
pub async fn mcp_status(state: tauri::State<'_, AppState>) -> Result<McpStatus, String> {
    Ok(state.mcp_status())
}

/// Enable or disable the server; a failed start rolls the setting back.
#[tauri::command]
pub async fn mcp_set_enabled(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<McpStatus, String> {
    Ok(state.mcp_set_enabled(enabled).await?)
}

/// Change the listening port; a port that cannot be bound rolls it back.
#[tauri::command]
pub async fn mcp_set_port(
    state: tauri::State<'_, AppState>,
    port: u16,
) -> Result<McpStatus, String> {
    Ok(state.mcp_set_port(port).await?)
}

/// The current bearer token, minting one on first read.
#[tauri::command]
pub async fn mcp_get_token(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(state.mcp_get_token()?)
}

/// Mint a fresh token, invalidating the old one immediately.
#[tauri::command]
pub async fn mcp_regenerate_token(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(state.mcp_regenerate_token().await?)
}
