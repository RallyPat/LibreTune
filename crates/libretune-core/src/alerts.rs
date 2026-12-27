//! Sound alerts: when a live value passes a gauge's limit, when that is
//! worth a sound, and when it is over again.
//!
//! [`Watch`] is fed every frame of live data and says what changed. It plays
//! nothing itself; the sounds are in [`crate::alert_tones`].

use serde::Serialize;
use std::collections::HashMap;

/// The engine runs above this. Cranking stays below it, and so does nothing
/// that idles.
pub const RUNNING_RPM: f64 = 400.;
/// Seconds the engine must have run before anything may sound: oil pressure
/// needs a moment to build.
pub const SETTLE_S: f64 = 5.;
/// Seconds without the engine running (or without data) before it counts as
/// stopped, so one bad reading doesn't.
pub const GONE_S: f64 = 1.;
/// Seconds a value must stay past a limit before the alert starts.
pub const HOLD_S: f64 = 1.;
/// A danger sounds again this often, until it is over or muted.
pub const REPEAT_S: f64 = 4.;
/// A channel's warning doesn't sound again within this many seconds.
pub const REST_S: f64 = 15.;
/// How far back a value must come before the alert is over, as a part of the
/// gauge's range.
pub const BACK_OFF: f64 = 0.02;
/// Mixture only counts above this throttle opening (%).
pub const LOAD_TPS: f64 = 40.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Low,
    High,
}

/// What a channel measures, as far as its alerts care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Too hot matters. A cold engine is only cold.
    Coolant,
    OilPressure,
    Battery,
    Knock,
    /// Too lean matters, and only under load: lifting off reads lean too.
    Mixture,
    Other,
}

impl Kind {
    /// May sound without having been picked.
    pub fn on_by_default(self) -> bool {
        self != Kind::Other
    }

    fn watches(self, side: Side) -> bool {
        match self {
            Kind::Coolant | Kind::Knock | Kind::Mixture => side == Side::High,
            Kind::OilPressure => side == Side::Low,
            Kind::Battery | Kind::Other => true,
        }
    }

    pub fn needs_load(self) -> bool {
        self == Kind::Mixture
    }
}

/// A gauge's limits, in the channel's own unit.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Limits {
    pub low_danger: Option<f64>,
    pub low_warning: Option<f64>,
    pub high_warning: Option<f64>,
    pub high_danger: Option<f64>,
}

impl Limits {
    /// The limits of a gauge from `lo` to `hi` that are meant as limits and
    /// that `kind` watches. Most definitions write "no limit" as the gauge's
    /// own end, and one worked out from a value that isn't set yet comes out
    /// past the other end.
    pub fn meant(self, kind: Kind, lo: f64, hi: f64) -> Self {
        let (lo, hi) = (lo.min(hi), hi.max(lo));
        let keep = |limit: Option<f64>, side| {
            limit.filter(|l| l.is_finite() && *l > lo && *l < hi && kind.watches(side))
        };
        let mut l = Limits {
            low_danger: keep(self.low_danger, Side::Low),
            low_warning: keep(self.low_warning, Side::Low),
            high_warning: keep(self.high_warning, Side::High),
            high_danger: keep(self.high_danger, Side::High),
        };
        // A warning past its danger would never be reached first.
        if matches!((l.low_warning, l.low_danger), (Some(w), Some(d)) if w <= d) {
            l.low_warning = None;
        }
        if matches!((l.high_warning, l.high_danger), (Some(w), Some(d)) if w >= d) {
            l.high_warning = None;
        }
        l
    }

    pub fn is_empty(&self) -> bool {
        *self == Limits::default()
    }

    /// The worst limit `v` is past, each limit moved `back` towards the
    /// middle.
    fn past(&self, v: f64, back: f64) -> Option<(Level, Side, f64)> {
        let low = |l: Option<f64>| l.filter(|l| v <= l + back);
        let high = |l: Option<f64>| l.filter(|l| v >= l - back);
        let hit = |level, side, l: Option<f64>| l.map(|l| (level, side, l));
        hit(Level::Danger, Side::High, high(self.high_danger))
            .or_else(|| hit(Level::Danger, Side::Low, low(self.low_danger)))
            .or_else(|| hit(Level::Warning, Side::High, high(self.high_warning)))
            .or_else(|| hit(Level::Warning, Side::Low, low(self.low_warning)))
    }
}

/// One channel to watch.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub channel: String,
    pub label: String,
    pub units: String,
    pub digits: u8,
    pub kind: Kind,
    /// Already [`Limits::meant`].
    pub limits: Limits,
    /// The gauge's range (`hi - lo`).
    pub span: f64,
}

/// An alert that is on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alert {
    pub channel: String,
    pub label: String,
    pub units: String,
    pub digits: u8,
    pub level: Level,
    pub side: Side,
    /// The limit the value is past.
    pub limit: f64,
    /// The value when the alert reached this level.
    pub value: f64,
    pub muted: bool,
}

/// What one frame of live data changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tick {
    /// The alerts that are on differ from before.
    pub changed: bool,
    /// Alerts that started, or got worse, in this frame.
    pub started: Vec<Alert>,
    /// Play this now.
    pub sound: Option<Level>,
}

#[derive(Debug)]
struct Watched {
    rule: Rule,
    /// Has read something other than 0: a sensor that isn't fitted never
    /// does.
    reads: bool,
    warning_since: Option<f64>,
    danger_since: Option<f64>,
    alert: Option<Alert>,
    sounded: Option<(f64, Level)>,
}

/// Watches the channels it was given. Times are seconds on any clock that
/// only goes forward.
#[derive(Debug, Default)]
pub struct Watch {
    watched: Vec<Watched>,
    running_since: Option<f64>,
    ran_at: f64,
    fed_at: f64,
}

impl Watch {
    pub fn new(rules: Vec<Rule>) -> Self {
        let mut watch = Self::default();
        watch.set_rules(rules);
        watch
    }

    /// Watch these instead. Channels in both keep their state.
    pub fn set_rules(&mut self, rules: Vec<Rule>) {
        let mut old = std::mem::take(&mut self.watched);
        self.watched = rules
            .into_iter()
            .map(|rule| {
                let was = old.iter().position(|w| w.rule.channel == rule.channel);
                match was.map(|i| old.swap_remove(i)) {
                    Some(was) if was.rule.limits == rule.limits => Watched { rule, ..was },
                    was => Watched {
                        rule,
                        reads: was.is_some_and(|w| w.reads),
                        warning_since: None,
                        danger_since: None,
                        alert: None,
                        sounded: None,
                    },
                }
            })
            .collect();
    }

    /// The alerts that are on, the worst first.
    pub fn alerts(&self) -> Vec<Alert> {
        let mut on: Vec<Alert> = self
            .watched
            .iter()
            .filter_map(|w| w.alert.clone())
            .collect();
        on.sort_by_key(|a| std::cmp::Reverse(a.level));
        on
    }

    /// Silence the alerts that are on. Each may sound again once it is over,
    /// or when a warning becomes a danger. `true` if that changed any.
    pub fn mute(&mut self) -> bool {
        let mut changed = false;
        for alert in self.watched.iter_mut().filter_map(|w| w.alert.as_mut()) {
            changed |= !std::mem::replace(&mut alert.muted, true);
        }
        changed
    }

    /// The data stopped: every alert is over, and the engine has to start
    /// again. `true` if any was on.
    pub fn clear(&mut self) -> bool {
        self.running_since = None;
        self.end_all()
    }

    fn end_all(&mut self) -> bool {
        let mut any = false;
        for w in &mut self.watched {
            w.warning_since = None;
            w.danger_since = None;
            any |= w.alert.take().is_some();
        }
        any
    }

    /// The ECU didn't answer at `now`. After [`GONE_S`] of that the alerts
    /// are over; `true` if any was on.
    pub fn no_data(&mut self, now: f64) -> bool {
        now - self.fed_at > GONE_S && self.clear()
    }

    /// One frame of live data, by channel.
    pub fn tick(&mut self, now: f64, values: &HashMap<String, f64>) -> Tick {
        if now - self.fed_at > GONE_S {
            self.running_since = None;
        }
        self.fed_at = now;
        let read = |name: &str| values.get(name).copied().filter(|v| v.is_finite());
        for w in &mut self.watched {
            w.reads |= read(&w.rule.channel).is_some_and(|v| v != 0.);
        }
        if read("rpm").or_else(|| read("RPM")).unwrap_or(0.) >= RUNNING_RPM {
            self.ran_at = now;
            self.running_since.get_or_insert(now);
        } else if now - self.ran_at > GONE_S {
            self.running_since = None;
        }
        if !self.running_since.is_some_and(|s| now - s >= SETTLE_S) {
            return Tick {
                changed: self.end_all(),
                ..Tick::default()
            };
        }

        let under_load = read("tps").is_some_and(|t| t >= LOAD_TPS);
        let mut tick = Tick::default();
        for w in &mut self.watched {
            let value = read(&w.rule.channel)
                .filter(|_| w.reads && (under_load || !w.rule.kind.needs_load()));
            w.step(now, value, &mut tick);
        }
        tick
    }
}

impl Watched {
    fn step(&mut self, now: f64, value: Option<f64>, tick: &mut Tick) {
        let limits = self.rule.limits;
        let past = value.and_then(|v| limits.past(v, 0.));
        let level = past.map(|(level, ..)| level);
        let since = |was: Option<f64>, on: bool| on.then(|| was.unwrap_or(now));
        self.warning_since = since(self.warning_since, level.is_some());
        self.danger_since = since(self.danger_since, level == Some(Level::Danger));
        let held = |since: Option<f64>| since.is_some_and(|s| now - s >= HOLD_S);

        // Past a limit for long enough: a new alert, or a worse one.
        let reached = if held(self.danger_since) {
            Some(Level::Danger)
        } else if held(self.warning_since) {
            Some(Level::Warning)
        } else {
            None
        };
        if let (Some(v), Some(reached), Some((at, side, limit))) = (value, reached, past) {
            if self.alert.as_ref().is_none_or(|a| a.level < reached) {
                // A danger not held yet is a warning so far.
                let limit = if at == reached {
                    limit
                } else {
                    match side {
                        Side::High => limits.high_warning,
                        Side::Low => limits.low_warning,
                    }
                    .unwrap_or(limit)
                };
                let alert = Alert {
                    channel: self.rule.channel.clone(),
                    label: self.rule.label.clone(),
                    units: self.rule.units.clone(),
                    digits: self.rule.digits,
                    level: reached,
                    side,
                    limit,
                    value: v,
                    muted: false,
                };
                tick.started.push(alert.clone());
                tick.changed = true;
                self.alert = Some(alert);
            }
        }

        // Back far enough: over, or a warning again.
        let Some(alert) = &mut self.alert else {
            return;
        };
        match value.and_then(|v| limits.past(v, self.rule.span * BACK_OFF)) {
            None => {
                self.alert = None;
                tick.changed = true;
                return;
            }
            Some((level, side, limit)) if level < alert.level => {
                (alert.level, alert.side, alert.limit) = (level, side, limit);
                tick.changed = true;
            }
            _ => {}
        }

        let due = match self.sounded {
            None => true,
            Some((_, was)) if was < alert.level => true,
            Some((at, _)) if alert.level == Level::Danger => now - at >= REPEAT_S,
            // A warning sounds once, when it starts.
            Some((at, _)) => {
                now - at >= REST_S && tick.started.iter().any(|a| a.channel == alert.channel)
            }
        };
        if due && !alert.muted {
            self.sounded = Some((now, alert.level));
            tick.sound = tick.sound.max(Some(alert.level));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Level, Limits, Rule, Side, Watch};
    use std::collections::HashMap;

    fn rule(channel: &str, kind: Kind, range: (f64, f64), limits: [f64; 4]) -> Rule {
        let [low_danger, low_warning, high_warning, high_danger] = limits.map(Some);
        let limits = Limits {
            low_danger,
            low_warning,
            high_warning,
            high_danger,
        };
        Rule {
            channel: channel.into(),
            label: channel.into(),
            units: String::new(),
            digits: 0,
            kind,
            limits: limits.meant(kind, range.0, range.1),
            span: range.1 - range.0,
        }
    }

    fn coolant() -> Rule {
        rule(
            "coolant",
            Kind::Coolant,
            (-40., 140.),
            [-15., 1., 95., 110.],
        )
    }

    fn oil() -> Rule {
        rule("oil", Kind::OilPressure, (0., 750.), [35., 75., 550., 700.])
    }

    /// Feeds a watch ten frames a second and keeps what sounded.
    struct Drive {
        watch: Watch,
        now: f64,
        values: HashMap<String, f64>,
        sounds: Vec<Level>,
    }

    impl Drive {
        fn new(rules: Vec<Rule>) -> Self {
            let mut d = Drive {
                watch: Watch::new(rules),
                now: 100.,
                values: HashMap::new(),
                sounds: Vec::new(),
            };
            d.set("rpm", 3000.);
            d
        }

        /// With the engine warmed up to where alerts count.
        fn settled(rules: Vec<Rule>, values: &[(&str, f64)]) -> Self {
            let mut d = Self::new(rules);
            for (name, v) in values {
                d.set(name, *v);
            }
            d.run(6.);
            assert_eq!(d.sounds, [], "quiet to begin with");
            d
        }

        fn set(&mut self, name: &str, v: f64) {
            self.values.insert(name.into(), v);
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds * 10.).round() as usize {
                self.now += 0.1;
                self.sounds
                    .extend(self.watch.tick(self.now, &self.values).sound);
            }
        }

        fn levels(&self) -> Vec<Level> {
            self.watch.alerts().iter().map(|a| a.level).collect()
        }

        fn take(&mut self) -> Vec<Level> {
            std::mem::take(&mut self.sounds)
        }
    }

    use Level::{Danger, Warning};

    #[test]
    fn a_warning_sounds_once_and_a_danger_repeats() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        d.set("coolant", 97.);
        d.run(30.);
        assert_eq!(d.take(), [Warning]);
        let alert = &d.watch.alerts()[0];
        assert_eq!(
            (alert.limit, alert.side, alert.value),
            (95., Side::High, 97.)
        );
        d.set("coolant", 112.);
        d.run(10.);
        assert_eq!(d.take(), [Danger, Danger, Danger], "every 4 s");
        assert_eq!(d.watch.alerts()[0].limit, 110.);
    }

    #[test]
    fn a_short_spike_is_no_alert() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        for _ in 0..10 {
            d.set("coolant", 130.);
            d.run(0.5);
            d.set("coolant", 90.);
            d.run(0.5);
        }
        assert_eq!((d.take(), d.levels()), (vec![], vec![]));
    }

    #[test]
    fn a_value_hovering_around_its_limit_sounds_once() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        for _ in 0..20 {
            d.set("coolant", 95.5);
            d.run(2.);
            // Within 2 % of the range (3.6): not back yet.
            d.set("coolant", 93.);
            d.run(2.);
        }
        assert_eq!(d.take(), [Warning]);
        d.set("coolant", 90.);
        d.run(1.);
        assert_eq!(d.levels(), []);
        // Over, and back a good while later: that's news again.
        d.set("coolant", 96.);
        d.run(2.);
        assert_eq!(d.take(), [Warning]);
    }

    #[test]
    fn a_warning_that_comes_right_back_shows_without_a_sound() {
        let mut d = Drive::settled(vec![coolant()], &[]);
        d.set("coolant", 97.);
        d.run(2.);
        d.set("coolant", 80.);
        d.run(1.);
        d.set("coolant", 97.);
        d.run(2.);
        assert_eq!((d.take(), d.levels()), (vec![Warning], vec![Warning]));
    }

    #[test]
    fn muting_lasts_until_it_is_over_or_worse() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        d.set("coolant", 97.);
        d.run(2.);
        assert!(d.watch.mute());
        assert!(!d.watch.mute(), "nothing left to mute");
        d.take();
        d.set("coolant", 115.);
        d.run(2.);
        assert_eq!(d.take(), [Danger], "worse sounds again");
        d.watch.mute();
        d.run(20.);
        assert_eq!((d.take(), d.levels()), (vec![], vec![Danger]));
        // Down to a warning stays muted; over and back is a new one.
        d.set("coolant", 100.);
        d.run(2.);
        assert_eq!((d.take(), d.levels()), (vec![], vec![Warning]));
        d.set("coolant", 80.);
        d.run(2.);
        d.set("coolant", 115.);
        d.run(2.);
        assert_eq!(d.take(), [Danger]);
    }

    #[test]
    fn low_oil_pressure_only_counts_with_the_engine_running() {
        let mut d = Drive::new(vec![oil()]);
        d.set("oil", 10.);
        d.set("rpm", 0.);
        d.run(20.);
        d.set("rpm", 220.);
        d.run(20.);
        assert_eq!(d.take(), [], "stopped, then cranking");
        d.set("rpm", 900.);
        d.run(4.);
        assert_eq!(d.take(), [], "it needs a moment to build");
        d.run(3.);
        assert_eq!(d.take(), [Danger]);
        d.set("rpm", 0.);
        d.run(2.);
        assert_eq!((d.take(), d.levels()), (vec![], vec![]), "switched off");
    }

    #[test]
    fn one_bad_engine_speed_reading_does_not_end_an_alert() {
        let mut d = Drive::settled(vec![oil()], &[("oil", 300.)]);
        d.set("oil", 10.);
        d.run(2.);
        d.take();
        d.set("rpm", 0.);
        d.run(0.3);
        d.set("rpm", 3000.);
        d.run(0.3);
        assert_eq!(d.levels(), [Danger]);
    }

    #[test]
    fn a_sensor_that_is_not_fitted_stays_quiet() {
        let mut d = Drive::settled(vec![oil(), coolant()], &[("oil", 0.)]);
        d.run(20.);
        assert_eq!(d.take(), []);
        // It read something once: 0 means no pressure now.
        d.set("oil", 200.);
        d.run(1.);
        d.set("oil", 0.);
        d.run(2.);
        assert_eq!(d.take(), [Danger]);
    }

    #[test]
    fn lean_only_counts_under_load() {
        let afr = rule("afr", Kind::Mixture, (10., 19.4), [12., 13., 15., 16.]);
        let mut d = Drive::settled(vec![afr], &[("afr", 14.7), ("tps", 0.)]);
        d.set("afr", 19.);
        d.run(5.);
        assert_eq!(d.take(), [], "lifting off reads lean");
        d.set("tps", 80.);
        d.set("afr", 11.);
        d.run(5.);
        assert_eq!(d.take(), [], "rich is no alert");
        d.set("afr", 16.5);
        d.run(2.);
        assert_eq!(d.take(), [Danger]);
        d.set("tps", 5.);
        d.run(0.1);
        assert_eq!(d.levels(), []);
    }

    #[test]
    fn each_kind_watches_its_own_side() {
        let has = |kind| {
            let all = [Some(35.), Some(75.), Some(550.), Some(700.)];
            let [low_danger, low_warning, high_warning, high_danger] = all;
            let l = Limits {
                low_danger,
                low_warning,
                high_warning,
                high_danger,
            }
            .meant(kind, 0., 750.);
            (l.low_warning.is_some(), l.high_warning.is_some())
        };
        assert_eq!(has(Kind::Coolant), (false, true));
        assert_eq!(has(Kind::OilPressure), (true, false));
        assert_eq!(has(Kind::Battery), (true, true));
        assert_eq!(has(Kind::Other), (true, true));
    }

    #[test]
    fn limits_that_cannot_be_meant_are_left_out() {
        let limits = Limits {
            low_danger: Some(0.),
            low_warning: Some(f64::NAN),
            high_warning: Some(10.),
            high_danger: Some(-500.),
        };
        assert!(limits.meant(Kind::Other, 0., 10.).is_empty());
        // A warning past its danger.
        let limits = Limits {
            high_warning: Some(9.),
            high_danger: Some(8.),
            ..Limits::default()
        }
        .meant(Kind::Other, 0., 10.);
        assert_eq!((limits.high_warning, limits.high_danger), (None, Some(8.)));
    }

    #[test]
    fn losing_the_ecu_ends_the_alerts_and_starts_the_wait_again() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        d.set("coolant", 120.);
        d.run(2.);
        d.take();
        assert!(!d.watch.no_data(d.now + 0.5), "one missed frame");
        assert!(d.watch.no_data(d.now + 2.));
        assert_eq!(d.levels(), []);
        d.now += 2.;
        d.run(4.);
        assert_eq!(d.take(), []);
    }

    #[test]
    fn new_rules_keep_an_alert_whose_limits_are_the_same() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        d.set("coolant", 97.);
        d.run(2.);
        d.watch.set_rules(vec![oil(), coolant()]);
        assert_eq!(d.levels(), [Warning]);
        d.watch.set_rules(vec![oil()]);
        assert_eq!(d.levels(), []);
    }

    #[test]
    fn a_missing_or_broken_reading_is_no_alert() {
        let mut d = Drive::settled(vec![coolant()], &[("coolant", 90.)]);
        d.set("coolant", f64::INFINITY);
        d.run(3.);
        d.values.remove("coolant");
        d.run(3.);
        assert_eq!((d.take(), d.levels()), (vec![], vec![]));
    }
}
