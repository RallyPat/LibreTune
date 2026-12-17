//! What the Log tab's lenses need to know about a log's channels: which
//! channels the filter bar's conditions read, and which log channel stands
//! for a table's axis or a role ("rpm", "afrTarget"). The binning and
//! statistics themselves are pure, in `libretune_core::datalog::lens`.

use libretune_core::datalog::lens::{warm_threshold, LogFilter};
use libretune_core::datalog::view::LogChannel;

use crate::realtime_stream::{channel_candidates, REALTIME_CHANNEL_ALIASES};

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
}
