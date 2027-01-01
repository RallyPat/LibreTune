//! The user's app settings (`settings.json` in the app data folder):
//! the struct, its defaults, and loading and saving it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Settings {
    #[serde(default)]
    pub last_ini_path: Option<String>,
    #[serde(default)]
    pub units_system: String, // "metric" or "imperial"
    /// Folders searched, after the INI's own folder, for files an INI refers
    /// to by name (`#include`, `.inc` lookup tables).
    #[serde(default)]
    pub ini_include_dirs: Vec<String>,
    #[serde(default)]
    pub auto_burn_on_close: bool, // Auto-burn toggle
    #[serde(default)]
    pub gauge_snap_to_grid: bool, // Dashboard gauge snap to grid
    #[serde(default)]
    pub gauge_free_move: bool, // Dashboard gauge free move
    #[serde(default)]
    pub gauge_lock: bool, // Dashboard gauge lock in place
    #[serde(default = "default_true")]
    pub auto_sync_gauge_ranges: bool, // Auto-sync gauge ranges from INI
    /// Dashboard gauge redraw cap in Hz (allowed: 10, 15, 20, 25, 30).
    /// Lower values cut CPU/battery use on dashboards with many gauges.
    #[serde(default = "default_dashboard_refresh_hz")]
    pub dashboard_refresh_hz: u32,
    /// Right-align gauge numeric value text in a fixed region so digit-count
    /// and sign changes don't shift the layout ("jumping text" fix, issue #82).
    #[serde(default)]
    pub gauge_right_align_values: bool,
    #[serde(default)]
    pub indicator_column_count: String, // "auto" or number like "12"
    #[serde(default)]
    pub indicator_fill_empty: bool, // Fill empty cells in last row
    #[serde(default)]
    pub indicator_text_fit: String, // "scale" or "wrap"

    // Status bar channel configuration
    #[serde(default)]
    pub status_bar_channels: Vec<String>, // User-selected channels for status bar (max 8)

    // Help icon visibility setting
    #[serde(default = "default_true")]
    pub show_all_help_icons: bool, // Show help icons on all fields (true) or only fields with descriptions (false)

    // Session persistence
    /// Open the last project (or the demo) at startup, rather than the
    /// welcome screen.
    #[serde(default = "default_true")]
    pub open_last_project: bool,
    /// Download a newer version by itself and install it on quitting. Off:
    /// it is only offered.
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default)]
    pub last_project_path: Option<String>,
    #[serde(default)]
    pub last_active_tab: Option<String>,

    // --- UI layout state (restored on launch) ---
    /// Whether the left sidebar is visible.
    #[serde(default = "default_true")]
    pub sidebar_visible: bool,
    /// Whether ECU-derived (INI) tuning menus are shown in the top menu bar.
    /// When disabled, those menus are still reachable from the sidebar.
    #[serde(default = "default_true")]
    pub show_ecu_menus_in_menubar: bool,
    /// Whether the AI assistant side panel is visible.
    #[serde(default)]
    pub agent_panel_visible: bool,
    /// Expanded sidebar folder IDs (JSON array of strings) for session restore.
    #[serde(default)]
    pub sidebar_expanded_ids: Option<String>,
    /// The selected dashboard file name (e.g. "Telemetry Live.ltdash.xml").
    #[serde(default)]
    pub selected_dashboard: Option<String>,
    /// Serialized open tabs (id, title, icon, type, data) for session restore.
    #[serde(default)]
    pub open_tabs: Option<String>,

    /// Render table Y axis with the origin at the bottom-left (lowest load
    /// row at the bottom) instead of the top-left.
    #[serde(default)]
    pub table_y_axis_bottom: bool,

    /// Custom color for the live cursor marker (empty = theme default)
    #[serde(default)]
    pub table_cursor_color: String,

    /// Custom color for the operating-point trail (empty = default blue)
    #[serde(default)]
    pub table_trail_color: String,

    /// Seconds before trail points expire (0 = never)
    #[serde(default = "default_trail_fade_sec")]
    pub table_trail_fade_sec: f64,

    /// The user chose "Always Allow" on the controller-command warning:
    /// command buttons in dialogs run without asking.
    #[serde(default)]
    pub controller_commands_allowed: bool,

    // Heatmap color scheme settings
    #[serde(default = "default_heatmap_scheme")]
    pub heatmap_value_scheme: String, // Scheme for VE/timing tables
    #[serde(default = "default_heatmap_scheme")]
    pub heatmap_change_scheme: String, // Scheme for AFR correction magnitude
    #[serde(default = "default_heatmap_scheme")]
    pub heatmap_coverage_scheme: String, // Scheme for hit weighting visualization
    #[serde(default)]
    pub heatmap_value_custom: Vec<String>, // Custom color stops for value context
    #[serde(default)]
    pub heatmap_change_custom: Vec<String>, // Custom color stops for change context
    #[serde(default)]
    pub heatmap_coverage_custom: Vec<String>, // Custom color stops for coverage context

    // Git version control settings
    #[serde(default = "default_auto_commit")]
    pub auto_commit_on_save: String, // "always", "never", "ask"
    #[serde(default = "default_commit_message_format")]
    pub commit_message_format: String, // Format string with {date}, {time} placeholders

    /// Global override for runtime packet mode (Auto|ForceBurst|ForceOCH|Disabled)
    #[serde(default = "default_runtime_packet_mode")]
    pub runtime_packet_mode: String,

    /// Last serial port that successfully connected (app-wide, survives project switches).
    #[serde(default)]
    pub last_serial_port: Option<String>,

    /// Auto-sync and reconnect after controller commands that reboot the ECU.
    #[serde(default = "default_true")]
    pub auto_reconnect_after_controller_command: bool,

    /// Automatically reconnect after firmware updates when the ECU reboots.
    #[serde(default = "default_true")]
    pub auto_reconnect_after_firmware: bool,

    /// FOME-specific fast comms mode for console commands
    /// When enabled for FOME ECUs, attempts a faster protocol path; falls back on error
    #[serde(default = "default_true")]
    pub fome_fast_comms_enabled: bool,

    // Auto-record settings
    #[serde(default = "default_false")]
    pub auto_record_enabled: bool, // Enable auto-start/stop recording on key-on/off
    #[serde(default = "default_key_on_rpm")]
    pub key_on_threshold_rpm: f64, // RPM threshold to detect key-on (default 100)
    #[serde(default = "default_key_off_timeout")]
    pub key_off_timeout_sec: u32, // Seconds of zero RPM to detect key-off (default 2)
    /// How a recording starts (the Log page): with Start, when the engine
    /// runs, or the whole time an ECU is connected.
    #[serde(default)]
    pub record_mode: RecordMode,
    /// Samples a second a recording keeps (1-100).
    #[serde(default = "default_log_sample_rate")]
    pub log_sample_rate_hz: f64,
    /// When a recording ends, also write it as a CSV in the logs folder's
    /// `csv/`, for tools that don't read `.ltlog`.
    #[serde(default = "default_false")]
    pub log_csv_copy: bool,
    /// Ask for a name when a recording is stopped (Settings › Data
    /// logging); off: logs keep their date-and-time names.
    #[serde(default = "default_true")]
    pub log_name_on_stop: bool,
    /// Channels left out of recordings, by the ECU's signature: a
    /// definition's channels are its own, and the demo has no project to
    /// keep them in.
    #[serde(default)]
    pub log_channels_off: HashMap<String, Vec<String>>,

    // Sound alerts (see `sound_alerts`)
    /// Play a sound when a gauge's limit is passed. Off by default, so
    /// nobody is startled.
    #[serde(default = "default_false")]
    pub sound_alerts_enabled: bool,
    /// How loud, 0 to 100.
    #[serde(default = "default_sound_alerts_volume")]
    pub sound_alerts_volume: u32,
    /// The channels picked (`true`) or left out (`false`) by the user; the
    /// others sound when `alerts::Kind::on_by_default` says so.
    #[serde(default)]
    pub sound_alert_channels: HashMap<String, bool>,

    /// The AutoTune set-up kept for each table, by definition signature:
    /// where no project is open to keep it (see `autotune_setup`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub autotune_setups: HashMap<String, HashMap<String, crate::autotune_setup::AutoTuneSetup>>,

    // Alert rules settings
    #[serde(default = "default_true")]
    pub alert_large_change_enabled: bool, // Warn when a cell change exceeds thresholds
    #[serde(default = "default_alert_large_change_abs")]
    pub alert_large_change_abs: f64, // Absolute change threshold
    #[serde(default = "default_alert_large_change_percent")]
    pub alert_large_change_percent: f64, // Percent change threshold

    // Keyboard shortcut customization (mapping from action to key binding)
    #[serde(default)]
    pub hotkey_bindings: HashMap<String, String>, // e.g., {"table.setEqual": "=", "table.smooth": "s"}

    // Onboarding state
    #[serde(default = "default_false")]
    pub onboarding_completed: bool, // Track if user has completed onboarding

    // UI language preference (BCP-47 code such as "en" or "pt-BR").
    // None = let the frontend's language detector decide (querystring/localStorage/navigator).
    #[serde(default)]
    pub language: Option<String>,

    // --- AI Assistant (bring-your-own LLM) -------------------------------
    // All gated behind `ai_assistant_enabled`, which itself requires
    // `ai_risk_acknowledged`. The model only ever *proposes* changes; nothing
    // burns to the ECU automatically.
    /// Master enable for the AI assistant. Must be paired with a risk ack.
    #[serde(default = "default_false")]
    pub ai_assistant_enabled: bool,
    /// User has acknowledged the "at your own risk" warning.
    #[serde(default = "default_false")]
    pub ai_risk_acknowledged: bool,
    /// Provider protocol: "openai" | "anthropic" | "google".
    #[serde(default = "default_ai_provider")]
    pub ai_provider: String,
    /// Base URL (empty = provider default; or local endpoint like Ollama).
    #[serde(default)]
    pub ai_base_url: String,
    /// API key (plaintext v1; OS keychain hardening is a planned follow-up).
    #[serde(default)]
    pub ai_api_key: String,
    /// Model identifier (e.g. "gpt-4o", "claude-3-5-sonnet-...").
    #[serde(default)]
    pub ai_model: String,
    #[serde(default)]
    pub ai_chatgpt_model: String,
    /// Capability the assistant is unlocked for: "read" | "tune" | "config".
    #[serde(default = "default_ai_capability")]
    pub ai_capability_tier: String,

    // --- Local MCP server (see `crate::mcp`) ---
    /// Expose the read-only tune tools to external MCP clients on loopback.
    /// Off by default: turning it on opens a socket, so it stays an explicit
    /// choice rather than something an update can switch on for the user.
    #[serde(default = "default_false")]
    pub mcp_enabled: bool,
    /// Loopback port for the MCP server.
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,

    // --- Discord Rich Presence (see `crate::discord`) ---
    /// Show what LibreTune is doing on the user's Discord profile. Off by
    /// default and opt-in: the status is visible to anyone who can see the
    /// profile, and enabling it opens a pipe to the Discord client.
    #[serde(default = "default_false")]
    pub discord_rich_presence: bool,
    /// How much the status shows: "modest" (project and RPM) or "rich"
    /// (RPM, MAP, AFR, coolant). See `discord::presence::DetailLevel`.
    #[serde(default = "default_discord_presence_detail")]
    pub discord_presence_detail: String,
}

/// Default Discord Rich Presence detail level.
pub fn default_discord_presence_detail() -> String {
    "modest".to_string()
}

/// Default MCP port. Same 8765 OpenTune used, so a client config ported over
/// only needs its URL changed.
pub fn default_mcp_port() -> u16 {
    8765
}

pub fn default_runtime_packet_mode() -> String {
    "Auto".to_string()
}

fn default_ai_provider() -> String {
    "openai".to_string()
}

fn default_ai_capability() -> String {
    "read".to_string()
}

fn default_heatmap_scheme() -> String {
    "tunerstudio".to_string()
}

fn default_trail_fade_sec() -> f64 {
    8.0
}

fn default_dashboard_refresh_hz() -> u32 {
    30
}

fn default_true() -> bool {
    true
}

fn default_false() -> bool {
    false
}

fn default_key_on_rpm() -> f64 {
    100.0
}

fn default_key_off_timeout() -> u32 {
    2
}

fn default_log_sample_rate() -> f64 {
    20.0
}

/// How a recording starts. `auto_record_enabled` (key on/off) was saved by
/// the Tauri app but never acted on; this replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordMode {
    /// Start and Stop are the user's; each recording is one log.
    #[default]
    Button,
    /// Starts when the engine turns over (above `key_on_threshold_rpm`) and
    /// stops `key_off_timeout_sec` after it stops.
    Engine,
    /// Starts when the realtime stream starts and stops on disconnect.
    Connected,
}

impl RecordMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "button" => Some(Self::Button),
            "engine" => Some(Self::Engine),
            "connected" => Some(Self::Connected),
            _ => None,
        }
    }
}

fn default_sound_alerts_volume() -> u32 {
    70
}

fn default_alert_large_change_abs() -> f64 {
    5.0
}

fn default_alert_large_change_percent() -> f64 {
    10.0
}

fn default_auto_commit() -> String {
    "ask".to_string()
}

fn default_commit_message_format() -> String {
    "Tune saved on {date} at {time}".to_string()
}

/// Persist `settings`. Expected to be called only while holding
/// [`SETTINGS_IO_LOCK`] via [`with_settings`], which also serializes the
/// read half — otherwise two in-flight commands can lose each other's
/// updates.
fn save_settings_locked(settings_path: &Path, settings: &Settings) {
    apply_unit_symbols(settings);
    apply_include_dirs(settings);
    // Ensure parent directory exists
    if let Some(parent) = settings_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // The AI API key lives in the OS keychain when one is available; the
    // settings file then keeps an empty string so the secret never rests on
    // disk. (When no keychain backend exists the plaintext fallback is
    // intentionally preserved — losing the key would lock the user out.)
    let mut to_write = settings.clone();
    if !to_write.ai_api_key.is_empty() && crate::keychain::load().is_some() {
        to_write.ai_api_key = String::new();
    }
    if let Err(e) = write_settings_atomic(settings_path, &to_write) {
        eprintln!("[WARN] Failed to save settings: {}", e);
    }
}

/// Process-wide lock serializing ALL settings read-modify-write cycles.
///
/// Why: operations run concurrently on the async runtime, and settings
/// updates used to be unsynchronized `load_settings` → mutate → `save_settings`
/// sequences. Two races resulted:
///
/// 1. **Corrupt/failed atomic writes.** Concurrent saves both wrote to the
///    SAME sibling `.tmp` file; when the first save renamed it away, the
///    second save's rename failed with "The system cannot find the file
///    specified. (os error 2)" (seen as repeated WARN spam), and truncated
///    interleaved writes to the shared tmp handle could corrupt the file.
/// 2. **Lost updates.** Two concurrent `update_setting` calls each loaded
///    their own snapshot; the second save silently reverted the first call's
///    change.
///
/// `std::sync::Mutex` (not tokio's) is correct here: the critical section is
/// pure synchronous file I/O — no `.await` — so holding it cannot deadlock
/// the executor's async tasks.
static SETTINGS_IO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run `f` against the current settings and persist the result, with the
/// whole load → mutate → save cycle serialized against every other settings
/// writer in the process.
///
/// The settings file is written even when `f` leaves the struct unchanged or
/// returns `Err` (mirroring the previous save-always semantics of
/// `update_settings`, which persists partially-applied batches).
pub fn with_settings_at<R>(settings_path: &Path, f: impl FnOnce(&mut Settings) -> R) -> R {
    let _guard = SETTINGS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut settings = load_settings_from(settings_path);
    let result = f(&mut settings);
    save_settings_locked(settings_path, &settings);
    result
}

impl crate::Backend {
    /// Give the key-on/off tracker the saved limits, so a change applies
    /// at once rather than at the next connect.
    pub async fn refresh_key_limits(&self) {
        let s = self.load_settings();
        let mut tracker = self.rpm_state_tracker.lock().await;
        tracker.on_rpm = s.key_on_threshold_rpm;
        tracker.off_after_s = s.key_off_timeout_sec;
    }

    /// Whether the engine counts as running now (above the key-on rpm).
    pub async fn engine_running(&self) -> bool {
        self.rpm_state_tracker.lock().await.current_state == crate::state::RpmState::On
    }

    /// The settings as saved now.
    pub fn load_settings(&self) -> Settings {
        load_settings_from(&self.settings_path())
    }

    /// Change the settings and save them; see [`with_settings_at`].
    pub fn with_settings<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> R {
        with_settings_at(&self.settings_path(), f)
    }
}

/// Write `settings` to `path` atomically: serialize to a sibling `.tmp` file,
/// flush it to disk, then rename it over the real path. A crash, kill, or
/// power loss mid-write leaves either the old file or the fully-written new
/// one — never a truncated/partial file — because `std::fs::write`'s
/// truncate-then-write-in-place was exactly what could corrupt the file that
/// every setting (AI keys, hotkeys, layout, everything) lives in, with no
/// backup anywhere. `rename` onto an existing path is atomic on both
/// Windows and Unix as long as source and destination are on the same
/// volume, which a sibling file in the same directory always is.
fn write_settings_atomic(path: &Path, settings: &Settings) -> io::Result<()> {
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let tmp_path = path.with_extension("json.tmp");
    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp_path, path)
}

/// Construct the default `Settings` using the SAME values serde applies when a
/// field is missing during deserialization.
///
/// This is intentionally **not** the derived `Default` impl (which sets every
/// `bool` to `false` and every `String` to `""`, ignoring the `#[serde(default =
/// "...")]` attributes). Using `Settings::default()` as the no-file fallback
/// was the root cause of `sidebar_visible` (and every other `default_true`
/// field) silently becoming `false` on first run, because the all-`false`
/// struct was then written back to disk. Keep this in sync with the
/// `#[serde(default = "...")]` attributes on the struct fields.
fn default_settings() -> Settings {
    Settings {
        last_ini_path: None,
        units_system: String::new(),
        ini_include_dirs: Vec::new(),
        auto_burn_on_close: false,
        gauge_snap_to_grid: false,
        gauge_free_move: false,
        gauge_lock: false,
        auto_sync_gauge_ranges: default_true(),
        dashboard_refresh_hz: default_dashboard_refresh_hz(),
        gauge_right_align_values: false,
        indicator_column_count: String::new(),
        indicator_fill_empty: false,
        indicator_text_fit: String::new(),
        status_bar_channels: Vec::new(),
        show_all_help_icons: default_true(),
        open_last_project: default_true(),
        auto_update: false,
        last_project_path: None,
        last_active_tab: None,
        sidebar_visible: default_true(),
        show_ecu_menus_in_menubar: default_true(),
        agent_panel_visible: false,
        sidebar_expanded_ids: None,
        selected_dashboard: None,
        open_tabs: None,
        table_y_axis_bottom: false,
        table_cursor_color: String::new(),
        table_trail_color: String::new(),
        table_trail_fade_sec: default_trail_fade_sec(),
        controller_commands_allowed: false,
        heatmap_value_scheme: default_heatmap_scheme(),
        heatmap_change_scheme: default_heatmap_scheme(),
        heatmap_coverage_scheme: default_heatmap_scheme(),
        heatmap_value_custom: Vec::new(),
        heatmap_change_custom: Vec::new(),
        heatmap_coverage_custom: Vec::new(),
        auto_commit_on_save: default_auto_commit(),
        commit_message_format: default_commit_message_format(),
        runtime_packet_mode: default_runtime_packet_mode(),
        last_serial_port: None,
        auto_reconnect_after_controller_command: default_true(),
        auto_reconnect_after_firmware: default_true(),
        fome_fast_comms_enabled: default_true(),
        auto_record_enabled: default_false(),
        key_on_threshold_rpm: default_key_on_rpm(),
        key_off_timeout_sec: default_key_off_timeout(),
        record_mode: RecordMode::default(),
        log_sample_rate_hz: default_log_sample_rate(),
        log_csv_copy: default_false(),
        log_name_on_stop: default_true(),
        log_channels_off: HashMap::new(),
        sound_alerts_enabled: default_false(),
        sound_alerts_volume: default_sound_alerts_volume(),
        sound_alert_channels: HashMap::new(),
        autotune_setups: HashMap::new(),
        alert_large_change_enabled: default_true(),
        alert_large_change_abs: default_alert_large_change_abs(),
        alert_large_change_percent: default_alert_large_change_percent(),
        hotkey_bindings: HashMap::new(),
        onboarding_completed: false,
        language: None,
        ai_assistant_enabled: false,
        ai_risk_acknowledged: false,
        ai_provider: default_ai_provider(),
        ai_base_url: String::new(),
        ai_api_key: String::new(),
        ai_model: String::new(),
        ai_chatgpt_model: String::new(),
        ai_capability_tier: default_ai_capability(),
        mcp_enabled: false,
        mcp_port: default_mcp_port(),
        discord_rich_presence: false,
        discord_presence_detail: default_discord_presence_detail(),
    }
}

/// Symbols declared by the loaded project, if it declared any. These outrank
/// any inference from the app's units preference, because they are the tune's
/// own statement of how it was built rather than a guess about the user.
static PROJECT_SYMBOLS: std::sync::RwLock<Option<Vec<String>>> = std::sync::RwLock::new(None);

/// Read `ecuSettings` from the project.properties beside `ini_path` and seed
/// the INI parser's conditional symbols from it.
///
/// TunerStudio stores, e.g.,
/// `ecuSettings=AFR|CELSIUS|enablehardware_test_OFF|` in
/// `projectCfg/project.properties`, the same folder as the controller INI, and
/// those tokens are exactly the symbols its `#if` blocks test.
///
/// Must run before the INI is parsed: `#if CELSIUS` is resolved during parsing.
pub fn seed_symbols_from_project(ini_path: &Path, settings: &Settings) {
    match project_declared_symbols(ini_path) {
        Some(symbols) => {
            tracing::info!(?symbols, "INI symbols taken from the project's ecuSettings");
            if let Ok(mut guard) = PROJECT_SYMBOLS.write() {
                *guard = Some(symbols.clone());
            }
            libretune_core::ini::set_default_symbols(symbols);
        }
        None => {
            // This project makes no declaration, so the previous one's must be
            // dropped: PROJECT_SYMBOLS outranks the units preference, and
            // leaving it set means opening a Celsius project and then an
            // undeclared one silently keeps Celsius - with no setting able to
            // override it for the rest of the session.
            if let Ok(mut guard) = PROJECT_SYMBOLS.write() {
                *guard = None;
            }
            apply_unit_symbols(settings);
        }
    }
}

/// The symbols a project declares in `ecuSettings`, if it declares any.
///
/// Split out from the seeding so the parsing rules - pipe-separated, trailing
/// empty token discarded - can be tested without a settings fixture.
fn project_declared_symbols(ini_path: &Path) -> Option<Vec<String>> {
    ini_path
        .parent()
        .map(|dir| dir.join("project.properties"))
        .filter(|p| p.exists())
        .and_then(|p| libretune_core::project::Properties::load(&p).ok())
        .and_then(|props| props.get("ecuSettings").cloned())
        .map(|raw| {
            raw.split('|')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
}

/// Seed the INI preprocessor's conditional symbols.
///
/// An INI selects metric units through `#if CELSIUS`, and TunerStudio defines
/// that symbol from the project's `ecuSettings`. LibreTune never carried it, so
/// the Fahrenheit `#else` arm always won: a 23 degC cold start showed 73 on the
/// gauge, labelled with the INI's generic "TEMP".
///
/// A project that declares its own `ecuSettings` decides this outright. Only
/// when there is no declaration does the units preference stand in, and then an
/// explicit "metric" is required: the preference defaults to an empty string,
/// so treating "not imperial" as metric would switch every existing install to
/// Celsius whether or not it wanted that.
pub fn apply_unit_symbols(settings: &Settings) {
    if let Ok(guard) = PROJECT_SYMBOLS.read() {
        if let Some(symbols) = guard.as_ref() {
            libretune_core::ini::set_default_symbols(symbols.clone());
            return;
        }
    }

    let mut symbols: Vec<String> = Vec::new();
    if settings.units_system.eq_ignore_ascii_case("metric") {
        symbols.push("CELSIUS".to_string());
    }
    libretune_core::ini::set_default_symbols(symbols);
}

/// Hand the user's INI include folders to the parser and `.inc` lookups.
pub fn apply_include_dirs(settings: &Settings) {
    libretune_core::ini::set_include_dirs(
        settings
            .ini_include_dirs
            .iter()
            .map(|d| d.trim())
            .filter(|d| !d.is_empty())
            .map(std::path::PathBuf::from),
    );
}

pub fn load_settings_from(settings_path: &Path) -> Settings {
    if let Ok(content) = std::fs::read_to_string(settings_path) {
        if let Some(mut settings) = parse_settings_or_backup(settings_path, &content) {
            if settings.runtime_packet_mode.trim().is_empty() {
                settings.runtime_packet_mode = default_runtime_packet_mode();
            }
            migrate_ai_key_to_keychain(&mut settings);
            apply_unit_symbols(&settings);
            apply_include_dirs(&settings);
            return settings;
        }
    }
    // Ensure default runtime mode is set when no file exists
    let mut s = default_settings();
    if s.runtime_packet_mode.trim().is_empty() {
        s.runtime_packet_mode = default_runtime_packet_mode();
    }
    apply_unit_symbols(&s);
    s
}

/// Move a plaintext AI API key into the OS keychain (one-time migration),
/// and fill the in-memory key from the keychain when the file has none.
/// Graceful on every failure path: no keychain → keep plaintext as-is, so
/// the assistant keeps working exactly as before this hardening existed.
fn migrate_ai_key_to_keychain(settings: &mut Settings) {
    if !settings.ai_api_key.is_empty() {
        // Plaintext found in the file: try to move it to the keychain. On
        // success the in-memory value stays (callers use it at runtime) but
        // the next save writes an empty string in its place.
        if crate::keychain::store(&settings.ai_api_key).is_ok() {
            tracing::info!("migrated AI API key from settings.json to the OS keychain");
        }
        return; // keep the in-memory value regardless
    }
    // File has no key: the authoritative copy (if any) is the keychain.
    if let Some(key) = crate::keychain::load() {
        settings.ai_api_key = key;
    }
}

/// Parse `content` (the text of `path`) as `Settings`. On failure, renames
/// `path` aside to `<path>.corrupt` instead of leaving the caller to
/// silently fall back to all-defaults and then overwrite the unreadable
/// original on the next save — that used to discard a corrupt settings file
/// (and every preference in it) with no warning and no way to recover it.
fn parse_settings_or_backup(path: &Path, content: &str) -> Option<Settings> {
    match serde_json::from_str::<Settings>(content) {
        Ok(settings) => Some(settings),
        Err(e) => {
            eprintln!(
                "[WARN] settings.json failed to parse ({}); backing it up to {}.corrupt \
                 instead of discarding it, and resetting to defaults for this session.",
                e,
                path.display()
            );
            let backup_path = path.with_extension("json.corrupt");
            let _ = std::fs::rename(path, &backup_path);
            None
        }
    }
}

/// Apply a single key/value to a `Settings` struct in place (no disk I/O).
/// Shared by `update_setting` (single) and `update_settings` (batch) so the
/// match logic stays in one place.
fn apply_setting(settings: &mut Settings, key: &str, value: &str) -> Result<(), String> {
    match key {
        "units_system" => settings.units_system = value.to_string(),
        // One folder per line.
        "ini_include_dirs" => {
            settings.ini_include_dirs = value
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        }
        "auto_burn_on_close" => {
            settings.auto_burn_on_close = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "gauge_snap_to_grid" => {
            settings.gauge_snap_to_grid = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "gauge_free_move" => {
            settings.gauge_free_move = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "gauge_lock" => settings.gauge_lock = value.parse().map_err(|_| "Invalid boolean value")?,
        "auto_sync_gauge_ranges" => {
            settings.auto_sync_gauge_ranges = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "dashboard_refresh_hz" => {
            let hz: u32 = value.parse().map_err(|_| "Invalid number value")?;
            // Whitelist: keeps the renderer's frame budget predictable.
            match hz {
                10 | 15 | 20 | 25 | 30 => settings.dashboard_refresh_hz = hz,
                _ => return Err("dashboard_refresh_hz must be one of 10, 15, 20, 25, 30".into()),
            }
        }
        "gauge_right_align_values" => {
            settings.gauge_right_align_values =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        "indicator_column_count" => settings.indicator_column_count = value.to_string(),
        "indicator_fill_empty" => {
            settings.indicator_fill_empty = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "indicator_text_fit" => settings.indicator_text_fit = value.to_string(),
        // Status bar channels (JSON array)
        "status_bar_channels" => {
            settings.status_bar_channels = serde_json::from_str(value)
                .map_err(|e| format!("Invalid JSON for status_bar_channels: {}", e))?
        }
        // Heatmap scheme settings
        "heatmap_value_scheme" => settings.heatmap_value_scheme = value.to_string(),
        "heatmap_change_scheme" => settings.heatmap_change_scheme = value.to_string(),
        "heatmap_coverage_scheme" => settings.heatmap_coverage_scheme = value.to_string(),
        // Help icon visibility
        "show_all_help_icons" => {
            settings.show_all_help_icons = value.parse().map_err(|_| "Invalid boolean value")?
        }
        // Alert rules settings
        "alert_large_change_enabled" => {
            settings.alert_large_change_enabled =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        "alert_large_change_abs" => {
            settings.alert_large_change_abs = value.parse().map_err(|_| "Invalid number value")?
        }
        "alert_large_change_percent" => {
            settings.alert_large_change_percent =
                value.parse().map_err(|_| "Invalid number value")?
        }
        "runtime_packet_mode" => {
            settings.runtime_packet_mode = value.to_string();
        }
        "last_serial_port" => {
            settings.last_serial_port = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        "auto_reconnect_after_controller_command" => {
            settings.auto_reconnect_after_controller_command =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        "auto_reconnect_after_firmware" => {
            settings.auto_reconnect_after_firmware =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        "onboarding_completed" => {
            settings.onboarding_completed = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "table_y_axis_bottom" => {
            settings.table_y_axis_bottom = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "show_ecu_menus_in_menubar" => {
            settings.show_ecu_menus_in_menubar =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        "table_cursor_color" => settings.table_cursor_color = value.to_string(),
        "table_trail_color" => settings.table_trail_color = value.to_string(),
        "table_trail_fade_sec" => {
            settings.table_trail_fade_sec = value.parse().map_err(|_| "Invalid number")?
        }
        "controller_commands_allowed" => {
            settings.controller_commands_allowed =
                value.parse().map_err(|_| "Invalid boolean value")?
        }
        // Session persistence
        "open_last_project" => {
            settings.open_last_project = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "auto_update" => {
            settings.auto_update = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "last_project_path" => {
            settings.last_project_path = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        "last_active_tab" => {
            settings.last_active_tab = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        // UI layout state.
        "sidebar_visible" => {
            settings.sidebar_visible = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "agent_panel_visible" => {
            settings.agent_panel_visible = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "sidebar_expanded_ids" => {
            settings.sidebar_expanded_ids = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        "selected_dashboard" => {
            settings.selected_dashboard = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        "open_tabs" => {
            // Store the JSON blob as-is; the frontend parses it.
            settings.open_tabs = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        "language" => {
            settings.language = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }

        // --- AI Assistant settings (all keys must have arms; see repo memory
        // about the latent auto_commit_on_save bug). ---
        "ai_assistant_enabled" => {
            // Refuse to enable without a risk acknowledgement.
            let want: bool = value.parse().map_err(|_| "Invalid boolean value")?;
            if want && !settings.ai_risk_acknowledged {
                return Err(
                    "Cannot enable AI assistant without acknowledging the risk warning".to_string(),
                );
            }
            settings.ai_assistant_enabled = want;
        }
        "ai_risk_acknowledged" => {
            settings.ai_risk_acknowledged = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "ai_provider" => {
            // Changing the provider invalidates the prior risk ack boundary,
            // so force the user to re-acknowledge.
            if value != settings.ai_provider {
                settings.ai_risk_acknowledged = false;
                settings.ai_assistant_enabled = false;
            }
            settings.ai_provider = value.to_string();
        }
        "ai_base_url" => settings.ai_base_url = value.to_string(),
        "ai_api_key" => {
            // Changing the key invalidates the prior risk ack boundary.
            if value != settings.ai_api_key {
                settings.ai_risk_acknowledged = false;
                settings.ai_assistant_enabled = false;
            }
            // Prefer the OS keychain for the secret; when no backend is
            // available, fall back to the settings file (previous behavior).
            if value.is_empty() {
                crate::keychain::delete();
            } else if crate::keychain::store(value).is_err() {
                eprintln!(
                    "[WARN] no OS keychain available; storing the AI API key in settings.json"
                );
            }
            settings.ai_api_key = value.to_string();
        }
        "ai_chatgpt_model" => settings.ai_chatgpt_model = value.to_string(),
        "ai_model" => settings.ai_model = value.to_string(),
        "ai_capability_tier" => settings.ai_capability_tier = value.to_string(),
        // Version control settings
        "auto_commit_on_save" => settings.auto_commit_on_save = value.to_string(),
        "commit_message_format" => settings.commit_message_format = value.to_string(),
        // FOME fast comms toggle
        "fome_fast_comms_enabled" => {
            settings.fome_fast_comms_enabled = value.parse().map_err(|_| "Invalid boolean value")?
        }
        // Auto-record (data logging) settings
        "auto_record_enabled" => {
            settings.auto_record_enabled = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "key_on_threshold_rpm" => {
            settings.key_on_threshold_rpm = value.parse().map_err(|_| "Invalid number value")?
        }
        "key_off_timeout_sec" => {
            settings.key_off_timeout_sec = value.parse().map_err(|_| "Invalid number value")?
        }
        "record_mode" => {
            settings.record_mode = RecordMode::parse(value).ok_or("Invalid recording mode")?
        }
        "log_sample_rate_hz" => {
            let rate: f64 = value.parse().map_err(|_| "Invalid number value")?;
            settings.log_sample_rate_hz = rate.clamp(1.0, 100.0)
        }
        "sound_alerts_enabled" => {
            settings.sound_alerts_enabled = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "sound_alerts_volume" => {
            let volume: u32 = value.parse().map_err(|_| "Invalid number value")?;
            settings.sound_alerts_volume = volume.min(100)
        }
        "log_name_on_stop" => {
            settings.log_name_on_stop = value.parse().map_err(|_| "Invalid boolean value")?
        }
        "log_csv_copy" => {
            settings.log_csv_copy = value.parse().map_err(|_| "Invalid boolean value")?
        }
        _ => return Err(format!("Unknown setting: {}", key)),
    }
    Ok(())
}

/// The commands that change settings from the frontend. Each one saves the
/// file and tells listeners which key changed.
impl crate::Backend {
    pub async fn get_settings(&self) -> crate::BackendResult<Settings> {
        Ok(self.load_settings())
    }

    /// Update a single setting.
    pub async fn update_setting(&self, key: String, value: String) -> crate::BackendResult<()> {
        self.with_settings(|settings| apply_setting(settings, &key, &value))?;
        if key.starts_with("key_o") {
            self.refresh_key_limits().await;
        }
        if key.starts_with("sound_alert") {
            self.refresh_sound_alerts().await;
        }
        self.host
            .emit(crate::events::Event::SettingsChanged(key.clone()));
        Ok(())
    }

    /// Update multiple settings in a SINGLE load + save cycle. Much faster
    /// than calling `update_setting` repeatedly (which re-reads and re-writes
    /// the settings file on every call). Used by the Settings dialog's
    /// Apply/OK to avoid the multi-second delay from ~30 sequential disk
    /// writes. Every valid update is saved even when others fail; the
    /// failures come back together, one per line.
    pub async fn update_settings(
        &self,
        updates: Vec<(String, String)>,
    ) -> crate::BackendResult<()> {
        let errors = self.with_settings(|settings| {
            let mut errors: Vec<String> = Vec::new();
            for (key, value) in &updates {
                if let Err(e) = apply_setting(settings, key, value) {
                    errors.push(format!("{}: {}", key, e));
                }
            }
            errors
        });
        if updates.iter().any(|(k, _)| k.starts_with("key_o")) {
            self.refresh_key_limits().await;
        }
        if updates.iter().any(|(k, _)| k.starts_with("sound_alert")) {
            self.refresh_sound_alerts().await;
        }
        // Notify listeners that settings changed (one event rather than N).
        self.host
            .emit(crate::events::Event::SettingsChanged("__batch__".into()));
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n").into())
        }
    }

    /// Update custom heatmap color stops for a context.
    pub async fn update_heatmap_custom_stops(
        &self,
        context: String,
        stops: Vec<String>,
    ) -> crate::BackendResult<()> {
        Ok(self.with_settings(|settings| match context.as_str() {
            "value" => {
                settings.heatmap_value_custom = stops;
                Ok(())
            }
            "change" => {
                settings.heatmap_change_custom = stops;
                Ok(())
            }
            "coverage" => {
                settings.heatmap_coverage_custom = stops;
                Ok(())
            }
            _ => Err(format!("Unknown heatmap context: {}", context)),
        })?)
    }

    /// `inc` folders of TS installs found in their usual places, for the
    /// user to add to the INI include folders.
    pub async fn detect_ts_include_dirs(&self) -> crate::BackendResult<Vec<String>> {
        Ok(libretune_core::ini::detect_ts_include_dirs()
            .into_iter()
            .map(|d| d.to_string_lossy().into_owned())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn default_settings_matches_serde_defaults_for_missing_fields() {
        // The whole point of default_settings() is to mirror what serde
        // produces when every field is absent (see its doc comment on the
        // sidebar_visible incident). Parsing "{}" is the ground truth for
        // that; if a field's #[serde(default...)] ever drifts from its
        // hand-written value here, this catches it instead of silently
        // shipping a divergence.
        let from_empty_json: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            serde_json::to_string(&default_settings()).unwrap(),
            serde_json::to_string(&from_empty_json).unwrap()
        );
    }

    #[test]
    fn write_settings_atomic_round_trips() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("settings.json");

        let mut settings = default_settings();
        settings.units_system = "imperial".to_string();

        write_settings_atomic(&path, &settings).expect("write should succeed");

        // The .tmp sibling must not be left behind after a successful write.
        assert!(!path.with_extension("json.tmp").exists());

        let content = std::fs::read_to_string(&path).unwrap();
        let loaded: Settings = serde_json::from_str(&content).unwrap();
        assert_eq!(loaded.units_system, "imperial");
    }

    #[test]
    fn parse_settings_or_backup_returns_settings_on_valid_json() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"units_system":"metric"}"#).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();

        let result = parse_settings_or_backup(&path, &content);
        assert!(result.is_some());
        assert_eq!(result.unwrap().units_system, "metric");
        // A successful parse must not touch the original file.
        assert!(path.exists());
    }

    #[test]
    fn parse_settings_or_backup_preserves_corrupt_file_instead_of_discarding_it() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("settings.json");
        // Simulates a crash/kill mid-write leaving truncated JSON.
        std::fs::write(&path, r#"{"units_system":"metr"#).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();

        let result = parse_settings_or_backup(&path, &content);
        assert!(result.is_none());

        // The corrupt file must survive under a backup name, not vanish.
        assert!(!path.exists());
        let backup_path = path.with_extension("json.corrupt");
        assert!(backup_path.exists());
        assert_eq!(
            std::fs::read_to_string(&backup_path).unwrap(),
            r#"{"units_system":"metr"#
        );
    }

    /// The project states its own units, so nothing is inferred from a UI
    /// preference. This is the declaration from a real NA6 Speeduino project
    /// whose `units_system` is the empty default - the case where either
    /// direction of guess is wrong for somebody.
    #[test]
    fn project_ecu_settings_decide_the_ini_symbols() {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("projectCfg");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(
            cfg.join("project.properties"),
            "projectName=NA6_SPEEDUINO
             ecuSettings=AFR|CELSIUS|enablehardware_test_OFF|resetcontrol_standard|
",
        )
        .unwrap();

        let _symbols = crate::test_fixtures::INI_SYMBOLS.blocking_lock();
        seed_symbols_from_project(&cfg.join("mainController.ini"), &Settings::default());

        let symbols = PROJECT_SYMBOLS.read().unwrap().clone().unwrap();
        assert!(symbols.iter().any(|s| s == "CELSIUS"));
        assert_eq!(symbols.len(), 4, "the trailing empty token is not a symbol");

        // The declaration outranks the preference, so a user who never opened
        // Settings still gets the units the tune was built in.
        apply_unit_symbols(&Settings {
            units_system: String::new(),
            ..Default::default()
        });
        assert!(PROJECT_SYMBOLS
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .iter()
            .any(|s| s == "CELSIUS"));

        *PROJECT_SYMBOLS.write().unwrap() = None;
    }

    #[test]
    fn parse_settings_or_backup_tolerates_missing_originally_non_default_fields() {
        // Before these fields got #[serde(default)], a settings.json missing
        // any one of them (e.g. saved by an older version, or with the key
        // manually removed) failed deserialization entirely and silently
        // reset every other setting too. Confirm each now degrades to just
        // that field's own default instead.
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"auto_burn_on_close":true}"#).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();

        let result = parse_settings_or_backup(&path, &content);
        let settings = result.expect("missing fields should no longer break the whole parse");
        assert!(settings.auto_burn_on_close);
        assert_eq!(settings.last_ini_path, None);
        assert_eq!(settings.units_system, "");
    }

    /// A session keeps its settings in `settings.json` under the host's app
    /// data folder, and a change made through it is there on the next load.
    #[test]
    fn a_session_saves_its_settings_in_the_app_data_folder() {
        let session = crate::Backend::for_test();
        assert!(!session.load_settings().onboarding_completed);

        session.with_settings(|s| s.onboarding_completed = true);

        assert!(session.app_data_dir().join("settings.json").is_file());
        assert!(session.load_settings().onboarding_completed);
    }
}

#[cfg(test)]
mod command_tests {
    use super::{apply_setting, Settings};
    use crate::events::Event;
    use crate::testing::RecordingHost;
    use crate::Backend;
    use serde_json::{json, Value};

    /// Every key the Settings dialog sends, with a value and what it is
    /// saved as. `ai_api_key` has its own test: it is not saved in the file.
    fn every_key() -> Vec<(&'static str, &'static str, Value)> {
        vec![
            ("units_system", "imperial", json!("imperial")),
            ("ini_include_dirs", "/a\n\n /b \n", json!(["/a", "/b"])),
            ("auto_burn_on_close", "true", json!(true)),
            ("gauge_snap_to_grid", "true", json!(true)),
            ("gauge_free_move", "true", json!(true)),
            ("gauge_lock", "true", json!(true)),
            ("auto_sync_gauge_ranges", "true", json!(true)),
            ("dashboard_refresh_hz", "25", json!(25)),
            ("gauge_right_align_values", "true", json!(true)),
            ("indicator_column_count", "4", json!("4")),
            ("indicator_fill_empty", "true", json!(true)),
            ("indicator_text_fit", "shrink", json!("shrink")),
            (
                "status_bar_channels",
                r#"["rpm","afr"]"#,
                json!(["rpm", "afr"]),
            ),
            ("heatmap_value_scheme", "a", json!("a")),
            ("heatmap_change_scheme", "b", json!("b")),
            ("heatmap_coverage_scheme", "c", json!("c")),
            ("show_all_help_icons", "true", json!(true)),
            ("alert_large_change_enabled", "true", json!(true)),
            ("alert_large_change_abs", "7.5", json!(7.5)),
            ("alert_large_change_percent", "12", json!(12.0)),
            ("runtime_packet_mode", "OCH", json!("OCH")),
            ("last_serial_port", "/dev/ttyACM0", json!("/dev/ttyACM0")),
            (
                "auto_reconnect_after_controller_command",
                "true",
                json!(true),
            ),
            ("auto_reconnect_after_firmware", "true", json!(true)),
            ("onboarding_completed", "true", json!(true)),
            ("table_y_axis_bottom", "true", json!(true)),
            ("show_ecu_menus_in_menubar", "false", json!(false)),
            ("table_cursor_color", "#fff", json!("#fff")),
            ("table_trail_color", "#000", json!("#000")),
            ("table_trail_fade_sec", "3.5", json!(3.5)),
            ("controller_commands_allowed", "true", json!(true)),
            ("open_last_project", "false", json!(false)),
            ("auto_update", "true", json!(true)),
            ("last_project_path", "/p", json!("/p")),
            ("last_active_tab", "ve", json!("ve")),
            ("sidebar_visible", "false", json!(false)),
            ("agent_panel_visible", "true", json!(true)),
            ("sidebar_expanded_ids", "a,b", json!("a,b")),
            ("selected_dashboard", "Basic", json!("Basic")),
            ("open_tabs", "[]", json!("[]")),
            ("language", "pl", json!("pl")),
            ("ai_risk_acknowledged", "true", json!(true)),
            ("ai_assistant_enabled", "true", json!(true)),
            (
                "ai_base_url",
                "http://localhost:11434",
                json!("http://localhost:11434"),
            ),
            ("ai_chatgpt_model", "m1", json!("m1")),
            ("ai_model", "m2", json!("m2")),
            ("ai_capability_tier", "tune", json!("tune")),
            ("auto_commit_on_save", "always", json!("always")),
            ("commit_message_format", "{date}", json!("{date}")),
            ("fome_fast_comms_enabled", "false", json!(false)),
            ("auto_record_enabled", "true", json!(true)),
            ("key_on_threshold_rpm", "250", json!(250.0)),
            ("key_off_timeout_sec", "5", json!(5)),
            ("record_mode", "engine", json!("engine")),
            ("log_sample_rate_hz", "50", json!(50.0)),
            ("log_csv_copy", "true", json!(true)),
            ("log_name_on_stop", "false", json!(false)),
            ("sound_alerts_enabled", "true", json!(true)),
            ("sound_alerts_volume", "40", json!(40)),
        ]
    }

    #[tokio::test]
    async fn the_settings_dialog_s_keys_are_saved_in_one_batch() {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let keys = every_key();
        session
            .update_settings(
                keys.iter()
                    .map(|(k, v, _)| (k.to_string(), v.to_string()))
                    .collect(),
            )
            .await
            .unwrap();

        let saved = serde_json::to_value(session.get_settings().await.unwrap()).unwrap();
        for (key, _, expected) in &keys {
            assert_eq!(&saved[key], expected, "{key}");
        }
        assert!(matches!(
            host.events().as_slice(),
            [Event::SettingsChanged(key)] if key == "__batch__"
        ));

        // An empty value clears the optional ones.
        for key in [
            "last_serial_port",
            "last_project_path",
            "last_active_tab",
            "sidebar_expanded_ids",
            "selected_dashboard",
            "open_tabs",
            "language",
        ] {
            session
                .update_setting(key.into(), String::new())
                .await
                .unwrap();
            let saved = serde_json::to_value(session.load_settings()).unwrap();
            assert_eq!(saved[key], Value::Null, "{key}");
        }
    }

    #[tokio::test]
    async fn one_setting_is_saved_and_named_in_the_event() {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        session
            .update_setting("units_system".into(), "imperial".into())
            .await
            .unwrap();
        assert_eq!(session.load_settings().units_system, "imperial");
        assert!(matches!(
            host.events().as_slice(),
            [Event::SettingsChanged(key)] if key == "units_system"
        ));

        let err = session
            .update_setting("no_such_key".into(), "1".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Unknown setting: no_such_key");
        assert_eq!(host.events().len(), 1, "a refused change is not announced");
    }

    #[tokio::test]
    async fn a_batch_keeps_the_good_values_and_lists_every_bad_one() {
        let session = Backend::for_test();
        let err = session
            .update_settings(vec![
                ("gauge_lock".into(), "yes".into()),
                ("units_system".into(), "imperial".into()),
                ("dashboard_refresh_hz".into(), "60".into()),
                ("alert_large_change_abs".into(), "lots".into()),
                ("table_trail_fade_sec".into(), "x".into()),
                ("status_bar_channels".into(), "rpm".into()),
            ])
            .await
            .unwrap_err()
            .to_string();
        let lines: Vec<_> = err.lines().collect();
        assert_eq!(lines.len(), 5, "{err}");
        assert_eq!(lines[0], "gauge_lock: Invalid boolean value");
        assert_eq!(
            lines[1],
            "dashboard_refresh_hz: dashboard_refresh_hz must be one of 10, 15, 20, 25, 30"
        );
        assert_eq!(lines[2], "alert_large_change_abs: Invalid number value");
        assert_eq!(lines[3], "table_trail_fade_sec: Invalid number");
        assert!(
            lines[4].starts_with("status_bar_channels: Invalid JSON"),
            "{err}"
        );
        assert_eq!(session.load_settings().units_system, "imperial");
    }

    #[test]
    fn the_assistant_cannot_be_enabled_without_the_risk_acknowledgement() {
        let mut settings = Settings::default();
        assert_eq!(
            apply_setting(&mut settings, "ai_assistant_enabled", "true").unwrap_err(),
            "Cannot enable AI assistant without acknowledging the risk warning"
        );
        apply_setting(&mut settings, "ai_assistant_enabled", "false").unwrap();

        // Switching provider withdraws both the acknowledgement and the
        // assistant; naming the same provider again does not.
        apply_setting(&mut settings, "ai_risk_acknowledged", "true").unwrap();
        apply_setting(&mut settings, "ai_assistant_enabled", "true").unwrap();
        let provider = settings.ai_provider.clone();
        apply_setting(&mut settings, "ai_provider", &provider).unwrap();
        assert!(settings.ai_assistant_enabled);
        apply_setting(&mut settings, "ai_provider", "someone-else").unwrap();
        assert_eq!(settings.ai_provider, "someone-else");
        assert!(!settings.ai_assistant_enabled && !settings.ai_risk_acknowledged);
    }

    #[test]
    fn include_folders_are_one_per_line() {
        let mut settings = Settings::default();
        apply_setting(
            &mut settings,
            "ini_include_dirs",
            "/Applications/TunerStudio_MS.app/Contents/Java/inc\n\n  /opt/inc  \n",
        )
        .unwrap();
        assert_eq!(
            settings.ini_include_dirs,
            [
                "/Applications/TunerStudio_MS.app/Contents/Java/inc",
                "/opt/inc"
            ]
        );
    }

    #[tokio::test]
    async fn heatmap_stops_are_saved_per_context() {
        let session = Backend::for_test();
        for context in ["value", "change", "coverage"] {
            session
                .update_heatmap_custom_stops(context.into(), vec![format!("#{context}")])
                .await
                .unwrap();
        }
        let settings = session.load_settings();
        assert_eq!(settings.heatmap_value_custom, ["#value"]);
        assert_eq!(settings.heatmap_change_custom, ["#change"]);
        assert_eq!(settings.heatmap_coverage_custom, ["#coverage"]);
        assert_eq!(
            session
                .update_heatmap_custom_stops("speed".into(), Vec::new())
                .await
                .unwrap_err()
                .to_string(),
            "Unknown heatmap context: speed"
        );
        // Whatever is installed on this machine, the answer is a list of
        // folders.
        let found = session.detect_ts_include_dirs().await.unwrap();
        assert!(found.iter().all(|d| !d.is_empty()));
    }

    #[tokio::test]
    async fn the_api_key_goes_to_the_keychain_not_the_settings_file() {
        let session = Backend::for_test();
        session
            .update_settings(
                [
                    ("ai_risk_acknowledged", "true"),
                    ("ai_assistant_enabled", "true"),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            )
            .await
            .unwrap();
        session
            .update_setting("ai_api_key".into(), "sk-test".into())
            .await
            .unwrap();

        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(session.settings_path()).unwrap())
                .unwrap();
        assert_eq!(file["ai_api_key"], json!(""));
        assert_eq!(crate::keychain::load().as_deref(), Some("sk-test"));
        let settings = session.load_settings();
        assert_eq!(settings.ai_api_key, "sk-test");
        // A new key withdraws the go-ahead given for the old one.
        assert!(!settings.ai_assistant_enabled && !settings.ai_risk_acknowledged);

        // Clearing the key removes it from the keychain too.
        session
            .update_setting("ai_api_key".into(), String::new())
            .await
            .unwrap();
        assert_eq!(crate::keychain::load(), None);
        assert_eq!(session.load_settings().ai_api_key, "");
    }

    #[tokio::test]
    async fn a_key_left_in_the_settings_file_moves_to_the_keychain() {
        let session = Backend::for_test();
        let path = session.settings_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"ai_api_key": "sk-plain"}"#).unwrap();
        assert_eq!(session.load_settings().ai_api_key, "sk-plain");
        assert_eq!(crate::keychain::load().as_deref(), Some("sk-plain"));
        // The next save takes it out of the file.
        session.with_settings(|_| ());
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(file["ai_api_key"], json!(""));
    }
}
