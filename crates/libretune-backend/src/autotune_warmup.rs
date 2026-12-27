//! AutoTune for the warm-up curve (core `autotune::warmup`): which curve,
//! target and channels the definition names for it, a session fed live or
//! from a log, and its changes taken into the curve as one step of the
//! change history. Nothing is written before that, and nothing is burned.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use libretune_core::autotune::declared_filters::{first_rejecting, DeclaredFilterSpec};
use libretune_core::autotune::warmup::{
    Curve, Report, Sample, Settings, TargetOffset, Used, Warmup,
};
use libretune_core::datalog::view::{read_log_channels, read_log_columns};
use libretune_core::ini::{Constant, DataType, EcuDefinition, OutputChannel};
use serde::Serialize;

use crate::autotune_setup::reads_celsius;
use crate::curve_ops::CurveData;
use crate::realtime_stream::{apply_channel_aliases, channel_candidates};
use crate::start_autotune::{read_table_axes, read_table_z_values};
use crate::string_context::{numeric_context_from_tune_def, referenced_identifiers};
use crate::{Backend, BackendResult};

/// Channels that say the injectors are off, or that fuel is being added for
/// the throttle: whichever the ECU has.
const FUEL_CUT: &[&str] = &["DFCOOn", "dfco", "dfcoActive"];
const ACCEL: &[&str] = &["accelEnrichActive", "tpsaccaen", "mapaccaen"];
/// The after-start enrichment, as a factor or %.
const AFTER_START: &[&str] = &["running_postCrankingFuelCorrection", "ASECurr"];

/// Computed channels name each other; no definition nests them deeper.
const NESTED: usize = 6;

/// The stretches a log is cut into to show where its samples came from.
const STRIP_STRETCHES: usize = 300;

/// What the definition lets this do, for the tab before anything ran.
#[derive(Clone, Serialize)]
pub struct WarmupInfo {
    /// The curve as the tune has it; `None` when the definition names none.
    pub curve: Option<CurveData>,
    /// Why it can't be tuned, in the user's words.
    pub problem: Option<String>,
    /// The definition's own settings to start from.
    pub defaults: Settings,
    /// The definition has offsets that aim richer when cold.
    pub has_offsets: bool,
}

/// A warm-up as it stands: a log's, or the engine's so far.
#[derive(Debug, Clone, Serialize)]
pub struct WarmupRun {
    /// The log it came from; `None` for the engine.
    pub log: Option<String>,
    /// Still watching the engine.
    pub running: bool,
    pub report: Report,
    pub settings: Settings,
    /// How long it has watched, s.
    pub seconds: f64,
    /// Stretches of a log and what they were used for, in order.
    pub strip: Vec<Stretch>,
}

/// Part of a log, all of one length: the coolant there, and whether most of
/// it was used for the curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stretch {
    pub coolant: Option<f64>,
    pub used: bool,
}

/// A session: what feeds it, and what it has learnt.
pub(crate) struct Session {
    log: Option<String>,
    running: bool,
    curve_name: String,
    reader: Reader,
    warmup: Warmup,
    started_ms: Option<u64>,
    seconds: f64,
    strip: Vec<Stretch>,
}

impl Session {
    fn run(&self) -> WarmupRun {
        WarmupRun {
            log: self.log.clone(),
            running: self.running,
            report: self.warmup.report(),
            settings: self.warmup.settings().clone(),
            seconds: self.seconds,
            strip: self.strip.clone(),
        }
    }
}

/// The target table, and the channels it is read by.
#[derive(Clone)]
struct Target {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<Vec<f64>>,
    x_channel: Vec<String>,
    y_channel: Vec<String>,
}

impl Target {
    fn at(&self, data: &HashMap<String, f64>) -> Option<f64> {
        let (x, y) = (first(data, &self.x_channel)?, first(data, &self.y_channel)?);
        let row: Option<Vec<f64>> = self
            .z
            .iter()
            .map(|r| libretune_core::curve_plot::value_at_x(&self.x, r, x))
            .collect();
        libretune_core::curve_plot::value_at_x(&self.y, &row?, y).filter(|v| *v > 0.1)
    }
}

/// How a sample is read out of an ECU's channels.
#[derive(Clone)]
struct Reader {
    rpm: Vec<String>,
    coolant: Vec<String>,
    mixture: Vec<String>,
    tps: Vec<String>,
    enrichment: Vec<String>,
    closed_loop: Vec<String>,
    after_start: Vec<String>,
    fuel_cut: Vec<String>,
    accel: Vec<String>,
    target: Option<Target>,
    /// The ECU's own idea of the target, for when the table can't be read.
    reported_target: Vec<String>,
    offset: TargetOffset,
    filters: Vec<DeclaredFilterSpec>,
    /// Computed channels among those, what they need first; a log has only
    /// what they are computed from.
    computed: Vec<(String, OutputChannel)>,
    endianness: libretune_core::ini::Endianness,
    /// Settings of the tune those are computed with.
    constants: HashMap<String, f64>,
    /// The name a log may have a channel under, by channel.
    labels: HashMap<String, String>,
}

fn first(data: &HashMap<String, f64>, names: &[String]) -> Option<f64> {
    names
        .iter()
        .find_map(|n| data.get(n))
        .copied()
        .filter(|v| v.is_finite())
}

/// `named` first, then the usual names for `role`.
fn names(named: &[&str], role: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in named
        .iter()
        .copied()
        .chain(channel_candidates(role).iter().copied())
    {
        if !n.trim().is_empty() && !out.iter().any(|o| o == n.trim()) {
            out.push(n.trim().to_string());
        }
    }
    out
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

impl Reader {
    /// Every channel it looks at.
    fn wanted(&self) -> HashSet<String> {
        let mut out: HashSet<String> = [
            &self.rpm,
            &self.coolant,
            &self.mixture,
            &self.tps,
            &self.enrichment,
            &self.closed_loop,
            &self.after_start,
            &self.fuel_cut,
            &self.accel,
            &self.reported_target,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        if let Some(t) = &self.target {
            out.extend(t.x_channel.iter().chain(&t.y_channel).cloned());
        }
        out.extend(self.filters.iter().map(|f| f.channel.clone()));
        out
    }

    /// Finds the computed channels among the wanted ones, and what they are
    /// computed from.
    fn resolve(&mut self, def: &EcuDefinition, constants: &HashMap<String, f64>) {
        let mut wanted: Vec<String> = self.wanted().into_iter().collect();
        wanted.sort();
        for _ in 0..NESTED {
            let mut more = Vec::new();
            for name in &wanted {
                if self.computed.iter().any(|(n, _)| n == name) {
                    continue;
                }
                let Some(ch) = def.output_channels.get(name) else {
                    if let Some(v) = constants.get(name) {
                        self.constants.insert(name.clone(), *v);
                    }
                    continue;
                };
                if let (true, Some(e)) = (ch.is_computed(), &ch.expression) {
                    more.extend(referenced_identifiers(e));
                    self.computed.push((name.clone(), ch.clone()));
                }
            }
            if more.is_empty() {
                break;
            }
            wanted = more;
            wanted.sort();
            wanted.dedup();
        }
        // The deepest were found last and are needed first.
        self.computed.reverse();
    }

    /// The names to read from a log that has `all`: each channel under its
    /// own name or its label, and what it becomes.
    fn columns(&self, all: &[String]) -> Vec<(String, String)> {
        let mut wanted = self.wanted();
        for (_, ch) in &self.computed {
            wanted.extend(referenced_identifiers(
                ch.expression.as_deref().unwrap_or(""),
            ));
        }
        let mut wanted: Vec<String> = wanted.into_iter().collect();
        wanted.sort();
        wanted
            .into_iter()
            .filter_map(|n| {
                let has = |name: &String| all.iter().any(|a| a == name);
                if has(&n) {
                    Some((n.clone(), n))
                } else {
                    let label = self.labels.get(&n).filter(|l| has(l))?;
                    Some((label.clone(), n))
                }
            })
            .collect()
    }

    fn sample(
        &self,
        data: &mut HashMap<String, f64>,
        time_s: f64,
        richer_when_cold: bool,
    ) -> Option<Sample> {
        if self.computed.iter().any(|(n, _)| !data.contains_key(n)) {
            for (name, v) in &self.constants {
                data.entry(name.clone()).or_insert(*v);
            }
            // Twice, for one that another found later needs.
            for _ in 0..2 {
                for (name, ch) in &self.computed {
                    let known = ch
                        .expression
                        .as_deref()
                        .map(referenced_identifiers)
                        .is_some_and(|ids| ids.iter().all(|i| data.contains_key(i)));
                    if known && !data.contains_key(name) {
                        if let Some(v) = ch.parse_with_context(&[], self.endianness, data) {
                            data.insert(name.clone(), v);
                        }
                    }
                }
            }
        }
        apply_channel_aliases(data);
        let coolant = first(data, &self.coolant)?;
        let flag = |names: &[String]| first(data, names).map(|v| v > 0.5);
        let target = match self.target.as_ref().and_then(|t| t.at(data)) {
            Some(t) if richer_when_cold => self.offset.apply(t, coolant),
            Some(t) => libretune_core::autotune::normalise_to_afr(t),
            // The ECU's own has its offsets in it.
            None => libretune_core::autotune::normalise_to_afr(first(data, &self.reported_target)?),
        };
        Some(Sample {
            time_s,
            rpm: first(data, &self.rpm)?,
            coolant,
            mixture: first(data, &self.mixture)?,
            target,
            tps: first(data, &self.tps),
            enrichment: first(data, &self.enrichment),
            closed_loop: first(data, &self.closed_loop),
            after_start: first(data, &self.after_start),
            fuel_cut: flag(&self.fuel_cut),
            accel: flag(&self.accel),
            declared: first_rejecting(&self.filters, data).map(|f| f.reason().to_string()),
        })
    }
}

/// The smallest step a constant can take.
fn step_of(c: &Constant) -> f64 {
    match c.data_type {
        DataType::F32 | DataType::F64 => 10f64.powi(-i32::from(c.digits)),
        _ => c.scale.abs(),
    }
}

const NOT_OFFERED: &str = "This ECU's definition doesn't say which curve and channels \
                           warm-up tuning works with.";

impl Backend {
    /// The curve warm-up tuning works on here, or why there is none.
    pub async fn warmup_info(&self) -> WarmupInfo {
        let (named, has_offsets, celsius) = {
            let def = self.definition.lock().await;
            let config = def.as_ref().and_then(|d| d.wue_analyze.as_ref());
            (
                config
                    .map(|c| c.wue_curve_name.clone())
                    .filter(|n| !n.is_empty()),
                config.zip(def.as_ref()).is_some_and(|(c, d)| {
                    d.get_curve_by_name_or_map(&c.afr_temp_comp_curve).is_some()
                }),
                def.as_ref().is_none_or(reads_celsius),
            )
        };
        let mut info = WarmupInfo {
            curve: None,
            problem: None,
            defaults: Settings::for_units(celsius),
            has_offsets,
        };
        match named {
            None => info.problem = Some(NOT_OFFERED.into()),
            Some(name) => match self.get_curve_data(name).await {
                Ok(curve) => {
                    info.defaults = Settings::for_units(in_celsius(&curve, celsius));
                    info.curve = Some(curve);
                }
                Err(e) => info.problem = Some(e.to_string()),
            },
        }
        info
    }

    async fn warmup_session(
        &self,
        log: Option<String>,
        settings: Settings,
    ) -> BackendResult<Session> {
        let config = {
            let def = self.definition.lock().await;
            def.as_ref()
                .and_then(|d| d.wue_analyze.clone())
                .filter(|c| !c.wue_curve_name.is_empty())
                .ok_or(NOT_OFFERED)?
        };
        let shown = self.get_curve_data(config.wue_curve_name.clone()).await?;
        let offset = if config.afr_temp_comp_curve.is_empty() {
            None
        } else {
            self.get_curve_data(config.afr_temp_comp_curve.clone())
                .await
                .ok()
        };
        let constants = {
            let def = self.definition.lock().await;
            let tune = self.current_tune.lock().await;
            numeric_context_from_tune_def(tune.as_ref(), def.as_ref())
        };
        let def = self.definition.lock().await;
        let cache = self.tune_cache.lock().await;
        let def = def.as_ref().ok_or("Definition not loaded")?;
        let curve_def = def
            .get_curve_by_name_or_map(&config.wue_curve_name)
            .ok_or(NOT_OFFERED)?;
        let y = def
            .constants
            .get(&curve_def.y_bins)
            .ok_or_else(|| format!("Constant {} not found", curve_def.y_bins))?;
        let curve = Curve {
            percent: Curve::is_percent(
                &shown.y_format.units,
                &shown.y_bins,
                config.wue_percent_offset,
            ),
            temps: shown.x_bins,
            values: shown.y_bins,
            step: step_of(y),
            min: shown.y_format.min,
            max: shown.y_format.max,
            offset: config.wue_percent_offset,
        };
        let warmup = Warmup::new(curve, settings).ok_or_else(|| {
            format!(
                "{} can't be tuned: its temperatures have to rise and its values be above 0.",
                shown.title
            )
        })?;

        let target = def
            .get_table_by_name_or_map(&config.target_table_name)
            .and_then(|t| {
                let (x, y) = read_table_axes(def, cache.as_ref(), t)?;
                let z = read_table_z_values(def, cache.as_ref(), &t.map, t.x_size, t.y_size)?;
                Some(Target {
                    x,
                    y,
                    z,
                    x_channel: names(&[t.x_output_channel.as_deref().unwrap_or("")], "rpm"),
                    y_channel: match t.y_output_channel.as_deref() {
                        Some(c) => vec![c.to_string()],
                        None => names(&[], "map"),
                    },
                })
            });
        let mut reader = Reader {
            rpm: names(&["rpm"], "rpm"),
            coolant: names(
                &[
                    shown.x_output_channel.as_deref().unwrap_or(""),
                    &config.coolant_channel,
                    "coolant",
                ],
                "coolant",
            ),
            mixture: {
                let mut m = names(&[&config.lambda_channel], "afr");
                m.extend(names(&["lambda"], "lambda"));
                m
            },
            tps: names(&["tps"], "tps"),
            enrichment: names(&[&config.wue_channel], ""),
            closed_loop: names(&[&config.ego_correction_channel], ""),
            after_start: owned(AFTER_START),
            fuel_cut: owned(FUEL_CUT),
            accel: owned(ACCEL),
            target,
            reported_target: names(&["afrTarget", "targetLambda", "lambdaTarget"], "afrTarget"),
            offset: offset
                .map(|o| TargetOffset {
                    temps: o.x_bins,
                    offsets: o.y_bins,
                })
                .unwrap_or_default(),
            filters: config
                .filters
                .iter()
                .filter_map(DeclaredFilterSpec::from_definition)
                .collect(),
            computed: Vec::new(),
            endianness: def.endianness,
            constants: HashMap::new(),
            labels: def
                .datalog_entries
                .iter()
                .filter(|e| !e.label.trim().is_empty())
                .map(|e| (e.channel.clone(), e.label.clone()))
                .collect(),
        };
        reader.resolve(def, &constants);
        Ok(Session {
            log,
            running: false,
            curve_name: config.wue_curve_name,
            reader,
            warmup,
            started_ms: None,
            seconds: 0.,
            strip: Vec::new(),
        })
    }

    /// Runs the log at `path` through warm-up tuning, in place of what was
    /// there.
    pub async fn warmup_from_log(
        &self,
        path: String,
        settings: Settings,
    ) -> BackendResult<WarmupRun> {
        if self.warmup.lock().await.as_ref().is_some_and(|s| s.running) {
            return Err("Stop watching the engine first".to_string().into());
        }
        let session = self.warmup_session(Some(path.clone()), settings).await?;
        let session = tokio::task::spawn_blocking(move || run_log(Path::new(&path), session))
            .await
            .map_err(|e| e.to_string())??;
        let run = session.run();
        *self.warmup.lock().await = Some(session);
        Ok(run)
    }

    /// Starts watching the engine warm up. Only watches: nothing is written.
    pub async fn start_warmup(&self, settings: Settings) -> BackendResult<WarmupRun> {
        if self.warmup.lock().await.as_ref().is_some_and(|s| s.running) {
            return Err("Already watching the engine".to_string().into());
        }
        let connected = self.connection.lock().await.is_some();
        if !connected && !*self.demo_mode.lock().await {
            return Err("Connect to the ECU first".to_string().into());
        }
        let mut session = self.warmup_session(None, settings).await?;
        session.running = true;
        let run = session.run();
        *self.warmup.lock().await = Some(session);
        Ok(run)
    }

    /// Stops watching; what it learnt stays for the review.
    pub async fn stop_warmup(&self) -> Option<WarmupRun> {
        let mut warmup = self.warmup.lock().await;
        let session = warmup.as_mut()?;
        session.running = false;
        Some(session.run())
    }

    /// The warm-up as it stands.
    pub async fn warmup_run(&self) -> Option<WarmupRun> {
        self.warmup.lock().await.as_ref().map(Session::run)
    }

    /// Lets it go.
    pub async fn discard_warmup(&self) {
        *self.warmup.lock().await = None;
    }

    /// Takes the changes at `points` into the curve: written to the ECU (or
    /// the tune, offline) as one step of the change history, never burned.
    /// The warm-up is done with then: its other changes were worked out
    /// against the curve as it was. Returns how many were taken.
    pub async fn accept_warmup_changes(&self, points: Vec<usize>) -> BackendResult<usize> {
        use libretune_core::tune::history::Source;
        let (name, before, report) = {
            let warmup = self.warmup.lock().await;
            let session = warmup.as_ref().ok_or("There are no changes to take")?;
            if session.running {
                return Err("Stop watching the engine before taking its changes"
                    .to_string()
                    .into());
            }
            (
                session.curve_name.clone(),
                session.warmup.curve().clone(),
                session.warmup.report(),
            )
        };
        let now = self.get_curve_data(name.clone()).await?;
        let same = |a: &[f64], b: &[f64]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
        };
        if !same(&now.x_bins, &before.temps) || !same(&now.y_bins, &before.values) {
            return Err(
                "The curve has changed since: run the log again, or watch another warm-up"
                    .to_string()
                    .into(),
            );
        }
        let mut values = before.values;
        let mut taken = 0;
        for i in points.into_iter().collect::<HashSet<_>>() {
            if let Some(p) = report.points.get(i).filter(|p| p.changes()) {
                values[i] = p.suggested;
                taken += 1;
            }
        }
        if taken == 0 {
            return Ok(0);
        }
        let twin = self.warmup_curve_twin(&name, &values).await;
        self.record_history(Source::You).await;
        let mut written = self.update_curve_data(name, Some(values), None).await;
        if let (Ok(()), Some((twin, values))) = (&written, twin) {
            written = self.update_constant_array(twin, values).await;
        }
        self.record_history(Source::AutoTune).await;
        written?;
        *self.warmup.lock().await = None;
        self.host.emit(crate::events::Event::TuneLoaded(
            crate::events::TuneSource::AutoTune,
        ));
        Ok(taken)
    }

    /// Newer rusEFI definitions give the curve a second name in the same
    /// memory, in %, for this only; the settings page and the tune file know
    /// it by the first. That name, and `values` as it has them.
    async fn warmup_curve_twin(&self, curve: &str, values: &[f64]) -> Option<(String, Vec<f64>)> {
        let def = self.definition.lock().await;
        let def = def.as_ref()?;
        let own = def
            .constants
            .get(&def.get_curve_by_name_or_map(curve)?.y_bins)?;
        let twin = def
            .constants
            .values()
            .filter(|c| {
                c.name != own.name
                    && !own.is_pc_variable
                    && !c.is_pc_variable
                    && (c.page, c.offset) == (own.page, own.offset)
                    && c.data_type == own.data_type
                    && c.shape.element_count() == own.shape.element_count()
            })
            .min_by(|a, b| a.name.cmp(&b.name))?;
        let values = values
            .iter()
            .map(|v| twin.raw_to_display(own.display_to_raw(*v)))
            .collect();
        Some((twin.name.clone(), values))
    }
}

/// The curve's own unit, or the definition's when it doesn't say.
fn in_celsius(curve: &CurveData, otherwise: bool) -> bool {
    let units = curve.x_format.units.to_lowercase();
    match (units.contains('f'), units.contains('c')) {
        (true, false) => false,
        (false, true) => true,
        _ => otherwise,
    }
}

fn run_log(path: &Path, mut session: Session) -> Result<Session, String> {
    let unread = |e: std::io::Error| format!("The log couldn't be read: {e}");
    let all: Vec<String> = read_log_channels(path)
        .map_err(unread)?
        .into_iter()
        .map(|c| c.name)
        .collect();
    let columns = session.reader.columns(&all);
    let read: Vec<String> = columns.iter().map(|(from, _)| from.clone()).collect();
    let log = read_log_columns(path, &read).map_err(unread)?;
    let n = log.time_s.len();
    if n == 0 {
        return Err("The log has no samples.".into());
    }
    let richer = session.warmup.settings().richer_when_cold;
    let mut data = HashMap::with_capacity(columns.len() * 2);
    let mut read_any = false;
    let per = n.div_ceil(STRIP_STRETCHES).max(1);
    let (mut used, mut coolant) = (0usize, None);
    for i in 0..n {
        data.clear();
        for ((_, name), (_, values)) in columns.iter().zip(&log.columns) {
            if let Some(v) = values.get(i) {
                data.insert(name.clone(), f64::from(*v));
            }
        }
        if let Some(sample) = session.reader.sample(&mut data, log.time_s[i], richer) {
            read_any = true;
            coolant = Some(sample.coolant);
            if matches!(session.warmup.feed(&sample), Ok(Used::Point(_))) {
                used += 1;
            }
        }
        if (i + 1) % per == 0 || i + 1 == n {
            session.strip.push(Stretch {
                coolant,
                used: used * 2 > per,
            });
            (used, coolant) = (0, None);
        }
    }
    if !read_any {
        return Err(missing(&session.reader, &columns));
    }
    session.seconds = log.time_s[n - 1] - log.time_s[0];
    Ok(session)
}

/// What a log no sample could be read from lacks.
fn missing(reader: &Reader, columns: &[(String, String)]) -> String {
    let lacks = |names: &[String]| !names.iter().any(|n| columns.iter().any(|(_, c)| c == n));
    let what: Vec<&str> = [
        ("RPM", &reader.rpm),
        ("coolant temperature", &reader.coolant),
        ("AFR or lambda", &reader.mixture),
    ]
    .into_iter()
    .filter(|(_, names)| lacks(names))
    .map(|(what, _)| what)
    .collect();
    if what.is_empty() {
        "The log is missing a reading this needs: the load, or the mixture target.".into()
    } else {
        format!(
            "The log is missing a reading this needs: {}.",
            what.join(", ")
        )
    }
}

/// A realtime sample, for a session watching the engine.
pub(crate) async fn feed(backend: &Backend, data: &HashMap<String, f64>, now_ms: u64) {
    let mut warmup = backend.warmup.lock().await;
    let Some(session) = warmup.as_mut().filter(|s| s.running) else {
        return;
    };
    let started = *session.started_ms.get_or_insert(now_ms);
    let time_s = now_ms.saturating_sub(started) as f64 / 1000.;
    session.seconds = time_s;
    let richer = session.warmup.settings().richer_when_cold;
    let mut data = data.clone();
    if let Some(sample) = session.reader.sample(&mut data, time_s, richer) {
        let _ = session.warmup.feed(&sample);
    }
}

#[cfg(test)]
mod tests {
    use super::{feed, WarmupRun, NOT_OFFERED};
    use crate::test_fixtures::{
        autotune_page, autotune_session, autotune_session_with, ecu_page, AUTOTUNE_INI, INI_SYMBOLS,
    };
    use libretune_core::autotune::warmup::Outcome;
    use std::collections::HashMap;
    use std::fmt::Write as _;

    /// [`AUTOTUNE_INI`] with the warm-up curve's temperatures (5 °C apart
    /// from 0), its curves and `[WueAnalyze]`, as Speeduino writes them.
    fn ini() -> String {
        AUTOTUNE_INI
            .replace(
                "algorithm = bits",
                "wueBins = array, U08, 66, [10], \"C\", 1, 0, 0, 200, 0\n\
                 wueTwin = array, U08, 40, [10], \"ratio\", 0.01, 0, 0, 2.55, 2\n\
                 algorithm = bits",
            )
            .replace(
                "[Datalog]",
                "warmupEnrich = scalar, U08, 11, \"%\", 1, 0\n\
                 egoRaw = scalar, U08, 12, \"%\", 1, 0\n\
                 ego = { egoRaw + 0 }\n\n\
                 [Datalog]\nentry = coolant, \"CLT\", int, \"%d\"\n\
                 entry = warmupEnrich, \"Gwarm\", int, \"%d\"",
            )
            + "\n[CurveEditor]\n\
               curve = warmup_curve, \"Warm-up\"\n  xBins = wueBins, coolant\n  yBins = wueRates\n  yBins = recommended\n\
               [WueAnalyze]\n\
               wueAnalyzeMap = warmup_curve, none, afrTable1Tbl, afr, coolant, warmupEnrich, ego\n\
               filter = maxTPS, \"Max TPS\", tps, >, 15, true\n"
    }

    const TEMPS: [u8; 10] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90];

    fn page() -> Vec<u8> {
        let mut page = autotune_page();
        page[66..76].copy_from_slice(&TEMPS);
        page
    }

    fn enrichment(coolant: f64) -> f64 {
        let y = [180., 170., 160., 150., 140., 130., 120., 110., 105., 100.];
        libretune_core::curve_plot::value_at_x(&TEMPS.map(f64::from), &y, coolant).unwrap()
    }

    /// A warm-up from 10 °C, 10 samples a second and a degree every 4 s,
    /// 10 % lean until it is warm.
    fn rows() -> Vec<(f64, f64, f64)> {
        (0..3600)
            .map(|i| {
                let t = i as f64 * 0.1;
                let coolant = (10. + t / 4.).min(90.);
                let lean = if coolant < 70. { 1.1 } else { 1. };
                (
                    t,
                    coolant,
                    14.7 * lean + if i % 2 == 0 { 0.05 } else { -0.05 },
                )
            })
            .collect()
    }

    /// As a log other software wrote: by the definition's labels.
    fn write_log(dir: &std::path::Path) -> String {
        let mut csv = String::from("Time,RPM,MAP,AFR,CLT,tps,Gwarm,egoRaw\n");
        for (t, coolant, afr) in rows() {
            let given = enrichment(coolant);
            writeln!(csv, "{t:.1},1100,60,{afr:.2},{coolant:.2},2,{given:.1},100").unwrap();
        }
        let path = dir.join("warm-up.csv");
        std::fs::write(&path, csv).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn check(run: &WarmupRun) {
        let p = &run.report.points;
        assert_eq!(p.len(), 10);
        assert_eq!(p[0].outcome, Outcome::TooFew, "{run:?}");
        // 140 % and 10 % lean: 154 %.
        assert!((p[4].suggested - 154.).abs() <= 2., "{:?}", p[4]);
        assert_eq!(p[8].outcome, Outcome::Warm);
        assert!(run.report.enrichment_seen);
        assert!(run.report.closed_loop_seen, "computed from what was logged");
        assert!(run.report.warm_error.unwrap().abs() < 0.01);
    }

    #[tokio::test]
    async fn a_log_gives_changes_and_taking_them_writes_the_curve() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session_with(&ini(), &page()).await;
        let info = session.warmup_info().await;
        assert_eq!(info.problem, None);
        assert_eq!(info.curve.unwrap().y_bins[0], 180.);
        assert_eq!(info.defaults.warm_from, 70.);

        let run = session
            .warmup_from_log(write_log(dir.path()), info.defaults)
            .await
            .unwrap();
        check(&run);
        assert!(!run.running);
        assert!(!run.strip.first().unwrap().used, "just started");
        assert!(run.strip.iter().any(|s| s.used));

        let before = ecu_page(&session, 0).await;
        assert_eq!(before[44], 140, "nothing is written by looking");
        // A warm point isn't a change: only the two are taken.
        let taken = session.accept_warmup_changes(vec![3, 4, 8]).await.unwrap();
        assert_eq!(taken, 2);
        let after = ecu_page(&session, 0).await;
        assert_eq!(f64::from(after[44]), run.report.points[4].suggested);
        assert_eq!(after[45], before[45], "not picked");
        assert_eq!(after[48], before[48]);
        // The curve's other name in the same memory says the same.
        let twin = session.current_tune.lock().await;
        if let Some(libretune_core::tune::TuneValue::Array(a)) =
            twin.as_ref().and_then(|t| t.constants.get("wueTwin"))
        {
            assert!((a[4] - f64::from(after[44]) / 100.).abs() < 1e-9);
        }
        drop(twin);
        assert!(session.warmup_run().await.is_none(), "done with");
        assert!(session.accept_warmup_changes(vec![5]).await.is_err());
    }

    #[tokio::test]
    async fn watching_the_engine_finds_the_same_and_writes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session_with(&ini(), &page()).await;
        let run = session.start_warmup(Default::default()).await.unwrap();
        assert!(run.running);
        assert!(session.start_warmup(Default::default()).await.is_err());
        for (t, coolant, afr) in rows() {
            let data: HashMap<String, f64> = [
                ("rpm", 1100.),
                ("map", 60.),
                ("afr", afr),
                ("coolant", coolant),
                ("tps", 2.),
                ("warmupEnrich", enrichment(coolant)),
                ("ego", 100.),
            ]
            .map(|(k, v)| (k.to_string(), v))
            .into();
            feed(&session, &data, 5000 + (t * 1000.) as u64).await;
        }
        assert!(session.accept_warmup_changes(vec![4]).await.is_err());
        let run = session.stop_warmup().await.unwrap();
        check(&run);
        assert!((run.seconds - 359.9).abs() < 0.2);
        assert_eq!(ecu_page(&session, 0).await, page());

        // The curve edited since: these were worked out against another.
        session
            .update_curve_data("warmup_curve".into(), Some(vec![150.; 10]), None)
            .await
            .unwrap();
        let refused = session.accept_warmup_changes(vec![4]).await.unwrap_err();
        assert!(refused.to_string().contains("has changed since"));
        session.discard_warmup().await;
        assert!(session.warmup_run().await.is_none());
    }

    #[tokio::test]
    async fn a_filter_of_the_definitions_leaves_samples_out_by_name() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session_with(&ini(), &page()).await;
        let mut csv = String::from("Time,rpm,map,afr,coolant,tps\n");
        for (t, coolant, afr) in rows() {
            writeln!(csv, "{t:.1},1100,60,{afr:.2},{coolant:.2},40").unwrap();
        }
        let path = dir.path().join("wide.csv");
        std::fs::write(&path, csv).unwrap();
        let run = session
            .warmup_from_log(path.to_string_lossy().into_owned(), Default::default())
            .await
            .unwrap();
        assert_eq!(run.report.used_s, 0.);
        assert_eq!(run.report.left_out[0].0.words(), "Max TPS");
    }

    #[tokio::test]
    async fn what_a_log_lacks_is_said() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session_with(&ini(), &page()).await;
        let path = dir.path().join("short.csv");
        std::fs::write(&path, "Time,rpm,map\n0,1000,60\n0.1,1000,60\n").unwrap();
        let err = session
            .warmup_from_log(path.to_string_lossy().into_owned(), Default::default())
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "The log is missing a reading this needs: coolant temperature, AFR or lambda."
        );
    }

    #[tokio::test]
    async fn a_definition_that_names_no_curve_isnt_offered_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        assert_eq!(
            session.warmup_info().await.problem.as_deref(),
            Some(NOT_OFFERED)
        );
        assert!(session.start_warmup(Default::default()).await.is_err());
    }
}
