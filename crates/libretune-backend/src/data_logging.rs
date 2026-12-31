//! Data logging.

use crate::{Backend, BackendResult};
use libretune_core::datalog::DataLogger;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Serialize)]
pub struct LoggingStatus {
    pub is_recording: bool,
    pub entry_count: usize,
    pub duration_ms: u64,
    pub channels: Vec<String>,
    /// Path of the file the log is streamed to (or the last finished file).
    pub stream_path: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LogEntryData {
    pub timestamp_ms: u64,
    pub values: HashMap<String, f64>,
}

#[derive(Debug, Serialize)]
pub struct LoadedLogSample {
    /// Timestamp in milliseconds, matching `parseLogFile` / DataLogView.
    pub x: f64,
    pub values: HashMap<String, f64>,
}

#[derive(Debug, Serialize)]
pub struct LoadedLogFile {
    pub channels: Vec<String>,
    pub samples: Vec<LoadedLogSample>,
    /// True sample count on disk (may be larger than `samples.len()`).
    pub sample_count: u64,
}

/// Past this much, the Log page says the logs folder is getting big. Logs
/// are never deleted for you: the one worth keeping is often an old one.
pub const LOG_FOLDER_WARN_BYTES: u64 = 2_000_000_000;

/// One log in the project's `datalogs/` folder.
#[derive(Debug, Clone, PartialEq)]
pub struct LogFile {
    pub path: PathBuf,
    pub name: String,
    pub modified: std::time::SystemTime,
    pub size_bytes: u64,
    /// An `.ltlog`'s length (from its footer, or its samples when it was
    /// cut short); `None` for other formats and the log being recorded.
    pub length: Option<std::time::Duration>,
    pub recording: bool,
}

/// A log opened for viewing: its channels, and whether it is the one being
/// recorded (it grows; follow it with [`Backend::live_columns`]).
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedLog {
    pub path: PathBuf,
    pub channels: Vec<libretune_core::datalog::view::LogChannel>,
    pub recording: bool,
}

/// The samples a recording added since a viewer last asked.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveColumns {
    /// The new samples (maybe none yet).
    More(libretune_core::datalog::view::LogColumns),
    /// The viewer fell behind the live tail: read the file again.
    Behind,
    /// This log isn't being recorded any more: read it once more, whole.
    Finished,
}

/// A channel the timeline shows, found in a log by its role.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownChannel {
    /// What it is called on screen: "RPM", "AFR target".
    pub label: String,
    /// Its name in the log.
    pub name: String,
    /// Its unit: the log's, or for an alias the unit of the channel it
    /// stands for.
    pub unit: String,
}

/// The timeline's default lanes (engine speed and load, mixture, spark,
/// throttle and fuel) and the extra values read out at the cursor. Each
/// role takes the first channel the log has: its canonical name, then the
/// ECU names it stands for. Lanes with nothing found are left out.
pub fn default_timeline(
    channels: &[libretune_core::datalog::view::LogChannel],
) -> (Vec<Vec<ShownChannel>>, Vec<ShownChannel>) {
    let find = |role: &str, label: &str| -> Option<ShownChannel> {
        let candidates = crate::realtime_stream::channel_candidates(role);
        let found = std::iter::once(role)
            .chain(candidates.iter().copied())
            .find_map(|n| channels.iter().find(|c| c.name == n))?;
        let unit = if found.unit.is_empty() {
            candidates
                .iter()
                .find_map(|n| channels.iter().find(|c| c.name == *n && !c.unit.is_empty()))
                .map(|c| c.unit.clone())
                .unwrap_or_default()
        } else {
            found.unit.clone()
        };
        Some(ShownChannel {
            label: label.to_string(),
            name: found.name.clone(),
            unit,
        })
    };
    let lane = |roles: &[(&str, &str)]| -> Vec<ShownChannel> {
        let mut lane: Vec<ShownChannel> = Vec::new();
        for (role, label) in roles {
            if let Some(c) = find(role, label) {
                if !lane.iter().any(|l| l.name == c.name) {
                    lane.push(c);
                }
            }
            if lane.len() == 2 {
                break;
            }
        }
        lane
    };
    let lanes: Vec<Vec<ShownChannel>> = [
        lane(&[("rpm", "RPM"), ("map", "MAP")]),
        lane(&[
            ("afr", "AFR"),
            ("lambda", "Lambda"),
            ("afrTarget", "AFR target"),
        ]),
        lane(&[("advance", "Advance")]),
        lane(&[("tps", "TPS"), ("pulseWidth", "Pulse width")]),
    ]
    .into_iter()
    .filter(|l| !l.is_empty())
    .collect();
    let extra = [
        ("coolant", "Coolant"),
        ("iat", "Intake air"),
        ("ve", "VE"),
        ("dutyCycle", "Injector duty"),
        ("battery", "Battery"),
    ]
    .iter()
    .filter_map(|(role, label)| find(role, label))
    .collect();
    (lanes, extra)
}

/// A finished log's timeline without the channels that never moved off
/// zero (a wideband not wired up, a value the ECU doesn't fill in): they'd
/// spend a lane on a flat line. Lanes left with nothing go too. Not for a
/// recording: before the engine starts, everything reads zero.
pub fn without_dead_channels(
    lanes: Vec<Vec<ShownChannel>>,
    extra: Vec<ShownChannel>,
    data: &libretune_core::datalog::view::LogColumns,
) -> (Vec<Vec<ShownChannel>>, Vec<ShownChannel>) {
    let alive = |c: &ShownChannel| {
        data.column(&c.name)
            .is_some_and(|v| v.iter().any(|x| !x.is_nan() && *x != 0.0))
    };
    let lanes = lanes
        .into_iter()
        .map(|l| l.into_iter().filter(alive).collect::<Vec<_>>())
        .filter(|l| !l.is_empty())
        .collect();
    (lanes, extra.into_iter().filter(alive).collect())
}

/// A channel a recording can hold (Settings › Data logging).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoggedChannel {
    pub name: String,
    /// The definition's label for it (the name when it has none).
    pub label: String,
    pub unit: String,
    pub on: bool,
}

/// The channels a definition logs, with their labels: the ones its
/// `[Datalog]` declares, in its order (other log tools key off those names
/// and that order), or every output channel by name when it declares none.
fn declared_channels(def: &libretune_core::ini::EcuDefinition) -> Vec<(String, String)> {
    if def.datalog_entries.is_empty() {
        let mut all: Vec<(String, String)> = def
            .output_channels
            .keys()
            .map(|k| (k.clone(), k.clone()))
            .collect();
        all.sort();
        all
    } else {
        def.datalog_entries
            .iter()
            .filter(|e| e.enabled)
            .map(|e| {
                let label = if e.label.trim().is_empty() {
                    e.channel.clone()
                } else {
                    e.label.clone()
                };
                (e.channel.clone(), label)
            })
            .collect()
    }
}

/// `all` less the channels turned `off`, in order. Turning every one off
/// would make an empty log, so then all are kept.
pub fn kept_channels(all: Vec<String>, off: &[String]) -> Vec<String> {
    let kept: Vec<String> = all.iter().filter(|c| !off.contains(c)).cloned().collect();
    if kept.is_empty() {
        all
    } else {
        kept
    }
}

/// Where a log's CSV copy goes: `csv/` beside it, so the logs folder lists
/// each recording once.
pub fn csv_copy_path(log: &std::path::Path) -> PathBuf {
    let stem = log.file_stem().unwrap_or_default();
    log.parent()
        .unwrap_or(std::path::Path::new("."))
        .join("csv")
        .join(stem)
        .with_extension("csv")
}

/// Write `log`'s CSV copy (see [`csv_copy_path`]).
pub fn write_csv_copy(log: &std::path::Path) -> std::io::Result<PathBuf> {
    let csv = csv_copy_path(log);
    if let Some(dir) = csv.parent() {
        std::fs::create_dir_all(dir)?;
    }
    libretune_core::datalog::format::copy_as_csv(log, &csv)?;
    Ok(csv)
}

/// Where `log` goes renamed `name`: beside it, keeping its extension (one
/// typed is dropped). Refused: a blank name, one with characters a file
/// name can't hold anywhere, and one taken by another log.
pub fn renamed_log_path(log: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    let ext = log
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut name = name.trim();
    if !ext.is_empty() {
        let dotted = format!(".{ext}");
        if name.len() > dotted.len() && name.to_lowercase().ends_with(&dotted.to_lowercase()) {
            name = name[..name.len() - dotted.len()].trim_end();
        }
    }
    if name.is_empty() {
        return Err("Give the log a name.".into());
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err("A log's name can't start or end with a dot.".into());
    }
    if let Some(bad) = name.chars().find(|c| {
        matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
    }) {
        return Err(format!("A log's name can't have {bad:?} in it."));
    }
    if name.chars().count() > 120 {
        return Err("That name is too long.".into());
    }
    let file = if ext.is_empty() {
        name.to_string()
    } else {
        format!("{name}.{ext}")
    };
    let to = log.with_file_name(file);
    // The same name, or only its case changed: the same file to the OS.
    let same =
        to == log || to.to_string_lossy().to_lowercase() == log.to_string_lossy().to_lowercase();
    if !same && to.exists() {
        return Err(format!("There is a log named {name} already."));
    }
    Ok(to)
}

/// Whether a log may be deleted from the Log page: one in the logs folder,
/// in a format the page lists, and not the one being recorded.
pub fn may_delete_log(
    path: &std::path::Path,
    folder: &std::path::Path,
    recording: Option<&std::path::Path>,
) -> Result<(), String> {
    if recording == Some(path) {
        return Err("This log is being recorded. Stop logging first.".into());
    }
    if path.parent() != Some(folder)
        || libretune_core::datalog::LogFormat::from_extension(path).is_none()
    {
        return Err(format!(
            "Only logs in {} are deleted from here.",
            folder.display()
        ));
    }
    Ok(())
}

/// The readable logs in `dir`, newest first.
pub fn log_files(dir: &std::path::Path, recording: Option<&std::path::Path>) -> Vec<LogFile> {
    use libretune_core::datalog::LogFormat;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<LogFile> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let format = LogFormat::from_extension(&path)?;
            let meta = e.metadata().ok()?;
            let is_recording = recording == Some(path.as_path());
            let length = (format == LogFormat::Ltlog && !is_recording)
                .then(|| libretune_core::datalog::ltlog::ltlog_length(&path))
                .flatten();
            Some(LogFile {
                name: path.file_name()?.to_string_lossy().to_string(),
                modified: meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                size_bytes: meta.len(),
                length,
                recording: is_recording,
                path,
            })
        })
        .collect();
    files.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    files
}

// --- AI assistant read-tool support ---------------------------------------
//
// Helpers for the agent's `query_datalog` tool: list the project's saved
// logs and load one (or the in-memory session) as channels + entries. Only
// the agent executor calls them; the UI has no command for them.

/// One saved datalog file, as listed for the assistant.
#[derive(Debug, Serialize)]
pub struct DatalogListing {
    pub name: String,
    pub size_bytes: u64,
    pub modified: String,
}

/// The data the `query_datalog` tool works over.
///
/// `.ltlog` is referenced by path and streamed; only a tiny in-memory tail is
/// kept when there is no file yet.
pub struct DatalogData {
    pub channels: Vec<String>,
    pub source: String,
    pub path: Option<PathBuf>,
    pub tail: Vec<libretune_core::datalog::LogEntry>,
}

impl DatalogData {
    /// Walk samples without requiring the whole log in RAM.
    pub fn for_each<F>(&self, mut f: F) -> Result<(), String>
    where
        F: FnMut(&libretune_core::datalog::LogEntry),
    {
        if let Some(path) = &self.path {
            libretune_core::datalog::format::visit_log(path, |e| {
                f(e);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        } else {
            for e in &self.tail {
                f(e);
            }
        }
        Ok(())
    }
}

impl Backend {
    pub async fn start_logging(&self, sample_rate: Option<f64>) -> BackendResult<()> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // Prefer the channel list the INI declares in [Datalog]: it names the
        // fields this ECU expects logged, in the order it expects them. The
        // fallback is every output channel, which came out of a HashMap - so the
        // column order differed between runs of the same binary, and the columns
        // themselves were raw channel names rather than the declared labels. Other
        // log tools key off those names and that order; the INI says so itself
        // ("programs like MSLVV and MSTweak key off specific column names").
        let declared = declared_channels(def);
        // Less the ones turned off in Settings › Data logging.
        let off = self
            .load_settings()
            .log_channels_off
            .remove(&def.signature)
            .unwrap_or_default();
        let mut channels = kept_channels(declared.into_iter().map(|(n, _)| n).collect(), &off);

        // Also log the canonical alias names (RPM, MAP, TPS, …) that the realtime
        // stream adds via apply_channel_aliases, so recorded logs
        // use the same channel names as the dashboards and graph pages.
        let mut probe: HashMap<String, f64> = channels.iter().map(|c| (c.clone(), 0.0)).collect();
        crate::realtime_stream::apply_channel_aliases(&mut probe);
        for name in probe.keys() {
            if !channels.iter().any(|c| c == name) {
                channels.push(name.clone());
            }
        }

        // Stream to the project's datalogs/ folder, or app-data/datalogs when no
        // project is open. Recording without a file is not allowed — RAM is not
        // the log.
        let stream_dir = self.log_folder().await;

        let mut logger = self.data_logger.lock().await;

        // Every start begins a new file and a new count. The logger itself is
        // kept, with its sample rate, unless the channel set changed (e.g. a
        // different INI was loaded).
        let mut existing: Vec<&String> = logger.channels().iter().collect();
        let mut incoming: Vec<&String> = channels.iter().collect();
        existing.sort();
        incoming.sort();
        if existing != incoming {
            *logger = DataLogger::new(channels);
        }

        let units: Vec<String> = logger
            .channels()
            .iter()
            .map(|c| {
                def.output_channels
                    .get(c)
                    .map(|o| o.units.clone())
                    .unwrap_or_default()
            })
            .collect();
        let ini_types: Vec<String> = logger
            .channels()
            .iter()
            .map(|c| {
                def.datalog_entries
                    .iter()
                    .find(|e| e.channel == *c)
                    .map(|e| e.data_type.clone())
                    .unwrap_or_default()
            })
            .collect();
        logger.set_capture_meta(
            if def.signature.is_empty() {
                None
            } else {
                Some(def.signature.clone())
            },
            units,
            ini_types,
        );

        if let Some(rate) = sample_rate {
            logger.set_sample_rate(rate);
        }

        let name = chrono::Local::now().format("%Y-%m-%d_%H.%M.%S").to_string();
        let path = stream_dir.join(format!("{name}.ltlog"));
        logger
            .start_streaming(&path)
            .map_err(|e| format!("Could not create log file {}: {e}", path.display()))?;
        logger.start();
        tracing::info!("streaming datalog to {}", path.display());

        // Reset the dropped-sample counter for this session and mark recording
        // active so the stream tick counts (rather than silently swallows) any
        // sample it can't hand to the logger while the lock is busy (D10).
        crate::state::LOGGER_SAMPLES_DROPPED.store(0, std::sync::atomic::Ordering::Relaxed);
        crate::state::LOGGER_RECORDING.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(logger);
        self.host.emit(crate::events::Event::LoggingChanged(true));

        Ok(())
    }

    pub async fn stop_logging(&self) -> BackendResult<()> {
        let mut logger = self.data_logger.lock().await;
        let was = logger.is_recording();
        logger.stop();
        let finished = logger.log_path().map(|p| p.to_path_buf());
        crate::state::LOGGER_RECORDING.store(false, std::sync::atomic::Ordering::Relaxed);
        drop(logger);
        if was {
            self.host.emit(crate::events::Event::LoggingChanged(false));
            if let Some(log) = finished.filter(|_| self.load_settings().log_csv_copy) {
                let copied = tokio::task::spawn_blocking(move || write_csv_copy(&log)).await;
                match copied {
                    Ok(Ok(csv)) => tracing::info!("csv copy at {}", csv.display()),
                    Ok(Err(e)) => tracing::warn!("csv copy of the log: {e}"),
                    Err(e) => tracing::warn!("csv copy of the log: {e}"),
                }
            }
        }
        Ok(())
    }

    /// Put a marker in the recording now: `text`, or "Marker N" when it's
    /// blank. Refused with nothing being recorded.
    pub async fn add_log_marker(
        &self,
        text: String,
    ) -> BackendResult<libretune_core::datalog::ltlog::LogMarker> {
        let mut logger = self.data_logger.lock().await;
        match logger.add_marker(&text) {
            Ok(Some(marker)) => Ok(marker),
            Ok(None) => Err("Start logging to add a marker.".to_string().into()),
            Err(e) => Err(format!("Couldn't write the marker: {e}").into()),
        }
    }

    /// The markers in the log at `path` (`.ltlog`; other formats have
    /// none yet).
    pub async fn log_markers(
        &self,
        path: PathBuf,
    ) -> BackendResult<Vec<libretune_core::datalog::ltlog::LogMarker>> {
        if libretune_core::datalog::LogFormat::from_extension(&path)
            != Some(libretune_core::datalog::LogFormat::Ltlog)
        {
            return Ok(Vec::new());
        }
        let read = tokio::task::spawn_blocking(move || {
            libretune_core::datalog::ltlog::read_ltlog_markers(&path)
        })
        .await
        .map_err(|e| e.to_string())?;
        Ok(read.map_err(|e| format!("Couldn't read the markers: {e}"))?)
    }

    /// Rename a log of the logs folder (and its CSV copy, if it has one).
    /// Not the one being recorded. Returns where it is now.
    pub async fn rename_log(&self, path: PathBuf, name: String) -> BackendResult<PathBuf> {
        let folder = self.log_folder().await;
        let recording = self.recording_path().await;
        may_delete_log(&path, &folder, recording.as_deref()).map_err(|e| {
            e.replace("deleted", "renamed")
                .replace("Stop logging first.", "Stop logging to rename it.")
        })?;
        let to = renamed_log_path(&path, &name)?;
        if to == path {
            return Ok(to);
        }
        std::fs::rename(&path, &to).map_err(|e| format!("Couldn't rename the log: {e}"))?;
        let csv = csv_copy_path(&path);
        if csv.is_file() {
            if let Err(e) = std::fs::rename(&csv, csv_copy_path(&to)) {
                tracing::warn!("renaming the log's csv copy: {e}");
            }
        }
        Ok(to)
    }

    /// The channels a recording can hold, each with whether it's on
    /// (Settings › Data logging). Empty with no definition loaded.
    pub async fn log_channels(&self) -> Vec<LoggedChannel> {
        let def_guard = self.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return Vec::new();
        };
        let off = self
            .load_settings()
            .log_channels_off
            .remove(&def.signature)
            .unwrap_or_default();
        declared_channels(def)
            .into_iter()
            .map(|(name, label)| LoggedChannel {
                on: !off.contains(&name),
                unit: def
                    .output_channels
                    .get(&name)
                    .map(|o| o.units.clone())
                    .unwrap_or_default(),
                label,
                name,
            })
            .collect()
    }

    /// Leave these channels out of the loaded definition's recordings
    /// (all others are kept). Applies from the next recording.
    pub async fn set_log_channels_off(&self, off: Vec<String>) -> BackendResult<()> {
        let signature = {
            let def_guard = self.definition.lock().await;
            def_guard
                .as_ref()
                .ok_or("Definition not loaded")?
                .signature
                .clone()
        };
        self.with_settings(|s| {
            if off.is_empty() {
                s.log_channels_off.remove(&signature);
            } else {
                s.log_channels_off.insert(signature, off);
            }
        });
        Ok(())
    }

    /// Start a recording at the sample rate in the settings (the Log page's
    /// Start, and the recording modes). Does nothing if one is running.
    pub async fn start_recording(&self) -> BackendResult<()> {
        if self.data_logger.lock().await.is_recording() {
            return Ok(());
        }
        let rate = self.load_settings().log_sample_rate_hz;
        self.start_logging(Some(rate)).await
    }

    /// The engine was keyed on or off: in the "when the engine runs" mode,
    /// that starts or stops the recording.
    pub async fn record_on_key_state(&self, state: crate::state::RpmState) {
        if self.load_settings().record_mode != crate::settings::RecordMode::Engine {
            return;
        }
        let done = match state {
            crate::state::RpmState::On => self.start_recording().await,
            crate::state::RpmState::Off => self.stop_logging().await,
        };
        if let Err(e) = done {
            tracing::warn!("automatic recording ({state:?}): {e}");
        }
    }

    /// The realtime stream started: in the "whole time I'm connected" mode,
    /// that starts a recording.
    pub async fn record_on_stream_start(&self) {
        if self.load_settings().record_mode != crate::settings::RecordMode::Connected {
            return;
        }
        if let Err(e) = self.start_recording().await {
            tracing::warn!("automatic recording (connected): {e}");
        }
    }

    /// The ECU went away: a recording the mode started ends with it (one
    /// started with Start keeps going until Stop).
    pub async fn record_on_disconnect(&self) {
        if self.load_settings().record_mode == crate::settings::RecordMode::Button {
            return;
        }
        let _ = self.stop_logging().await;
    }

    /// Where recordings go: the project's `datalogs/` folder, or app
    /// data's when no project is open (the demo).
    pub async fn log_folder(&self) -> PathBuf {
        let proj = self.current_project.lock().await;
        proj.as_ref()
            .map(|p| p.path.join("datalogs"))
            .unwrap_or_else(|| self.app_data_dir().join("datalogs"))
    }

    /// The logs in [`Self::log_folder`], newest first, with their length
    /// when the file says it. The one being recorded is marked.
    pub async fn recent_logs(&self) -> Vec<LogFile> {
        let dir = self.log_folder().await;
        let recording = {
            let logger = self.data_logger.lock().await;
            logger
                .is_recording()
                .then(|| logger.log_path().map(|p| p.to_path_buf()))
                .flatten()
        };
        log_files(&dir, recording.as_deref())
    }

    /// The log being recorded, if any.
    async fn recording_path(&self) -> Option<PathBuf> {
        let logger = self.data_logger.lock().await;
        logger
            .is_recording()
            .then(|| logger.log_path().map(|p| p.to_path_buf()))
            .flatten()
    }

    /// Opens a log for viewing: its channels (with units an `.ltlog` keeps).
    pub async fn open_log(&self, path: PathBuf) -> BackendResult<OpenedLog> {
        let recording = self.recording_path().await.as_deref() == Some(path.as_path());
        if recording {
            // The header is written when recording starts; flush so the
            // file has it whatever the writer buffered.
            let _ = self.data_logger.lock().await.flush_stream();
        }
        let channels = libretune_core::datalog::view::read_log_channels(&path)
            .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        Ok(OpenedLog {
            path,
            channels,
            recording,
        })
    }

    /// The named channels of a log, read from the file. For the log being
    /// recorded, everything recorded so far: its length is where
    /// [`Self::live_columns`] goes on from.
    pub async fn log_columns(
        &self,
        path: PathBuf,
        names: Vec<String>,
    ) -> BackendResult<libretune_core::datalog::view::LogColumns> {
        if self.recording_path().await.as_deref() == Some(path.as_path()) {
            let _ = self.data_logger.lock().await.flush_stream();
        }
        let read = tokio::task::spawn_blocking(move || {
            libretune_core::datalog::view::read_log_columns(&path, &names)
                .map_err(|e| format!("Couldn't read {}: {e}", path.display()))
        })
        .await
        .map_err(|e| e.to_string())?;
        Ok(read?)
    }

    /// The samples recorded into `path` from session index `since` on.
    pub async fn live_columns(
        &self,
        path: PathBuf,
        since: usize,
        names: Vec<String>,
    ) -> LiveColumns {
        let logger = self.data_logger.lock().await;
        if !logger.is_recording() || logger.log_path() != Some(path.as_path()) {
            return LiveColumns::Finished;
        }
        if since < logger.tail_start() {
            return LiveColumns::Behind;
        }
        let picked: Vec<(String, usize)> = names
            .into_iter()
            .filter_map(|n| {
                let i = logger.channels().iter().position(|c| *c == n)?;
                Some((n, i))
            })
            .collect();
        let mut out = libretune_core::datalog::view::LogColumns {
            time_s: Vec::new(),
            columns: picked
                .iter()
                .map(|(n, _)| (n.clone(), Vec::new()))
                .collect(),
        };
        for entry in logger.live_window(since, usize::MAX) {
            out.time_s.push(entry.timestamp.as_secs_f64());
            for ((_, col), (_, i)) in out.columns.iter_mut().zip(&picked) {
                col.push(entry.values.get(*i).copied().unwrap_or(f64::NAN) as f32);
            }
        }
        LiveColumns::More(out)
    }

    /// Deletes a log in the logs folder, for good (see [`may_delete_log`]).
    pub async fn delete_log(&self, path: PathBuf) -> BackendResult<()> {
        let folder = self.log_folder().await;
        let recording = self.recording_path().await;
        may_delete_log(&path, &folder, recording.as_deref())?;
        std::fs::remove_file(&path)
            .map_err(|e| format!("Couldn't delete {}: {e}", path.display()))?;
        Ok(())
    }

    pub async fn get_logging_status(&self) -> BackendResult<LoggingStatus> {
        let logger = self.data_logger.lock().await;
        Ok(LoggingStatus {
            is_recording: logger.is_recording(),
            entry_count: logger.entry_count(),
            duration_ms: logger.duration().as_millis() as u64,
            channels: logger.channels().to_vec(),
            stream_path: logger.log_path().map(|p| p.display().to_string()),
        })
    }

    pub async fn get_log_entries(
        &self,
        start_index: Option<usize>,
        count: Option<usize>,
        channels: Option<Vec<String>>,
    ) -> BackendResult<Vec<LogEntryData>> {
        let logger = self.data_logger.lock().await;
        let all_channels = logger.channels();

        // Only serialize the requested channels: an INI defines 1000+ output
        // channels and shipping all of them per entry over IPC at high sample
        // rates (100 Hz) is several MB per poll — enough to OOM the webview.
        let selected: Vec<(usize, &String)> = match &channels {
            Some(filter) => {
                let wanted: std::collections::HashSet<&str> =
                    filter.iter().map(|s| s.as_str()).collect();
                all_channels
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| wanted.contains(name.as_str()))
                    .collect()
            }
            None => all_channels.iter().enumerate().collect(),
        };

        let start = start_index.unwrap_or(0);
        let max_count = count.unwrap_or(1000);

        let entries: Vec<LogEntryData> = logger
            .live_window(start, max_count)
            .map(|entry| {
                let mut values = HashMap::with_capacity(selected.len());
                for (i, channel) in &selected {
                    if let Some(&val) = entry.values.get(*i) {
                        values.insert((*channel).clone(), val);
                    }
                }
                LogEntryData {
                    timestamp_ms: entry.timestamp.as_millis() as u64,
                    values,
                }
            })
            .collect();

        Ok(entries)
    }

    pub async fn clear_log(&self) -> BackendResult<()> {
        let mut logger = self.data_logger.lock().await;
        logger.clear();
        Ok(())
    }

    pub async fn save_log(&self, path: String) -> BackendResult<()> {
        let src = {
            let mut logger = self.data_logger.lock().await;
            logger
                .flush_stream()
                .map_err(|e| format!("Failed to flush log: {e}"))?;
            logger
                .log_path()
                .map(|p| p.to_path_buf())
                .ok_or_else(|| "No log file to save".to_string())?
        };
        if src.as_os_str() == std::path::Path::new(&path).as_os_str() {
            return Ok(());
        }
        std::fs::copy(&src, &path).map_err(|e| format!("Failed to save log: {e}"))?;
        Ok(())
    }

    /// Create a new CSV next to a user-selected destination. Never replace a
    /// file or expose a partial log if the last OSC record is incomplete.
    pub async fn import_stag_osc(
        &self,
        source: PathBuf,
        destination: PathBuf,
        interval_ms: u32,
    ) -> BackendResult<()> {
        use crate::file_io::resolve_user_path;
        use std::io::{BufReader, BufWriter};

        let source = resolve_user_path(source.to_str().ok_or("Invalid OSC path")?)?;
        let destination = resolve_user_path(destination.to_str().ok_or("Invalid CSV path")?)?;
        if !destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            return Err("Choose a new file with the .csv extension".into());
        }
        let parent = destination.parent().ok_or("Choose a folder for the CSV")?;
        let file = std::fs::File::open(&source).map_err(|e| format!("Open OSC: {e}"))?;
        let mut out =
            tempfile::NamedTempFile::new_in(parent).map_err(|e| format!("Create CSV: {e}"))?;
        libretune_core::datalog::stag_osc::convert_to_csv(
            BufReader::new(file),
            BufWriter::new(out.as_file_mut()),
            interval_ms,
        )
        .map_err(|e| format!("Import OSC: {e}"))?;
        out.persist_noclobber(destination)
            .map_err(|e| format!("Choose a new CSV file: {}", e.error))?;
        Ok(())
    }

    /// Load a `.ltlog` / `.mlg` / `.csv` from an arbitrary path for the UI.
    ///
    /// `.ltlog` is downsampled so a long session cannot fill RAM or the webview.
    pub async fn load_log_file(&self, path: String) -> BackendResult<LoadedLogFile> {
        let path_ref = std::path::Path::new(&path);
        let (channels, entries, sample_count) =
            if libretune_core::datalog::LogFormat::from_extension(path_ref)
                == Some(libretune_core::datalog::LogFormat::Ltlog)
            {
                let (schema, entries, n) = libretune_core::datalog::ltlog::downsample_ltlog(
                    &path,
                    libretune_core::datalog::ltlog::UI_SAMPLE_CAP,
                )
                .map_err(|e| format!("Failed to read log: {e}"))?;
                (schema.channel_names(), entries, n)
            } else {
                let (channels, entries) = libretune_core::datalog::format::read_log(&path)
                    .map_err(|e| format!("Failed to read log: {e}"))?;
                let n = entries.len() as u64;
                (channels, entries, n)
            };
        let samples = entries
            .into_iter()
            .map(|entry| {
                let mut values = HashMap::with_capacity(channels.len());
                for (i, channel) in channels.iter().enumerate() {
                    if let Some(&val) = entry.values.get(i) {
                        values.insert(channel.clone(), val);
                    }
                }
                LoadedLogSample {
                    x: entry.timestamp.as_secs_f64() * 1000.0,
                    values,
                }
            })
            .collect();
        Ok(LoadedLogFile {
            channels,
            samples,
            sample_count,
        })
    }

    // --- AI assistant read-tool support ---

    /// List the readable logs in the project's `datalogs/` folder, newest first.
    /// Returns an empty list when no project is open or the folder doesn't
    /// exist yet.
    pub async fn list_datalog_files(&self) -> Vec<DatalogListing> {
        let dir = {
            let proj = self.current_project.lock().await;
            match proj.as_ref() {
                Some(p) => p.path.join("datalogs"),
                None => return Vec::new(),
            }
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut listings: Vec<(std::time::SystemTime, DatalogListing)> = entries
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                // Only formats the loader can read back are worth listing.
                libretune_core::datalog::LogFormat::from_extension(&path)?;
                let meta = e.metadata().ok()?;
                let modified = meta
                    .modified()
                    .ok()
                    .map(|t| {
                        let dt: chrono::DateTime<chrono::Utc> = t.into();
                        dt.to_rfc3339()
                    })
                    .unwrap_or_default();
                Some((
                    meta.modified().ok().unwrap_or(std::time::UNIX_EPOCH),
                    DatalogListing {
                        name: path.file_name()?.to_string_lossy().to_string(),
                        size_bytes: meta.len(),
                        modified,
                    },
                ))
            })
            .collect();
        listings.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        listings.into_iter().map(|(_, l)| l).collect()
    }

    /// Load a saved log by file name from the project's `datalogs/` folder.
    /// Rejects names that contain path separators — the tool only ever names
    /// files inside that folder.
    pub async fn load_datalog_file(&self, name: &str) -> Result<DatalogData, String> {
        if name.contains('/') || name.contains('\\') || name.contains("..") {
            return Err(format!("invalid log name '{name}'"));
        }
        let dir = {
            let proj = self.current_project.lock().await;
            proj.as_ref()
                .map(|p| p.path.join("datalogs"))
                .ok_or_else(|| "No project loaded".to_string())?
        };
        let path = dir.join(name);
        if libretune_core::datalog::LogFormat::from_extension(&path)
            == Some(libretune_core::datalog::LogFormat::Ltlog)
        {
            let schema = libretune_core::datalog::ltlog::read_ltlog_schema(&path)
                .map_err(|e| format!("could not read log '{name}': {e}"))?;
            return Ok(DatalogData {
                channels: schema.channel_names(),
                source: name.to_string(),
                path: Some(path),
                tail: Vec::new(),
            });
        }
        let (channels, entries) = libretune_core::datalog::format::read_log(&path)
            .map_err(|e| format!("could not read log '{name}': {e}"))?;
        Ok(DatalogData {
            channels,
            source: name.to_string(),
            path: None,
            tail: entries,
        })
    }

    /// Snapshot the current logging session without loading the file into RAM.
    pub async fn current_session_datalog(&self) -> DatalogData {
        let mut logger = self.data_logger.lock().await;
        let _ = logger.flush_stream();
        let channels = logger.channels().to_vec();
        if let Some(path) = logger.log_path().map(|p| p.to_path_buf()) {
            return DatalogData {
                channels,
                source: "current session".to_string(),
                path: Some(path),
                tail: Vec::new(),
            };
        }
        DatalogData {
            channels,
            source: "current session".to_string(),
            path: None,
            tail: logger.entries().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn stag_osc_import_opens_in_the_log_viewer_and_never_overwrites_files() {
        let backend = crate::Backend::for_test();
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("3D Power.osc");
        let csv = dir.path().join("converted.csv");
        let mut bytes = vec![0_u8; 527 + 2 * 185];
        bytes[..11].copy_from_slice(b"\x09StagOscV2\0");
        bytes[11] = 14;
        bytes[528..530].copy_from_slice(&850_u16.to_le_bytes());
        std::fs::write(&source, &bytes).unwrap();
        let import = || backend.import_stag_osc(source.clone(), csv.clone(), 80);
        import().await.unwrap();
        let log = backend
            .load_log_file(csv.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(log.sample_count, 2);
        assert_eq!(log.samples[0].values["stag_rpm"], 850.);
        assert_eq!(log.samples[1].x, 80.);
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        std::fs::write(&csv, b"keep").unwrap();
        assert!(import().await.is_err());
        assert_eq!(std::fs::read(&csv).unwrap(), b"keep");
        std::fs::remove_file(&csv).unwrap();
        bytes.pop();
        std::fs::write(&source, bytes).unwrap();
        assert!(import().await.is_err());
        assert!(!csv.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    use crate::realtime_stream::feed_data_logger;
    use crate::state::LOGGER_RECORDING;
    use crate::test_fixtures::{session_with_project, stream_session, AUTOTUNE_INI, INI_SYMBOLS};
    use crate::Backend;
    use std::collections::HashMap;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    /// Record one sample per `(rpm, map, afr)`, spaced past the 200 Hz cap.
    async fn record(session: &Backend, samples: &[(f64, f64, f64)]) {
        for (rpm, map, afr) in samples {
            let data: HashMap<String, f64> = [("rpm", *rpm), ("map", *map), ("afr", *afr)]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            feed_data_logger(session, &data).await;
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
    }

    fn logging_events(host: &crate::testing::RecordingHost) -> Vec<bool> {
        host.events()
            .into_iter()
            .filter_map(|e| match e {
                crate::events::Event::LoggingChanged(on) => Some(on),
                _ => None,
            })
            .collect()
    }

    async fn recording(session: &Backend) -> bool {
        session.get_logging_status().await.unwrap().is_recording
    }

    #[tokio::test]
    async fn the_recording_mode_decides_what_starts_and_stops_a_recording() {
        use crate::state::RpmState;
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(AUTOTUNE_INI).await;

        // With Start and Stop (the default), the engine and the ECU leave a
        // recording alone.
        session.record_on_key_state(RpmState::On).await;
        session.record_on_stream_start().await;
        assert!(!recording(&session).await);
        session.start_recording().await.unwrap();
        session.record_on_disconnect().await;
        assert!(
            recording(&session).await,
            "Start is the user's: only Stop ends it"
        );
        session.stop_logging().await.unwrap();

        // When the engine runs.
        session
            .update_setting("record_mode".into(), "engine".into())
            .await
            .unwrap();
        session.record_on_stream_start().await;
        assert!(!recording(&session).await);
        session.record_on_key_state(RpmState::On).await;
        assert!(recording(&session).await);
        session.record_on_key_state(RpmState::Off).await;
        assert!(!recording(&session).await);

        // The whole time an ECU is connected.
        session
            .update_setting("record_mode".into(), "connected".into())
            .await
            .unwrap();
        session.record_on_stream_start().await;
        assert!(recording(&session).await);
        session.record_on_key_state(RpmState::Off).await;
        assert!(
            recording(&session).await,
            "the engine stopping doesn't end it"
        );
        session.record_on_disconnect().await;
        assert!(!recording(&session).await);

        assert_eq!(
            logging_events(&host),
            [true, false, true, false, true, false]
        );
    }

    #[tokio::test]
    async fn recent_logs_are_newest_first_with_their_length() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AUTOTUNE_INI).await;
        assert!(session.recent_logs().await.is_empty());

        session.start_logging(Some(200.0)).await.unwrap();
        record(&session, &DRIVE).await;
        let during = session.recent_logs().await;
        assert_eq!(during.len(), 1);
        assert!(during[0].recording);
        assert_eq!(during[0].length, None, "no footer while it's written");
        session.stop_logging().await.unwrap();

        // A log from another tool, newer, and a file that is not a log.
        let datalogs = during[0].path.parent().unwrap().to_path_buf();
        std::fs::write(datalogs.join("other.csv"), "Time,RPM\n0,900\n").unwrap();
        std::fs::write(datalogs.join("notes.txt"), "not a log").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(datalogs.join("other.csv"))
            .unwrap()
            .set_modified(later)
            .unwrap();

        let logs = session.recent_logs().await;
        let names: Vec<&str> = logs.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(names[0], "other.csv");
        assert!(names[1].ends_with(".ltlog"));
        assert!(!logs[1].recording);
        let length = logs[1].length.expect("a finished log says its length");
        assert!(
            length > Duration::ZERO && length < Duration::from_secs(5),
            "{length:?}"
        );
        assert_eq!(logs[0].length, None);
    }

    const DRIVE: [(f64, f64, f64); 3] = [
        (900.0, 35.0, 14.7),
        (2500.0, 60.0, 13.8),
        (4000.0, 95.0, 12.9),
    ];

    #[test]
    fn a_log_is_renamed_beside_itself_keeping_its_kind() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("2026-12-18_12.00.00.ltlog");
        std::fs::write(&log, b"x").unwrap();
        std::fs::write(dir.path().join("Taken.ltlog"), b"y").unwrap();
        let to = |n: &str| super::renamed_log_path(&log, n);
        assert_eq!(
            to("  Track day  ").unwrap(),
            dir.path().join("Track day.ltlog")
        );
        assert_eq!(to("Dyno.ltlog").unwrap(), dir.path().join("Dyno.ltlog"));
        assert_eq!(to("Dyno.LTLOG").unwrap(), dir.path().join("Dyno.ltlog"));
        assert_eq!(to("v1.2 base").unwrap(), dir.path().join("v1.2 base.ltlog"));
        assert_eq!(to("2026-12-18_12.00.00").unwrap(), log, "unchanged");
        assert!(to("").is_err());
        assert!(to(".ltlog").is_err());
        assert!(to("a/b").is_err());
        assert!(to("a:b").is_err());
        assert!(to(".hidden").is_err());
        assert!(to("Taken").unwrap_err().contains("already"));
    }

    #[tokio::test]
    async fn markers_go_in_the_recording_and_a_log_renames_with_its_csv() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AUTOTUNE_INI).await;
        assert!(
            session.add_log_marker(String::new()).await.is_err(),
            "not logging"
        );
        session
            .update_setting("log_csv_copy".into(), "true".into())
            .await
            .unwrap();
        session.start_logging(Some(200.0)).await.unwrap();
        let log = std::path::PathBuf::from(
            session
                .get_logging_status()
                .await
                .unwrap()
                .stream_path
                .unwrap(),
        );
        record(&session, &DRIVE[..1]).await;
        let m = session.add_log_marker(String::new()).await.unwrap();
        assert_eq!(m.text, "Marker 1");
        session.add_log_marker("Pull".into()).await.unwrap();
        record(&session, &DRIVE[1..]).await;
        assert!(
            session
                .rename_log(log.clone(), "Dyno".into())
                .await
                .is_err(),
            "not while it records"
        );
        let live = session.log_markers(log.clone()).await.unwrap();
        assert_eq!(live.len(), 2, "readable while it records");
        session.stop_logging().await.unwrap();

        let to = session
            .rename_log(log.clone(), "Dyno".into())
            .await
            .unwrap();
        assert_eq!(to.file_name().unwrap(), "Dyno.ltlog");
        assert!(!log.exists() && to.is_file());
        assert!(
            super::csv_copy_path(&to).is_file(),
            "its csv copy came along"
        );
        let markers = session.log_markers(to).await.unwrap();
        assert_eq!(
            markers.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["Marker 1", "Pull"]
        );
    }

    #[tokio::test]
    async fn channels_turned_off_are_left_out_and_a_csv_copy_is_kept() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AUTOTUNE_INI).await;

        let all = session.log_channels().await;
        assert_eq!(
            all.iter()
                .map(|c| (c.label.as_str(), c.on))
                .collect::<Vec<_>>()[..3],
            [("RPM", true), ("MAP", true), ("AFR", true)]
        );
        session
            .set_log_channels_off(vec!["map".into()])
            .await
            .unwrap();
        let now = session.log_channels().await;
        assert!(!now.iter().find(|c| c.name == "map").unwrap().on);

        session
            .update_setting("log_csv_copy".into(), "true".into())
            .await
            .unwrap();
        session.start_logging(Some(200.0)).await.unwrap();
        let status = session.get_logging_status().await.unwrap();
        assert!(
            !status.channels.iter().any(|c| c == "map"),
            "{:?}",
            status.channels
        );
        assert_eq!(status.channels[..2], ["rpm", "afr"]);
        record(&session, &DRIVE).await;
        session.stop_logging().await.unwrap();

        let log = std::path::PathBuf::from(status.stream_path.unwrap());
        let csv = super::csv_copy_path(&log);
        assert_eq!(csv.parent().unwrap().file_name().unwrap(), "csv");
        let (channels, rows) = libretune_core::datalog::format::read_csv(&csv).unwrap();
        assert_eq!(channels[..2], ["rpm", "afr"]);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            session.recent_logs().await.len(),
            1,
            "the copy isn't listed"
        );

        // Back to every channel.
        session.set_log_channels_off(Vec::new()).await.unwrap();
        assert!(session.log_channels().await.iter().all(|c| c.on));
    }

    #[test]
    fn turning_every_channel_off_keeps_them_all() {
        let all = vec!["rpm".to_string(), "map".to_string()];
        assert_eq!(super::kept_channels(all.clone(), &["map".into()]), ["rpm"]);
        assert_eq!(
            super::kept_channels(all.clone(), &["rpm".into(), "map".into()]),
            all
        );
    }

    #[tokio::test]
    async fn a_recording_streams_the_declared_channels_into_the_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(AUTOTUNE_INI).await;

        session.start_logging(Some(200.0)).await.unwrap();
        assert!(LOGGER_RECORDING.load(Ordering::Relaxed));
        let status = session.get_logging_status().await.unwrap();
        assert!(status.is_recording);
        // The channels the INI's [Datalog] declares, in its order.
        assert_eq!(status.channels[..3], ["rpm", "map", "afr"]);
        let stream = std::path::PathBuf::from(status.stream_path.unwrap());
        assert!(stream.starts_with(dir.path()), "{stream:?}");
        assert_eq!(stream.parent().unwrap().file_name().unwrap(), "datalogs");
        assert_eq!(stream.extension().unwrap(), "ltlog");

        record(&session, &DRIVE).await;
        let entries = session
            .get_log_entries(None, None, Some(vec!["rpm".into()]))
            .await
            .unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries[1].values,
            HashMap::from([("rpm".to_string(), 2500.0)])
        );
        let window = session
            .get_log_entries(Some(2), Some(5), None)
            .await
            .unwrap();
        assert_eq!(window.len(), 1);
        assert_eq!(window[0].values["afr"], 12.9);

        session.stop_logging().await.unwrap();
        assert!(!LOGGER_RECORDING.load(Ordering::Relaxed));
        let status = session.get_logging_status().await.unwrap();
        assert!(!status.is_recording);
        assert_eq!(status.entry_count, 3);

        // Saving copies the streamed file; saving onto itself is a no-op.
        let saved = dir.path().join("saved.ltlog");
        session
            .save_log(saved.to_string_lossy().into_owned())
            .await
            .unwrap();
        session
            .save_log(stream.to_string_lossy().into_owned())
            .await
            .unwrap();
        let loaded = session
            .load_log_file(saved.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(loaded.sample_count, 3);
        assert_eq!(loaded.samples.len(), 3);
        assert_eq!(loaded.channels[..3], ["rpm", "map", "afr"]);
        assert_eq!(loaded.samples[2].values["map"], 95.0);
        assert!(loaded.samples[2].x > loaded.samples[0].x);

        session.clear_log().await.unwrap();
        assert_eq!(session.get_logging_status().await.unwrap().entry_count, 0);
    }

    #[tokio::test]
    async fn the_assistant_reads_saved_logs_and_the_current_session() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(AUTOTUNE_INI).await;
        assert!(
            session.list_datalog_files().await.is_empty(),
            "no folder yet"
        );

        session.start_logging(Some(200.0)).await.unwrap();
        record(&session, &DRIVE).await;

        let current = session.current_session_datalog().await;
        assert_eq!(current.source, "current session");
        assert!(current.path.is_some(), "streamed, so read from the file");
        let mut rpms = Vec::new();
        current.for_each(|e| rpms.push(e.values[0])).unwrap();
        assert_eq!(rpms, [900.0, 2500.0, 4000.0]);
        session.stop_logging().await.unwrap();

        // A CSV beside it, which is read whole rather than streamed.
        let datalogs = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .join("datalogs");
        std::fs::write(datalogs.join("older.csv"), "Time,rpm\n0,800\n0.1,810\n").unwrap();
        std::fs::write(datalogs.join("notes.txt"), "not a log").unwrap();

        let listed = session.list_datalog_files().await;
        let names: Vec<_> = listed.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"older.csv"));
        assert!(listed
            .iter()
            .all(|l| l.size_bytes > 0 && !l.modified.is_empty()));

        let ltlog = names.iter().find(|n| n.ends_with(".ltlog")).unwrap();
        let saved = session.load_datalog_file(ltlog).await.unwrap();
        assert_eq!(saved.channels[..3], ["rpm", "map", "afr"]);
        let mut count = 0;
        saved.for_each(|_| count += 1).unwrap();
        assert_eq!(count, 3);

        let csv = session.load_datalog_file("older.csv").await.unwrap();
        assert!(csv.path.is_none());
        assert_eq!(csv.tail.len(), 2);

        for bad in ["../secrets.csv", "sub/log.csv", "a\\b.csv"] {
            let err = session.load_datalog_file(bad).await.err().unwrap();
            assert_eq!(err, format!("invalid log name '{bad}'"));
        }
        let err = session
            .load_datalog_file("missing.csv")
            .await
            .err()
            .unwrap();
        assert!(err.starts_with("could not read log 'missing.csv'"), "{err}");
    }

    #[tokio::test]
    async fn a_recording_is_read_then_followed_and_then_finished() {
        use super::LiveColumns;
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = stream_session().await;
        session.start_logging(Some(200.0)).await.unwrap();
        record(&session, &DRIVE[..2]).await;
        let path = std::path::PathBuf::from(
            session
                .get_logging_status()
                .await
                .unwrap()
                .stream_path
                .unwrap(),
        );

        let opened = session.open_log(path.clone()).await.unwrap();
        assert!(opened.recording);
        assert!(opened.channels.iter().any(|c| c.name == "rpm"));
        let names = vec!["rpm".to_string(), "map".into(), "nope".into()];
        let read = session
            .log_columns(path.clone(), names.clone())
            .await
            .unwrap();
        assert_eq!(read.column("rpm").unwrap(), [900.0, 2500.0]);
        assert_eq!(read.column("map").unwrap(), [35.0, 60.0]);
        assert!(read.column("nope").is_none());

        // Followed from where the file left off.
        let since = read.time_s.len();
        assert_eq!(
            session
                .live_columns(path.clone(), since, names.clone())
                .await,
            LiveColumns::More(libretune_core::datalog::view::LogColumns {
                time_s: vec![],
                columns: vec![("rpm".into(), vec![]), ("map".into(), vec![])],
            })
        );
        record(&session, &DRIVE[2..]).await;
        let LiveColumns::More(more) = session
            .live_columns(path.clone(), since, names.clone())
            .await
        else {
            panic!("still recording");
        };
        assert_eq!(more.column("map").unwrap(), [95.0]);
        assert!(more.time_s[0] > read.time_s[1]);

        // Deleting refuses the log being recorded.
        assert!(session.delete_log(path.clone()).await.is_err());

        session.stop_logging().await.unwrap();
        assert_eq!(
            session
                .live_columns(path.clone(), since, names.clone())
                .await,
            LiveColumns::Finished
        );
        let whole = session.log_columns(path.clone(), names).await.unwrap();
        assert_eq!(whole.column("rpm").unwrap(), [900.0, 2500.0, 4000.0]);
        assert!(!session.open_log(path.clone()).await.unwrap().recording);

        session.delete_log(path.clone()).await.unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn the_timeline_finds_its_channels_by_role_whatever_the_ecu_calls_them() {
        use libretune_core::datalog::view::LogChannel;
        let ch = |name: &str, unit: &str| LogChannel {
            name: name.into(),
            unit: unit.into(),
        };
        // A recording: canonical aliases (no unit) beside the ECU's names.
        let rec = [
            ch("RPMValue", "rpm"),
            ch("rpm", ""),
            ch("MAPValue", "kPa"),
            ch("map", ""),
            ch("AFRValue", "AFR"),
            ch("afr", ""),
            ch("TPSValue", "%"),
            ch("coolant", "C"),
        ];
        let (lanes, extra) = super::default_timeline(&rec);
        let shown: Vec<Vec<(&str, &str, &str)>> = lanes
            .iter()
            .map(|l| {
                l.iter()
                    .map(|c| (c.label.as_str(), c.name.as_str(), c.unit.as_str()))
                    .collect()
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                vec![("RPM", "rpm", "rpm"), ("MAP", "map", "kPa")],
                vec![("AFR", "afr", "AFR")],
                vec![("TPS", "TPSValue", "%")],
            ],
            "no advance in this log: its lane is left out"
        );
        assert_eq!(extra[0].label, "Coolant");

        // A log from elsewhere, with only the ECU's own names.
        let csv = [ch("engineSpeed", ""), ch("lambda", ""), ch("targetAFR", "")];
        let (lanes, _) = super::default_timeline(&csv);
        assert_eq!(lanes[0][0].name, "engineSpeed");
        let mix: Vec<_> = lanes[1].iter().map(|c| c.label.as_str()).collect();
        assert_eq!(mix, ["Lambda", "AFR target"]);
    }

    #[test]
    fn a_finished_log_leaves_out_channels_that_never_moved() {
        use libretune_core::datalog::view::LogColumns;
        let ch = |name: &str| super::ShownChannel {
            label: name.into(),
            name: name.into(),
            unit: String::new(),
        };
        let data = LogColumns {
            time_s: vec![0.0, 1.0],
            columns: vec![
                ("rpm".into(), vec![800.0, 900.0]),
                ("afr".into(), vec![0.0, 0.0]),
                ("lambda".into(), vec![f32::NAN, 1.02]),
                ("advance".into(), vec![0.0, 0.0]),
            ],
        };
        let lanes = vec![
            vec![ch("rpm")],
            vec![ch("afr"), ch("lambda")],
            vec![ch("advance")],
            vec![ch("missing")],
        ];
        let (lanes, extra) = super::without_dead_channels(lanes, vec![ch("afr"), ch("rpm")], &data);
        let names: Vec<Vec<&str>> = lanes
            .iter()
            .map(|l| l.iter().map(|c| c.name.as_str()).collect())
            .collect();
        assert_eq!(names, vec![vec!["rpm"], vec!["lambda"]]);
        assert_eq!(extra.len(), 1);
    }

    #[test]
    fn only_logs_in_the_folder_and_not_recording_are_deleted() {
        use super::may_delete_log;
        use std::path::Path;
        let folder = Path::new("logs");
        let log = folder.join("a.ltlog");
        assert!(may_delete_log(&log, folder, None).is_ok());
        assert!(may_delete_log(&folder.join("b.csv"), folder, Some(&log)).is_ok());
        assert!(may_delete_log(&log, folder, Some(&log)).is_err());
        assert!(may_delete_log(&folder.join("tune.msq"), folder, None).is_err());
        assert!(may_delete_log(&Path::new("elsewhere").join("a.ltlog"), folder, None).is_err());
        assert!(may_delete_log(&folder.join("sub").join("a.ltlog"), folder, None).is_err());
    }

    #[tokio::test]
    async fn without_a_project_the_log_goes_to_app_data_and_each_start_is_a_new_log() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;

        session.start_logging(Some(200.0)).await.unwrap();
        let status = session.get_logging_status().await.unwrap();
        let stream = std::path::PathBuf::from(status.stream_path.unwrap());
        assert!(stream.starts_with(crate::host::Host::app_data_dir(&*host).join("datalogs")));
        // No [Datalog] section: every output channel, sorted, then aliases.
        let declared: Vec<_> = status.channels.iter().take(7).cloned().collect();
        let mut sorted = declared.clone();
        sorted.sort();
        assert_eq!(declared, sorted);
        assert!(declared.contains(&"rpmDoubled".to_string()));

        record(&session, &DRIVE[..1]).await;
        session.stop_logging().await.unwrap();
        session.start_logging(Some(200.0)).await.unwrap();
        record(&session, &DRIVE[1..]).await;
        session.stop_logging().await.unwrap();
        assert_eq!(session.get_logging_status().await.unwrap().entry_count, 2);

        // The Log page lists where the recordings went.
        let listed = session.recent_logs().await;
        assert!(!listed.is_empty());
        let folder = session.log_folder().await;
        assert!(listed.iter().all(|l| l.path.starts_with(&folder)));
        assert!(session.list_datalog_files().await.is_empty(), "no project");
        assert_eq!(
            session.load_datalog_file("x.csv").await.err().unwrap(),
            "No project loaded"
        );
    }

    #[tokio::test]
    async fn logging_needs_a_definition_and_a_file() {
        let session = Backend::for_test();
        let err = session.start_logging(None).await.unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");
        let err = session.save_log("/tmp/x.ltlog".into()).await.unwrap_err();
        assert_eq!(err.to_string(), "No log file to save");
        let err = session
            .load_log_file("/no/such/log.csv".into())
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("Failed to read log"), "{err}");

        // Nothing streamed: the in-memory session is what there is.
        let current = session.current_session_datalog().await;
        assert!(current.path.is_none());
        assert!(current.tail.is_empty());
    }

    #[tokio::test]
    async fn the_key_on_limits_apply_as_soon_as_they_change() {
        use crate::state::RpmState;
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(AUTOTUNE_INI).await;
        session
            .update_setting("key_on_threshold_rpm".into(), "300".into())
            .await
            .unwrap();
        {
            let mut tracker = session.rpm_state_tracker.lock().await;
            assert_eq!(tracker.step(250.0), None, "below the new 300 rpm");
            assert_eq!(tracker.step(320.0), Some(RpmState::On));
        }
        session
            .update_settings(vec![("key_off_timeout_sec".into(), "7".into())])
            .await
            .unwrap();
        assert_eq!(session.rpm_state_tracker.lock().await.off_after_s, 7);
        assert!(session.engine_running().await);

        // Disconnecting: the engine counts as off, and says so.
        session.disconnect_ecu().await.unwrap();
        assert!(!session.engine_running().await);
        assert!(host
            .events()
            .iter()
            .any(|e| matches!(e, crate::events::Event::KeyStateChanged(RpmState::Off))));
    }
}
