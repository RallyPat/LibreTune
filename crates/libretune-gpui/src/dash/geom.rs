//! The arithmetic behind gauges, kept apart from drawing so it can be
//! tested: warning zones, smoothing and peak hold.

use libretune_core::dash::GaugeConfig;

/// Where a value sits between the gauge's ends, 0 to 1 (not clamped).
pub fn fraction(g: &GaugeConfig, v: f64) -> f32 {
    let range = g.max - g.min;
    if range.abs() < f64::EPSILON {
        return 0.;
    }
    ((v - g.min) / range) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    Normal,
    Warn,
    Critical,
}

/// The zone a value is in (limits that can't be meant are ignored, see
/// [`super::model::meant`]). Once in a warning or critical zone it stays
/// until the value backs off the limit by the gauge's hysteresis, so a
/// value sitting on a limit doesn't flicker.
pub fn zone(g: &GaugeConfig, v: f64, prev: Zone) -> Zone {
    let h = g.hysteresis.unwrap_or(0.);
    let crit_h = if prev == Zone::Critical { h } else { 0. };
    let warn_h = if prev != Zone::Normal { h } else { 0. };
    let m = |l| super::model::meant(g, l);
    let critical = m(g.high_critical).is_some_and(|l| v >= l - crit_h)
        || m(g.low_critical).is_some_and(|l| v <= l + crit_h);
    let warn = m(g.high_warning).is_some_and(|l| v >= l - warn_h)
        || m(g.low_warning).is_some_and(|l| v <= l + warn_h);
    if critical {
        Zone::Critical
    } else if warn {
        Zone::Warn
    } else {
        Zone::Normal
    }
}

/// The smoothing's time constant: about 63 % of a step every 120 ms, at
/// any frame rate.
pub const EMA_TAU_MS: f64 = 120.;

/// One step of the smoothing, `dt_ms` after the last. Long gaps (the tab
/// was hidden) count as 100 ms, so the needle doesn't jump on return.
pub fn ema_step(prev: f64, target: f64, dt_ms: f64) -> f64 {
    if dt_ms <= 0. {
        return prev;
    }
    let alpha = 1. - (-dt_ms.min(100.) / EMA_TAU_MS).exp();
    prev + (target - prev) * alpha
}

/// Close enough to stop moving: a thousandth of the range.
pub fn settled(shown: f64, target: f64, g: &GaugeConfig) -> bool {
    (target - shown).abs() <= ((g.max - g.min).abs() * 0.001).max(0.01)
}

/// Peak hold: the highest value lately, held for `history_delay` ms (TS's
/// `HistoryDelay`; 0 or less holds it for good), then back to the value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub value: f64,
    /// When the peak was last set (ms), `None` before the first frame.
    since: Option<f64>,
}

impl Peak {
    /// Starts from the file's saved peak (`HistoryValue`) when the gauge
    /// holds peaks.
    pub fn seed(g: &GaugeConfig, fallback: f64) -> Self {
        let value = if g.peak_hold && g.history_value.is_finite() {
            g.history_value.clamp(g.min.min(g.max), g.max.max(g.min))
        } else {
            fallback
        };
        Self { value, since: None }
    }

    pub fn next(self, target: f64, now_ms: f64, delay_ms: i32) -> Self {
        let since = self.since.unwrap_or(now_ms);
        if target > self.value {
            return Self {
                value: target,
                since: Some(now_ms),
            };
        }
        if delay_ms > 0 && now_ms - since >= delay_ms as f64 {
            return Self {
                value: target,
                since: Some(now_ms),
            };
        }
        Self {
            value: self.value,
            since: Some(since),
        }
    }
}

/// How long the startup sweep takes, up and back down (ms).
pub const SWEEP_MS: f64 = 1500.;
/// One round of the gauge demo (ms).
pub const DEMO_MS: f64 = 4000.;

/// Where the startup sweep stands at `t` ms (0 to 1 and back, eased in
/// and out); `None` once it's over.
pub fn sweep_at(t: f64) -> Option<f64> {
    if !(0. ..SWEEP_MS).contains(&t) {
        return None;
    }
    let ease = |x: f64| {
        if x < 0.5 {
            2. * x * x
        } else {
            1. - (-2. * x + 2.).powi(2) / 2.
        }
    };
    let p = t / SWEEP_MS;
    Some(if p < 0.5 {
        ease(p * 2.)
    } else {
        ease(2. - p * 2.)
    })
}

/// Where the demo has gauge `i` at `t` ms: a slow wave through the range,
/// each gauge a little behind the one before.
pub fn demo_at(t: f64, i: usize) -> f64 {
    let phase = std::f64::consts::TAU * t / DEMO_MS - i as f64 * 0.45;
    0.5 - 0.5 * phase.cos()
}

/// A value with the gauge's decimals (none below 0, ten at most).
pub fn fixed(v: f64, digits: i32) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    format!("{:.*}", digits.clamp(0, 10) as usize, v)
}

#[cfg(test)]
mod tests {
    use super::{demo_at, ema_step, fixed, sweep_at, zone, Peak, Zone, SWEEP_MS};
    use libretune_core::dash::GaugeConfig;

    fn g() -> GaugeConfig {
        GaugeConfig {
            min: 0.,
            max: 100.,
            ..GaugeConfig::default()
        }
    }

    #[test]
    fn zones_hold_until_the_value_backs_off() {
        let gauge = GaugeConfig {
            high_warning: Some(80.),
            high_critical: Some(90.),
            hysteresis: Some(5.),
            ..g()
        };
        assert_eq!(zone(&gauge, 50., Zone::Normal), Zone::Normal);
        assert_eq!(zone(&gauge, 80., Zone::Normal), Zone::Warn);
        assert_eq!(zone(&gauge, 77., Zone::Warn), Zone::Warn);
        assert_eq!(zone(&gauge, 74., Zone::Warn), Zone::Normal);
        assert_eq!(zone(&gauge, 86., Zone::Critical), Zone::Critical);
        assert_eq!(zone(&gauge, 86., Zone::Normal), Zone::Warn);
    }

    #[test]
    fn smoothing_is_the_same_at_any_frame_rate() {
        let mut a = 0.;
        for _ in 0..6 {
            a = ema_step(a, 100., 1000. / 60.);
        }
        let b = ema_step(0., 100., 100.);
        assert!((a - b).abs() < 1e-9);
        assert_eq!(ema_step(5., 100., 0.), 5.);
    }

    #[test]
    fn a_peak_holds_then_falls_back() {
        let gauge = GaugeConfig {
            peak_hold: true,
            history_value: 140.,
            ..g()
        };
        let p = Peak::seed(&gauge, 0.);
        assert_eq!(p.value, 100.);
        let p = p.next(20., 0., 500);
        assert_eq!(p.value, 100.);
        let p = p.next(20., 499., 500);
        assert_eq!(p.value, 100.);
        let p = p.next(20., 500., 500);
        assert_eq!(p.value, 20.);
        // Held for good without a delay.
        let p = Peak::seed(&gauge, 0.).next(1., 0., 0).next(1., 1e9, 0);
        assert_eq!(p.value, 100.);
    }

    #[test]
    fn numbers_keep_their_width() {
        assert_eq!(fixed(1.236, 2), "1.24");
        assert_eq!(fixed(2.5, -1), "2");
    }

    #[test]
    fn the_sweep_goes_up_and_back() {
        assert_eq!(sweep_at(0.), Some(0.));
        assert!((sweep_at(SWEEP_MS / 2.).unwrap() - 1.).abs() < 1e-9);
        assert!(sweep_at(SWEEP_MS * 0.9).unwrap() < 0.1);
        assert_eq!(sweep_at(SWEEP_MS), None);
        assert!((demo_at(0., 0)).abs() < 1e-9);
        assert!(demo_at(2000., 0) > 0.99);
    }
}
