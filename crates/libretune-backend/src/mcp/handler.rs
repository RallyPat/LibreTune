//! MCP protocol handler: maps LibreTune's agent read-tool catalogue onto
//! rmcp's [`ServerHandler`].
//!
//! This module owns the protocol translation only — no sockets, no HTTP
//! (that is [`super::server`]), and no tune knowledge (that is
//! [`libretune_core::agent`] and the backend's [`ReadToolExecutor`]).
//!
//! The handler is deliberately built over an `Arc<dyn ReadToolExecutor>`
//! rather than the backend itself: the executor trait is the same seam the
//! in-app assistant already runs through, so the MCP surface can never
//! drift from what the assistant sees, and the tests below can drive the
//! whole handler with a stub executor instead of a live app.
//!
//! ## Scope: reading, and one proposal
//! The assistant's read tools and its Lua read tools are listed and
//! dispatched. The one tool that isn't reading is `propose_lua_script`, and
//! only while the executor offers it (the user's setting, see
//! [`super::control`]): the script waits in the app's Lua tab for the user to
//! accept, and nothing here writes to the ECU. The other `propose_*` tools
//! are withheld: their review queue belongs to the assistant's chat.
//! Withholding is a stronger guarantee than a client-side prompt: a call by
//! name is refused too.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::{Map as JsonMap, Value as Json};

use libretune_core::agent::orchestrator::ReadToolExecutor;
use libretune_core::agent::tools::{self, tool_names::PROPOSE_LUA_SCRIPT};

/// Builds the executor that serves one MCP session. A factory rather than a
/// shared instance so each session reads through a freshly-resolved view of
/// app state, matching how `agent_send_message` builds one per turn.
pub type ExecutorFactory = Arc<dyn Fn() -> Arc<dyn ReadToolExecutor> + Send + Sync>;

/// The contract shown to the connecting agent. Adapted from the in-app
/// assistant's framing: an MCP client's model never sees LibreTune's UI, so
/// the "you cannot apply anything" rule has to be stated here or the model
/// will assume otherwise.
const MCP_INSTRUCTIONS: &str = "LibreTune's tools to inspect a tune. \
     All numeric analysis must come from these tools — never invent or \
     compute tuning numbers yourself. You can NOT change the tune, apply \
     edits, or burn to the ECU: no write tools are offered here. To change \
     anything, the user must use LibreTune's own AI assistant or edit \
     manually — say so rather than claiming a change was made. For a Lua \
     script, read read_lua_context and read_lua_reference first, use only \
     functions the reference lists, and run check_lua_script. If \
     propose_lua_script is offered, it puts the script in LibreTune's editor \
     for the user to accept or reject; only the user sends it to the ECU, so \
     never say it is running. If a tool \
     returns an object with an `error` field, report that reason honestly \
     instead of guessing at the answer.";

/// One MCP server session over LibreTune's tools.
pub struct LibreTuneMcp {
    executor: ExecutorFactory,
}

impl LibreTuneMcp {
    pub fn new(executor: ExecutorFactory) -> Self {
        Self { executor }
    }

    /// The tools offered now, in rmcp's shape. A plain inherent method (not
    /// the trait method) so tests can call it without constructing rmcp's
    /// `RequestContext`, which has no public constructor outside a real
    /// transport.
    pub(crate) fn offered_tools(&self) -> Vec<Tool> {
        let executor = (self.executor)();
        tools::catalogue()
            .into_iter()
            .chain(tools::lua_catalogue())
            .filter(|def| {
                may_offer(&def.name)
                    && (def.name != PROPOSE_LUA_SCRIPT || executor.handles(PROPOSE_LUA_SCRIPT))
            })
            .map(to_rmcp_tool)
            .collect()
    }

    /// Run one tool call. Never returns `Err`: a refused or failed tool is
    /// *data* for the calling model (MCP's tool-level error), not a
    /// JSON-RPC protocol fault.
    pub(crate) async fn dispatch(
        &self,
        name: &str,
        arguments: Option<JsonMap<String, Json>>,
    ) -> CallToolResult {
        if !may_offer(name) {
            return tool_error(format!(
                "unknown tool '{name}' — this server can't change the tune"
            ));
        }

        let executor = (self.executor)();
        if name == PROPOSE_LUA_SCRIPT && !executor.handles(name) {
            return tool_error(
                "the user hasn't allowed proposals: that needs \"Propose configuration \
                 changes\" in LibreTune's Settings › AI Assistant. Show them the script instead"
                    .into(),
            );
        }
        if !executor.handles(name) {
            return tool_error(format!("tool '{name}' is not available right now"));
        }

        let args = Json::Object(arguments.unwrap_or_default()).to_string();
        to_call_result(executor.execute(name, &args).await)
    }
}

/// The tools this server may offer at all.
fn may_offer(name: &str) -> bool {
    tools::is_read_tool(name) || tools::is_lua_read_tool(name) || name == PROPOSE_LUA_SCRIPT
}

/// A tool-level MCP error carrying `message` as plain text.
fn tool_error(message: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message)])
}

/// Turn the executor's JSON-string answer into an MCP result.
///
/// The executor signals failure in-band as `{"error": "..."}` (see
/// `crate::agent::json_err`) because that is what an LLM tool-result
/// message wants. MCP has a real error channel, so unwrap it here — an
/// agent that only reads `isError` must not mistake a failure for data.
fn to_call_result(raw: String) -> CallToolResult {
    match serde_json::from_str::<Json>(&raw) {
        Ok(Json::Object(map)) => {
            if let Some(Json::String(message)) = map.get("error") {
                return tool_error(message.clone());
            }
            CallToolResult::structured(Json::Object(map))
        }
        // Non-object JSON (or not JSON at all): pass it through as text
        // rather than inventing a wrapper object the schema never promised.
        _ => CallToolResult::success(vec![ContentBlock::text(raw)]),
    }
}

/// `ToolDef::parameters` is an object schema for every tool in the
/// catalogue (`tools.rs` writes them as literals); `unwrap_or_default` is a
/// guard on that invariant, not a swallowed error.
fn to_rmcp_tool(def: libretune_core::llm::types::ToolDef) -> Tool {
    let schema = def.parameters.as_object().cloned().unwrap_or_default();
    Tool::new(def.name, def.description, Arc::new(schema))
}

impl ServerHandler for LibreTuneMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("libretune", env!("CARGO_PKG_VERSION")))
            .with_instructions(MCP_INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.offered_tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        Ok(self.dispatch(&request.name, request.arguments).await.into())
    }
}
