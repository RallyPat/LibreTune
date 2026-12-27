//! Events a session sends to the UI.
//!
//! The app matches on the variants. [`Event::name`] and [`Event::payload`]
//! are the same events as a name and JSON, for the tests and for anything that
//! isn't Rust.

use serde::Serialize;

use crate::afr_delay_test::DelayTestProgress;
use crate::metrics::ConnectionMetrics;
use crate::slcan::CanFrame;
use crate::state::RpmState;
use crate::tooth_logger::LoggerRecord;
use crate::types::{SignatureMismatchInfo, SyncProgress};
use libretune_core::alerts::{Alert, Level};
use libretune_core::datalog::ltlog::LogMarker;
use libretune_core::tune::MigrationReport;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The hotkey bindings in the settings changed.
    HotkeysChanged,
    /// A setting changed: its key, or `__batch__` when several changed at
    /// once.
    SettingsChanged(String),
    /// A line of a firmware update's progress log, as it happens.
    FirmwareUpdateLog(String),
    /// How far the AI assistant's turn has got.
    AgentProgress(crate::agent::AgentProgress),
    /// Another app proposed a Lua script over MCP: it waits for the Lua tab
    /// ([`crate::Backend::take_lua_proposal`]).
    LuaProposed,
    /// A project finished loading; how many problems its audit found.
    LoadAudit(LoadAuditSummary),
    /// A new ECU definition is fully loaded.
    DefinitionLoaded(DefinitionSummary),
    /// The tune values changed under the open views, which must re-read them.
    TuneLoaded(TuneSource),
    /// The project's INI was replaced while connected: the ECU pages must be
    /// synced again.
    IniResyncRequired,
    /// A tune (or ECU) signature differs from the loaded INI's, and the INI
    /// repository has better matches to offer.
    SignatureMismatch(SignatureMismatchInfo),
    /// A loaded tune was saved with a different INI layout; what changed.
    MigrationNeeded(MigrationReport),
    /// Once a second while connected: how fast the link moves data.
    ConnectionMetrics(ConnectionMetrics),
    /// How far reading the ECU's pages has got.
    SyncProgress(SyncProgress),
    /// The ECU's pages differ from the project's tune: the user must pick one.
    TuneMismatch(TuneMismatchPages),
    /// Reading the pages the cache is missing started (`cache:loading`).
    PageLoadingStarted { pages: usize },
    /// Reading the pages the cache was missing finished (`cache:loading`).
    PageLoadingComplete,
    /// One page was read from the ECU into the cache, or failed to be.
    PageLoaded { page: u8, error: Option<String> },
    /// A frame arrived from the SLCAN adapter.
    SlcanFrame(CanFrame),
    /// One frame of the realtime stream: every channel's current value.
    RealtimeUpdate(HashMap<String, f64>),
    /// A realtime stream tick could not read the ECU.
    RealtimeError(String),
    /// The engine was keyed on or off (RPM crossed the key-on threshold, or
    /// stayed below it for the key-off timeout).
    KeyStateChanged(RpmState),
    /// Demo mode was switched on (`true`) or off (`false`).
    DemoChanged(bool),
    /// The sound alerts that are on now, the worst first; empty when the last
    /// one is over.
    Alerts(Vec<Alert>),
    /// Play this alert's sound now, at this volume (0 to 100).
    AlertSound { level: Level, volume: u32 },
    /// LibreTune put a marker in the recording by itself.
    LogMarkerAdded(LogMarker),
    /// A recording started (`true`) or stopped (`false`), by the user or by
    /// the recording mode.
    LoggingChanged(bool),
    /// The loaded definition was replaced wholesale (demo mode swapped in
    /// its own INI), so views built from it must be rebuilt.
    DefinitionChanged,
    /// A step of the AFR delay test started, finished or was measured.
    AfrDelayTestProgress(DelayTestProgress),
    /// A batch of decoded tooth-logger records.
    ToothLogRecords(Vec<LoggerRecord>),
}

/// Which pages differ between the ECU and the project (the `tune:mismatch`
/// payload).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TuneMismatchPages {
    pub ecu_pages: Vec<u8>,
    pub project_pages: Vec<u8>,
    pub diff_pages: Vec<u8>,
}

/// Where a newly loaded tune came from (the `tune:loaded` payload).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuneSource {
    /// Re-applied after another INI was loaded.
    IniChanged,
    /// Re-applied after the project's INI was updated.
    IniUpdated,
    /// Loaded with the project.
    Project,
    /// Loaded from a tune file the user picked.
    File,
    /// An edited constant changed an INI `{expression}` scale, so values
    /// shown through it must be read again.
    ScalesResolved,
    /// A generated base map was written over the tune.
    BaseMap,
    /// Read from the connected ECU.
    EcuSync,
    /// The ECU's tune was kept over the project's after a mismatch, and
    /// saved as the project's tune.
    Ecu,
    /// Undone, redone, or taken back to an entry of the change history.
    History,
    /// AutoTune's changes taken in its review.
    AutoTune,
}

impl TuneSource {
    pub fn as_str(self) -> &'static str {
        match self {
            TuneSource::IniChanged => "ini_changed",
            TuneSource::IniUpdated => "ini_updated",
            TuneSource::Project => "project",
            TuneSource::File => "file",
            TuneSource::ScalesResolved => "scales-resolved",
            TuneSource::BaseMap => "base-map",
            TuneSource::EcuSync => "ecu-sync",
            TuneSource::Ecu => "ecu",
            TuneSource::History => "history",
            TuneSource::AutoTune => "autotune",
        }
    }
}

/// What a newly loaded definition contains (the `definition:loaded` payload).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefinitionSummary {
    pub signature: String,
    pub tables: usize,
    pub curves: usize,
    pub dialogs: usize,
    pub constants: usize,
}

/// How many problems the project-load audit found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoadAuditSummary {
    pub errors: usize,
    pub warnings: usize,
}

impl Event {
    /// The event name the frontend listens on.
    pub fn name(&self) -> &'static str {
        match self {
            Event::HotkeysChanged => "settings:hotkeys_changed",
            Event::SettingsChanged(_) => "settings:changed",
            Event::FirmwareUpdateLog(_) => "firmware-update:log",
            Event::AgentProgress(_) => "agent:progress",
            Event::LuaProposed => "lua:proposed",
            Event::LoadAudit(_) => "project:load_audit",
            Event::DefinitionLoaded(_) => "definition:loaded",
            Event::TuneLoaded(_) => "tune:loaded",
            Event::IniResyncRequired => "ini:changed",
            Event::SignatureMismatch(_) => "signature:mismatch",
            Event::MigrationNeeded(_) => "tune:migration_needed",
            Event::ConnectionMetrics(_) => "connection:metrics",
            Event::SyncProgress(_) => "sync:progress",
            Event::TuneMismatch(_) => "tune:mismatch",
            Event::PageLoadingStarted { .. } | Event::PageLoadingComplete => "cache:loading",
            Event::PageLoaded { .. } => "cache:page_loaded",
            Event::SlcanFrame(_) => "slcan:frame",
            Event::RealtimeUpdate(_) => "realtime:update",
            Event::RealtimeError(_) => "realtime:error",
            Event::KeyStateChanged(_) => "realtime:key_state_changed",
            Event::DemoChanged(_) => "demo:changed",
            Event::Alerts(_) => "alerts:changed",
            Event::AlertSound { .. } => "alerts:sound",
            Event::LogMarkerAdded(_) => "logging:marker",
            Event::LoggingChanged(_) => "logging:changed",
            Event::DefinitionChanged => "definition:changed",
            Event::AfrDelayTestProgress(_) => "afr_delay_test:progress",
            Event::ToothLogRecords(_) => "tooth-log-records",
        }
    }

    /// The event's payload as the frontend receives it.
    pub fn payload(&self) -> Value {
        match self {
            Event::HotkeysChanged => Value::Null,
            Event::SettingsChanged(key) => Value::from(key.as_str()),
            Event::FirmwareUpdateLog(line) => serde_json::json!({ "line": line }),
            Event::AgentProgress(progress) => serde_json::to_value(progress).unwrap_or_default(),
            Event::LuaProposed => Value::Null,
            Event::LoadAudit(summary) => to_value(summary),
            Event::DefinitionLoaded(summary) => to_value(summary),
            Event::TuneLoaded(source) => Value::from(source.as_str()),
            Event::IniResyncRequired => Value::from("resync_required"),
            Event::SignatureMismatch(info) => to_value(info),
            Event::MigrationNeeded(report) => to_value(report),
            Event::ConnectionMetrics(metrics) => to_value(metrics),
            Event::SyncProgress(progress) => to_value(progress),
            Event::TuneMismatch(pages) => to_value(pages),
            Event::PageLoadingStarted { pages } => {
                serde_json::json!({ "pages": pages, "status": "started" })
            }
            Event::PageLoadingComplete => serde_json::json!({ "status": "complete" }),
            Event::PageLoaded { page, error: None } => {
                serde_json::json!({ "page": page, "success": true })
            }
            Event::PageLoaded {
                page,
                error: Some(error),
            } => serde_json::json!({ "page": page, "success": false, "error": error }),
            Event::SlcanFrame(frame) => to_value(frame),
            Event::RealtimeUpdate(channels) => to_value(channels),
            Event::RealtimeError(error) => Value::from(error.as_str()),
            Event::KeyStateChanged(RpmState::On) => Value::from("on"),
            Event::KeyStateChanged(RpmState::Off) => Value::from("off"),
            Event::DemoChanged(enabled) => Value::from(*enabled),
            Event::Alerts(alerts) => to_value(alerts),
            Event::AlertSound { level, volume } => {
                serde_json::json!({ "level": level, "volume": volume })
            }
            Event::LogMarkerAdded(marker) => {
                serde_json::json!({ "seconds": marker.time.as_secs_f64(), "text": marker.text })
            }
            Event::LoggingChanged(recording) => Value::from(*recording),
            Event::DefinitionChanged => Value::Null,
            Event::AfrDelayTestProgress(progress) => to_value(progress),
            Event::ToothLogRecords(records) => to_value(records),
        }
    }
}

fn to_value(payload: &impl Serialize) -> Value {
    // Payloads are plain structs of numbers and strings; serialising them
    // cannot fail.
    serde_json::to_value(payload).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentProgress;
    use crate::types::SignatureMatchType;
    use serde_json::json;

    /// The frontend's `listen(...)` calls depend on these exact names and
    /// payload shapes.
    #[test]
    fn events_keep_the_names_and_payloads_the_frontend_listens_for() {
        let cases = [
            (
                Event::HotkeysChanged,
                "settings:hotkeys_changed",
                json!(null),
            ),
            (Event::LuaProposed, "lua:proposed", json!(null)),
            (
                Event::LoadAudit(LoadAuditSummary {
                    errors: 2,
                    warnings: 5,
                }),
                "project:load_audit",
                json!({ "errors": 2, "warnings": 5 }),
            ),
            (
                Event::DefinitionLoaded(DefinitionSummary {
                    signature: "speeduino 202103".into(),
                    tables: 30,
                    curves: 31,
                    dialogs: 120,
                    constants: 750,
                }),
                "definition:loaded",
                json!({ "signature": "speeduino 202103", "tables": 30, "curves": 31,
                        "dialogs": 120, "constants": 750 }),
            ),
            (
                Event::TuneLoaded(TuneSource::IniChanged),
                "tune:loaded",
                json!("ini_changed"),
            ),
            (
                Event::TuneLoaded(TuneSource::IniUpdated),
                "tune:loaded",
                json!("ini_updated"),
            ),
            (
                Event::TuneLoaded(TuneSource::Project),
                "tune:loaded",
                json!("project"),
            ),
            (
                Event::IniResyncRequired,
                "ini:changed",
                json!("resync_required"),
            ),
            (
                Event::TuneLoaded(TuneSource::File),
                "tune:loaded",
                json!("file"),
            ),
            (
                Event::TuneLoaded(TuneSource::ScalesResolved),
                "tune:loaded",
                json!("scales-resolved"),
            ),
            (
                Event::TuneLoaded(TuneSource::BaseMap),
                "tune:loaded",
                json!("base-map"),
            ),
            (
                Event::SignatureMismatch(SignatureMismatchInfo {
                    ecu_signature: "speeduino 202501".into(),
                    ini_signature: "speeduino 202310".into(),
                    match_type: SignatureMatchType::Partial,
                    current_ini_path: Some("/defs/speeduino.ini".into()),
                    matching_inis: vec![],
                }),
                "signature:mismatch",
                json!({ "ecu_signature": "speeduino 202501", "ini_signature": "speeduino 202310",
                        "match_type": "partial", "current_ini_path": "/defs/speeduino.ini",
                        "matching_inis": [] }),
            ),
            (
                Event::MigrationNeeded(MigrationReport {
                    missing_in_tune: vec!["newThing".into()],
                    severity: "low".into(),
                    ..Default::default()
                }),
                "tune:migration_needed",
                serde_json::to_value(MigrationReport {
                    missing_in_tune: vec!["newThing".into()],
                    severity: "low".into(),
                    ..Default::default()
                })
                .unwrap(),
            ),
            (
                Event::TuneLoaded(TuneSource::EcuSync),
                "tune:loaded",
                json!("ecu-sync"),
            ),
            (
                Event::ConnectionMetrics(ConnectionMetrics {
                    tx_bps: 10.0,
                    rx_bps: 200.5,
                    tx_pkts_s: 1.0,
                    rx_pkts_s: 2.0,
                    tx_total: 30,
                    rx_total: 600,
                    timestamp_ms: 1_700_000_000_000,
                    stream: None,
                }),
                "connection:metrics",
                json!({ "tx_bps": 10.0, "rx_bps": 200.5, "tx_pkts_s": 1.0, "rx_pkts_s": 2.0,
                        "tx_total": 30, "rx_total": 600, "timestamp_ms": 1_700_000_000_000_i64 }),
            ),
            (
                Event::ConnectionMetrics(ConnectionMetrics {
                    tx_bps: 0.0,
                    rx_bps: 0.0,
                    tx_pkts_s: 0.0,
                    rx_pkts_s: 0.0,
                    tx_total: 0,
                    rx_total: 0,
                    timestamp_ms: 5,
                    stream: Some(crate::state::StreamStats {
                        ticks_total: 7,
                        transfer_mode: "burst".into(),
                        ..Default::default()
                    }),
                }),
                "connection:metrics",
                json!({ "tx_bps": 0.0, "rx_bps": 0.0, "tx_pkts_s": 0.0, "rx_pkts_s": 0.0,
                        "tx_total": 0, "rx_total": 0, "timestamp_ms": 5,
                        "stream": { "ticksTotal": 7, "ticksSuccess": 0, "ticksSkipped": 0,
                                    "ticksError": 0, "transferMode": "burst",
                                    "transferReason": "", "intervalMs": 0, "startedAtMs": 0,
                                    "samplesDropped": 0 } }),
            ),
            (
                Event::SyncProgress(SyncProgress {
                    current_page: 2,
                    total_pages: 4,
                    bytes_read: 512,
                    total_bytes: 1024,
                    complete: false,
                    failed_page: Some(2),
                }),
                "sync:progress",
                json!({ "current_page": 2, "total_pages": 4, "bytes_read": 512,
                        "total_bytes": 1024, "complete": false, "failed_page": 2 }),
            ),
            (
                Event::TuneMismatch(TuneMismatchPages {
                    ecu_pages: vec![0, 1],
                    project_pages: vec![0, 1],
                    diff_pages: vec![1],
                }),
                "tune:mismatch",
                json!({ "ecu_pages": [0, 1], "project_pages": [0, 1], "diff_pages": [1] }),
            ),
            (
                Event::PageLoadingStarted { pages: 3 },
                "cache:loading",
                json!({ "pages": 3, "status": "started" }),
            ),
            (
                Event::PageLoadingComplete,
                "cache:loading",
                json!({ "status": "complete" }),
            ),
            (
                Event::PageLoaded {
                    page: 1,
                    error: None,
                },
                "cache:page_loaded",
                json!({ "page": 1, "success": true }),
            ),
            (
                Event::PageLoaded {
                    page: 2,
                    error: Some("Not connected".into()),
                },
                "cache:page_loaded",
                json!({ "page": 2, "success": false, "error": "Not connected" }),
            ),
            (
                Event::SlcanFrame(CanFrame {
                    timestamp_ms: 12,
                    id: "1A0".into(),
                    extended: false,
                    remote: false,
                    data: "0102".into(),
                }),
                "slcan:frame",
                json!({ "timestampMs": 12, "id": "1A0", "extended": false, "remote": false,
                        "data": "0102" }),
            ),
            (
                Event::RealtimeUpdate(HashMap::from([
                    ("rpm".to_string(), 850.0),
                    ("map".to_string(), 34.5),
                ])),
                "realtime:update",
                json!({ "rpm": 850.0, "map": 34.5 }),
            ),
            (
                Event::SettingsChanged("units_system".into()),
                "settings:changed",
                json!("units_system"),
            ),
            (
                Event::SettingsChanged("__batch__".into()),
                "settings:changed",
                json!("__batch__"),
            ),
            (
                Event::AgentProgress(AgentProgress::Thinking { round: 1 }),
                "agent:progress",
                json!({ "phase": "thinking", "round": 1 }),
            ),
            (
                Event::AgentProgress(AgentProgress::ReadingTool {
                    round: 2,
                    tool: "read_table".into(),
                    doing: String::new(),
                    done: String::new(),
                }),
                "agent:progress",
                json!({ "phase": "reading_tool", "round": 2, "tool": "read_table" }),
            ),
            (
                Event::AgentProgress(AgentProgress::Done { proposal_count: 3 }),
                "agent:progress",
                json!({ "phase": "done", "proposal_count": 3 }),
            ),
            (
                Event::FirmwareUpdateLog("Flashing with dfu-util…".into()),
                "firmware-update:log",
                json!({ "line": "Flashing with dfu-util…" }),
            ),
            (
                Event::RealtimeError("Connection timeout".into()),
                "realtime:error",
                json!("Connection timeout"),
            ),
            (
                Event::KeyStateChanged(RpmState::On),
                "realtime:key_state_changed",
                json!("on"),
            ),
            (
                Event::KeyStateChanged(RpmState::Off),
                "realtime:key_state_changed",
                json!("off"),
            ),
            (Event::DemoChanged(true), "demo:changed", json!(true)),
            (Event::DemoChanged(false), "demo:changed", json!(false)),
            (Event::Alerts(Vec::new()), "alerts:changed", json!([])),
            (
                Event::AlertSound {
                    level: Level::Danger,
                    volume: 70,
                },
                "alerts:sound",
                json!({ "level": "danger", "volume": 70 }),
            ),
            (
                Event::LogMarkerAdded(LogMarker {
                    time: std::time::Duration::from_millis(1500),
                    text: "Coolant".into(),
                }),
                "logging:marker",
                json!({ "seconds": 1.5, "text": "Coolant" }),
            ),
            (Event::LoggingChanged(true), "logging:changed", json!(true)),
            (Event::DefinitionChanged, "definition:changed", json!(null)),
            (
                Event::TuneLoaded(TuneSource::Ecu),
                "tune:loaded",
                json!("ecu"),
            ),
            (
                Event::AfrDelayTestProgress(DelayTestProgress {
                    phase: "settling".into(),
                    step: 2,
                    total_steps: 5,
                    applied_value: 100.0,
                    baseline_value: 100.0,
                    message: "step 2/5: delay 180 ms (AFR moved 0.60), settling".into(),
                    measured_delay_ms: Some(180.0),
                    measured_rpm: Some(2000.0),
                    measured_load: None,
                    rejection: None,
                    trace: vec![crate::afr_delay_test::TracePoint {
                        t_ms: -20,
                        afr: 14.6,
                        pw: Some(3.2),
                    }],
                    unusable: false,
                }),
                "afr_delay_test:progress",
                json!({ "phase": "settling", "step": 2, "totalSteps": 5,
                        "appliedValue": 100.0, "baselineValue": 100.0,
                        "message": "step 2/5: delay 180 ms (AFR moved 0.60), settling",
                        "measuredDelayMs": 180.0, "measuredRpm": 2000.0,
                        "trace": [{ "tMs": -20, "afr": 14.6, "pw": 3.2 }] }),
            ),
            (
                Event::AfrDelayTestProgress(DelayTestProgress {
                    phase: "starting".into(),
                    step: 0,
                    total_steps: 0,
                    applied_value: 108.0,
                    baseline_value: 100.0,
                    message: "go".into(),
                    measured_delay_ms: None,
                    measured_rpm: None,
                    measured_load: None,
                    rejection: Some("no response".into()),
                    trace: Vec::new(),
                    unusable: true,
                }),
                "afr_delay_test:progress",
                json!({ "phase": "starting", "step": 0, "totalSteps": 0,
                        "appliedValue": 108.0, "baselineValue": 100.0, "message": "go",
                        "rejection": "no response", "unusable": true }),
            ),
            (
                Event::ToothLogRecords(vec![crate::tooth_logger::LoggerRecord {
                    index: 7,
                    fields: HashMap::from([("toothTime".to_string(), 1250.0)]),
                }]),
                "tooth-log-records",
                json!([{ "index": 7, "fields": { "toothTime": 1250.0 } }]),
            ),
        ];
        for (event, name, payload) in cases {
            assert_eq!(event.name(), name);
            assert_eq!(event.payload(), payload, "{name}");
        }
    }
}
