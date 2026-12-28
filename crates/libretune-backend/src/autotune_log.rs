//! AutoTune from a log (M7 step 5): a recorded drive replayed through
//! AutoTune with the table's own set-up. Each sample is read as a drive's is
//! ([`take_sample`], the session [`Backend::autotune_session_config`]
//! resolves) and judged by the same session code (core `autotune::replay`).
//! The proposals take the place of the last session's, so the review takes
//! them as it takes a drive's: one by one, smoothed, locked, undone.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use libretune_core::autotune::replay::{
    self, CellResult, LogChannels, ReplayConfig, SampleVerdict, StripRun, ValidationScore,
};
use libretune_core::autotune::{AutoTuneState, VEDataPoint};
use libretune_core::datalog::view::{read_log_channels, read_log_columns, LogColumns};
use serde::Serialize;

use crate::realtime_stream::{
    apply_channel_aliases, take_sample, REALTIME_CHANNEL_ALIASES, SAMPLE_CHANNELS,
};
use crate::start_autotune::resolve_reference_tables;
use crate::{Backend, BackendResult};

/// The stretches the strip of where samples came from is cut into.
pub const STRIP_STRETCHES: usize = 400;

/// Why a sample missing a reading AutoTune needs was left out.
pub const NO_READING: &str = "missing a reading";

/// A log run through AutoTune.
#[derive(Debug, Clone, Serialize)]
pub struct LogRun {
    pub path: String,
    pub table: String,
    pub second: Option<String>,
    /// Samples in the log, and its length in seconds.
    pub samples: usize,
    pub seconds: f64,
    /// Samples AutoTune used.
    pub used: usize,
    /// Why the rest were left out, the most first, in the session's words
    /// (`AutoTuneState::rejection_label` says them the user's way).
    pub left_out: Vec<(String, usize)>,
    /// The proposal scored on samples it never saw.
    pub validation: Option<ValidationScore>,
    /// Where in the log the samples came from.
    pub strip: Vec<StripRun>,
    /// Each sample's time from the start (ms) and the cell it was put in.
    pub time_ms: Vec<f64>,
    pub cells: Vec<Option<(usize, usize)>>,
    /// Each sample's RPM and load (`NaN`: not read).
    pub rpm: Vec<f32>,
    pub load: Vec<f32>,
    /// The table's cells with samples: the measured AFR, the target.
    pub results: Vec<CellResult>,
}

impl LogRun {
    /// When the samples used for `cell` came: each visit's first and last
    /// sample time (ms) and how many it gave.
    pub fn visits(&self, cell: (usize, usize)) -> Vec<(f64, f64, usize)> {
        replay::visits(&self.time_ms, &self.cells, cell)
    }

    pub fn result(&self, cell: (usize, usize)) -> Option<&CellResult> {
        self.results.iter().find(|r| (r.x, r.y) == cell)
    }
}

/// The samples one table is fed, and where each came from in the log.
#[derive(Default)]
struct Fed {
    points: Vec<(VEDataPoint, Option<String>)>,
    /// The log sample each point is.
    from: Vec<usize>,
}

impl Fed {
    fn push(&mut self, at: usize, point: VEDataPoint, declared: Option<String>) {
        self.points.push((point, declared));
        self.from.push(at);
    }

    fn channels(&self) -> LogChannels {
        let p = &self.points;
        let col = |f: fn(&VEDataPoint) -> f64| p.iter().map(|(x, _)| f(x)).collect();
        // A flag no sample had is no channel (`None`, as live), not "off".
        let flag = |f: fn(&VEDataPoint) -> Option<bool>| -> Vec<f64> {
            if p.iter().all(|(x, _)| f(x).is_none()) {
                Vec::new()
            } else {
                p.iter()
                    .map(|(x, _)| if f(x) == Some(true) { 1.0 } else { 0.0 })
                    .collect()
            }
        };
        LogChannels {
            time_ms: col(|x| x.timestamp_ms as f64),
            rpm: col(|x| x.rpm),
            load: col(|x| x.load),
            afr: col(|x| x.afr),
            ve: col(|x| x.ve),
            clt: col(|x| x.clt),
            tps: col(|x| x.tps),
            tps_rate: col(|x| x.tps_rate),
            fuel_cut: flag(|x| x.fuel_cut_active),
            accel_enrich: flag(|x| x.accel_enrich_active),
            declared: p.iter().map(|(_, d)| d.clone()).collect(),
        }
    }
}

/// The log's channels AutoTune may read: the names a sample is read by,
/// the names the roles go by, and `more` (the definition's own filters'
/// channels, a trim's cylinder sensor).
fn wanted(all: &[String], more: &[String]) -> Vec<String> {
    let mut names: HashSet<&str> = SAMPLE_CHANNELS.iter().copied().collect();
    for (role, candidates) in REALTIME_CHANNEL_ALIASES {
        names.insert(role);
        names.extend(candidates.iter().copied());
    }
    names.extend(more.iter().map(String::as_str));
    all.iter()
        .filter(|n| names.contains(n.as_str()))
        .cloned()
        .collect()
}

fn read_log(path: &str, more: &[String]) -> Result<LogColumns, String> {
    let all: Vec<String> = read_log_channels(path)
        .map_err(|e| format!("The log couldn't be read: {e}"))?
        .into_iter()
        .map(|c| c.name)
        .collect();
    read_log_columns(path, &wanted(&all, more))
        .map_err(|e| format!("The log couldn't be read: {e}"))
}

impl Backend {
    /// Runs the log at `path` through AutoTune on `table` (and `second`),
    /// with the set-up kept for it, as if it had been driven with AutoTune
    /// watching. Its proposals replace the last session's.
    pub async fn autotune_from_log(
        &self,
        path: String,
        table: String,
        second: Option<String>,
    ) -> BackendResult<LogRun> {
        let running = self.autotune_config.lock().await.is_some()
            || self.autotune_state.lock().await.is_running;
        if running {
            return Err("Stop AutoTune before running it on a log"
                .to_string()
                .into());
        }
        let setup = self.autotune_setup(table.clone()).await?;
        let second_locked = match &second {
            Some(s) => self.autotune_setup(s.clone()).await?.locked,
            None => Vec::new(),
        };
        let mut config = self
            .autotune_session_config(
                table.clone(),
                second.clone(),
                None,
                setup.settings.clone(),
                setup.filters.clone(),
                setup.authority.clone(),
                setup.target_table.clone(),
                None,
                None,
            )
            .await?;
        // The second table's own cells anchor its corrections.
        let second_tables = match &second {
            Some(s) => {
                let def = self.definition.lock().await;
                let cache = self.tune_cache.lock().await;
                def.as_ref().map(|def| {
                    resolve_reference_tables(
                        def,
                        cache.as_ref(),
                        s,
                        setup.target_table.as_deref(),
                        None,
                    )
                    .0
                })
            }
            None => None,
        };

        let more: Vec<String> = config
            .filters
            .declared
            .iter()
            .map(|f| f.channel.clone())
            .chain(config.afr_channel.clone())
            .collect();
        let log = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || read_log(&path, &more))
                .await
                .map_err(|e| e.to_string())??
        };
        let n = log.time_s.len();
        if n == 0 {
            return Err("The log has no samples.".to_string().into());
        }

        // Each sample read as a drive's is.
        let (mut primary, mut base) = (Fed::default(), Fed::default());
        let mut data: HashMap<String, f64> = HashMap::with_capacity(log.columns.len() * 2);
        let (mut rpm, mut load) = (vec![f32::NAN; n], vec![f32::NAN; n]);
        for i in 0..n {
            data.clear();
            for (name, values) in &log.columns {
                // A gap in the log is no reading.
                if let Some(v) = values.get(i).filter(|v| !v.is_nan()) {
                    data.insert(name.clone(), f64::from(*v));
                }
            }
            apply_channel_aliases(&mut data);
            let t = (log.time_s[i] * 1000.0).max(0.0) as u64;
            let Some(taken) = take_sample(&mut config, &data, t, true) else {
                continue;
            };
            rpm[i] = taken.base.rpm as f32;
            load[i] = taken.base.load as f32;
            if let Some(point) = taken.primary {
                primary.push(i, point, taken.declared.clone());
            }
            base.push(i, taken.base, taken.declared);
        }
        if base.points.is_empty() {
            return Err(
                "The log is missing a reading AutoTune needs: RPM, load or AFR."
                    .to_string()
                    .into(),
            );
        }

        let replay_config = |locked: Vec<(usize, usize)>, kind| ReplayConfig {
            settings: config.settings.clone(),
            filters: config.filters.clone(),
            authority: config.authority_limits.clone(),
            strict_lambda_match: config.strict_lambda_match,
            validate: true,
            locked,
            table_kind: kind,
        };
        let (report, mut state) = {
            let (channels, x, y, tables) = (
                primary.channels(),
                config.x_bins.clone(),
                config.y_bins.clone(),
                config.reference_tables.clone(),
            );
            let rc = replay_config(setup.locked.clone(), config.table_kind);
            tokio::task::spawn_blocking(move || {
                replay::replay_session(&channels, &x, &y, &tables, &rc)
            })
            .await
            .map_err(|e| e.to_string())?
        };
        state.table_name = Some(table.clone());
        let second_state = match (&second, &config.secondary_x_bins, &config.secondary_y_bins) {
            (Some(name), Some(x), Some(y)) => {
                let (channels, x, y) = (base.channels(), x.clone(), y.clone());
                let tables = second_tables.unwrap_or_else(|| config.reference_tables.clone());
                let rc = replay_config(second_locked, Default::default());
                let (_, mut st) = tokio::task::spawn_blocking(move || {
                    replay::replay_session(&channels, &x, &y, &tables, &rc)
                })
                .await
                .map_err(|e| e.to_string())?;
                st.table_name = Some(name.clone());
                st
            }
            _ => AutoTuneState::new(),
        };
        *self.autotune_state.lock().await = state;
        *self.autotune_secondary_state.lock().await = second_state;

        // Every sample's verdict: the ones fed from the replay, the rest
        // were missing a reading.
        let mut verdicts: Vec<SampleVerdict> = (0..n)
            .map(|_| SampleVerdict {
                rejected_because: Some(Cow::Borrowed(NO_READING)),
                cell: None,
            })
            .collect();
        for (k, at) in primary.from.iter().enumerate() {
            if let Some(v) = report.verdicts.get(k) {
                verdicts[*at] = v.clone();
            }
        }
        let time_ms: Vec<f64> = log.time_s.iter().map(|t| t * 1000.0).collect();
        let mut tally: HashMap<&str, usize> = HashMap::new();
        for v in &verdicts {
            if let Some(r) = v.rejected_because.as_deref() {
                *tally.entry(r).or_insert(0) += 1;
            }
        }
        let mut left_out: Vec<(String, usize)> =
            tally.into_iter().map(|(r, c)| (r.to_string(), c)).collect();
        left_out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        tracing::info!(
            table = %table,
            samples = n,
            proposals = report.cells.len(),
            "autotune_from_log: replayed"
        );
        Ok(LogRun {
            path,
            table,
            second,
            samples: n,
            seconds: log.time_s.last().copied().unwrap_or(0.0),
            used: verdicts
                .iter()
                .filter(|v| v.rejected_because.is_none())
                .count(),
            left_out,
            validation: report.validation,
            strip: replay::strip(&time_ms, &verdicts, STRIP_STRETCHES),
            cells: verdicts.iter().map(|v| v.cell).collect(),
            time_ms,
            rpm,
            load,
            results: report.cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{autotune_session, ecu_page, start_autotune_on, INI_SYMBOLS};
    use std::fmt::Write as _;

    /// A CSV log: a cold start, then a steady cruise at 3000 rpm / 60 kPa,
    /// 5 % lean of the 14.7 target, 20 samples a second.
    fn write_log(dir: &std::path::Path) -> String {
        let mut csv = String::from("Time,rpm,map,afr,coolant,tps\n");
        for i in 0..600 {
            let t = i as f64 * 0.05;
            let coolant = if i < 100 { 40 } else { 90 };
            writeln!(csv, "{t:.2},3000,60,15.4,{coolant},20").unwrap();
        }
        let path = dir.join("drive.csv");
        std::fs::write(&path, csv).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn a_log_is_tuned_with_the_tables_set_up_and_reviewed_as_a_drive() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        let path = write_log(dir.path());

        let run = session
            .autotune_from_log(path, "veTable1Tbl".into(), None)
            .await
            .unwrap();
        assert_eq!(run.samples, 600);
        assert_eq!(run.cells.len(), 600);
        assert!(run.used > 300, "{} used, {:?}", run.used, run.left_out);
        // The cold start was left out, by the coolant floor the definition
        // declares, and the strip starts with it.
        assert_eq!(run.left_out, vec![("clt below min_clt".to_string(), 100)]);
        assert_eq!(
            run.strip.first().and_then(|s| s.reason.as_deref()),
            Some("clt below min_clt")
        );
        let driven = run.results.first().expect("the cruise's cell");
        let visits = run.visits((driven.x, driven.y));
        assert_eq!(visits.len(), 1, "one steady stretch: {visits:?}");

        // The proposals are the review's, taken as a drive's.
        let heat = session
            .get_autotune_heatmap(Some("veTable1Tbl".into()))
            .await
            .unwrap();
        let lean = heat
            .iter()
            .find(|e| e.recommended_value > e.beginning_value)
            .expect("a lean cell is proposed richer");
        let cell = (lean.cell_x, lean.cell_y);
        assert!(!session.get_autotune_status().await.unwrap().running);
        let taken = session
            .accept_autotune_changes("veTable1Tbl".into(), vec![cell], false)
            .await
            .unwrap();
        assert_eq!(taken, 1);
        let page = ecu_page(&session, 0).await;
        assert_eq!(
            f64::from(page[cell.1 * 4 + cell.0]),
            lean.recommended_value.round()
        );
    }

    #[tokio::test]
    async fn a_log_waits_for_a_running_session_and_needs_its_readings() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        let path = write_log(dir.path());
        start_autotune_on(&session, "veTable1Tbl", None).await;
        let refused = session
            .autotune_from_log(path.clone(), "veTable1Tbl".into(), None)
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(refused, "Stop AutoTune before running it on a log");
        session.stop_autotune().await.unwrap();

        let no_afr = dir.path().join("no-afr.csv");
        std::fs::write(&no_afr, "Time,rpm,map\n0.0,3000,60\n0.1,3000,60\n").unwrap();
        let err = session
            .autotune_from_log(
                no_afr.to_string_lossy().into_owned(),
                "veTable1Tbl".into(),
                None,
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("The log is missing a reading"), "{err}");

        let missing = dir.path().join("nowhere.csv");
        let err = session
            .autotune_from_log(
                missing.to_string_lossy().into_owned(),
                "veTable1Tbl".into(),
                None,
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("The log couldn't be read"), "{err}");
    }

    /// Every other row has no AFR, as in a log of channels read at different
    /// rates.
    #[tokio::test]
    async fn gaps_in_a_log_are_left_out() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        let path = write_log(dir.path());
        let text = std::fs::read_to_string(&path).unwrap();
        let gaps: Vec<String> = text
            .lines()
            .enumerate()
            .map(|(i, l)| match i % 2 {
                1 => l.replace("15.4", ""),
                _ => l.to_string(),
            })
            .collect();
        std::fs::write(&path, gaps.join("\n")).unwrap();

        let run = session
            .autotune_from_log(path, "veTable1Tbl".into(), None)
            .await
            .unwrap();
        assert_eq!(run.samples, 600);
        assert!(run.used > 150 && run.used <= 300, "{} used", run.used);
        let missing = run.left_out.iter().find(|(r, _)| r == super::NO_READING);
        assert_eq!(missing.map(|(_, n)| *n), Some(300), "{:?}", run.left_out);
        assert!(run.results.iter().all(|c| c.proposed_ve.is_finite()));
    }

    #[tokio::test]
    async fn a_second_table_gets_its_own_proposals() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        let path = write_log(dir.path());
        session
            .autotune_from_log(path, "veTable1Tbl".into(), Some("veTable2Tbl".into()))
            .await
            .unwrap();
        let second = session
            .get_autotune_heatmap(Some("veTable2Tbl".into()))
            .await
            .unwrap();
        assert!(!second.is_empty());
    }
}
