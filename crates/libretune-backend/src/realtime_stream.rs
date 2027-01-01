//! The realtime stream: one background task that reads the ECU's output
//! channels on a fixed interval, evaluates computed and math channels, sends
//! each frame to the UI as `realtime:update`, and feeds AutoTune and the data
//! logger.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::connection::{get_conn_lock_holder, set_conn_lock_holder};
use crate::events::Event;
use crate::state::{AutoTuneLoadSource, StreamStats};
use crate::{Backend, BackendResult};
use libretune_core::autotune::{TuneTableKind, VEDataPoint};
use libretune_core::datalog::pace::Pacer;
use libretune_core::demo::DemoSimulator;

/// Canonical dashboard channel names → ECU-specific output channel names.
/// Only inserts when the canonical name is absent from `data`.
pub(crate) const REALTIME_CHANNEL_ALIASES: &[(&str, &[&str])] = &[
    (
        "rpm",
        &["RPMValue", "rpm", "RPM", "engineSpeed", "rpmSensor"],
    ),
    ("afr", &["AFRValue", "RealAFRValue", "afr", "AFR", "afr1"]),
    (
        "coolant",
        &["coolant", "CLTValue", "clt", "CLT", "coolantTemp"],
    ),
    (
        "map",
        &["MAPValue", "map", "MAP", "manifoldPressure", "fuelLoad"],
    ),
    (
        "tps",
        &["TPSValue", "tps", "TPS", "throttlePosition", "throttle"],
    ),
    (
        "battery",
        &[
            "VBatt",
            "vBatt",
            "battery",
            "Battery",
            "vbatt",
            "batteryVoltage",
        ],
    ),
    (
        "iat",
        &["IATValue", "iat", "IAT", "intakeAirTemp", "intake"],
    ),
    (
        "advance",
        &[
            "correctedIgnitionAdvance",
            "baseIgnitionAdvance",
            "runningAdvance",
            "SA",
            "advance",
            "timing",
            "ignitionAdvance",
            "ignAdv",
            "Advance",
        ],
    ),
    (
        "ve",
        &[
            "veValue", "VE1", "ve1", "veMain", "VEValue", "ve", "VE", "veCurr",
        ],
    ),
    (
        "boost",
        &[
            "boostControlTarget",
            "boostOutput",
            "boostPressure",
            "boost",
            "Boost",
        ],
    ),
    (
        "speed",
        &["vehicleSpeedKph", "speed", "Speed", "wheelSpeed"],
    ),
    ("oilPressure", &["oilPressure", "OilPressure", "oilpress"]),
    (
        "fuelLevel",
        &["fuelLevel", "FuelLevel", "fuel", "fuelTankLevel"],
    ),
    (
        "pulseWidth",
        &[
            "actualLastInjection",
            "pulseWidth1",
            "pulseWidth",
            "pw1",
            "PW1",
        ],
    ),
    (
        "dutyCycle",
        &["injectorDutyCycle", "dutyCycle", "injDuty", "InjectorDuty"],
    ),
    ("lambda", &["lambda", "Lambda", "lambdaValue", "wbo2"]),
    (
        "dwell",
        &[
            "sparkDwell",
            "sparkDwellValue",
            "dwell",
            "Dwell",
            "dwellAngle",
            "baseDwell",
        ],
    ),
    ("baro", &["baroPressure", "baro", "BaroPressure"]),
    (
        "afrTarget",
        &["targetAFR", "targetAfr", "afrTarget", "AFRTarget"],
    ),
    (
        "egt",
        &[
            "egt1", "egt2", "egt3", "egt4", "egt5", "egt6", "egt7", "egt8", "egt",
        ],
    ),
    (
        "correction",
        &[
            "stftCorrection1",
            "stftCorrection2",
            "ltftCorrection1",
            "correction",
            "fuelCorrection",
            "egoCorrection",
        ],
    ),
    (
        "sync",
        &["isMapValid", "sync", "engineSync", "hasSync", "triggerSync"],
    ),
];

/// The ECU channel names a canonical name ("rpm", "afr", …) stands for, in
/// the order they are tried; empty for a name that isn't canonical.
pub fn channel_candidates(canonical: &str) -> &'static [&'static str] {
    REALTIME_CHANNEL_ALIASES
        .iter()
        .find(|(alias, _)| *alias == canonical)
        .map_or(&[], |(_, candidates)| candidates)
}

/// Map ECU-specific output channel names to the canonical names used by default
/// dashboards. Also applies derived aliases (e.g. totalFuelCorrection → correction %).
pub fn apply_channel_aliases(data: &mut HashMap<String, f64>) {
    for (alias, candidates) in REALTIME_CHANNEL_ALIASES {
        if data.contains_key(*alias) {
            continue;
        }
        for &candidate in *candidates {
            if let Some(&val) = data.get(candidate) {
                data.insert(alias.to_string(), val);
                break;
            }
        }
    }

    // rusEFI/FOME: totalFuelCorrection is a multiplier (1.0 = 100%); dashboards expect %.
    if !data.contains_key("correction") {
        if let Some(&v) = data.get("totalFuelCorrection") {
            data.insert("correction".to_string(), v * 100.0);
        }
    }
}

/// Feed the current realtime snapshot to the data logger when a recording is
/// active. The logger applies its own sample-rate limiting in `record()`.
/// Record that a realtime sample couldn't be handed to the logger because its
/// lock was busy. Counts the drop (D10) only while a recording is actually
/// active, so ordinary idle contention isn't counted. Returns whether it was
/// counted — split out so the gating can be unit-tested without a full stream.
pub fn note_dropped_log_sample() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if crate::state::LOGGER_RECORDING.load(Relaxed) {
        crate::state::LOGGER_SAMPLES_DROPPED.fetch_add(1, Relaxed);
        true
    } else {
        false
    }
}

pub async fn feed_data_logger(app_state: &Backend, data: &HashMap<String, f64>) {
    // try_lock: never stall the stream tick on logger contention
    let mut logger = match app_state.data_logger.try_lock() {
        Ok(l) => l,
        Err(_) => {
            // The lock is held elsewhere. If a recording is active this tick's
            // sample is lost -- count it so the loss is visible instead of
            // silent (D10). When not recording the drop is harmless.
            note_dropped_log_sample();
            return;
        }
    };
    if !logger.is_recording() {
        return;
    }
    let values: Vec<f64> = logger
        .channels()
        .iter()
        // Log entries go to the UI as JSON, which cannot carry NaN/Infinity.
        .map(|name| {
            data.get(name)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        })
        .collect();
    logger.record(values);
}

/// How often the stream reads: every `usual`, or as often as a recording
/// faster than that asks. `now`: how often it reads now, kept while the
/// logger is busy.
fn reading_period(app_state: &Backend, usual: Duration, now: Duration) -> Duration {
    match app_state.data_logger.try_lock() {
        Ok(logger) => logger.wants_every().map_or(usual, |p| p.min(usual)),
        Err(_) => now,
    }
}

/// Every channel name [`take_sample`] looks a reading up by, besides the
/// definition's own filters' channels and a trim's cylinder sensor: the
/// channels a log replayed through AutoTune is read for. Kept beside it, so
/// a name added there is added here.
pub(crate) const SAMPLE_CHANNELS: &[&str] = &[
    "rpm",
    "RPM",
    "rpmValue",
    "map",
    "MAP",
    "mapValue",
    "fuelingLoad",
    "maf",
    "MAF",
    "mafValue",
    "airMass",
    "airMassFlow",
    "airflow",
    "airFlow",
    "tps",
    "TPS",
    "tpsValue",
    "afr",
    "AFR",
    "afr1",
    "AFRValue",
    "lambda",
    "lambda1",
    "ve",
    "VE",
    "veValue",
    "VEtable",
    "clt",
    "CLT",
    "coolant",
    "coolantTemperature",
    "accelEnrichActive",
    "tpsaccaen",
    "mapaccaen",
    "DFCOOn",
    "dfco",
];

/// A realtime sample as AutoTune takes it.
#[derive(Debug, Clone)]
pub(crate) struct TakenSample {
    /// The point for the table tuned; `None` when a trim session's
    /// cylinder has no reading this tick.
    pub primary: Option<VEDataPoint>,
    /// The engine's point, for the second table.
    pub base: VEDataPoint,
    /// The definition's own filter that leaves it out, by its label.
    pub declared: Option<String>,
}

/// Reads `data` (one sample, its channels aliased) as AutoTune does for the
/// session `config` describes: `None` when it's missing a reading AutoTune
/// needs. Keeps the throttle and time for the next sample's throttle rate.
/// `ve_from_table`: the correction anchors on the table's cells, so a
/// sample with no VE channel isn't dropped (a replayed log).
pub(crate) fn take_sample(
    config: &mut crate::state::AutoTuneConfig,
    data: &HashMap<String, f64>,
    current_time_ms: u64,
    ve_from_table: bool,
) -> Option<TakenSample> {
    let is_trim_session = matches!(config.table_kind, TuneTableKind::FuelTrim { .. });

    // Extract channel values (try common channel names)
    let rpm = data
        .get("rpm")
        .or_else(|| data.get("RPM"))
        .or_else(|| data.get("rpmValue"))
        .copied()
        .unwrap_or(0.0);

    // A missing MAP is not zero load - it is no load reading. On a speed-density
    // tune the load axis IS manifold pressure, so a constant 0.0 files every
    // sample into the lowest load row, and a whole session is spent correcting
    // the idle corner with wide-open-throttle data. This is the same defect as
    // the fabricated AFR and the zero VE; MAP was simply missed when those were
    // fixed. Only fatal when MAP is actually the load axis - a TPS or MAF tune
    // does not need it, so it is not dropped there.
    let map_opt = data
        .get("map")
        .or_else(|| data.get("MAP"))
        .or_else(|| data.get("mapValue"))
        .or_else(|| data.get("fuelingLoad"))
        .copied();
    if map_opt.is_none() && config.load_source == AutoTuneLoadSource::Map {
        missing_channel_warning("MAP");
        return None;
    }
    let map = map_opt.unwrap_or(0.0);

    let maf_value = data
        .get("maf")
        .or_else(|| data.get("MAF"))
        .or_else(|| data.get("mafValue"))
        .or_else(|| data.get("airMass"))
        .or_else(|| data.get("airMassFlow"))
        .or_else(|| data.get("airflow"))
        .or_else(|| data.get("airFlow"))
        .copied()
        .unwrap_or(0.0);

    // TPS is read here (before load_value) so a TPS/Alpha-N load source can use
    // it as the load axis. It is also reused below for transient (tps_rate)
    // detection, so this is the single source of truth for the throttle value.
    // A missing TPS is not 0% throttle, it is no throttle reading - and the
    // difference is the whole transient filter. `tps_rate` is computed from
    // this, so a constant 0.0 makes the rate constant 0.0 too, and
    // `max_tps_rate` can never fire: every tip-in and lift-off is then accepted
    // as steady state, carrying accel enrichment and wall wetting into cells
    // that never asked for it. Warn once and keep going, because unlike AFR and
    // VE this does not corrupt the arithmetic - it only widens what gets in.
    let tps = match data
        .get("tps")
        .or_else(|| data.get("TPS"))
        .or_else(|| data.get("tpsValue"))
        .copied()
    {
        Some(v) => v,
        None => {
            missing_channel_warning("TPS");
            0.0
        }
    };

    // The load value selects which Y-axis (load) cell a sample is attributed
    // to. For MAP (speed-density) it's manifold pressure; for MAF it's mass
    // airflow; for TPS (Alpha-N / ITB) it's throttle opening %. Using the wrong
    // source here mismatches live data against the table's Y bins — the root
    // cause of "AutoTune isn't working" on TPS-based tunes (issue #132).
    let load_value = match config.load_source {
        AutoTuneLoadSource::Map => map,
        AutoTuneLoadSource::Maf => {
            if maf_value > 0.0 {
                maf_value
            } else {
                map
            }
        }
        AutoTuneLoadSource::Tps => tps,
    };

    // No AFR channel means no measurement, and a sample without a measurement
    // must be dropped rather than invented. The old fallback was 14.7, which is
    // uniquely bad: it is a *physically valid* mixture, so it sails through the
    // sensor-rail filter and looks like data. Against a 12.7 wide-open-throttle
    // target that is a standing request for ~16% more fuel, derived from a
    // reading that never happened.
    //
    // `lambda` is included alongside `lambda1` because `apply_channel_aliases`
    // publishes the canonical name; looking only for `lambda1` sent a
    // lambda-only INI to the fabricated default.
    // No AFR channel means no measurement, and a sample without a measurement
    // must be dropped rather than invented. The old fallback was 14.7, which is
    // uniquely bad: it is a *physically valid* mixture, so it sails through the
    // sensor-rail filter and looks like data. Against a 12.7 wide-open-throttle
    // target that is a standing request for ~16% more fuel, derived from a
    // reading that never happened.
    //
    // `lambda` is included alongside `lambda1` because `apply_channel_aliases`
    // publishes the canonical name; looking only for `lambda1` sent a
    // lambda-only INI to the fabricated default.
    //
    // For a trim session the engine AFR is not what corrects the table, so it
    // is optional: the cylinder's own reading is substituted into the point
    // further down, and a missing engine reading is left as NaN, which that
    // substitution replaces before it can reach a recommendation.
    let afr = if is_trim_session {
        data.get("afr")
            .or_else(|| data.get("AFR"))
            .or_else(|| data.get("afr1"))
            .or_else(|| data.get("AFRValue"))
            .or_else(|| data.get("lambda"))
            .or_else(|| data.get("lambda1"))
            .map(|v| libretune_core::autotune::normalise_to_afr(*v))
            .unwrap_or(f64::NAN)
    } else {
        let Some(afr) = data
            .get("afr")
            .or_else(|| data.get("AFR"))
            .or_else(|| data.get("afr1"))
            .or_else(|| data.get("AFRValue"))
            .or_else(|| data.get("lambda"))
            .or_else(|| data.get("lambda1"))
            // Shared with the target side (`resolve_target_afr`) so a lambda target
            // table and a lambda sensor reading cannot end up on different scales.
            .map(|v| libretune_core::autotune::normalise_to_afr(*v))
        else {
            missing_channel_warning("AFR");
            return None;
        };
        afr
    };

    // Same reasoning, sharper consequence for VE: VE 0 proposes a zero-fuel
    // cell, and the authority limits cannot catch it because a percentage of
    // zero is zero. `send_autotune_recommendations` already refuses to write a
    // zero for exactly this reason; the value should never reach it in the
    // first place.
    //
    // A trim table's cells are corrected from their own values, so a trim
    // session needs no VE channel; the placeholder is never used as one.
    let ve = if is_trim_session {
        0.0
    } else {
        match data
            .get("ve")
            .or_else(|| data.get("VE"))
            .or_else(|| data.get("veValue"))
            .or_else(|| data.get("VEtable"))
            .copied()
        {
            Some(ve) => ve,
            // Replayed from a log against the table, the cell's own value
            // anchors the correction: the ECU's VE at the time isn't needed.
            None if ve_from_table => 0.0,
            None => {
                missing_channel_warning("VE");
                return None;
            }
        }
    };

    let clt = data
        .get("clt")
        .or_else(|| data.get("CLT"))
        .or_else(|| data.get("coolant"))
        .or_else(|| data.get("coolantTemperature"))
        .copied()
        .unwrap_or(0.0);

    // A non-finite reading is not data: NaN passes every `<`/`>` range filter
    // and would poison `last_tps`, so drop the tick.
    //
    // The engine `afr` is exempt for a trim session: it may be absent there,
    // because that session is corrected from the cylinder's own sensor, which
    // is checked when it is substituted into the point further down.
    let non_finite = if is_trim_session {
        [rpm, load_value, ve, clt, tps]
            .iter()
            .any(|v| !v.is_finite())
    } else {
        [rpm, load_value, afr, ve, clt, tps]
            .iter()
            .any(|v| !v.is_finite())
    };
    if non_finite {
        return None;
    }

    // `tps` was read above (before load_value) so a TPS load source can use it.

    // Calculate TPS rate (%/sec) based on time delta
    let tps_rate =
        if let (Some(last_tps), Some(last_ts)) = (config.last_tps, config.last_timestamp_ms) {
            let dt_sec = (current_time_ms.saturating_sub(last_ts)) as f64 / 1000.0;
            if dt_sec > 0.001 {
                (tps - last_tps) / dt_sec
            } else {
                0.0
            }
        } else {
            0.0
        };

    // Update last values for next iteration
    config.last_tps = Some(tps);
    config.last_timestamp_ms = Some(current_time_ms);

    // Whether accel enrichment is *active*, which only a boolean channel can
    // answer. Speeduino publishes tpsaccaen / mapaccaen for exactly this.
    //
    // Deliberately excludes `accelEnrich` / `tpsAE`: those carry the enrichment
    // *amount* as a percentage multiplier where 100 means "no enrichment"
    // (Speeduino's own gauge spans 50-150%). Treating that as a flag via
    // "> 0.5" made the neutral value read as permanently active, so with the
    // default exclude_accel_enrich filter AutoTune rejected 100% of samples
    // forever on every Speeduino — silently, because this filter is not part
    // of the rejection log line.
    //
    // When no boolean channel exists this stays None, and the filter below
    // treats unknown as "do not reject": an undeterminable flag must not
    // silently discard every sample.
    let accel_enrich_active = data
        .get("accelEnrichActive")
        .or_else(|| data.get("tpsaccaen"))
        .or_else(|| data.get("mapaccaen"))
        .map(|v| *v > 0.5);

    // Overrun fuel cut. Same channel names the AFR delay test looks for, so
    // both features agree about when the injectors are off. During a cut the
    // wideband reads full lean and the sample says nothing about VE.
    let fuel_cut_active = data
        .get("DFCOOn")
        .or_else(|| data.get("dfco"))
        .map(|v| *v > 0.5);

    // Create the data point
    let data_point = VEDataPoint {
        rpm,
        map,
        maf: maf_value,
        load: load_value,
        afr,
        ve,
        clt,
        tps,
        tps_rate,
        accel_enrich_active,
        fuel_cut_active,
        timestamp_ms: current_time_ms,
    };

    // A trim session is corrected from its own cylinder's sensor, not the
    // engine's: that is the whole point of a per-cylinder trim. If this tick
    // carries no finite reading from that sensor there is nothing to correct
    // from, so the primary slot gets no sample this tick. The secondary slot
    // (always a VE table) is still fed.
    let primary = match &config.afr_channel {
        Some(channel) => match data.get(channel).copied() {
            Some(v) if v.is_finite() => Some(VEDataPoint {
                afr: v,
                ..data_point.clone()
            }),
            _ => None,
        },
        None => Some(data_point.clone()),
    };

    // The definition's own filters test channels a sample doesn't carry
    // (`engine`, `pulseWidth`), so they are asked here, of the raw values.
    let declared = config
        .filters
        .declared
        .iter()
        .find(|f| f.rejects(data))
        .map(|f| f.reason().to_string());

    Some(TakenSample {
        primary,
        base: data_point,
        declared,
    })
}

pub async fn feed_autotune_data(
    app_state: &Backend,
    data: &HashMap<String, f64>,
    current_time_ms: u64,
) {
    // Check if AutoTune is running
    let autotune_guard = app_state.autotune_state.lock().await;
    if !autotune_guard.is_running {
        return;
    }
    drop(autotune_guard);

    // Get the config
    let mut config_guard = app_state.autotune_config.lock().await;
    let config = match config_guard.as_mut() {
        Some(c) => c,
        None => return,
    };

    // A per-cylinder fuel trim session is corrected from its own cylinder's
    // sensor and from the trim table's own cell. It therefore needs neither
    // the engine's AFR channel nor a VE channel, and must not be dropped for
    // lacking them (see the two requirement checks below).
    let Some(taken) = take_sample(config, data, current_time_ms, false) else {
        return;
    };

    // Clone the config values before we release the guard
    let x_bins = config.x_bins.clone();
    let y_bins = config.y_bins.clone();
    let secondary_x_bins = config.secondary_x_bins.clone();
    let secondary_y_bins = config.secondary_y_bins.clone();
    let settings = config.settings.clone();
    let filters = config.filters.clone();
    let authority = config.authority_limits.clone();
    drop(config_guard);
    let TakenSample {
        primary: primary_point,
        base: data_point,
        declared,
    } = taken;

    // Feed to AutoTune
    if let Some(point) = primary_point {
        let mut autotune_guard = app_state.autotune_state.lock().await;
        match &declared {
            Some(reason) => autotune_guard.reject_data_point(point, reason, &settings, &filters),
            None => autotune_guard
                .add_data_point(point, &x_bins, &y_bins, &settings, &filters, &authority),
        }
    }

    if let (Some(sec_x_bins), Some(sec_y_bins)) = (secondary_x_bins, secondary_y_bins) {
        let mut secondary_guard = app_state.autotune_secondary_state.lock().await;
        match &declared {
            Some(reason) => {
                secondary_guard.reject_data_point(data_point, reason, &settings, &filters)
            }
            None => secondary_guard.add_data_point(
                data_point,
                &sec_x_bins,
                &sec_y_bins,
                &settings,
                &filters,
                &authority,
            ),
        }
    }
}

/// The identifiers the realtime stream's expressions can actually reach.
///
/// The stream used to rebuild the *unfiltered* string context every 20 ticks.
/// That clones every string constant, every array, and the option list of every
/// bitfield: on a real Speeduino INI, 910 constants, 507 of them bitfields and
/// 144 arrays, measured at ~100 ms per call. At the 50 ms default interval that
/// is a ~100 ms stall roughly once a second on the one loop with a deadline —
/// and it takes `definition`, `current_tune` and `current_project` to do it.
///
/// The stream only ever evaluates two kinds of expression: the INI's computed
/// output channels and the user's math channels. Their identifiers are the only
/// entries the context can be asked for, so build only those. The scan is
/// deliberately over-inclusive (see `referenced_identifiers`) — a spurious entry
/// costs one map insertion, a missing one would change the result.
fn stream_context_filter(
    output_channels: Option<&HashMap<String, libretune_core::ini::OutputChannel>>,
    math_channels: &[libretune_core::project::UserMathChannel],
) -> std::collections::HashSet<String> {
    use crate::string_context::referenced_identifiers;

    let mut names = std::collections::HashSet::new();
    if let Some(channels) = output_channels {
        for channel in channels.values() {
            let expressions = [
                &channel.expression,
                &channel.scale_expr,
                &channel.translate_expr,
            ];
            for expression in expressions.into_iter().flatten() {
                names.extend(referenced_identifiers(expression));
            }
        }
    }
    for channel in math_channels {
        names.extend(referenced_identifiers(&channel.expression));
    }
    names
}

/// Append a line to the stream's diagnostic log, `/tmp/libretune-stream.log`.
pub fn stream_log(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/libretune-stream.log")
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let _ = writeln!(f, "[{:.3}] {}", now.as_secs_f64(), msg);
    }
}

impl Backend {
    /// Start (or restart) the realtime stream, reading every `interval_ms`
    /// (default 100). Any running stream is replaced.
    pub async fn start_realtime_stream(
        self: &Arc<Self>,
        interval_ms: Option<u64>,
    ) -> BackendResult<()> {
        let interval = interval_ms.unwrap_or(100);
        let is_demo = *self.demo_mode.lock().await;

        // In demo mode, we only need the definition
        // In real mode, we need both connection and definition. Avoid holding both locks at
        // the same time to prevent potential deadlocks with other commands that lock in the
        // opposite order.
        if !is_demo {
            {
                let def_guard = self.definition.lock().await;
                if def_guard.is_none() {
                    return Err("Connection or definition missing".into());
                }
            }
            {
                let conn_guard = self.connection.lock().await;
                if conn_guard.is_none() {
                    return Err("Connection or definition missing".into());
                }
            }
        } else {
            let def_guard = self.definition.lock().await;
            if def_guard.is_none() {
                return Err("Definition not loaded for demo mode".into());
            }
        }

        // Always replace old task: previous stop_realtime_stream (fire-and-forget from
        // React cleanup) may not have completed yet.  If we return early here,
        // the deferred stop will abort the only task, leaving the stream dead.
        let mut task_guard = self.streaming_task.lock().await;
        if let Some(old_handle) = task_guard.take() {
            stream_log("start: aborting old task");
            old_handle.abort();
        }
        stream_log(&format!(
            "start: spawning new task (interval={}ms)",
            interval
        ));

        let app_state = Arc::clone(self);

        let handle = tokio::spawn(async move {
            let usual = Duration::from_millis(interval);
            let mut ticker = tokio::time::interval(usual);
            let mut period = usual;
            let mut frames = Pacer::new(usual);

            // For demo mode, create a simulator
            let mut demo_simulator: Option<DemoSimulator> = None;
            let start_time = std::time::Instant::now();

            // Cache output channels + endianness once before the loop.
            // These don't change during a session so there's no need to re-lock every tick.
            let cached_def_data: Option<(
                Arc<HashMap<String, libretune_core::ini::OutputChannel>>,
                libretune_core::ini::Endianness,
            )> = {
                // Step A: clone the Arc from cache (lock, clone, release)
                let cached_ch: Option<Arc<HashMap<String, libretune_core::ini::OutputChannel>>>;
                {
                    let channels_cache = app_state.cached_output_channels.lock().await;
                    cached_ch = channels_cache.as_ref().map(Arc::clone);
                } // lock released

                // Step B: get endianness from definition (separate lock)
                if let Some(ch) = cached_ch {
                    let def_guard = app_state.definition.lock().await;
                    let endianness = def_guard
                        .as_ref()
                        .map(|d| d.endianness)
                        .unwrap_or(libretune_core::ini::Endianness::Little);
                    Some((ch, endianness))
                } else {
                    let def_guard = app_state.definition.lock().await;
                    def_guard
                        .as_ref()
                        .map(|def| (Arc::new(def.output_channels.clone()), def.endianness))
                }
            };
            stream_log(&format!(
                "task started, cached_def_data={}",
                cached_def_data.is_some()
            ));

            // Only the identifiers this stream's expressions can actually reach.
            // See `stream_context_filter`.
            let mut context_filter = stream_context_filter(
                cached_def_data.as_ref().map(|(ch, _)| ch.as_ref()),
                &app_state.math_channels.lock().await,
            );
            let mut string_ctx = crate::string_context::build_string_context_filtered(
                &app_state,
                Some(&context_filter),
            )
            .await;
            // Computed channels are written against the whole tune, not just the
            // runtime block: the INI defines `lambda = { afr / stoich }`, and
            // stoich is a [Constants] value. Without it the expression engine
            // resolves the identifier to 0.0 by design, so lambda becomes afr/0.
            // Refreshed on the same cadence as the string context, and for the same
            // reason - the tune can change mid-session but not per tick.
            let mut numeric_ctx = {
                let def = app_state.definition.lock().await;
                let tune = app_state.current_tune.lock().await;
                crate::string_context::numeric_context_from_tune_def(tune.as_ref(), def.as_ref())
            };

            // The key-on/off limits, from the settings (kept up to date by
            // `update_setting` after this).
            app_state.refresh_key_limits().await;

            // Determine transfer mode once and initialize stream stats
            {
                let (mode_label, mode_reason) = {
                    let conn_guard = app_state.connection.lock().await;
                    if let Some(conn) = conn_guard.as_ref() {
                        let (fetch, reason) = conn.choose_runtime_command();
                        let label = match &fetch {
                            libretune_core::protocol::RuntimeFetch::Burst(_) => "Burst".to_string(),
                            libretune_core::protocol::RuntimeFetch::OCH(_) => "OCH".to_string(),
                        };
                        (label, reason)
                    } else {
                        ("Demo".to_string(), "demo mode".to_string())
                    }
                };
                let mut stats = app_state.stream_stats.lock().await;
                *stats = StreamStats {
                    ticks_total: 0,
                    ticks_success: 0,
                    ticks_skipped: 0,
                    ticks_error: 0,
                    transfer_mode: mode_label,
                    transfer_reason: mode_reason,
                    interval_ms: interval,
                    started_at_ms: chrono::Utc::now().timestamp_millis(),
                    samples_dropped: crate::state::LOGGER_SAMPLES_DROPPED
                        .load(std::sync::atomic::Ordering::Relaxed),
                };
            }

            let mut tick_count: u64 = 0;
            // Local stream stat counters (flushed to shared state periodically)
            let mut local_ticks_total: u64 = 0;
            let mut local_ticks_success: u64 = 0;
            let mut local_ticks_skipped: u64 = 0;
            let mut local_ticks_error: u64 = 0;
            loop {
                ticker.tick().await;
                let wanted = reading_period(&app_state, usual, period);
                if wanted != period {
                    period = wanted;
                    ticker = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                    if period < usual {
                        // A link too slow for it leaves room for the other
                        // commands instead of being read without a pause.
                        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    }
                    frames = Pacer::new(usual);
                }
                // Recording faster than the stream: the readings in between
                // are the log's alone. The screen, AutoTune and the counters
                // keep their pace.
                let log_only = period < usual && !frames.take(start_time.elapsed());
                if !log_only {
                    tick_count += 1;
                    local_ticks_total += 1;
                }
                if !log_only && tick_count.is_multiple_of(20) {
                    // Math channels are user-editable mid-session, so the filter is
                    // recomputed here too - it is a few dozen short strings against
                    // the hundreds of clones the unfiltered build would do.
                    context_filter = stream_context_filter(
                        cached_def_data.as_ref().map(|(ch, _)| ch.as_ref()),
                        &app_state.math_channels.lock().await,
                    );
                    string_ctx = crate::string_context::build_string_context_filtered(
                        &app_state,
                        Some(&context_filter),
                    )
                    .await;
                    numeric_ctx = {
                        let def = app_state.definition.lock().await;
                        let tune = app_state.current_tune.lock().await;
                        crate::string_context::numeric_context_from_tune_def(
                            tune.as_ref(),
                            def.as_ref(),
                        )
                    };
                }

                // Trace: log which phase we're in so we can find deadlocks
                if tick_count <= 25 || tick_count.is_multiple_of(20) {
                    stream_log(&format!("tick #{}: T1-demo_mode", tick_count));
                }
                let is_demo = match app_state.demo_mode.try_lock() {
                    Ok(guard) => *guard,
                    Err(_) => {
                        // demo_mode lock busy — skip tick
                        continue;
                    }
                };
                let current_time_ms = start_time.elapsed().as_millis() as u64;

                // Demo mode normally runs against the in-process ECU simulator,
                // which is installed as an ordinary `Connection` — so it takes
                // the real-ECU branch below and exercises the actual protocol,
                // output-channel decode and VE model. The generator underneath
                // is only the fallback for when the simulator handshake failed
                // and demo mode is running without any connection at all.
                let has_connection = match app_state.connection.try_lock() {
                    Ok(guard) => guard.is_some(),
                    // Busy means someone holds it, so a connection exists; the
                    // real branch will skip this tick on its own try_lock.
                    Err(_) => true,
                };

                if is_demo && !has_connection {
                    // Demo mode without a simulator: generate simulated data
                    if demo_simulator.is_none() {
                        demo_simulator = Some(DemoSimulator::new());
                    }

                    if let Some(ref mut sim) = demo_simulator {
                        let elapsed_ms = start_time.elapsed().as_millis() as u64;
                        let mut data = sim.update(elapsed_ms);

                        // User Math Channels Evaluation (Demo). Dependency order,
                        // not stored order — a channel referencing another math
                        // channel created after it would otherwise read 0 (#127).
                        {
                            let mut channels_guard = app_state.math_channels.lock().await;
                            let order = libretune_core::project::math_channel_evaluation_order(
                                &mut channels_guard,
                            );
                            for i in order {
                                let channel = &channels_guard[i];
                                if let Some(expr) = &channel.cached_ast {
                                    if let Ok(val) = libretune_core::ini::expression::evaluate(
                                        expr,
                                        &data,
                                        Some(&string_ctx),
                                    ) {
                                        data.insert(channel.name.clone(), val.as_f64());
                                    }
                                }
                            }
                        }

                        apply_channel_aliases(&mut data);

                        // Sanitize NaN/Infinity — serde_json cannot serialize these,
                        // which would silently break the emit.
                        for v in data.values_mut() {
                            if !v.is_finite() {
                                *v = 0.0;
                            }
                        }

                        if log_only {
                            feed_data_logger(&app_state, &data).await;
                            continue;
                        }

                        app_state.host.emit(Event::RealtimeUpdate(data.clone()));

                        // Hand the tick to Discord Rich Presence (a cheap
                        // snapshot write; a no-op while it is off).
                        app_state.discord_feed_channels(&data);

                        // Check for RPM state transitions (key-on/off detection)
                        {
                            let rpm = data
                                .get("rpm")
                                .or_else(|| data.get("RPM"))
                                .copied()
                                .unwrap_or(0.0);

                            let changed = app_state.rpm_state_tracker.lock().await.step(rpm);
                            if let Some(new_state) = changed {
                                app_state.host.emit(Event::KeyStateChanged(new_state));
                                app_state.record_on_key_state(new_state).await;
                            }
                        }

                        // Feed data to AutoTune if running
                        feed_autotune_data(&app_state, &data, current_time_ms).await;

                        // Feed data to the data logger if recording
                        feed_data_logger(&app_state, &data).await;

                        local_ticks_success += 1;
                    }
                } else {
                    // Real ECU, or demo mode over the in-process simulator —
                    // both read through the same connection.
                    demo_simulator = None; // Clear simulator if we switch modes

                    // Phase 1: Get raw data from ECU (hold connection lock only during I/O)
                    // Use try_lock() to avoid blocking forever if another command
                    // (e.g. get_all_constant_values) is holding the connection lock.
                    if tick_count <= 25 || tick_count.is_multiple_of(20) {
                        stream_log(&format!("tick #{}: T2-conn_lock", tick_count));
                    }
                    let raw_result: Result<Vec<u8>, String>;
                    {
                        match app_state.connection.try_lock() {
                            Ok(mut conn_guard) => {
                                set_conn_lock_holder("stream_loop");
                                if let Some(conn) = conn_guard.as_mut() {
                                    raw_result =
                                        conn.get_realtime_data().map_err(|e| e.to_string());
                                } else {
                                    raw_result = Err("No connection".to_string());
                                }
                                set_conn_lock_holder("(none)");
                            }
                            Err(_) if log_only => continue,
                            Err(_) => {
                                // Connection lock is busy (another command is using it) — skip this tick
                                if tick_count <= 25 || tick_count.is_multiple_of(20) {
                                    let holder = get_conn_lock_holder();
                                    stream_log(&format!(
                                        "tick #{}: conn_lock busy (held by: {}), skipping",
                                        tick_count, holder
                                    ));
                                }
                                local_ticks_skipped += 1;
                                // Flush stats periodically even on skips
                                if local_ticks_total.is_multiple_of(20) {
                                    if let Ok(mut stats) = app_state.stream_stats.try_lock() {
                                        stats.ticks_total = local_ticks_total;
                                        stats.ticks_success = local_ticks_success;
                                        stats.ticks_skipped = local_ticks_skipped;
                                        stats.ticks_error = local_ticks_error;
                                    }
                                }
                                continue;
                            }
                        }
                    } // conn lock released via try_lock drop
                    if log_only && raw_result.is_err() {
                        continue; // the next frame says so
                    }

                    // Diagnostic logging for raw result
                    match &raw_result {
                        Ok(raw) => {
                            static STREAM_LOG_COUNTER: std::sync::atomic::AtomicU64 =
                                std::sync::atomic::AtomicU64::new(0);
                            let count = STREAM_LOG_COUNTER
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if count < 5 || count.is_multiple_of(100) {
                                eprintln!(
                                    "[DEBUG] stream tick #{}: got {} raw bytes",
                                    count,
                                    raw.len()
                                );
                            }
                        }
                        Err(e) => {
                            static ERR_LOG_COUNTER: std::sync::atomic::AtomicU64 =
                                std::sync::atomic::AtomicU64::new(0);
                            let count =
                                ERR_LOG_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if count < 10 || count.is_multiple_of(50) {
                                eprintln!(
                                    "[ERROR] stream tick #{}: get_realtime_data failed: {}",
                                    count, e
                                );
                            }
                        }
                    }

                    // Phase 2: Use pre-cached output channels and endianness (no locks needed)
                    if tick_count <= 25 || tick_count.is_multiple_of(20) {
                        stream_log(&format!("tick #{}: T3-phase2(cached)", tick_count));
                    }
                    let def_data = &cached_def_data;

                    // Phase 3: Process data outside of any mutex locks
                    match (&raw_result, def_data) {
                        (Ok(raw), Some((output_channels, endianness))) => {
                            // Pass 1: the tune's own constants, then the runtime
                            // block over the top. Runtime wins on a name collision:
                            // a live channel is the current value, a constant is
                            // what the tune was configured with.
                            let mut data: HashMap<String, f64> = numeric_ctx.clone();
                            let mut computed_channels = Vec::new();

                            for (name, channel) in output_channels.iter() {
                                if channel.is_computed() {
                                    computed_channels.push((name.clone(), channel.clone()));
                                    continue;
                                }
                                if let Some(val) = channel.parse(raw, *endianness) {
                                    data.insert(name.clone(), val);
                                }
                                // An expression scale (`fuelLoad`'s
                                // `{fuelLoadFeedBack}`) names computed channels
                                // and tune constants: re-decode it in pass 2.
                                if channel.has_dynamic_scale() {
                                    computed_channels.push((name.clone(), channel.clone()));
                                }
                            }

                            // Pass 2: computed channels, repeatedly. They form
                            // chains - rpm -> revolutionTime -> cycleTime ->
                            // pulseLimit -> dutyCycle is four deep - and a single
                            // pass in HashMap order only resolves one if the
                            // iteration order happens to cooperate. Sorted so a
                            // given tune behaves the same way every run, and capped
                            // at three passes the way realtime::Evaluator already
                            // does: enough for the chains this INI declares, and
                            // proof against a cycle.
                            computed_channels.sort_by(|a, b| a.0.cmp(&b.0));
                            for _ in 0..3 {
                                let mut changed = false;
                                for (name, channel) in &computed_channels {
                                    if let Some(val) = channel.parse_with_contexts(
                                        raw,
                                        *endianness,
                                        &data,
                                        Some(&string_ctx),
                                    ) {
                                        if data.insert(name.clone(), val) != Some(val) {
                                            changed = true;
                                        }
                                    }
                                }
                                if !changed {
                                    break;
                                }
                            }

                            // Pass 3: User Math Channels Evaluation
                            if tick_count <= 25 || tick_count.is_multiple_of(20) {
                                stream_log(&format!("tick #{}: T4-math_ch", tick_count));
                            }
                            if let Ok(mut channels_guard) = app_state.math_channels.try_lock() {
                                // Dependency order, not stored order — a channel
                                // referencing another math channel created after
                                // it would otherwise read 0 (#127).
                                let order = libretune_core::project::math_channel_evaluation_order(
                                    &mut channels_guard,
                                );
                                for i in order {
                                    let channel = &channels_guard[i];
                                    if let Some(expr) = &channel.cached_ast {
                                        if let Ok(val) = libretune_core::ini::expression::evaluate(
                                            expr,
                                            &data,
                                            Some(&string_ctx),
                                        ) {
                                            data.insert(channel.name.clone(), val.as_f64());
                                        }
                                    }
                                }
                            }

                            apply_channel_aliases(&mut data);

                            if log_only {
                                feed_data_logger(&app_state, &data).await;
                                continue;
                            }

                            // Sanitize NaN/Infinity for the emit only — serde_json cannot
                            // serialize these. `data` stays untouched so AutoTune and the
                            // logger never see a fabricated 0.0.
                            let emit_data: HashMap<String, f64> = data
                                .iter()
                                .map(|(k, v)| (k.clone(), if v.is_finite() { *v } else { 0.0 }))
                                .collect();
                            app_state.host.emit(Event::RealtimeUpdate(emit_data));

                            // Hand the tick to Discord Rich Presence (a cheap
                            // snapshot write; a no-op while it is off). The
                            // raw map, not the emit copy: the presence
                            // builder rejects non-finite values itself.
                            app_state.discord_feed_channels(&data);

                            // Log parsed channel count — every tick for the first 30, then every 20th (~1/sec)
                            {
                                static EMIT_LOG_COUNTER: std::sync::atomic::AtomicU64 =
                                    std::sync::atomic::AtomicU64::new(0);
                                let count = EMIT_LOG_COUNTER
                                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if count < 30 || count.is_multiple_of(20) {
                                    let rpm = data
                                        .get("rpm")
                                        .or_else(|| data.get("RPM"))
                                        .copied()
                                        .unwrap_or(-1.0);
                                    stream_log(&format!(
                                        "emit #{}: {} ch, rpm={:.0}",
                                        count,
                                        data.len(),
                                        rpm
                                    ));
                                }
                            }

                            // Check for RPM state transitions (key-on/off detection)
                            if tick_count <= 25 || tick_count.is_multiple_of(20) {
                                stream_log(&format!("tick #{}: T5-rpm_state", tick_count));
                            }
                            {
                                let rpm = data
                                    .get("rpm")
                                    .or_else(|| data.get("RPM"))
                                    .copied()
                                    .unwrap_or(0.0);

                                let changed = app_state
                                    .rpm_state_tracker
                                    .try_lock()
                                    .ok()
                                    .and_then(|mut tracker| tracker.step(rpm));
                                if let Some(new_state) = changed {
                                    app_state.host.emit(Event::KeyStateChanged(new_state));
                                    app_state.record_on_key_state(new_state).await;
                                }
                            }

                            // Feed data to AutoTune if running
                            if tick_count <= 25 || tick_count.is_multiple_of(20) {
                                stream_log(&format!("tick #{}: T6-autotune", tick_count));
                            }
                            feed_autotune_data(&app_state, &data, current_time_ms).await;

                            // Feed data to the data logger if recording
                            feed_data_logger(&app_state, &data).await;

                            local_ticks_success += 1;
                        }
                        (Err(e), _) => {
                            // Log errors to stream log so we can see Phase 1 failures
                            {
                                static ERR_STREAM_LOG: std::sync::atomic::AtomicU64 =
                                    std::sync::atomic::AtomicU64::new(0);
                                let n = ERR_STREAM_LOG
                                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if n < 10 || n.is_multiple_of(50) {
                                    stream_log(&format!("stream error #{}: {}", n, e));
                                }
                            }
                            app_state.host.emit(Event::RealtimeError(e.clone()));
                            local_ticks_error += 1;
                        }
                        _ => {}
                    }
                }

                // Flush local stats to shared state every ~1s (20 ticks at 50ms)
                if local_ticks_total.is_multiple_of(20) {
                    if let Ok(mut stats) = app_state.stream_stats.try_lock() {
                        stats.ticks_total = local_ticks_total;
                        stats.ticks_success = local_ticks_success;
                        stats.ticks_skipped = local_ticks_skipped;
                        stats.ticks_error = local_ticks_error;
                        stats.samples_dropped = crate::state::LOGGER_SAMPLES_DROPPED
                            .load(std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }
        });

        *task_guard = Some(handle);
        drop(task_guard);
        self.record_on_stream_start().await;
        Ok(())
    }

    /// Stop the realtime stream, if one is running.
    pub async fn stop_realtime_stream(&self) -> BackendResult<()> {
        stream_log("stop called");
        let mut task_guard = self.streaming_task.lock().await;
        if let Some(handle) = task_guard.take() {
            stream_log("stop: aborting task");
            handle.abort();
        } else {
            stream_log("stop: no task to abort");
        }
        Ok(())
    }
}

#[cfg(test)]
mod context_filter_tests {
    use super::stream_context_filter;
    use libretune_core::ini::OutputChannel;
    use libretune_core::project::UserMathChannel;
    use std::collections::HashMap;

    fn computed(name: &str, expression: &str) -> OutputChannel {
        OutputChannel {
            name: name.to_string(),
            expression: Some(expression.to_string()),
            ..Default::default()
        }
    }

    /// The filter decides which of the INI's ~910 constants the stream's
    /// string context clones every 20 ticks. Missing a name an expression can
    /// reach would silently change the evaluated value, so this pins that both
    /// expression sources are scanned.
    #[test]
    fn covers_computed_output_channels_and_user_math_channels() {
        let mut channels = HashMap::new();
        channels.insert("lambda".to_string(), computed("lambda", "{ afr / stoich }"));
        channels.insert(
            "raw".to_string(),
            OutputChannel {
                name: "raw".to_string(),
                ..Default::default()
            },
        );

        // Speeduino's `fuelLoad` scales by `{fuelLoadFeedBack}`.
        channels.insert(
            "fuelLoad".to_string(),
            OutputChannel {
                name: "fuelLoad".to_string(),
                scale_expr: Some("fuelLoadFeedBack".to_string()),
                ..Default::default()
            },
        );

        let math = vec![UserMathChannel::new(
            "boost".to_string(),
            "psi".to_string(),
            "MAPValue - baroCorr".to_string(),
        )];

        let filter = stream_context_filter(Some(&channels), &math);

        for want in ["afr", "stoich", "fuelLoadFeedBack", "MAPValue", "baroCorr"] {
            assert!(filter.contains(want), "missed {want}");
        }
    }

    #[test]
    fn an_ini_with_no_computed_channels_needs_no_context_entries() {
        let channels: HashMap<String, OutputChannel> = HashMap::new();
        assert!(stream_context_filter(Some(&channels), &[]).is_empty());
        assert!(stream_context_filter(None, &[]).is_empty());
    }
}

#[cfg(test)]
mod dropped_sample_tests {
    use super::note_dropped_log_sample;
    use crate::state::LOGGER_RECORDING;
    use std::sync::atomic::Ordering::Relaxed;

    #[test]
    fn drop_counted_only_while_recording() {
        // Gate on the return value (deterministic per call) rather than the
        // process-global counter, so the test can't race another test's drops.
        LOGGER_RECORDING.store(false, Relaxed);
        assert!(
            !note_dropped_log_sample(),
            "idle logger contention is not a lost sample"
        );
        LOGGER_RECORDING.store(true, Relaxed);
        assert!(
            note_dropped_log_sample(),
            "a drop while recording must be counted (D10)"
        );
        LOGGER_RECORDING.store(false, Relaxed); // leave the global clean
    }
}

/// Warn once per channel that AutoTune is dropping samples for want of it.
///
/// Once, not per sample: this runs at the realtime rate, and a warning that
/// scrolls past thousands of times is one nobody reads. The condition is
/// structural anyway - a channel the INI does not publish will not start
/// appearing later in the session.
fn missing_channel_warning(channel: &'static str) {
    use std::sync::{Mutex, OnceLock};
    static WARNED: OnceLock<Mutex<std::collections::HashSet<&'static str>>> = OnceLock::new();
    let set = WARNED.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    if let Ok(mut g) = set.lock() {
        if g.insert(channel) {
            tracing::warn!(
                channel,
                "AutoTune has no {} channel and is dropping every sample. Nothing                  will be learned this session - check the INI publishes it under a                  name the resolver knows.",
                channel
            );
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use crate::events::Event;
    use crate::state::RpmState;
    use crate::test_fixtures::{connect_simulator, stream_session, wait_for_event, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::datalog::DataLogger;
    use libretune_core::project::UserMathChannel;
    use libretune_core::simulator::EcuSimulator;
    use libretune_core::simulator::EngineMode;
    use std::collections::HashMap;
    use std::time::Duration;

    fn frame(event: Event) -> Option<HashMap<String, f64>> {
        match event {
            Event::RealtimeUpdate(channels) => Some(channels),
            _ => None,
        }
    }

    fn frames(host: &crate::testing::RecordingHost) -> usize {
        host.events()
            .into_iter()
            .filter(|e| matches!(e, Event::RealtimeUpdate(_)))
            .count()
    }

    /// Hold the simulated engine at idle: a fixed, non-zero RPM.
    fn idle(simulator: &EcuSimulator) {
        simulator.set_mode(EngineMode::Idle);
        simulator.tick_engine(Duration::from_secs(2));
    }

    #[tokio::test]
    async fn the_stream_needs_a_definition_and_a_connection() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = std::sync::Arc::new(Backend::for_test());
        let err = session.start_realtime_stream(Some(10)).await.unwrap_err();
        assert_eq!(err.to_string(), "Connection or definition missing");

        *session.demo_mode.lock().await = true;
        let err = session.start_realtime_stream(Some(10)).await.unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded for demo mode");

        let (session, host, _dir) = stream_session().await;
        let err = session.start_realtime_stream(Some(10)).await.unwrap_err();
        assert_eq!(err.to_string(), "Connection or definition missing");
        assert!(session.streaming_task.lock().await.is_none());
        assert_eq!(frames(&host), 0);
    }

    /// Each frame carries the raw channels, the computed ones (including one
    /// that reads a tune constant) and the canonical aliases.
    #[tokio::test]
    async fn each_frame_carries_raw_computed_and_aliased_channels() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        idle(&simulator);
        session.sync_ecu_data().await.unwrap();
        session
            .update_constant("reqFuel".into(), 2.5)
            .await
            .unwrap();

        session.start_realtime_stream(Some(10)).await.unwrap();
        let data = wait_for_event(&host, frame).await;
        session.stop_realtime_stream().await.unwrap();

        let rpm = data["rpm"];
        assert!(rpm > 0.0, "the idling engine's RPM, got {rpm}");
        assert_eq!(data["rpmDoubled"], rpm * 2.0);
        assert_eq!(data["fuelMs"], 25.0, "reqFuel 2.5 ms comes from the tune");
        assert!(data.contains_key("map") && data.contains_key("tps"));

        let stats = session.stream_stats.lock().await.clone();
        assert_eq!(stats.interval_ms, 10);
        assert_ne!(stats.transfer_mode, "Demo");
        assert!(stats.started_at_ms > 0);
    }

    /// A log at 50 or 100 Hz used to get only the stream's own 20 readings a
    /// second. The screen and AutoTune still get those, no more.
    #[tokio::test]
    async fn a_fast_recording_reads_the_ecu_faster_than_the_screen_is_fed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        idle(&simulator);
        {
            let mut logger = session.data_logger.lock().await;
            *logger = DataLogger::new(vec!["rpm".into()]);
            logger.set_sample_rate(50.0);
            logger.start();
        }
        session.start_realtime_stream(Some(200)).await.unwrap();
        wait_for_event(&host, frame).await;
        // Until ten frames, however slow the machine.
        for _ in 0..1000 {
            if frames(&host) >= 10 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        session.stop_realtime_stream().await.unwrap();

        let shown = frames(&host);
        let logged = session.data_logger.lock().await.entry_count();
        assert!(shown >= 10, "{shown} frames");
        assert!(
            logged >= shown * 3,
            "{logged} samples logged over {shown} frames"
        );
    }

    #[tokio::test]
    async fn an_engine_turning_over_is_sent_as_key_on() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        idle(&simulator);

        session.start_realtime_stream(Some(10)).await.unwrap();
        let state = wait_for_event(&host, |e| match e {
            Event::KeyStateChanged(state) => Some(state),
            _ => None,
        })
        .await;
        session.stop_realtime_stream().await.unwrap();
        assert_eq!(state, RpmState::On);
    }

    #[tokio::test]
    async fn a_failed_read_is_sent_as_a_realtime_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        simulator.set_link_dropped(true);

        session.start_realtime_stream(Some(10)).await.unwrap();
        let error = wait_for_event(&host, |e| match e {
            Event::RealtimeError(error) => Some(error),
            _ => None,
        })
        .await;
        session.stop_realtime_stream().await.unwrap();
        assert!(!error.is_empty());
        assert_eq!(frames(&host), 0, "no frame is made up for a failed read");
    }

    /// Stopping ends the frames; starting again replaces the running stream
    /// rather than adding a second one that a later stop would leave behind.
    #[tokio::test]
    async fn restarting_replaces_the_stream_and_stopping_ends_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        idle(&simulator);

        session.start_realtime_stream(Some(10)).await.unwrap();
        session.start_realtime_stream(Some(10)).await.unwrap();
        wait_for_event(&host, frame).await;
        session.stop_realtime_stream().await.unwrap();
        assert!(session.streaming_task.lock().await.is_none());

        tokio::time::sleep(Duration::from_millis(50)).await;
        let after_stop = frames(&host);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(frames(&host), after_stop, "a stream is still running");

        // Stopping with nothing running is fine.
        session.stop_realtime_stream().await.unwrap();
    }

    /// Demo mode whose simulator never connected still streams, from the
    /// built-in generator.
    #[tokio::test]
    async fn demo_mode_without_a_connection_streams_generated_frames() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        *session.demo_mode.lock().await = true;

        session.start_realtime_stream(Some(10)).await.unwrap();
        let data = wait_for_event(&host, frame).await;
        session.stop_realtime_stream().await.unwrap();

        assert!(data.contains_key("rpm"));
        assert!(data.values().all(|v| v.is_finite()));
        assert_eq!(session.stream_stats.lock().await.transfer_mode, "Demo");
    }

    /// Math channels, stored with one that reads another ahead of the one it
    /// reads; evaluation follows the dependency, not the stored order (#127).
    async fn add_math_channels(session: &Backend) {
        let mut channels = session.math_channels.lock().await;
        for (name, expression) in [("quadRpm", "doubleRpm * 2"), ("doubleRpm", "rpm * 2")] {
            let mut channel = UserMathChannel::new(name.into(), "rpm".into(), expression.into());
            channel.compile().unwrap();
            channels.push(channel);
        }
    }

    #[tokio::test]
    async fn frames_carry_math_channels_in_dependency_order() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        idle(&simulator);
        add_math_channels(&session).await;

        session.start_realtime_stream(Some(10)).await.unwrap();
        let data = wait_for_event(&host, frame).await;
        session.stop_realtime_stream().await.unwrap();
        assert_eq!(data["doubleRpm"], data["rpm"] * 2.0);
        assert_eq!(data["quadRpm"], data["rpm"] * 4.0);
    }

    #[tokio::test]
    async fn demo_frames_carry_math_channels_too() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        *session.demo_mode.lock().await = true;
        add_math_channels(&session).await;

        session.start_realtime_stream(Some(10)).await.unwrap();
        let data = wait_for_event(&host, frame).await;
        session.stop_realtime_stream().await.unwrap();
        assert_eq!(data["quadRpm"], data["rpm"] * 4.0);
    }

    /// While another command holds the ECU the stream skips its ticks rather
    /// than waiting, and counts them.
    #[tokio::test]
    async fn ticks_are_skipped_while_the_ecu_is_busy() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = stream_session().await;
        let _simulator = connect_simulator(&session).await;

        session.start_realtime_stream(Some(5)).await.unwrap();
        wait_for_event(&host, frame).await;

        let busy = session.connection.lock().await;
        let before = session.stream_stats.lock().await.ticks_skipped;
        let frames_before = frames(&host);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let skipped = session.stream_stats.lock().await.ticks_skipped - before;
        let frames_while_busy = frames(&host) - frames_before;
        drop(busy);
        session.stop_realtime_stream().await.unwrap();

        assert!(skipped >= 20, "skipped {skipped}");
        assert!(
            frames_while_busy <= 1,
            "{frames_while_busy} frames while busy"
        );
    }

    /// The logger gets the channels it records, in its order; a missing or
    /// non-finite value is logged as 0 because the log goes to the UI as JSON.
    #[tokio::test]
    async fn the_logger_records_its_channels_in_order() {
        let session = Backend::for_test();
        {
            let mut logger = session.data_logger.lock().await;
            *logger = DataLogger::new(vec!["rpm".into(), "missing".into(), "broken".into()]);
            logger.start();
        }
        let data = HashMap::from([("rpm".to_string(), 900.0), ("broken".to_string(), f64::NAN)]);
        super::feed_data_logger(&session, &data).await;

        let logger = session.data_logger.lock().await;
        let rows: Vec<_> = logger.entries().map(|e| e.values.clone()).collect();
        assert_eq!(rows, vec![vec![900.0, 0.0, 0.0]]);
    }

    #[tokio::test]
    async fn the_logger_is_not_fed_when_it_is_not_recording() {
        let session = Backend::for_test();
        *session.data_logger.lock().await = DataLogger::new(vec!["rpm".into()]);
        super::feed_data_logger(&session, &HashMap::from([("rpm".to_string(), 900.0)])).await;
        assert_eq!(session.data_logger.lock().await.entries().count(), 0);
    }
}

#[cfg(test)]
mod autotune_feed_tests {
    use super::feed_autotune_data;
    use crate::state::{AutoTuneConfig, AutoTuneLoadSource};
    use crate::Backend;
    use libretune_core::autotune::{AutoTuneFilters, AutoTuneState, TuneTableKind};
    use std::collections::HashMap;

    /// A running VE session on a 3x3 table: rpm 500/3500/6500, load 20/60/100.
    /// `max_y_axis` 50 lets a test see which value was used as the load.
    async fn running(load_source: AutoTuneLoadSource) -> Backend {
        let session = Backend::for_test();
        *session.autotune_config.lock().await = Some(AutoTuneConfig {
            table_name: "veTable1Tbl".into(),
            definition_signature: String::new(),
            secondary_table_name: None,
            settings: Default::default(),
            filters: AutoTuneFilters {
                max_y_axis: Some("50".into()),
                ..Default::default()
            },
            authority_limits: Default::default(),
            load_source,
            x_bins: vec![500.0, 3500.0, 6500.0],
            y_bins: vec![20.0, 60.0, 100.0],
            secondary_x_bins: None,
            secondary_y_bins: None,
            last_tps: None,
            last_timestamp_ms: None,
            reference_tables: Default::default(),
            strict_lambda_match: false,
            afr_channel: None,
            table_kind: TuneTableKind::Ve,
        });
        session.autotune_state.lock().await.start();
        session
    }

    /// A warm engine at 3500 rpm, 40 kPa, 30% throttle, on 14.0 AFR.
    fn tick(extra: &[(&str, f64)], without: &[&str]) -> HashMap<String, f64> {
        let mut data: HashMap<String, f64> = [
            ("rpm", 3500.0),
            ("map", 40.0),
            ("clt", 180.0),
            ("tps", 30.0),
            ("afr", 14.0),
            ("ve", 80.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        for name in without {
            data.remove(*name);
        }
        data.extend(extra.iter().map(|(k, v)| (k.to_string(), *v)));
        data
    }

    /// Samples the state was given, whether its filters kept them or not.
    fn fed(state: &AutoTuneState) -> u64 {
        state.total_samples() + state.rejection_counts().iter().map(|(_, n)| n).sum::<u64>()
    }

    fn rejected_for(state: &AutoTuneState, reason: &str) -> bool {
        state.rejection_counts().iter().any(|(r, _)| *r == reason)
    }

    #[tokio::test]
    async fn a_complete_sample_is_fed() {
        let session = running(AutoTuneLoadSource::Map).await;
        feed_autotune_data(&session, &tick(&[], &[]), 0).await;
        let state = session.autotune_state.lock().await;
        assert_eq!(fed(&state), 1);
        assert_eq!(state.total_samples(), 1, "{:?}", state.rejection_counts());
    }

    #[tokio::test]
    async fn nothing_is_fed_when_autotune_is_not_running() {
        let session = running(AutoTuneLoadSource::Map).await;
        session.autotune_state.lock().await.is_running = false;
        feed_autotune_data(&session, &tick(&[], &[]), 0).await;
        session.autotune_state.lock().await.is_running = true;
        assert_eq!(fed(&*session.autotune_state.lock().await), 0);

        let session = Backend::for_test();
        session.autotune_state.lock().await.start();
        feed_autotune_data(&session, &tick(&[], &[]), 0).await;
        assert_eq!(fed(&*session.autotune_state.lock().await), 0, "no config");
    }

    /// The definition's own filters are asked of the raw channels: a sample
    /// with Speeduino's accel bit set in `engine` is left out under the
    /// filter's label; one without it is kept; switched off, it keeps all.
    #[tokio::test]
    async fn the_definitions_filters_leave_out_samples_under_their_label() {
        use libretune_core::autotune::declared_filters::{DeclaredFilterSpec, DeclaredOp};
        let accel = |enabled| DeclaredFilterSpec {
            name: "accelFilter".into(),
            label: "Accel Flag".into(),
            channel: "engine".into(),
            operator: DeclaredOp::BitwiseAnd,
            value: 16.0,
            enabled,
            adjustable: false,
        };
        for (enabled, engine, kept) in [(true, 24.0, false), (true, 1.0, true), (false, 24.0, true)]
        {
            let session = running(AutoTuneLoadSource::Map).await;
            if let Some(config) = session.autotune_config.lock().await.as_mut() {
                config.filters.declared = vec![accel(enabled)];
            }
            feed_autotune_data(&session, &tick(&[("engine", engine)], &[]), 0).await;
            let state = session.autotune_state.lock().await;
            assert_eq!(fed(&state), 1);
            assert_eq!(state.total_samples() == 1, kept, "{enabled} {engine}");
            assert_eq!(
                rejected_for(&state, "Accel Flag"),
                !kept,
                "{enabled} {engine}"
            );
        }
    }

    /// A missing reading is not a zero: AFR, VE, and MAP on a speed-density
    /// tune each drop the sample, as does a reading that is not a number.
    #[tokio::test]
    async fn a_sample_missing_a_reading_it_needs_is_dropped() {
        for without in ["afr", "ve", "map"] {
            let session = running(AutoTuneLoadSource::Map).await;
            feed_autotune_data(&session, &tick(&[], &[without]), 0).await;
            assert_eq!(fed(&*session.autotune_state.lock().await), 0, "{without}");
        }
        let session = running(AutoTuneLoadSource::Map).await;
        feed_autotune_data(&session, &tick(&[("clt", f64::NAN)], &[]), 0).await;
        assert_eq!(fed(&*session.autotune_state.lock().await), 0, "NaN");
    }

    /// The load follows the session's load source: MAP (40), throttle (30),
    /// or airflow when the ECU reports it, MAP otherwise. With `max_y_axis` 50
    /// only a load of 60 is rejected.
    #[tokio::test]
    async fn the_load_follows_the_load_source() {
        let cases = [
            (AutoTuneLoadSource::Map, vec![("map", 60.0)], vec![], true),
            (AutoTuneLoadSource::Map, vec![("tps", 60.0)], vec![], false),
            (AutoTuneLoadSource::Tps, vec![("tps", 60.0)], vec![], true),
            (AutoTuneLoadSource::Tps, vec![("map", 60.0)], vec![], false),
            // A throttle-load tune does not need MAP at all.
            (AutoTuneLoadSource::Tps, vec![], vec!["map"], false),
            (AutoTuneLoadSource::Maf, vec![("maf", 60.0)], vec![], true),
            (
                AutoTuneLoadSource::Maf,
                vec![("maf", 0.0), ("map", 60.0)],
                vec![],
                true,
            ),
        ];
        for (source, extra, without, rejected) in cases {
            let session = running(source).await;
            feed_autotune_data(&session, &tick(&extra, &without), 0).await;
            let state = session.autotune_state.lock().await;
            assert_eq!(fed(&state), 1, "{source:?} {extra:?}");
            assert_eq!(
                rejected_for(&state, "load above max_y_axis"),
                rejected,
                "{source:?} {extra:?}"
            );
        }
    }

    /// The throttle rate comes from successive samples: 30% to 60% in 100 ms
    /// is 300 %/s, past the default 50 %/s limit.
    #[tokio::test]
    async fn the_throttle_rate_is_measured_between_samples() {
        let session = running(AutoTuneLoadSource::Map).await;
        feed_autotune_data(&session, &tick(&[], &[]), 1_000).await;
        feed_autotune_data(&session, &tick(&[("tps", 60.0)], &[]), 1_100).await;
        let state = session.autotune_state.lock().await;
        assert!(rejected_for(&state, "tps_rate above max_tps_rate"));
        drop(state);
        let config = session.autotune_config.lock().await;
        let config = config.as_ref().unwrap();
        assert_eq!(config.last_tps, Some(60.0));
        assert_eq!(config.last_timestamp_ms, Some(1_100));
    }

    /// Only a boolean channel says accel enrichment is on; Speeduino's
    /// `accelEnrich` is an amount where 100 means none.
    #[tokio::test]
    async fn accel_enrichment_and_fuel_cut_come_from_their_flags() {
        for (flag, reason) in [
            ("tpsaccaen", "accel enrichment active"),
            ("DFCOOn", "overrun fuel cut"),
        ] {
            let session = running(AutoTuneLoadSource::Map).await;
            feed_autotune_data(&session, &tick(&[(flag, 1.0)], &[]), 0).await;
            assert!(
                rejected_for(&*session.autotune_state.lock().await, reason),
                "{flag}"
            );
        }
        let session = running(AutoTuneLoadSource::Map).await;
        feed_autotune_data(&session, &tick(&[("accelEnrich", 100.0)], &[]), 0).await;
        assert_eq!(session.autotune_state.lock().await.total_samples(), 1);
    }

    /// The second table gets the same sample when the session has one.
    #[tokio::test]
    async fn the_secondary_table_is_fed_too() {
        let session = running(AutoTuneLoadSource::Map).await;
        {
            let mut config = session.autotune_config.lock().await;
            let config = config.as_mut().unwrap();
            config.secondary_x_bins = Some(vec![500.0, 3500.0, 6500.0]);
            config.secondary_y_bins = Some(vec![20.0, 60.0, 100.0]);
        }
        session.autotune_secondary_state.lock().await.start();
        feed_autotune_data(&session, &tick(&[], &[]), 0).await;
        assert_eq!(fed(&*session.autotune_state.lock().await), 1);
        assert_eq!(fed(&*session.autotune_secondary_state.lock().await), 1);
    }

    /// A per-cylinder trim session is corrected from its cylinder's sensor:
    /// without that reading its own table gets nothing, while the secondary
    /// (a VE table) still gets the engine's sample.
    #[tokio::test]
    async fn a_trim_session_needs_its_cylinders_reading() {
        let session = running(AutoTuneLoadSource::Map).await;
        {
            let mut config = session.autotune_config.lock().await;
            let config = config.as_mut().unwrap();
            config.afr_channel = Some("afr3".into());
            config.table_kind = TuneTableKind::FuelTrim {
                min: -12.7,
                max: 12.7,
            };
            config.secondary_x_bins = Some(vec![500.0, 3500.0, 6500.0]);
            config.secondary_y_bins = Some(vec![20.0, 60.0, 100.0]);
        }
        session.autotune_secondary_state.lock().await.start();

        feed_autotune_data(&session, &tick(&[], &["ve"]), 0).await;
        assert_eq!(fed(&*session.autotune_state.lock().await), 0);
        assert_eq!(fed(&*session.autotune_secondary_state.lock().await), 1);

        feed_autotune_data(&session, &tick(&[("afr3", 15.0)], &["afr", "ve"]), 100).await;
        assert_eq!(fed(&*session.autotune_state.lock().await), 1);
    }
}
