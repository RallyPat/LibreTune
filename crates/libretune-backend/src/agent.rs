//! The AI assistant agent loop.
//!
//! These wrap the [`libretune_core::agent`] orchestrator and
//! [`libretune_core::llm`] provider client. They never apply changes: a turn
//! produces a [`Proposal`] that the frontend stages in a review queue. Only
//! `agent_apply_proposals` mutates the working tune, and even then burning to
//! the ECU is a separate manual user action.

use crate::events::Event;
use crate::{Backend, BackendResult};
use libretune_core::action_scripting::Action;
use libretune_core::agent::orchestrator::{
    run_turn_observed, OrchestratorInputs, Proposal, ProposedAction, ReadToolExecutor,
    TurnObserver, ValidationResult,
};
use libretune_core::agent::safety::CellChange;
use libretune_core::agent::tiers::ConstantSafetyTier;
use libretune_core::agent::tools;
use libretune_core::llm::types::Message;
use libretune_core::llm::{LlmClient, ProviderConfig};
use libretune_core::tune::TuneValue;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Construct a `ProviderConfig` from stored settings.
fn config_from_settings(s: &crate::settings::Settings) -> ProviderConfig {
    ProviderConfig {
        provider: s.ai_provider.clone(),
        base_url: s.ai_base_url.clone(),
        api_key: s.ai_api_key.clone(),
        model: s.ai_model.clone(),
    }
}

/// A single chat message as stored in a chat history file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

/// One persisted chat conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatHistory {
    /// Unique id (uuid or timestamp-based).
    pub id: String,
    /// Auto-generated from the first user message.
    pub title: String,
    pub messages: Vec<ChatMessage>,
    pub created_at: String,
    pub updated_at: String,
    /// Proposed changes still waiting for a decision, so the chat reopens
    /// with its review as it was left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<ProposedAction>,
    /// Each pending change's decision so far: accepted, rejected, or not yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Option<bool>>,
    /// Tokens the chat has used, as the provider reported them.
    #[serde(default)]
    pub tokens: u64,
}

/// Summary entry for the chat list (without full messages).
#[derive(Debug, Clone, Serialize)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub message_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

/// Resolve the ai_chats directory for the current project.
fn chats_dir(project_path: &std::path::Path) -> std::path::PathBuf {
    project_path.join("projectCfg").join("ai_chats")
}

/// The file a chat is kept in. The id comes from the frontend and becomes a
/// file name, so only letters, digits, `-` and `_` are accepted: anything
/// else (`../`, a path separator, a drive letter) could reach a file outside
/// the chats folder. The app's own ids (`chat-<millis>-<random>`) all pass.
fn chat_file(project_path: &std::path::Path, chat_id: &str) -> BackendResult<std::path::PathBuf> {
    let valid = !chat_id.is_empty()
        && chat_id.len() <= 128
        && chat_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(format!("Invalid chat id: {chat_id:?}").into());
    }
    Ok(chats_dir(project_path).join(format!("{chat_id}.json")))
}

/// A serialized [`Message`] that round-trips through JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SerializedMessage {
    pub role: String,
    pub content: String,
}

impl From<SerializedMessage> for Message {
    fn from(s: SerializedMessage) -> Self {
        match s.role.as_str() {
            "system" => Message::system(s.content),
            "assistant" => Message::assistant(s.content),
            _ => Message::user(s.content),
        }
    }
}

/// The user's display-unit preferences, passed per-request from the
/// frontend (they live in localStorage there). Only the categories the
/// assistant can currently convert are carried.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UnitPrefs {
    /// "C" | "F" | "K"
    pub temperature: Option<String>,
    /// "kPa" | "PSI" | "bar" | "inHg"
    pub pressure: Option<String>,
    /// "AFR" | "Lambda"
    pub afr: Option<String>,
    /// Stoichiometric AFR fuel key for AFR↔lambda ("gasoline", "e85", ...).
    pub fuel_type: Option<String>,
}

/// Request payload from the frontend for one assistant turn.
#[derive(Debug, Deserialize)]
pub struct AgentTurnRequest {
    /// The user's message this turn.
    pub user_message: String,
    /// Prior conversation as the frontend has it (serialized messages).
    pub history: Vec<SerializedMessage>,
    /// Pre-rendered system prompt describing the ECU/tune context. The
    /// frontend builds this from the current view (tables loaded, etc.).
    pub system_prompt: String,
    /// Display-unit preferences for read-tool results (optional; raw values
    /// are returned when absent).
    #[serde(default)]
    pub unit_prefs: Option<UnitPrefs>,
    /// The user is working on the ECU's Lua script: the Lua tools are
    /// offered (writing one still needs the config tier).
    #[serde(default)]
    pub lua: bool,
}

#[derive(Debug, Serialize)]
pub struct AgentStatus {
    pub enabled: bool,
    pub risk_acknowledged: bool,
    pub provider: String,
    pub model: String,
    pub capability_tier: String,
    pub configured: bool,
}

/// Executes the assistant's read-only tool calls against the live ECU/tune
/// state. Held by `agent_send_message` and handed to the orchestrator so the
/// model's "let me read your VE table" calls actually return data instead of
/// stalling.
///
/// Holds the backend by `Arc`, so the executor can move into the spawned
/// turn and outlive the call that made it.
pub struct LiveReadExecutor {
    session: Arc<crate::Backend>,
    /// Display-unit preferences for read results (None = raw values).
    unit_prefs: Option<UnitPrefs>,
}

impl LiveReadExecutor {
    /// Build an executor over the live app state. `unit_prefs: None` returns
    /// raw ECU units — what the MCP server (`crate::mcp`) wants, since an
    /// external agent has no display context to convert for.
    pub fn new(session: Arc<crate::Backend>, unit_prefs: Option<UnitPrefs>) -> Self {
        Self {
            session,
            unit_prefs,
        }
    }
}

#[async_trait::async_trait]
impl ReadToolExecutor for LiveReadExecutor {
    fn handles(&self, tool_name: &str) -> bool {
        matches!(
            tool_name,
            tools::tool_names::READ_TABLE
                | tools::tool_names::READ_CONSTANT
                | tools::tool_names::LIST_TABLES
                | tools::tool_names::LIST_FEATURES
                | tools::tool_names::SUMMARIZE_TUNE
                | tools::tool_names::TUNE_HEALTH
                | tools::tool_names::REALTIME_SNAPSHOT
                | tools::tool_names::QUERY_DATALOG
        ) || tools::is_lua_read_tool(tool_name)
    }

    async fn execute(&self, tool_name: &str, arguments: &str) -> String {
        match tool_name {
            tools::tool_names::READ_LUA_SCRIPT => self.session.lua_script_json().await,
            tools::tool_names::READ_LUA_CONTEXT => {
                let find = json_str_field(arguments, "find");
                let find = find.as_deref().map(str::trim).filter(|f| !f.is_empty());
                self.session.lua_context_json(find).await
            }
            tools::tool_names::READ_LUA_REFERENCE => {
                self.session.fetch_lua_api().await;
                let api = self.session.lua_api().await;
                let names: Option<Vec<String>> =
                    serde_json::from_str::<serde_json::Value>(arguments)
                        .ok()
                        .and_then(|v| v.get("names").cloned())
                        .and_then(|v| serde_json::from_value(v).ok());
                crate::agent_review::lua_reference_json(&api, names.as_deref())
            }
            tools::tool_names::CHECK_LUA_SCRIPT => {
                self.session.fetch_lua_api().await;
                let info = self.session.lua_info().await;
                match json_str_field(arguments, "script") {
                    Some(script) => {
                        crate::agent_review::lua_check_json(&script, &info.api, info.max_len)
                    }
                    None => r#"{"error":"check_lua_script needs 'script'"}"#.to_string(),
                }
            }
            tools::tool_names::LIST_TABLES => self.exec_list_tables().await,
            tools::tool_names::LIST_FEATURES => self.exec_list_features().await,
            tools::tool_names::READ_TABLE => {
                let name = json_str_field(arguments, "table_name");
                match name {
                    Some(n) => self.exec_read_table(&n).await,
                    None => json_err("read_table requires 'table_name'"),
                }
            }
            tools::tool_names::READ_CONSTANT => {
                let name = json_str_field(arguments, "name");
                match name {
                    Some(n) => self.exec_read_constant(&n).await,
                    None => json_err("read_constant requires 'name'"),
                }
            }
            tools::tool_names::SUMMARIZE_TUNE => {
                let name = json_str_field(arguments, "table_name");
                match name {
                    Some(n) => self.exec_summarize(&n, false).await,
                    None => json_err("summarize_tune_context requires 'table_name'"),
                }
            }
            tools::tool_names::TUNE_HEALTH => {
                let name = json_str_field(arguments, "table_name");
                match name {
                    Some(n) => self.exec_summarize(&n, true).await,
                    None => json_err("tune_health_check requires 'table_name'"),
                }
            }
            tools::tool_names::REALTIME_SNAPSHOT => self.exec_realtime_snapshot().await,
            tools::tool_names::QUERY_DATALOG => self.exec_query_datalog(arguments).await,
            _ => json_err(&format!("unhandled read tool '{tool_name}'")),
        }
    }
}

impl LiveReadExecutor {
    async fn exec_list_tables(&self) -> String {
        let state = &*self.session;
        let def_guard = state.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return json_err("No INI definition loaded");
        };
        let mut entries: Vec<serde_json::Value> = Vec::new();
        for t in def.tables.values() {
            entries.push(serde_json::json!({
                "name": t.name,
                "title": t.title,
                "role": format!("{:?}", t.role),
                "dimensions": [t.x_size, t.y_size],
                "x_label": t.x_label,
                "y_label": t.y_label,
            }));
        }
        serde_json::to_string(&serde_json::json!({ "tables": entries }))
            .unwrap_or_else(|_| json_err("serialize failed"))
    }

    async fn exec_list_features(&self) -> String {
        let state = &*self.session;
        let def_guard = state.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return json_err("No INI definition loaded");
        };
        let mut entries: Vec<serde_json::Value> = Vec::new();
        for c in def.constants.values() {
            if !c.bit_options.is_empty() {
                entries.push(serde_json::json!({
                    "name": c.name,
                    "label": c.label,
                    "options": c.bit_options,
                    "help": c.help,
                }));
            }
        }
        serde_json::to_string(&serde_json::json!({ "features": entries }))
            .unwrap_or_else(|_| json_err("serialize failed"))
    }

    async fn exec_read_table(&self, name: &str) -> String {
        let state = &*self.session;
        // Reuse the existing internal table reader so the model sees the same
        // data the table editors do.
        match crate::table_internals::get_table_data_internal(state, name).await {
            Ok(t) => serde_json::to_string(&serde_json::json!({
                "name": t.name,
                "title": t.title,
                "x_bins": t.x_bins,
                "y_bins": t.y_bins,
                "z_values": t.z_values,
                "x_axis": t.x_axis_name,
                "y_axis": t.y_axis_name,
            }))
            .unwrap_or_else(|_| json_err("serialize failed")),
            Err(e) => json_err(&format!("could not read table '{name}': {e}")),
        }
    }

    async fn exec_read_constant(&self, name: &str) -> String {
        let state = &*self.session;

        // 1. Read the constant metadata under the definition lock, then drop
        //    it before acquiring the tune lock (avoids nested-lock deadlocks).
        let (label, units, min, max, bit_options, help) = {
            let def_guard = state.definition.lock().await;
            let Some(def) = def_guard.as_ref() else {
                return json_err("No INI definition loaded");
            };
            let Some(c) = def.constants.get(name) else {
                return json_err(&format!("constant '{name}' not found"));
            };
            (
                c.label.clone(),
                c.units.clone(),
                c.min,
                c.max,
                c.bit_options.clone(),
                c.help.clone(),
            )
        };

        // 2. Read the current value from the loaded tune if present.
        let current: Option<f64> = {
            let tune_guard = state.current_tune.lock().await;
            match tune_guard.as_ref().and_then(|tune| tune.get_value(name)) {
                Some(TuneValue::Scalar(f)) => Some(*f),
                Some(TuneValue::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
                _ => None,
            }
        };

        // 3. Convert to the user's preferred display unit (best-effort;
        //    min/max follow the value so the model never mixes units).
        let (current, min, max, units, original) = {
            let mut original = serde_json::Value::Null;
            let converted = current.and_then(|v| self.convert_unit(v, &units));
            match converted {
                Some((v, ref label)) => {
                    original = serde_json::json!({ "value": current, "units": units });
                    let (cmin, cmax) = match (
                        self.convert_unit(min, &units),
                        self.convert_unit(max, &units),
                    ) {
                        (Some((mn, _)), Some((mx, _))) => (mn, mx),
                        _ => (min, max),
                    };
                    (Some(v), cmin, cmax, label.clone(), original)
                }
                None => (current, min, max, units, original),
            }
        };

        serde_json::to_string(&serde_json::json!({
            "name": name,
            "label": label,
            "units": units,
            "min": min,
            "max": max,
            "current_value": current,
            "original_value": original,
            "options": bit_options,
            "help": help,
        }))
        .unwrap_or_else(|_| json_err("serialize failed"))
    }

    /// Convert a scalar value from its INI unit to the user's preferred
    /// display unit. Returns `(converted_value, new_unit_label)` or `None`
    /// when no conversion applies (unknown unit, same unit, or no prefs).
    fn convert_unit(&self, value: f64, units: &str) -> Option<(f64, String)> {
        let prefs = self.unit_prefs.as_ref()?;
        let u = units.trim();
        let lower = u.to_lowercase();

        // Temperature (INI uses "C" / "°C" / "F" / "°F").
        let is_c = u == "C" || u == "°C" || lower == "celsius";
        let is_f = u == "F" || u == "°F" || lower == "fahrenheit";
        if is_c || is_f {
            let target = prefs.temperature.as_deref()?;
            let c_value = if is_c {
                value
            } else {
                libretune_core::unit_conversion::fahrenheit_to_celsius(value)
            };
            return match target {
                "F" if !is_f => Some((
                    libretune_core::unit_conversion::celsius_to_fahrenheit(c_value),
                    "°F".into(),
                )),
                "C" if !is_c => Some((c_value, "°C".into())),
                // Same unit (or unsupported K target): no conversion.
                _ => None,
            };
        }

        // Pressure (INI uses "kPa" / "PSI" / "bar").
        if lower == "kpa" || lower == "psi" || lower == "bar" {
            let target = prefs.pressure.as_deref()?.to_lowercase();
            let kpa_value = match lower.as_str() {
                "kpa" => value,
                "psi" => libretune_core::unit_conversion::psi_to_kpa(value),
                _ => libretune_core::unit_conversion::psi_to_kpa(
                    libretune_core::unit_conversion::bar_to_psi(value),
                ),
            };
            return match target.as_str() {
                "psi" if lower != "psi" => Some((
                    libretune_core::unit_conversion::kpa_to_psi(kpa_value),
                    "PSI".into(),
                )),
                "kpa" if lower != "kpa" => Some((kpa_value, "kPa".into())),
                "bar" if lower != "bar" => Some((
                    libretune_core::unit_conversion::psi_to_bar(
                        libretune_core::unit_conversion::kpa_to_psi(kpa_value),
                    ),
                    "bar".into(),
                )),
                _ => None,
            };
        }

        // AFR → lambda.
        if lower == "afr" && prefs.afr.as_deref() == Some("Lambda") {
            let fuel = prefs.fuel_type.as_deref().unwrap_or("gasoline");
            let lambda = libretune_core::unit_conversion::afr_to_lambda(value, fuel);
            return Some((lambda, "λ".into()));
        }

        None
    }

    /// `summarize_tune_context` / `tune_health_check`: aggregate one table
    /// through the core summary engine (coverage, AFR error, anomalies,
    /// predicted cells, region health), fed from the live table grid and any
    /// AutoTune session recommendations for that table.
    ///
    /// `health_only` trims the payload to the health fields for the lighter
    /// `tune_health_check` tool.
    async fn exec_summarize(&self, name: &str, health_only: bool) -> String {
        use libretune_core::agent::summarize::{summarize_tune_context, TuneContextInputs};
        use std::collections::HashMap;

        let state = &*self.session;

        // 1. Current grid + bins via the same reader the table editors use.
        let t = match crate::table_internals::get_table_data_internal(state, name).await {
            Ok(t) => t,
            Err(e) => return json_err(&format!("could not read table '{name}': {e}")),
        };

        // 2. Role + dimensionality from the definition.
        let (role, is_3d) = {
            let def_guard = state.definition.lock().await;
            match def_guard
                .as_ref()
                .and_then(|d| d.get_table_by_name_or_map(name))
            {
                Some(td) => (format!("{:?}", td.role), td.is_3d()),
                None => return json_err(&format!("table '{name}' not found in definition")),
            }
        };

        // 3. AutoTune recommendations, but only when the session was for
        //    THIS table (primary or configured secondary) — recommendations
        //    from another table's session would be meaningless here.
        let (primary_tbl, secondary_tbl) = {
            let config_guard = state.autotune_config.lock().await;
            match config_guard.as_ref() {
                Some(c) => (c.table_name.clone(), c.secondary_table_name.clone()),
                None => (String::new(), None),
            }
        };
        let recs: HashMap<(usize, usize), libretune_core::autotune::AutoTuneRecommendation> =
            if primary_tbl == name {
                state
                    .autotune_state
                    .lock()
                    .await
                    .get_recommendations()
                    .into_iter()
                    .map(|r| ((r.cell_x, r.cell_y), r))
                    .collect()
            } else if secondary_tbl.as_deref() == Some(name) {
                state
                    .autotune_secondary_state
                    .lock()
                    .await
                    .get_recommendations()
                    .into_iter()
                    .map(|r| ((r.cell_x, r.cell_y), r))
                    .collect()
            } else {
                HashMap::new()
            };

        // 4. Hit-count grid (row-major) from the recommendations.
        let rows = t.z_values.len();
        let cols = t.z_values.first().map(|r| r.len()).unwrap_or(0);
        let mut hit_counts = vec![vec![0u32; cols]; rows];
        for ((x, y), r) in &recs {
            if *y < rows && *x < cols {
                hit_counts[*y][*x] = r.hit_count;
            }
        }

        // 5. Summarize. For 2D tables pass empty y-bins so the anomaly /
        //    prediction engines (which need a real 2-axis grid) are skipped
        //    instead of running against the 2D placeholder axis.
        let y_bins: &[f64] = if is_3d { &t.y_bins } else { &[] };
        // Operating point from a one-shot realtime poll. Best-effort: no
        // connection / no rpm channel just means no operating point.
        let operating_point = state.get_realtime_data().await.ok().and_then(|data| {
            build_operating_point(&data, &t.x_bins, &t.y_bins, &t.x_axis_name, &t.y_axis_name)
        });
        let inputs = TuneContextInputs {
            table_values: &t.z_values,
            x_bins: &t.x_bins,
            y_bins,
            hit_counts: &hit_counts,
            recommendations: &recs,
            operating_point,
            max_anomalies: 20,
        };
        let summary = summarize_tune_context(name, &role, &inputs);

        if health_only {
            serde_json::to_string(&serde_json::json!({
                "table": name,
                "overall_health_score": summary.overall_health_score,
                "region_health": summary.region_health,
                "digest": summary.digest,
            }))
            .unwrap_or_else(|_| json_err("serialize failed"))
        } else {
            serde_json::to_string(&summary).unwrap_or_else(|_| json_err("serialize failed"))
        }
    }

    /// `get_realtime_snapshot`: one poll of the ECU's current channels,
    /// curated to the tuning-relevant subset so the payload stays small.
    async fn exec_realtime_snapshot(&self) -> String {
        let state = &*self.session;
        match state.get_realtime_data().await {
            Ok(data) => {
                let curated = curate_snapshot_channels(&data);
                serde_json::to_string(&serde_json::json!({
                    "channels": curated,
                    "total_channels_available": data.len(),
                }))
                .unwrap_or_else(|_| json_err("serialize failed"))
            }
            Err(e) => json_err(&format!("no realtime data ({e})")),
        }
    }

    /// `query_datalog`: summary stats or tail rows over a saved log (by
    /// name, from the project's `datalogs/` folder) or the current
    /// session file. Responses are bounded (≤50 channels for summary,
    /// ≤50 rows × ≤12 columns for tail) to control token cost. `.ltlog`
    /// is streamed; the whole file is never loaded.
    async fn exec_query_datalog(&self, arguments: &str) -> String {
        let state = &*self.session;
        let log_name = json_str_field(arguments, "log");
        let mode = json_str_field(arguments, "mode").unwrap_or_else(|| "summary".into());
        let channel_filter = json_str_array(arguments, "channels");

        let data = match log_name {
            Some(name) => match state.load_datalog_file(&name).await {
                Ok(d) => d,
                Err(e) => {
                    let logs = state.list_datalog_files().await;
                    return serde_json::to_string(&serde_json::json!({
                        "error": e,
                        "available_logs": logs.iter().map(|l| &l.name).collect::<Vec<_>>(),
                    }))
                    .unwrap_or_else(|_| json_err("serialize failed"));
                }
            },
            None => state.current_session_datalog().await,
        };

        let indexes: Vec<usize> = data
            .channels
            .iter()
            .enumerate()
            .filter(|(_, name)| match &channel_filter {
                Some(f) if !f.is_empty() => f.iter().any(|want| want.eq_ignore_ascii_case(name)),
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();

        let stat_idx: Vec<usize> = indexes.iter().copied().take(50).collect();
        let tail_cols: Vec<(String, usize)> = indexes
            .iter()
            .copied()
            .take(12)
            .map(|i| (data.channels[i].clone(), i))
            .collect();

        struct Acc {
            min: f64,
            max: f64,
            sum: f64,
            n: u64,
            last: Option<f64>,
        }
        let mut stats: Vec<Acc> = stat_idx
            .iter()
            .map(|_| Acc {
                min: f64::INFINITY,
                max: f64::NEG_INFINITY,
                sum: 0.0,
                n: 0,
                last: None,
            })
            .collect();
        let mut entry_count = 0u64;
        let mut duration_s = 0.0;
        let mut ring: std::collections::VecDeque<libretune_core::datalog::LogEntry> =
            std::collections::VecDeque::with_capacity(50);

        if let Err(e) = data.for_each(|e| {
            entry_count += 1;
            duration_s = e.timestamp.as_secs_f64();
            for (acc, &i) in stats.iter_mut().zip(&stat_idx) {
                if let Some(&v) = e.values.get(i) {
                    if v.is_finite() {
                        acc.min = acc.min.min(v);
                        acc.max = acc.max.max(v);
                        acc.sum += v;
                        acc.n += 1;
                        acc.last = Some(v);
                    }
                }
            }
            if mode == "tail" {
                if ring.len() == 50 {
                    ring.pop_front();
                }
                ring.push_back(e.clone());
            }
        }) {
            return json_err(&e);
        }

        if entry_count == 0 {
            return serde_json::to_string(&serde_json::json!({
                "source": data.source,
                "entry_count": 0,
                "note": "no entries recorded; start datalogging or name a saved log ('log' parameter)",
            }))
            .unwrap_or_else(|_| json_err("serialize failed"));
        }

        if mode == "tail" {
            let rows: Vec<serde_json::Value> = ring
                .iter()
                .map(|e| {
                    let mut row = serde_json::json!({ "t": e.timestamp.as_secs_f64() });
                    for (name, i) in &tail_cols {
                        row[name] = serde_json::json!(e.values.get(*i).copied());
                    }
                    row
                })
                .collect();
            return serde_json::to_string(&serde_json::json!({
                "source": data.source,
                "mode": "tail",
                "entry_count": entry_count,
                "duration_s": duration_s,
                "rows": rows,
            }))
            .unwrap_or_else(|_| json_err("serialize failed"));
        }

        let mut channel_stats: Vec<serde_json::Value> = Vec::new();
        for (acc, &i) in stats.iter().zip(&stat_idx) {
            if acc.n == 0 {
                continue;
            }
            channel_stats.push(serde_json::json!({
                "channel": data.channels[i],
                "min": acc.min,
                "max": acc.max,
                "mean": acc.sum / acc.n as f64,
                "last": acc.last,
                "samples": acc.n,
            }));
        }
        serde_json::to_string(&serde_json::json!({
            "source": data.source,
            "mode": "summary",
            "entry_count": entry_count,
            "duration_s": duration_s,
            "channels": channel_stats,
            "channels_available": data.channels.len(),
        }))
        .unwrap_or_else(|_| json_err("serialize failed"))
    }
}

fn json_str_field(arguments: &str, field: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(arguments)
        .ok()
        .and_then(|v| v.get(field)?.as_str().map(|s| s.to_string()))
}

fn json_str_array(arguments: &str, field: &str) -> Option<Vec<String>> {
    let parsed = serde_json::from_str::<serde_json::Value>(arguments).ok()?;
    let arr = parsed.get(field)?.as_array()?;
    Some(
        arr.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    )
}

/// Case-insensitive channel lookup with the first alias-style fallback.
fn channel_value(data: &std::collections::HashMap<String, f64>, names: &[&str]) -> Option<f64> {
    for want in names {
        if let Some((_, v)) = data.iter().find(|(k, _)| k.eq_ignore_ascii_case(want)) {
            return Some(*v);
        }
    }
    None
}

/// Push a (name, value) pair into `out` unless it is already there or the
/// cap is reached.
fn push_capped(out: &mut Vec<(String, f64)>, name: &str, value: f64, cap: usize) {
    if out.len() < cap && !out.iter().any(|(n, _)| n == name) {
        out.push((name.to_string(), value));
    }
}

/// Curate a realtime snapshot down to the tuning-relevant channels: exact
/// canonical names first, then substring matches, capped at 24 entries.
fn curate_snapshot_channels(data: &std::collections::HashMap<String, f64>) -> Vec<(String, f64)> {
    const EXACT: &[&str] = &[
        "rpm", "map", "tps", "clt", "iat", "afr", "lambda", "batt", "baro", "fuelLoad",
    ];
    const PATTERNS: &[&str] = &[
        "rpm", "map", "tps", "throttle", "clt", "coolant", "iat", "afr", "lambda", "batt", "volt",
        "baro", "ego", "duty", "advance", "spark", "dwell", "enrich", "load", "temp",
    ];
    const CAP: usize = 24;

    let mut out: Vec<(String, f64)> = Vec::new();
    for want in EXACT {
        if let Some((k, v)) = data.iter().find(|(k, _)| k.eq_ignore_ascii_case(want)) {
            push_capped(&mut out, k, *v, CAP);
        }
    }
    for (name, value) in data {
        let lower = name.to_lowercase();
        if PATTERNS.iter().any(|p| lower.contains(p)) {
            push_capped(&mut out, name, *value, CAP);
        }
    }
    out
}

/// Locate the value in a bin axis (last bin whose start is ≤ value; clamped
/// to the first bin when below it).
fn bin_index(bins: &[f64], value: f64) -> Option<usize> {
    if bins.is_empty() {
        return None;
    }
    let mut idx = 0;
    for (i, &b) in bins.iter().enumerate() {
        if value >= b {
            idx = i;
        } else {
            break;
        }
    }
    Some(idx)
}

/// Build an [`OperatingPoint`] from a realtime snapshot and a table's axes.
///
/// The RPM axis is identified by its label; the other axis is treated as
/// load (MAP by default, TPS when the axis label says so). Returns `None`
/// when there is no RPM channel (engine off / different INI / no ECU
/// formula).
fn build_operating_point(
    data: &std::collections::HashMap<String, f64>,
    x_bins: &[f64],
    y_bins: &[f64],
    x_axis_name: &str,
    y_axis_name: &str,
) -> Option<libretune_core::agent::summarize::OperatingPoint> {
    let rpm = channel_value(data, &["rpm"])?;
    let afr = channel_value(data, &["afr", "lambda"]);

    let y_is_tps = {
        let y = y_axis_name.to_lowercase();
        y.contains("tps") || y.contains("throttle")
    };
    let load = if y_is_tps {
        channel_value(data, &["tps", "throttle"]).unwrap_or(0.0)
    } else {
        channel_value(data, &["map", "fuelload", "load"]).unwrap_or(0.0)
    };

    // Which axis is RPM? Default layout: x = RPM, y = load.
    let x_lower = x_axis_name.to_lowercase();
    let cell = if x_lower.contains("rpm") {
        match (bin_index(x_bins, rpm), bin_index(y_bins, load)) {
            (Some(c), Some(r)) => Some((c, r)),
            _ => None,
        }
    } else {
        match (bin_index(x_bins, load), bin_index(y_bins, rpm)) {
            (Some(c), Some(r)) => Some((c, r)),
            _ => None,
        }
    };

    Some(libretune_core::agent::summarize::OperatingPoint {
        rpm,
        load,
        cell,
        afr,
    })
}

fn json_err(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// Emit `agent:progress` events while a turn runs, so the chat panel can
/// show "reading veTable1…" activity instead of a silent pending bubble
/// through multi-second read rounds. Follows the afr_delay_test:progress
/// event pattern.
struct AgentProgressEmitter {
    session: Arc<crate::Backend>,
}

#[derive(Debug, serde::Serialize, Clone, PartialEq)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum AgentProgress {
    Thinking {
        round: usize,
    },
    ReadingTool {
        round: usize,
        tool: String,
        /// What it's reading, in words ("Reading VE Table 1").
        #[serde(default, skip_serializing_if = "String::is_empty")]
        doing: String,
        /// The same, once done ("Read VE Table 1").
        #[serde(default, skip_serializing_if = "String::is_empty")]
        done: String,
    },
    Done {
        proposal_count: usize,
    },
}

impl TurnObserver for AgentProgressEmitter {
    fn on_model_call(&self, round: usize) {
        self.session
            .host
            .emit(Event::AgentProgress(AgentProgress::Thinking { round }));
    }

    fn on_read_tool(&self, round: usize, tool_name: &str, arguments: &str) {
        let (doing, done) = crate::agent_review::reading_words(tool_name, arguments, |name| {
            self.session.table_title_now(name)
        });
        self.session
            .host
            .emit(Event::AgentProgress(AgentProgress::ReadingTool {
                round,
                tool: tool_name.to_string(),
                doing,
                done,
            }));
    }

    fn on_complete(&self, proposal_count: usize) {
        self.session
            .host
            .emit(Event::AgentProgress(AgentProgress::Done { proposal_count }));
    }
}

/// Attach pin-conflict warnings to proposed constant changes.
///
/// The orchestrator (core, state-free) cannot check pin assignments — only
/// the command layer can read the live tune. A proposal that would move a
/// function onto a pin another live function already uses gets a warning
/// appended to its validation; it is NOT failed, because the user may
/// intend to clear the other assignment first. The review queue shows the
/// warning next to the Accept button.
async fn append_pin_conflict_warnings(state: &crate::Backend, proposal: &mut Proposal) {
    for pa in proposal.proposed.iter_mut() {
        let Action::ConstantChange {
            constant_name,
            new_value,
            ..
        } = &pa.action
        else {
            continue;
        };
        if let Some(warning) =
            crate::pin_conflicts::pin_conflict_warning(state, constant_name, *new_value).await
        {
            match &mut pa.validation {
                ValidationResult::Ok { warnings } => warnings.push(warning),
                // Failed proposals already block acceptance; an extra
                // warning would only duplicate noise.
                ValidationResult::Failed { .. } => {}
            }
        }
    }
}

/// Request payload for applying a subset of a proposal.
#[derive(Debug, Deserialize)]
pub struct ApplyProposalsRequest {
    /// The actions to apply, exactly as the user approved them from the
    /// proposal queue. Re-validated here before apply.
    pub actions: Vec<Action>,
    /// For each action that is a bulk operation, the cells its row showed
    /// ([`ProposedAction::cells`]); empty for the others.
    #[serde(default)]
    pub cells: Vec<Vec<CellChange>>,
}

/// Result of applying one action.
#[derive(Debug, Serialize)]
pub struct ApplyResult {
    pub applied: bool,
    pub error: Option<String>,
    /// Safety tier (constants only) so the UI can show what was applied.
    pub safety_tier: Option<ConstantSafetyTier>,
}

/// Response for [`agent_apply_proposals`]: per-action results plus
/// batch-level warnings that only make sense across actions (e.g. the
/// accepted edits collectively shift a table's mean by a large amount),
/// and traceability fields (pre-apply restore point, git outcome).
#[derive(Debug, Serialize)]
pub struct ApplyProposalsResponse {
    pub results: Vec<ApplyResult>,
    pub batch_warnings: Vec<String>,
    /// Pre-apply restore point file name, when one could be created.
    pub restore_point: Option<String>,
    /// Commit sha when `auto_commit_on_save = "always"` committed the apply.
    pub auto_committed: Option<String>,
    /// Prepared commit message when `auto_commit_on_save = "ask"` — the
    /// frontend offers a one-click commit after the user saves.
    pub suggest_commit: Option<String>,
}

/// Build the git commit message for an applied AI batch: change count plus
/// per-target tallies (e.g. "table:veTable1 × 12, const:crankingPct × 1").
fn ai_commit_message(actions: &[Action]) -> String {
    let targets = libretune_core::agent::context::group_actions_by_target(actions);
    let tally = targets
        .iter()
        .map(|(name, count)| format!("{name} ×{count}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "AI assistant: {} change{}{}",
        actions.len(),
        if actions.len() == 1 { "" } else { "s" },
        if tally.is_empty() {
            String::new()
        } else {
            format!(" ({tally})")
        }
    )
}

/// Append a warning when the accepted TableEdits for one table shift the
/// mean of the edited cells by more than 10% of their current mean.
/// Pure helper (unit-testable): takes the current grid, not app state.
fn push_drift_warning(
    warnings: &mut Vec<String>,
    z_values: &[Vec<f64>],
    table_name: &str,
    indexes: &[usize],
    actions: &[Action],
) {
    let mut sum_delta = 0.0;
    let mut sum_current = 0.0;
    let mut n = 0usize;
    for &i in indexes {
        let Action::TableEdit {
            x_index,
            y_index,
            new_value,
            ..
        } = &actions[i]
        else {
            continue;
        };
        let Some(current) = z_values
            .get(*y_index as usize)
            .and_then(|r| r.get(*x_index as usize))
        else {
            continue;
        };
        sum_delta += (new_value - current).abs();
        sum_current += current.abs();
        n += 1;
    }
    if n == 0 {
        return;
    }
    let mean_current = sum_current / n as f64;
    let mean_delta = sum_delta / n as f64;
    if mean_current > f64::MIN_POSITIVE && mean_delta > mean_current * 0.10 {
        warnings.push(format!(
            "table '{table_name}': the {n} accepted edits shift the edited cells' mean by {:.0}% (mean {:.2}, mean |Δ| {:.2}) — make sure that is intended",
            100.0 * mean_delta / mean_current,
            mean_current,
            mean_delta
        ));
    }
}

impl Backend {
    /// [`Self::agent_apply_proposals_inner`], recorded in the change
    /// history as the assistant's.
    pub async fn agent_apply_proposals(
        &self,
        request: ApplyProposalsRequest,
    ) -> BackendResult<ApplyProposalsResponse> {
        use libretune_core::tune::history::Source;
        self.record_history(Source::You).await;
        let applied = self.agent_apply_proposals_inner(request).await;
        self.record_history(Source::Assistant).await;
        applied
    }

    /// List all saved chats for the current project.
    pub async fn agent_list_chats(&self) -> BackendResult<Vec<ChatSummary>> {
        let proj = self.current_project.lock().await;
        let Some(project) = proj.as_ref() else {
            return Ok(Vec::new());
        };
        let dir = chats_dir(&project.path);
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut summaries: Vec<ChatSummary> = Vec::new();
        let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(chat) = serde_json::from_str::<ChatHistory>(&content) {
                    summaries.push(ChatSummary {
                        id: chat.id,
                        title: chat.title,
                        message_count: chat.messages.len(),
                        created_at: chat.created_at,
                        updated_at: chat.updated_at,
                    });
                }
            }
        }
        // Most-recently-updated first.
        summaries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(summaries)
    }

    /// Take API keys out of a chat's messages; whether there were any.
    fn strip_keys(&self, chat: &mut ChatHistory) -> bool {
        let secret = self.load_settings().ai_api_key;
        let mut found = false;
        for message in &mut chat.messages {
            let clean = libretune_core::llm::redact::strip_keys(&message.content, &secret);
            found |= clean != message.content;
            message.content = clean;
        }
        found
    }

    /// Load a full chat by id.
    pub async fn agent_load_chat(&self, chat_id: String) -> BackendResult<ChatHistory> {
        let proj = self.current_project.lock().await;
        let Some(project) = proj.as_ref() else {
            return Err("No project loaded".to_string().into());
        };
        let path = chat_file(&project.path, &chat_id)?;
        let content = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read chat {chat_id}: {e}"))?;
        let mut chat: ChatHistory = serde_json::from_str(&content).map_err(|e| e.to_string())?;
        // Errors saved by an older version may hold the key of the day.
        if self.strip_keys(&mut chat) {
            let json = serde_json::to_string_pretty(&chat).map_err(|e| e.to_string())?;
            std::fs::write(&path, json).map_err(|e| e.to_string())?;
        }
        Ok(chat)
    }

    /// Save (create or update) a chat. Returns the saved chat with timestamps set.
    pub async fn agent_save_chat(&self, mut chat: ChatHistory) -> BackendResult<ChatHistory> {
        let proj = self.current_project.lock().await;
        let Some(project) = proj.as_ref() else {
            return Err("No project loaded".to_string().into());
        };
        let path = chat_file(&project.path, &chat.id)?;
        std::fs::create_dir_all(chats_dir(&project.path)).map_err(|e| e.to_string())?;

        let now = chrono::Utc::now().to_rfc3339();
        if chat.created_at.is_empty() {
            chat.created_at = now.clone();
        }
        chat.updated_at = now;
        self.strip_keys(&mut chat);

        let json = serde_json::to_string_pretty(&chat).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
        Ok(chat)
    }

    /// Delete a chat by id.
    pub async fn agent_delete_chat(&self, chat_id: String) -> BackendResult<()> {
        let proj = self.current_project.lock().await;
        let Some(project) = proj.as_ref() else {
            return Err("No project loaded".to_string().into());
        };
        let path = chat_file(&project.path, &chat_id)?;
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Check whether the assistant is configured and enabled. Cheap pre-flight.
    pub async fn agent_status(&self) -> BackendResult<AgentStatus> {
        let s = self.load_settings();
        // Treat an empty provider as the default ("openai") so the configured-flag
        // isn't falsely false for setups that only set a base URL + key + model.
        let provider = if s.ai_provider.is_empty() {
            "openai".to_string()
        } else {
            s.ai_provider.clone()
        };
        let uses_chatgpt = provider == "chatgpt";
        let model = if uses_chatgpt {
            &s.ai_chatgpt_model
        } else {
            &s.ai_model
        };
        let configured = !model.is_empty() && (!uses_chatgpt || crate::chatgpt::connected(self));
        Ok(AgentStatus {
            enabled: s.ai_assistant_enabled,
            risk_acknowledged: s.ai_risk_acknowledged,
            provider,
            model: model.clone(),
            capability_tier: s.ai_capability_tier.clone(),
            configured,
        })
    }

    /// Run one assistant turn. Returns a [`Proposal`] for the review queue.
    ///
    /// Does not apply anything. The frontend renders `proposal.proposed` as a
    /// reviewable list; the user explicitly approves items before
    /// `agent_apply_proposals` stages them to the working tune.
    pub async fn agent_send_message(
        self: &Arc<Self>,
        request: AgentTurnRequest,
    ) -> BackendResult<Proposal> {
        let s = self.load_settings();

        // Gate: must be enabled + risk-acknowledged.
        if !s.ai_assistant_enabled {
            return Err("AI assistant is not enabled".to_string().into());
        }
        if !s.ai_risk_acknowledged {
            return Err("AI assistant risk acknowledgement is missing"
                .to_string()
                .into());
        }

        let client = if s.ai_provider == "chatgpt" {
            let token = crate::chatgpt::access_token(self).await?;
            LlmClient::chatgpt_plan(token, s.ai_chatgpt_model)
        } else {
            LlmClient::new(&config_from_settings(&s))
        }
        .map_err(|e| e.to_string())?;
        let executor = LiveReadExecutor::new(Arc::clone(self), request.unit_prefs.clone());

        let history: Vec<Message> = request.history.into_iter().map(Into::into).collect();
        let inputs = OrchestratorInputs {
            history,
            user_message: request.user_message,
            system_prompt: request.system_prompt,
            // Gate the tool catalogue (and propose mapping) to the configured
            // tier. `parse` collapses unknown values to the read-only tier.
            capability_tier: tools::CapabilityTier::parse(&s.ai_capability_tier),
            lua: request.lua,
        };

        // Spawn the turn so it can be aborted by `agent_stop` (mirrors the realtime
        // stream pattern). A oneshot channel carries the result back; if the task
        // is aborted, the sender drops and the receiver resolves to a RecvError,
        // which we surface as the sentinel "__cancelled__" so the frontend can
        // treat it as a user-initiated stop rather than an error.
        let progress = AgentProgressEmitter {
            session: Arc::clone(self),
        };
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<Proposal, String>>();
        let handle = tokio::spawn(async move {
            let result = run_turn_observed(&client, &inputs, Some(&executor), Some(&progress))
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });

        // Store the handle so agent_stop can abort it. Replace any prior handle.
        {
            let mut guard = self.agent_task.lock().await;
            if let Some(old) = guard.take() {
                old.abort();
            }
            *guard = Some(handle);
        }

        // Await the result. A RecvError means the task was aborted (cancelled).
        match rx.await {
            Ok(Ok(mut proposal)) => {
                self.limit_proposal(&mut proposal).await;
                // Post-process: attach pin-conflict warnings to any constant
                // proposals (the model cannot see pin state; the user must).
                append_pin_conflict_warnings(self, &mut proposal).await;
                Ok(proposal)
            }
            Ok(Err(e)) => Err(e.into()),
            Err(_) => {
                // Clear the now-finished handle.
                let mut guard = self.agent_task.lock().await;
                *guard = None;
                Err("__cancelled__".into())
            }
        }
    }

    /// Cancel an in-flight assistant turn (the "Stop" button).
    /// Aborts the spawned task; the awaiting `agent_send_message` resolves to the
    /// sentinel error `"__cancelled__"`.
    pub async fn agent_stop(&self) -> BackendResult<()> {
        let mut guard = self.agent_task.lock().await;
        if let Some(handle) = guard.take() {
            handle.abort();
        }
        Ok(())
    }

    /// Apply a list of approved actions to the working tune.
    ///
    /// Two phases:
    ///
    /// 1. Every action is checked again, against the loaded definition and the
    ///    change limits from the values now in the tune; one that fails is
    ///    skipped with an error in the result.
    /// 2. The others are *applied*: table edits and bulk operations are
    ///    coalesced per table into a single write through the same
    ///    internal path the table editors use, and constants go through
    ///    `update_constant_internal` (which also runs the pin-conflict guard for
    ///    bits constants).
    ///
    /// **Nothing is burned to the ECU** — writes go to the working tune (and
    /// ECU RAM when connected, exactly like a manual table edit), and the tune
    /// is flagged modified so the user is prompted to burn afterward.
    async fn agent_apply_proposals_inner(
        &self,
        request: ApplyProposalsRequest,
    ) -> BackendResult<ApplyProposalsResponse> {
        // --- Phase 1: check every action again, against the definition and the
        // values now in the tune. Nothing is written yet.
        let mut tiers = Vec::with_capacity(request.actions.len());
        let mut refused: Vec<Option<String>> = Vec::with_capacity(request.actions.len());
        {
            let def = self.definition.lock().await;
            for action in &request.actions {
                tiers.push(match action {
                    Action::ConstantChange { constant_name, .. } => Some(match def.as_ref() {
                        Some(def) => libretune_core::agent::setting_safety_tier(def, constant_name),
                        None => ConstantSafetyTier::Dangerous,
                    }),
                    _ => None,
                });
                let checked = crate::agent_limits::check(action, def.as_ref());
                refused.push(checked.err().map(|errors| errors.join("; ")));
            }
        } // definition lock released here
        let table_writes = self.recheck_approved(&request, &mut refused).await;
        let mut results: Vec<ApplyResult> = refused
            .into_iter()
            .zip(tiers)
            .map(|(error, safety_tier)| ApplyResult {
                applied: error.is_none(),
                error,
                safety_tier,
            })
            .collect();

        let mut batch_warnings: Vec<String> = Vec::new();

        // --- Pre-apply restore point ------------------------------------------
        // Snapshot the tune BEFORE any write so the user can roll the whole
        // apply back from Restore Points. Only when something will actually be
        // written; failure is a warning, not a blocker (the writes themselves
        // are still validated and user-approved).
        let mut restore_point: Option<String> = None;
        if results.iter().any(|r| r.applied) {
            match crate::restore_points::create_restore_point_internal(self).await {
                Ok(rp) => restore_point = Some(rp.filename),
                Err(e) => {
                    batch_warnings.push(format!("could not create a pre-apply restore point: {e}"))
                }
            }
        }

        // --- Phase 2: apply. A table's changes cost ONE write, and fail as a
        // unit: a partial grid is never written.
        for write in table_writes {
            let (table_name, indexes) = (&write.table, &write.indexes);
            // Individually-bounded edits can still walk a whole table. Warn —
            // do not block — when the accepted cell edits for this table shift
            // their mean by >10%.
            push_drift_warning(
                &mut batch_warnings,
                &write.before,
                table_name,
                indexes,
                &request.actions,
            );
            let outcome = crate::table_internals::update_table_z_values_internal(
                self,
                table_name,
                write.after,
            )
            .await;

            if let Err(e) = outcome {
                for &i in indexes {
                    results[i] = ApplyResult {
                        applied: false,
                        error: Some(e.clone()),
                        safety_tier: results[i].safety_tier,
                    };
                }
            }
        }

        // Constants apply individually through the standard constant write path
        // (cache + tune mirror + optional ECU RAM write + pin-conflict guard).
        for (i, action) in request.actions.iter().enumerate() {
            if !results[i].applied {
                continue;
            }
            if let Action::ConstantChange {
                constant_name,
                new_value,
                ..
            } = action
            {
                if let Err(e) = crate::constant_update::update_constant_internal(
                    self,
                    constant_name.clone(),
                    *new_value,
                )
                .await
                {
                    results[i] = ApplyResult {
                        applied: false,
                        error: Some(e),
                        safety_tier: results[i].safety_tier,
                    };
                }
            }
        }

        // The write paths above already set `tune_modified`; keep the explicit
        // flag so a future write path that forgets cannot silently skip the
        // "unsaved changes" prompt.
        if results.iter().any(|r| r.applied) {
            *self.tune_modified.lock().await = true;
        }

        // --- Git traceability (per auto_commit_on_save) ------------------------
        // "always": save the tune to the project file and commit — the AI
        // changes only exist on disk after a save, so committing without saving
        // would record the previous self. "ask": hand the frontend a prepared
        // commit message to offer after the user saves. "never": nothing.
        let mut auto_committed: Option<String> = None;
        let mut suggest_commit: Option<String> = None;
        if results.iter().any(|r| r.applied) {
            let settings = self.load_settings();
            let applied: Vec<Action> = results
                .iter()
                .enumerate()
                .filter(|(_, r)| r.applied)
                .map(|(i, _)| request.actions[i].clone())
                .collect();
            let message = ai_commit_message(&applied);
            match settings.auto_commit_on_save.as_str() {
                "always" => {
                    match self.save_tune_to_project().await {
                        Ok(()) => {
                            match self.commit_project_state(&message).await {
                                Ok(sha) => auto_committed = Some(sha),
                                // No repository is a skip, not a failure.
                                Err(crate::BackendError::NoGitRepository) => {}
                                Err(e) => {
                                    batch_warnings.push(format!(
                                        "tune saved, but the auto-commit failed: {e}"
                                    ));
                                }
                            }
                        }
                        Err(e) => {
                            batch_warnings.push(format!(
                                "auto-commit skipped — could not save the tune: {e}"
                            ));
                        }
                    }
                }
                "ask" => suggest_commit = Some(message),
                _ => {}
            }
        }

        Ok(ApplyProposalsResponse {
            results,
            batch_warnings,
            restore_point,
            auto_committed,
            suggest_commit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(x: u16, y: u16, new_value: f64) -> Action {
        Action::TableEdit {
            table_name: "veTable1".into(),
            x_index: x,
            y_index: y,
            new_value,
            old_value: None,
        }
    }

    #[test]
    fn drift_warning_fires_on_large_shift() {
        let z = vec![vec![100.0; 4]; 4];
        let actions = vec![edit(0, 0, 120.0), edit(1, 0, 125.0)];
        let mut warnings = Vec::new();
        push_drift_warning(&mut warnings, &z, "veTable1", &[0, 1], &actions);
        assert_eq!(warnings.len(), 1, "should warn: mean shift ~22%");
        assert!(warnings[0].contains("veTable1"));
    }

    #[test]
    fn drift_warning_silent_on_small_shift() {
        let z = vec![vec![100.0; 4]; 4];
        let actions = vec![edit(0, 0, 105.0), edit(1, 0, 103.0)];
        let mut warnings = Vec::new();
        push_drift_warning(&mut warnings, &z, "veTable1", &[0, 1], &actions);
        assert!(warnings.is_empty(), "4% shift should not warn");
    }

    #[test]
    fn drift_warning_ignores_bulk_ops_and_out_of_range() {
        let z = vec![vec![100.0; 2]; 2];
        let actions = vec![
            edit(9, 9, 500.0), // out of range — skipped, no panic
            Action::BulkOperation {
                operation: "scale".into(),
                table_name: "veTable1".into(),
                cells: vec![(0, 0)],
                parameters: Default::default(),
                old_values: None,
            },
        ];
        let mut warnings = Vec::new();
        push_drift_warning(&mut warnings, &z, "veTable1", &[0, 1], &actions);
        assert!(warnings.is_empty());
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use serde_json::{json, Value};
    use std::sync::Mutex;

    /// A VE table over rpm × MAP, a temperature, an on/off feature, and two
    /// live channels.
    const AGENT_INI: &str = r#"
[MegaTune]
signature = "agent test 1"

[TunerStudio]
signature = "agent test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
cltWarn = scalar, U08, 1, "C", 1, -40, -40, 215, 0
injLayout = bits, U08, 2, [0:0], "Paired", "Sequential"
veTable = array, U08, 3, [2x2], "%", 1, 0, 0, 255, 0
rpmBins = array, U08, 7, [2], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 9, [2], "kPa", 1, 0, 0, 255, 0

[OutputChannels]
ochBlockSize = 4
rpm = scalar, U16, 0, "rpm", 1, 0
map = scalar, U08, 2, "kPa", 1, 0

[TableEditor]
table = veTbl, veMap, "VE Table", 1
xBins = rpmBins, rpm
yBins = mapBins, map
zBins = veTable
"#;

    /// A session with [`AGENT_INI`]'s project open, connected to a
    /// simulated ECU and synced from it, so the tune has every page. Keep
    /// the simulator for the length of the test; hold [`INI_SYMBOLS`].
    async fn tuned_session() -> (
        Arc<Backend>,
        Arc<crate::testing::RecordingHost>,
        tempfile::TempDir,
        libretune_core::simulator::EcuSimulator,
    ) {
        tuned_session_of(AGENT_INI).await
    }

    async fn tuned_session_of(
        ini: &str,
    ) -> (
        Arc<Backend>,
        Arc<crate::testing::RecordingHost>,
        tempfile::TempDir,
        libretune_core::simulator::EcuSimulator,
    ) {
        let (session, host, dir) = session_with_project(ini).await;
        let session = Arc::new(session);
        let ecu = crate::test_fixtures::connect_simulator(&session).await;
        session.sync_ecu_data().await.unwrap();
        // A new project differs from the ECU; take the ECU's tune, as the
        // mismatch dialog lets the user do.
        session.use_ecu_tune().await.unwrap();
        (session, host, dir, ecu)
    }

    fn edit(table: &str, x: u16, y: u16, new_value: f64) -> Action {
        Action::TableEdit {
            table_name: table.into(),
            x_index: x,
            y_index: y,
            new_value,
            old_value: None,
        }
    }

    fn constant(name: &str, new_value: f64) -> Action {
        Action::ConstantChange {
            constant_name: name.into(),
            new_value,
            old_value: None,
        }
    }

    async fn apply(session: &Backend, actions: Vec<Action>) -> ApplyProposalsResponse {
        session
            .agent_apply_proposals(ApplyProposalsRequest {
                actions,
                cells: Vec::new(),
            })
            .await
            .unwrap()
    }

    /// The tune's own values, set as the user would: no limits apply.
    async fn set(session: &Backend, ve: [[f64; 2]; 2], settings: &[(&str, f64)]) {
        let ve = ve.iter().map(|r| r.to_vec()).collect();
        crate::table_internals::update_table_z_values_internal(session, "veTbl", ve)
            .await
            .unwrap();
        for (name, value) in settings {
            crate::constant_update::update_constant_internal(session, name.to_string(), *value)
                .await
                .unwrap();
        }
    }

    async fn read(executor: &LiveReadExecutor, tool: &str, arguments: Value) -> Value {
        assert!(executor.handles(tool), "{tool}");
        serde_json::from_str(&executor.execute(tool, &arguments.to_string()).await).unwrap()
    }

    fn chat(id: &str, created_at: &str, messages: usize) -> ChatHistory {
        ChatHistory {
            id: id.into(),
            title: format!("chat {id}"),
            messages: (0..messages)
                .map(|i| ChatMessage {
                    role: if i % 2 == 0 { "user" } else { "assistant" }.into(),
                    content: format!("message {i}"),
                })
                .collect(),
            created_at: created_at.into(),
            updated_at: String::new(),
            pending: Vec::new(),
            decisions: Vec::new(),
            tokens: 0,
        }
    }

    #[tokio::test]
    async fn chats_need_a_project() {
        let session = Backend::for_test();
        assert!(session.agent_list_chats().await.unwrap().is_empty());
        for err in [
            session.agent_load_chat("a".into()).await.unwrap_err(),
            session.agent_save_chat(chat("a", "", 1)).await.unwrap_err(),
            session.agent_delete_chat("a".into()).await.unwrap_err(),
        ] {
            assert_eq!(err.to_string(), "No project loaded");
        }
    }

    #[tokio::test]
    async fn chats_are_saved_listed_newest_first_loaded_and_deleted() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AGENT_INI).await;
        assert!(session.agent_list_chats().await.unwrap().is_empty());

        let first = session.agent_save_chat(chat("one", "", 2)).await.unwrap();
        assert!(!first.created_at.is_empty());
        assert_eq!(first.updated_at, first.created_at);
        // Saving again keeps when it was created.
        let second = session
            .agent_save_chat(chat("two", "2020-01-01T00:00:00+00:00", 3))
            .await
            .unwrap();
        assert_eq!(second.created_at, "2020-01-01T00:00:00+00:00");

        // Files that are not chats are skipped.
        let dir = chats_dir(&session.current_project.lock().await.as_ref().unwrap().path);
        std::fs::write(dir.join("notes.txt"), "not a chat").unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();

        let list = session.agent_list_chats().await.unwrap();
        assert_eq!(
            list.iter()
                .map(|c| (c.id.as_str(), c.message_count))
                .collect::<Vec<_>>(),
            [("two", 3), ("one", 2)]
        );
        assert_eq!(list[0].title, "chat two");

        let loaded = session.agent_load_chat("one".into()).await.unwrap();
        assert_eq!(loaded.messages[1].content, "message 1");
        assert_eq!(loaded.messages[1].role, "assistant");

        session.agent_delete_chat("one".into()).await.unwrap();
        // Deleting a chat that is gone is not an error.
        session.agent_delete_chat("one".into()).await.unwrap();
        assert!(session
            .agent_load_chat("one".into())
            .await
            .unwrap_err()
            .to_string()
            .starts_with("Failed to read chat one:"));
        assert_eq!(session.agent_list_chats().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_key_in_an_old_chats_error_is_taken_out_of_its_file() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AGENT_INI).await;
        session.agent_save_chat(chat("old", "", 1)).await.unwrap();
        let project = session.current_project.lock().await;
        let file = chat_file(&project.as_ref().unwrap().path, "old").unwrap();
        drop(project);
        let text = std::fs::read_to_string(&file).unwrap();
        let leaked = "error sending request for url (https://x.test/m?key=AIzaOld)";
        std::fs::write(&file, text.replace("message 0", leaked)).unwrap();

        let loaded = session.agent_load_chat("old".into()).await.unwrap();
        assert!(!loaded.messages[0].content.contains("AIzaOld"));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("AIzaOld"));

        // And none is saved.
        let mut chat = loaded;
        chat.messages[0].content = leaked.into();
        session.agent_save_chat(chat).await.unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("AIzaOld"));
    }

    #[tokio::test]
    async fn a_chat_id_cannot_reach_a_file_outside_the_chats_folder() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AGENT_INI).await;
        let project = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        // A file the user keeps one folder above the chats.
        let outside = project.join("projectCfg").join("secret.json");
        let chat_json = serde_json::to_string(&chat("secret", "", 1)).unwrap();
        std::fs::write(&outside, &chat_json).unwrap();

        let too_long = "a".repeat(129);
        for id in [
            "../secret",
            "..\\secret",
            "sub/secret",
            "C:secret",
            "/tmp/secret",
            "",
            "chat one",
            too_long.as_str(),
        ] {
            let refused = |err: crate::BackendError| {
                assert_eq!(err.to_string(), format!("Invalid chat id: {id:?}"));
            };
            refused(session.agent_load_chat(id.into()).await.unwrap_err());
            refused(session.agent_save_chat(chat(id, "", 1)).await.unwrap_err());
            refused(session.agent_delete_chat(id.into()).await.unwrap_err());
        }
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), chat_json);

        // The ids the app makes are accepted.
        let id = "chat-1733812345678-k3j9x2";
        session.agent_save_chat(chat(id, "", 1)).await.unwrap();
        assert_eq!(session.agent_load_chat(id.into()).await.unwrap().id, id);
        session.agent_delete_chat(id.into()).await.unwrap();
    }

    #[tokio::test]
    async fn status_reports_the_provider_model_and_whether_it_is_set_up() {
        let session = Backend::for_test();
        let status = session.agent_status().await.unwrap();
        assert!(!status.enabled && !status.risk_acknowledged);
        assert_eq!(status.provider, "openai");
        assert!(!status.configured);

        session.with_settings(|s| {
            s.ai_provider = "anthropic".into();
            s.ai_model = "claude-test".into();
            s.ai_capability_tier = "tune".into();
        });
        let status = session.agent_status().await.unwrap();
        assert_eq!(
            (status.provider.as_str(), status.model.as_str()),
            ("anthropic", "claude-test")
        );
        assert_eq!(status.capability_tier, "tune");
        assert!(status.configured);

        // ChatGPT needs its own model and a signed-in account.
        session.with_settings(|s| {
            s.ai_provider = "chatgpt".into();
            s.ai_chatgpt_model = "gpt-test".into();
        });
        let status = session.agent_status().await.unwrap();
        assert_eq!(status.model, "gpt-test");
        assert!(!status.configured);
        crate::chatgpt::tests::sign_in_offline(&session, i64::MAX / 2);
        assert!(session.agent_status().await.unwrap().configured);
    }

    #[tokio::test]
    async fn approved_proposals_are_written_and_a_restore_point_taken_first() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session().await;
        set(&session, [[50.0, 40.0], [0.0, 50.0]], &[("reqFuel", 11.0)]).await;

        let response = apply(
            &session,
            vec![
                edit("veTbl", 0, 0, 60.0),
                edit("veTbl", 1, 0, 32.0),
                constant("reqFuel", 12.0),
                edit("noSuchTable", 0, 0, 1.0),
                constant("noSuchConstant", 1.0),
            ],
        )
        .await;
        let applied: Vec<bool> = response.results.iter().map(|r| r.applied).collect();
        assert_eq!(applied, [true, true, true, false, false]);
        assert!(response.results[3].error.is_some());
        assert!(response.results[2].safety_tier.is_some());
        assert!(response.results[0].safety_tier.is_none());
        assert!(response.restore_point.is_some());
        assert!(*session.tune_modified.lock().await);
        // 50 → 60 and 40 → 32 is a large shift for these cells.
        assert_eq!(
            response.batch_warnings.len(),
            1,
            "{:?}",
            response.batch_warnings
        );
        assert!(response.batch_warnings[0].starts_with("table 'veTbl': the 2 accepted edits"));
        // The default is to offer a commit after the user saves.
        assert_eq!(
            response.suggest_commit.as_deref(),
            Some("AI assistant: 3 changes (table:veTbl ×2, const:reqFuel ×1)")
        );
        assert_eq!(response.auto_committed, None);

        let table = crate::table_internals::get_table_data_internal(&session, "veTbl")
            .await
            .unwrap();
        assert_eq!(table.z_values, [[60.0, 32.0], [0.0, 50.0]]);
        let req_fuel = session.get_constant_value("reqFuel".into()).await.unwrap();
        assert_eq!(req_fuel, 12.0);

        // Nothing valid: nothing written, no restore point, no commit offer.
        let response = apply(&session, vec![edit("noSuchTable", 0, 0, 1.0)]).await;
        assert_eq!(response.restore_point, None);
        assert_eq!(response.suggest_commit, None);
    }

    #[tokio::test]
    async fn with_auto_commit_on_an_apply_is_saved_and_committed() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session().await;
        session.with_settings(|s| s.auto_commit_on_save = "always".into());

        // No repository: saved, nothing committed, nothing to warn about.
        let response = apply(&session, vec![constant("reqFuel", 5.0)]).await;
        assert_eq!(response.auto_committed, None);
        assert!(
            response.batch_warnings.is_empty(),
            "{:?}",
            response.batch_warnings
        );

        session.git_init_project().await.unwrap();
        let response = apply(&session, vec![constant("reqFuel", 6.0)]).await;
        let sha = response.auto_committed.expect("committed");
        let history = session.git_history(Some(1)).await.unwrap();
        assert_eq!(history[0].sha_short, sha);
        assert_eq!(
            history[0].message.trim(),
            "AI assistant: 1 change (const:reqFuel ×1)"
        );

        session.with_settings(|s| s.auto_commit_on_save = "never".into());
        let response = apply(&session, vec![constant("reqFuel", 7.0)]).await;
        assert_eq!(
            (response.auto_committed, response.suggest_commit),
            (None, None)
        );
    }

    #[tokio::test]
    async fn the_read_tools_answer_from_the_loaded_tune() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session().await;
        set(
            &session,
            [[40.0, 0.0], [0.0, 70.0]],
            &[("cltWarn", 100.0), ("reqFuel", 9.0)],
        )
        .await;
        let raw = LiveReadExecutor::new(Arc::clone(&session), None);
        assert!(!raw.handles("propose_table_edit"));

        let tables = read(&raw, "list_tables", json!({})).await;
        assert_eq!(tables["tables"][0]["name"], "veTbl");
        assert_eq!(tables["tables"][0]["dimensions"], json!([2, 2]));
        let features = read(&raw, "list_features", json!({})).await;
        assert_eq!(features["features"][0]["name"], "injLayout");
        assert_eq!(
            features["features"][0]["options"],
            json!(["Paired", "Sequential"])
        );

        let table = read(&raw, "read_table", json!({ "table_name": "veTbl" })).await;
        assert_eq!(table["z_values"], json!([[40.0, 0.0], [0.0, 70.0]]));
        let missing = read(&raw, "read_table", json!({ "table_name": "nope" })).await;
        assert!(missing["error"]
            .as_str()
            .unwrap()
            .starts_with("could not read table 'nope'"));

        let clt = read(&raw, "read_constant", json!({ "name": "cltWarn" })).await;
        assert_eq!(
            (clt["current_value"].clone(), clt["units"].clone()),
            (json!(100.0), json!("C"))
        );
        assert_eq!(clt["original_value"], Value::Null);
        // In the user's units, with the raw value alongside.
        let fahrenheit = LiveReadExecutor::new(
            Arc::clone(&session),
            Some(UnitPrefs {
                temperature: Some("F".into()),
                ..Default::default()
            }),
        );
        let clt = read(&fahrenheit, "read_constant", json!({ "name": "cltWarn" })).await;
        assert_eq!(clt["current_value"], json!(212.0));
        assert_eq!(clt["min"], json!(-40.0));
        assert_eq!(
            clt["original_value"],
            json!({ "value": 100.0, "units": "C" })
        );
        let unknown = read(&raw, "read_constant", json!({ "name": "nope" })).await;
        assert_eq!(unknown["error"], "constant 'nope' not found");

        let summary = read(
            &raw,
            "summarize_tune_context",
            json!({ "table_name": "veTbl" }),
        )
        .await;
        assert!(summary.get("error").is_none(), "{summary}");
        let health = read(&raw, "tune_health_check", json!({ "table_name": "veTbl" })).await;
        assert!(health.get("error").is_none(), "{health}");
        let nope = read(&raw, "tune_health_check", json!({ "table_name": "nope" })).await;
        assert!(nope["error"]
            .as_str()
            .unwrap()
            .starts_with("could not read table 'nope'"));

        // One poll of the live channels.
        let snapshot = read(&raw, "get_realtime_snapshot", json!({})).await;
        assert_eq!(snapshot["total_channels_available"], 2, "{snapshot}");

        for (tool, message) in [
            ("read_table", "read_table requires 'table_name'"),
            ("read_constant", "read_constant requires 'name'"),
            (
                "summarize_tune_context",
                "summarize_tune_context requires 'table_name'",
            ),
            (
                "tune_health_check",
                "tune_health_check requires 'table_name'",
            ),
        ] {
            assert_eq!(read(&raw, tool, json!({})).await["error"], message);
        }
        let other: Value =
            serde_json::from_str(&raw.execute("propose_table_edit", "{}").await).unwrap();
        assert_eq!(other["error"], "unhandled read tool 'propose_table_edit'");
    }

    #[tokio::test]
    async fn the_read_tools_need_an_ini() {
        let session = Arc::new(Backend::for_test());
        let raw = LiveReadExecutor::new(session, None);
        for (tool, args) in [
            ("list_tables", json!({})),
            ("list_features", json!({})),
            ("read_constant", json!({ "name": "x" })),
        ] {
            assert_eq!(
                read(&raw, tool, args).await["error"],
                "No INI definition loaded"
            );
        }
    }

    #[tokio::test]
    async fn the_datalog_tool_summarizes_or_tails_a_saved_log() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AGENT_INI).await;
        let session = Arc::new(session);
        let raw = LiveReadExecutor::new(Arc::clone(&session), None);

        // Nothing recorded yet.
        let empty = read(&raw, "query_datalog", json!({})).await;
        assert_eq!(empty["entry_count"], 0);

        let datalogs = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .join("datalogs");
        std::fs::create_dir_all(&datalogs).unwrap();
        std::fs::write(
            datalogs.join("drive.csv"),
            "Time,rpm,map\n0,800,30\n0.5,1200,40\n1,1000,35\n",
        )
        .unwrap();

        let summary = read(&raw, "query_datalog", json!({ "log": "drive.csv" })).await;
        assert_eq!(summary["mode"], "summary");
        assert_eq!(summary["entry_count"], 3);
        assert_eq!(summary["duration_s"], 1.0);
        let rpm = summary["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["channel"] == "rpm")
            .unwrap()
            .clone();
        assert_eq!(
            rpm,
            json!({ "channel": "rpm", "min": 800.0, "max": 1200.0, "mean": 1000.0, "last": 1000.0, "samples": 3 })
        );

        let tail = read(
            &raw,
            "query_datalog",
            json!({ "log": "drive.csv", "mode": "tail", "channels": ["MAP"] }),
        )
        .await;
        assert_eq!(tail["mode"], "tail");
        assert_eq!(tail["rows"][1], json!({ "t": 0.5, "map": 40.0 }));

        let missing = read(&raw, "query_datalog", json!({ "log": "gone.csv" })).await;
        assert!(missing["error"]
            .as_str()
            .unwrap()
            .starts_with("could not read log 'gone.csv'"));
        assert_eq!(missing["available_logs"], json!(["drive.csv"]));
    }

    /// A stand-in for an OpenAI-compatible model: answers each
    /// `/chat/completions` request with the next of `replies` (a message's
    /// content and tool calls), and keeps the requests.
    async fn fake_model(replies: Vec<Value>) -> (String, Arc<Mutex<Vec<Value>>>) {
        use axum::{routing::post, Json, Router};
        let requests = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(std::collections::VecDeque::from(replies)));
        let seen = Arc::clone(&requests);
        let router = Router::new().route(
            "/chat/completions",
            post(move |Json(body): Json<Value>| {
                let (seen, replies) = (Arc::clone(&seen), Arc::clone(&replies));
                async move {
                    seen.lock().unwrap().push(body);
                    let reply = replies.lock().unwrap().pop_front();
                    match reply {
                        Some(message) => {
                            let finish = if message.get("tool_calls").is_some() {
                                "tool_calls"
                            } else {
                                "stop"
                            };
                            Json(json!({
                                "choices": [{ "message": message, "finish_reason": finish }],
                                "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
                            }))
                        }
                        // Out of replies: hang, as a slow model would.
                        None => {
                            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                            Json(json!({}))
                        }
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, requests)
    }

    fn tool_call(id: &str, name: &str, arguments: Value) -> Value {
        json!({
            "id": id,
            "type": "function",
            "function": { "name": name, "arguments": arguments.to_string() }
        })
    }

    fn use_model(session: &Backend, url: &str) {
        session.with_settings(|s| {
            s.ai_risk_acknowledged = true;
            s.ai_assistant_enabled = true;
            s.ai_provider = "openai".into();
            s.ai_base_url = url.into();
            s.ai_api_key = "sk-test".into();
            s.ai_model = "test-model".into();
            s.ai_capability_tier = "tune".into();
        });
    }

    fn request(message: &str) -> AgentTurnRequest {
        AgentTurnRequest {
            user_message: message.into(),
            history: vec![
                SerializedMessage {
                    role: "user".into(),
                    content: "earlier question".into(),
                },
                SerializedMessage {
                    role: "assistant".into(),
                    content: "earlier answer".into(),
                },
            ],
            system_prompt: "You tune engines.".into(),
            unit_prefs: None,
            lua: false,
        }
    }

    #[tokio::test]
    async fn a_turn_needs_the_assistant_enabled_and_the_risk_acknowledged() {
        let session = Arc::new(Backend::for_test());
        let err = session.agent_send_message(request("hi")).await.unwrap_err();
        assert_eq!(err.to_string(), "AI assistant is not enabled");
        session.with_settings(|s| s.ai_assistant_enabled = true);
        let err = session.agent_send_message(request("hi")).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "AI assistant risk acknowledgement is missing"
        );
        // ChatGPT without a signed-in account.
        session.with_settings(|s| {
            s.ai_risk_acknowledged = true;
            s.ai_provider = "chatgpt".into();
        });
        let err = session.agent_send_message(request("hi")).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "Sign in with ChatGPT in AI Assistant settings."
        );
    }

    #[tokio::test]
    async fn a_turn_reads_the_tune_then_proposes_and_reports_its_progress() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, host, _dir, _ecu) = tuned_session().await;
        set(&session, [[40.0, 0.0], [0.0, 0.0]], &[]).await;
        let (url, requests) = fake_model(vec![
            json!({ "content": "Let me look.", "tool_calls": [
                tool_call("c1", "read_table", json!({ "table_name": "veTbl" }))
            ]}),
            json!({ "content": "Raise that cell.", "tool_calls": [
                tool_call("c2", "propose_table_edit", json!({
                    "table_name": "veTbl", "x_index": 0, "y_index": 0,
                    "new_value": 42.0, "reason": "lean"
                }))
            ]}),
        ])
        .await;
        use_model(&session, &url);

        let proposal = session
            .agent_send_message(request("Is my VE table OK?"))
            .await
            .unwrap();
        assert_eq!(proposal.reply, "Raise that cell.");
        assert_eq!(proposal.proposed.len(), 1);
        assert!(matches!(
            proposal.proposed[0].action,
            Action::TableEdit { x_index: 0, y_index: 0, new_value, .. } if new_value == 42.0
        ));

        let progress: Vec<AgentProgress> = host
            .events()
            .into_iter()
            .filter_map(|e| match e {
                Event::AgentProgress(p) => Some(p),
                _ => None,
            })
            // What it reads is said in words; the words are checked below.
            .map(|p| match p {
                AgentProgress::ReadingTool {
                    round, tool, done, ..
                } => {
                    assert!(done.starts_with("Read "), "{done}");
                    AgentProgress::ReadingTool {
                        round,
                        tool,
                        doing: String::new(),
                        done: String::new(),
                    }
                }
                other => other,
            })
            .collect();
        assert_eq!(
            progress,
            [
                AgentProgress::Thinking { round: 0 },
                AgentProgress::ReadingTool {
                    round: 0,
                    tool: "read_table".into(),
                    doing: String::new(),
                    done: String::new(),
                },
                AgentProgress::Thinking { round: 1 },
                AgentProgress::Done { proposal_count: 1 },
            ]
        );

        // The model saw the prompt, the history, the question, and then the
        // table it asked for.
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["model"], "test-model");
        let first: Vec<&str> = requests[0]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["content"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(
            first,
            [
                "You tune engines.",
                "earlier question",
                "earlier answer",
                "Is my VE table OK?"
            ]
        );
        let tool_result = requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap();
        let table: Value = serde_json::from_str(tool_result["content"].as_str().unwrap()).unwrap();
        assert_eq!(table["z_values"][0][0], 40.0);
        // The turn's task is done with.
        assert!(session
            .agent_task
            .lock()
            .await
            .as_ref()
            .unwrap()
            .is_finished());
    }

    /// [`AGENT_INI`] with an ignition table (below zero) and an rpm one (far
    /// past 255).
    fn limits_ini() -> String {
        AGENT_INI.replace("pageSize = 16", "pageSize = 24").replace(
            "[OutputChannels]",
            r#"advTable = array, U08, 11, [2x2], "deg", 1, -40, -40, 70, 0
rpmTable = array, U08, 15, [2x2], "rpm", 100, 0, 0, 25500, 0
[OutputChannels]"#,
        ) + r#"
table = advTbl, advMap, "Ignition Table", 1
xBins = rpmBins, rpm
yBins = mapBins, map
zBins = advTable
table = rpmTbl, rpmMap, "RPM Table", 1
xBins = rpmBins, rpm
yBins = mapBins, map
zBins = rpmTable
"#
    }

    async fn set_table(session: &Backend, table: &str, z: [[f64; 2]; 2]) {
        let z = z.iter().map(|r| r.to_vec()).collect();
        crate::table_internals::update_table_z_values_internal(session, table, z)
            .await
            .unwrap();
    }

    async fn table(session: &Backend, name: &str) -> Vec<Vec<f64>> {
        crate::table_internals::get_table_data_internal(session, name)
            .await
            .unwrap()
            .z_values
    }

    fn scale(table: &str, factor: f64) -> Value {
        json!({
            "table_name": table, "operation": "scale",
            "cells": [[0, 0], [1, 0]], "parameters": { "factor": factor }
        })
    }

    /// A turn in which the model proposes `calls` at once.
    async fn propose(session: &Arc<Backend>, calls: Vec<(&str, Value)>) -> Proposal {
        let calls: Vec<Value> = calls
            .into_iter()
            .enumerate()
            .map(|(i, (name, args))| tool_call(&i.to_string(), name, args))
            .collect();
        let reply = json!({ "content": "Like so.", "tool_calls": calls });
        let (url, _requests) = fake_model(vec![reply]).await;
        use_model(session, &url);
        session.with_settings(|s| s.ai_capability_tier = "config".into());
        session.agent_send_message(request("go")).await.unwrap()
    }

    /// Accept all of `proposal`, as the review does.
    fn accept(proposal: &Proposal) -> ApplyProposalsRequest {
        ApplyProposalsRequest {
            actions: proposal.proposed.iter().map(|p| p.action.clone()).collect(),
            cells: proposal.proposed.iter().map(|p| p.cells.clone()).collect(),
        }
    }

    #[tokio::test]
    async fn a_turns_changes_are_held_to_the_limits_and_written_as_shown() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session_of(&limits_ini()).await;
        set(&session, [[50.0, 20.0], [30.0, 80.0]], &[("reqFuel", 10.0)]).await;
        set_table(&session, "advTbl", [[-10.0, 20.0], [5.0, 68.0]]).await;
        set_table(&session, "rpmTbl", [[6500.0, 900.0], [900.0, 900.0]]).await;

        let cell = |table: &str, x: u16, y: u16, v: f64| {
            let args = json!({ "table_name": table, "x_index": x, "y_index": y, "new_value": v });
            ("propose_table_edit", args)
        };
        let proposal = propose(
            &session,
            vec![
                cell("veTbl", 1, 1, 200.0),
                cell("advTbl", 0, 0, -11.0),
                cell("advTbl", 1, 1, 75.0),
                cell("rpmTbl", 0, 0, 6600.0),
                ("propose_bulk_operation", scale("veTbl", 3.0)),
                (
                    "propose_constant_change",
                    json!({ "name": "reqFuel", "value": 20.0 }),
                ),
                (
                    "propose_constant_change",
                    json!({ "name": "injLayout", "value": 1 }),
                ),
                // Not a number but a whole table: writing one would zero it.
                (
                    "propose_constant_change",
                    json!({ "name": "veTable", "value": 60.0 }),
                ),
                cell("veTbl", 7, 0, 50.0),
            ],
        )
        .await;
        let got: Vec<(Option<f64>, f64, Option<f64>)> = proposal
            .proposed
            .iter()
            .filter_map(|p| match &p.action {
                Action::TableEdit {
                    old_value,
                    new_value,
                    ..
                }
                | Action::ConstantChange {
                    old_value,
                    new_value,
                    ..
                } => Some((*old_value, *new_value, p.clamped_from)),
                _ => None,
            })
            .take(6)
            .collect();
        assert_eq!(
            got,
            [
                (Some(80.0), 90.0, Some(200.0)),
                (Some(-10.0), -11.0, None),
                (Some(68.0), 70.0, Some(75.0)),
                (Some(6500.0), 6510.0, Some(6600.0)),
                (Some(10.0), 12.0, Some(20.0)),
                (Some(0.0), 1.0, None),
            ]
        );
        let bulk = &proposal.proposed[4];
        assert_eq!(
            bulk.cells
                .iter()
                .map(|c| (c.x, c.y, c.old, c.new))
                .collect::<Vec<_>>(),
            [(0, 0, 50.0, 60.0), (1, 0, 20.0, 24.0)]
        );
        assert!(bulk.clamp_reason.as_deref().unwrap().starts_with("2 of 2"));
        let valid: Vec<bool> = proposal
            .proposed
            .iter()
            .map(|p| matches!(p.validation, ValidationResult::Ok { .. }))
            .collect();
        // Nothing in this definition says what injLayout is but its options:
        // a choice is dangerous, whatever its name.
        assert_eq!(
            proposal.proposed[6].safety_tier,
            ConstantSafetyTier::Dangerous
        );
        let review = session.agent_review(proposal.proposed.clone()).await;
        assert!(!review[6].in_accept_all() && review[0].in_accept_all());
        assert_eq!(
            (review[6].old.as_deref(), review[6].new.as_str()),
            (Some("Paired"), "Sequential")
        );
        assert_eq!(valid[..7], [true; 7]);
        assert_eq!(valid[7..], [false; 2]);
        assert!(!proposal.all_valid);

        let response = session
            .agent_apply_proposals(accept(&proposal))
            .await
            .unwrap();
        let applied: Vec<bool> = response.results.iter().map(|r| r.applied).collect();
        assert_eq!(applied, valid);
        assert_eq!(table(&session, "veTbl").await, [[60.0, 24.0], [30.0, 90.0]]);
        assert_eq!(
            table(&session, "advTbl").await,
            [[-11.0, 20.0], [5.0, 70.0]]
        );
        let req_fuel = session.get_constant_value("reqFuel".into()).await.unwrap();
        assert_eq!(req_fuel, 12.0);
    }

    #[tokio::test]
    async fn a_tune_changed_since_the_review_is_not_written_past_the_limits() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session().await;
        set(&session, [[50.0, 60.0], [70.0, 80.0]], &[("reqFuel", 10.0)]).await;
        let proposal = propose(
            &session,
            vec![
                (
                    "propose_table_edit",
                    json!({ "table_name": "veTbl", "x_index": 1, "y_index": 1, "new_value": 88.0 }),
                ),
                ("propose_bulk_operation", scale("veTbl", 1.1)),
                (
                    "propose_constant_change",
                    json!({ "name": "reqFuel", "value": 11.0 }),
                ),
            ],
        )
        .await;
        // The user works on meanwhile.
        let now = [[52.0, 60.0], [70.0, 40.0]];
        set(&session, now, &[("reqFuel", 5.0)]).await;

        let response = session
            .agent_apply_proposals(accept(&proposal))
            .await
            .unwrap();
        for result in &response.results {
            let why = result.error.as_deref().unwrap();
            assert!(why.contains("changed since"), "{why}");
        }
        assert_eq!(response.restore_point, None);
        assert_eq!(table(&session, "veTbl").await, now);
        let req_fuel = session.get_constant_value("reqFuel".into()).await.unwrap();
        assert_eq!(req_fuel, 5.0);

        // A small move that keeps the change within the limits is no reason
        // to refuse it.
        set(&session, [[50.0, 60.0], [70.0, 85.0]], &[("reqFuel", 10.0)]).await;
        let response = session
            .agent_apply_proposals(accept(&proposal))
            .await
            .unwrap();
        assert!(response.results.iter().all(|r| r.applied));
        assert_eq!(table(&session, "veTbl").await, [[55.0, 66.0], [70.0, 88.0]]);
    }

    #[tokio::test]
    async fn changes_to_one_value_cannot_add_up_past_the_limits() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = tuned_session().await;
        set(&session, [[50.0, 50.0], [50.0, 50.0]], &[("reqFuel", 10.0)]).await;
        let fuel = |v: f64| {
            let args = json!({ "name": "reqFuel", "value": v });
            ("propose_constant_change", args)
        };
        // The table goes by two names.
        let proposal = propose(
            &session,
            vec![
                ("propose_bulk_operation", scale("veTbl", 1.2)),
                ("propose_bulk_operation", scale("veMap", 1.2)),
                fuel(12.0),
                fuel(14.0),
            ],
        )
        .await;
        let response = session
            .agent_apply_proposals(accept(&proposal))
            .await
            .unwrap();
        assert!(response.results.iter().all(|r| r.applied));
        assert_eq!(table(&session, "veTbl").await, [[60.0, 60.0], [50.0, 50.0]]);
        let req_fuel = session.get_constant_value("reqFuel".into()).await.unwrap();
        assert_eq!(req_fuel, 12.0);

        // What never went through the review's limits isn't written at all.
        let response = apply(
            &session,
            vec![edit("veTbl", 0, 1, 250.0), constant("reqFuel", 25.0)],
        )
        .await;
        assert!(response.results.iter().all(|r| !r.applied));
    }

    #[tokio::test]
    async fn stopping_a_turn_cancels_it() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        let (url, requests) = fake_model(Vec::new()).await;
        use_model(&session, &url);

        let turn = tokio::spawn({
            let session = Arc::clone(&session);
            async move { session.agent_send_message(request("slow")).await }
        });
        // Wait for the model to be asked.
        while requests.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        session.agent_stop().await.unwrap();
        let err = turn.await.unwrap().unwrap_err();
        assert_eq!(err.to_string(), "__cancelled__");
        assert!(session.agent_task.lock().await.is_none());
        // Stopping with nothing running is fine.
        session.agent_stop().await.unwrap();
    }

    #[tokio::test]
    async fn a_failing_model_fails_the_turn() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        // Nothing listens on the discard port.
        use_model(&session, "http://127.0.0.1:9");
        let err = session.agent_send_message(request("hi")).await.unwrap_err();
        assert!(!err.to_string().is_empty());
        assert_ne!(err.to_string(), "__cancelled__");
    }

    #[test]
    fn history_roles_map_onto_messages() {
        let message = |role: &str| -> Message {
            SerializedMessage {
                role: role.into(),
                content: "x".into(),
            }
            .into()
        };
        use libretune_core::llm::types::MessageRole;
        assert_eq!(message("system").role, MessageRole::System);
        assert_eq!(message("assistant").role, MessageRole::Assistant);
        assert_eq!(message("user").role, MessageRole::User);
        assert_eq!(message("anything else").role, MessageRole::User);
    }

    #[test]
    fn values_are_converted_to_the_users_units() {
        let prefs = |temperature: Option<&str>, pressure: Option<&str>, afr: Option<&str>| {
            LiveReadExecutor::new(
                Arc::new(Backend::for_test()),
                Some(UnitPrefs {
                    temperature: temperature.map(Into::into),
                    pressure: pressure.map(Into::into),
                    afr: afr.map(Into::into),
                    fuel_type: None,
                }),
            )
        };
        let round = |c: Option<(f64, String)>| c.map(|(v, u)| ((v * 1000.0).round() / 1000.0, u));
        let cases = [
            (
                prefs(Some("F"), None, None),
                100.0,
                "C",
                Some((212.0, "°F")),
            ),
            (
                prefs(Some("C"), None, None),
                212.0,
                "°F",
                Some((100.0, "°C")),
            ),
            (prefs(Some("F"), None, None), 212.0, "fahrenheit", None),
            (prefs(Some("K"), None, None), 100.0, "C", None),
            (prefs(None, None, None), 100.0, "C", None),
            (
                prefs(None, Some("PSI"), None),
                100.0,
                "kPa",
                Some((14.504, "PSI")),
            ),
            (
                prefs(None, Some("kPa"), None),
                14.5038,
                "psi",
                Some((100.0, "kPa")),
            ),
            (
                prefs(None, Some("bar"), None),
                100.0,
                "kPa",
                Some((1.0, "bar")),
            ),
            (
                prefs(None, Some("kPa"), None),
                1.0,
                "bar",
                Some((100.0, "kPa")),
            ),
            (prefs(None, Some("PSI"), None), 10.0, "PSI", None),
            (
                prefs(None, None, Some("Lambda")),
                14.7,
                "AFR",
                Some((1.0, "λ")),
            ),
            (prefs(None, None, Some("AFR")), 14.7, "AFR", None),
            (
                prefs(Some("F"), Some("PSI"), Some("Lambda")),
                50.0,
                "%",
                None,
            ),
        ];
        for (executor, value, units, expected) in cases {
            assert_eq!(
                round(executor.convert_unit(value, units)),
                expected.map(|(v, u)| (v, u.to_string())),
                "{value} {units}"
            );
        }
        let raw = LiveReadExecutor::new(Arc::new(Backend::for_test()), None);
        assert_eq!(raw.convert_unit(100.0, "C"), None);
    }
}
