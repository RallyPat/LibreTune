//! Local MCP (Model Context Protocol) server.
//!
//! Lets external agents — Claude Code, Claude Desktop, any MCP client —
//! call LibreTune's tune tools over a loopback HTTP transport,
//! so a model outside the app can inspect the same tune the in-app
//! assistant sees.
//!
//! Ported from OpenTune's `ai_mcp*.rs`, retargeted onto LibreTune's
//! [`libretune_core::agent`] tool catalogue.
//!
//! - [`token`] — the per-install bearer token on disk.
//! - [`handler`] — protocol translation (tool list, tool dispatch).
//! - [`server`] — loopback socket, auth middleware, start/stop/reconcile.
//! - [`control`] — the [`Backend`](crate::Backend) methods the Settings dialog drives.
//!
//! Edits are confined to a detached draft. Only the desktop can authorize
//! direct draft edits or export a file. Off by default, enabled in
//! Settings → AI Assistant → MCP server.

pub mod control;
pub mod handler;
pub mod server;
pub mod token;
pub mod tune;

#[cfg(test)]
mod tests;
