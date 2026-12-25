//! The Log tab's lenses beyond the timeline: which samples pass the filter
//! bar, a channel's statistics, an X-Y scatter, and a log binned onto a tune
//! table's cells (PLAN "Logging: one Log tab, four lenses").
//!
//! Everything here is pure and works on columns already read
//! ([`LogColumns`]): the backend reads the channels a lens needs and the GPUI
//! lens draws what these return.

use std::collections::HashMap;

use super::view::{sample_at, LogColumns};
use crate::ini::expression::{self, Expr};
use crate::project::collect_expression_variables;

/// Steady throttle: the throttle moved less than this many percent ...
pub const STEADY_MAX_PCT: f64 = 2.0;
/// ... over this long, in seconds.
pub const STEADY_WINDOW_S: f64 = 0.2;
/// Warm: coolant above this, in °C (158 °F).
pub const WARM_C: f64 = 70.0;

/// Which samples a lens looks at: the filter bar's conditions, each with
/// the log channel it reads (`None`: off), and an expression of the user's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogFilter {
    /// Steady throttle, read from this TPS channel.
    pub steady_tps: Option<String>,
    /// Warm, read from this coolant channel, above this value (in the
    /// channel's own unit: see [`warm_threshold`]).
    pub warm: Option<(String, f64)>,
    /// Not in overrun fuel cut, read from this flag channel.
    pub no_fuel_cut: Option<String>,
    /// Only samples for which this is true: `rpm > 2000 && tps > 30`, in
    /// the expression language of INI conditions and math channels.
    pub expr: Option<String>,
}

/// The "warm" coolant threshold in a channel's unit: 158 for °F, else 70.
pub fn warm_threshold(unit: &str) -> f64 {
    let u = unit
        .trim()
        .trim_start_matches(['°', 'º'])
        .to_ascii_lowercase();
    if u == "f" || u == "degf" || u == "deg f" || u == "fahrenheit" {
        WARM_C * 9.0 / 5.0 + 32.0
    } else {
        WARM_C
    }
}

impl LogFilter {
    /// Every channel this filter reads, for the backend to read with the
    /// lens's own; an expression naming something unknown is refused later,
    /// by [`passing`].
    pub fn channels(&self) -> Result<Vec<String>, String> {
        let mut names: Vec<String> = self
            .steady_tps
            .iter()
            .chain(self.warm.as_ref().map(|(n, _)| n))
            .chain(self.no_fuel_cut.iter())
            .cloned()
            .collect();
        if let Some((_, vars)) = self.parsed()? {
            names.extend(vars);
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    /// The expression, parsed, and the names it uses; `None` when empty.
    fn parsed(&self) -> Result<Option<(Expr, Vec<String>)>, String> {
        let Some(src) = self.expr.as_deref().filter(|s| !s.trim().is_empty()) else {
            return Ok(None);
        };
        let expr = expression::Parser::new(src)
            .parse()
            .map_err(|e| format!("The filter doesn't read: {e}"))?;
        let mut vars = std::collections::HashSet::new();
        collect_expression_variables(&expr, &mut vars);
        let mut vars: Vec<String> = vars.into_iter().collect();
        vars.sort();
        Ok(Some((expr, vars)))
    }
}

/// For each sample of `data`, whether it passes `filter`. `data` must hold
/// the filter's channels ([`LogFilter::channels`]); a name in the
/// expression that the log doesn't have is an error, not a silent 0 (a typo
/// would otherwise pass everything or nothing).
pub fn passing(filter: &LogFilter, data: &LogColumns) -> Result<Vec<bool>, String> {
    let n = data.time_s.len();
    let mut pass = vec![true; n];
    let column = |name: &str| {
        data.column(name)
            .ok_or_else(|| format!("This log has no channel named “{name}”."))
    };
    if let Some(tps) = &filter.steady_tps {
        let tps = column(tps)?;
        for (i, ok) in pass.iter_mut().enumerate() {
            let before = sample_at(&data.time_s, data.time_s[i] - STEADY_WINDOW_S).unwrap_or(0);
            let (now, then) = (tps.get(i), tps.get(before));
            *ok &= matches!((now, then), (Some(a), Some(b))
                if !a.is_nan() && !b.is_nan() && ((a - b).abs() as f64) < STEADY_MAX_PCT);
        }
    }
    if let Some((clt, above)) = &filter.warm {
        let clt = column(clt)?;
        for (ok, v) in pass.iter_mut().zip(clt) {
            *ok &= !v.is_nan() && *v as f64 > *above;
        }
    }
    if let Some(cut) = &filter.no_fuel_cut {
        let cut = column(cut)?;
        for (ok, v) in pass.iter_mut().zip(cut) {
            // A missing value can't say the injectors were off.
            *ok &= v.is_nan() || *v <= 0.5;
        }
    }
    if let Some((expr, vars)) = filter.parsed()? {
        let cols = vars
            .iter()
            .map(|v| {
                data.column(v).map(|c| (v.clone(), c)).ok_or_else(|| {
                    format!("The filter uses “{v}”, which isn't a channel in this log.")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut context: HashMap<String, f64> = vars.iter().map(|v| (v.clone(), 0.0)).collect();
        for (i, ok) in pass.iter_mut().enumerate() {
            if !*ok {
                continue;
            }
            let mut known = true;
            for (name, col) in &cols {
                match col.get(i) {
                    Some(v) if !v.is_nan() => {
                        context.insert(name.clone(), *v as f64);
                    }
                    _ => known = false,
                }
            }
            // A sample the filter can't judge doesn't pass.
            *ok = known
                && expression::evaluate_simple(&expr, &context)
                    .map(|v| v.as_bool())
                    .unwrap_or(false);
        }
    }
    Ok(pass)
}

/// One channel summed up over the samples that pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelStats {
    /// Samples with a value.
    pub count: usize,
    pub mean: f64,
    /// Standard deviation (of the samples, not an estimate of a population).
    pub sd: f64,
    pub min: f64,
    pub p05: f64,
    pub p25: f64,
    pub median: f64,
    pub p75: f64,
    pub p95: f64,
    pub max: f64,
}

/// Statistics of `values` where `pass` is true (and the value isn't
/// missing); `None` when nothing is left.
pub fn channel_stats(values: &[f32], pass: &[bool]) -> Option<ChannelStats> {
    let mut v: Vec<f64> = values
        .iter()
        .zip(pass)
        .filter(|(v, p)| **p && !v.is_nan())
        .map(|(v, _)| *v as f64)
        .collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
    // Nearest rank: the smallest value with at least p of the samples at or
    // below it.
    let at = |p: f64| v[((p * n).ceil() as usize).clamp(1, v.len()) - 1];
    Some(ChannelStats {
        count: v.len(),
        mean,
        sd,
        min: v[0],
        p05: at(0.05),
        p25: at(0.25),
        median: at(0.5),
        p75: at(0.75),
        p95: at(0.95),
        max: v[v.len() - 1],
    })
}

/// How `values` (where `pass` is true) spread between `min` and `max`:
/// the count in each of `bins` equal steps (a value at `max` goes in the
/// last one; values outside are left out).
pub fn bin_counts(values: &[f32], pass: &[bool], min: f64, max: f64, bins: usize) -> Vec<u32> {
    let mut counts = vec![0u32; bins];
    if bins == 0 || min.is_nan() || max.is_nan() || max < min {
        return counts;
    }
    let span = max - min;
    for (v, p) in values.iter().zip(pass) {
        let v = *v as f64;
        if !*p || v.is_nan() || v < min || v > max {
            continue;
        }
        let i = if span == 0.0 {
            bins / 2
        } else {
            (((v - min) / span) * bins as f64).floor() as usize
        };
        counts[i.min(bins - 1)] += 1;
    }
    counts
}

/// Which samples a scatter plots: those that pass with both values, at
/// most `most` of them, spread evenly over the log (every n-th, not the
/// first `most`); and how many there were in all.
pub fn scatter_samples(x: &[f32], y: &[f32], pass: &[bool], most: usize) -> (Vec<usize>, usize) {
    let all: Vec<usize> = (0..x.len().min(y.len()).min(pass.len()))
        .filter(|&i| pass[i] && !x[i].is_nan() && !y[i].is_nan())
        .collect();
    let total = all.len();
    if total <= most {
        return (all, total);
    }
    if most == 0 {
        return (Vec::new(), total);
    }
    let step = total as f64 / most as f64;
    let kept = (0..most).map(|k| all[(k as f64 * step) as usize]).collect();
    (kept, total)
}

/// The bin nearest `v` (cells are centred on their bin values, as the
/// table's live cell is); `None` for no bins or a missing value.
pub fn nearest_bin(bins: &[f64], v: f64) -> Option<usize> {
    if v.is_nan() {
        return None;
    }
    bins.iter()
        .enumerate()
        .min_by(|a, b| (a.1 - v).abs().total_cmp(&(b.1 - v).abs()))
        .map(|(i, _)| i)
}

/// A point of a table's trail: (fractional column, row) and how strongly
/// it shows, 0 to 1.
pub type TrailPoint = ((f64, f64), f64);

/// Where a table was at `cursor` in a log, and where it had been: its
/// position (fractional column, row) from the axis channels `x` and `y`
/// at the sample at the cursor, and its trail over the `span_s` seconds
/// before, a point every [`crate::table_grid::TRAIL_EVERY`] seconds,
/// oldest first, each with how strongly it shows (towards 1 at the
/// cursor).
pub fn position_in_log(
    time: &[f64],
    x: &[f32],
    y: &[f32],
    x_bins: &[f64],
    y_bins: &[f64],
    cursor: f64,
    span_s: f64,
) -> (Option<(f64, f64)>, Vec<TrailPoint>) {
    use crate::table_surface::bin_position;
    let at = |i: usize| {
        let (vx, vy) = (*x.get(i)? as f64, *y.get(i)? as f64);
        if vx.is_nan() || vy.is_nan() {
            return None;
        }
        bin_position(x_bins, vx).zip(bin_position(y_bins, vy))
    };
    // Before the log starts (or with no log) it was nowhere yet.
    let Some(now) = sample_at(time, cursor).filter(|_| time[0] <= cursor) else {
        return (None, Vec::new());
    };
    let mut trail = Vec::new();
    let mut t = cursor - span_s;
    while t < cursor - 1e-9 {
        if let Some(p) = sample_at(time, t)
            .filter(|&i| time[i] >= cursor - span_s)
            .and_then(at)
        {
            trail.push((p, 1.0 - (cursor - t) / span_s));
        }
        t += crate::table_grid::TRAIL_EVERY;
    }
    (at(now), trail)
}

/// One table cell, from the samples that landed in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellStat {
    pub count: usize,
    /// Times the engine came into the cell (a run of samples in a row
    /// there is one visit).
    pub visits: usize,
    pub mean: f64,
    pub min: f64,
    pub max: f64,
    pub sd: f64,
}

/// A log binned onto a table's cells.
#[derive(Debug, Clone, PartialEq)]
pub struct CellGrid {
    pub cols: usize,
    pub rows: usize,
    /// Row by row (`row * cols + col`; row 0 is the first Y bin); `None`
    /// where no sample landed.
    pub cells: Vec<Option<CellStat>>,
    /// Samples that passed the filter and had a cell and a value.
    pub placed: usize,
}

impl CellGrid {
    pub fn cell(&self, col: usize, row: usize) -> Option<&CellStat> {
        (col < self.cols && row < self.rows)
            .then(|| self.cells[row * self.cols + col].as_ref())
            .flatten()
    }
}

/// Where a lens finds the samples for a table: its axis channels, the
/// value to bin, and how late the value is (a wideband reads the exhaust a
/// moment after the cell burned it).
#[derive(Debug, Clone, Copy)]
pub struct Binning<'a> {
    pub time: &'a [f64],
    pub x: &'a [f32],
    pub y: &'a [f32],
    pub value: &'a [f32],
    pub x_bins: &'a [f64],
    pub y_bins: &'a [f64],
    /// The value is read this many seconds after the sample's cell.
    pub delay_s: f64,
    /// Taken from the value, read at the sample itself (not delayed): the
    /// target the ECU aimed at while in the cell.
    pub minus: Option<&'a [f32]>,
}

/// A VE cell's value corrected by what the log measured there: fuel in
/// proportion to how far the mixture was from its target (AFR or lambda
/// alike: leaner than the target means more VE). `None` for a target
/// that can't be divided by.
pub fn corrected_ve(ve: f64, error: f64, target: f64) -> Option<f64> {
    (target.is_finite() && target > 0.0 && error.is_finite())
        .then_some(ve * (target + error) / target)
}

impl Binning<'_> {
    /// For each sample that passes: its cell (col, row) and its value
    /// (read `delay_s` later); `None` for the rest.
    fn placed<'p>(
        &'p self,
        pass: &'p [bool],
    ) -> impl Iterator<Item = Option<((usize, usize), f64)>> + 'p {
        (0..self.time.len()).map(move |i| {
            if !pass.get(i).copied().unwrap_or(false) {
                return None;
            }
            let col = nearest_bin(self.x_bins, *self.x.get(i)? as f64)?;
            let row = nearest_bin(self.y_bins, *self.y.get(i)? as f64)?;
            let j = if self.delay_s > 0.0 {
                let j = sample_at(self.time, self.time[i] + self.delay_s)?;
                // Past the log's end there is nothing to read yet.
                if self.time[j] + 1e-9 < self.time[i] + self.delay_s && j + 1 == self.time.len() {
                    return None;
                }
                j
            } else {
                i
            };
            let mut v = *self.value.get(j)? as f64;
            if let Some(minus) = self.minus {
                v -= *minus.get(i)? as f64;
            }
            (!v.is_nan()).then_some(((col, row), v))
        })
    }

    /// The log binned onto the table's cells.
    pub fn grid(&self, pass: &[bool]) -> CellGrid {
        let (cols, rows) = (self.x_bins.len(), self.y_bins.len());
        // count, sum, sum of squares, min, max, visits
        let mut acc = vec![
            (
                0usize,
                0.0f64,
                0.0f64,
                f64::INFINITY,
                f64::NEG_INFINITY,
                0usize
            );
            cols * rows
        ];
        let mut last: Option<(usize, usize)> = None;
        let mut placed = 0;
        for s in self.placed(pass) {
            let Some(((c, r), v)) = s else {
                last = None;
                continue;
            };
            let a = &mut acc[r * cols + c];
            a.0 += 1;
            a.1 += v;
            a.2 += v * v;
            a.3 = a.3.min(v);
            a.4 = a.4.max(v);
            if last != Some((c, r)) {
                a.5 += 1;
            }
            last = Some((c, r));
            placed += 1;
        }
        let cells = acc
            .into_iter()
            .map(|(n, sum, sq, min, max, visits)| {
                (n > 0).then(|| {
                    let mean = sum / n as f64;
                    CellStat {
                        count: n,
                        visits,
                        mean,
                        min,
                        max,
                        sd: (sq / n as f64 - mean * mean).max(0.0).sqrt(),
                    }
                })
            })
            .collect();
        CellGrid {
            cols,
            rows,
            cells,
            placed,
        }
    }

    /// One cell's values, for how they spread.
    pub fn values_in(&self, pass: &[bool], cell: (usize, usize)) -> Vec<f64> {
        self.placed(pass)
            .flatten()
            .filter(|(c, _)| *c == cell)
            .map(|(_, v)| v)
            .collect()
    }

    /// When the engine was in a cell: each visit's first and last sample
    /// time, in order.
    pub fn visits_to(&self, pass: &[bool], cell: (usize, usize)) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut inside = false;
        for (i, s) in self.placed(pass).enumerate() {
            let here = s.is_some_and(|(c, _)| c == cell);
            let t = self.time[i];
            match (here, inside) {
                (true, false) => out.push((t, t)),
                (true, true) => {
                    if let Some(last) = out.last_mut() {
                        last.1 = t;
                    }
                }
                _ => {}
            }
            inside = here;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(time: &[f64], cols: &[(&str, &[f32])]) -> LogColumns {
        LogColumns {
            time_s: time.to_vec(),
            columns: cols
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_vec()))
                .collect(),
        }
    }

    #[test]
    fn each_condition_and_the_expression_take_samples_out() {
        let t = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5];
        let data = log(
            &t,
            &[
                ("TPS", &[10.0, 10.0, 10.5, 20.0, 20.0, 20.5]),
                ("CLT", &[60.0, 80.0, 80.0, 80.0, 80.0, 80.0]),
                ("dfco", &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
                ("rpm", &[900.0, 900.0, 2500.0, 2500.0, 2500.0, 2500.0]),
            ],
        );
        let none = passing(&LogFilter::default(), &data).unwrap();
        assert_eq!(none, vec![true; 6]);
        let steady = LogFilter {
            steady_tps: Some("TPS".into()),
            ..Default::default()
        };
        // 0.3 jumped 9.5 % since 0.1, 0.4 since 0.2.
        assert_eq!(
            passing(&steady, &data).unwrap(),
            [true, true, true, false, false, true]
        );
        let all = LogFilter {
            steady_tps: Some("TPS".into()),
            warm: Some(("CLT".into(), warm_threshold("°C"))),
            no_fuel_cut: Some("dfco".into()),
            expr: Some("rpm > 2000".into()),
        };
        assert_eq!(
            all.channels().unwrap(),
            ["CLT", "TPS", "dfco", "rpm"].map(String::from)
        );
        assert_eq!(
            passing(&all, &data).unwrap(),
            [false, false, true, false, false, true]
        );
    }

    #[test]
    fn a_filter_naming_a_channel_the_log_lacks_is_refused_not_guessed() {
        let data = log(&[0.0], &[("rpm", &[900.0])]);
        let typo = LogFilter {
            expr: Some("rmp > 2000".into()),
            ..Default::default()
        };
        assert!(passing(&typo, &data).unwrap_err().contains("rmp"));
        let bad = LogFilter {
            expr: Some("rpm > ".into()),
            ..Default::default()
        };
        assert!(bad.channels().is_err());
        // Blank is no filter.
        let blank = LogFilter {
            expr: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(passing(&blank, &data).unwrap(), [true]);
    }

    #[test]
    fn warm_is_70_c_or_158_f() {
        assert_eq!(warm_threshold("°C"), 70.0);
        assert_eq!(warm_threshold("C"), 70.0);
        assert_eq!(warm_threshold("°F"), 158.0);
        assert_eq!(warm_threshold("degF"), 158.0);
        assert_eq!(warm_threshold(""), 70.0);
    }

    #[test]
    fn stats_count_only_what_passes_and_has_a_value() {
        let v = [1.0, 2.0, 3.0, 4.0, f32::NAN, 100.0];
        let pass = [true, true, true, true, true, false];
        let s = channel_stats(&v, &pass).unwrap();
        assert_eq!(s.count, 4);
        assert_eq!((s.min, s.max, s.mean), (1.0, 4.0, 2.5));
        assert_eq!((s.p25, s.median, s.p75), (1.0, 2.0, 3.0));
        assert!((s.sd - 1.118).abs() < 1e-3);
        assert!(channel_stats(&v, &[false; 6]).is_none());
    }

    #[test]
    fn values_spread_into_equal_steps() {
        let v = [0.0, 1.0, 2.5, 4.0, 9.0, f32::NAN];
        let pass = [true, true, true, true, false, true];
        assert_eq!(bin_counts(&v, &pass, 0.0, 4.0, 4), [1, 1, 1, 1]);
        // A flat channel lands in the middle.
        assert_eq!(bin_counts(&[3.0, 3.0], &[true; 2], 3.0, 3.0, 3), [0, 2, 0]);
        assert_eq!(bin_counts(&v, &pass, 1.0, 0.0, 4), [0; 4]);
    }

    #[test]
    fn a_scatter_keeps_points_from_the_whole_log() {
        let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let (picked, total) = scatter_samples(&x, &x, &[true; 100], 10);
        assert_eq!(total, 100);
        assert_eq!(picked.len(), 10);
        assert_eq!((picked[0], picked[9]), (0, 90));
        let y = [0.0, 1.0, f32::NAN, 3.0, 4.0];
        let (picked, total) = scatter_samples(&x[..5], &y, &[true, false, true, true, true], 10);
        assert_eq!((picked, total), (vec![0, 3, 4], 3));
        assert_eq!(scatter_samples(&x, &x, &[true; 100], 0), (vec![], 100));
    }

    #[test]
    fn samples_land_in_the_nearest_cell_with_visits_counted() {
        // Columns at 1000/2000/3000 rpm, rows at 50/100 kPa.
        let (xb, yb) = ([1000.0, 2000.0, 3000.0], [50.0, 100.0]);
        let time = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5];
        let rpm = [1100.0, 1400.0, 2600.0, 1000.0, 1000.0, 3100.0];
        let map = [55.0, 60.0, 95.0, 50.0, 49.0, 80.0];
        let afr = [14.0, 15.0, 12.0, 13.0, 16.0, 11.0];
        let b = Binning {
            time: &time,
            x: &rpm,
            y: &map,
            value: &afr,
            x_bins: &xb,
            y_bins: &yb,
            delay_s: 0.0,
            minus: None,
        };
        let pass = [true, true, true, true, false, true];
        let g = b.grid(&pass);
        assert_eq!((g.cols, g.rows, g.placed), (3, 2, 5));
        let c = g.cell(0, 0).unwrap();
        // 0.0, 0.1 (one visit) and 0.3 (a second): 14, 15, 13.
        assert_eq!(
            (c.count, c.visits, c.mean, c.min, c.max),
            (3, 2, 14.0, 13.0, 15.0)
        );
        // 2600 rpm at 95 kPa and 3100 at 80 both land in (2, 1).
        assert_eq!(g.cell(2, 1).unwrap().count, 2);
        assert!(g.cell(1, 0).is_none());
        assert_eq!(b.values_in(&pass, (0, 0)), [14.0, 15.0, 13.0]);
        assert_eq!(b.visits_to(&pass, (0, 0)), [(0.0, 0.1), (0.3, 0.3)]);
        assert!(g.cell(3, 0).is_none());
    }

    #[test]
    fn a_late_value_is_read_after_its_cell() {
        let time = [0.0, 0.1, 0.2, 0.3];
        let rpm = [1000.0, 1000.0, 3000.0, 3000.0];
        let map = [50.0; 4];
        let afr = [10.0, 11.0, 12.0, 13.0];
        let b = Binning {
            time: &time,
            x: &rpm,
            y: &map,
            value: &afr,
            x_bins: &[1000.0, 3000.0],
            y_bins: &[50.0],
            delay_s: 0.1,
            minus: None,
        };
        let g = b.grid(&[true; 4]);
        // Cell 0 gets the values 0.1 s later: 11 and 12; cell 1 only 13
        // (the last sample's value is past the log's end).
        assert_eq!(g.cell(0, 0).unwrap().mean, 11.5);
        assert_eq!(g.cell(1, 0).unwrap().count, 1);
        assert_eq!(g.cell(1, 0).unwrap().mean, 13.0);
    }

    #[test]
    fn the_target_is_taken_where_the_cell_was_and_the_mixture_later() {
        let time = [0.0, 0.1, 0.2];
        let rpm = [1000.0; 3];
        let map = [50.0; 3];
        let afr = [14.0, 13.0, 15.0];
        let target = [14.0, 12.0, 0.0];
        let b = Binning {
            time: &time,
            x: &rpm,
            y: &map,
            value: &afr,
            x_bins: &[1000.0],
            y_bins: &[50.0],
            delay_s: 0.1,
            minus: Some(&target),
        };
        // 13 − 14 and 15 − 12; the last sample has nothing after it.
        let c = *b.grid(&[true; 3]).cell(0, 0).unwrap();
        assert_eq!((c.count, c.mean), (2, 1.0));
    }

    #[test]
    fn a_lean_cell_gets_more_ve() {
        // 1 AFR leaner than 14 aimed for: 1/14 more fuel.
        let ve = super::corrected_ve(70.0, 1.0, 14.0).unwrap();
        assert!((ve - 75.0).abs() < 1e-9);
        // Lambda alike: 0.05 rich of 1.0.
        assert!((super::corrected_ve(80.0, -0.05, 1.0).unwrap() - 76.0).abs() < 1e-9);
        assert!(super::corrected_ve(80.0, 1.0, 0.0).is_none());
    }

    #[test]
    fn a_table_follows_a_log_cursor_with_its_trail_behind() {
        let time: Vec<f64> = (0..20).map(|i| i as f64 * 0.1).collect();
        let rpm: Vec<f32> = (0..20).map(|i| 1000.0 + i as f32 * 100.0).collect();
        let map = vec![50.0f32; 20];
        let (xb, yb) = ([1000.0, 2000.0, 3000.0], [50.0, 100.0]);
        let (at, trail) = super::position_in_log(&time, &rpm, &map, &xb, &yb, 1.0, 0.5);
        // 2000 rpm at 1.0 s: column 1, row 0.
        assert_eq!(at, Some((1.0, 0.0)));
        // 0.5, 0.75 s behind it, fading in.
        assert_eq!(trail.len(), 2);
        assert!(trail[0].1 < trail[1].1 && trail[1].1 < 1.0);
        assert!((trail[0].0 .0 - 0.5).abs() < 1e-6);
        // Before the log starts: nowhere.
        assert_eq!(
            super::position_in_log(&time, &rpm, &map, &xb, &yb, -1.0, 0.5).0,
            None
        );
    }
}
