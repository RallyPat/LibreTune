//! What a log viewer needs from a log, without holding all of it: the
//! columns it shows, thinned to the pixels it has, the sample under the
//! cursor, a stretch's min / mean / max, and axes with round numbers.
//!
//! Everything here is pure: the GPUI timeline draws what these return.

use std::io;
use std::path::Path;

use super::format::{read_log, LogFormat};
use super::ltlog::{read_ltlog_schema, visit_ltlog};

/// A channel a log holds, and its unit when the file says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogChannel {
    pub name: String,
    pub unit: String,
}

/// Some of a log's channels, one value a sample each. Channels the log
/// doesn't hold are left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogColumns {
    /// Each sample's time from the log's start, in seconds.
    pub time_s: Vec<f64>,
    pub columns: Vec<(String, Vec<f32>)>,
}

impl LogColumns {
    pub fn column(&self, name: &str) -> Option<&[f32]> {
        self.columns
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| c.as_slice())
    }

    /// Adds `more` (the samples after these), keeping only the channels
    /// both have.
    pub fn append(&mut self, more: LogColumns) {
        self.time_s.extend(more.time_s);
        for (name, values) in more.columns {
            if let Some((_, col)) = self.columns.iter_mut().find(|(n, _)| *n == name) {
                col.extend(values);
            }
        }
    }
}

/// A log's channels: from an `.ltlog`'s header (with units), or a CSV's or
/// MLG's column names.
pub fn read_log_channels<P: AsRef<Path>>(path: P) -> io::Result<Vec<LogChannel>> {
    let path = path.as_ref();
    if LogFormat::from_extension(path) == Some(LogFormat::Ltlog) {
        let schema = read_ltlog_schema(path)?;
        return Ok(schema
            .channels
            .into_iter()
            .map(|c| LogChannel {
                name: c.name,
                unit: c.unit,
            })
            .collect());
    }
    let (names, _) = read_log(path)?;
    Ok(names
        .into_iter()
        .map(|name| LogChannel {
            name,
            unit: String::new(),
        })
        .collect())
}

/// A log's channels matching every word of `query` (in the name or the
/// unit, case ignored), in the log's order. The time column is left out:
/// every channel is drawn against it.
pub fn matching_channels<'a>(all: &'a [LogChannel], query: &str) -> Vec<&'a LogChannel> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all.iter()
        .filter(|c| !c.name.eq_ignore_ascii_case("time"))
        .filter(|c| {
            let text = format!("{} {}", c.name, c.unit).to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
}

/// The named channels of a log, in one pass. An `.ltlog` is streamed (one
/// block in memory at a time), so a long log costs only the columns asked
/// for; CSV and MLG are read whole.
pub fn read_log_columns<P: AsRef<Path>>(path: P, names: &[String]) -> io::Result<LogColumns> {
    let path = path.as_ref();
    let pick = |all: &[String]| -> Vec<(String, usize)> {
        names
            .iter()
            .filter_map(|n| all.iter().position(|a| a == n).map(|i| (n.clone(), i)))
            .collect()
    };
    let mut out = LogColumns::default();
    if LogFormat::from_extension(path) == Some(LogFormat::Ltlog) {
        let picked = pick(&read_ltlog_schema(path)?.channel_names());
        out.columns = picked
            .iter()
            .map(|(n, _)| (n.clone(), Vec::new()))
            .collect();
        visit_ltlog(path, |e| {
            out.time_s.push(e.timestamp.as_secs_f64());
            for ((_, col), (_, i)) in out.columns.iter_mut().zip(&picked) {
                col.push(e.values.get(*i).copied().unwrap_or(f64::NAN) as f32);
            }
            Ok(())
        })?;
        return Ok(out);
    }
    let (all, entries) = read_log(path)?;
    let picked = pick(&all);
    out.time_s = entries.iter().map(|e| e.timestamp.as_secs_f64()).collect();
    out.columns = picked
        .into_iter()
        .map(|(n, i)| {
            let col = entries
                .iter()
                .map(|e| e.values.get(i).copied().unwrap_or(f64::NAN) as f32)
                .collect();
            (n, col)
        })
        .collect();
    Ok(out)
}

/// The points to draw a channel from `t0` to `t1` across `width` columns.
/// A column holding many samples keeps its first, lowest, highest and last
/// (in time order), so a one-sample spike still shows; with few samples
/// they all come back. The samples just outside each end are included, so
/// the line runs to the edges. Missing values (NaN) are skipped.
pub fn trace(time: &[f64], values: &[f32], t0: f64, t1: f64, width: usize) -> Vec<(f64, f32)> {
    let n = time.len().min(values.len());
    if n == 0 || t1 <= t0 {
        return Vec::new();
    }
    let start = time[..n].partition_point(|&t| t < t0).saturating_sub(1);
    let end = (time[..n].partition_point(|&t| t <= t1) + 1).min(n);
    let ok = |i: &usize| !values[*i].is_nan();
    let width = width.max(1);
    if end - start <= width * 4 {
        return (start..end)
            .filter(ok)
            .map(|i| (time[i], values[i]))
            .collect();
    }
    let per = (t1 - t0) / width as f64;
    let mut out = Vec::with_capacity(width * 4 + 2);
    let mut i = start;
    while i < end {
        let column = ((time[i] - t0) / per).floor();
        let mut picked = [i, i, i, i]; // first, lowest, highest, last
        let mut j = i;
        while j < end && ((time[j] - t0) / per).floor() == column {
            if !values[j].is_nan() {
                if values[picked[0]].is_nan() {
                    picked = [j, j, j, j];
                }
                if values[j] < values[picked[1]] {
                    picked[1] = j;
                }
                if values[j] > values[picked[2]] {
                    picked[2] = j;
                }
                picked[3] = j;
            }
            j += 1;
        }
        let mut keep: Vec<usize> = picked.into_iter().filter(ok).collect();
        keep.sort_unstable();
        keep.dedup();
        out.extend(keep.into_iter().map(|k| (time[k], values[k])));
        i = j;
    }
    out
}

/// The sample shown at time `t`: the last one at or before it (the first,
/// before the log starts). `None` for an empty log.
pub fn sample_at(time: &[f64], t: f64) -> Option<usize> {
    if time.is_empty() {
        return None;
    }
    Some(time.partition_point(|&x| x <= t).saturating_sub(1))
}

/// A stretch of a channel, summed up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spread {
    pub min: f64,
    pub mean: f64,
    pub max: f64,
}

/// Min, mean and max of a channel's samples from `t0` to `t1`; `None` when
/// none fall there (or all are missing).
pub fn spread(time: &[f64], values: &[f32], t0: f64, t1: f64) -> Option<Spread> {
    let n = time.len().min(values.len());
    let start = time[..n].partition_point(|&t| t < t0);
    let end = time[..n].partition_point(|&t| t <= t1);
    let mut count = 0usize;
    let (mut min, mut max, mut sum) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
    for &v in values[start..end].iter().filter(|v| !v.is_nan()) {
        let v = v as f64;
        min = min.min(v);
        max = max.max(v);
        sum += v;
        count += 1;
    }
    (count > 0).then_some(Spread {
        min,
        mean: sum / count as f64,
        max,
    })
}

/// Where the time axis gets a label between `t0` and `t1` (seconds): a
/// round step (0.1 s up to an hour) giving at most `most` labels.
pub fn time_ticks(t0: f64, t1: f64, most: usize) -> (f64, Vec<f64>) {
    const STEPS: [f64; 16] = [
        0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0,
        3600.0,
    ];
    let span = (t1 - t0).max(1e-9);
    let most = most.max(1) as f64;
    let step = STEPS
        .into_iter()
        .find(|s| span / s <= most)
        .unwrap_or_else(|| (span / most / 3600.0).ceil() * 3600.0);
    let mut ticks = Vec::new();
    let mut t = (t0 / step).ceil() * step;
    while t <= t1 + step * 1e-9 {
        ticks.push(t);
        t += step;
    }
    (step, ticks)
}

/// A time as the timeline writes it: "02:38", "1:02:03", or with tenths
/// ("02:38.6") when `tenths`.
pub fn clock(t: f64, tenths: bool) -> String {
    let t = t.max(0.0);
    let tenth = (t * 10.0).round() as u64;
    let (whole, frac) = if tenths {
        (tenth / 10, Some(tenth % 10))
    } else {
        (t.round() as u64, None)
    };
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    let base = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    };
    match frac {
        Some(f) => format!("{base}.{f}"),
        None => base,
    }
}

/// A lane's value axis for values from `min` to `max`: round ends, split
/// in four by a round step. A range that starts near zero starts at zero
/// (RPM from idle reads as 0 to 8 000); a flat channel gets room around it.
pub fn axis_range(min: f64, max: f64) -> (f64, f64) {
    if !min.is_finite() || !max.is_finite() {
        return (0.0, 1.0);
    }
    let (mut lo, mut hi) = (min.min(max), min.max(max));
    if lo >= 0.0 && lo <= hi * 0.25 {
        lo = 0.0;
    }
    if hi - lo < 1e-9 {
        let pad = if hi.abs() < 1e-9 { 1.0 } else { hi.abs() * 0.1 };
        lo -= pad;
        hi += pad;
    }
    let step = round_step((hi - lo) / 4.0);
    ((lo / step).floor() * step, (hi / step).ceil() * step)
}

/// Where a value axis from [`axis_range`] gets labels: every round step
/// from `lo` to `hi`, both ends included.
pub fn axis_ticks(lo: f64, hi: f64) -> Vec<f64> {
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        return Vec::new();
    }
    let step = round_step((hi - lo) / 4.0);
    let first = (lo / step).ceil() as i64;
    let last = (hi / step + 1e-9).floor() as i64;
    (first..=last).map(|k| k as f64 * step).collect()
}

/// The stretch of a log on screen, `win`, zoomed by `factor` (under 1 zooms
/// in) around time `at`, which stays where it is on screen. Never shorter
/// than `shortest` seconds, never longer than the log, kept inside it.
pub fn zoom_window(
    win: (f64, f64),
    at: f64,
    factor: f64,
    log: (f64, f64),
    shortest: f64,
) -> (f64, f64) {
    let span = win.1 - win.0;
    let new = (span * factor).clamp(shortest.min(log.1 - log.0), (log.1 - log.0).max(shortest));
    let share = if span > 0.0 { (at - win.0) / span } else { 0.5 };
    let start = at - new * share.clamp(0.0, 1.0);
    keep_inside((start, start + new), log)
}

/// `win` moved by `by` seconds, kept inside the log.
pub fn pan_window(win: (f64, f64), by: f64, log: (f64, f64)) -> (f64, f64) {
    keep_inside((win.0 + by, win.1 + by), log)
}

/// `win` with one end (its start when `start`, else its end) dragged to
/// `to`: kept inside `log`, and at least `shortest` long (the other end
/// stays put).
pub fn resize_window(
    win: (f64, f64),
    start: bool,
    to: f64,
    log: (f64, f64),
    shortest: f64,
) -> (f64, f64) {
    if start {
        (to.max(log.0).min(win.1 - shortest), win.1)
    } else {
        (win.0, to.min(log.1).max(win.0 + shortest))
    }
}

/// `win` slid (not resized) to lie inside `log`; the whole log when longer.
pub fn keep_inside(win: (f64, f64), log: (f64, f64)) -> (f64, f64) {
    let span = win.1 - win.0;
    if span >= log.1 - log.0 {
        return (log.0, log.0 + span.max(log.1 - log.0));
    }
    if win.0 < log.0 {
        (log.0, log.0 + span)
    } else if win.1 > log.1 {
        (log.1 - span, log.1)
    } else {
        win
    }
}

/// The round number (1, 2, 2.5 or 5 times a power of ten) at or above `x`.
fn round_step(x: f64) -> f64 {
    let p = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * p)
        .find(|s| *s >= x * (1.0 - 1e-9))
        .unwrap_or(10.0 * p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datalog::ltlog::{LtlogChannel, LtlogSchema, LtlogWriter};
    use crate::datalog::LogEntry;
    use std::time::Duration;

    #[test]
    fn a_log_gives_only_the_columns_asked_for_from_any_format() {
        let dir = tempfile::tempdir().unwrap();
        let rows: Vec<LogEntry> = (0..300)
            .map(|i| {
                LogEntry::new(
                    Duration::from_millis(i * 50),
                    vec![800.0 + i as f64, 40.0, 14.7],
                )
            })
            .collect();
        let schema = LtlogSchema {
            created_utc: "2026-12-17T00:00:00Z".into(),
            ini_signature: None,
            sample_rate_hz: 20.0,
            channels: [("rpm", "rpm"), ("map", "kPa"), ("afr", "")]
                .iter()
                .map(|(n, u)| LtlogChannel {
                    name: (*n).into(),
                    unit: (*u).into(),
                    ini_type: "F32".into(),
                })
                .collect(),
        };
        let lt = dir.path().join("run.ltlog");
        let mut w = LtlogWriter::create(&lt, &schema).unwrap();
        for r in &rows {
            w.push(r).unwrap();
        }
        w.finish().unwrap();
        let csv = dir.path().join("run.csv");
        let names: Vec<String> = ["rpm", "map", "afr"].map(String::from).to_vec();
        crate::datalog::format::write_csv(&csv, &names, &rows).unwrap();

        let channels = read_log_channels(&lt).unwrap();
        assert_eq!(channels[1].unit, "kPa");
        assert_eq!(read_log_channels(&csv).unwrap()[2].name, "afr");

        let want = vec!["afr".to_string(), "rpm".into(), "boost".into()];
        for path in [&lt, &csv] {
            let cols = read_log_columns(path, &want).unwrap();
            assert_eq!(cols.time_s.len(), 300);
            assert!((cols.time_s[299] - 14.95).abs() < 1e-6);
            let names: Vec<_> = cols.columns.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(names, ["afr", "rpm"], "{path:?}: no boost in this log");
            assert_eq!(cols.column("rpm").unwrap()[10], 810.0);
        }

        // Live samples added on keep only the columns already there.
        let mut cols = read_log_columns(&lt, &want).unwrap();
        cols.append(LogColumns {
            time_s: vec![15.0],
            columns: vec![("rpm".into(), vec![1200.0]), ("map".into(), vec![1.0])],
        });
        assert_eq!(cols.column("rpm").unwrap().last(), Some(&1200.0));
        assert_eq!(cols.columns.len(), 2);
    }

    #[test]
    fn a_window_end_is_dragged_inside_the_log_and_never_too_short() {
        let log = (0.0, 100.0);
        assert_eq!(
            resize_window((20.0, 60.0), true, 10.0, log, 0.5),
            (10.0, 60.0)
        );
        assert_eq!(
            resize_window((20.0, 60.0), true, -5.0, log, 0.5),
            (0.0, 60.0)
        );
        assert_eq!(
            resize_window((20.0, 60.0), true, 70.0, log, 0.5),
            (59.5, 60.0)
        );
        assert_eq!(
            resize_window((20.0, 60.0), false, 80.0, log, 0.5),
            (20.0, 80.0)
        );
        assert_eq!(
            resize_window((20.0, 60.0), false, 130.0, log, 0.5),
            (20.0, 100.0)
        );
        assert_eq!(
            resize_window((20.0, 60.0), false, 5.0, log, 0.5),
            (20.0, 20.5)
        );
    }

    #[test]
    fn channels_are_found_by_every_word_typed() {
        let ch = |n: &str, u: &str| LogChannel {
            name: n.into(),
            unit: u.into(),
        };
        let all = [
            ch("Time", "s"),
            ch("coolant", "C"),
            ch("CLTValue", "C"),
            ch("egt1", "C"),
            ch("rpm", "rpm"),
        ];
        let names = |q: &str| -> Vec<String> {
            matching_channels(&all, q)
                .into_iter()
                .map(|c| c.name.clone())
                .collect()
        };
        assert_eq!(names("clt"), ["CLTValue"]);
        assert_eq!(names("  "), ["coolant", "CLTValue", "egt1", "rpm"]);
        assert_eq!(names("c e"), ["CLTValue", "egt1"]);
        assert!(names("boost").is_empty());
    }

    #[test]
    fn a_trace_keeps_spikes_and_reaches_the_edges() {
        // 10 000 samples, one spike, drawn in 100 columns.
        let time: Vec<f64> = (0..10_000).map(|i| i as f64 * 0.01).collect();
        let mut values: Vec<f32> = vec![1.0; 10_000];
        values[4321] = 50.0;
        let pts = trace(&time, &values, 10.0, 90.0, 100);
        assert!(pts.len() <= 100 * 4 + 2, "{} points", pts.len());
        assert!(pts.iter().any(|&(_, v)| v == 50.0), "the spike survives");
        assert!(pts.windows(2).all(|w| w[0].0 <= w[1].0), "in time order");
        assert!(pts.first().unwrap().0 < 10.0 && pts.last().unwrap().0 > 90.0);

        // Few samples: all of them, gaps (NaN) left out.
        let time = [0.0, 1.0, 2.0, 3.0];
        let values = [1.0, f32::NAN, 3.0, 4.0];
        assert_eq!(
            trace(&time, &values, 0.5, 2.5, 800),
            vec![(0.0, 1.0), (2.0, 3.0), (3.0, 4.0)]
        );
        assert!(trace(&time, &values, 3.0, 3.0, 10).is_empty());
    }

    #[test]
    fn the_cursor_reads_the_last_sample_at_or_before_it() {
        let time = [0.0, 0.05, 0.1];
        assert_eq!(sample_at(&time, 0.07), Some(1));
        assert_eq!(sample_at(&time, 0.1), Some(2));
        assert_eq!(sample_at(&time, 9.0), Some(2));
        assert_eq!(sample_at(&time, -1.0), Some(0));
        assert_eq!(sample_at(&[], 1.0), None);
    }

    #[test]
    fn a_selection_sums_up_its_samples() {
        let time = [0.0, 1.0, 2.0, 3.0, 4.0];
        let values = [5.0, 1.0, f32::NAN, 3.0, 9.0];
        let s = spread(&time, &values, 0.5, 3.5).unwrap();
        assert_eq!((s.min, s.mean, s.max), (1.0, 2.0, 3.0));
        assert_eq!(spread(&time, &values, 10.0, 11.0), None);
    }

    #[test]
    fn time_axes_step_in_round_amounts() {
        let (step, ticks) = time_ticks(145.0, 172.0, 8);
        assert_eq!(step, 5.0);
        assert_eq!(ticks, [145.0, 150.0, 155.0, 160.0, 165.0, 170.0]);
        assert_eq!(time_ticks(0.0, 1.0, 6).0, 0.2);
        assert_eq!(time_ticks(0.0, 3600.0, 6).0, 600.0);
        assert_eq!(time_ticks(0.0, 30.0 * 3600.0, 6).0, 5.0 * 3600.0);

        assert_eq!(clock(158.6, true), "02:38.6");
        assert_eq!(clock(158.6, false), "02:39");
        assert_eq!(clock(3723.0, false), "1:02:03");
        assert_eq!(clock(59.96, true), "01:00.0");
    }

    #[test]
    fn zooming_keeps_the_pointer_still_and_the_window_in_the_log() {
        let log = (0.0, 240.0);
        // Zoom in around 150 s in a 100–200 s window: 150 stays mid-screen.
        assert_eq!(
            zoom_window((100.0, 200.0), 150.0, 0.5, log, 1.0),
            (125.0, 175.0)
        );
        // Around the left edge, the left edge stays.
        assert_eq!(
            zoom_window((100.0, 200.0), 100.0, 0.5, log, 1.0),
            (100.0, 150.0)
        );
        // Not past the shortest, nor longer than the log.
        assert_eq!(
            zoom_window((100.0, 102.0), 101.0, 0.1, log, 1.0),
            (100.5, 101.5)
        );
        assert_eq!(zoom_window((100.0, 200.0), 150.0, 9.0, log, 1.0), log);
        // Zooming out by the end slides back inside.
        assert_eq!(
            zoom_window((200.0, 240.0), 240.0, 2.0, log, 1.0),
            (160.0, 240.0)
        );
        // A log shorter than the shortest window shows whole.
        assert_eq!(
            zoom_window((0.0, 0.5), 0.2, 0.5, (0.0, 0.5), 1.0),
            (0.0, 0.5)
        );

        assert_eq!(pan_window((100.0, 200.0), 30.0, log), (130.0, 230.0));
        assert_eq!(pan_window((100.0, 200.0), 90.0, log), (140.0, 240.0));
        assert_eq!(pan_window((100.0, 200.0), -150.0, log), (0.0, 100.0));
        assert_eq!(keep_inside((0.0, 30.0), (0.0, 12.0)), (0.0, 30.0));
    }

    #[test]
    fn value_axes_have_round_ends() {
        assert_eq!(axis_range(820.0, 6900.0), (0.0, 8000.0));
        assert_eq!(axis_range(10.3, 21.4), (10.0, 25.0));
        assert_eq!(axis_range(-12.0, 3.0), (-15.0, 5.0));
        assert_eq!(axis_range(0.0, 100.0), (0.0, 100.0));
        assert_eq!(axis_range(14.7, 14.7), (13.0, 17.0));
        assert_eq!(axis_range(0.0, 0.0), (-1.0, 1.0));
        assert_eq!(axis_range(f64::NAN, 1.0), (0.0, 1.0));
    }

    #[test]
    fn a_value_axis_is_labelled_at_round_steps() {
        let (lo, hi) = axis_range(613.0, 1660.0);
        let ticks = axis_ticks(lo, hi);
        assert_eq!(ticks.first(), Some(&lo));
        assert_eq!(ticks.last(), Some(&hi));
        assert!(ticks.len() >= 4 && ticks.len() <= 7, "{ticks:?}");
        assert!(axis_ticks(1.0, 1.0).is_empty());
    }
}
