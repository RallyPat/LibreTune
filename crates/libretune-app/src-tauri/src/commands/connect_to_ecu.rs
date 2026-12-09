//! connect_to_ecu command.
//!
//! The work is in `libretune_session::connect_to_ecu`.

use crate::{AppState, ConnectResult};

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn connect_to_ecu(
    state: tauri::State<'_, AppState>,
    port_name: String,
    baud_rate: u32,
    timeout_ms: Option<u64>,
    runtime_packet_mode: Option<String>,
    connection_type: Option<String>,
    tcp_host: Option<String>,
    tcp_port: Option<u16>,
) -> Result<ConnectResult, String> {
    Ok(state
        .connect_to_ecu(
            port_name,
            baud_rate,
            timeout_ms,
            runtime_packet_mode,
            connection_type,
            tcp_host,
            tcp_port,
        )
        .await?)
}
