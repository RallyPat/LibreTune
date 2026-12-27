//! The Tools menu: which tools there are, which ones the loaded INI
//! offers, and which need a project or a live connection.
//!
//! Settings and ECU connection aren't here: the app menu and the ECU menu
//! already have them.

use crate::ini::IniCapabilities;

/// One tool in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tool {
    /// Stable id, what the UI maps to its command.
    pub id: &'static str,
    pub label: &'static str,
}

/// A row of the Tools menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Tool { tool: Tool, enabled: bool },
    Separator,
}

/// What the Tools menu depends on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    /// The loaded INI's capabilities; `None` with no INI loaded.
    pub caps: Option<&'a IniCapabilities>,
    pub project_open: bool,
    /// Talking to an ECU (the demo ECU counts).
    pub connected: bool,
}

const fn tool(id: &'static str, label: &'static str) -> Tool {
    Tool { id, label }
}

/// The Tools menu for `ctx`: tools the INI doesn't support are left out;
/// ones that need a project or a connection that isn't there are disabled.
pub fn entries(ctx: Context) -> Vec<Entry> {
    let project = ctx.project_open;
    let live = project && ctx.connected;
    let caps = ctx.caps.cloned().unwrap_or_default();
    let mut out = Vec::new();

    add(&mut out, tool("autotune", "AutoTune"), project);
    if caps.has_wue_analyze {
        add(
            &mut out,
            tool("warmup_autotune", "Warm-Up AutoTune"),
            project,
        );
    }
    add(&mut out, tool("slcan", "CAN Traffic Monitor (SLCAN)"), true);
    if caps.has_datalog_entries || caps.has_output_channels {
        add(&mut out, tool("datalog", "Data Logging"), project);
        add(&mut out, tool("datalog_viewer", "Datalog Viewer…"), project);
        add(&mut out, tool("output_channels", "Data Link"), project);
    }
    if caps.has_logger_definitions {
        out.push(Entry::Separator);
        add(&mut out, tool("tooth_logger", "Tooth Logger"), project);
        add(
            &mut out,
            tool("composite_logger", "Composite Logger"),
            project,
        );
        add(&mut out, tool("trigger_scope", "Trigger Scope"), project);
    }
    if caps.supports_console {
        out.push(Entry::Separator);
        add(&mut out, tool("console", "ECU Console"), live);
        if caps.lua_script_constant.is_some() {
            add(&mut out, tool("lua_editor", "ECU Lua Editor"), project);
        }
        if caps.dfu_command_name.is_some() || caps.openblt_command_name.is_some() {
            add(
                &mut out,
                tool("firmware_update", "Update ECU Firmware…"),
                project,
            );
        }
        if caps.dfu_command_name.is_some() {
            add(&mut out, tool("enter_dfu", "Enter DFU Mode…"), live);
        }
    }
    out.push(Entry::Separator);
    add(&mut out, tool("table_compare", "Table Compare"), project);
    add(&mut out, tool("tune_diff", "Tune File Diff…"), project);
    add(&mut out, tool("dyno", "Dyno Data…"), true);
    add(&mut out, tool("math_channels", "Math Channels…"), project);
    add(&mut out, tool("afr_delay_test", "AFR Delay Test…"), project);
    add(
        &mut out,
        tool("tps_calibration", "Calibrate Throttle Sensor…"),
        project,
    );
    add(&mut out, tool("base_map", "Generate Base Map…"), project);
    out.push(Entry::Separator);
    add(&mut out, tool("plugins", "Plugins…"), true);
    add(&mut out, tool("ai_assistant", "AI Assistant"), true);
    out.push(Entry::Separator);
    add(&mut out, tool("check_updates", "Check for Updates…"), true);
    out
}

fn add(out: &mut Vec<Entry>, tool: Tool, enabled: bool) {
    out.push(Entry::Tool { tool, enabled });
}

/// Every tool the menu can show, whatever the INI: for UIs that map ids to
/// commands up front.
pub fn all() -> Vec<Tool> {
    let caps = IniCapabilities {
        has_datalog_entries: true,
        has_logger_definitions: true,
        has_wue_analyze: true,
        supports_console: true,
        lua_script_constant: Some(String::new()),
        dfu_command_name: Some(String::new()),
        ..Default::default()
    };
    entries(Context {
        caps: Some(&caps),
        project_open: true,
        connected: true,
    })
    .into_iter()
    .filter_map(|e| match e {
        Entry::Tool { tool, .. } => Some(tool),
        Entry::Separator => None,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(entries: &[Entry]) -> Vec<&'static str> {
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Tool { tool, .. } => Some(tool.id),
                Entry::Separator => None,
            })
            .collect()
    }

    fn enabled(entries: &[Entry], id: &str) -> bool {
        entries
            .iter()
            .any(|e| matches!(e, Entry::Tool { tool, enabled: true } if tool.id == id))
    }

    #[test]
    fn tools_the_ini_lacks_are_left_out() {
        let caps = IniCapabilities::default();
        let menu = entries(Context {
            caps: Some(&caps),
            project_open: true,
            connected: true,
        });
        let ids = ids(&menu);
        for gone in [
            "datalog",
            "tooth_logger",
            "console",
            "lua_editor",
            "enter_dfu",
            "warmup_autotune",
        ] {
            assert!(!ids.contains(&gone), "{gone}");
        }
        assert!(ids.contains(&"autotune") && ids.contains(&"slcan"));
    }

    #[test]
    fn console_and_dfu_need_a_connection_the_rest_a_project() {
        let caps = IniCapabilities {
            has_output_channels: true,
            has_logger_definitions: true,
            supports_console: true,
            lua_script_constant: Some("luaScript".into()),
            dfu_command_name: Some("cmd_dfu".into()),
            ..Default::default()
        };
        let offline = entries(Context {
            caps: Some(&caps),
            project_open: true,
            connected: false,
        });
        assert!(!enabled(&offline, "console"));
        assert!(!enabled(&offline, "enter_dfu"));
        assert!(enabled(&offline, "lua_editor"));
        assert!(enabled(&offline, "firmware_update"));
        assert!(enabled(&offline, "datalog"));

        let none = entries(Context {
            caps: Some(&caps),
            project_open: false,
            connected: true,
        });
        assert!(!enabled(&none, "autotune"));
        assert!(!enabled(&none, "console"));
        assert!(enabled(&none, "slcan") && enabled(&none, "dyno"));
    }

    #[test]
    fn openblt_alone_offers_firmware_update_but_not_dfu_mode() {
        let caps = IniCapabilities {
            supports_console: true,
            openblt_command_name: Some("cmd_openblt".into()),
            ..Default::default()
        };
        let ids = ids(&entries(Context {
            caps: Some(&caps),
            project_open: true,
            connected: true,
        }));
        assert!(ids.contains(&"firmware_update"));
        assert!(!ids.contains(&"enter_dfu"));
    }

    #[test]
    fn separators_never_double_up_or_end_the_menu() {
        let caps = IniCapabilities::default();
        let menu = entries(Context {
            caps: Some(&caps),
            ..Default::default()
        });
        assert!(menu
            .windows(2)
            .all(|w| !(w[0] == Entry::Separator && w[1] == Entry::Separator)));
        assert_ne!(menu.first(), Some(&Entry::Separator));
        assert_ne!(menu.last(), Some(&Entry::Separator));
    }

    #[test]
    fn every_tool_id_is_unique() {
        let all = all();
        let mut ids: Vec<_> = all.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }
}
