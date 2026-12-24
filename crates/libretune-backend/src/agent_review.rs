//! What the assistant panel shows, worked out here so the UI only draws it:
//! the words for what the assistant is reading, the proposed changes as
//! review rows (old and new value, the cell by its axis values, the
//! change, the risk), and the system prompt a turn starts with.

use std::collections::HashMap;

use libretune_core::action_scripting::Action;
use libretune_core::agent::orchestrator::{ProposedAction, ValidationResult};
use libretune_core::agent::tiers::ConstantSafetyTier;
use libretune_core::agent::tools::tool_names;
use libretune_core::lua_reference::LuaApi;
use serde::Serialize;

use crate::table_internals::TableData;
use crate::Backend;

/// The assistant's standing instructions; the panel adds what's open.
pub const SYSTEM_PROMPT: &str = "You are LibreTune's AI tuning assistant. You help the user tune and configure their ECU.
You only ever PROPOSE changes via tool calls — you never apply anything directly.
Every proposal will be validated against the ECU definition and clamped to authority limits before the user reviews it.
Be concise. When proposing changes, always explain your reasoning in the 'reason' field.
If you need more data (e.g. read a table or a constant), use a read tool first.";

/// The system prompt for a turn, with what the user has in front of them.
pub fn system_prompt(focus: Option<&str>) -> String {
    match focus.map(str::trim).filter(|f| !f.is_empty()) {
        Some(focus) => format!("{SYSTEM_PROMPT}\n\nCurrent focus: {focus}"),
        None => SYSTEM_PROMPT.to_string(),
    }
}

/// What the Lua tab adds to the system prompt: the firmware, the script in
/// the editor and the ECU's last output (errors included), and whether the
/// assistant may write (config tier).
pub fn lua_prompt(ecu: &str, script: &str, output: &[String], can_write: bool) -> String {
    let mut out = format!(
        "The user is working on the {ecu} ECU's Lua script, in LibreTune's Lua editor.\n\
         Use only the functions read_lua_reference lists; its \"source\" says how surely \
         the list fits this firmware, so tell the user when it may differ. The ECU's \
         Lua may lack parts of the standard library. Run check_lua_script on a script \
         before you propose it.\n"
    );
    if can_write {
        out.push_str(
            "To change the script, call propose_lua_script with the whole new script: it \
             lands in the editor for the user to accept or reject. Only the user sends a \
             script to the ECU; never say it has been sent.\n",
        );
    } else {
        out.push_str(
            "You may not write the script at this capability tier: explain what to \
             change and show code in your reply instead.\n",
        );
    }
    out.push_str("\nThe editor holds:\n```lua\n");
    out.push_str(script.trim_end());
    out.push_str("\n```\n");
    let tail: Vec<&String> = output.iter().rev().take(40).collect();
    if !tail.is_empty() {
        out.push_str("\nThe ECU's latest output, oldest first:\n```\n");
        for line in tail.into_iter().rev() {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("```\n");
    }
    out
}

/// `read_lua_reference`'s answer: every function's call by group, or the
/// named ones in full.
pub fn lua_reference_json(api: &LuaApi, names: Option<&[String]>) -> String {
    let functions = &api.functions;
    if functions.is_empty() {
        return serde_json::json!({
            "error": format!("{} has no Lua reference in LibreTune", api.ecu.display_name())
        })
        .to_string();
    }
    match names.filter(|n| !n.is_empty()) {
        Some(names) => {
            let found: Vec<_> = names
                .iter()
                .map(|n| match api.find(n) {
                    Some(f) => serde_json::json!({
                        "name": f.name, "call": f.call, "group": f.group,
                        "about": f.about, "example": f.example,
                    }),
                    None if api.is_whole() => {
                        serde_json::json!({"name": n, "error": "no such function"})
                    }
                    None => serde_json::json!({"name": n, "error": "not in this list, which may differ"}),
                })
                .collect();
            serde_json::json!({ "functions": found }).to_string()
        }
        None => {
            let mut groups = serde_json::Map::new();
            for f in functions {
                groups
                    .entry(f.group)
                    .or_insert_with(|| serde_json::Value::Array(Vec::new()))
                    .as_array_mut()
                    .expect("an array")
                    .push(serde_json::json!(f.call));
            }
            serde_json::json!({
                "firmware": api.ecu.display_name(),
                "source": api.basis_text(),
                "groups": groups,
            })
            .to_string()
        }
    }
}

/// `check_lua_script`'s answer: the editor's checks, by line, and its size
/// against the most the ECU keeps (`max_len`, 0 when not known).
pub fn lua_check_json(script: &str, api: &LuaApi, max_len: usize) -> String {
    let mut problems: Vec<_> = libretune_core::lua_assist::lua_check(script, api)
        .into_iter()
        .map(|issue| {
            let line = script[..issue.range.start.min(script.len())]
                .matches('\n')
                .count()
                + 1;
            serde_json::json!({
                "line": line,
                "severity": format!("{:?}", issue.severity).to_lowercase(),
                "message": issue.message,
            })
        })
        .collect();
    if max_len > 0 && script.len() > max_len {
        problems.push(serde_json::json!({
            "severity": "error",
            "message": format!("The script is {} bytes; the ECU keeps at most {max_len}.", script.len()),
        }));
    }
    serde_json::json!({
        "ok": problems.is_empty(),
        "problems": problems,
        "bytes": script.len(),
        "max_bytes": (max_len > 0).then_some(max_len),
    })
    .to_string()
}

/// The display units the read tools convert to: the app's own choice.
pub fn unit_prefs(prefs: &libretune_core::display_units::UnitPrefs) -> crate::agent::UnitPrefs {
    // The two carry the same names (`afr`, `fuel_type`…), as the Tauri
    // app sent them.
    let mut out = crate::agent::UnitPrefs::default();
    if let Ok(serde_json::Value::Object(m)) = serde_json::to_value(prefs) {
        let get = |k: &str| m.get(k).and_then(|v| v.as_str()).map(str::to_string);
        out.temperature = get("temperature");
        out.pressure = get("pressure");
        out.afr = get("afr");
        out.fuel_type = get("fuel_type");
    }
    out
}

/// A chat's title: its first question, cut to a line.
pub fn chat_title(first_question: &str) -> String {
    let line = first_question
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("New chat");
    const MOST: usize = 48;
    if line.chars().count() <= MOST {
        return line.to_string();
    }
    let cut: String = line.chars().take(MOST).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > MOST / 2 => &cut[..i],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':']))
}

/// What a read tool call is doing, and has done: ("Reading VE Table 1",
/// "Read VE Table 1"). `title_of` names a table for its INI name.
pub fn reading_words(
    tool: &str,
    arguments: &str,
    title_of: impl Fn(&str) -> Option<String>,
) -> (String, String) {
    let arg = |key: &str| {
        serde_json::from_str::<serde_json::Value>(arguments)
            .ok()
            .and_then(|v| v.get(key).and_then(|s| s.as_str()).map(str::to_string))
    };
    let pair = |doing: &str, done: &str, what: String| {
        (format!("{doing} {what}"), format!("{done} {what}"))
    };
    match tool {
        tool_names::READ_TABLE => {
            let name = arg("table_name").unwrap_or_else(|| "a table".into());
            pair("Reading", "Read", title_of(&name).unwrap_or(name))
        }
        tool_names::READ_CONSTANT => pair(
            "Reading",
            "Read",
            arg("name").unwrap_or_else(|| "a setting".into()),
        ),
        tool_names::LIST_TABLES => pair("Listing", "Listed", "the tables".into()),
        tool_names::LIST_FEATURES => pair("Looking at", "Looked at", "what's switched on".into()),
        tool_names::SUMMARIZE_TUNE => pair("Summing up", "Summed up", "the tune".into()),
        tool_names::TUNE_HEALTH => pair("Checking", "Checked", "the tune for problems".into()),
        tool_names::REALTIME_SNAPSHOT => pair("Reading", "Read", "the live data".into()),
        tool_names::QUERY_DATALOG => pair("Looking at", "Looked at", "the log".into()),
        tool_names::READ_LUA_SCRIPT => pair("Reading", "Read", "the ECU's Lua script".into()),
        tool_names::READ_LUA_CONTEXT => {
            pair("Reading", "Read", "what the ECU offers a script".into())
        }
        tool_names::READ_LUA_REFERENCE => {
            let names: Vec<String> = serde_json::from_str::<serde_json::Value>(arguments)
                .ok()
                .and_then(|v| v.get("names").cloned())
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            if names.is_empty() {
                pair("Reading", "Read", "the Lua reference".into())
            } else {
                pair(
                    "Reading",
                    "Read",
                    format!("the Lua reference: {}", names.join(", ")),
                )
            }
        }
        tool_names::CHECK_LUA_SCRIPT => pair("Checking", "Checked", "the script".into()),
        other => pair("Using", "Used", other.to_string()),
    }
}

/// A risk level, as the review row's tag says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Risk {
    Safe,
    Caution,
    Dangerous,
}

impl Risk {
    pub fn of(tier: ConstantSafetyTier) -> Self {
        match tier {
            ConstantSafetyTier::Safe => Risk::Safe,
            ConstantSafetyTier::Caution => Risk::Caution,
            ConstantSafetyTier::Dangerous => Risk::Dangerous,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "Safe",
            Risk::Caution => "Caution",
            Risk::Dangerous => "Dangerous",
        }
    }
}

/// One proposed change, ready to show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewItem {
    /// Its place in the proposal (what Accept and Reject refer to).
    pub index: usize,
    /// The heading it sits under: the table's title, or "Settings".
    pub group: String,
    /// The cell ("2400 × 50"), the setting's label, or the operation.
    pub target: String,
    pub old: Option<String>,
    pub new: String,
    pub units: String,
    /// "+5.3%", for a number that had one before.
    pub change: Option<String>,
    /// For settings: how much harm a wrong value can do.
    pub risk: Option<Risk>,
    pub reason: Option<String>,
    /// It was cut back to the limits: what was asked for.
    pub clamp: Option<String>,
    pub warnings: Vec<String>,
    /// It can't be applied: why.
    pub errors: Vec<String>,
    /// The table and cell it changes (INI name, x, y), to mark on the table.
    pub cell: Option<(String, usize, usize)>,
}

impl ReviewItem {
    pub fn valid(&self) -> bool {
        self.errors.is_empty()
    }
}

/// A setting as the review needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingNow {
    pub label: String,
    pub units: String,
    pub digits: u8,
    pub value: Option<f64>,
}

fn number(v: f64, digits: u8) -> String {
    format!("{v:.*}", digits as usize)
}

fn change(old: f64, new: f64) -> Option<String> {
    if old.abs() < f64::EPSILON {
        return None;
    }
    let pct = (new - old) / old.abs() * 100.0;
    Some(format!(
        "{}{:.1}%",
        if pct >= 0.0 { "+" } else { "−" },
        pct.abs()
    ))
}

/// The review rows for `proposed`, from the tables and settings it touches.
pub fn describe(
    proposed: &[ProposedAction],
    tables: &HashMap<String, TableData>,
    settings: &HashMap<String, SettingNow>,
) -> Vec<ReviewItem> {
    proposed
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let (warnings, errors) = match &p.validation {
                ValidationResult::Ok { warnings } => (warnings.clone(), Vec::new()),
                ValidationResult::Failed { errors } => (Vec::new(), errors.clone()),
            };
            let mut item = ReviewItem {
                index,
                group: String::new(),
                target: String::new(),
                old: None,
                new: String::new(),
                units: String::new(),
                change: None,
                risk: None,
                reason: p.reason.clone().filter(|r| !r.trim().is_empty()),
                clamp: None,
                warnings,
                errors,
                cell: None,
            };
            let mut digits = 2;
            match &p.action {
                Action::TableEdit {
                    table_name,
                    x_index,
                    y_index,
                    new_value,
                    old_value,
                } => {
                    let (x, y) = (*x_index as usize, *y_index as usize);
                    match tables.get(table_name) {
                        Some(t) => {
                            digits = t.z_format.digits;
                            item.group = t.title.clone();
                            let xb = t.x_bins.get(x).map(|v| number(*v, t.x_format.digits));
                            let yb = t.y_bins.get(y).map(|v| number(*v, t.y_format.digits));
                            item.target = match (xb, yb, t.y_bins.len() > 1) {
                                (Some(xb), Some(yb), true) => format!("{xb} × {yb}"),
                                (Some(xb), _, false) => xb,
                                _ => format!("cell {x}, {y}"),
                            };
                            item.units = t.z_format.units.clone();
                            let old = t
                                .z_values
                                .get(y)
                                .and_then(|r| r.get(x))
                                .copied()
                                .or(*old_value);
                            item.old = old.map(|v| number(v, digits));
                            item.change = old.and_then(|o| change(o, *new_value));
                            item.cell = Some((t.name.clone(), x, y));
                        }
                        None => {
                            item.group = table_name.clone();
                            item.target = format!("cell {x}, {y}");
                            item.old = old_value.map(|v| number(v, digits));
                            item.cell = Some((table_name.clone(), x, y));
                        }
                    }
                    item.new = number(*new_value, digits);
                }
                Action::ConstantChange {
                    constant_name,
                    new_value,
                    old_value,
                } => {
                    item.group = "Settings".into();
                    item.risk = Some(Risk::of(p.safety_tier));
                    match settings.get(constant_name) {
                        Some(s) => {
                            digits = s.digits;
                            item.target = s.label.clone();
                            item.units = s.units.clone();
                            let old = s.value.or(*old_value);
                            item.old = old.map(|v| number(v, digits));
                            item.change = old.and_then(|o| change(o, *new_value));
                        }
                        None => {
                            item.target = constant_name.clone();
                            item.old = old_value.map(|v| number(v, digits));
                        }
                    }
                    item.new = number(*new_value, digits);
                }
                Action::BulkOperation {
                    operation,
                    table_name,
                    cells,
                    parameters,
                    ..
                } => {
                    item.group = tables
                        .get(table_name)
                        .map_or_else(|| table_name.clone(), |t| t.title.clone());
                    let n = cells.len();
                    let cells_word = if n == 1 { "cell" } else { "cells" };
                    let mut params: Vec<_> = parameters.iter().collect();
                    params.sort_by(|a, b| a.0.cmp(b.0));
                    let by = params
                        .first()
                        .map(|(_, v)| format!(" by {}", number(**v, 3)))
                        .unwrap_or_default();
                    item.target = format!("{} {n} {cells_word}", capitalised(operation));
                    item.new = by.trim().to_string();
                }
                other => {
                    item.group = "Other".into();
                    item.target = format!("{other:?}");
                }
            }
            if let Some(asked) = p.clamped_from {
                item.clamp = Some(match &p.clamp_reason {
                    Some(why) if !why.trim().is_empty() => {
                        format!("Asked for {}; {}", number(asked, digits), why.trim())
                    }
                    _ => format!("Asked for {}; kept to the limit.", number(asked, digits)),
                });
            }
            item
        })
        .collect()
}

fn capitalised(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl Backend {
    /// The review rows for a turn's proposals.
    pub async fn agent_review(&self, proposed: Vec<ProposedAction>) -> Vec<ReviewItem> {
        let mut tables = HashMap::new();
        let mut settings = HashMap::new();
        for p in &proposed {
            match &p.action {
                Action::TableEdit { table_name, .. } | Action::BulkOperation { table_name, .. } => {
                    if !tables.contains_key(table_name) {
                        if let Ok(t) =
                            crate::table_internals::get_table_data_internal(self, table_name).await
                        {
                            tables.insert(table_name.clone(), t);
                        }
                    }
                }
                Action::ConstantChange { constant_name, .. } => {
                    if settings.contains_key(constant_name) {
                        continue;
                    }
                    if let Ok(info) = self.get_constant(constant_name.clone()).await {
                        let value = self.get_constant_value(constant_name.clone()).await.ok();
                        settings.insert(
                            constant_name.clone(),
                            SettingNow {
                                label: info.label.unwrap_or_else(|| constant_name.clone()),
                                units: info.units,
                                digits: info.digits,
                                value,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        describe(&proposed, &tables, &settings)
    }

    /// A table's title for its INI name, if the definition is free to read
    /// (progress words are made while a turn holds nothing else).
    pub(crate) fn table_title_now(&self, name: &str) -> Option<String> {
        let def = self.definition.try_lock().ok()?;
        def.as_ref()?
            .get_table_by_name_or_map(name)
            .map(|t| t.title.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use libretune_core::action_scripting::Action;
    use libretune_core::agent::orchestrator::{ProposedAction, ValidationResult};
    use libretune_core::agent::tiers::ConstantSafetyTier;

    use super::{
        chat_title, describe, lua_check_json, lua_prompt, lua_reference_json, reading_words,
        system_prompt, Risk, SettingNow, SYSTEM_PROMPT,
    };
    use crate::table_internals::{TableData, ValueFormat};
    use libretune_core::ini::EcuType;
    use libretune_core::lua_reference::LuaApi;

    fn format(units: &str, digits: u8) -> ValueFormat {
        ValueFormat {
            units: units.into(),
            digits,
            min: 0.0,
            max: 255.0,
        }
    }

    fn ve() -> TableData {
        TableData {
            name: "veTable1Tbl".into(),
            title: "VE Table 1".into(),
            x_bins: vec![2000.0, 2400.0, 2800.0],
            y_bins: vec![40.0, 50.0, 60.0],
            z_values: vec![
                vec![50.0, 51.0, 52.0],
                vec![54.0, 55.5, 57.6],
                vec![56.0, 57.4, 59.7],
            ],
            x_axis_name: "RPM".into(),
            y_axis_name: "MAP".into(),
            x_output_channel: None,
            y_output_channel: None,
            size_info: None,
            x_format: format("rpm", 0),
            y_format: format("kPa", 0),
            z_format: format("%", 1),
        }
    }

    fn proposed(action: Action) -> ProposedAction {
        ProposedAction {
            action,
            safety_tier: ConstantSafetyTier::Caution,
            validation: ValidationResult::Ok { warnings: vec![] },
            clamped_from: None,
            clamp_reason: None,
            reason: None,
        }
    }

    #[test]
    fn a_cell_reads_by_its_axis_values_with_old_new_and_change() {
        let mut p = proposed(Action::TableEdit {
            table_name: "veTable1Tbl".into(),
            x_index: 1,
            y_index: 1,
            new_value: 58.4,
            old_value: None,
        });
        p.clamped_from = Some(65.49);
        let tables = HashMap::from([("veTable1Tbl".to_string(), ve())]);
        let rows = describe(&[p], &tables, &HashMap::new());
        let r = &rows[0];
        assert_eq!(r.group, "VE Table 1");
        assert_eq!(r.target, "2400 × 50");
        assert_eq!(r.old.as_deref(), Some("55.5"));
        assert_eq!(r.new, "58.4");
        assert_eq!(r.change.as_deref(), Some("+5.2%"));
        assert_eq!(
            r.clamp.as_deref(),
            Some("Asked for 65.5; kept to the limit.")
        );
        assert_eq!(r.cell, Some(("veTable1Tbl".into(), 1, 1)));
        assert!(r.risk.is_none() && r.valid());
    }

    #[test]
    fn a_setting_shows_its_label_and_risk_and_a_failed_one_says_why() {
        let mut p = proposed(Action::ConstantChange {
            constant_name: "tpsThresh".into(),
            new_value: 30.0,
            old_value: None,
        });
        p.validation = ValidationResult::Failed {
            errors: vec!["above the maximum".into()],
        };
        let settings = HashMap::from([(
            "tpsThresh".to_string(),
            SettingNow {
                label: "TPSdot threshold".into(),
                units: "%/s".into(),
                digits: 0,
                value: Some(40.0),
            },
        )]);
        let r = &describe(&[p], &HashMap::new(), &settings)[0];
        assert_eq!(
            (r.target.as_str(), r.group.as_str()),
            ("TPSdot threshold", "Settings")
        );
        assert_eq!((r.old.as_deref(), r.new.as_str()), (Some("40"), "30"));
        assert_eq!(r.change.as_deref(), Some("−25.0%"));
        assert_eq!(r.risk, Some(Risk::Caution));
        assert!(!r.valid());
    }

    #[test]
    fn reading_words_name_the_table_and_fall_back_to_its_ini_name() {
        let title = |n: &str| (n == "veTable1Tbl").then(|| "VE Table 1".to_string());
        assert_eq!(
            reading_words("read_table", r#"{"table_name":"veTable1Tbl"}"#, title),
            ("Reading VE Table 1".into(), "Read VE Table 1".into())
        );
        assert_eq!(
            reading_words("read_table", r#"{"table_name":"sparkTbl"}"#, title).1,
            "Read sparkTbl"
        );
        assert_eq!(
            reading_words("tune_health_check", "{}", title).1,
            "Checked the tune for problems"
        );
    }

    #[test]
    fn a_chat_is_titled_by_its_first_question_cut_at_a_word() {
        assert_eq!(
            chat_title("\n  Is it lean at 3000?  "),
            "Is it lean at 3000?"
        );
        let long = "It stumbles a bit at 2 500 to 3 000 rpm on light throttle, is it lean there?";
        let title = chat_title(long);
        assert!(
            title.ends_with('…') && title.chars().count() <= 49,
            "{title}"
        );
        assert!(!title.contains(" …"));
        assert_eq!(chat_title(""), "New chat");
    }

    #[test]
    fn the_apps_units_go_to_the_read_tools_by_name() {
        use libretune_core::display_units::{Fuel, Mixture, Pressure, Temperature, UnitPrefs};
        let prefs = UnitPrefs {
            temperature: Temperature::Fahrenheit,
            pressure: Pressure::Psi,
            mixture: Mixture::Lambda,
            fuel: Fuel::E85,
            ..UnitPrefs::default()
        };
        let out = super::unit_prefs(&prefs);
        assert_eq!(out.temperature.as_deref(), Some("F"));
        assert_eq!(out.pressure.as_deref(), Some("PSI"));
        assert_eq!(out.afr.as_deref(), Some("Lambda"));
        assert_eq!(out.fuel_type.as_deref(), Some("e85"));
    }

    #[test]
    fn the_focus_is_added_to_the_prompt_only_when_there_is_one() {
        assert_eq!(system_prompt(None), SYSTEM_PROMPT);
        assert_eq!(system_prompt(Some("  ")), SYSTEM_PROMPT);
        assert!(system_prompt(Some("VE Table 1")).ends_with("Current focus: VE Table 1"));
    }

    #[test]
    fn the_lua_tools_answer_from_the_firmwares_reference_and_checks() {
        let all: serde_json::Value =
            serde_json::from_str(&lua_reference_json(&LuaApi::bundled(EcuType::FOME), None))
                .unwrap();
        assert_eq!(all["firmware"], "FOME");
        assert!(all["source"].as_str().unwrap().contains("may differ"));
        assert!(all["groups"]["Sensors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c.as_str().unwrap().starts_with("getSensor(")));
        let some: serde_json::Value = serde_json::from_str(&lua_reference_json(
            &LuaApi::bundled(EcuType::FOME),
            Some(&["getSensor".to_string(), "nope".to_string()]),
        ))
        .unwrap();
        assert!(some["functions"][0]["about"].as_str().is_some());
        assert_eq!(some["functions"][1]["error"], "no such function");
        assert!(lua_reference_json(&LuaApi::bundled(EcuType::Speeduino), None).contains("error"));
        let guide = lua_reference_json(
            &LuaApi::bundled(EcuType::EpicEFI),
            Some(&["nope".to_string()]),
        );
        assert!(guide.contains("may differ"), "{guide}");

        let good: serde_json::Value = serde_json::from_str(&lua_check_json(
            "function onTick()\n  local rpm = getSensor(\"Rpm\")\nend\n",
            &LuaApi::bundled(EcuType::FOME),
            0,
        ))
        .unwrap();
        assert_eq!(good["ok"], true, "{good}");
        let bad: serde_json::Value = serde_json::from_str(&lua_check_json(
            "function onTick()\n  local x = (\nend\n",
            &LuaApi::bundled(EcuType::FOME),
            0,
        ))
        .unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["problems"][0]["severity"], "error");
        let long: serde_json::Value = serde_json::from_str(&lua_check_json(
            "function onTick() end",
            &LuaApi::bundled(EcuType::FOME),
            8,
        ))
        .unwrap();
        assert_eq!(long["ok"], false, "{long}");
        assert_eq!(long["max_bytes"], 8);
    }

    #[test]
    fn the_lua_prompt_carries_the_script_the_output_and_what_it_may_do() {
        let p = lua_prompt(
            "FOME",
            "function onTick() end\n",
            &["Script stopped".to_string()],
            true,
        );
        assert!(p.contains("FOME") && p.contains("propose_lua_script"));
        assert!(p.contains("```lua\nfunction onTick() end\n```"));
        assert!(p.contains("Script stopped"));
        let read = lua_prompt("FOME", "", &[], false);
        assert!(read.contains("may not write") && !read.contains("latest output"));
    }

    #[test]
    fn the_lua_steps_read_plainly() {
        let none = |_: &str| None;
        assert_eq!(
            reading_words(
                "read_lua_reference",
                r#"{"names":["getSensor","Timer.new"]}"#,
                none
            )
            .1,
            "Read the Lua reference: getSensor, Timer.new"
        );
        assert_eq!(
            reading_words("check_lua_script", "{}", none).1,
            "Checked the script"
        );
        assert_eq!(
            reading_words("read_constant", r#"{"name":"tpsThresh"}"#, none).1,
            "Read tpsThresh"
        );
    }
}
