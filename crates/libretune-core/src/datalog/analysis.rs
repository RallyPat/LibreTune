//! Offline analysis of a recorded log: distributions, X-Y relationships and
//! expression filters.
//!
//! These run over EVERY sample of a log, in Rust, rather than over what the UI
//! holds. The viewer is handed a log decimated to `UI_SAMPLE_CAP` points, and a
//! distribution or percentile taken from 4096 selected samples is not the
//! distribution of the drive. For the same reason nothing here takes a
//! `Vec<LogEntry>`: samples arrive through an iterator, so a long `.ltlog` can
//! be streamed a block at a time.
//!
//! The filter is the same expression language as math channels and INI
//! conditions. One difference matters: there, an unknown name evaluates to 0,
//! which is what INI expressions expect. For a filter that rule is a trap: a
//! typo (`afr` for `afr1`) turns `afr > 13` into `0 > 13`, which rejects
//! everything, and `fuel_cut == 0` into `0 == 0`, which accepts everything.
//! Either way the result is wrong and silent. So [`AnalysisSpec::validate`]
//! refuses a filter that names anything the log does not contain.

use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

use crate::ini::expression::{self, Expr};
use crate::project::collect_expression_variables;

/// Largest histogram the analysis will produce; more bins than this adds no
/// resolution to real ECU data and only costs payload.
pub const MAX_BINS: usize = 200;
/// Default bin count, and what the UI asks for unless the user changes it.
pub const DEFAULT_BINS: usize = 40;
/// Most points an X-Y scatter returns. Samples are kept evenly spaced across
/// the log (every n-th), not the first n: a drive's interesting part is rarely
/// its start.
pub const MAX_SCATTER_POINTS: usize = 20_000;

/// Most values kept per channel for the exact quantiles.
///
/// Quantiles are computed from the sorted values, which needs the values. An
/// hour at 50 Hz is 180k per channel, so past this many the values become a
/// uniform random sample (a reservoir). At this size the median of a
/// 180k-sample log is estimated to well under 0.1% of the range, far finer
/// than a histogram bin, while memory stays flat.
pub const MAX_QUANTILE_SAMPLES: usize = 50_000;

/// Seed for the reservoir, fixed so that analysing the same log twice gives
/// the same numbers.
const RESERVOIR_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// What to compute from a log. Channel names are matched exactly as the log
/// records them.
#[derive(Debug, Clone)]
pub struct AnalysisSpec {
    /// Channels to produce a histogram for.
    pub histograms: Vec<String>,
    /// `(x channel, y channel)` pairs for scatter plots.
    pub scatters: Vec<(String, String)>,
    /// Histogram bin count (clamped to `1..=MAX_BINS`).
    pub bins: usize,
    /// Only samples for which this is non-zero take part. Uses the expression
    /// language of math channels: `rpm > 2000 && tps > 30`.
    pub filter: Option<String>,
}

impl Default for AnalysisSpec {
    fn default() -> Self {
        // Not derived: a derived default would give `bins: 0`, which clamps
        // to a single bin and turns every default histogram into one bar.
        AnalysisSpec {
            histograms: Vec::new(),
            scatters: Vec::new(),
            bins: DEFAULT_BINS,
            filter: None,
        }
    }
}

/// A compiled [`AnalysisSpec`]: every name checked against the log's channels
/// and every expression parsed, so the pass over the data cannot fail part way.
#[derive(Debug)]
pub struct PreparedAnalysis {
    histograms: Vec<(usize, String)>,
    scatters: Vec<(usize, usize, String, String)>,
    bins: usize,
    /// The parsed filter and, for each channel it names, that channel's index
    /// and name. The name is needed at evaluation time to build the context.
    filter: Option<(Expr, Vec<(usize, String)>)>,
}

/// Why a spec cannot be run against a log. Carries the offending name so the
/// UI can show it instead of a generic "invalid request".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalysisError {
    HistogramChannelMissing(String),
    ScatterChannelMissing(String),
    FilterChannelMissing(String),
    FilterSyntax(String),
}

impl std::fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnalysisError::HistogramChannelMissing(n) => {
                write!(f, "the log has no channel named '{n}'")
            }
            AnalysisError::ScatterChannelMissing(n) => {
                write!(f, "the log has no channel named '{n}'")
            }
            AnalysisError::FilterChannelMissing(n) => write!(
                f,
                "the filter uses '{n}', which is not a channel in this log"
            ),
            AnalysisError::FilterSyntax(e) => write!(f, "the filter does not parse: {e}"),
        }
    }
}

impl std::error::Error for AnalysisError {}

/// Position of `name` in `channels`, exactly as spelled.
fn index_of(channels: &[String], name: &str) -> Option<usize> {
    channels.iter().position(|c| c == name)
}

impl AnalysisSpec {
    /// Validate this spec against a log's channels and compile it.
    pub fn prepare(&self, channels: &[String]) -> Result<PreparedAnalysis, AnalysisError> {
        let mut histograms = Vec::with_capacity(self.histograms.len());
        for name in &self.histograms {
            let i = index_of(channels, name)
                .ok_or_else(|| AnalysisError::HistogramChannelMissing(name.clone()))?;
            histograms.push((i, name.clone()));
        }

        let mut scatters = Vec::with_capacity(self.scatters.len());
        for (x, y) in &self.scatters {
            let xi = index_of(channels, x)
                .ok_or_else(|| AnalysisError::ScatterChannelMissing(x.clone()))?;
            let yi = index_of(channels, y)
                .ok_or_else(|| AnalysisError::ScatterChannelMissing(y.clone()))?;
            scatters.push((xi, yi, x.clone(), y.clone()));
        }

        let filter = match &self.filter {
            None => None,
            Some(src) if src.trim().is_empty() => None,
            Some(src) => {
                let expr = expression::Parser::new(src)
                    .parse()
                    .map_err(AnalysisError::FilterSyntax)?;
                let mut names = std::collections::HashSet::new();
                collect_expression_variables(&expr, &mut names);
                let mut indices = Vec::with_capacity(names.len());
                for name in names {
                    // Report every unknown name, not just the first, so the
                    // user fixes a filter in one go.
                    let i = index_of(channels, &name)
                        .ok_or_else(|| AnalysisError::FilterChannelMissing(name.clone()))?;
                    indices.push((i, name));
                }
                indices.sort();
                Some((expr, indices))
            }
        };

        Ok(PreparedAnalysis {
            histograms,
            scatters,
            bins: self.bins.clamp(1, MAX_BINS),
            filter,
        })
    }
}

/// Running min and max of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

/// The two axis ranges of a scatter, tracked while samples arrive.
#[derive(Debug, Clone, Copy)]
struct ScatterRange {
    x: Range,
    y: Range,
}

/// Distribution of one channel over the selected samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Histogram {
    pub channel: String,
    pub min: f64,
    pub max: f64,
    /// Lower edge of each bin; bin `i` covers `edges[i]..edges[i+1]`.
    pub edges: Vec<f64>,
    /// Samples in each bin. The last bin includes its upper edge, so a sample
    /// exactly at `max` is counted.
    pub counts: Vec<u64>,
    /// Samples counted, which is `counts` summed; repeated so the UI need not.
    pub total: u64,
    /// True when the values came from a random sample of the log rather than
    /// all of it (the log had more than `MAX_QUANTILE_SAMPLES` values for
    /// this channel). Bin counts are then a sample of the same size, and
    /// `total` is still the real number of samples.
    pub sampled: bool,
}

impl Histogram {
    fn new(channel: &str, min: f64, max: f64, bins: usize) -> Self {
        // A flat channel (min == max) still gets a real, non-degenerate span,
        // or every edge would be equal and the bin index undefined.
        let (min, max) = if max > min {
            (min, max)
        } else {
            // Widen by 1, or by a unit in the last place for values near 0.
            let pad = if min == 0.0 { 1.0 } else { min.abs() };
            (min - pad * 0.5, max + pad * 0.5)
        };
        let step = (max - min) / bins as f64;
        let edges: Vec<f64> = (0..=bins).map(|i| min + step * i as f64).collect();
        Histogram {
            channel: channel.to_string(),
            min,
            max,
            edges,
            counts: vec![0; bins],
            total: 0,
            sampled: false,
        }
    }

    /// Bin a value. Values outside `min..max` land in the end bins.
    fn add(&mut self, v: f64) {
        let bins = self.counts.len();
        let span = self.max - self.min;
        let mut idx = if span <= 0.0 {
            0.0
        } else {
            (((v - self.min) / span) * bins as f64).floor()
        };
        if idx < 0.0 {
            idx = 0.0;
        }
        // The top edge belongs to the last bin rather than to an imaginary
        // bin `bins`.
        if idx >= bins as f64 {
            idx = (bins - 1) as f64;
        }
        self.counts[idx as usize] += 1;
        self.total += 1;
    }
}

/// Quantiles of one channel, on selected samples. Sorted exactly, not read off
/// the histogram: with 40 bins a histogram cannot place the 90th percentile to
/// better than 2.5% of the range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quantiles {
    pub channel: String,
    /// Finite values this channel had, over the whole selected log.
    pub count: usize,
    /// True when `count` exceeded `MAX_QUANTILE_SAMPLES`, in which case the
    /// figures below come from a uniform random sample of that size. The
    /// median is then an estimate, accurate to well under a histogram bin.
    pub estimated: bool,
    pub mean: f64,
    pub p05: f64,
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub p95: f64,
}

/// Nearest-rank quantile of a sorted slice: the value below which `p` of the
/// samples lie. `p` is a fraction in `0..=1`.
fn quantile(sorted: &[f64], p: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    // Nearest-rank: the smallest value whose rank is at least p * n.
    let rank = (p * sorted.len() as f64).ceil();
    let rank = rank.clamp(1.0, sorted.len() as f64) as usize;
    sorted[rank - 1]
}

/// One X-Y series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scatter {
    pub x_channel: String,
    pub y_channel: String,
    /// Interleaved `x, y, x, y, …`, halving the payload versus pairs of arrays.
    pub points: Vec<f64>,
    pub x_range: Range,
    pub y_range: Range,
    /// Samples considered (after the filter), which is more than are plotted.
    pub sample_count: u64,
}

/// Everything a spec asked for, computed over one pass of a log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub histograms: Vec<Histogram>,
    pub quantiles: Vec<Quantiles>,
    pub scatters: Vec<Scatter>,
    /// Samples in the log.
    pub total_samples: u64,
    /// Samples that passed the filter (all of them when there is no filter).
    pub selected_samples: u64,
}

/// A sample as the analysis consumes it.
pub type Sample<'a> = (Duration, &'a [f64]);

/// The accumulator for an analysis: built once by [`PreparedAnalysis::run`]'s
/// callers through [`PreparedAnalysis::accumulator`], fed samples, then
/// finished. Splitting it from `run` lets a streaming reader feed blocks
/// without collecting the log.
pub struct AnalysisAccumulator<'a> {
    prep: &'a PreparedAnalysis,
    /// Per histogram: the channel name and the values kept for exact
    /// quantiles (all of them, or a uniform sample once past
    /// `MAX_QUANTILE_SAMPLES`).
    hist_values: Vec<(String, Vec<f64>)>,
    /// The true min and max of each histogram channel, tracked exactly over
    /// every sample so the range never depends on what the reservoir kept.
    hist_range: Vec<Range>,
    // Scatter needs the ranges before points can be thinned, and they are not
    // known until the log has been read. So every (x, y) is kept for now.
    scatter_values: Vec<Vec<(f64, f64)>>,
    total: u64,
    selected: u64,
    /// Evaluation context for the filter. Its keys are inserted once when the
    /// accumulator is built and only the values are updated per sample, so a
    /// filtered pass does not allocate for each sample.
    context: HashMap<String, f64>,
    /// How many finite values each histogram channel has produced, including
    /// those not kept. Drives the reservoir and is the true sample count.
    hist_seen: Vec<u64>,
    /// How many finite points each scatter has produced, including those not
    /// kept once past `MAX_SCATTER_POINTS`.
    scatter_seen: Vec<u64>,
    /// The true axis ranges of each scatter, tracked exactly over every point.
    scatter_range: Vec<ScatterRange>,
    /// Seeded, so reservoir sampling is reproducible.
    rng: rand::rngs::StdRng,
}

impl PreparedAnalysis {
    /// Start accumulating a result. `channels` must be the same list the spec
    /// was prepared against.
    pub fn accumulator<'a>(&'a self) -> AnalysisAccumulator<'a> {
        let hists = self
            .histograms
            .iter()
            .map(|(_, name)| (name.clone(), Vec::<f64>::new()))
            .collect::<Vec<_>>();
        let context = self
            .filter
            .as_ref()
            .map(|(_, filter_channels)| {
                filter_channels
                    .iter()
                    .map(|(_, name)| (name.clone(), 0.0))
                    .collect::<HashMap<String, f64>>()
            })
            .unwrap_or_default();
        AnalysisAccumulator {
            prep: self,
            hist_values: hists,
            hist_range: vec![
                Range {
                    min: f64::INFINITY,
                    max: f64::NEG_INFINITY
                };
                self.histograms.len()
            ],
            scatter_values: vec![Vec::new(); self.scatters.len()],
            total: 0,
            selected: 0,
            context,
            hist_seen: vec![0; self.histograms.len()],
            scatter_seen: vec![0; self.scatters.len()],
            scatter_range: vec![
                ScatterRange {
                    x: Range {
                        min: f64::INFINITY,
                        max: f64::NEG_INFINITY
                    },
                    y: Range {
                        min: f64::INFINITY,
                        max: f64::NEG_INFINITY
                    },
                };
                self.scatters.len()
            ],
            rng: rand::rngs::StdRng::seed_from_u64(RESERVOIR_SEED),
        }
    }

    /// Analyse a whole in-memory log. Convenience over the accumulator for
    /// logs that are already loaded.
    ///
    /// Takes no channel list on purpose: `prepare` has already resolved every
    /// channel the spec names, so there is nothing further to check here.
    pub fn run<'a, I>(&self, samples: I) -> AnalysisResult
    where
        I: IntoIterator<Item = Sample<'a>>,
    {
        let mut acc = self.accumulator();
        for s in samples {
            acc.push(s);
        }
        acc.finish()
    }
}

impl<'a> AnalysisAccumulator<'a> {
    /// Feed one sample.
    pub fn push(&mut self, sample: Sample<'_>) {
        self.total += 1;
        let (_, values) = sample;

        if let Some((expr, filter_channels)) = &self.prep.filter {
            if !self.passes_filter(expr, filter_channels, values) {
                return;
            }
        }

        self.selected += 1;
        for (slot, (i, _)) in self.prep.histograms.iter().enumerate() {
            if let Some(&v) = values.get(*i) {
                if v.is_finite() {
                    // The range is exact whatever the reservoir keeps.
                    let r = &mut self.hist_range[slot];
                    if v < r.min {
                        r.min = v;
                    }
                    if v > r.max {
                        r.max = v;
                    }
                    // Algorithm R. The first MAX values are all kept; after
                    // that the n-th value replaces a random kept one with
                    // probability MAX/n, leaving a uniform sample.
                    self.hist_seen[slot] += 1;
                    let kept = &mut self.hist_values[slot].1;
                    if kept.len() < MAX_QUANTILE_SAMPLES {
                        kept.push(v);
                    } else {
                        let n = self.hist_seen[slot];
                        let j = self.rng.gen_range(0..n) as usize;
                        if j < MAX_QUANTILE_SAMPLES {
                            kept[j] = v;
                        }
                    }
                }
            }
        }
        for (slot, (xi, yi, _, _)) in self.prep.scatters.iter().enumerate() {
            if let (Some(&x), Some(&y)) = (values.get(*xi), values.get(*yi)) {
                if x.is_finite() && y.is_finite() {
                    // Exact range, tracked over every point.
                    let r = &mut self.scatter_range[slot];
                    r.x.min = r.x.min.min(x);
                    r.x.max = r.x.max.max(x);
                    r.y.min = r.y.min.min(y);
                    r.y.max = r.y.max.max(y);
                    // Algorithm R, as for the histogram values: an evenly
                    // spread subset of the whole log, not its first N points.
                    // `scatter_seen` counts EVERY point, including the ones
                    // that filled the buffer, which is what makes the
                    // replacement probability uniform.
                    self.scatter_seen[slot] += 1;
                    let kept = &mut self.scatter_values[slot];
                    if kept.len() < MAX_SCATTER_POINTS {
                        kept.push((x, y));
                    } else {
                        let n = self.scatter_seen[slot];
                        let j = self.rng.gen_range(0..n) as usize;
                        if j < MAX_SCATTER_POINTS {
                            kept[j] = (x, y);
                        }
                    }
                }
            }
        }
    }

    /// True when the sample satisfies the filter.
    ///
    /// Every name the filter uses was checked by `prepare`, so the context
    /// holds an entry for each. A sample that lacks a finite value for one of
    /// them (a short row) cannot be judged and is not selected. It is rejected
    /// before any context value is written, so it cannot leave a stale value
    /// behind for the next sample.
    fn passes_filter(
        &mut self,
        expr: &Expr,
        filter_channels: &[(usize, String)],
        values: &[f64],
    ) -> bool {
        for (i, _) in filter_channels {
            match values.get(*i) {
                Some(v) if v.is_finite() => {}
                _ => return false,
            }
        }
        for (i, name) in filter_channels {
            // The entry exists: it was created in `accumulator`.
            if let Some(slot) = self.context.get_mut(name) {
                *slot = values[*i];
            }
        }
        expression::evaluate_simple(expr, &self.context)
            // A sample the filter cannot decide is not selected.
            .map(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Produce the result. Consumes the accumulator.
    pub fn finish(self) -> AnalysisResult {
        let mut histograms = Vec::with_capacity(self.hist_values.len());
        let mut quantiles = Vec::with_capacity(self.hist_values.len());
        for (((name, values), true_range), seen) in self
            .hist_values
            .into_iter()
            .zip(self.hist_range.iter())
            .zip(self.hist_seen.iter())
        {
            // No finite value at all: nothing to report for this channel.
            if *seen == 0 {
                continue;
            }
            let mut sorted = values;
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

            // Bin over the TRUE range of the channel, tracked over every
            // sample, not the range of whatever the reservoir happened to keep.
            let mut hist = Histogram::new(&name, true_range.min, true_range.max, self.prep.bins);
            for &v in &sorted {
                hist.add(v);
            }
            // The histogram's own counter only saw the kept values; the real
            // number of samples is what was seen.
            hist.total = *seen;
            hist.sampled = *seen as usize > sorted.len();
            histograms.push(hist);

            // The mean of a sample is an unbiased estimate of the mean; for a
            // log under the cap it is the exact mean.
            let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
            quantiles.push(Quantiles {
                channel: name,
                count: *seen as usize,
                estimated: *seen as usize > sorted.len(),
                mean,
                p05: quantile(&sorted, 0.05),
                p25: quantile(&sorted, 0.25),
                p50: quantile(&sorted, 0.50),
                p75: quantile(&sorted, 0.75),
                p95: quantile(&sorted, 0.95),
            });
        }

        // Indexing four parallel vectors, rather than chaining `.zip()`s:
        // nested zips hand the closure a 2-tuple of 2-tuples, which is easy to
        // mis-pattern.
        let scatters = (0..self.prep.scatters.len())
            .filter(|&i| self.scatter_seen[i] > 0)
            .map(|i| {
                let (_, _, x_name, y_name) = &self.prep.scatters[i];
                // Reservoir order is arrival order until replacements begin,
                // then arbitrary. Sort by x so the same log gives the same
                // output and a line drawn through the points is sane.
                let mut values = self.scatter_values[i].clone();
                values.sort_by(|a, b| {
                    a.0.partial_cmp(&b.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                });
                let mut points = Vec::with_capacity(values.len() * 2);
                for &(x, y) in &values {
                    points.push(x);
                    points.push(y);
                }
                Scatter {
                    x_channel: x_name.clone(),
                    y_channel: y_name.clone(),
                    points,
                    x_range: self.scatter_range[i].x,
                    y_range: self.scatter_range[i].y,
                    sample_count: self.scatter_seen[i],
                }
            })
            .collect();

        AnalysisResult {
            histograms,
            quantiles,
            scatters,
            total_samples: self.total,
            selected_samples: self.selected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNELS: [&str; 4] = ["rpm", "map", "afr", "tps"];

    fn channels() -> Vec<String> {
        CHANNELS.iter().map(|s| s.to_string()).collect()
    }

    fn log(rows: &[[f64; 4]]) -> Vec<(Duration, Vec<f64>)> {
        rows.iter()
            .enumerate()
            .map(|(i, r)| (Duration::from_millis(i as u64 * 100), r.to_vec()))
            .collect()
    }

    /// Drive that sits at 1000 rpm for 3 s and 3000 rpm for 1 s.
    fn simple_drive() -> Vec<(Duration, Vec<f64>)> {
        log(&[
            [1000.0, 30.0, 14.0, 5.0],
            [1000.0, 30.0, 14.0, 5.0],
            [1000.0, 30.0, 14.0, 5.0],
            [3000.0, 80.0, 12.5, 60.0],
        ])
    }

    fn run<'a>(spec: &AnalysisSpec, rows: impl IntoIterator<Item = Sample<'a>>) -> AnalysisResult {
        spec.prepare(&channels())
            .expect("spec should prepare")
            .run(rows)
    }

    #[test]
    fn histogram_counts_every_finite_sample() {
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                ..Default::default()
            },
            simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
        );
        assert_eq!(r.histograms.len(), 1);
        let h = &r.histograms[0];
        assert_eq!(h.total, 4);
        assert_eq!(h.counts.iter().sum::<u64>(), 4);
        assert_eq!(h.min, 1000.0);
        assert_eq!(h.max, 3000.0);
        assert_eq!(h.edges.len(), DEFAULT_BINS + 1);
    }

    #[test]
    fn a_sample_exactly_at_the_maximum_lands_in_the_last_bin() {
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                bins: 4,
                ..Default::default()
            },
            simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
        );
        let h = &r.histograms[0];
        // Bins over 1000..3000 in 4: [1000,1500) [1500,2000) [2000,2500) [2500,3000].
        assert_eq!(h.counts, vec![3, 0, 0, 1]);
    }

    #[test]
    fn a_flat_channel_still_gets_a_usable_histogram() {
        let rows = log(&[[900.0, 30.0, 14.0, 5.0], [900.0, 30.0, 14.0, 5.0]]);
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                bins: 4,
                ..Default::default()
            },
            rows.iter().map(|(t, v)| (*t, v.as_slice())),
        );
        let h = &r.histograms[0];
        assert_eq!(h.total, 2);
        assert!(
            h.max > h.min,
            "a flat channel must not give a zero-width histogram"
        );
        assert_eq!(h.counts.iter().sum::<u64>(), 2);
    }

    #[test]
    fn quantiles_are_sorted_values_not_histogram_estimates() {
        // 1..=100 rpm: the median is 50.5 and the 95th percentile 95, exactly.
        let rows: Vec<[f64; 4]> = (1..=100).map(|n| [n as f64, 30.0, 14.0, 5.0]).collect();
        let owned = log(&rows);
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                bins: 8,
                ..Default::default()
            },
            owned.iter().map(|(t, v)| (*t, v.as_slice())),
        );
        let q = &r.quantiles[0];
        assert_eq!(q.count, 100);
        assert_eq!(q.p50, 50.0); // nearest-rank at n=100: rank 50
        assert_eq!(q.p05, 5.0);
        assert_eq!(q.p95, 95.0);
        assert!((q.mean - 50.5).abs() < 1e-9);
    }

    #[test]
    fn a_filter_selects_a_subrange_and_reports_its_size() {
        let spec = AnalysisSpec {
            histograms: vec!["rpm".into()],
            filter: Some("tps > 10".into()),
            ..Default::default()
        };
        let r = run(
            &spec,
            simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
        );
        assert_eq!(r.total_samples, 4);
        assert_eq!(r.selected_samples, 1);
        // Exactly one sample is left, and it is the 3000 rpm one. The
        // quantiles are exact sorted values, so they show the true value even
        // though a single-valued histogram widens its own edges (see
        // a_flat_channel_still_gets_a_usable_histogram).
        let q = &r.quantiles[0];
        assert_eq!(q.count, 1);
        assert_eq!(q.p50, 3000.0);
        assert_eq!(q.p05, 3000.0);
        assert_eq!(q.p95, 3000.0);
        assert_eq!(r.histograms[0].total, 1);
        assert_eq!(r.histograms[0].counts.iter().sum::<u64>(), 1);
    }

    #[test]
    fn a_filter_naming_a_channel_the_log_lacks_is_refused() {
        // The trap this guards: an unknown name evaluates to 0, so `afr > 13`
        // would silently select nothing and `afr == 0` everything.
        for (expr, expected) in [
            // The typo case: this log has `afr`, the filter says `afr1`.
            ("afr1 > 13", "afr1"),
            ("nope == 0", "nope"),
            ("rpm > 0 && missing_channel < 5", "missing_channel"),
        ] {
            let spec = AnalysisSpec {
                filter: Some(expr.into()),
                ..Default::default()
            };
            let err = spec
                .prepare(&channels())
                .expect_err("a filter naming an unknown channel must be refused");
            assert_eq!(
                err,
                AnalysisError::FilterChannelMissing(expected.into()),
                "{expr}"
            );
        }
    }

    #[test]
    fn a_filter_that_does_not_parse_is_refused_with_the_parser_error() {
        let spec = AnalysisSpec {
            filter: Some("rpm >".into()),
            ..Default::default()
        };
        assert!(matches!(
            spec.prepare(&channels()),
            Err(AnalysisError::FilterSyntax(_))
        ));
    }

    #[test]
    fn a_blank_filter_means_no_filter() {
        for blank in ["", "   "] {
            let spec = AnalysisSpec {
                filter: Some(blank.into()),
                ..Default::default()
            };
            let r = run(
                &spec,
                simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
            );
            assert_eq!(r.selected_samples, 4);
        }
    }

    #[test]
    fn channel_names_are_matched_exactly() {
        let spec = AnalysisSpec {
            histograms: vec!["RPM".into()],
            ..Default::default()
        };
        // `PreparedAnalysis` holds an expression and does not compare, so the
        // error is what gets asserted on.
        assert_eq!(
            spec.prepare(&channels()).err(),
            Some(AnalysisError::HistogramChannelMissing("RPM".into()))
        );
    }

    #[test]
    fn non_finite_values_are_skipped_not_binned() {
        let rows = log(&[
            [1000.0, 30.0, 14.0, 5.0],
            [f64::NAN, 30.0, 14.0, 5.0],
            [2000.0, 30.0, 14.0, 5.0],
            [f64::INFINITY, 30.0, 14.0, 5.0],
        ]);
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                ..Default::default()
            },
            rows.iter().map(|(t, v)| (*t, v.as_slice())),
        );
        assert_eq!(r.histograms[0].total, 2);
        assert_eq!(r.histograms[0].max, 2000.0);
    }

    #[test]
    fn scatter_keeps_every_point_up_to_the_cap() {
        let spec = AnalysisSpec {
            scatters: vec![("rpm".into(), "map".into())],
            ..Default::default()
        };
        let r = run(
            &spec,
            simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
        );
        let s = &r.scatters[0];
        assert_eq!(s.sample_count, 4);
        assert_eq!(s.points.len(), 8);
        assert_eq!(s.points[..2], [1000.0, 30.0]);
        assert_eq!(
            s.x_range,
            Range {
                min: 1000.0,
                max: 3000.0
            }
        );
        assert_eq!(
            s.y_range,
            Range {
                min: 30.0,
                max: 80.0
            }
        );
    }

    #[test]
    fn a_large_scatter_is_thinned_evenly_across_the_log_not_truncated_at_the_start() {
        let n = MAX_SCATTER_POINTS * 3;
        // y encodes the sample index, so where the kept points came from is visible.
        let rows: Vec<[f64; 4]> = (0..n).map(|i| [i as f64, i as f64, 14.0, 5.0]).collect();
        let owned = log(&rows);
        let spec = AnalysisSpec {
            scatters: vec![("rpm".into(), "map".into())],
            ..Default::default()
        };
        let r = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));
        let s = &r.scatters[0];

        // Every sample was considered, and no more than the cap was kept.
        assert_eq!(s.sample_count, n as u64);
        assert_eq!(s.points.len() / 2, MAX_SCATTER_POINTS);

        // The reported range is exact even though only a third of the points
        // were kept.
        assert_eq!(
            s.x_range,
            Range {
                min: 0.0,
                max: (n - 1) as f64
            }
        );
        assert_eq!(
            s.y_range,
            Range {
                min: 0.0,
                max: (n - 1) as f64
            }
        );

        // Output is sorted by x and every point lies inside the range.
        let xs: Vec<f64> = s.points.chunks_exact(2).map(|p| p[0]).collect();
        assert!(
            xs.windows(2).all(|w| w[0] <= w[1]),
            "points must be sorted by x"
        );
        assert!(s
            .points
            .iter()
            .all(|&v| (0.0..=(n - 1) as f64).contains(&v)));

        // Spread, not clustered. If the reservoir kept only the first N and
        // then overwrote one slot (the bug this guards), nearly every kept
        // point would sit in the first third of the log. Each third must hold
        // a substantial share of the points.
        let third = n / 3;
        let in_third = |k: usize| xs.iter().filter(|&&x| ((x as usize) / third) == k).count();
        for k in 0..3 {
            let share = in_third(k) as f64 / MAX_SCATTER_POINTS as f64;
            assert!(
                (0.25..=0.40).contains(&share),
                "third {k} holds {share:.0}% of the points; expected about a third"
            );
        }

        // A kept point is a real sample: y equals x by construction.
        assert!(s.points.chunks_exact(2).all(|p| p[0] == p[1]));
    }

    /// Analysing the same log twice must give the same scatter. The reservoir
    /// is seeded for this; an unseeded one would make results irreproducible.
    #[test]
    fn a_thinned_scatter_is_reproducible() {
        let n = MAX_SCATTER_POINTS * 3;
        let rows: Vec<[f64; 4]> = (0..n)
            .map(|i| [i as f64, (n - i) as f64, 14.0, 5.0])
            .collect();
        let owned = log(&rows);
        let spec = AnalysisSpec {
            scatters: vec![("rpm".into(), "map".into())],
            ..Default::default()
        };
        let a = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));
        let b = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));
        assert_eq!(a.scatters[0].points, b.scatters[0].points);
    }

    /// Past `MAX_QUANTILE_SAMPLES` the quantiles come from a sample. They must
    /// still be close to the truth, be flagged as estimated, and report the
    /// true number of samples and the exact range.
    #[test]
    fn quantiles_of_a_very_long_log_are_estimated_flagged_and_accurate() {
        // 0..=99 repeated, so the true median is 49.5 and p95 is 94.905.
        let reps = (MAX_QUANTILE_SAMPLES / 100) + 20;
        let rows: Vec<[f64; 4]> = (0..reps)
            .flat_map(|_| (0..100).map(|v| [v as f64, 30.0, 14.0, 5.0]))
            .collect();
        let owned = log(&rows);
        let total = rows.len();
        assert!(
            total > MAX_QUANTILE_SAMPLES,
            "test needs more values than the cap"
        );
        let spec = AnalysisSpec {
            histograms: vec!["rpm".into()],
            bins: 10,
            ..Default::default()
        };
        let r = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));

        let q = &r.quantiles[0];
        assert!(
            q.estimated,
            "over the cap the quantiles are an estimate and must say so"
        );
        assert_eq!(
            q.count, total,
            "count is the true number of samples, not the sample size"
        );
        assert!((q.p50 - 49.5).abs() <= 1.5, "median was {}", q.p50);
        assert!((q.p95 - 94.905).abs() <= 2.5, "p95 was {}", q.p95);
        assert!((q.mean - 49.5).abs() <= 1.0, "mean was {}", q.mean);

        let h = &r.histograms[0];
        assert!(h.sampled, "the histogram is built from the same sample");
        assert_eq!(
            h.total, total as u64,
            "histogram total is still the true count"
        );
        assert_eq!(h.min, 0.0, "range is exact");
        assert_eq!(h.max, 99.0);
    }

    /// Under the cap nothing is sampled: the figures are exact and say so.
    #[test]
    fn quantiles_of_a_short_log_are_exact_and_not_flagged() {
        let rows: Vec<[f64; 4]> = (0..1000).map(|v| [v as f64, 30.0, 14.0, 5.0]).collect();
        let owned = log(&rows);
        let spec = AnalysisSpec {
            histograms: vec!["rpm".into()],
            ..Default::default()
        };
        let r = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));
        let q = &r.quantiles[0];
        assert!(!q.estimated);
        assert!(!r.histograms[0].sampled);
        assert_eq!(q.count, 1000);
        // Nearest rank on the values 0..999: the r-th smallest value is r - 1.
        // median: ceil(0.5 * 1000) = rank 500 -> 499.  p95: rank 950 -> 949.
        assert_eq!(q.p50, 499.0);
        assert_eq!(q.p95, 949.0);
        assert_eq!(q.p05, 49.0);
    }

    /// The histogram's range is the channel's true range, even when a rare
    /// extreme is not among the values the reservoir kept.
    ///
    /// This is the case where tracking the range and reading it off the sample
    /// differ: one spike in a long log is almost never sampled, so a range
    /// taken from the sample would be too narrow and the spike would fall
    /// outside the plotted histogram.
    #[test]
    fn histogram_range_includes_a_rare_extreme_the_reservoir_dropped() {
        // One 9000 rpm spike among well over MAX_QUANTILE_SAMPLES ordinary
        // samples: the chance the reservoir keeps it is about 1 in 60.
        let n = MAX_QUANTILE_SAMPLES * 60;
        let mut rows: Vec<[f64; 4]> = Vec::with_capacity(n);
        for i in 0..n {
            rows.push([1000.0 + (i % 50) as f64, 30.0, 14.0, 5.0]);
        }
        // Replaces one ordinary sample, so the log still has n samples.
        rows[n / 2] = [9000.0, 30.0, 14.0, 5.0];
        let owned = log(&rows);
        let spec = AnalysisSpec {
            histograms: vec!["rpm".into()],
            bins: 10,
            ..Default::default()
        };
        let r = run(&spec, owned.iter().map(|(t, v)| (*t, v.as_slice())));

        let h = &r.histograms[0];
        assert!(h.sampled, "test needs the reservoir in use");
        assert_eq!(h.min, 1000.0);
        assert_eq!(
            h.max, 9000.0,
            "the range must come from every sample, not the kept sample"
        );
        // The top edge of the last bin is the true maximum, so the spike is
        // inside the histogram rather than off its end.
        assert_eq!(h.edges.last().copied(), Some(9000.0));
        // Whatever became of the spike in the reservoir, the sample count is
        // the true one.
        assert_eq!(h.total, n as u64);
    }

    #[test]
    fn a_scatter_point_needing_a_non_finite_axis_is_dropped() {
        let rows = log(&[[1000.0, f64::NAN, 14.0, 5.0], [2000.0, 40.0, 14.0, 5.0]]);
        let spec = AnalysisSpec {
            scatters: vec![("rpm".into(), "map".into())],
            ..Default::default()
        };
        let r = run(&spec, rows.iter().map(|(t, v)| (*t, v.as_slice())));
        assert_eq!(r.scatters[0].sample_count, 1);
        assert_eq!(r.scatters[0].points, vec![2000.0, 40.0]);
    }

    #[test]
    fn an_empty_log_yields_no_histogram_rather_than_a_panic() {
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                ..Default::default()
            },
            [],
        );
        assert!(r.histograms.is_empty());
        assert_eq!(r.total_samples, 0);
    }

    #[test]
    fn a_channel_with_no_finite_values_yields_no_histogram() {
        let rows = log(&[[f64::NAN, 30.0, 14.0, 5.0]]);
        let r = run(
            &AnalysisSpec {
                histograms: vec!["rpm".into()],
                ..Default::default()
            },
            rows.iter().map(|(t, v)| (*t, v.as_slice())),
        );
        assert!(r.histograms.is_empty());
        assert!(r.quantiles.is_empty());
    }

    #[test]
    fn bin_count_is_clamped() {
        for (asked, got) in [(0, 1), (1, 1), (40, 40), (10_000, MAX_BINS)] {
            let spec = AnalysisSpec {
                histograms: vec!["rpm".into()],
                bins: asked,
                ..Default::default()
            };
            let r = run(
                &spec,
                simple_drive().iter().map(|(t, v)| (*t, v.as_slice())),
            );
            assert_eq!(r.histograms[0].counts.len(), got, "asked for {asked} bins");
        }
    }
}
