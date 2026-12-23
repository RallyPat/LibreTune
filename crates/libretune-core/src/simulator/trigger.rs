//! The simulator's trigger: a 36-1 crank wheel and a cam that pulses once
//! every other revolution, turning at the engine model's speed. It answers
//! the rusEFI family's logger commands (`l` and a sub-command), so the
//! demo's composite logger and trigger scope have something to show.
//!
//! Composite records are five bytes: the time in µs, big-endian, then a
//! flags byte (primary, secondary, trigger, sync, coil, injector from bit
//! 0). Scope records are two bytes, one 8-bit sample per input, the second
//! input first. Each read hands back what happened since the last one, up
//! to a buffer's worth.

/// Teeth on the crank wheel, the missing one included.
const TEETH: u32 = 36;
/// The most records one read hands back (a buffer's worth).
const BUFFER: usize = 1_000;
/// A scope sample every this many µs.
const SAMPLE_US: f64 = 20.0;

/// The logger sub-commands after `l`.
pub(super) const COMPOSITE_ON: u8 = 1;
pub(super) const COMPOSITE_OFF: u8 = 2;
pub(super) const COMPOSITE_READ: u8 = 3;
pub(super) const SCOPE_ON: u8 = 4;
pub(super) const SCOPE_OFF: u8 = 5;
pub(super) const SCOPE_READ: u8 = 6;

#[derive(Debug, Default)]
pub(super) struct SimTrigger {
    composite: bool,
    scope: bool,
    /// The ECU's µs clock.
    now_us: f64,
    /// Edges since the wheel's first tooth (two a tooth position).
    edge: u64,
    /// When the next edge comes.
    next_edge_us: f64,
    revs: u64,
}

impl SimTrigger {
    /// Answer `l` with `sub`, `elapsed_us` after the last command, at
    /// `rpm`. `None`: not a logger command this simulator knows.
    pub(super) fn answer(&mut self, sub: u8, elapsed_us: f64, rpm: f64) -> Option<Vec<u8>> {
        match sub {
            COMPOSITE_ON => {
                self.composite = true;
                self.next_edge_us = self.now_us;
                Some(Vec::new())
            }
            COMPOSITE_OFF => {
                self.composite = false;
                Some(Vec::new())
            }
            SCOPE_ON => {
                self.scope = true;
                Some(Vec::new())
            }
            SCOPE_OFF => {
                self.scope = false;
                Some(Vec::new())
            }
            COMPOSITE_READ => Some(if self.composite {
                self.composite_records(elapsed_us, rpm)
            } else {
                Vec::new()
            }),
            SCOPE_READ => Some(if self.scope {
                self.scope_records(rpm)
            } else {
                Vec::new()
            }),
            _ => None,
        }
    }

    /// The edges in the `elapsed_us` gone by, the newest buffer's worth.
    fn composite_records(&mut self, elapsed_us: f64, rpm: f64) -> Vec<u8> {
        let until = self.now_us + elapsed_us;
        if rpm < 1.0 {
            // Not turning: no edges, and none owed.
            self.now_us = until;
            self.next_edge_us = until;
            return Vec::new();
        }
        let half_tooth_us = 60e6 / (rpm * f64::from(TEETH)) / 2.0;
        // An edge is half a tooth; the missing tooth adds a whole one.
        let mut records: std::collections::VecDeque<[u8; 5]> = Default::default();
        while self.next_edge_us <= until {
            let place = (self.edge / 2) % u64::from(TEETH);
            let high = self.edge.is_multiple_of(2);
            let rev_edge = self.edge % (2 * u64::from(TEETH));
            if rev_edge == 0 && self.edge > 0 {
                self.revs += 1;
            }
            let cam = self.revs % 2 == 1 && (3..7).contains(&place);
            let sync = self.revs > 0;
            let coil = high && place.is_multiple_of(9);
            let inj = place < 6 && self.revs.is_multiple_of(2);
            let flags = u8::from(high)
                | u8::from(cam) << 1
                | u8::from(high) << 2
                | u8::from(sync) << 3
                | u8::from(coil) << 4
                | u8::from(inj) << 5;
            let t = (self.next_edge_us as u64 & 0xFFFF_FFFF) as u32;
            let mut r = [0; 5];
            r[..4].copy_from_slice(&t.to_be_bytes());
            r[4] = flags;
            records.push_back(r);
            if records.len() > BUFFER {
                records.pop_front();
            }
            // The last tooth position is the missing one: low for its edge
            // and the whole gap.
            let gap = place == u64::from(TEETH) - 2 && !high;
            self.next_edge_us += if gap {
                half_tooth_us * 3.0
            } else {
                half_tooth_us
            };
            self.edge += if gap { 3 } else { 1 };
        }
        self.now_us = until;
        records.into_iter().flatten().collect()
    }

    /// A buffer of samples: a variable-reluctance crank sensor's swing,
    /// bigger with speed and past the gap, and a Hall cam sensor's square.
    fn scope_records(&mut self, rpm: f64) -> Vec<u8> {
        let tooth_us = 60e6 / (rpm.max(100.0) * f64::from(TEETH));
        let swing = (0.6 + rpm / 2_000.0).min(3.0);
        let to_raw = |v: f64| (v / 6.6 * 255.0).round().clamp(0.0, 255.0) as u8;
        let mut out = Vec::with_capacity(BUFFER * 2);
        for i in 0..BUFFER {
            let t = self.now_us + i as f64 * SAMPLE_US;
            let teeth = t / tooth_us;
            let place = teeth as u64 % u64::from(TEETH);
            let big = if place == u64::from(TEETH) - 1 {
                1.8
            } else {
                1.0
            };
            let vr = 3.3 + swing * big * (teeth * std::f64::consts::TAU).sin();
            let cam_phase = (teeth / (2.0 * f64::from(TEETH))).fract();
            let hall = if cam_phase < 0.1 { 4.9 } else { 0.1 };
            out.push(to_raw(hall));
            out.push(to_raw(vr));
        }
        self.now_us += BUFFER as f64 * SAMPLE_US;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::capture::{composite_summary, Capture};
    use crate::ini::diagnostic_logger::parse_logger_definitions;

    const LOGGERS: &str = r#"
loggerDef = compositeLogger, "Trigger Logger", composite
	recordDef = 0, 0, 5
	recordField = priLevel, "PriLevel", 0, 1, 1.0, "Flag"
	recordField = secLevel, "SecLevel", 1, 1, 1.0, "Flag"
	recordField = trigger, "Trigger", 2, 1, 1.0, "Flag"
	recordField = sync, "Sync", 3, 1, 1.0, "Flag"
	recordField = time, "Time", 8, 32, 0.001, "ms"
loggerDef = triggerScope, "Trigger Oscilloscope", csv
	recordDef = 0, 0, 2
	recordField = channel1, "Channel 1", 0, 8, {6.6 / 255}, "v"
	recordField = channel2, "Channel 2", 8, 8, {6.6 / 255}, "v"
"#;

    #[test]
    fn the_composite_logger_shows_a_36_1_wheel_and_a_cam_every_other_rev() {
        let loggers = parse_logger_definitions(&LOGGERS.lines().collect::<Vec<_>>());
        let logger = &loggers[0];
        let mut trigger = SimTrigger::default();
        assert_eq!(trigger.answer(COMPOSITE_READ, 1e6, 1000.0), Some(vec![]));
        trigger.answer(COMPOSITE_ON, 0.0, 1000.0);
        // Four 100 ms reads at 1 000 rpm: 6.7 revolutions.
        let mut records = Vec::new();
        for _ in 0..4 {
            let bytes = trigger.answer(COMPOSITE_READ, 100_000.0, 1000.0).unwrap();
            assert_eq!(bytes.len() % 5, 0);
            records.extend(
                bytes
                    .chunks(5)
                    .map(|r| logger.decode(r).into_iter().collect()),
            );
        }
        let capture = Capture::of(logger, &records);
        assert_eq!(capture.out_of_order, 0);
        let (a, b) = capture.extent();
        assert!((b - a - 400.0).abs() < 2.0, "{a}..{b}");
        let s = composite_summary(&capture);
        // 35 teeth a revolution, 6.7 revolutions.
        assert!((230..240).contains(&s.primary_edges), "{}", s.primary_edges);
        assert_eq!(s.primary_per_secondary, Some(70));
        assert!(s.sync_at_ms.is_some());
        assert_eq!(s.sync_lost, 0);
        trigger.answer(COMPOSITE_OFF, 0.0, 1000.0);
        assert_eq!(trigger.answer(COMPOSITE_READ, 1e5, 1000.0), Some(vec![]));
        // Not turning: nothing.
        trigger.answer(COMPOSITE_ON, 0.0, 0.0);
        assert_eq!(trigger.answer(COMPOSITE_READ, 1e5, 0.0), Some(vec![]));
    }

    #[test]
    fn a_read_hands_back_a_buffer_at_most() {
        let mut trigger = SimTrigger::default();
        trigger.answer(COMPOSITE_ON, 0.0, 6000.0);
        let bytes = trigger.answer(COMPOSITE_READ, 1e6, 6000.0).unwrap();
        assert_eq!(bytes.len(), BUFFER * 5);
    }

    #[test]
    fn the_scope_samples_both_inputs() {
        let loggers = parse_logger_definitions(&LOGGERS.lines().collect::<Vec<_>>());
        let mut trigger = SimTrigger::default();
        trigger.answer(SCOPE_ON, 0.0, 900.0);
        let bytes = trigger.answer(SCOPE_READ, 0.0, 900.0).unwrap();
        assert_eq!(bytes.len(), BUFFER * 2);
        let records: Vec<_> = bytes
            .chunks(2)
            .map(|r| loggers[1].decode(r).into_iter().collect())
            .collect();
        let c = Capture::of(&loggers[1], &records);
        let (lo, hi) = c.lane("channel1").unwrap().range().unwrap();
        assert!(lo < 2.5 && hi > 4.0, "a crank swing: {lo}..{hi}");
        assert_eq!(trigger.answer(7, 0.0, 900.0), None);
    }
}
