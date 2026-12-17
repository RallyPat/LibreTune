//! What the Log tab's lenses need to know about a log's channels: which
//! channels the filter bar's conditions read, and which log channel stands
//! for a table's axis or a role ("rpm", "afrTarget"). The binning and
//! statistics themselves are pure, in `libretune_core::datalog::lens`.

use libretune_core::datalog::lens::{warm_threshold, LogFilter};
use libretune_core::datalog::view::LogChannel;

use crate::realtime_stream::{channel_candidates, REALTIME_CHANNEL_ALIASES};
use crate::{Backend, BackendResult};

/// The flags ECUs log while in overrun fuel cut (the same the AutoTune
/// stream and the AFR delay test read), and rusEFI's.
const FUEL_CUT_FLAGS: &[&str] = &["DFCOOn", "dfco", "dfcoActive"];

/// The log channel that stands for `name`: a channel of that name, else
/// one of the names its role goes by (`rpm` finds `RPMValue`, and
/// `RPMValue` finds `rpm`), in the order the roles list them.
pub fn log_channel_for<'a>(channels: &'a [LogChannel], name: &str) -> Option<&'a LogChannel> {
    let find = |n: &str| channels.iter().find(|c| c.name == n);
    if let Some(c) = find(name) {
        return Some(c);
    }
    let role = REALTIME_CHANNEL_ALIASES
        .iter()
        .find(|(role, names)| *role == name || names.contains(&name))
        .map(|(role, _)| *role)?;
    std::iter::once(role)
        .chain(channel_candidates(role).iter().copied())
        .find_map(find)
}

/// The filter bar's conditions this log can offer: each with the channel
/// it reads (`None`: the log has nothing to read it from).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterOffer {
    /// Steady throttle, from this TPS channel.
    pub steady: Option<String>,
    /// Warm, from this coolant channel, above this (in its unit).
    pub warm: Option<(String, f64)>,
    /// No fuel cut, from this flag.
    pub fuel_cut: Option<String>,
}

/// Which conditions are on, and the expression typed.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FilterChoice {
    pub steady: bool,
    pub warm: bool,
    pub no_fuel_cut: bool,
    pub expr: String,
}

impl FilterChoice {
    /// How many conditions are on, the expression counting as one.
    pub fn count(&self) -> usize {
        [
            self.steady,
            self.warm,
            self.no_fuel_cut,
            !self.expr.trim().is_empty(),
        ]
        .iter()
        .filter(|on| **on)
        .count()
    }
}

/// What the conditions read in this log.
pub fn filter_offer(channels: &[LogChannel]) -> FilterOffer {
    FilterOffer {
        steady: log_channel_for(channels, "tps").map(|c| c.name.clone()),
        warm: log_channel_for(channels, "coolant")
            .map(|c| (c.name.clone(), warm_threshold(&c.unit))),
        fuel_cut: FUEL_CUT_FLAGS
            .iter()
            .find_map(|n| channels.iter().find(|c| c.name == *n))
            .map(|c| c.name.clone()),
    }
}

impl FilterOffer {
    /// The filter for `choice`: conditions this log can't read are left
    /// out (the bar shows them unavailable).
    pub fn filter(&self, choice: &FilterChoice) -> LogFilter {
        LogFilter {
            steady_tps: self.steady.clone().filter(|_| choice.steady),
            warm: self.warm.clone().filter(|_| choice.warm),
            no_fuel_cut: self.fuel_cut.clone().filter(|_| choice.no_fuel_cut),
            expr: Some(choice.expr.clone()).filter(|e| !e.trim().is_empty()),
        }
    }
}

/// The measured AFR and its target in a log, for "AFR − target".
pub fn afr_and_target(channels: &[LogChannel]) -> Option<(String, String)> {
    let afr = log_channel_for(channels, "afr")?;
    let target = log_channel_for(channels, "afrTarget")?;
    Some((afr.name.clone(), target.name.clone()))
}

/// The names a log's target lambda goes by.
const LAMBDA_TARGETS: &[&str] = &["targetLambda", "lambdaTarget", "lambda_target"];
/// And its measured lambda.
const LAMBDAS: &[&str] = &["lambda", "lambdaValue", "Lambda", "lambda1"];

/// A measured mixture and its target, for the Table lens's "− target"
/// values: what it's called, and the two channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixturePair {
    pub label: &'static str,
    pub measured: String,
    pub target: String,
}

/// The mixture-minus-target pairs a log has: AFR, then lambda.
pub fn mixture_pairs(channels: &[LogChannel]) -> Vec<MixturePair> {
    let first = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| channels.iter().find(|c| c.name == *n))
            .map(|c| c.name.clone())
    };
    let afr = afr_and_target(channels).map(|(measured, target)| MixturePair {
        label: "AFR − target",
        measured,
        target,
    });
    let lambda = first(LAMBDAS)
        .zip(first(LAMBDA_TARGETS))
        .map(|(measured, target)| MixturePair {
            label: "Lambda − target",
            measured,
            target,
        });
    afr.into_iter().chain(lambda).collect()
}

/// A table a log can be binned on (it has both axes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LensTable {
    pub name: String,
    pub title: String,
    pub cols: usize,
    pub rows: usize,
    /// A fuel table AutoTune may tune: a mixture error corrects it.
    pub fuel: bool,
}

impl Backend {
    /// The tables with two axes, AutoTune's VE table first, then by title.
    pub async fn log_lens_tables(&self) -> BackendResult<Vec<LensTable>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let ve = def
            .ve_analyze
            .as_ref()
            .and_then(|v| def.get_table_by_name_or_map(&v.ve_table_name))
            .map(|t| t.name.clone());
        let fuel = libretune_core::autotune::fuel_tunable_tables(def);
        let mut tables: Vec<LensTable> = def
            .tables
            .values()
            .filter(|t| t.y_bins.is_some() && t.x_size > 1 && t.y_size > 1)
            .map(|t| LensTable {
                name: t.name.clone(),
                title: t.title.clone(),
                cols: t.x_size,
                rows: t.y_size,
                fuel: fuel.contains(&t.name),
            })
            .collect();
        tables.sort_by(|a, b| {
            (Some(&b.name) == ve.as_ref())
                .cmp(&(Some(&a.name) == ve.as_ref()))
                .then_with(|| a.title.cmp(&b.title))
        });
        Ok(tables)
    }
}

/// Timing taken out for knock, as ECUs log it (rusEFI-family logs
/// prefix it `m_`).
const KNOCK_RETARDS: &[&str] = &["knockRetard", "m_knockRetard", "knock_retard"];
/// A running count of knock events.
const KNOCK_COUNTS: &[&str] = &["knockCount", "m_knockCount", "knock_count"];
/// Flags set at the (hard) rev limiter.
const REV_LIMIT_FLAGS: &[&str] = &["hardLimitOn", "revLimitActive", "revLimiterActive"];
/// The tune's hard rev limit, when no flag is logged.
const HARD_LIMITS: &[&str] = &["rpmHardLimit", "HardRevLim", "hardRevLimit"];

/// Which log channel each kind of event is read from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventChannels {
    pub tps: Option<String>,
    pub knock_retard: Option<String>,
    pub knock_count: Option<String>,
    pub fuel_cut: Option<String>,
    pub rev_limit: Option<String>,
    pub rpm: Option<String>,
}

impl EventChannels {
    pub fn of(channels: &[LogChannel]) -> Self {
        let named = |names: &[&str]| {
            names
                .iter()
                .find_map(|n| channels.iter().find(|c| c.name == *n))
                .map(|c| c.name.clone())
        };
        Self {
            tps: log_channel_for(channels, "tps").map(|c| c.name.clone()),
            knock_retard: named(KNOCK_RETARDS),
            knock_count: named(KNOCK_COUNTS),
            fuel_cut: named(FUEL_CUT_FLAGS),
            rev_limit: named(REV_LIMIT_FLAGS),
            rpm: log_channel_for(channels, "rpm").map(|c| c.name.clone()),
        }
    }

    fn names(&self) -> Vec<String> {
        [
            &self.tps,
            &self.knock_retard,
            &self.knock_count,
            &self.fuel_cut,
            &self.rev_limit,
            &self.rpm,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

/// The events in a log's columns; `hard_limit` (rpm) marks the limiter
/// when no flag is logged.
pub fn events_in(
    log: &libretune_core::datalog::view::LogColumns,
    ch: &EventChannels,
    hard_limit: Option<f64>,
) -> Vec<libretune_core::datalog::events::LogEvent> {
    use libretune_core::datalog::events::{find_events, EventSources};
    let col = |n: &Option<String>| n.as_deref().and_then(|n| log.column(n));
    find_events(&EventSources {
        time: &log.time_s,
        tps: col(&ch.tps),
        knock_retard: col(&ch.knock_retard),
        knock_count: col(&ch.knock_count),
        fuel_cut: col(&ch.fuel_cut),
        rev_limit: col(&ch.rev_limit),
        rpm_limit: col(&ch.rpm).zip(hard_limit),
    })
}

impl Backend {
    /// The events in the log at `path`, from its channels `channels`
    /// (as `open_log` listed them). The rev limiter without a flag is
    /// read against the loaded tune's hard limit, as it is now.
    pub async fn log_events(
        &self,
        path: std::path::PathBuf,
        channels: Vec<LogChannel>,
    ) -> BackendResult<Vec<libretune_core::datalog::events::LogEvent>> {
        let ch = EventChannels::of(&channels);
        let mut hard_limit = None;
        if ch.rev_limit.is_none() && ch.rpm.is_some() {
            for name in HARD_LIMITS {
                if let Ok(v) = self.get_constant_value(name.to_string()).await {
                    hard_limit = Some(v).filter(|v| *v > 0.0);
                    break;
                }
            }
        }
        let names = ch.names();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let log = self.log_columns(path, names).await?;
        Ok(events_in(&log, &ch, hard_limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(names: &[(&str, &str)]) -> Vec<LogChannel> {
        names
            .iter()
            .map(|(n, u)| LogChannel {
                name: n.to_string(),
                unit: u.to_string(),
            })
            .collect()
    }

    #[test]
    fn a_role_or_an_ecu_name_finds_the_logs_channel() {
        let log = channels(&[("RPMValue", "rpm"), ("MAPValue", "kPa"), ("AFR", "")]);
        assert_eq!(log_channel_for(&log, "rpm").unwrap().name, "RPMValue");
        assert_eq!(log_channel_for(&log, "RPMValue").unwrap().name, "RPMValue");
        // A table axis named by another ECU's name for the same thing.
        assert_eq!(
            log_channel_for(&log, "manifoldPressure").unwrap().name,
            "MAPValue"
        );
        assert!(log_channel_for(&log, "egt").is_none());
        assert!(log_channel_for(&log, "nothing").is_none());
        assert!(afr_and_target(&log).is_none());
        let log = channels(&[("afr", ""), ("targetAFR", "")]);
        assert_eq!(
            afr_and_target(&log),
            Some(("afr".to_string(), "targetAFR".to_string()))
        );
    }

    #[tokio::test]
    async fn the_tables_a_log_bins_on_put_autotunes_first() {
        use crate::test_fixtures::{parse, AUTOTUNE_INI, INI_SYMBOLS};
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(AUTOTUNE_INI));
        let tables = session.log_lens_tables().await.unwrap();
        let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.first(), Some(&"veTable1Tbl"));
        assert!(names.contains(&"veTable2Tbl") && names.contains(&"afrTable1Tbl"));
        assert!(tables.iter().all(|t| t.cols > 1 && t.rows > 1));
        assert!(tables[0].fuel);
    }

    #[test]
    fn a_log_offers_afr_and_lambda_against_their_targets() {
        let log = channels(&[
            ("AFRValue", ""),
            ("afrTarget", ""),
            ("lambda", ""),
            ("targetLambda", ""),
        ]);
        let pairs = mixture_pairs(&log);
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].label, "AFR − target");
        assert_eq!(
            (pairs[0].measured.as_str(), pairs[0].target.as_str()),
            ("AFRValue", "afrTarget")
        );
        assert_eq!(
            (pairs[1].measured.as_str(), pairs[1].target.as_str()),
            ("lambda", "targetLambda")
        );
        // A target with nothing measured offers nothing.
        assert!(mixture_pairs(&channels(&[("targetLambda", "")])).is_empty());
    }

    #[test]
    fn conditions_are_offered_by_what_the_log_has_and_kept_when_chosen() {
        let log = channels(&[("TPSValue", "%"), ("CLTValue", "°F"), ("dfco", "")]);
        let offer = filter_offer(&log);
        assert_eq!(offer.steady.as_deref(), Some("TPSValue"));
        assert_eq!(offer.warm, Some(("CLTValue".to_string(), 158.0)));
        assert_eq!(offer.fuel_cut.as_deref(), Some("dfco"));
        let choice = FilterChoice {
            steady: true,
            warm: false,
            no_fuel_cut: true,
            expr: " ".into(),
        };
        assert_eq!(choice.count(), 2);
        let filter = offer.filter(&choice);
        assert_eq!(filter.steady_tps.as_deref(), Some("TPSValue"));
        assert!(filter.warm.is_none() && filter.expr.is_none());
        assert_eq!(filter.no_fuel_cut.as_deref(), Some("dfco"));
        // Nothing to read from: off whatever is chosen.
        let bare = filter_offer(&channels(&[("rpm", "")]));
        assert_eq!(bare, FilterOffer::default());
        assert_eq!(bare.filter(&choice), LogFilter::default());
    }

    #[test]
    fn events_are_read_from_the_channels_a_log_has() {
        use libretune_core::datalog::events::EventKind;
        use libretune_core::datalog::view::LogColumns;
        let ch = |name: &str| LogChannel {
            name: name.into(),
            unit: String::new(),
        };
        let channels = vec![
            ch("TPS"),
            ch("RPMValue"),
            ch("m_knockRetard"),
            ch("dfcoActive"),
        ];
        let found = EventChannels::of(&channels);
        assert_eq!(found.tps.as_deref(), Some("TPS"));
        assert_eq!(found.knock_retard.as_deref(), Some("m_knockRetard"));
        assert_eq!(found.fuel_cut.as_deref(), Some("dfcoActive"));
        assert_eq!(found.rev_limit, None);
        let time: Vec<f64> = (0..30).map(|i| i as f64 * 0.1).collect();
        let log = LogColumns {
            time_s: time,
            columns: vec![
                (
                    "TPS".into(),
                    (0..30).map(|i| if i >= 10 { 100.0 } else { 0.0 }).collect(),
                ),
                (
                    "RPMValue".into(),
                    (0..30)
                        .map(|i| if i >= 25 { 7000.0 } else { 3000.0 })
                        .collect(),
                ),
            ],
        };
        let kinds: Vec<_> = events_in(&log, &found, Some(7000.0))
            .iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(kinds, vec![EventKind::Pull, EventKind::RevLimit]);
    }
}
