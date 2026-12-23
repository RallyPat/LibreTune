//! Dashboard instruments (`lt.css` `.gauge`): flat cards in the app's own
//! colours, each a label, a number in the number font, and one thin
//! graphic — an arc, a bar, a history line or several. Past a limit the
//! number and the graphic turn `--warn` or `--danger`; limits are marked on
//! the track. Numbers show the latest value; only the graphics glide.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::pen::{alpha, Align, Base, Fill, Font, Pen};
use crate::look::Lt;
use crate::theme::text;

/// How a value stands against its limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Level {
    #[default]
    Normal,
    Warn,
    Danger,
}

impl Level {
    /// The colour for a value at this level; `normal` below the limits.
    pub fn color(self, normal: Hsla, lt: &Lt) -> Hsla {
        match self {
            Level::Normal => normal,
            Level::Warn => lt.colors.warn,
            Level::Danger => lt.colors.danger,
        }
    }
}

/// A gauge's label and its value as text.
#[derive(Clone, Debug)]
pub struct Reading {
    pub label: SharedString,
    pub value: SharedString,
    pub units: SharedString,
    pub level: Level,
}

/// Where a gauge's graphic stands, as fractions of its range (0 to 1).
#[derive(Clone, Debug, Default)]
pub struct Scale {
    /// The (gliding) value.
    pub fill: f32,
    /// Stretches past the limits: (from, to, level).
    pub zones: Vec<(f32, f32, Level)>,
    /// A held peak, when the gauge holds one.
    pub peak: Option<f32>,
    /// The range's ends as text.
    pub ends: (SharedString, SharedString),
}

fn rgba(c: Hsla) -> Rgba {
    c.into()
}

/// The card (`.gauge`): panel, 1px border, 10px corners.
fn card(lt: &Lt) -> Div {
    v_flex()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .px(px(14.))
        .py(px(12.))
        .gap(px(6.))
        .rounded(px(10.))
        .bg(lt.colors.panel)
        .border_1()
        .border_color(lt.colors.border)
}

/// The label (`.gauge .lab`): muted, one line.
fn label(s: SharedString, lt: &Lt) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(lt.text(text::LABEL))
        .text_color(lt.colors.muted)
        .child(s)
}

/// The number and its units on one baseline (`.gauge .num`).
fn number(r: &Reading, size: f32, lt: &Lt) -> Div {
    h_flex()
        .items_baseline()
        .gap(px(5.))
        .min_w_0()
        .child(
            div()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(size))
                .line_height(relative(1.05))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(r.level.color(lt.colors.text, lt))
                .child(r.value.clone()),
        )
        .when(!r.units.is_empty(), |row| {
            row.child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(lt.colors.muted)
                    .child(r.units.clone()),
            )
        })
}

/// A label and a big number.
pub fn number_card(r: &Reading, lt: &Lt) -> AnyElement {
    card(lt)
        .justify_between()
        .child(label(r.label.clone(), lt))
        .child(number(r, text::NUM_LG * 1.25, lt))
        .into_any_element()
}

/// A card for a gauge with nothing to show: its label and why, faint.
pub fn missing_card(label_text: SharedString, why: SharedString, lt: &Lt) -> AnyElement {
    card(lt)
        .child(label(label_text, lt))
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .text_size(lt.text(text::SMALL))
                .text_color(lt.colors.faint)
                .child(why),
        )
        .into_any_element()
}

/// The fill's colour: the accent, or the level's.
fn fill_color(level: Level, lt: &Lt) -> Hsla {
    level.color(lt.colors.accent, lt)
}

/// A number over a thin bar (`.gauge .bar`), its limits marked, its ends
/// below.
pub fn bar_card(r: &Reading, s: &Scale, lt: &Lt) -> AnyElement {
    card(lt)
        .justify_between()
        .child(
            h_flex()
                .justify_between()
                .items_baseline()
                .gap(px(8.))
                .child(label(r.label.clone(), lt))
                .child(number(r, text::NUM_LG, lt)),
        )
        .child(bar(r, s, lt))
        .into_any_element()
}

/// A gauge inside a section (`.gauge.plain`): no frame of its own, the
/// whole label over the number, and the bar when there is a scale.
pub fn gauge_plain(r: &Reading, s: Option<&Scale>, lt: &Lt) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap(px(4.))
        .child(
            div()
                .text_size(lt.text(text::LABEL))
                .text_color(lt.colors.muted)
                .child(r.label.clone()),
        )
        .child(number(r, text::NUM_LG, lt))
        .children(s.map(|s| bar(r, s, lt)))
        .into_any_element()
}

/// The bar, its limits marked, and its ends below.
fn bar(r: &Reading, s: &Scale, lt: &Lt) -> Div {
    let track = rgba(lt.colors.raised);
    let fill = rgba(fill_color(r.level, lt));
    let muted = rgba(lt.colors.muted);
    // A mark where each stretch past a limit begins (and a low one ends).
    let marks: Vec<(f32, Rgba)> = s
        .zones
        .iter()
        .flat_map(|(a, b, l)| {
            let c = rgba(l.color(lt.colors.text, lt));
            [(*a, c), (*b, c)]
        })
        .filter(|(f, _)| *f > 0.001 && *f < 0.999)
        .collect();
    let (frac, peak) = (s.fill.clamp(0., 1.), s.peak);
    let bar = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let w = f32::from(bounds.size.width);
            let mut pen = Pen::new(bounds, window, cx);
            pen.round_rect(0., 3., w, 6., 3., track);
            let fw = w * frac;
            if fw > 0.5 {
                pen.round_rect(0., 3., fw.max(6.), 6., 3., fill);
            }
            for (f, c) in &marks {
                pen.fill_rect(w * f - 1., 0., 2., 12., *c);
            }
            if let Some(p) = peak {
                pen.fill_rect(w * p.clamp(0., 1.) - 1., 0., 2., 12., muted);
            }
        },
    )
    .w_full()
    .h(px(12.));
    let ends = |s: &SharedString| {
        div()
            .font_family(text::NUM_FONT)
            .text_size(lt.text(text::TINY))
            .text_color(lt.colors.faint)
            .child(s.clone())
    };
    v_flex().w_full().gap(px(4.)).child(bar).child(
        h_flex()
            .justify_between()
            .child(ends(&s.ends.0))
            .child(ends(&s.ends.1)),
    )
}

/// The arc's start (radians): 135°, so 270° of travel leaves the gap at the
/// bottom.
const ARC_START: f32 = 0.75 * std::f32::consts::PI;
const ARC_SWEEP: f32 = 1.5 * std::f32::consts::PI;

/// A thin 270° arc with the number inside (`.gauge .dial`): track, the
/// stretches past the limits as a thin outer ring, the value as a round-
/// ended arc, a held peak as a tick, the range's ends under the arc.
pub fn dial_card(r: &Reading, s: &Scale, lt: &Lt) -> AnyElement {
    let track = rgba(lt.colors.raised);
    let fill = rgba(fill_color(r.level, lt));
    let value_color = rgba(r.level.color(lt.colors.text, lt));
    let muted = rgba(lt.colors.muted);
    let faint = rgba(lt.colors.faint);
    let zones: Vec<(f32, f32, Rgba)> = s
        .zones
        .iter()
        .map(|(a, b, l)| (*a, *b, rgba(l.color(lt.colors.text, lt))))
        .collect();
    let (value, units) = (r.value.to_string(), r.units.to_string());
    let (lo, hi) = (s.ends.0.to_string(), s.ends.1.to_string());
    let (frac, peak) = (s.fill.clamp(0., 1.), s.peak);
    let num_max = f32::from(lt.text(text::NUM_XL));
    let small = f32::from(lt.text(text::SMALL));
    let tiny = f32::from(lt.text(text::TINY));
    let at = |f: f32| ARC_START + ARC_SWEEP * f.clamp(0., 1.);
    let arc = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            // The arc's box is 2r wide and r(1 + sin 45°) tall, plus the
            // stroke; the ends' labels sit in the gap below.
            let stroke = (w.min(h) * 0.045).clamp(5., 9.);
            let r = ((w / 2.).min((h - tiny) / 1.75) - stroke).max(8.);
            let (cx0, cy0) = (
                w / 2.,
                stroke + r + (h - tiny - stroke - r * 1.75).max(0.) / 2.,
            );
            let mut pen = Pen::new(bounds, window, cx);
            pen.round_arc(
                cx0,
                cy0,
                r,
                ARC_START,
                ARC_START + ARC_SWEEP,
                false,
                stroke,
                track,
            );
            let ring = r + stroke / 2. + 4.;
            for (a, b, c) in &zones {
                pen.arc(cx0, cy0, ring, at(*a), at(*b), false, 2., alpha(*c, 0.9));
            }
            if frac > 0.002 {
                pen.round_arc(cx0, cy0, r, ARC_START, at(frac), false, stroke, fill);
            }
            if let Some(p) = peak {
                let a = at(p);
                let (x0, y0) = super::pen::polar(cx0, cy0, r - stroke / 2. - 3., a);
                let (x1, y1) = super::pen::polar(cx0, cy0, r + stroke / 2. + 3., a);
                pen.line(x0, y0, x1, y1, 2., muted);
            }
            let size = (r * 0.42).min(num_max).max(12.);
            let vy = cy0 - size * 0.12;
            pen.text(
                &value,
                cx0,
                vy,
                size,
                value_color,
                Align::Center,
                Base::Middle,
                Font::NUM,
            );
            if !units.is_empty() {
                pen.text(
                    &units,
                    cx0,
                    vy + size * 0.55 + 2.,
                    small,
                    muted,
                    Align::Center,
                    Base::Top,
                    Font::PLAIN,
                );
            }
            let (lx, ly) = super::pen::polar(cx0, cy0, r, ARC_START);
            let (rx, _) = super::pen::polar(cx0, cy0, r, ARC_START + ARC_SWEEP);
            let ey = ly + stroke / 2. + 3.;
            pen.text(
                &lo,
                lx,
                ey,
                tiny,
                faint,
                Align::Center,
                Base::Top,
                Font {
                    mono: true,
                    ..Font::PLAIN
                },
            );
            pen.text(
                &hi,
                rx,
                ey,
                tiny,
                faint,
                Align::Center,
                Base::Top,
                Font {
                    mono: true,
                    ..Font::PLAIN
                },
            );
        },
    )
    .w_full()
    .flex_1()
    .min_h(px(60.));
    card(lt)
        .child(label(r.label.clone(), lt))
        .child(arc)
        .into_any_element()
}

/// A line through recent values (0 to 1, oldest first) with the area under
/// it fading out, limits as faint lines, a dot at the latest.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub points: Vec<f32>,
    /// Limit lines: (fraction, level).
    pub limits: Vec<(f32, Level)>,
}

/// The label and number on one row, the channel's recent history below
/// (`.gauge .spark`).
pub fn graph_card(r: &Reading, h: &History, lt: &Lt) -> AnyElement {
    let color = rgba(fill_color(r.level, lt));
    let limits: Vec<(f32, Rgba)> = h
        .limits
        .iter()
        .map(|(f, l)| (*f, rgba(l.color(lt.colors.text, lt))))
        .collect();
    let points = h.points.clone();
    let chart = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (w, ht) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut pen = Pen::new(bounds, window, cx);
            for (f, c) in &limits {
                let y = ht - f.clamp(0., 1.) * ht;
                dashed(&mut pen, 0., w, y, alpha(*c, 0.5));
            }
            spark(&mut pen, &points, w, ht, color, true);
        },
    )
    .w_full()
    .flex_1()
    .min_h(px(24.));
    card(lt)
        .child(
            h_flex()
                .justify_between()
                .items_baseline()
                .gap(px(8.))
                .child(label(r.label.clone(), lt))
                .child(number(r, text::NUM_LG, lt)),
        )
        .child(chart)
        .into_any_element()
}

/// A horizontal dashed line.
fn dashed(pen: &mut Pen, x0: f32, x1: f32, y: f32, c: Rgba) {
    let mut x = x0;
    while x < x1 {
        pen.line(x, y, (x + 4.).min(x1), y, 1., c);
        x += 7.;
    }
}

/// A history line: the area under it fading downwards when `area`, a dot
/// at the latest value.
fn spark(pen: &mut Pen, points: &[f32], w: f32, h: f32, c: Rgba, area: bool) {
    let pts: Vec<(f32, f32)> = match points.len() {
        0 => return,
        1 => {
            let y = h - points[0].clamp(0., 1.) * h;
            vec![(0., y), (w, y)]
        }
        n => points
            .iter()
            .enumerate()
            .map(|(i, v)| (i as f32 / (n - 1) as f32 * w, h - v.clamp(0., 1.) * h))
            .collect(),
    };
    if area {
        let mut shape = vec![(pts[0].0, h)];
        shape.extend(pts.iter().copied());
        shape.push((pts[pts.len() - 1].0, h));
        pen.polygon(&shape, Fill::down(alpha(c, 0.26), alpha(c, 0.)));
    }
    pen.polyline(&pts, 1.5, c);
    let last = pts[pts.len() - 1];
    pen.circle(last.0, last.1, 3., c);
}

/// One line on a trend: its label, latest value as text, colour, and
/// recent values (0 to 1 on its own range).
#[derive(Clone, Debug)]
pub struct TrendLine {
    pub label: SharedString,
    pub value: SharedString,
    pub color: Hsla,
    pub points: Vec<f32>,
}

/// Several channels on one chart, each on its own range, with a legend of
/// their latest values (`.gauge .trend`).
pub fn trend_card(title: SharedString, lines: &[TrendLine], lt: &Lt) -> AnyElement {
    let (legend, chart) = trend(lines, lt);
    card(lt)
        .child(label(title, lt))
        .child(legend)
        .child(chart)
        .into_any_element()
}

/// A trend inside a section (`.gauge.plain`): no frame of its own; a title
/// only when there is one.
pub fn trend_plain(title: Option<SharedString>, lines: &[TrendLine], lt: &Lt) -> AnyElement {
    let (legend, chart) = trend(lines, lt);
    v_flex()
        .size_full()
        .min_w_0()
        .gap(px(6.))
        .children(title.map(|t| label(t, lt)))
        .child(legend)
        .child(chart)
        .into_any_element()
}

fn trend(lines: &[TrendLine], lt: &Lt) -> (Div, impl IntoElement) {
    let grid = rgba(lt.colors.border);
    let drawn: Vec<(Vec<f32>, Rgba)> = lines
        .iter()
        .map(|l| (l.points.clone(), rgba(l.color)))
        .collect();
    let chart = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut pen = Pen::new(bounds, window, cx);
            for i in 1..4 {
                let y = h * i as f32 / 4.;
                pen.line(0., y, w, y, 1., grid);
            }
            // The first line on top.
            for (i, (points, c)) in drawn.iter().enumerate().rev() {
                spark(&mut pen, points, w, h, *c, i == 0 && drawn.len() == 1);
            }
        },
    )
    .w_full()
    .flex_1()
    .min_h(px(40.));
    let legend = h_flex()
        .flex_wrap()
        .gap_x(px(14.))
        .gap_y(px(4.))
        .children(lines.iter().map(|l| {
            h_flex()
                .gap(px(6.))
                .items_center()
                .child(div().size(px(7.)).rounded_full().bg(l.color))
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.muted)
                        .child(l.label.clone()),
                )
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.text)
                        .child(l.value.clone()),
                )
        }));
    (legend, chart)
}

/// An on/off light as a pill (`.gauge-light`): lit, a tinted pill with a
/// dot in the level's colour (`Normal`: the accent); dark, a quiet one.
pub fn indicator(label: SharedString, on: bool, level: Level, lt: &Lt) -> AnyElement {
    let c = lt.colors;
    let (bg, dot, fg) = if on {
        match level {
            Level::Normal => (c.accent_tint, c.accent, c.text),
            Level::Warn => (c.warn_tint, c.warn, c.text),
            Level::Danger => (c.danger_tint, c.danger, c.text),
        }
    } else {
        (c.raised, c.faint, c.muted)
    };
    h_flex()
        .h(px(26.))
        .px(px(10.))
        .gap(px(7.))
        .items_center()
        .rounded_full()
        .bg(bg)
        .child(div().size(px(7.)).rounded_full().bg(dot))
        .child(
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(fg)
                .child(label),
        )
        .into_any_element()
}
