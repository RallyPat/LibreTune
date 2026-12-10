//! Turning the local MCP server on and off, its port, and its token.
//!
//! The MCP toggle and port are NOT routed through the generic
//! `update_setting` command: flipping them has to reconcile a real socket,
//! and that is async work the batch settings path has no way to await. The
//! Settings dialog calls these directly instead.

use std::sync::Arc;

use serde::Serialize;

use libretune_core::agent::orchestrator::ReadToolExecutor;

use super::handler::ExecutorFactory;
use super::server::{reconcile_mcp_server, regenerate_and_restart, MIN_MCP_PORT};
use super::token::load_or_create_token;
use crate::agent::LiveReadExecutor;
use crate::{Session, SessionResult};

/// Server status for the Settings UI. `port` is the *bound* port while
/// running (meaningful even when the configured port was 0) and 0 when
/// stopped.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpStatus {
    pub running: bool,
    pub port: u16,
}

impl Session {
    /// Build the per-connection executor factory.
    ///
    /// `unit_prefs: None` on purpose — an external agent gets raw ECU units,
    /// not whatever the user happens to have the UI set to. Display
    /// conversion is a human-facing concern, and a silently °F-converted
    /// coolant reading would be worse than useless to a model doing
    /// arithmetic on it.
    fn mcp_executor_factory(self: &Arc<Self>) -> ExecutorFactory {
        let session = Arc::clone(self);
        Arc::new(move || {
            Arc::new(LiveReadExecutor::new(Arc::clone(&session), None)) as Arc<dyn ReadToolExecutor>
        })
    }

    /// Whether the server is running, and on which port.
    pub fn mcp_status(&self) -> McpStatus {
        match self.mcp_server.local_addr() {
            Some(addr) => McpStatus {
                running: true,
                port: addr.port(),
            },
            None => McpStatus {
                running: false,
                port: 0,
            },
        }
    }

    /// Enable or disable the server, persisting the choice and reconciling
    /// the socket in one step.
    ///
    /// A failed reconcile (a taken port, most often) rolls the persisted
    /// setting back — otherwise the app would keep believing MCP is on, retry
    /// the same doomed bind on every launch, and show a checkbox that
    /// disagrees with the status line beside it.
    pub async fn mcp_set_enabled(self: &Arc<Self>, enabled: bool) -> SessionResult<McpStatus> {
        let (previous, port) = self.with_settings(|s| {
            let previous = s.mcp_enabled;
            s.mcp_enabled = enabled;
            (previous, s.mcp_port)
        });

        if let Err(e) = reconcile_mcp_server(
            &self.mcp_server,
            self.mcp_executor_factory(),
            self.app_data_dir(),
            enabled,
            port,
        )
        .await
        {
            self.with_settings(|s| s.mcp_enabled = previous);
            return Err(e.into());
        }
        Ok(self.mcp_status())
    }

    /// Change the listening port. Restarts the server when it is running,
    /// and rolls the setting back if the new port cannot be bound.
    pub async fn mcp_set_port(self: &Arc<Self>, port: u16) -> SessionResult<McpStatus> {
        if port < MIN_MCP_PORT {
            return Err(format!("Port must be {MIN_MCP_PORT} or higher").into());
        }
        let (previous, enabled) = self.with_settings(|s| {
            let previous = s.mcp_port;
            s.mcp_port = port;
            (previous, s.mcp_enabled)
        });

        if let Err(e) = reconcile_mcp_server(
            &self.mcp_server,
            self.mcp_executor_factory(),
            self.app_data_dir(),
            enabled,
            port,
        )
        .await
        {
            self.with_settings(|s| s.mcp_port = previous);
            return Err(e.into());
        }
        Ok(self.mcp_status())
    }

    /// The current bearer token, minting one on first read. It lives next
    /// to `settings.json`.
    pub fn mcp_get_token(&self) -> SessionResult<String> {
        Ok(load_or_create_token(&self.app_data_dir())?)
    }

    /// Mint a fresh token, invalidating the old one immediately.
    pub async fn mcp_regenerate_token(self: &Arc<Self>) -> SessionResult<String> {
        Ok(regenerate_and_restart(
            &self.mcp_server,
            self.mcp_executor_factory(),
            self.app_data_dir(),
        )
        .await?)
    }

    /// Start the server at launch when it was left enabled. A no-op — not an
    /// error — when disabled, which is every default install.
    pub async fn mcp_start_on_boot(self: &Arc<Self>) -> SessionResult<()> {
        let settings = self.load_settings();
        if !settings.mcp_enabled {
            return Ok(());
        }
        Ok(reconcile_mcp_server(
            &self.mcp_server,
            self.mcp_executor_factory(),
            self.app_data_dir(),
            true,
            settings.mcp_port,
        )
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS, TEST_INI};
    use serde_json::{json, Value};

    /// POST one JSON-RPC message to the server and return the reply (the
    /// `data:` line of an event stream, or a JSON body) and the status.
    async fn rpc(
        port: u16,
        token: &str,
        session_id: Option<&str>,
        body: Value,
    ) -> (reqwest::StatusCode, Option<String>, Option<Value>) {
        let mut request = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{port}/mcp"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/json, text/event-stream")
            .json(&body);
        if let Some(id) = session_id {
            request = request.header("mcp-session-id", id);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let id = response
            .headers()
            .get("mcp-session-id")
            .map(|v| v.to_str().unwrap().to_string());
        let text = response.text().await.unwrap();
        // An event stream may open with an empty priming event.
        let reply = text
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .map(str::trim)
            .find(|l| !l.is_empty())
            .or(Some(text.as_str()).filter(|t| t.starts_with('{')))
            .map(|l| serde_json::from_str(l).unwrap());
        (status, id, reply)
    }

    /// Initialize an MCP session and call `tool`; returns its text result.
    async fn call_tool(port: u16, token: &str, tool: &str) -> Value {
        let (status, id, _) = rpc(
            port,
            token,
            None,
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "libretune-test", "version": "0" }
                }
            }),
        )
        .await;
        assert!(status.is_success(), "initialize: {status}");
        let id = id.expect("a session id");
        rpc(
            port,
            token,
            Some(&id),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        let (status, _, reply) = rpc(
            port,
            token,
            Some(&id),
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": tool, "arguments": {} }
            }),
        )
        .await;
        assert!(status.is_success(), "tools/call: {status}");
        let reply = reply.expect("a reply");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    }

    #[tokio::test]
    async fn the_server_is_switched_on_and_off_and_answers_from_the_session() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        assert_eq!(
            session.mcp_status(),
            McpStatus {
                running: false,
                port: 0
            }
        );
        // Any free port, so the test never collides with a real server.
        session.with_settings(|s| s.mcp_port = 0);

        let status = session.mcp_set_enabled(true).await.unwrap();
        assert!(status.running && status.port != 0);
        assert!(session.load_settings().mcp_enabled);

        // The token is minted once and kept next to the settings.
        let token = session.mcp_get_token().unwrap();
        assert_eq!(session.mcp_get_token().unwrap(), token);
        assert!(session.app_data_dir().join("mcp-token").is_file());

        // A tool call reaches the session's own read tools.
        let tables = call_tool(status.port, &token, "list_tables").await;
        assert_eq!(tables, json!({ "tables": [] }));
        let features = call_tool(status.port, &token, "list_features").await;
        assert_eq!(features["features"][0]["name"], "nCylinders");

        // A new token turns the old one away.
        let fresh = session.mcp_regenerate_token().await.unwrap();
        assert_ne!(fresh, token);
        let port = session.mcp_status().port;
        let (status, _, _) = rpc(port, &token, None, json!({})).await;
        assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
        assert_eq!(
            call_tool(port, &fresh, "list_tables").await,
            json!({ "tables": [] })
        );

        let status = session.mcp_set_enabled(false).await.unwrap();
        assert!(!status.running);
        assert!(!session.load_settings().mcp_enabled);
    }

    #[tokio::test]
    async fn a_port_that_cannot_be_used_is_refused_or_rolled_back() {
        let session = Arc::new(Session::for_test());
        assert_eq!(
            session.mcp_set_port(80).await.unwrap_err().to_string(),
            "Port must be 1024 or higher"
        );

        // Something else holds this port.
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = taken.local_addr().unwrap().port();
        session.with_settings(|s| s.mcp_port = busy);
        assert!(session.mcp_set_enabled(true).await.is_err());
        assert!(!session.load_settings().mcp_enabled);
        assert!(!session.mcp_status().running);

        // Off, a port change is only saved; on, a busy port is rolled back.
        session.with_settings(|s| s.mcp_port = 0);
        assert!(!session.mcp_set_port(busy).await.unwrap().running);
        assert_eq!(session.load_settings().mcp_port, busy);
        session.with_settings(|s| s.mcp_port = 0);
        session.mcp_set_enabled(true).await.unwrap();
        assert!(session.mcp_set_port(busy).await.is_err());
        assert_eq!(session.load_settings().mcp_port, 0);
        session.mcp_set_enabled(false).await.unwrap();
    }

    #[tokio::test]
    async fn the_server_starts_at_launch_only_if_it_was_left_on() {
        let session = Arc::new(Session::for_test());
        session.mcp_start_on_boot().await.unwrap();
        assert!(!session.mcp_status().running);

        session.with_settings(|s| {
            s.mcp_enabled = true;
            s.mcp_port = 0;
        });
        session.mcp_start_on_boot().await.unwrap();
        assert!(session.mcp_status().running);
        session.mcp_set_enabled(false).await.unwrap();
    }
}
