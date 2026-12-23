//! How a live channel is shown (status bar), and how fast data arrives.
//! Pure functions, so they are tested without a window.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use libretune_backend::channels::ChannelInfo;
use libretune_backend::ini_meta::GaugeInfo;
use libretune_core::display_units::{Quantity, UnitPrefs};

/// A value and its unit as the user wants them: converted when `units` is
/// one the user shows differently (°C as °F, AFR as λ). With `digits` (the
/// INI's decimals) the precision is kept across the conversion; without, it
/// follows the value's size.
pub fn shown(
    value: Option<f64>,
    units: &str,
    digits: Option<u8>,
    prefs: &UnitPrefs,
) -> (String, String) {
    let conversion = prefs.conversion(units);
    let value = value
        .map(|v| {
            let v = conversion.map_or(v, |c| c.apply(v));
            match digits {
                Some(d) => format_digits(v, conversion.map_or(d, |c| c.digits(d))),
                None => format_auto(v),
            }
        })
        .unwrap_or_else(|| "—".into());
    // A unit already in the preferred one still reads its standard way.
    let units = conversion
        .map(|c| c.units)
        .or_else(|| Quantity::parse(units).map(Quantity::label))
        .map_or_else(|| units.to_string(), str::to_string);
    (value, units)
}

/// A channel's unit: from a gauge that shows it, else the INI's channel
/// definition.
pub fn channel_units<'a>(name: &str, gauges: &'a [GaugeInfo], infos: &'a [ChannelInfo]) -> &'a str {
    gauges
        .iter()
        .find(|g| g.channel == name)
        .map(|g| g.units.as_str())
        .or_else(|| {
            infos
                .iter()
                .find(|i| i.name == name)
                .map(|i| i.units.as_str())
        })
        .unwrap_or("")
}

/// A short, readable name for a channel: the title of a gauge that shows it,
/// else the INI's label for it, else its name. (Status-bar channels are raw
/// names like `RPMValue`.)
pub fn channel_label(name: &str, gauges: &[GaugeInfo], infos: &[ChannelInfo]) -> String {
    gauges
        .iter()
        .find(|g| g.channel == name)
        .map(|g| g.title.clone())
        .or_else(|| {
            infos
                .iter()
                .find(|i| i.name == name)
                .and_then(|i| i.label.clone())
        })
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| name.to_string())
}

/// `v` with exactly `digits` decimals, as the INI asks.
pub fn format_digits(v: f64, digits: u8) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    tidy_negative_zero(format!("{v:.*}", digits as usize))
}

/// A value with as many decimals as its size deserves: 2 below 10, 1 below
/// 100, none above.
pub fn format_auto(v: f64) -> String {
    let a = v.abs();
    format_digits(
        v,
        if a < 10.0 {
            2
        } else if a < 100.0 {
            1
        } else {
            0
        },
    )
}

fn tidy_negative_zero(s: String) -> String {
    if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s[1..].to_string()
    } else {
        s
    }
}

/// Updates per second over the last second.
#[derive(Debug, Default)]
pub struct RateMeter {
    seen: VecDeque<Instant>,
}

impl RateMeter {
    pub fn tick(&mut self, now: Instant) {
        self.seen.push_back(now);
        self.trim(now);
    }

    pub fn per_second(&mut self, now: Instant) -> usize {
        self.trim(now);
        self.seen.len()
    }

    fn trim(&mut self, now: Instant) {
        while let Some(first) = self.seen.front() {
            if now.duration_since(*first) > Duration::from_secs(1) {
                self.seen.pop_front();
            } else {
                break;
            }
        }
    }
}

/// The status bar's logging item: "Not logging", or "Logging 03:07"
/// (hours when there are any: "Logging 1:02:03").
pub fn logging_label(recording: bool, duration_ms: u64) -> String {
    if !recording {
        return "Not logging".to_string();
    }
    let secs = duration_ms / 1000;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("Logging {h}:{m:02}:{s:02}")
    } else {
        format!("Logging {m:02}:{s:02}")
    }
}

/// Whether the logging dot is lit: it blinks once a second while logging.
pub fn logging_dot_lit(recording: bool, duration_ms: u64) -> bool {
    recording && (duration_ms / 1000).is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gauge() -> GaugeInfo {
        GaugeInfo {
            name: "CLTGauge".into(),
            channel: "coolant".into(),
            title: "Coolant temp".into(),
            units: "°C".into(),
            lo: -40.0,
            hi: 140.0,
            low_danger: -40.0,
            low_warning: 10.0,
            high_warning: 100.0,
            high_danger: 110.0,
            digits: 1,
        }
    }

    #[test]
    fn channel_labels_prefer_a_gauge_title_then_the_ini_label() {
        let infos = vec![ChannelInfo {
            name: "TPSValue".into(),
            label: Some("Throttle".into()),
            units: "%".into(),
            scale: 1.0,
            translate: 0.0,
        }];
        assert_eq!(channel_label("coolant", &[gauge()], &infos), "Coolant temp");
        assert_eq!(channel_label("TPSValue", &[gauge()], &infos), "Throttle");
        assert_eq!(channel_label("RPMValue", &[gauge()], &infos), "RPMValue");
    }

    #[test]
    fn values_get_decimals_by_size_or_by_the_ini() {
        assert_eq!(format_auto(0.987), "0.99");
        assert_eq!(format_auto(14.71), "14.7");
        assert_eq!(format_auto(-12.0), "-12.0");
        assert_eq!(format_auto(6500.4), "6500");
        assert_eq!(format_auto(-0.001), "0.00");
        assert_eq!(format_auto(f64::NAN), "—");
        assert_eq!(format_digits(14.7, 3), "14.700");
        assert_eq!(format_digits(-0.04, 1), "0.0");
    }

    #[test]
    fn the_logging_item_counts_minutes_and_hours_and_blinks() {
        assert_eq!(logging_label(false, 99_000), "Not logging");
        assert_eq!(logging_label(true, 0), "Logging 00:00");
        assert_eq!(logging_label(true, 187_400), "Logging 03:07");
        assert_eq!(logging_label(true, 3_723_000), "Logging 1:02:03");
        assert!(logging_dot_lit(true, 400) && !logging_dot_lit(true, 1_400));
        assert!(!logging_dot_lit(false, 400));
    }

    #[test]
    fn rate_counts_the_last_second() {
        let start = Instant::now();
        let mut rate = RateMeter::default();
        for i in 0..20 {
            rate.tick(start + Duration::from_millis(i * 100));
        }
        // At 1.9 s the ticks from 0.9 s on are within the last second.
        assert_eq!(rate.per_second(start + Duration::from_millis(1900)), 11);
        assert_eq!(rate.per_second(start + Duration::from_secs(5)), 0);
    }
}
