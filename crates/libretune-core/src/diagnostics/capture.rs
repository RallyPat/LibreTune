//! A diagnostic logger's records as lanes over time, and as CSV.
//!
//! Every logger the INI declares is a list of records with named fields.
//! A tooth logger's one field is each tooth's time; a composite logger's
//! are 1-bit levels (primary, secondary, sync…) with a timestamp; a scope
//! (`csv` kind) samples voltages with no time at all. [`Capture::of`] turns
//! any of them into an x for each record and a lane for each other field.

use std::collections::HashMap;

use crate::ini::diagnostic_logger::{DiagnosticLogger, LoggerRecordField};

/// One record: its fields by the INI's name, already scaled.
pub type Record = HashMap<String, f64>;

/// One field of a capture, a value per record.
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub name: String,
    pub label: String,
    pub units: String,
    /// A 1-bit field: drawn as a level, high or low.
    pub flag: bool,
    pub values: Vec<f64>,
}

impl Lane {
    /// The lowest and highest value, if any.
    pub fn range(&self) -> Option<(f64, f64)> {
        let mut it = self.values.iter().copied().filter(|v| v.is_finite());
        let first = it.next()?;
        Some(it.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
    }
}

/// What a logger's records are drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One bar per tooth ([`super::tooth`]).
    Tooth,
    /// Levels over time.
    Composite,
    /// Voltages, sample by sample.
    Scope,
}

impl Kind {
    pub fn of(logger: &DiagnosticLogger) -> Self {
        match logger.kind.to_ascii_lowercase().as_str() {
            "tooth" => Kind::Tooth,
            "composite" => Kind::Composite,
            _ if logger.fields.iter().all(|f| f.bit_count == 1 || is_time(f)) => Kind::Composite,
            _ => Kind::Scope,
        }
    }
}

/// A capture laid out for drawing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Capture {
    /// Each record's x: milliseconds from the first record, or the
    /// record's number when the logger sends no time ([`Self::timed`]).
    pub x: Vec<f64>,
    pub timed: bool,
    /// The fields other than time, in the INI's order.
    pub lanes: Vec<Lane>,
    /// A tooth logger's teeth, in µs (the time between each two edges).
    pub tooth_us: Vec<f64>,
    /// Records that came before one with an earlier time (several reads
    /// of a ring buffer, say): put in time order to be drawn.
    pub out_of_order: usize,
    /// Times the ECU's clock ran past its top and started again.
    pub wrapped: usize,
}

impl Capture {
    pub fn of(logger: &DiagnosticLogger, records: &[Record]) -> Self {
        let kind = Kind::of(logger);
        if kind == Kind::Tooth {
            let field = tooth_field(logger);
            let tooth_us: Vec<f64> = records
                .iter()
                .map(|r| field.map_or(0.0, |f| to_us(r.get(&f.name).copied(), &f.units)))
                .collect();
            let mut t = 0.0;
            let x = tooth_us
                .iter()
                .map(|us| {
                    t += us / 1000.0;
                    t
                })
                .collect();
            return Self {
                x,
                timed: true,
                lanes: Vec::new(),
                tooth_us,
                ..Self::default()
            };
        }
        let time = logger.fields.iter().find(|f| is_time(f));
        let (mut out_of_order, mut wrapped) = (0, 0);
        // The records in time order, and each one's time (ms).
        let (order, x): (Vec<usize>, Vec<f64>) = match time {
            Some(f) => {
                let mut raw: Vec<f64> = records
                    .iter()
                    .map(|r| to_us(r.get(&f.name).copied(), &f.units) / 1000.0)
                    .collect();
                // The clock is the field's width: past its top it starts
                // at 0 again (a 32-bit µs clock every 71.6 minutes).
                let top = to_us(Some(2f64.powi(f.bit_count as i32) * f.scale), &f.units) / 1000.0;
                // Only a drop from near the top to near 0 is the clock
                // starting again; any other drop is records out of order.
                let near = top / 16.0;
                let mut add = 0.0;
                let mut last = raw.first().copied().unwrap_or(0.0);
                for t in raw.iter_mut().skip(1) {
                    if last > top - near && *t < near {
                        add += top;
                        wrapped += 1;
                    }
                    last = *t;
                    *t += add;
                }
                out_of_order = raw.windows(2).filter(|w| w[1] < w[0]).count();
                let mut order: Vec<usize> = (0..raw.len()).collect();
                if out_of_order > 0 {
                    order.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]));
                }
                let first = order.first().map_or(0.0, |&i| raw[i]);
                order.iter().map(|&i| (i, raw[i] - first)).unzip()
            }
            None => (0..records.len()).map(|i| (i, i as f64)).unzip(),
        };
        let lanes = logger
            .fields
            .iter()
            .filter(|f| time.is_none_or(|t| t.name != f.name))
            .map(|f| Lane {
                name: f.name.clone(),
                label: f.label.clone(),
                units: f.units.clone(),
                flag: f.bit_count == 1,
                values: order
                    .iter()
                    .map(|&i| records[i].get(&f.name).copied().unwrap_or(f64::NAN))
                    .collect(),
            })
            .collect();
        Self {
            x,
            timed: time.is_some(),
            lanes,
            tooth_us: Vec::new(),
            out_of_order,
            wrapped,
        }
    }

    /// Rising edges of the on/off lane `name` in equal slices of the
    /// capture, at each slice's middle: where the signal is fast, slow or
    /// missing, whatever its length. At most `most` slices, and fewer for
    /// a few edges (four or so a slice, eight slices at least), so a short
    /// capture doesn't break into spikes. Empty for a lane that isn't
    /// there or isn't on/off.
    pub fn edges_per_slice(&self, name: &str, most: usize) -> Vec<(f64, f64)> {
        let Some(lane) = self.lane(name).filter(|l| l.flag) else {
            return Vec::new();
        };
        let rising: Vec<f64> = lane
            .values
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.5 && w[1] >= 0.5)
            .map(|(i, _)| self.x[i + 1])
            .collect();
        let slices = (rising.len() / 4).clamp(8, most.max(8)).min(most);
        if slices == 0 {
            return Vec::new();
        }
        let (a, b) = self.extent();
        let width = (b - a) / slices as f64;
        let mut counts = vec![0u32; slices];
        for x in rising {
            let at = ((x - a) / width) as usize;
            counts[at.min(slices - 1)] += 1;
        }
        counts
            .into_iter()
            .enumerate()
            .map(|(i, n)| (a + width * (i as f64 + 0.5), f64::from(n)))
            .collect()
    }

    /// The first and last x (in order, so the lowest and highest); a
    /// capture with one time only gets a little room either side.
    pub fn extent(&self) -> (f64, f64) {
        match (self.x.first(), self.x.last()) {
            (Some(&a), Some(&b)) if b > a => (a, b),
            (Some(&a), _) if self.timed => (a - 0.05, a + 0.05),
            (Some(&a), _) => (a - 0.5, a + 0.5),
            _ => (0.0, 1.0),
        }
    }

    pub fn lane(&self, name: &str) -> Option<&Lane> {
        self.lanes
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(name))
    }

    /// The record at or just before `x`.
    pub fn index_at(&self, x: f64) -> Option<usize> {
        if self.x.is_empty() {
            return None;
        }
        Some(self.x.partition_point(|&v| v <= x).saturating_sub(1))
    }
}

/// What a composite capture shows about the trigger.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompositeSummary {
    pub duration_ms: f64,
    /// Rising edges of the primary (crank) input.
    pub primary_edges: usize,
    /// When sync was first held, from the start.
    pub sync_at_ms: Option<f64>,
    /// How often sync went from held to lost.
    pub sync_lost: usize,
    /// Primary edges between two secondary (cam) edges, the most common count.
    pub primary_per_secondary: Option<usize>,
}

/// The levels Speeduino and FOME name: primary, secondary, sync.
pub fn composite_summary(capture: &Capture) -> CompositeSummary {
    let rising = |lane: &Lane| -> Vec<usize> {
        lane.values
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.5 && w[1] >= 0.5)
            .map(|(i, _)| i + 1)
            .collect()
    };
    let pri = capture.lane("priLevel").map(rising).unwrap_or_default();
    let sec = capture.lane("secLevel").map(rising).unwrap_or_default();
    let (mut sync_at_ms, mut sync_lost) = (None, 0);
    if let Some(sync) = capture.lane("sync") {
        for (i, v) in sync.values.iter().enumerate() {
            if *v >= 0.5 && sync_at_ms.is_none() {
                sync_at_ms = capture.x.get(i).copied();
            }
            if i > 0 && sync.values[i - 1] >= 0.5 && *v < 0.5 {
                sync_lost += 1;
            }
        }
    }
    let mut counts: HashMap<usize, usize> = HashMap::new();
    for w in sec.windows(2) {
        let n = pri.iter().filter(|&&p| p > w[0] && p <= w[1]).count();
        *counts.entry(n).or_default() += 1;
    }
    let primary_per_secondary = counts
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .max_by_key(|&(n, times)| (times, n))
        .map(|(n, _)| n);
    let (a, b) = capture.extent();
    CompositeSummary {
        duration_ms: if capture.x.len() > 1 { b - a } else { 0.0 },
        primary_edges: pri.len(),
        sync_at_ms,
        sync_lost,
        primary_per_secondary,
    }
}

/// The capture as CSV: a column per field, headed by its label and units.
pub fn to_csv(logger: &DiagnosticLogger, records: &[Record]) -> String {
    let mut out = logger
        .fields
        .iter()
        .map(header)
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for r in records {
        let row: Vec<String> = logger
            .fields
            .iter()
            .map(|f| r.get(&f.name).map_or(String::new(), |v| format!("{v}")))
            .collect();
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

/// Records back from [`to_csv`]'s text. Columns are matched to the
/// logger's fields by their heading; others are left out.
pub fn from_csv(logger: &DiagnosticLogger, text: &str) -> Result<Vec<Record>, String> {
    let mut lines = text.lines();
    let head = lines.next().ok_or("The file is empty")?;
    let columns: Vec<Option<&LoggerRecordField>> = head
        .split(',')
        .map(|h| logger.fields.iter().find(|f| header(f) == h.trim()))
        .collect();
    if columns.iter().all(Option::is_none) {
        return Err(format!("This isn't a capture from '{}'", logger.label));
    }
    Ok(lines
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            line.split(',')
                .zip(&columns)
                .filter_map(|(cell, f)| Some((f.as_ref()?.name.clone(), cell.trim().parse().ok()?)))
                .collect()
        })
        .collect())
}

fn header(f: &LoggerRecordField) -> String {
    if f.units.is_empty() || f.units.eq_ignore_ascii_case("flag") {
        f.label.clone()
    } else {
        format!("{} ({})", f.label, f.units)
    }
}

/// A timestamp field: named for time, in ms or µs.
fn is_time(f: &LoggerRecordField) -> bool {
    let name = f.name.to_ascii_lowercase();
    let units = f.units.to_ascii_lowercase();
    f.bit_count > 1
        && matches!(name.as_str(), "time" | "reftime")
        && matches!(units.as_str(), "ms" | "us")
}

/// A tooth logger's tooth time: `toothTime`, else its first field.
fn tooth_field(logger: &DiagnosticLogger) -> Option<&LoggerRecordField> {
    logger
        .fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("toothTime"))
        .or_else(|| logger.fields.first())
}

fn to_us(v: Option<f64>, units: &str) -> f64 {
    let v = v.unwrap_or(0.0);
    if units.eq_ignore_ascii_case("ms") {
        v * 1000.0
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::diagnostic_logger::parse_logger_definitions;

    const LOGGERS: &str = r#"
loggerDef = tooth, "Tooth Logger", tooth
   recordDef = 0, 0, 4
   recordField = toothTime, "ToothTime", 0, 32, 1.0, "uS"
loggerDef = compositeLogger, "Composite Logger", composite
   recordDef = 0, 0, 5
   recordField = priLevel, "PriLevel", 0, 1, 1.0, "Flag"
   recordField = secLevel, "SecLevel", 1, 1, 1.0, "Flag"
   recordField = sync, "Sync", 3, 1, 1.0, "Flag"
   recordField = refTime, "RefTime", 8, 32, 0.001, "ms"
loggerDef = triggerScope, "Trigger Oscilloscope", csv
   recordDef = 0, 0, 2
   recordField = channel1, "Channel 1", 0, 8, {6.6 / 255}, "v"
   recordField = channel2, "Channel 2", 8, 8, {6.6 / 255}, "v"
"#;

    fn loggers() -> Vec<DiagnosticLogger> {
        parse_logger_definitions(&LOGGERS.lines().collect::<Vec<_>>())
    }

    fn rec(pairs: &[(&str, f64)]) -> Record {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn each_kind_of_logger_becomes_lanes_over_its_own_x() {
        let l = loggers();
        assert_eq!(
            l.iter().map(Kind::of).collect::<Vec<_>>(),
            [Kind::Tooth, Kind::Composite, Kind::Scope]
        );

        let tooth = Capture::of(
            &l[0],
            &[rec(&[("toothTime", 2000.0)]), rec(&[("toothTime", 3000.0)])],
        );
        assert_eq!(tooth.tooth_us, [2000.0, 3000.0]);
        assert_eq!(
            tooth.x,
            [2.0, 5.0],
            "each tooth ends at the sum so far, in ms"
        );

        let comp = Capture::of(
            &l[1],
            &[
                rec(&[
                    ("priLevel", 1.0),
                    ("secLevel", 0.0),
                    ("sync", 0.0),
                    ("refTime", 100.0),
                ]),
                rec(&[
                    ("priLevel", 0.0),
                    ("secLevel", 1.0),
                    ("sync", 1.0),
                    ("refTime", 101.5),
                ]),
            ],
        );
        assert!(comp.timed);
        assert_eq!(comp.x, [0.0, 1.5], "from the first record");
        assert_eq!(
            comp.lanes
                .iter()
                .map(|l| (l.name.as_str(), l.flag))
                .collect::<Vec<_>>(),
            [("priLevel", true), ("secLevel", true), ("sync", true)],
            "the time is the x, not a lane"
        );
        assert_eq!(comp.index_at(1.0), Some(0));
        assert_eq!(comp.index_at(9.0), Some(1));

        let scope = Capture::of(
            &l[2],
            &vec![rec(&[("channel1", 1.0), ("channel2", 2.0)]); 3],
        );
        assert!(!scope.timed);
        assert_eq!(scope.x, [0.0, 1.0, 2.0], "no time: the sample number");
        assert_eq!(scope.lanes.len(), 2);
        assert!(!scope.lanes[0].flag);
        assert_eq!(scope.lanes[1].range(), Some((2.0, 2.0)));
    }

    #[test]
    fn a_scale_written_as_a_sum_is_worked_out() {
        let l = loggers();
        assert!((l[2].fields[0].scale - 6.6 / 255.0).abs() < 1e-12);
    }

    #[test]
    fn a_composite_capture_says_where_sync_came_and_the_cam_s_spacing() {
        let l = loggers();
        // Primary toggles every record; secondary rises at records 3 and 9;
        // sync from record 2, lost once at record 7, back at 8.
        let records: Vec<Record> = (0..12)
            .map(|i| {
                rec(&[
                    ("priLevel", (i % 2) as f64),
                    ("secLevel", if i == 3 || i == 9 { 1.0 } else { 0.0 }),
                    (
                        "sync",
                        if (2..7).contains(&i) || i >= 8 {
                            1.0
                        } else {
                            0.0
                        },
                    ),
                    ("refTime", i as f64),
                ])
            })
            .collect();
        let s = composite_summary(&Capture::of(&l[1], &records));
        assert_eq!(s.duration_ms, 11.0);
        assert_eq!(s.primary_edges, 6);
        assert_eq!(s.sync_at_ms, Some(2.0));
        assert_eq!(s.sync_lost, 1);
        assert_eq!(s.primary_per_secondary, Some(3), "records 5, 7, 9");
    }

    #[test]
    fn records_out_of_time_order_are_put_in_it_and_a_wrapped_clock_unwrapped() {
        let l = loggers();
        let at = |ms: f64, pri: f64| rec(&[("priLevel", pri), ("refTime", ms)]);
        // A second buffer read before the first: 10, 11, then 4, 5.
        let c = Capture::of(
            &l[1],
            &[at(10.0, 1.0), at(11.0, 0.0), at(4.0, 1.0), at(5.0, 0.0)],
        );
        assert_eq!(c.x, [0.0, 1.0, 6.0, 7.0]);
        assert_eq!(c.lane("priLevel").unwrap().values, [1.0, 0.0, 1.0, 0.0]);
        assert_eq!((c.out_of_order, c.wrapped), (1, 0));
        assert_eq!(c.extent(), (0.0, 7.0));
        // A 32-bit µs clock (0.001 ms a count) past its top: 4 294 967.295 ms.
        let top = 2f64.powi(32) * 0.001;
        let c = Capture::of(
            &l[1],
            &[at(top - 2.0, 1.0), at(top - 1.0, 0.0), at(0.5, 1.0)],
        );
        assert_eq!((c.out_of_order, c.wrapped), (0, 1));
        assert!((c.x[2] - 2.5).abs() < 1e-6, "{:?}", c.x);
        // A big drop that doesn't start near the top is out of order, not
        // a wrap: the capture stays as long as its times say.
        let c = Capture::of(
            &l[1],
            &[at(2_600_000.0, 1.0), at(770_000.0, 0.0), at(770_001.0, 1.0)],
        );
        assert_eq!((c.out_of_order, c.wrapped), (1, 0));
        assert_eq!(c.extent(), (0.0, 1_830_000.0));
        // One record only: still some room to draw it in.
        let c = Capture::of(&l[1], &[at(3.0, 1.0)]);
        let (a, b) = c.extent();
        assert!(a < 0.0 && b > 0.0);
    }

    #[test]
    fn edges_are_counted_in_slices_of_the_capture() {
        let l = loggers();
        let at = |ms: f64, pri: f64| rec(&[("priLevel", pri), ("refTime", ms)]);
        // Rising at 1, 3 and 9 over 0..10: two in the first half, one in
        // the second.
        let c = Capture::of(
            &l[1],
            &[
                at(0.0, 0.0),
                at(1.0, 1.0),
                at(2.0, 0.0),
                at(3.0, 1.0),
                at(8.0, 0.0),
                at(9.0, 1.0),
                at(10.0, 0.0),
            ],
        );
        assert_eq!(c.edges_per_slice("priLevel", 2), [(2.5, 2.0), (7.5, 1.0)]);
        // Three edges: eight slices, not the 240 asked for.
        assert_eq!(c.edges_per_slice("priLevel", 240).len(), 8);
        assert!(c.edges_per_slice("nothing", 2).is_empty());
        assert!(c.edges_per_slice("priLevel", 0).is_empty());
    }

    #[test]
    fn a_capture_goes_to_csv_and_back() {
        let l = loggers();
        let records = vec![
            rec(&[
                ("priLevel", 1.0),
                ("secLevel", 0.0),
                ("sync", 1.0),
                ("refTime", 12.5),
            ]),
            rec(&[
                ("priLevel", 0.0),
                ("secLevel", 1.0),
                ("sync", 1.0),
                ("refTime", 13.0),
            ]),
        ];
        let csv = to_csv(&l[1], &records);
        assert!(
            csv.starts_with("PriLevel,SecLevel,Sync,RefTime (ms)\n1,0,1,12.5\n"),
            "{csv}"
        );
        assert_eq!(from_csv(&l[1], &csv).unwrap(), records);
        assert_eq!(
            from_csv(&l[0], &csv).unwrap_err(),
            "This isn't a capture from 'Tooth Logger'"
        );
        assert_eq!(from_csv(&l[0], "").unwrap_err(), "The file is empty");
    }
}
