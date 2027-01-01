//! Dyno data import and analysis
//!
//! Parses dynamometer run data from CSV files and computes power/torque curves.
//! Supports overlay on VE table views for visual correlation.

use super::fields::{number, separator, split};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

/// A single dyno data point
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoDataPoint {
    /// Engine RPM at this sample
    pub rpm: f64,
    /// Horsepower (if available), whatever unit the file had it in
    pub hp: Option<f64>,
    /// Torque in lb·ft (if available), whatever unit the file had it in
    pub torque: Option<f64>,
    /// AFR at this point (if available)
    pub afr: Option<f64>,
    /// Boost pressure in PSI (if available, negative for vacuum)
    pub boost: Option<f64>,
    /// Time in seconds from start of run (if available)
    pub time: Option<f64>,
}

/// A complete dyno run with metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoRun {
    /// Name/label for this run (e.g., "Baseline", "After VE tune")
    pub name: String,
    /// Data points sorted by RPM
    pub data: Vec<DynoDataPoint>,
    /// Peak HP value and RPM
    pub peak_hp: Option<(f64, f64)>,
    /// Peak torque value and RPM
    pub peak_torque: Option<(f64, f64)>,
    /// Color for chart rendering (hex string)
    pub color: String,
    /// Source file path
    pub source_file: Option<String>,
}

/// Column mapping for CSV import
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoColumnMap {
    /// Column index for RPM (required)
    pub rpm_col: usize,
    /// Column index for horsepower
    pub hp_col: Option<usize>,
    /// Column index for torque
    pub torque_col: Option<usize>,
    /// Column index for AFR
    pub afr_col: Option<usize>,
    /// Column index for boost
    pub boost_col: Option<usize>,
    /// Column index for time
    pub time_col: Option<usize>,
}

/// Result of comparing two dyno runs
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoComparison {
    /// Run A (baseline)
    pub run_a: DynoRun,
    /// Run B (comparison)
    pub run_b: DynoRun,
    /// HP difference at common RPM points
    pub hp_diff: Vec<(f64, f64)>,
    /// Torque difference at common RPM points
    pub torque_diff: Vec<(f64, f64)>,
    /// Overall HP gain/loss
    pub total_hp_change: Option<f64>,
    /// Overall torque gain/loss
    pub total_torque_change: Option<f64>,
}

/// VE table overlay data — maps dyno measurements to table cells
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoTableOverlay {
    /// Table cell annotations from dyno data
    /// Each entry is (row, col, hp_at_cell, torque_at_cell)
    pub cell_data: Vec<DynoCellOverlay>,
}

/// Dyno data mapped to a single table cell
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynoCellOverlay {
    /// Row index in VE table
    pub row: usize,
    /// Column index in VE table
    pub col: usize,
    /// HP at this operating point
    pub hp: Option<f64>,
    /// Torque at this operating point
    pub torque: Option<f64>,
    /// AFR at this operating point
    pub afr: Option<f64>,
    /// Number of dyno samples hitting this cell
    pub sample_count: usize,
}

impl DynoRun {
    /// Create a new empty dyno run
    pub fn new(name: impl Into<String>, color: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            data: Vec::new(),
            peak_hp: None,
            peak_torque: None,
            color: color.into(),
            source_file: None,
        }
    }

    /// Parse a dyno CSV file with auto-detection of columns
    pub fn from_csv<P: AsRef<Path>>(path: P, name: impl Into<String>) -> io::Result<Self> {
        Self::read(path.as_ref(), name.into(), None)
    }

    /// Parse from pre-mapped CSV with explicit column mapping
    pub fn from_csv_with_map<P: AsRef<Path>>(
        path: P,
        name: impl Into<String>,
        col_map: &DynoColumnMap,
    ) -> io::Result<Self> {
        Self::read(path.as_ref(), name.into(), Some(col_map))
    }

    fn read(path: &Path, name: String, col_map: Option<&DynoColumnMap>) -> io::Result<Self> {
        let content = read_text(path)?;
        let mut lines = content.lines();
        let header = lines
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Empty CSV file"))?;
        let sep = separator(header, lines.clone());
        let headers = split(header, sep);
        let found;
        let col_map = match col_map {
            Some(map) => map,
            None => {
                found = auto_detect_columns(&headers)?;
                &found
            }
        };

        let mut run = DynoRun::new(name, "#4fc3f7");
        run.source_file = Some(path.to_string_lossy().to_string());

        // The unit is in the column's name, or in a row of units under it.
        let unit = |fields: &[String], col: Option<usize>, find: fn(&str) -> Option<f64>| {
            col.and_then(|c| fields.get(c)).and_then(|f| find(f))
        };
        let mut to_hp = unit(&headers, col_map.hp_col, power_unit);
        let mut to_lb_ft = unit(&headers, col_map.torque_col, torque_unit);

        for line in lines {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let fields = split(line, sep);
            let value = |col: Option<usize>| fields.get(col?).and_then(|f| number(f, sep));
            let Some(rpm) = value(Some(col_map.rpm_col)) else {
                if run.data.is_empty() {
                    to_hp = to_hp.or_else(|| unit(&fields, col_map.hp_col, power_unit));
                    to_lb_ft = to_lb_ft.or_else(|| unit(&fields, col_map.torque_col, torque_unit));
                }
                continue;
            };
            // Skip unreasonable RPM values
            if !(100.0..=20000.0).contains(&rpm) {
                continue;
            }
            run.data.push(DynoDataPoint {
                rpm,
                hp: value(col_map.hp_col).map(|v| v * to_hp.unwrap_or(1.0)),
                torque: value(col_map.torque_col).map(|v| v * to_lb_ft.unwrap_or(1.0)),
                afr: value(col_map.afr_col),
                boost: value(col_map.boost_col),
                time: value(col_map.time_col),
            });
        }

        run.data.sort_by(|a, b| {
            a.rpm
                .partial_cmp(&b.rpm)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        run.compute_peaks();

        Ok(run)
    }

    /// Compute peak HP and torque from data
    fn compute_peaks(&mut self) {
        self.peak_hp = self
            .data
            .iter()
            .filter_map(|d| d.hp.map(|hp| (hp, d.rpm)))
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        self.peak_torque = self
            .data
            .iter()
            .filter_map(|d| d.torque.map(|tq| (tq, d.rpm)))
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }

    /// Map dyno data to VE table cells for overlay
    /// x_bins = RPM bins, y_bins = load/MAP bins
    pub fn map_to_table(
        &self,
        x_bins: &[f64],
        y_bins: &[f64],
        boost_to_load: Option<f64>, // conversion factor from boost PSI to load axis units
    ) -> DynoTableOverlay {
        let rows = y_bins.len();
        let cols = x_bins.len();

        // Accumulators for each cell
        let mut hp_sums: Vec<Vec<f64>> = vec![vec![]; rows * cols];
        let mut tq_sums: Vec<Vec<f64>> = vec![vec![]; rows * cols];
        let mut afr_sums: Vec<Vec<f64>> = vec![vec![]; rows * cols];

        for point in &self.data {
            // Find closest RPM column
            let col = find_nearest_bin(x_bins, point.rpm);
            if col >= cols {
                continue;
            }

            // Find row from boost/MAP if available
            let row = if let (Some(boost), Some(factor)) = (point.boost, boost_to_load) {
                let load = boost * factor;
                find_nearest_bin(y_bins, load)
            } else {
                // Default to middle of load range (WOT assumption for dyno)
                rows.saturating_sub(1)
            };
            if row >= rows {
                continue;
            }

            let idx = row * cols + col;
            if let Some(hp) = point.hp {
                hp_sums[idx].push(hp);
            }
            if let Some(tq) = point.torque {
                tq_sums[idx].push(tq);
            }
            if let Some(afr) = point.afr {
                afr_sums[idx].push(afr);
            }
        }

        let mut cell_data = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let idx = row * cols + col;
                let count = hp_sums[idx]
                    .len()
                    .max(tq_sums[idx].len())
                    .max(afr_sums[idx].len());
                if count > 0 {
                    cell_data.push(DynoCellOverlay {
                        row,
                        col,
                        hp: if hp_sums[idx].is_empty() {
                            None
                        } else {
                            Some(hp_sums[idx].iter().sum::<f64>() / hp_sums[idx].len() as f64)
                        },
                        torque: if tq_sums[idx].is_empty() {
                            None
                        } else {
                            Some(tq_sums[idx].iter().sum::<f64>() / tq_sums[idx].len() as f64)
                        },
                        afr: if afr_sums[idx].is_empty() {
                            None
                        } else {
                            Some(afr_sums[idx].iter().sum::<f64>() / afr_sums[idx].len() as f64)
                        },
                        sample_count: count,
                    });
                }
            }
        }

        DynoTableOverlay { cell_data }
    }

    /// Get peak-to-peak RPM range
    pub fn rpm_range(&self) -> Option<(f64, f64)> {
        if self.data.is_empty() {
            return None;
        }
        Some((
            self.data.first().unwrap().rpm,
            self.data.last().unwrap().rpm,
        ))
    }

    /// Get data count
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Check if empty
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

impl DynoComparison {
    /// Compare two dyno runs
    pub fn compare(run_a: DynoRun, run_b: DynoRun) -> Self {
        let mut hp_diff = Vec::new();
        let mut torque_diff = Vec::new();

        // Interpolate run_b data at run_a's RPM points
        for point_a in &run_a.data {
            if let Some(hp_a) = point_a.hp {
                if let Some(hp_b) = interpolate_at_rpm(&run_b.data, point_a.rpm, |p| p.hp) {
                    hp_diff.push((point_a.rpm, hp_b - hp_a));
                }
            }
            if let Some(tq_a) = point_a.torque {
                if let Some(tq_b) = interpolate_at_rpm(&run_b.data, point_a.rpm, |p| p.torque) {
                    torque_diff.push((point_a.rpm, tq_b - tq_a));
                }
            }
        }

        let total_hp_change = if hp_diff.is_empty() {
            None
        } else {
            Some(hp_diff.iter().map(|(_, d)| d).sum::<f64>() / hp_diff.len() as f64)
        };

        let total_torque_change = if torque_diff.is_empty() {
            None
        } else {
            Some(torque_diff.iter().map(|(_, d)| d).sum::<f64>() / torque_diff.len() as f64)
        };

        Self {
            run_a,
            run_b,
            hp_diff,
            torque_diff,
            total_hp_change,
            total_torque_change,
        }
    }
}

// ===== The chart =====

/// kW in one hp, and Nm in one lb·ft.
const KW_PER_HP: f64 = 0.745_699_9;
const NM_PER_LB_FT: f64 = 1.355_818;

/// The units a dyno chart is drawn in. Runs are kept in hp and lb·ft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynoUnits {
    #[default]
    HpLbFt,
    KwNm,
}

impl DynoUnits {
    /// Power and torque units' names ("hp", "lb·ft").
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            DynoUnits::HpLbFt => ("hp", "lb·ft"),
            DynoUnits::KwNm => ("kW", "Nm"),
        }
    }

    /// A run's power (hp) in these units.
    pub fn power(self, hp: f64) -> f64 {
        match self {
            DynoUnits::HpLbFt => hp,
            DynoUnits::KwNm => hp * KW_PER_HP,
        }
    }

    /// A run's torque (lb·ft) in these units.
    pub fn torque(self, lb_ft: f64) -> f64 {
        match self {
            DynoUnits::HpLbFt => lb_ft,
            DynoUnits::KwNm => lb_ft * NM_PER_LB_FT,
        }
    }
}

/// One run as the chart draws it: points as fractions of the plot (RPM
/// across, the value's own axis up), and its peaks (where, value, RPM).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartRun {
    pub power: Vec<(f32, f32)>,
    pub torque: Vec<(f32, f32)>,
    pub power_peak: Option<((f32, f32), f64, f64)>,
    pub torque_peak: Option<((f32, f32), f64, f64)>,
}

/// A dyno chart: RPM across, power on the left axis and torque on the
/// right, both from 0 to a round value above every run's highest; ticks as
/// (fraction, value).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DynoChart {
    pub runs: Vec<ChartRun>,
    pub rpm_ticks: Vec<(f32, f64)>,
    pub power_ticks: Vec<(f32, f64)>,
    pub torque_ticks: Vec<(f32, f64)>,
}

/// Lay out `runs` on one chart in `units`.
pub fn dyno_chart(runs: &[&DynoRun], units: DynoUnits) -> DynoChart {
    let points = || runs.iter().flat_map(|r| r.data.iter());
    let (lo, hi) = points().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        (lo.min(p.rpm), hi.max(p.rpm))
    });
    if lo > hi {
        return DynoChart::default();
    }
    let rpm = crate::curve_plot::rounded_ticks(lo, hi.max(lo + 1.0), 6);
    let (r0, r1) = (rpm[0], rpm[rpm.len() - 1]);
    let top = |f: &dyn Fn(&DynoDataPoint) -> Option<f64>| {
        let most = points().filter_map(f).fold(0.0_f64, f64::max);
        crate::curve_plot::rounded_ticks(0.0, if most > 0.0 { most } else { 1.0 }, 4)
    };
    let power = top(&|p| p.hp.map(|v| units.power(v)));
    let torque = top(&|p| p.torque.map(|v| units.torque(v)));
    let (p1, t1) = (power[power.len() - 1], torque[torque.len() - 1]);
    let across = |r: f64| ((r - r0) / (r1 - r0)) as f32;
    let lay = |run: &DynoRun| {
        let line = |get: &dyn Fn(&DynoDataPoint) -> Option<f64>, top: f64| {
            run.data
                .iter()
                .filter_map(|p| get(p).map(|v| (across(p.rpm), (v / top) as f32)))
                .collect::<Vec<_>>()
        };
        let peak = |found: Option<(f64, f64)>, top: f64, conv: &dyn Fn(f64) -> f64| {
            found.map(|(v, at)| {
                let v = conv(v);
                ((across(at), (v / top) as f32), v, at)
            })
        };
        ChartRun {
            power: line(&|p| p.hp.map(|v| units.power(v)), p1),
            torque: line(&|p| p.torque.map(|v| units.torque(v)), t1),
            power_peak: peak(run.peak_hp, p1, &|v| units.power(v)),
            torque_peak: peak(run.peak_torque, t1, &|v| units.torque(v)),
        }
    };
    let up = |ticks: &[f64], top: f64| {
        ticks
            .iter()
            .map(|t| ((t / top) as f32, *t))
            .collect::<Vec<_>>()
    };
    DynoChart {
        runs: runs.iter().map(|r| lay(r)).collect(),
        rpm_ticks: rpm.iter().map(|r| (across(*r), *r)).collect(),
        power_ticks: up(&power, p1),
        torque_ticks: up(&torque, t1),
    }
}

/// A comparison's differences on a chart: RPM across, the difference up on
/// one axis centred on 0 (both power's and torque's, in the chart's units).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DifferenceChart {
    pub power: Vec<(f32, f32)>,
    pub torque: Vec<(f32, f32)>,
    pub rpm_ticks: Vec<(f32, f64)>,
    pub ticks: Vec<(f32, f64)>,
}

/// Lay out a comparison's differences in `units`.
pub fn difference_chart(cmp: &DynoComparison, units: DynoUnits) -> DifferenceChart {
    let power: Vec<(f64, f64)> = cmp
        .hp_diff
        .iter()
        .map(|(r, d)| (*r, units.power(*d)))
        .collect();
    let torque: Vec<(f64, f64)> = cmp
        .torque_diff
        .iter()
        .map(|(r, d)| (*r, units.torque(*d)))
        .collect();
    let all = || power.iter().chain(torque.iter());
    let (lo, hi) = all().fold((f64::MAX, f64::MIN), |(lo, hi), (r, _)| {
        (lo.min(*r), hi.max(*r))
    });
    if lo > hi {
        return Default::default();
    }
    let rpm = crate::curve_plot::rounded_ticks(lo, hi.max(lo + 1.0), 6);
    let (r0, r1) = (rpm[0], rpm[rpm.len() - 1]);
    let most = all().fold(0.0_f64, |m, (_, d)| m.max(d.abs())).max(1e-6);
    let ticks = crate::curve_plot::rounded_ticks(-most, most, 4);
    let (d0, d1) = (ticks[0], ticks[ticks.len() - 1]);
    let at = |line: &[(f64, f64)]| {
        line.iter()
            .map(|(r, d)| (((r - r0) / (r1 - r0)) as f32, ((d - d0) / (d1 - d0)) as f32))
            .collect::<Vec<_>>()
    };
    DifferenceChart {
        power: at(&power),
        torque: at(&torque),
        rpm_ticks: rpm
            .iter()
            .map(|r| (((r - r0) / (r1 - r0)) as f32, *r))
            .collect(),
        ticks: ticks
            .iter()
            .map(|t| (((t - d0) / (d1 - d0)) as f32, *t))
            .collect(),
    }
}

// ===== Helpers =====

/// A file's text; not every dyno's software writes UTF-8.
fn read_text(path: &Path) -> io::Result<String> {
    let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

/// The words of a column's name or unit: "Power_kW (SAE)" is power, kw, sae.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// What turns a column's power into hp, when its name or unit says one:
/// kW, or the metric horsepower (PS, CV) of 735.5 W.
fn power_unit(text: &str) -> Option<f64> {
    let words = words(text);
    let any = |f: &dyn Fn(&str) -> bool| words.iter().any(|w| f(w));
    let hp = any(&|w| w.ends_with("hp") || w == "horsepower");
    if any(&|w| w.ends_with("kw") || w.starts_with("kilowatt")) {
        Some(1.0 / KW_PER_HP)
    } else if hp && !any(&|w| w == "metric") {
        Some(1.0)
    } else if hp || any(&|w| matches!(w, "ps" | "cv")) {
        Some(0.735_498_75 / KW_PER_HP)
    } else {
        None
    }
}

/// What turns a column's torque into lb·ft, when its name or unit says one:
/// Nm, or kg·m.
fn torque_unit(text: &str) -> Option<f64> {
    let words = words(text);
    let pair = |a: &str, b: &str| words.windows(2).any(|w| w[0] == a && w[1] == b);
    let any = |f: &dyn Fn(&str) -> bool| words.iter().any(|w| f(w));
    if any(&|w| w.ends_with("nm") || w.starts_with("newton")) || pair("n", "m") {
        Some(1.0 / NM_PER_LB_FT)
    } else if any(&|w| matches!(w, "kgm" | "kgfm" | "mkg")) || pair("kg", "m") || pair("kgf", "m") {
        Some(9.806_65 / NM_PER_LB_FT)
    } else if any(&|w| matches!(w, "ftlb" | "ftlbs" | "lbft" | "lbsft"))
        || ["lb", "lbs", "lbf"]
            .iter()
            .any(|lb| pair("ft", lb) || pair(lb, "ft"))
    {
        Some(1.0)
    } else {
        None
    }
}

/// Auto-detect CSV columns from header names
fn auto_detect_columns(headers: &[String]) -> io::Result<DynoColumnMap> {
    let mut rpm_col = None;
    let mut hp_col = None;
    let mut torque_col = None;
    let mut afr_col = None;
    let mut boost_col = None;
    let mut time_col = None;

    for (i, header) in headers.iter().enumerate() {
        let h = header.to_lowercase();
        if rpm_col.is_none() && (h.contains("rpm") || h == "speed" || h == "engine speed") {
            rpm_col = Some(i);
        } else if hp_col.is_none()
            && (h.contains("hp")
                || h.contains("horsepower")
                || h.contains("power")
                || h.contains("whp")
                || h.contains("bhp")
                || power_unit(&h).is_some())
        {
            hp_col = Some(i);
        } else if torque_col.is_none()
            && (h.contains("torque")
                || h.contains("tq")
                || h.contains("ft-lb")
                || h.contains("ftlb")
                || torque_unit(&h).is_some())
        {
            torque_col = Some(i);
        } else if afr_col.is_none()
            && (h.contains("afr")
                || h.contains("lambda")
                || h.contains("air fuel")
                || h.contains("a/f"))
        {
            afr_col = Some(i);
        } else if boost_col.is_none()
            && (h.contains("boost") || h.contains("manifold") || h.contains("map"))
        {
            boost_col = Some(i);
        } else if time_col.is_none()
            && (h.contains("time") || h.contains("elapsed") || h.contains("sec"))
        {
            time_col = Some(i);
        }
    }

    let rpm_col = rpm_col.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Could not find RPM column in CSV headers",
        )
    })?;

    Ok(DynoColumnMap {
        rpm_col,
        hp_col,
        torque_col,
        afr_col,
        boost_col,
        time_col,
    })
}

/// Find the nearest bin index for a given value
fn find_nearest_bin(bins: &[f64], value: f64) -> usize {
    if bins.is_empty() {
        return 0;
    }
    let mut best = 0;
    let mut best_dist = (bins[0] - value).abs();
    for (i, &bin) in bins.iter().enumerate().skip(1) {
        let dist = (bin - value).abs();
        if dist < best_dist {
            best_dist = dist;
            best = i;
        }
    }
    best
}

/// Linearly interpolate a value at a given RPM from sorted data points
fn interpolate_at_rpm<F>(data: &[DynoDataPoint], rpm: f64, getter: F) -> Option<f64>
where
    F: Fn(&DynoDataPoint) -> Option<f64>,
{
    if data.is_empty() {
        return None;
    }

    // Find surrounding points
    let mut lower = None;
    let mut upper = None;

    for point in data {
        if let Some(val) = getter(point) {
            if point.rpm <= rpm {
                lower = Some((point.rpm, val));
            }
            if point.rpm >= rpm && upper.is_none() {
                upper = Some((point.rpm, val));
            }
        }
    }

    match (lower, upper) {
        (Some((r1, v1)), Some((r2, v2))) => {
            if (r2 - r1).abs() < 1e-9 {
                Some(v1)
            } else {
                let t = (rpm - r1) / (r2 - r1);
                Some(v1 + t * (v2 - v1))
            }
        }
        // Outside the run's own measured range there is nothing to
        // interpolate between, and holding the nearest endpoint flat invents
        // data: a run measured 3000-6000 rpm was reported as making its 6000
        // rpm power at 6500 and again at 7000, and `DynoComparison::compare`
        // folds those fabricated points into the headline mean change.
        (Some(_), None) | (None, Some(_)) | (None, None) => None,
    }
}

/// Detect CSV headers from file content without parsing all data
pub fn detect_csv_headers<P: AsRef<Path>>(path: P) -> io::Result<Vec<String>> {
    let content = read_text(path.as_ref())?;
    let mut lines = content.lines();
    let header = lines
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Empty file"))?;
    Ok(split(header, separator(header, lines)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(points: &[(f64, f64, f64)]) -> DynoRun {
        let mut r = DynoRun::new("r", "#fff");
        r.data = points
            .iter()
            .map(|&(rpm, hp, tq)| DynoDataPoint {
                rpm,
                hp: Some(hp),
                torque: Some(tq),
                afr: None,
                boost: None,
                time: None,
            })
            .collect();
        r.compute_peaks();
        r
    }

    #[test]
    fn a_chart_runs_from_zero_to_round_tops_and_marks_the_peaks() {
        let a = run(&[
            (2100.0, 40.0, 100.0),
            (4600.0, 110.0, 136.0),
            (7050.0, 125.0, 93.0),
        ]);
        let b = run(&[(2000.0, 38.0, 98.0), (6000.0, 132.0, 115.0)]);
        let chart = dyno_chart(&[&a, &b], DynoUnits::HpLbFt);
        assert_eq!(chart.power_ticks.first(), Some(&(0.0, 0.0)));
        assert!(chart.power_ticks.last().unwrap().1 >= 132.0);
        assert!(chart.torque_ticks.last().unwrap().1 >= 136.0);
        assert_eq!(chart.rpm_ticks.first().unwrap().0, 0.0);
        assert_eq!(chart.rpm_ticks.last().unwrap().0, 1.0);
        let peak = chart.runs[0].torque_peak.unwrap();
        assert_eq!((peak.1, peak.2), (136.0, 4600.0));
        for r in &chart.runs {
            assert!(r
                .power
                .iter()
                .chain(&r.torque)
                .all(|(x, y)| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y)));
        }
        let metric = dyno_chart(&[&a], DynoUnits::KwNm);
        let kw = metric.runs[0].power_peak.unwrap().1;
        assert!((kw - 125.0 * 0.7457).abs() < 0.01, "{kw}");
        assert_eq!(dyno_chart(&[], DynoUnits::KwNm), DynoChart::default());
    }

    #[test]
    fn differences_centre_on_zero() {
        let a = run(&[(2000.0, 40.0, 100.0), (6000.0, 120.0, 110.0)]);
        let b = run(&[(2000.0, 44.0, 98.0), (6000.0, 126.0, 112.0)]);
        let cmp = DynoComparison::compare(a, b);
        let DifferenceChart {
            power,
            torque,
            rpm_ticks: rpm,
            ticks,
        } = difference_chart(&cmp, DynoUnits::HpLbFt);
        assert_eq!((power.len(), torque.len()), (2, 2));
        let zero = ticks.iter().find(|(_, v)| *v == 0.0).unwrap().0;
        assert!((zero - 0.5).abs() < 1e-6, "{ticks:?}");
        assert!(power.iter().all(|(_, y)| *y > zero));
        assert!(rpm.len() >= 2);
    }

    #[test]
    fn test_auto_detect_columns() {
        let headers = vec![
            "time".to_string(),
            "rpm".to_string(),
            "hp".to_string(),
            "torque".to_string(),
            "afr".to_string(),
        ];
        let map = auto_detect_columns(&headers).unwrap();
        assert_eq!(map.rpm_col, 1);
        assert_eq!(map.hp_col, Some(2));
        assert_eq!(map.torque_col, Some(3));
        assert_eq!(map.afr_col, Some(4));
        assert_eq!(map.time_col, Some(0));
    }

    #[test]
    fn test_auto_detect_missing_rpm() {
        let headers = vec!["hp".to_string(), "torque".to_string()];
        assert!(auto_detect_columns(&headers).is_err());
    }

    #[test]
    fn test_find_nearest_bin() {
        let bins = vec![500.0, 1000.0, 1500.0, 2000.0];
        assert_eq!(find_nearest_bin(&bins, 800.0), 1); // closer to 1000
        assert_eq!(find_nearest_bin(&bins, 500.0), 0);
        assert_eq!(find_nearest_bin(&bins, 1999.0), 3);
        assert_eq!(find_nearest_bin(&bins, 1250.0), 1); // equidistant → first match (1000)
    }

    #[test]
    fn test_interpolate_at_rpm() {
        let data = vec![
            DynoDataPoint {
                rpm: 1000.0,
                hp: Some(50.0),
                torque: None,
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 2000.0,
                hp: Some(100.0),
                torque: None,
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 3000.0,
                hp: Some(150.0),
                torque: None,
                afr: None,
                boost: None,
                time: None,
            },
        ];

        let hp = interpolate_at_rpm(&data, 1500.0, |p| p.hp).unwrap();
        assert!((hp - 75.0).abs() < 1e-9);

        let hp = interpolate_at_rpm(&data, 2500.0, |p| p.hp).unwrap();
        assert!((hp - 125.0).abs() < 1e-9);
    }

    #[test]
    fn test_dyno_run_peaks() {
        let mut run = DynoRun::new("Test Run", "#ff0000");
        run.data = vec![
            DynoDataPoint {
                rpm: 3000.0,
                hp: Some(100.0),
                torque: Some(175.0),
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 4000.0,
                hp: Some(150.0),
                torque: Some(197.0),
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 5000.0,
                hp: Some(200.0),
                torque: Some(210.0),
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 6000.0,
                hp: Some(220.0),
                torque: Some(192.0),
                afr: None,
                boost: None,
                time: None,
            },
        ];
        run.compute_peaks();

        assert_eq!(run.peak_hp, Some((220.0, 6000.0)));
        assert_eq!(run.peak_torque, Some((210.0, 5000.0)));
    }

    #[test]
    fn test_dyno_comparison() {
        let mut run_a = DynoRun::new("Baseline", "#ff0000");
        run_a.data = vec![
            DynoDataPoint {
                rpm: 3000.0,
                hp: Some(100.0),
                torque: Some(175.0),
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 5000.0,
                hp: Some(200.0),
                torque: Some(210.0),
                afr: None,
                boost: None,
                time: None,
            },
        ];

        let mut run_b = DynoRun::new("After Tune", "#00ff00");
        run_b.data = vec![
            DynoDataPoint {
                rpm: 3000.0,
                hp: Some(110.0),
                torque: Some(185.0),
                afr: None,
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 5000.0,
                hp: Some(215.0),
                torque: Some(225.0),
                afr: None,
                boost: None,
                time: None,
            },
        ];

        let cmp = DynoComparison::compare(run_a, run_b);
        assert_eq!(cmp.hp_diff.len(), 2);
        // HP should be +10 at 3000, +15 at 5000
        assert!((cmp.hp_diff[0].1 - 10.0).abs() < 1e-6);
        assert!((cmp.hp_diff[1].1 - 15.0).abs() < 1e-6);
    }

    /// A run queried outside its own measured RPM range used to report its
    /// nearest endpoint value, so a short run was extrapolated flat across
    /// every RPM the other run covered — and those fabricated points were
    /// folded into the headline `total_hp_change` mean.
    #[test]
    fn comparison_excludes_rpm_outside_the_other_runs_range() {
        let point = |rpm: f64, hp: f64| DynoDataPoint {
            rpm,
            hp: Some(hp),
            torque: Some(hp * 2.0),
            afr: None,
            boost: None,
            time: None,
        };

        let mut run_a = DynoRun::new("Baseline", "#ff0000");
        run_a.data = vec![
            point(2000.0, 80.0),
            point(3000.0, 100.0),
            point(6000.0, 200.0),
            point(7000.0, 210.0),
        ];

        // Run B only covers 3000-6000 rpm.
        let mut run_b = DynoRun::new("After Tune", "#00ff00");
        run_b.data = vec![point(3000.0, 110.0), point(6000.0, 215.0)];

        let cmp = DynoComparison::compare(run_a, run_b);
        let rpms: Vec<f64> = cmp.hp_diff.iter().map(|(rpm, _)| *rpm).collect();
        assert_eq!(
            rpms,
            vec![3000.0, 6000.0],
            "only the overlapping rpm range may be compared"
        );

        // Both overlapping points are +10/+15, so the mean is 12.5. The two
        // extrapolated points used to drag it toward +30 and +10.
        let mean = cmp.total_hp_change.expect("an overlap exists");
        assert!((mean - 12.5).abs() < 1e-9, "got {mean}");
    }

    /// The interpolator itself must refuse out-of-range queries — it is the
    /// single place `compare` gets its values from.
    #[test]
    fn interpolate_at_rpm_returns_none_outside_the_measured_range() {
        let point = |rpm: f64, hp: f64| DynoDataPoint {
            rpm,
            hp: Some(hp),
            torque: None,
            afr: None,
            boost: None,
            time: None,
        };
        let data = vec![point(3000.0, 100.0), point(6000.0, 200.0)];

        assert_eq!(interpolate_at_rpm(&data, 2999.0, |p| p.hp), None);
        assert_eq!(interpolate_at_rpm(&data, 6001.0, |p| p.hp), None);
        assert_eq!(interpolate_at_rpm(&data, 3000.0, |p| p.hp), Some(100.0));
        assert_eq!(interpolate_at_rpm(&data, 6000.0, |p| p.hp), Some(200.0));
    }

    #[test]
    fn test_map_to_table() {
        let mut run = DynoRun::new("Test", "#ff0000");
        run.data = vec![
            DynoDataPoint {
                rpm: 2000.0,
                hp: Some(50.0),
                torque: Some(131.0),
                afr: Some(14.7),
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 3000.0,
                hp: Some(100.0),
                torque: Some(175.0),
                afr: Some(13.5),
                boost: None,
                time: None,
            },
            DynoDataPoint {
                rpm: 4000.0,
                hp: Some(150.0),
                torque: Some(197.0),
                afr: Some(12.8),
                boost: None,
                time: None,
            },
        ];

        let x_bins = vec![1000.0, 2000.0, 3000.0, 4000.0, 5000.0];
        let y_bins = vec![20.0, 40.0, 60.0, 80.0, 100.0];

        let overlay = run.map_to_table(&x_bins, &y_bins, None);

        // All samples should map to last row (WOT assumption) when no boost data
        assert!(!overlay.cell_data.is_empty());
        for cell in &overlay.cell_data {
            assert_eq!(cell.row, 4); // Last row (WOT)
        }
    }

    fn read(text: &str) -> DynoRun {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.csv");
        std::fs::write(&path, text).unwrap();
        DynoRun::from_csv(&path, "run").unwrap()
    }

    /// The same 100 kW and 200 Nm pull, as different dynos write it.
    #[test]
    fn a_files_units_are_respected_wherever_it_says_them() {
        for text in [
            "RPM,Power (kW),Torque (Nm)\n5000,100,200\n",
            "rpm,kW,Nm\n5000,100,200\n",
            "Engine_RPM,Wheel_kW,Torque_N-m\n5000,100,200\n",
            "RPM;Leistung [kW];Drehmoment [N·m]\n5000;100,0;200,0\n",
            "RPM\tPower\tTorque\n1/min\tkW\tNm\n5000\t100\t200\n",
            "RPM,PS,Torque kgf.m\n5000,135.962,20.394\n",
            "RPM,WHP,Torque (ft-lbs)\n5000,134.102,147.512\n",
            "RPM,Power,Torque\n5000,134.102,147.512\n",
        ] {
            let run = read(text);
            let p = &run.data[0];
            let (hp, tq) = (p.hp.expect(text), p.torque.expect(text));
            assert!((hp - 134.102).abs() < 0.01, "{hp} hp from {text}");
            assert!((tq - 147.512).abs() < 0.01, "{tq} lb·ft from {text}");
            assert_eq!(run.peak_hp.unwrap().0, hp);
            // Drawn in kW and Nm, it is what the file said.
            assert!((DynoUnits::KwNm.power(hp) - 100.0).abs() < 0.01);
            assert!((DynoUnits::KwNm.torque(tq) - 200.0).abs() < 0.01);
        }
    }

    #[test]
    fn a_missing_value_leaves_the_others_in_their_columns() {
        let run = read("RPM,HP,Torque,AFR\n3000,,150,12.5\n4000,120,,12.6\n");
        assert_eq!(run.data.len(), 2);
        assert_eq!((run.data[0].hp, run.data[0].torque), (None, Some(150.0)));
        assert_eq!((run.data[1].hp, run.data[1].torque), (Some(120.0), None));
        assert_eq!(run.data[1].afr, Some(12.6));
    }

    #[test]
    fn psi_and_plain_words_are_no_power_or_torque_unit() {
        for text in ["Boost (psi)", "Environment", "Power", "RPM", "Time"] {
            assert_eq!(
                (power_unit(text), torque_unit(text)),
                (None, None),
                "{text}"
            );
        }
    }
}
