//! Events found in a log: full-throttle pulls, knock, overrun fuel cut
//! and the rev limiter, each a stretch of time. The Log tab marks them
//! on its overview and steps through them; Compare lines two logs up at
//! their first pull.
//!
//! Pure: the channels come in as columns (the backend picks which log
//! channel stands for what, see `libretune_backend::log_lens`).

use serde::{Deserialize, Serialize};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventKind {
    /// Throttle wide open for a while.
    Pull,
    /// The ECU took timing out for knock, or counted knock.
    Knock,
    /// Overrun fuel cut.
    FuelCut,
    /// At the rev limiter.
    RevLimit,
    /// Put in by the user while recording (Space); a moment, not a
    /// stretch. Not found in the data: read from the log.
    Marker,
}

impl EventKind {
    pub const ALL: [EventKind; 5] = [
        EventKind::Marker,
        EventKind::Pull,
        EventKind::Knock,
        EventKind::FuelCut,
        EventKind::RevLimit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EventKind::Pull => "Pull",
            EventKind::Knock => "Knock",
            EventKind::FuelCut => "Fuel cut",
            EventKind::RevLimit => "Rev limiter",
            EventKind::Marker => "Marker",
        }
    }
}

/// One event: what, from when to when (seconds from the log's start).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogEvent {
    pub kind: EventKind,
    pub start: f64,
    pub end: f64,
}

/// Throttle at or above this (%) is wide open.
pub const PULL_TPS: f32 = 90.0;
/// A pull lasts at least this long (s).
pub const PULL_SHORTEST: f64 = 1.0;
/// Fuel cut shorter than this (s) isn't marked: a flag flickering.
pub const CUT_SHORTEST: f64 = 0.3;
/// Within this much (rpm) of the hard limit is at the limiter.
pub const LIMIT_MARGIN: f64 = 50.0;
/// Stretches of one kind closer than this (s) are one event.
pub const JOIN_GAP: f64 = 0.5;

/// The columns events are read from; any can be missing.
#[derive(Default)]
pub struct EventSources<'a> {
    pub time: &'a [f64],
    /// Throttle position, %.
    pub tps: Option<&'a [f32]>,
    /// Timing taken out for knock, degrees.
    pub knock_retard: Option<&'a [f32]>,
    /// A running count of knock events.
    pub knock_count: Option<&'a [f32]>,
    /// A flag, non-zero in overrun fuel cut.
    pub fuel_cut: Option<&'a [f32]>,
    /// A flag, non-zero at the rev limiter.
    pub rev_limit: Option<&'a [f32]>,
    /// Engine speed and the tune's hard limit, when no flag says it.
    pub rpm_limit: Option<(&'a [f32], f64)>,
}

/// Every event in the log, by start time.
pub fn find_events(s: &EventSources) -> Vec<LogEvent> {
    let mut out = Vec::new();
    let mut add = |kind, spans: Vec<(f64, f64)>| {
        out.extend(
            spans
                .into_iter()
                .map(|(start, end)| LogEvent { kind, start, end }),
        )
    };
    if let Some(tps) = s.tps {
        add(
            EventKind::Pull,
            runs(
                s.time,
                |i| tps.get(i).is_some_and(|v| *v >= PULL_TPS),
                PULL_SHORTEST,
            ),
        );
    }
    let knock = match (s.knock_retard, s.knock_count) {
        (Some(r), _) => runs(s.time, |i| r.get(i).is_some_and(|v| *v > 0.1), 0.0),
        // A count goes up where it knocked.
        (None, Some(c)) => runs(
            s.time,
            |i| i > 0 && matches!((c.get(i - 1), c.get(i)), (Some(a), Some(b)) if b > a),
            0.0,
        ),
        (None, None) => Vec::new(),
    };
    add(EventKind::Knock, knock);
    if let Some(cut) = s.fuel_cut {
        add(
            EventKind::FuelCut,
            runs(s.time, |i| flag(cut, i), CUT_SHORTEST),
        );
    }
    match (s.rev_limit, s.rpm_limit) {
        (Some(f), _) => add(EventKind::RevLimit, runs(s.time, |i| flag(f, i), 0.0)),
        (None, Some((rpm, limit))) if limit > 0.0 => add(
            EventKind::RevLimit,
            runs(
                s.time,
                |i| {
                    rpm.get(i)
                        .is_some_and(|v| *v as f64 >= limit - LIMIT_MARGIN)
                },
                0.0,
            ),
        ),
        _ => {}
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.kind.cmp(&b.kind)));
    out
}

fn flag(v: &[f32], i: usize) -> bool {
    v.get(i).is_some_and(|x| !x.is_nan() && *x != 0.0)
}

/// The stretches where `on` holds, joined across gaps under
/// [`JOIN_GAP`], those at least `shortest` long. A stretch runs to the
/// next sample's time (the last one to its own).
fn runs(time: &[f64], on: impl Fn(usize) -> bool, shortest: f64) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = Vec::new();
    let mut start: Option<f64> = None;
    for (i, &t) in time.iter().enumerate() {
        match (on(i), start) {
            (true, None) => start = Some(t),
            (false, Some(a)) => {
                spans.push((a, t));
                start = None;
            }
            _ => {}
        }
    }
    if let (Some(a), Some(&z)) = (start, time.last()) {
        spans.push((a, z));
    }
    let mut joined: Vec<(f64, f64)> = Vec::new();
    for (a, z) in spans {
        match joined.last_mut() {
            Some(last) if a - last.1 < JOIN_GAP => last.1 = z,
            _ => joined.push((a, z)),
        }
    }
    joined.retain(|(a, z)| z - a >= shortest);
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(n: usize) -> Vec<f64> {
        (0..n).map(|i| i as f64 * 0.1).collect()
    }

    #[test]
    fn a_long_full_throttle_stretch_is_a_pull_and_a_stab_is_not() {
        let t = time(60);
        // 0.3 s stab at 0.5 s; a 2 s pull from 2.0 s.
        let tps: Vec<f32> = (0..60)
            .map(|i| {
                if (5..8).contains(&i) || (20..40).contains(&i) {
                    100.0
                } else {
                    10.0
                }
            })
            .collect();
        let e = find_events(&EventSources {
            time: &t,
            tps: Some(&tps),
            ..Default::default()
        });
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, EventKind::Pull);
        assert!((e[0].start - 2.0).abs() < 1e-9 && (e[0].end - 4.0).abs() < 1e-9);
    }

    #[test]
    fn knock_comes_from_retard_or_a_rising_count() {
        let t = time(30);
        let retard: Vec<f32> = (0..30)
            .map(|i| if i == 10 || i == 12 { 2.0 } else { 0.0 })
            .collect();
        let e = find_events(&EventSources {
            time: &t,
            knock_retard: Some(&retard),
            ..Default::default()
        });
        // Two samples 0.2 s apart: one event.
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, EventKind::Knock);
        let count: Vec<f32> = (0..30).map(|i| if i < 20 { 3.0 } else { 4.0 }).collect();
        let e = find_events(&EventSources {
            time: &t,
            knock_count: Some(&count),
            ..Default::default()
        });
        assert_eq!(e.len(), 1);
        assert!((e[0].start - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_limiter_is_its_flag_or_rpm_at_the_hard_limit() {
        let t = time(20);
        let rpm: Vec<f32> = (0..20)
            .map(|i| {
                if (10..15).contains(&i) {
                    6980.0
                } else {
                    5000.0
                }
            })
            .collect();
        let e = find_events(&EventSources {
            time: &t,
            rpm_limit: Some((&rpm, 7000.0)),
            ..Default::default()
        });
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, EventKind::RevLimit);
        // A flag wins over rpm.
        let flag = vec![0.0f32; 20];
        let e = find_events(&EventSources {
            time: &t,
            rev_limit: Some(&flag),
            rpm_limit: Some((&rpm, 7000.0)),
            ..Default::default()
        });
        assert!(e.is_empty());
    }

    #[test]
    fn events_come_in_time_order_and_short_fuel_cut_is_left_out() {
        let t = time(50);
        let cut: Vec<f32> = (0..50)
            .map(|i| {
                if (30..40).contains(&i) || i == 5 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let tps: Vec<f32> = (0..50)
            .map(|i| if (10..25).contains(&i) { 95.0 } else { 0.0 })
            .collect();
        let e = find_events(&EventSources {
            time: &t,
            tps: Some(&tps),
            fuel_cut: Some(&cut),
            ..Default::default()
        });
        let kinds: Vec<_> = e.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![EventKind::Pull, EventKind::FuelCut]);
    }
}
