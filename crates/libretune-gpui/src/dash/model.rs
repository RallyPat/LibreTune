//! What a dashboard shows and where, in LibreTune's own terms.
//!
//! A dashboard file (ours or TS's) lists gauges with a TS painter and a
//! place on a free canvas. The app draws six kinds of instrument card on a
//! grid that reflows with the window instead: each painter maps to the
//! nearest kind, each gauge gets a tile size, and the cards keep the file's
//! reading order. A file saved by the app's designer can say both outright
//! (`lt_kind`, `lt_tile`) and that its order is the grid's (`lt_grid`).

use libretune_core::dash::{DashComponent, DashFile, GaugeConfig, GaugePainter, IndicatorConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A thin 270° arc with the number inside.
    Dial,
    /// A number over a thin bar with its limits marked.
    Bar,
    /// A label and a big number.
    Number,
    /// A number over the channel's recent history.
    Graph,
    /// Several channels' histories on one chart.
    Trend,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Dial => "dial",
            Kind::Bar => "bar",
            Kind::Number => "number",
            Kind::Graph => "graph",
            Kind::Trend => "trend",
        }
    }

    fn from_key(s: &str) -> Option<Self> {
        [
            Kind::Dial,
            Kind::Bar,
            Kind::Number,
            Kind::Graph,
            Kind::Trend,
        ]
        .into_iter()
        .find(|k| k.key() == s.trim())
    }

    /// Needs the channel's recent values.
    pub fn graphs(self) -> bool {
        matches!(self, Kind::Graph | Kind::Trend)
    }
}

/// The nearest kind for a TS painter.
pub fn kind_for(p: &GaugePainter) -> Kind {
    use GaugePainter as P;
    match p {
        P::AnalogGauge
        | P::BasicAnalogGauge
        | P::CircleAnalogGauge
        | P::AsymmetricSweepGauge
        | P::Tachometer
        | P::RoundGauge
        | P::RoundDashedGauge
        | P::FuelMeter
        | P::AnalogBarGauge
        | P::AnalogMovingBarGauge => Kind::Dial,
        P::HorizontalBarGauge
        | P::VerticalBarGauge
        | P::HorizontalLineGauge
        | P::HorizontalDashedBar
        | P::VerticalDashedBar => Kind::Bar,
        P::LineGraph | P::Histogram | P::TelemetryStat => Kind::Graph,
        P::MultiChannelTrend => Kind::Trend,
        P::BasicReadout => Kind::Number,
    }
}

pub fn kind_of(g: &GaugeConfig) -> Kind {
    g.extra_attrs
        .get("lt_kind")
        .and_then(|k| Kind::from_key(k))
        .unwrap_or_else(|| kind_for(&g.gauge_painter))
}

/// A card's size in grid cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    /// One cell.
    Small,
    /// Two cells across.
    Wide,
    /// Two by two.
    Large,
    /// The whole width, two rows.
    Full,
}

impl Tile {
    pub fn key(self) -> &'static str {
        match self {
            Tile::Small => "small",
            Tile::Wide => "wide",
            Tile::Large => "large",
            Tile::Full => "full",
        }
    }

    fn from_key(s: &str) -> Option<Self> {
        [Tile::Small, Tile::Wide, Tile::Large, Tile::Full]
            .into_iter()
            .find(|t| t.key() == s.trim())
    }

    /// (columns, rows) on a grid `cols` wide.
    pub fn span(self, cols: usize) -> (usize, usize) {
        let cols = cols.max(1);
        match self {
            Tile::Small => (1, 1),
            Tile::Wide => (2.min(cols), 1),
            Tile::Large => (2.min(cols), 2),
            Tile::Full => (cols, 2),
        }
    }
}

/// A gauge's tile: the file's choice, else by kind (a telemetry stat, a
/// number with its history, stays one cell).
pub fn tile_of(g: &GaugeConfig, kind: Kind) -> Tile {
    let by_kind = match kind {
        _ if g.gauge_painter == GaugePainter::TelemetryStat => Tile::Small,
        Kind::Dial => Tile::Large,
        Kind::Bar | Kind::Graph => Tile::Wide,
        Kind::Number => Tile::Small,
        Kind::Trend => Tile::Full,
    };
    g.extra_attrs
        .get("lt_tile")
        .and_then(|t| Tile::from_key(t))
        .unwrap_or(by_kind)
}

/// A gauge or indicator with the conditions that show it: its cluster's
/// and its own (an INI expression each; shown while all are true).
pub struct Placed<'a, T> {
    pub item: &'a T,
    pub conditions: Vec<String>,
}

fn conditions(cluster: &Option<String>, own: &Option<String>) -> Vec<String> {
    [cluster, own]
        .into_iter()
        .flatten()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// Rows: tops within 4 % of each other, then left to right.
fn reading_order<T>(items: &mut [Placed<'_, T>], at: impl Fn(&T) -> (f64, f64)) {
    let band = |y: f64| (y / 0.04).round() as i64;
    items.sort_by(|a, b| {
        let ((ax, ay), (bx, by)) = (at(a.item), at(b.item));
        band(ay).cmp(&band(by)).then(ax.total_cmp(&bx))
    });
}

/// The gauges in the order the cards go, cluster by cluster: a cluster's
/// own order when the app laid it out (`lt_grid`), else reading order on
/// its canvas (rows top to bottom, then left to right).
pub fn gauge_order(file: &DashFile) -> Vec<Placed<'_, GaugeConfig>> {
    let mut out = Vec::new();
    for cluster in file.clusters() {
        let mut gauges: Vec<Placed<'_, GaugeConfig>> = cluster
            .components
            .iter()
            .filter_map(|c| match c {
                DashComponent::Gauge(g) => Some(Placed {
                    item: g.as_ref(),
                    conditions: conditions(&cluster.enabled_condition, &g.enabled_condition),
                }),
                DashComponent::Indicator(_) => None,
            })
            .collect();
        let grid = cluster
            .extra_attrs
            .get("lt_grid")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        if !grid {
            reading_order(&mut gauges, |g| (g.relative_x, g.relative_y));
        }
        out.extend(gauges);
    }
    out
}

/// The indicators in reading order, cluster by cluster.
pub fn indicator_order(file: &DashFile) -> Vec<Placed<'_, IndicatorConfig>> {
    let mut out = Vec::new();
    for cluster in file.clusters() {
        let mut lights: Vec<Placed<'_, IndicatorConfig>> = cluster
            .components
            .iter()
            .filter_map(|c| match c {
                DashComponent::Indicator(i) => Some(Placed {
                    item: i.as_ref(),
                    conditions: conditions(&cluster.enabled_condition, &i.enabled_condition),
                }),
                DashComponent::Gauge(_) => None,
            })
            .collect();
        reading_order(&mut lights, |i| (i.relative_x, i.relative_y));
        out.extend(lights);
    }
    out
}

/// Where each card goes on a grid `cols` wide: the first free place that
/// fits, scanning rows top to bottom and each row left to right, so small
/// cards fill the gaps big ones leave. Returns (column, row) per card, in
/// order, and the rows used.
pub fn pack(cols: usize, spans: &[(usize, usize)]) -> (Vec<(usize, usize)>, usize) {
    let cols = cols.max(1);
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut places = Vec::with_capacity(spans.len());
    let free = |taken: &Vec<Vec<bool>>, c: usize, r: usize, w: usize, h: usize| {
        (r..r + h).all(|row| (c..c + w).all(|col| taken.get(row).is_none_or(|t| !t[col])))
    };
    for &(w, h) in spans {
        let (w, h) = (w.clamp(1, cols), h.max(1));
        let mut row = 0;
        let place = loop {
            if let Some(c) = (0..=cols - w).find(|&c| free(&taken, c, row, w, h)) {
                break (c, row);
            }
            row += 1;
        };
        while taken.len() < place.1 + h {
            taken.push(vec![false; cols]);
        }
        for row in taken.iter_mut().skip(place.1).take(h) {
            for cell in row.iter_mut().skip(place.0).take(w) {
                *cell = true;
            }
        }
        places.push(place);
    }
    (places, taken.len())
}

/// How many columns fit `width` with cells at least `min` wide and `gap`
/// between them.
pub fn columns(width: f32, min: f32, gap: f32) -> usize {
    (((width + gap) / (min + gap)).floor() as usize).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Warn,
    Danger,
}

/// A limit worth drawing: set, finite, inside the range, and not at the
/// gauge's own end (where most files put "no limit"). A high limit at or
/// below the low end, or a low one at or above the high end, can't be
/// meant: an expression over a tune value that is still zero.
pub fn meant(g: &GaugeConfig, limit: Option<f64>) -> Option<f64> {
    let l = limit.filter(|l| l.is_finite())?;
    let (lo, hi) = (g.min.min(g.max), g.max.max(g.min));
    (l > lo && l < hi).then_some(l)
}

/// The stretches of the range past its limits, as (from, to) fractions
/// with their level: below the low limits and above the high ones.
pub fn zones(g: &GaugeConfig) -> Vec<(f32, f32, Level)> {
    let f = |v: f64| super::geom::fraction(g, v).clamp(0., 1.);
    let mut out = Vec::new();
    let lc = meant(g, g.low_critical);
    let lw = meant(g, g.low_warning);
    let hw = meant(g, g.high_warning);
    let hc = meant(g, g.high_critical);
    if let Some(l) = lw {
        out.push((lc.map_or(0., f), f(l), Level::Warn));
    }
    if let Some(l) = lc {
        out.push((0., f(l), Level::Danger));
    }
    if let Some(l) = hw {
        out.push((f(l), hc.map_or(1., f), Level::Warn));
    }
    if let Some(l) = hc {
        out.push((f(l), 1., Level::Danger));
    }
    out.retain(|(a, b, _)| b > a);
    out
}

/// One more line on a trend card, from the gauge's `lt_series<N>_*`
/// attributes (N = 2 to 12). Lines take the app's series colours in turn,
/// not the file's.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesSpec {
    pub channel: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
}

pub fn series_specs(g: &GaugeConfig) -> Vec<SeriesSpec> {
    let a = &g.extra_attrs;
    (2..=12)
        .filter_map(|n| {
            let channel = a.get(&format!("lt_series{n}_channel"))?.trim().to_string();
            if channel.is_empty() {
                return None;
            }
            let num = |k: &str, d: f64| {
                a.get(&format!("lt_series{n}_{k}"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(d)
            };
            Some(SeriesSpec {
                label: a
                    .get(&format!("lt_series{n}_label"))
                    .filter(|l| !l.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| channel.clone()),
                min: num("min", 0.),
                max: num("max", 100.),
                channel,
            })
        })
        .collect()
}

/// A gauge's label: its title, else (on a trend) its first line's label,
/// else its channel.
pub fn label_of(g: &GaugeConfig) -> String {
    [g.title.trim(), g.output_channel.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Gauge")
        .to_string()
}

/// A trend's first line's label.
pub fn first_series_label(g: &GaugeConfig) -> String {
    g.extra_attrs
        .get("lt_series1_label")
        .filter(|l| !l.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| {
            if g.output_channel.is_empty() {
                label_of(g)
            } else {
                g.output_channel.clone()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{
        columns, gauge_order, kind_of, pack, series_specs, tile_of, zones, Kind, Level, Tile,
    };
    use libretune_core::dash::{DashComponent, DashFile, GaugeConfig, GaugePainter};

    fn at(x: f64, y: f64, id: &str) -> DashComponent {
        DashComponent::Gauge(Box::new(GaugeConfig {
            id: id.into(),
            relative_x: x,
            relative_y: y,
            ..GaugeConfig::default()
        }))
    }

    #[test]
    fn painters_map_to_kinds_unless_the_file_says() {
        let mut g = GaugeConfig {
            gauge_painter: GaugePainter::Tachometer,
            ..GaugeConfig::default()
        };
        assert_eq!(kind_of(&g), Kind::Dial);
        assert_eq!(tile_of(&g, Kind::Dial), Tile::Large);
        g.extra_attrs.insert("lt_kind".into(), "number".into());
        g.extra_attrs.insert("lt_tile".into(), "wide".into());
        assert_eq!(kind_of(&g), Kind::Number);
        assert_eq!(tile_of(&g, Kind::Number), Tile::Wide);
    }

    #[test]
    fn cards_follow_reading_order_unless_laid_out() {
        let mut file = DashFile::default();
        file.gauge_cluster.components =
            vec![at(0.5, 0.51, "b"), at(0.0, 0.5, "a"), at(0.9, 0.0, "top")];
        let ids = |f: &DashFile| -> Vec<String> {
            gauge_order(f).iter().map(|g| g.item.id.clone()).collect()
        };
        assert_eq!(ids(&file), ["top", "a", "b"]);
        file.gauge_cluster
            .extra_attrs
            .insert("lt_grid".into(), "1".into());
        assert_eq!(ids(&file), ["b", "a", "top"]);
        // Further clusters follow, each with its condition on its gauges.
        file.additional_clusters
            .push(libretune_core::dash::GaugeCluster {
                enabled_condition: Some(" hasWideband ".into()),
                components: vec![at(0., 0., "extra")],
                ..Default::default()
            });
        let placed = gauge_order(&file);
        assert_eq!(placed[3].item.id, "extra");
        assert_eq!(placed[3].conditions, ["hasWideband"]);
        assert!(placed[0].conditions.is_empty());
    }

    #[test]
    fn small_cards_fill_the_gaps() {
        // 4 columns: a large card, then smalls fill beside and under it.
        let (places, rows) = pack(4, &[(2, 2), (1, 1), (1, 1), (1, 1), (1, 1), (4, 2)]);
        assert_eq!(places, [(0, 0), (2, 0), (3, 0), (2, 1), (3, 1), (0, 2)]);
        assert_eq!(rows, 4);
        // Too wide a card is cut to the grid.
        assert_eq!(pack(1, &[(2, 1), (1, 1)]).0, [(0, 0), (0, 1)]);
        assert_eq!(columns(1000., 170., 12.), 5);
        assert_eq!(columns(100., 170., 12.), 1);
    }

    #[test]
    fn zones_skip_limits_that_cannot_be_meant() {
        let g = GaugeConfig {
            min: 0.,
            max: 100.,
            low_warning: Some(10.),
            high_warning: Some(80.),
            high_critical: Some(90.),
            // At the gauge's own end: no limit.
            low_critical: Some(0.),
            ..GaugeConfig::default()
        };
        assert_eq!(
            zones(&g),
            [
                (0., 0.1, Level::Warn),
                (0.8, 0.9, Level::Warn),
                (0.9, 1., Level::Danger)
            ]
        );
        let rpm = GaugeConfig {
            min: 0.,
            max: 8000.,
            high_critical: Some(0.),
            ..GaugeConfig::default()
        };
        assert!(zones(&rpm).is_empty());
    }

    #[test]
    fn trend_lines_come_from_the_attributes() {
        let mut g = GaugeConfig::default();
        for (k, v) in [
            ("lt_series2_channel", "map"),
            ("lt_series2_max", "250"),
            ("lt_series4_channel", "tps"),
            ("lt_series4_label", "Throttle"),
        ] {
            g.extra_attrs.insert(k.into(), v.into());
        }
        let s = series_specs(&g);
        assert_eq!(s.len(), 2);
        assert_eq!(
            (s[0].channel.as_str(), s[0].label.as_str(), s[0].max),
            ("map", "map", 250.)
        );
        assert_eq!(
            (s[1].label.as_str(), s[1].min, s[1].max),
            ("Throttle", 0., 100.)
        );
    }
}
