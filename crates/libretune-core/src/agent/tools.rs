//! Tool definitions exposed to the LLM.
//!
//! Each tool here maps to an [`crate::action_scripting::Action`] variant (for
//! write tools) or to a read-side query (for read tools). The orchestrator
//! turns the model's [`crate::llm::types::ToolCall`]s into validated, clamped
//! proposals.
//!
//! Keeping the tool catalogue in one place lets us render a stable JSON-schema
//! description for the prompt regardless of provider.

use crate::llm::types::ToolDef;
use serde_json::json;

/// The set of tool names the assistant can expose. Kept as `&'static str` so
/// the orchestrator can match on them cheaply when dispatching tool calls.
pub mod tool_names {
    // Read tools
    pub const READ_TABLE: &str = "read_table";
    pub const READ_CONSTANT: &str = "read_constant";
    pub const LIST_TABLES: &str = "list_tables";
    pub const LIST_FEATURES: &str = "list_features";
    pub const SUMMARIZE_TUNE: &str = "summarize_tune_context";
    pub const TUNE_HEALTH: &str = "tune_health_check";
    pub const REALTIME_SNAPSHOT: &str = "get_realtime_snapshot";
    pub const QUERY_DATALOG: &str = "query_datalog";

    // Propose tools (write, staged for approval — never applied directly)
    pub const PROPOSE_TABLE_EDIT: &str = "propose_table_edit";
    pub const PROPOSE_BULK_OP: &str = "propose_bulk_operation";
    pub const PROPOSE_CONSTANT_CHANGE: &str = "propose_constant_change";

    // Lua (offered only while the user works on the ECU's Lua script)
    pub const READ_LUA_SCRIPT: &str = "read_lua_script";
    pub const READ_LUA_CONTEXT: &str = "read_lua_context";
    pub const READ_LUA_REFERENCE: &str = "read_lua_reference";
    pub const CHECK_LUA_SCRIPT: &str = "check_lua_script";
    pub const PROPOSE_LUA_SCRIPT: &str = "propose_lua_script";
}

/// Build the full catalogue of tools the model may call, as JSON-schema
/// [`ToolDef`]s. This is what the orchestrator attaches to every
/// [`crate::llm::types::ChatRequest`].
pub fn catalogue() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: tool_names::LIST_TABLES.into(),
            description: "List all editable tables with their role (Ve / Ignition / \
                          AfrTarget / ...) and dimensions. Call first to discover names."
                .into(),
            parameters: json!({"type": "object", "properties": {}}),
        },
        ToolDef {
            name: tool_names::READ_TABLE.into(),
            description: "Read the current values, axis bins, and units of one table.".into(),
            parameters: json!({
                "type": "object",
                "required": ["table_name"],
                "properties": {
                    "table_name": {"type": "string"}
                }
            }),
        },
        ToolDef {
            name: tool_names::READ_CONSTANT.into(),
            description: "Read a single constant's current value, min/max, units, and \
                          options (for bits-type feature toggles)."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["name"],
                "properties": {"name": {"type": "string"}}
            }),
        },
        ToolDef {
            name: tool_names::LIST_FEATURES.into(),
            description: "List feature-toggle (bits) constants and their available options.".into(),
            parameters: json!({"type": "object", "properties": {}}),
        },
        ToolDef {
            name: tool_names::SUMMARIZE_TUNE.into(),
            description: "Get an aggregated summary of a tune table: per-cell AFR error, \
                          data coverage, suspect/anomalous cells, and unexplored cells \
                          the model could estimate. VE tables only."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["table_name"],
                "properties": {
                    "table_name": {"type": "string"},
                    "region": {"type": "string", "description": "Optional region: idle|cruise|wot"}
                }
            }),
        },
        ToolDef {
            name: tool_names::TUNE_HEALTH.into(),
            description: "Get the overall health score and per-region coverage for a table.".into(),
            parameters: json!({
                "type": "object",
                "required": ["table_name"],
                "properties": {"table_name": {"type": "string"}}
            }),
        },
        ToolDef {
            name: tool_names::REALTIME_SNAPSHOT.into(),
            description: "Read the ECU's current sensor values (RPM, MAP, TPS, \
                          CLT, AFR, ...) as one snapshot. Requires a live \
                          connection."
                .into(),
            parameters: json!({"type": "object", "properties": {}}),
        },
        ToolDef {
            name: tool_names::QUERY_DATALOG.into(),
            description: "Query recorded datalogs. Without 'log' uses the \
                          current in-memory session. mode: 'summary' returns \
                          per-channel min/max/mean/last over up to 50 channels; \
                          'tail' returns the last rows (up to 50) of the \
                          requested channels."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "log": {"type": "string", "description": "Optional log file name from the project's datalogs folder"},
                    "channels": {"type": "array", "items": {"type": "string"}, "description": "Optional channel-name filter"},
                    "mode": {"type": "string", "enum": ["summary", "tail"]}
                }
            }),
        },
        ToolDef {
            name: tool_names::PROPOSE_TABLE_EDIT.into(),
            description: "Propose changing one cell of a table. The change is staged for \
                          explicit user approval — it is never applied automatically."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["table_name", "x_index", "y_index", "new_value"],
                "properties": {
                    "table_name": {"type": "string"},
                    "x_index": {"type": "integer", "description": "column (0-based)"},
                    "y_index": {"type": "integer", "description": "row (0-based)"},
                    "new_value": {"type": "number"},
                    "reason": {"type": "string"}
                }
            }),
        },
        ToolDef {
            name: tool_names::PROPOSE_BULK_OP.into(),
            description: "Propose a bulk operation (scale / smooth / interpolate / set_equal) \
                          over a set of cells. Staged for user approval."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["table_name", "operation", "cells"],
                "properties": {
                    "table_name": {"type": "string"},
                    "operation": {"type": "string", "enum": ["scale","smooth","interpolate","set_equal"]},
                    "cells": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}, "maxItems": 2}},
                    "parameters": {"type": "object"},
                    "reason": {"type": "string"}
                }
            }),
        },
        ToolDef {
            name: tool_names::PROPOSE_CONSTANT_CHANGE.into(),
            description: "Propose changing a single constant / feature toggle. Staged for \
                          user approval; dangerous constants (pin assignments, limits) \
                          require explicit confirmation."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["name", "value"],
                "properties": {
                    "name": {"type": "string"},
                    "value": {"type": "number"},
                    "reason": {"type": "string"}
                }
            }),
        },
    ]
}

/// The Lua tools: the assistant gets them only while the user works on the
/// ECU's Lua script; the MCP server always lists the ones that read. A Lua
/// proposal lands in the editor for the user to accept; it is
/// never an [`crate::action_scripting::Action`], so nothing applies or runs
/// it but the user's own Send to ECU.
pub fn lua_catalogue() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: tool_names::READ_LUA_SCRIPT.into(),
            description: "Read the ECU's Lua script (the tune's copy when not connected), \
                          its size and the most it may have. The user's editor may hold \
                          newer text that isn't sent yet. Also says whether the last \
                          script proposed over MCP was accepted."
                .into(),
            parameters: json!({"type": "object", "properties": {}}),
        },
        ToolDef {
            name: tool_names::READ_LUA_CONTEXT.into(),
            description: "What this ECU offers a Lua script: firmware and signature, the \
                          sensor names getSensor takes, script settings, tables and \
                          curves with their values and names, CAN settings, and which \
                          pins are in use or free. With 'find', also lists the output \
                          channels (for getOutput) whose name holds that word, with \
                          their values now. Read it before writing a script."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {"find": {"type": "string"}}
            }),
        },
        ToolDef {
            name: tool_names::READ_LUA_REFERENCE.into(),
            description: "List the Lua functions this ECU's firmware offers. Without \
                          'names' gives every function's signature by group; with \
                          'names' gives those functions in full (what they do, an \
                          example). Use no others; 'source' says how surely the \
                          list fits this firmware version."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "names": {"type": "array", "items": {"type": "string"}}
                }
            }),
        },
        ToolDef {
            name: tool_names::CHECK_LUA_SCRIPT.into(),
            description: "Check a Lua script the way the editor does before it is sent: \
                          syntax errors, functions or sensors the firmware lacks, \
                          missing onTick, too long for the ECU. Nothing runs. Returns the problems by line. Check every \
                          script before proposing it."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["script"],
                "properties": {"script": {"type": "string"}}
            }),
        },
        ToolDef {
            name: tool_names::PROPOSE_LUA_SCRIPT.into(),
            description: "Propose the whole new Lua script. It replaces the editor's text \
                          as a change the user accepts or rejects; the user alone sends \
                          it to the ECU. Give the complete script, not a fragment."
                .into(),
            parameters: json!({
                "type": "object",
                "required": ["script"],
                "properties": {
                    "script": {"type": "string"},
                    "reason": {"type": "string"}
                }
            }),
        },
    ]
}

/// Is this one of the Lua read tools (answered like [`is_read_tool`]s)?
pub fn is_lua_read_tool(name: &str) -> bool {
    matches!(
        name,
        tool_names::READ_LUA_SCRIPT
            | tool_names::READ_LUA_CONTEXT
            | tool_names::READ_LUA_REFERENCE
            | tool_names::CHECK_LUA_SCRIPT
    )
}

/// Is this a read (inspection) tool rather than a propose tool?
///
/// Read tools return data to the model; propose tools stage changes for the
/// user's review queue. Shared by the orchestrator (to partition tool calls)
/// and [`CapabilityTier`] (to decide what is permitted).
pub fn is_read_tool(name: &str) -> bool {
    matches!(
        name,
        tool_names::READ_TABLE
            | tool_names::READ_CONSTANT
            | tool_names::LIST_TABLES
            | tool_names::LIST_FEATURES
            | tool_names::SUMMARIZE_TUNE
            | tool_names::TUNE_HEALTH
            | tool_names::REALTIME_SNAPSHOT
            | tool_names::QUERY_DATALOG
    )
}

/// What the assistant is permitted to do in a turn. Parsed from the app's
/// `ai_capability_tier` setting; tiers are cumulative:
///
/// - `Read` — inspection only, no propose tools.
/// - `Tune` — `Read` + table cell edits and bulk table operations.
/// - `Config` — `Tune` + constants and feature toggles.
///
/// Parsing is deliberately conservative: an unrecognized value collapses to
/// the most restrictive tier so a corrupted settings file can never widen
/// what the model may propose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CapabilityTier {
    /// Read-only: the model may inspect the tune but never propose changes.
    #[default]
    Read,
    /// Read + table tuning: cell edits and bulk table operations may be
    /// proposed (still subject to validation, clamping, and approval).
    Tune,
    /// Read + tune + configuration: constants and feature toggles may also
    /// be proposed.
    Config,
}

impl CapabilityTier {
    /// Parse the setting string. Unknown/empty values become [`Self::Read`].
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "tune" => Self::Tune,
            "config" => Self::Config,
            _ => Self::Read,
        }
    }

    /// May the model call this tool at this tier?
    pub fn allows(&self, tool_name: &str) -> bool {
        if is_read_tool(tool_name) || is_lua_read_tool(tool_name) {
            return true;
        }
        match self {
            Self::Read => false,
            Self::Tune => matches!(
                tool_name,
                tool_names::PROPOSE_TABLE_EDIT | tool_names::PROPOSE_BULK_OP
            ),
            Self::Config => true,
        }
    }
}

/// The full tool catalogue filtered down to what `tier` permits.
///
/// The orchestrator attaches this to every [`crate::llm::types::ChatRequest`]
/// so the model is never even offered tools above the configured tier.
pub fn catalogue_for_tier(tier: CapabilityTier) -> Vec<ToolDef> {
    catalogue()
        .into_iter()
        .filter(|t| tier.allows(&t.name))
        .collect()
}

/// [`catalogue_for_tier`], with the Lua tools the tier permits when the
/// user works on a Lua script (`lua`). Writing Lua needs the config tier:
/// a script drives outputs.
pub fn catalogue_for(tier: CapabilityTier, lua: bool) -> Vec<ToolDef> {
    let mut defs = catalogue_for_tier(tier);
    if lua {
        defs.extend(lua_catalogue().into_iter().filter(|t| tier.allows(&t.name)));
    }
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(defs: &[ToolDef]) -> Vec<&str> {
        defs.iter().map(|d| d.name.as_str()).collect()
    }

    #[test]
    fn read_tier_gets_read_tools_only() {
        let defs = catalogue_for_tier(CapabilityTier::Read);
        assert!(!defs.is_empty());
        for d in &defs {
            assert!(is_read_tool(&d.name), "{} should be a read tool", d.name);
        }
        assert!(!names(&defs).contains(&tool_names::PROPOSE_TABLE_EDIT));
        assert!(!names(&defs).contains(&tool_names::PROPOSE_BULK_OP));
        assert!(!names(&defs).contains(&tool_names::PROPOSE_CONSTANT_CHANGE));
    }

    #[test]
    fn tune_tier_adds_table_edits_but_not_constants() {
        let defs = catalogue_for_tier(CapabilityTier::Tune);
        let n = names(&defs);
        assert!(n.contains(&tool_names::PROPOSE_TABLE_EDIT));
        assert!(n.contains(&tool_names::PROPOSE_BULK_OP));
        assert!(!n.contains(&tool_names::PROPOSE_CONSTANT_CHANGE));
    }

    #[test]
    fn config_tier_gets_everything() {
        let defs = catalogue_for_tier(CapabilityTier::Config);
        let n = names(&defs);
        assert!(n.contains(&tool_names::PROPOSE_TABLE_EDIT));
        assert!(n.contains(&tool_names::PROPOSE_BULK_OP));
        assert!(n.contains(&tool_names::PROPOSE_CONSTANT_CHANGE));
        assert_eq!(defs.len(), catalogue().len(), "config tier is unfiltered");
    }

    #[test]
    fn allows_matches_catalogue_filtering() {
        for tier in [
            CapabilityTier::Read,
            CapabilityTier::Tune,
            CapabilityTier::Config,
        ] {
            for d in catalogue() {
                assert_eq!(
                    tier.allows(&d.name),
                    names(&catalogue_for_tier(tier)).contains(&d.name.as_str()),
                    "allows() disagrees with catalogue_for_tier for {} at {:?}",
                    d.name,
                    tier
                );
            }
        }
    }

    #[test]
    fn lua_tools_come_only_with_lua_and_writing_needs_config() {
        let has = |tier, lua, name| {
            catalogue_for(tier, lua)
                .iter()
                .any(|d: &ToolDef| d.name == name)
        };
        for tier in [
            CapabilityTier::Read,
            CapabilityTier::Tune,
            CapabilityTier::Config,
        ] {
            assert!(!has(tier, false, tool_names::READ_LUA_REFERENCE));
            assert!(!has(tier, false, tool_names::PROPOSE_LUA_SCRIPT));
            assert!(has(tier, true, tool_names::READ_LUA_REFERENCE));
            assert!(has(tier, true, tool_names::CHECK_LUA_SCRIPT));
        }
        assert!(!has(
            CapabilityTier::Read,
            true,
            tool_names::PROPOSE_LUA_SCRIPT
        ));
        assert!(!has(
            CapabilityTier::Tune,
            true,
            tool_names::PROPOSE_LUA_SCRIPT
        ));
        assert!(has(
            CapabilityTier::Config,
            true,
            tool_names::PROPOSE_LUA_SCRIPT
        ));
        // The assistant's list without the Lua tab stays as it was.
        assert!(catalogue().iter().all(|d| !d.name.contains("lua")));
    }

    #[test]
    fn parse_is_conservative() {
        assert_eq!(CapabilityTier::parse("read"), CapabilityTier::Read);
        assert_eq!(CapabilityTier::parse("tune"), CapabilityTier::Tune);
        assert_eq!(CapabilityTier::parse("config"), CapabilityTier::Config);
        // Unknown values collapse to Read, never widen.
        assert_eq!(CapabilityTier::parse("yolo"), CapabilityTier::Read);
        assert_eq!(CapabilityTier::parse(""), CapabilityTier::Read);
        assert_eq!(CapabilityTier::parse("CONFIG "), CapabilityTier::Read);
        assert_eq!(CapabilityTier::default(), CapabilityTier::Read);
    }
}
