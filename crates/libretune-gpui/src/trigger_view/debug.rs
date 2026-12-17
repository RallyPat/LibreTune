//! Debug builds: made-up captures for screenshots (`LIBRETUNE_DEBUG_TRIGGER`).

use super::*;

/// About 8 s of a 36-1 wheel at idle (or a cranking-speed composite, or a
/// scope's two inputs), in the logger's own fields.
pub(super) fn records(logger: &DiagnosticLogger, kind: Kind) -> Vec<Record> {
    match kind {
        Kind::Tooth => tooth(logger),
        Kind::Composite => composite(logger),
        Kind::Scope => scope(logger),
    }
}

/// A small, repeatable wobble in −1..1.
fn wobble(i: usize) -> f64 {
    let x = (i as f64 * 12.9898).sin() * 43_758.545;
    (x - x.floor()) * 2.0 - 1.0
}

fn tooth(logger: &DiagnosticLogger) -> Vec<Record> {
    let Some(field) = logger.fields.first() else {
        return Vec::new();
    };
    let per_us = if field.units.eq_ignore_ascii_case("ms") {
        0.001
    } else {
        1.0
    };
    let mut out = Vec::new();
    let mut push = |us: f64| {
        out.push(Record::from([(field.name.clone(), us * per_us)]));
    };
    let mut place = 0;
    for i in 0..4_000 {
        // Idle that drifts between about 820 and 880 rpm.
        let rpm = 850.0 + 30.0 * (i as f64 / 700.0).sin();
        let tooth_us = 60e6 / (rpm * 36.0) * (1.0 + 0.012 * wobble(i));
        if place == 34 {
            push(tooth_us * 2.0);
            place = 0;
            continue;
        }
        if i == 1_410 || i == 2_655 {
            // A tooth split in two by noise.
            push(tooth_us * 0.62);
            push(tooth_us * 0.38);
        } else {
            push(tooth_us);
        }
        place += 1;
    }
    out
}

fn composite(logger: &DiagnosticLogger) -> Vec<Record> {
    let time = logger
        .fields
        .iter()
        .find(|f| f.bit_count > 1)
        .map(|f| f.name.clone())
        .unwrap_or_else(|| "time".into());
    let mut out = Vec::new();
    let mut t = 0.0;
    let (mut pri, mut sync) = (0.0, 0.0);
    // 36-1 at 250 rpm (cranking): an edge every half tooth.
    let tooth_ms = 60_000.0 / (250.0 * 36.0);
    let mut place = 0;
    let mut revs = 0;
    for i in 0..6_000 {
        let half = if place == 34 {
            tooth_ms
        } else {
            tooth_ms / 2.0
        } * (1.0 + 0.01 * wobble(i));
        t += half;
        pri = 1.0 - pri;
        if pri == 0.0 {
            place += 1;
            if place == 35 {
                place = 0;
                revs += 1;
                sync = 1.0;
            }
        }
        // A cam pulse every other revolution, for 4 teeth.
        let sec = if revs % 2 == 1 && (3..7).contains(&place) {
            1.0
        } else {
            0.0
        };
        let coil = if place % 9 == 0 && pri == 1.0 {
            1.0
        } else {
            0.0
        };
        let mut r = Record::new();
        for f in &logger.fields {
            let v = match f.name.as_str() {
                n if n == time => t,
                "priLevel" => pri,
                "secLevel" => sec,
                "sync" => sync,
                "trigger" => pri,
                "coil" => coil,
                _ => 0.0,
            };
            r.insert(f.name.clone(), v);
        }
        out.push(r);
    }
    out
}

fn scope(logger: &DiagnosticLogger) -> Vec<Record> {
    (0..4_000)
        .map(|i| {
            let phase = i as f64 / 46.0;
            let mut r = Record::new();
            for (k, f) in logger.fields.iter().enumerate() {
                let v = if k == 0 {
                    // A VR sensor's swing, bigger past the gap.
                    let big = if (i / 46) % 35 == 34 { 1.9 } else { 1.0 };
                    3.3 + 1.4 * big * (phase * std::f64::consts::TAU).sin() + 0.04 * wobble(i)
                } else if (phase * 0.5).fract() < 0.3 {
                    5.0 - 0.05 * wobble(i).abs()
                } else {
                    0.1 + 0.05 * wobble(i).abs()
                };
                r.insert(f.name.clone(), v);
            }
            r
        })
        .collect()
}
