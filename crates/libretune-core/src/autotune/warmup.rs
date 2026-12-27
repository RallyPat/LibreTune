//! AutoTune for the warm-up enrichment curve.
//!
//! AutoTune corrects the fuel table and leaves out everything below its
//! coolant limit. This takes what it leaves out: while the engine warms up,
//! each steady sample says how much enrichment would have met the target,
//!
//! ```text
//! wanted = enrichment then × measured / target × closed-loop correction
//! ```
//!
//! and the curve is fitted to all of them. The ECU interpolates between the
//! curve's points, so a sample between two points speaks for both; a fit
//! that does the same doesn't bend one point to make up for the other, which
//! putting each sample in its nearest point would.
//!
//! Samples count by the time they cover, not by their number, so a log at
//! 100 samples a second weighs the same as one at 10.
//!
//! The mixture is only as right as the fuel table under it: an error there
//! is an error at every temperature. The warm samples measure it
//! ([`Report::warm_error`]), so the view can say when to tune that first.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::{normalise_to_afr, AFR_RAIL_HIGH, AFR_RAIL_LOW, LAMBDA_AFR_THRESHOLD, STOICH_AFR};

/// Below this the engine isn't running (cranking, stopped), rpm.
const RUNNING_RPM: f64 = 400.;
/// After a start, even when the ECU says its after-start enrichment is over.
const START_S: f64 = 5.;
/// How long the engine has to have been steady: longer than the exhaust
/// takes to reach the sensor, so the reading belongs to what is seen now.
const STEADY_S: f64 = 1.5;
/// What still counts as steady over that time. Cold idles hunt.
const STEADY_RPM: f64 = 150.;
const STEADY_TPS: f64 = 3.;
/// The target may move this much (of itself) while steady.
const STEADY_TARGET: f64 = 0.02;
/// A mixture that hasn't moved at all for this long isn't being measured: a
/// controller sends one value while its sensor heats up.
const STUCK_S: f64 = 10.;
/// No sample stands for longer than this: a gap in a log isn't driving.
const LONGEST_SAMPLE_S: f64 = 0.5;
/// A point with less steady running than this near it keeps its value.
pub const ENOUGH_S: f64 = 8.;
/// How many seconds' worth of samples the current value counts for. It
/// keeps a point with little data near where it was.
const PRIOR_S: f64 = 3.;
/// Warm running needed before the fuel table can be judged.
const ENOUGH_WARM_S: f64 = 20.;
/// The fuel table is far enough off, warm, to say so.
pub const WARM_ERROR: f64 = 0.04;

/// What the user can change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// From here the engine is warm: AutoTune's part, the curve's points
    /// stay. In the curve's own unit.
    pub warm_from: f64,
    /// Seconds left out after a start when the ECU doesn't report its
    /// after-start enrichment.
    pub skip_after_start_s: f64,
    /// The most a point may move, in % of its value.
    pub max_change_pct: f64,
    /// Aim richer when cold, by the definition's own offsets.
    pub richer_when_cold: bool,
}

impl Settings {
    /// The defaults, for a curve in °C or °F.
    pub fn for_units(celsius: bool) -> Self {
        Self {
            warm_from: if celsius { 70. } else { 160. },
            ..Self::default()
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            warm_from: 70.,
            skip_after_start_s: 30.,
            max_change_pct: 20.,
            richer_when_cold: true,
        }
    }
}

/// The curve being tuned, as the tune has it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Curve {
    /// Coolant temperatures, rising.
    pub temps: Vec<f64>,
    pub values: Vec<f64>,
    /// The smallest step the ECU can store.
    pub step: f64,
    /// What the ECU can store.
    pub min: f64,
    pub max: f64,
    /// Values are % (100: no enrichment) rather than a factor (1).
    pub percent: bool,
    /// Added to a value first: 100 where 0 means no enrichment.
    pub offset: f64,
}

impl Curve {
    /// Speeduino and MegaSquirt keep %, the rusEFI family a factor, and not
    /// every definition gives the unit. No engine needs ten times the fuel,
    /// so the values themselves tell.
    pub fn is_percent(units: &str, values: &[f64], offset: f64) -> bool {
        offset != 0. || units.contains('%') || values.iter().any(|v| *v > 10.)
    }

    fn factor(&self, value: f64) -> f64 {
        (value + self.offset) / if self.percent { 100. } else { 1. }
    }

    fn value(&self, factor: f64) -> f64 {
        factor * if self.percent { 100. } else { 1. } - self.offset
    }

    /// The points either side of `temp` and how much the first counts.
    /// Outside the curve the ECU holds its end value.
    fn at(&self, temp: f64) -> (usize, usize, f64) {
        let last = self.temps.len() - 1;
        if temp <= self.temps[0] {
            return (0, 0, 1.);
        }
        if temp >= self.temps[last] {
            return (last, last, 1.);
        }
        let hi = self.temps.partition_point(|t| *t <= temp).min(last);
        let lo = hi - 1;
        let gap = self.temps[hi] - self.temps[lo];
        let far = if gap > 0. {
            (temp - self.temps[lo]) / gap
        } else {
            0.
        };
        (lo, hi, 1. - far)
    }

    fn factor_at(&self, temp: f64) -> f64 {
        let (lo, hi, near) = self.at(temp);
        self.factor(self.values[lo]) * near + self.factor(self.values[hi]) * (1. - near)
    }
}

/// Offsets to the target by coolant temperature, as the definition has them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TargetOffset {
    pub temps: Vec<f64>,
    pub offsets: Vec<f64>,
}

impl TargetOffset {
    fn at(&self, temp: f64) -> f64 {
        crate::curve_plot::value_at_x(&self.temps, &self.offsets, temp).unwrap_or(0.)
    }

    /// `target` (AFR or lambda) with the offset for `temp`, as AFR. The
    /// rusEFI family gives the offsets in AFR for a lambda target too: one
    /// larger than any lambda offset could be is taken as AFR.
    pub fn apply(&self, target: f64, temp: f64) -> f64 {
        let offset = self.at(temp);
        let lambda = target < LAMBDA_AFR_THRESHOLD;
        let in_afr = self.offsets.iter().any(|o| o.abs() > 0.5);
        let offset = if lambda && !in_afr {
            offset * STOICH_AFR
        } else {
            offset
        };
        normalise_to_afr(target) + offset
    }
}

/// One reading of the engine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sample {
    pub time_s: f64,
    pub rpm: f64,
    pub coolant: f64,
    /// AFR or lambda.
    pub mixture: f64,
    /// The target, AFR, its cold offset included.
    pub target: f64,
    pub tps: Option<f64>,
    /// The ECU's warm-up enrichment then, as it reports it. Without it the
    /// curve is taken to have been the one in the tune.
    pub enrichment: Option<f64>,
    /// The closed-loop correction then, as reported.
    pub closed_loop: Option<f64>,
    /// The after-start enrichment then, as reported.
    pub after_start: Option<f64>,
    pub fuel_cut: Option<bool>,
    pub accel: Option<bool>,
    /// The definition's own filter that leaves it out.
    pub declared: Option<String>,
}

/// Why a sample was left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum Left {
    NotRunning,
    JustStarted,
    NoMixture,
    StuckMixture,
    FuelCut,
    Accelerating,
    Unsteady,
    /// By a filter of the definition's.
    Declared(String),
}

impl Left {
    pub fn words(&self) -> &str {
        match self {
            Left::NotRunning => "Engine not running",
            Left::JustStarted => "Just after a start",
            Left::NoMixture => "No usable mixture reading",
            Left::StuckMixture => "Mixture reading not moving",
            Left::FuelCut => "Fuel cut",
            Left::Accelerating => "Acceleration enrichment",
            Left::Unsteady => "Not steady",
            Left::Declared(label) => label,
        }
    }
}

/// What a sample was used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Used {
    /// The curve, nearest this point.
    Point(usize),
    /// Checking the fuel table, the engine being warm.
    Warm,
}

/// What became of a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Outcome {
    Changed,
    /// It wanted to move further than it may in one go.
    Limited,
    /// The value it has is right.
    Kept,
    /// Too little steady running near it.
    TooFew,
    /// The engine is warm here.
    Warm,
}

/// One point of the curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    pub temp: f64,
    pub current: f64,
    /// The same as `current` unless the outcome is a change.
    pub suggested: f64,
    /// Steady running that spoke for it.
    pub seconds: f64,
    /// Mean AFR measured near it, and its target.
    pub measured: Option<f64>,
    pub target: Option<f64>,
    pub outcome: Outcome,
}

impl Point {
    pub fn changes(&self) -> bool {
        matches!(self.outcome, Outcome::Changed | Outcome::Limited)
    }
}

/// How a warm-up went.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub points: Vec<Point>,
    /// What the engine asked for, a value per degree of coolant seen: a
    /// temperature and a value, both in the curve's units.
    pub seen: Vec<(f64, f64)>,
    /// Seconds used for the curve.
    pub used_s: f64,
    /// Seconds left out, the most first.
    pub left_out: Vec<(Left, f64)>,
    /// How far the mixture was from its target with the engine warm (0.05:
    /// 5 % lean), after enough warm running to tell.
    pub warm_error: Option<f64>,
    /// The coldest and warmest coolant seen with the engine running.
    pub coolant: Option<(f64, f64)>,
    /// The ECU's enrichment was in the samples, not taken from the tune.
    pub enrichment_seen: bool,
    pub closed_loop_seen: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    measured: f64,
    target: f64,
    seconds: f64,
}

/// A warm-up being watched, live or from a log.
#[derive(Debug, Clone)]
pub struct Warmup {
    curve: Curve,
    settings: Settings,
    /// The fit's normal equations: each point with itself, with the next,
    /// and with what was wanted.
    own: Vec<f64>,
    next: Vec<f64>,
    wanted: Vec<f64>,
    near: Vec<Sum>,
    /// By whole degree: Σ temperature, Σ factor wanted, seconds.
    seen: BTreeMap<i64, (f64, f64, f64)>,
    /// Σ log(wanted / given), and seconds, warm.
    warm: (f64, f64),
    left_out: Vec<(Left, f64)>,
    used_s: f64,
    coolant: Option<(f64, f64)>,
    enrichment_seen: bool,
    closed_loop_seen: bool,
    last_time: Option<f64>,
    running_since: Option<f64>,
    /// What isn't normal running happened last then.
    disturbed: Option<f64>,
    /// The mixture reading and since when it has been that.
    stuck: Option<(f64, f64)>,
    recent: VecDeque<(f64, f64, f64, f64)>,
}

impl Warmup {
    /// `None` when the curve can't be tuned: no points, or temperatures out
    /// of order.
    pub fn new(curve: Curve, settings: Settings) -> Option<Self> {
        let n = curve.temps.len();
        let sound = n >= 2
            && curve.values.len() == n
            && curve.temps.windows(2).all(|w| w[0] <= w[1])
            && curve.temps[0] < curve.temps[n - 1]
            && curve.values.iter().all(|v| curve.factor(*v) > 0.);
        sound.then(|| Self {
            curve,
            settings,
            own: vec![0.; n],
            next: vec![0.; n],
            wanted: vec![0.; n],
            near: vec![Sum::default(); n],
            seen: BTreeMap::new(),
            warm: (0., 0.),
            left_out: Vec::new(),
            used_s: 0.,
            coolant: None,
            enrichment_seen: false,
            closed_loop_seen: false,
            last_time: None,
            running_since: None,
            disturbed: None,
            stuck: None,
            recent: VecDeque::new(),
        })
    }

    pub fn curve(&self) -> &Curve {
        &self.curve
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Take a sample; the times have to rise.
    pub fn feed(&mut self, s: &Sample) -> Result<Used, Left> {
        let gap = self.last_time.map_or(0., |t| s.time_s - t);
        if gap < 0. || gap > STUCK_S {
            // Another drive: nothing known of what came before.
            self.running_since = None;
            self.recent.clear();
            self.stuck = None;
        }
        let dt = gap.clamp(0., LONGEST_SAMPLE_S);
        self.last_time = Some(s.time_s);
        let verdict = self.judge(s);
        match &verdict {
            Ok(_) => self.count(s, dt),
            Err(why) => match self.left_out.iter_mut().find(|(l, _)| l == why) {
                Some((_, seconds)) => *seconds += dt,
                None => self.left_out.push((why.clone(), dt)),
            },
        }
        verdict
    }

    /// Whether a sample counts, and for what.
    fn judge(&mut self, s: &Sample) -> Result<Used, Left> {
        let now = s.time_s;
        if !s.rpm.is_finite() || s.rpm < RUNNING_RPM {
            self.running_since = None;
            self.recent.clear();
            return Err(Left::NotRunning);
        }
        let since = now - *self.running_since.get_or_insert(now);
        let (cold, hot) = self.coolant.get_or_insert((s.coolant, s.coolant));
        *cold = cold.min(s.coolant);
        *hot = hot.max(s.coolant);

        let tps = s.tps.unwrap_or(0.);
        self.recent.push_back((now, s.rpm, tps, s.target));
        // One sample older than the window stays, to show it is covered.
        while self.recent.len() > 1 && self.recent[1].0 <= now - STEADY_S {
            self.recent.pop_front();
        }
        if self.stuck.is_none_or(|(value, _)| value != s.mixture) {
            self.stuck = Some((s.mixture, now));
        }

        let after_start = s.after_start.and_then(plain_factor);
        let starting = match after_start {
            Some(f) => f > 1.005 || since < START_S,
            None => since < self.settings.skip_after_start_s.max(START_S),
        };
        if starting {
            return Err(Left::JustStarted);
        }
        if s.fuel_cut == Some(true) {
            self.disturbed = Some(now);
            return Err(Left::FuelCut);
        }
        if s.accel == Some(true) {
            self.disturbed = Some(now);
            return Err(Left::Accelerating);
        }
        if let Some(label) = &s.declared {
            self.disturbed = Some(now);
            return Err(Left::Declared(label.clone()));
        }
        let afr = normalise_to_afr(s.mixture);
        if !(AFR_RAIL_LOW..=AFR_RAIL_HIGH).contains(&afr)
            || !(AFR_RAIL_LOW..=AFR_RAIL_HIGH).contains(&s.target)
            || !s.coolant.is_finite()
        {
            return Err(Left::NoMixture);
        }
        if self.stuck.is_some_and(|(_, since)| now - since >= STUCK_S) {
            return Err(Left::StuckMixture);
        }
        if self.disturbed.is_some_and(|t| now - t < STEADY_S) || !self.steady(now) {
            return Err(Left::Unsteady);
        }
        if s.coolant >= self.settings.warm_from {
            return Ok(Used::Warm);
        }
        let (lo, hi, near) = self.curve.at(s.coolant);
        Ok(Used::Point(if near >= 0.5 { lo } else { hi }))
    }

    fn steady(&self, now: f64) -> bool {
        let covered = self
            .recent
            .front()
            .is_some_and(|(t, ..)| now - t >= STEADY_S * 0.99);
        let span = |f: fn(&(f64, f64, f64, f64)) -> f64| {
            let (lo, hi) = self
                .recent
                .iter()
                .map(f)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                });
            (hi - lo, hi)
        };
        let (target, most) = span(|r| r.3);
        covered
            && span(|r| r.1).0 <= STEADY_RPM * 2.
            && span(|r| r.2).0 <= STEADY_TPS
            && target <= most * STEADY_TARGET
    }

    fn count(&mut self, s: &Sample, dt: f64) {
        let afr = normalise_to_afr(s.mixture);
        let reported = s.enrichment.and_then(|v| self.reported_factor(v));
        self.enrichment_seen |= reported.is_some();
        let closed = s.closed_loop.and_then(plain_factor);
        self.closed_loop_seen |= closed.is_some();
        let error = afr / s.target * closed.unwrap_or(1.);
        if s.coolant >= self.settings.warm_from {
            self.warm.0 += error.ln() * dt;
            self.warm.1 += dt;
            return;
        }
        let given = reported.unwrap_or_else(|| self.curve.factor_at(s.coolant));
        let wanted = given * error;
        self.used_s += dt;
        let seen = self.seen.entry(s.coolant.floor() as i64).or_default();
        seen.0 += s.coolant * dt;
        seen.1 += wanted * dt;
        seen.2 += dt;
        let (lo, hi, near) = self.curve.at(s.coolant);
        let far = 1. - near;
        self.own[lo] += near * near * dt;
        self.wanted[lo] += near * wanted * dt;
        if hi != lo {
            self.own[hi] += far * far * dt;
            self.next[lo] += near * far * dt;
            self.wanted[hi] += far * wanted * dt;
        }
        for (i, w) in [(lo, near), (hi, far)] {
            let sum = &mut self.near[i];
            sum.measured += afr * w * dt;
            sum.target += s.target * w * dt;
            sum.seconds += w * dt;
        }
    }

    /// The enrichment the ECU reports as a factor: a percent or a factor,
    /// whatever the curve is in.
    fn reported_factor(&self, v: f64) -> Option<f64> {
        if self.curve.offset != 0. {
            let f = (v + self.curve.offset) / 100.;
            return (0.5..=10.).contains(&f).then_some(f);
        }
        plain_factor(v)
    }

    /// The curve these samples ask for.
    pub fn report(&self) -> Report {
        let n = self.curve.temps.len();
        let current: Vec<f64> = self
            .curve
            .values
            .iter()
            .map(|v| self.curve.factor(*v))
            .collect();
        let is_warm = |i: usize| self.curve.temps[i] >= self.settings.warm_from;
        let fitted: Vec<bool> = (0..n)
            .map(|i| !is_warm(i) && self.near[i].seconds >= ENOUGH_S)
            .collect();
        let fit = self.fit(&current, &fitted);

        let points = (0..n)
            .map(|i| {
                let near = self.near[i];
                let mean = |sum: f64| (near.seconds > 0.).then_some(sum / near.seconds);
                let value = self.curve.values[i];
                let (suggested, outcome) = if is_warm(i) {
                    (value, Outcome::Warm)
                } else if !fitted[i] {
                    (value, Outcome::TooFew)
                } else {
                    self.settle(i, current[i], fit[i])
                };
                Point {
                    temp: self.curve.temps[i],
                    current: value,
                    suggested,
                    seconds: near.seconds,
                    measured: mean(near.measured),
                    target: mean(near.target),
                    outcome,
                }
            })
            .collect();
        let mut left_out = self.left_out.clone();
        left_out.sort_by(|a, b| b.1.total_cmp(&a.1));
        Report {
            points,
            seen: self
                .seen
                .values()
                .filter(|(_, _, seconds)| *seconds > 0.)
                .map(|(t, wanted, seconds)| (t / seconds, self.curve.value(wanted / seconds)))
                .collect(),
            used_s: self.used_s,
            left_out,
            warm_error: (self.warm.1 >= ENOUGH_WARM_S)
                .then(|| (self.warm.0 / self.warm.1).exp() - 1.),
            coolant: self.coolant,
            enrichment_seen: self.enrichment_seen,
            closed_loop_seen: self.closed_loop_seen,
        }
    }

    /// What a fitted point comes to within its limits.
    fn settle(&self, i: usize, current: f64, fit: f64) -> (f64, Outcome) {
        let c = &self.curve;
        let most = current * self.settings.max_change_pct.max(0.) / 100.;
        // Warming up never takes fuel away.
        let floor = current.min(1.);
        let wish = fit.max(floor);
        let held = wish.clamp(current - most, current + most);
        let (lo, hi) = (c.min.min(c.max), c.min.max(c.max));
        let step = if c.step > 0. { c.step } else { 1e-6 };
        let value = c.values[i];
        let mut to = c.value(held).clamp(lo, hi);
        to = value + ((to - value) / step).round() * step;
        if (to - value).abs() < step * 0.5 {
            (value, Outcome::Kept)
        } else if (held - wish).abs() > 1e-9 {
            (to, Outcome::Limited)
        } else {
            (to, Outcome::Changed)
        }
    }

    /// Least squares over the points `fitted`, the others held where they
    /// are: a tridiagonal system, since a sample speaks for two neighbours.
    fn fit(&self, current: &[f64], fitted: &[bool]) -> Vec<f64> {
        let n = current.len();
        let mut diag = vec![1.; n];
        let mut up = vec![0.; n];
        let mut rhs = current.to_vec();
        for i in (0..n).filter(|i| fitted[*i]) {
            diag[i] = self.own[i] + PRIOR_S;
            rhs[i] = self.wanted[i] + PRIOR_S * current[i];
            if i > 0 && !fitted[i - 1] {
                rhs[i] -= self.next[i - 1] * current[i - 1];
            }
            if i + 1 < n {
                if fitted[i + 1] {
                    up[i] = self.next[i];
                } else {
                    rhs[i] -= self.next[i] * current[i + 1];
                }
            }
        }
        for i in 1..n {
            let m = up[i - 1] / diag[i - 1];
            diag[i] -= m * up[i - 1];
            rhs[i] -= m * rhs[i - 1];
        }
        for i in (0..n).rev() {
            if i + 1 < n {
                rhs[i] -= up[i] * rhs[i + 1];
            }
            rhs[i] /= diag[i];
        }
        rhs
    }
}

/// A correction the ECU reports, as a factor: 105 (%) or 1.05. `None` for
/// what can't be one, such as the 0 of a channel nothing fills.
fn plain_factor(v: f64) -> Option<f64> {
    let f = if v > 10. { v / 100. } else { v };
    (0.5..=10.).contains(&f).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::{Curve, Left, Outcome, Report, Sample, Settings, TargetOffset, Used, Warmup};

    const TEMPS: [f64; 6] = [-20., 0., 20., 40., 60., 80.];

    fn percent(values: [f64; 6]) -> Curve {
        Curve {
            temps: TEMPS.to_vec(),
            values: values.to_vec(),
            step: 1.,
            min: 0.,
            max: 255.,
            percent: true,
            offset: 0.,
        }
    }

    const NOW: [f64; 6] = [180., 160., 140., 120., 110., 100.];

    fn at(values: &[f64], temp: f64) -> f64 {
        crate::curve_plot::value_at_x(&TEMPS, values, temp).unwrap()
    }

    /// A start at `from` °C, 10 samples a second, a degree every 3 s until
    /// 90, with an engine that needs `needs` and gets `has` (both %).
    fn drive(from: f64, has: &[f64], needs: &[f64], hz: f64) -> Vec<Sample> {
        let total = (90. - from) * 3. + 60.;
        (0..(total * hz) as usize)
            .map(|i| {
                let t = i as f64 / hz;
                let coolant = (from + t / 3.).min(90.);
                let lean = at(needs, coolant) / at(has, coolant);
                // A living sensor: never quite the same twice.
                let noise = [0.05, -0.03, 0.02, -0.04][i % 4];
                Sample {
                    time_s: t,
                    rpm: 1100. + (i % 7) as f64 * 5.,
                    coolant,
                    mixture: 14.7 * lean + noise,
                    target: 14.7,
                    tps: Some(1.),
                    enrichment: Some(at(has, coolant)),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn run(curve: Curve, settings: Settings, samples: &[Sample]) -> Report {
        let mut w = Warmup::new(curve, settings).unwrap();
        for s in samples {
            let _ = w.feed(s);
        }
        w.report()
    }

    fn values(r: &Report) -> Vec<f64> {
        r.points.iter().map(|p| p.suggested.round()).collect()
    }

    #[test]
    fn the_curve_the_engine_needs_is_found() {
        let needs = [180., 176., 150., 126., 106., 100.];
        let r = run(
            percent(NOW),
            Settings::default(),
            &drive(-5., &NOW, &needs, 10.),
        );
        let got = values(&r);
        // Nothing drove near -20; warm points aren't the curve's to tune.
        assert_eq!(got[0], 180.);
        assert_eq!(r.points[0].outcome, Outcome::TooFew);
        assert_eq!(got[5], 100.);
        assert_eq!(r.points[5].outcome, Outcome::Warm);
        for (i, need) in needs.iter().enumerate().take(5).skip(2) {
            assert!((got[i] - need).abs() <= 2., "{got:?}, needs {needs:?}");
            assert_eq!(r.points[i].outcome, Outcome::Changed);
        }
        assert!(r.warm_error.unwrap().abs() < 0.01, "{:?}", r.warm_error);
        assert!(r.enrichment_seen && !r.closed_loop_seen);
        assert_eq!(r.coolant, Some((-5., 90.)));
        let (temp, asked) = r.seen[r.seen.len() / 2];
        assert!((asked - at(&needs, temp)).abs() < 1.5, "{temp}: {asked}");
    }

    #[test]
    fn a_right_curve_is_left_alone() {
        let r = run(
            percent(NOW),
            Settings::default(),
            &drive(-15., &NOW, &NOW, 10.),
        );
        assert_eq!(values(&r), NOW);
        assert!(r.points.iter().all(|p| !p.changes()));
    }

    #[test]
    fn a_factor_curve_and_its_channel_work_the_same() {
        let needs = [180., 160., 154., 132., 116., 100.];
        let mut samples = drive(0., &NOW, &needs, 10.);
        for s in &mut samples {
            s.enrichment = s.enrichment.map(|v| v / 100.);
            s.mixture /= 14.7;
        }
        let curve = Curve {
            values: NOW.iter().map(|v| v / 100.).collect(),
            step: 0.02,
            max: 5.,
            percent: false,
            ..percent(NOW)
        };
        let r = run(curve, Settings::default(), &samples);
        assert!((r.points[3].suggested - 1.32).abs() < 0.03, "{r:?}");
        assert!(Curve::is_percent("%", &[1.], 0.));
        assert!(Curve::is_percent("", &NOW, 0.));
        assert!(!Curve::is_percent("ratio", &[1.8, 1.], 0.));
    }

    #[test]
    fn a_curve_that_starts_from_nothing_adds_its_offset() {
        // 80 means 180 %.
        let has = NOW.map(|v| v - 100.);
        let needs = [180., 160., 150., 129., 110., 100.];
        let mut samples = drive(0., &NOW, &needs, 10.);
        for s in &mut samples {
            s.enrichment = s.enrichment.map(|v| v - 100.);
        }
        let curve = Curve {
            offset: 100.,
            ..percent(has)
        };
        let r = run(curve, Settings::default(), &samples);
        assert!((r.points[3].suggested - 29.).abs() <= 2., "{r:?}");
    }

    #[test]
    fn a_log_made_with_another_curve_still_finds_what_is_needed() {
        // The enrichment in the log counts, not the tune's.
        let then = [150., 140., 125., 112., 104., 100.];
        let needs = [180., 160., 140., 120., 110., 100.];
        let samples = drive(0., &then, &needs, 10.);
        let r = run(percent(NOW), Settings::default(), &samples);
        assert!((r.points[3].suggested - 120.).abs() <= 2., "{r:?}");
        // Without it, the curve is taken to be the tune's: said so.
        let blind: Vec<Sample> = samples
            .into_iter()
            .map(|s| Sample {
                enrichment: None,
                ..s
            })
            .collect();
        assert!(!run(percent(NOW), Settings::default(), &blind).enrichment_seen);
    }

    #[test]
    fn what_the_closed_loop_added_is_needed_too() {
        let needs = [180., 160., 154., 132., 116., 100.];
        let samples: Vec<Sample> = drive(0., &NOW, &needs, 10.)
            .into_iter()
            .map(|s| {
                // The loop met the target by adding the fuel itself.
                let added = s.mixture / 14.7;
                Sample {
                    closed_loop: Some(added * 100.),
                    mixture: 14.7 + if s.time_s % 0.2 < 0.1 { 0.03 } else { -0.03 },
                    ..s
                }
            })
            .collect();
        let r = run(percent(NOW), Settings::default(), &samples);
        assert!((r.points[3].suggested - 132.).abs() <= 2., "{r:?}");
        assert!(r.closed_loop_seen);
    }

    #[test]
    fn a_point_moves_no_further_than_it_may_and_never_below_none() {
        let far = [225., 200., 175., 154., 140., 100.];
        let r = run(
            percent(NOW),
            Settings::default(),
            &drive(0., &NOW, &far, 10.),
        );
        assert_eq!(r.points[3].outcome, Outcome::Limited);
        assert_eq!(r.points[3].suggested, 144.);
        // Rich everywhere: down to no enrichment, not under it.
        let less = [95.; 6];
        let settings = Settings {
            max_change_pct: 50.,
            ..Default::default()
        };
        let r = run(percent(NOW), settings, &drive(0., &NOW, &less, 10.));
        assert!(values(&r).iter().all(|v| *v >= 100.), "{r:?}");
        assert_eq!(r.points[4].suggested, 100.);
    }

    #[test]
    fn a_fast_log_counts_the_same_as_a_slow_one() {
        let needs = [180., 176., 150., 126., 106., 100.];
        let slow = run(
            percent(NOW),
            Settings::default(),
            &drive(0., &NOW, &needs, 5.),
        );
        let fast = run(
            percent(NOW),
            Settings::default(),
            &drive(0., &NOW, &needs, 50.),
        );
        assert_eq!(values(&slow), values(&fast));
        assert!((slow.used_s - fast.used_s).abs() < 2.);
    }

    #[test]
    fn a_fuel_table_that_is_off_shows_warm() {
        let off = NOW.map(|v| v * 1.08);
        let r = run(
            percent(NOW),
            Settings::default(),
            &drive(20., &NOW, &off, 10.),
        );
        assert!((r.warm_error.unwrap() - 0.08).abs() < 0.01, "{r:?}");
        // Too little warm running to tell.
        let short: Vec<Sample> = drive(20., &NOW, &off, 10.)
            .into_iter()
            .filter(|s| s.coolant < 72.)
            .collect();
        assert_eq!(
            run(percent(NOW), Settings::default(), &short).warm_error,
            None
        );
    }

    fn verdicts(samples: &[Sample]) -> Vec<Result<Used, Left>> {
        let mut w = Warmup::new(percent(NOW), Settings::default()).unwrap();
        samples.iter().map(|s| w.feed(s)).collect()
    }

    #[test]
    fn the_first_moments_after_a_start_are_left_out() {
        let mut samples = drive(10., &NOW, &NOW, 10.);
        let v = verdicts(&samples);
        assert_eq!(v[100], Err(Left::JustStarted));
        assert_eq!(v[290], Err(Left::JustStarted));
        assert_eq!(v[305], Ok(Used::Point(2)));
        // The ECU says when its after-start enrichment is over.
        for s in &mut samples {
            s.after_start = Some(if s.time_s < 12. { 1.3 } else { 1. });
        }
        let v = verdicts(&samples);
        assert_eq!(v[110], Err(Left::JustStarted));
        assert!(v[125].is_ok());
        // A stall and a new start begin it again.
        samples[600].rpm = 0.;
        samples[600].after_start = None;
        let v = verdicts(&samples);
        assert_eq!(v[600], Err(Left::NotRunning));
        assert_eq!(v[640], Err(Left::JustStarted));
        assert!(v[660].is_ok());
    }

    #[test]
    fn what_isnt_steady_running_is_left_out_with_what_follows_it() {
        let mut samples = drive(10., &NOW, &NOW, 10.);
        samples[400].fuel_cut = Some(true);
        samples[450].accel = Some(true);
        samples[500].declared = Some("Overrun".into());
        for s in &mut samples[550..] {
            s.tps = Some(9.);
        }
        samples[650].mixture = 22.;
        let v = verdicts(&samples);
        assert_eq!(v[400], Err(Left::FuelCut));
        assert_eq!(v[410], Err(Left::Unsteady));
        assert!(v[420].is_ok());
        assert_eq!(v[450], Err(Left::Accelerating));
        assert_eq!(v[500], Err(Left::Declared("Overrun".into())));
        assert_eq!(v[550], Err(Left::Unsteady));
        assert!(v[570].is_ok());
        assert_eq!(v[650], Err(Left::NoMixture));
        assert!(v[651].is_ok(), "one bad reading isn't a disturbance");
    }

    #[test]
    fn a_sensor_still_heating_up_isnt_a_measurement() {
        let mut samples = drive(10., &NOW, &NOW, 10.);
        for s in &mut samples[..600] {
            s.mixture = 14.7;
        }
        let v = verdicts(&samples);
        assert_eq!(v[590], Err(Left::StuckMixture));
        assert!(v[610].is_ok());
        assert!(v[..600].iter().all(|v| v.is_err()));
    }

    #[test]
    fn another_drive_in_the_same_log_starts_over() {
        let mut samples = drive(10., &NOW, &NOW, 10.);
        for s in &mut samples[700..] {
            s.time_s += 3600.;
        }
        let v = verdicts(&samples);
        assert!(v[699].is_ok());
        assert_eq!(v[700], Err(Left::JustStarted));
        let r = run(percent(NOW), Settings::default(), &samples);
        assert!(
            r.used_s < 200.,
            "the hour between isn't driving: {}",
            r.used_s
        );
    }

    #[test]
    fn a_cold_target_is_offset_in_its_own_unit() {
        let afr = TargetOffset {
            temps: vec![-40., 80.],
            offsets: vec![-1.5, 0.],
        };
        assert!((afr.apply(14.7, -40.) - 13.2).abs() < 1e-9);
        assert!((afr.apply(14.7, 20.) - 13.95).abs() < 1e-9);
        // AFR offsets on a lambda target, as the rusEFI family writes them.
        assert!((afr.apply(1., -40.) - 13.2).abs() < 1e-9);
        let lambda = TargetOffset {
            temps: vec![-40., 80.],
            offsets: vec![-0.1, 0.],
        };
        assert!((lambda.apply(1., -40.) - 13.23).abs() < 1e-9);
        assert_eq!(TargetOffset::default().apply(1., 0.), 14.7);
    }

    #[test]
    fn a_curve_that_cant_be_tuned_is_refused() {
        let with = |temps: Vec<f64>, values: Vec<f64>| Curve {
            temps,
            values,
            ..percent(NOW)
        };
        for bad in [
            with(vec![], vec![]),
            with(vec![1., 0.], vec![100., 100.]),
            with(vec![5., 5.], vec![100., 100.]),
            with(vec![0., 1.], vec![100.]),
            with(vec![0., 1.], vec![0., 0.]),
        ] {
            assert!(Warmup::new(bad, Settings::default()).is_none());
        }
    }
}
