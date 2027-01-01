//! The state of one running LibreTune: the open project, the loaded
//! definition and tune, the ECU connection and the background tasks.
//!
//! There is one [`Backend`] per process. The app owns it, and every operation
//! reads or locks its fields.

use libretune_core::autotune::{
    AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneReferenceTables, AutoTuneSettings,
    AutoTuneState, TuneTableKind,
};
use libretune_core::datalog::DataLogger;
use libretune_core::ini::{
    EcuDefinition, Endianness, IncTableCache, OutputChannel, ProtocolSettings,
};
use libretune_core::plugin_system::PluginManager as WasmPluginManager;
use libretune_core::project::{IniRepository, OnlineIniRepository, Project, UserMathChannel};
use libretune_core::protocol::{Connection, ConnectionConfig};
use libretune_core::realtime::Evaluator;
use libretune_core::tune::{MigrationReport, TuneCache, TuneFile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::host::Host;

/// Optional test seam: factory to produce a signature without opening real serial ports.
pub type ConnectionFactory = dyn Fn(ConnectionConfig, Option<ProtocolSettings>, Endianness) -> Result<String, String>
    + Send
    + Sync;

/// Tracks RPM state for key-on/off detection
pub struct RpmStateTracker {
    pub current_state: RpmState,
    pub pending_off_start: Option<std::time::Instant>,
    /// The engine is on at this rpm and above (`key_on_threshold_rpm`).
    pub on_rpm: f64,
    /// And off after this many seconds below it (`key_off_timeout_sec`).
    pub off_after_s: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RpmState {
    On,
    Off,
}

impl Default for RpmStateTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl RpmStateTracker {
    pub fn new() -> Self {
        Self {
            current_state: RpmState::Off,
            pending_off_start: None,
            on_rpm: 100.0,
            off_after_s: 2,
        }
    }

    /// [`Self::update`] with the tracker's own limits, which follow the
    /// settings as they change.
    pub fn step(&mut self, rpm: f64) -> Option<RpmState> {
        self.update(rpm, self.on_rpm, self.off_after_s)
    }

    /// The link went away: the engine counts as off until it's seen again.
    /// `Some(Off)` when it was on.
    pub fn reset(&mut self) -> Option<RpmState> {
        self.pending_off_start = None;
        let was = std::mem::replace(&mut self.current_state, RpmState::Off);
        (was == RpmState::On).then_some(RpmState::Off)
    }

    /// Update RPM and check for state transitions.
    /// Returns Some(new_state) if state changed, None otherwise.
    pub fn update(&mut self, rpm: f64, threshold_rpm: f64, timeout_sec: u32) -> Option<RpmState> {
        let rpm_above_threshold = rpm >= threshold_rpm;

        match self.current_state {
            RpmState::Off => {
                if rpm_above_threshold {
                    self.current_state = RpmState::On;
                    self.pending_off_start = None;
                    return Some(RpmState::On);
                }
            }
            RpmState::On => {
                if rpm_above_threshold {
                    self.pending_off_start = None;
                } else {
                    match self.pending_off_start {
                        None => {
                            self.pending_off_start = Some(std::time::Instant::now());
                        }
                        Some(start_time) => {
                            if start_time.elapsed().as_secs() >= timeout_sec as u64 {
                                self.current_state = RpmState::Off;
                                self.pending_off_start = None;
                                return Some(RpmState::Off);
                            }
                        }
                    }
                }
            }
        }

        None
    }
}

/// Live statistics about the realtime output-channel stream.
/// Updated by the streaming task on every tick and read by the
/// `get_output_channel_status` command.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamStats {
    pub ticks_total: u64,
    pub ticks_success: u64,
    pub ticks_skipped: u64,
    pub ticks_error: u64,
    pub transfer_mode: String,
    pub transfer_reason: String,
    pub interval_ms: u64,
    pub started_at_ms: i64,
    /// Realtime snapshots that could not be handed to the data logger because
    /// its lock was held elsewhere while a recording was active. A nonzero
    /// value means the saved log is missing samples (see [`LOGGER_SAMPLES_DROPPED`]).
    pub samples_dropped: u64,
}

/// Count of realtime samples dropped because the data-logger lock was busy on a
/// stream tick while recording (D10). The stream tick feeds the logger with
/// `try_lock` so it never stalls; before this counter those drops were silent.
/// Read into [`StreamStats::samples_dropped`] and reset when a recording starts.
pub static LOGGER_SAMPLES_DROPPED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Whether a data-logging recording is currently active. Set by the start/stop
/// logging commands so the stream tick can tell a genuinely dropped sample
/// (lock busy *while recording*) from ordinary idle contention, without paying
/// for the data-logger lock on the hot path.
pub static LOGGER_RECORDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AutoTuneLoadSource {
    Map,
    Maf,
    /// Throttle Position Sensor — used by Alpha-N / ITB (individual throttle
    /// body) fuelling strategies where the VE table's load (Y) axis is indexed
    /// by throttle opening rather than manifold pressure or mass airflow.
    /// See GitHub issue #132.
    Tps,
}

#[derive(Clone, Copy, Debug)]
pub enum AxisHint {
    Rpm,
    Load(AutoTuneLoadSource),
    #[allow(dead_code)]
    Unknown,
}

pub fn is_maf_channel_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("maf") || lower.contains("airmass") || lower.contains("airflow")
}

/// Detect a throttle-position (Alpha-N) load channel from an INI channel name
/// or label. Mirrors [`is_maf_channel_name`]. Typical Speeduino / rusEFI
/// channel names: `tps`, `tpsValue`, `throttle`, `throttlePos`, `tp` (and
/// `tpsAccel`/`tpsDot`, which are rate channels but still indicate a
/// TPS-based tune — we match on the `tps`/`throttle` root).
pub fn is_tps_channel_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    // Match `tps`/`throttle` roots but avoid `map`/`maf` false positives and
    // avoid bare `tp` matching substrings like `output`/`stopt`.
    lower == "tps"
        || lower == "tp"
        || lower == "throttle"
        || lower.contains("tps")
        || lower.contains("throttle")
}

/// Whether the `algorithm` constant selects a throttle-position (Alpha-N)
/// fuel load: by the name its definition gives the `value`, or, when the
/// definition names none, by its number. Speeduino names its VE load-axis output channel
/// `fuelLoad` no matter which fuel algorithm is active, so channel-name
/// detection cannot distinguish a MAP tune from an Alpha-N / ITB one. The
/// `algorithm` bits constant is authoritative instead: 1 is TPS on
/// Speeduino (`$loadSourceNames`). See issue #132.
pub fn algorithm_selects_tps_load(value: f64, names: &[String]) -> bool {
    match names.get(value as usize) {
        Some(name) => {
            let name = name.to_lowercase();
            name.contains("tps") || name.contains("alpha")
        }
        None => value == 1.0,
    }
}

/// AutoTune configuration stored when tuning session starts
#[derive(Clone)]
pub struct AutoTuneConfig {
    pub table_name: String,
    /// Signature of the ECU definition this session's bins/tables were
    /// resolved against. If the loaded definition changes (e.g. reconnect to
    /// a different ECU/INI) without stopping AutoTune first, recommendations
    /// computed against the old table layout must not be applied to
    /// whatever same-named table exists in the new one — checked at
    /// apply/burn time in autotune_misc.rs.
    pub definition_signature: String,
    pub secondary_table_name: Option<String>,
    pub settings: AutoTuneSettings,
    pub filters: AutoTuneFilters,
    pub authority_limits: AutoTuneAuthorityLimits,
    pub load_source: AutoTuneLoadSource,
    /// The channel the definition reads the table's load axis by
    /// (`fuelLoad`, `veTableYAxis`): the load itself. `load_source` is the
    /// guess for when a sample doesn't have it, or none is named.
    pub load_channel: Option<String>,
    /// The second table's own, which may be on another load (Speeduino's
    /// `fuelLoad2`).
    pub secondary_load_channel: Option<String>,
    pub x_bins: Vec<f64>,
    pub y_bins: Vec<f64>,
    pub secondary_x_bins: Option<Vec<f64>>,
    pub secondary_y_bins: Option<Vec<f64>>,
    pub last_tps: Option<f64>,
    pub last_timestamp_ms: Option<u64>,
    /// Per-cell Target AFR / lambda delay reference tables for the session.
    /// Empty by default → AutoTune falls back to settings.target_afr and the
    /// RPM-based delay curve. See bug #14.
    ///
    /// Retained on the config for inspection; the live copy lives on
    /// `AutoTuneState` (set via `set_reference_tables` at start).
    #[allow(dead_code)]
    pub reference_tables: AutoTuneReferenceTables,
    /// The second table's: its own cells, and the target and delay on its
    /// own axes.
    pub secondary_reference_tables: AutoTuneReferenceTables,
    /// When true (default), samples with no delayed-buffer match are dropped
    /// instead of being attributed to the current cell. See bug #2.
    #[allow(dead_code)]
    pub strict_lambda_match: bool,
    /// The output channel whose value is fed to AutoTune as the measured
    /// mixture.
    ///
    /// `None` for a VE session, which uses the engine's AFR channel. Set for a
    /// per-cylinder fuel trim session, where the correction has to come from a
    /// sensor that sees that cylinder's own exhaust (`afr3` for the trim of
    /// cylinder 3). Resolved once here, when the session starts, so the
    /// per-sample path does not repeat the lookup.
    pub afr_channel: Option<String>,
    /// How the mixture is read, and on which scale.
    pub mixture: crate::autotune_mixture::MixtureSource,
    /// What kind of table the primary slot corrects. Decides the correction
    /// maths and the limits; see `TuneTableKind`.
    pub table_kind: TuneTableKind,
}

/// # AutoTune lock order
///
/// Any code path that holds more than one of the AutoTune mutexes at once
/// **must** acquire them in this order:
///
/// `autotune_owner` -> `autotune_config` -> `autotune_state` ->
/// `autotune_secondary_state`
///
/// `get_autotune_status` reads the config then the state; `stop_autotune`
/// used to take them the other way round, which deadlocked when the two ran
/// concurrently. Acquiring in a different order is only safe when the earlier
/// guard is dropped before the next lock is taken (as `feed_autotune_data`
/// does).
pub struct Backend {
    /// The UI shell this session runs in: where its files live, and where
    /// events go.
    pub host: Arc<dyn Host>,
    pub connection: Mutex<Option<Connection>>,
    /// Serialises everything that *replaces* [`Backend::connection`].
    ///
    /// Holding the connection lock is not enough: entering demo mode and
    /// connecting to real hardware each take it several times, and between
    /// those acquisitions the other can install its own connection. The
    /// result is demo mode's definition and tune sitting over a physical
    /// ECU, or a real connection torn down by a demo transition that had
    /// already checked the flag. Take this for the whole transition.
    pub connection_transition: Mutex<()>,
    /// Bumped by every disconnect. `connect_to_ecu` reads it before its
    /// handshake and refuses to install the connection if it changed, so a
    /// disconnect that gave up waiting on `connection_transition` (Issue #71)
    /// cannot be undone by the connect it raced.
    pub connection_generation: AtomicU64,
    pub definition: Mutex<Option<EcuDefinition>>,
    /// What AutoTune's session and proposals were made for.
    pub(crate) autotune_owner: Mutex<Option<crate::autotune_owner::Owner>>,
    pub autotune_state: Mutex<AutoTuneState>,
    pub autotune_secondary_state: Mutex<AutoTuneState>,
    pub connection_factory: Mutex<Option<Arc<ConnectionFactory>>>,
    pub autotune_config: Mutex<Option<AutoTuneConfig>>,
    /// The AFR delay test's measurements, kept with the open project.
    pub(crate) delay_measurements: Mutex<crate::afr_delay_test::Measurements>,
    /// What each firmware version's Lua scripts can use (`lua_source`).
    pub(crate) lua_apis: Mutex<crate::lua_source::LuaApis>,
    /// A delay test runs, and it was asked to stop.
    pub(crate) delay_test: crate::afr_delay_test::RunFlags,
    /// A tooth or composite capture runs; cleared to ask it to stop.
    pub(crate) tooth_capture_running: AtomicBool,
    pub streaming_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    #[allow(dead_code)]
    pub autotune_send_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    pub metrics_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    pub current_tune: Mutex<Option<TuneFile>>,
    pub current_tune_path: Mutex<Option<PathBuf>>,
    pub tune_modified: Mutex<bool>,
    pub data_logger: Mutex<DataLogger>,
    pub current_project: Mutex<Option<Project>>,
    pub ini_repository: Mutex<Option<IniRepository>>,
    pub online_ini_repository: Mutex<OnlineIniRepository>,
    pub tune_cache: Mutex<Option<TuneCache>>,
    /// Tables (by page and offset) whose last write to the ECU failed: the
    /// ECU may hold other bytes than the cache, so the next write to one
    /// sends the whole table instead of only what changed.
    pub ecu_unconfirmed: Mutex<std::collections::HashSet<(u8, u16)>>,
    /// Snapshot of project vs ECU pages while a tune-mismatch dialog is open.
    pub tune_mismatch_snapshot: Mutex<Option<TuneMismatchSnapshot>>,
    /// Issues found when the current project was loaded (see `commands::load_audit`).
    pub load_audit: Mutex<Vec<libretune_core::load_audit::LoadIssue>>,
    /// The open project's change history (`history.rs`).
    pub history: Mutex<Option<crate::history::Kept>>,
    pub demo_mode: Mutex<bool>,
    pub wasm_plugin_manager: Mutex<Option<WasmPluginManager>>,
    pub migration_report: Mutex<Option<MigrationReport>>,
    pub evaluator: Mutex<Option<Evaluator>>,
    pub cached_output_channels: Mutex<Option<Arc<HashMap<String, OutputChannel>>>>,
    pub console_history: Mutex<Vec<String>>,
    pub rpm_state_tracker: Mutex<RpmStateTracker>,
    pub math_channels: Mutex<Vec<UserMathChannel>>,
    pub stream_stats: Mutex<StreamStats>,
    /// JoinHandle for the currently-running AI assistant turn (if any).
    /// Aborted by `agent_stop` to cancel an in-flight LLM request.
    pub agent_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The last Lua script another app proposed over MCP.
    pub(crate) lua_proposal: Mutex<Option<crate::lua_agent::LuaProposal>>,
    /// The local MCP server, while it runs.
    pub mcp_server: crate::mcp::server::McpServerState,
    /// The Discord Rich Presence task, while it runs, and the snapshot of
    /// live data it renders from.
    pub discord_presence: crate::discord::task::DiscordPresenceState,
    /// Process-start epoch seconds for INI `timeNow()`.
    pub app_start_epoch: f64,
    /// Cached `.inc` table files for INI `table()` expressions.
    pub inc_table_cache: Arc<std::sync::Mutex<IncTableCache>>,
}

#[cfg(test)]
mod tests {
    use super::{algorithm_selects_tps_load, is_maf_channel_name, is_tps_channel_name};

    #[test]
    fn detects_tps_load_channels() {
        // The names a Speeduino / rusEFI INI actually uses for the throttle
        // channel on an Alpha-N / ITB tune. All must be recognised so a TPS
        // Y-axis is auto-detected and the load source switches off MAP.
        for name in [
            "tps",
            "TPS",
            "tpsValue",
            "throttle",
            "throttlePos",
            "tp",
            "tpsDot",
        ] {
            assert!(is_tps_channel_name(name), "{name:?} should be TPS");
        }
    }

    #[test]
    fn does_not_false_positive_tps() {
        // Channels that must NOT be treated as throttle load sources.
        for name in ["map", "maf", "rpm", "afr", "clt", "boost", "dwell"] {
            assert!(!is_tps_channel_name(name), "{name:?} should not be TPS");
        }
    }

    #[test]
    fn tps_detection_independent_of_maf() {
        // The two detectors are orthogonal: a MAF channel is not a TPS channel
        // and vice-versa, so auto-detection picks the right load source.
        assert!(is_maf_channel_name("maf") && !is_tps_channel_name("maf"));
        assert!(is_tps_channel_name("tps") && !is_maf_channel_name("tps"));
    }

    #[test]
    fn algorithm_value_selects_tps_only_on_alpha_n() {
        // Speeduino $loadSourceNames: 0 = MAP, 1 = TPS, 2 = IMAP/EMAP (then
        // INVALID fillers).
        assert!(!algorithm_selects_tps_load(0.0, &[]), "0 = MAP");
        assert!(algorithm_selects_tps_load(1.0, &[]), "1 = TPS");
        assert!(
            !algorithm_selects_tps_load(2.0, &[]),
            "2 = IMAP/EMAP, not TPS"
        );

        // The definition's own names count over the number.
        let named =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        let speeduino = named(&["MAP", "TPS", "IMAP/EMAP"]);
        assert!(algorithm_selects_tps_load(1.0, &speeduino));
        assert!(!algorithm_selects_tps_load(2.0, &speeduino));
        let other = named(&["INVALID", "Speed Density", "Alpha-N"]);
        assert!(!algorithm_selects_tps_load(1.0, &other));
        assert!(algorithm_selects_tps_load(2.0, &other));
    }
}

/// Cancellation handle of the live ECU connection (Issue #71).
///
/// `disconnect_ecu` has to raise this flag *before* it waits for
/// `Backend::connection`, because the task it is trying to interrupt is the
/// one holding that mutex, parked in a blocking read. The handle therefore
/// cannot live behind the same mutex.
///
/// It is a module-level cell rather than a `Backend` field. There is one
/// `Backend` per process, so the scope is the same either way.
static ECU_CANCEL: std::sync::Mutex<Option<Arc<AtomicBool>>> = std::sync::Mutex::new(None);

fn ecu_cancel_slot() -> std::sync::MutexGuard<'static, Option<Arc<AtomicBool>>> {
    // A panic while swapping an Arc cannot leave the slot inconsistent, so a
    // poisoned lock is still safe to use.
    ECU_CANCEL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Remember the connection's cancel handle. Called once the connection is
/// established, before it moves into `Backend::connection`.
pub fn set_ecu_cancel_handle(handle: Arc<AtomicBool>) {
    *ecu_cancel_slot() = Some(handle);
}

/// Ask any in-flight blocking ECU read to abort. No-op when nothing is
/// connected.
pub fn request_ecu_cancel() {
    if let Some(handle) = ecu_cancel_slot().as_ref() {
        handle.store(true, Ordering::Relaxed);
    }
}

/// Forget the handle once the connection has been dropped, so a later
/// disconnect cannot raise a flag belonging to a connection that is gone.
pub fn clear_ecu_cancel_handle() {
    *ecu_cancel_slot() = None;
}

impl Backend {
    /// A session with nothing open: no project, definition, tune or connection.
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            host,
            connection: Mutex::new(None),
            connection_transition: Mutex::new(()),
            connection_generation: AtomicU64::new(0),
            definition: Mutex::new(None),
            autotune_owner: Mutex::new(None),
            autotune_state: Mutex::new(AutoTuneState::new()),
            autotune_secondary_state: Mutex::new(AutoTuneState::new()),
            autotune_config: Mutex::new(None),
            delay_measurements: Mutex::new(Default::default()),
            lua_apis: Mutex::new(Default::default()),
            delay_test: Default::default(),
            tooth_capture_running: AtomicBool::new(false),
            streaming_task: Mutex::new(None),
            autotune_send_task: Mutex::new(None),
            metrics_task: Mutex::new(None),
            current_tune: Mutex::new(None),
            current_tune_path: Mutex::new(None),
            tune_modified: Mutex::new(false),
            data_logger: Mutex::new(DataLogger::default()),
            current_project: Mutex::new(None),
            ini_repository: Mutex::new(None),
            online_ini_repository: Mutex::new(OnlineIniRepository::new()),
            tune_cache: Mutex::new(None),
            ecu_unconfirmed: Mutex::new(Default::default()),
            tune_mismatch_snapshot: Mutex::new(None),
            load_audit: Mutex::new(Vec::new()),
            history: Mutex::new(None),
            demo_mode: Mutex::new(false),
            console_history: Mutex::new(Vec::new()),
            rpm_state_tracker: Mutex::new(RpmStateTracker::new()),
            wasm_plugin_manager: Mutex::new(None),
            migration_report: Mutex::new(None),
            evaluator: Mutex::new(None),
            connection_factory: Mutex::new(None),
            cached_output_channels: Mutex::new(None),
            math_channels: Mutex::new(Vec::new()),
            stream_stats: Mutex::new(StreamStats::default()),
            agent_task: Mutex::new(None),
            lua_proposal: Mutex::new(None),
            mcp_server: Default::default(),
            discord_presence: Default::default(),
            app_start_epoch: Self::process_start_epoch(),
            inc_table_cache: Self::new_inc_table_cache(),
        }
    }

    /// Epoch seconds at process start (for `timeNow()`).
    pub fn process_start_epoch() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

    /// Empty `.inc` table cache for Backend construction.
    pub fn new_inc_table_cache() -> Arc<std::sync::Mutex<IncTableCache>> {
        Arc::new(std::sync::Mutex::new(IncTableCache::default()))
    }
}

#[derive(Clone, Debug)]
pub struct TuneMismatchSnapshot {
    /// Materialized project pages (ECU base + MSQ constants) at mismatch time.
    pub project_pages: HashMap<u8, Vec<u8>>,
    /// ECU page images captured at mismatch time (base for safe project merge).
    pub ecu_pages: HashMap<u8, Vec<u8>>,
}
