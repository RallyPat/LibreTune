//! A curve's plot (`lt.css` `.plot`): a framed area with grid lines at the
//! axes' ticks, the curve as a line through its points, the selected points
//! filled with the accent, and the live X as a vertical line with a dot on
//! the curve. Tick labels sit outside the frame, Y on the left, X below.
//!
//! Everything comes in as fractions of the plot (0.0 to 1.0, from the left
//! and from the bottom; `libretune_core::curve_plot` works them out), so the
//! plot scales to any size. Where the plot was last painted is written to
//! `drawn`, for the view to turn a press into a fraction.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, point, px, relative, Bounds, Div, Hsla, PathBuilder, Pixels, Point, SharedString,
};

use crate::look::Lt;
use crate::theme::text;

/// Width of the Y labels' gutter.
const GUTTER_W: f32 = 56.0;
/// Height of the X labels' row.
const LABELS_H: f32 = 22.0;

/// What the plot shows.
pub struct PlotData {
    /// The curve's points, as fractions.
    pub points: Vec<(f32, f32)>,
    /// Which points are selected.
    pub selected: Vec<bool>,
    /// Where the grid lines go, with their labels.
    pub x_ticks: Vec<(f32, SharedString)>,
    pub y_ticks: Vec<(f32, SharedString)>,
    /// The live X and the curve's value there, as fractions.
    pub live: Option<(f32, f32)>,
    /// The live marker's colour (the table cursor's setting), or the theme's.
    pub live_color: Option<Hsla>,
}

pub fn curve_plot(data: PlotData, drawn: Rc<Cell<Option<Bounds<Pixels>>>>, lt: &Lt) -> Div {
    let c = lt.colors;
    let (line, grid, frame) = (c.accent, c.border, c.border_strong);
    let (point_fill, ground) = (c.text, c.panel);
    let live = data.live_color.unwrap_or(c.live_ring);
    let label = |s: SharedString| {
        div()
            .text_size(lt.text(text::SMALL))
            .font_family(text::NUM_FONT)
            .text_color(c.muted)
            .whitespace_nowrap()
            .child(s)
    };
    let PlotData {
        points,
        selected,
        x_ticks,
        y_ticks,
        live: live_at,
        ..
    } = data;
    let y_lines: Vec<f32> = y_ticks.iter().map(|(f, _)| *f).collect();
    let x_lines: Vec<f32> = x_ticks.iter().map(|(f, _)| *f).collect();
    let paint = canvas(
        move |bounds, _, _| {
            drawn.set(Some(bounds));
        },
        move |bounds, _, window, _| {
            let at = |(fx, fy): (f32, f32)| -> Point<Pixels> {
                point(
                    bounds.origin.x + bounds.size.width * fx,
                    bounds.origin.y + bounds.size.height * (1.0 - fy),
                )
            };
            let stroke = |from: Point<Pixels>,
                          to: Point<Pixels>,
                          w: f32,
                          color: Hsla,
                          window: &mut gpui_kit::Window| {
                let mut path = PathBuilder::stroke(px(w));
                path.move_to(from);
                path.line_to(to);
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            let dot = |c: Point<Pixels>, r: f32, color: Hsla, window: &mut gpui_kit::Window| {
                let r = px(r);
                window.paint_quad(
                    gpui_kit::fill(
                        Bounds::new(point(c.x - r, c.y - r), gpui_kit::size(r * 2., r * 2.)),
                        color,
                    )
                    .corner_radii(r),
                );
            };
            for &f in &y_lines {
                stroke(at((0.0, f)), at((1.0, f)), 1.0, grid, window);
            }
            for &f in &x_lines {
                stroke(at((f, 0.0)), at((f, 1.0)), 1.0, grid, window);
            }
            if points.len() > 1 {
                let mut path = PathBuilder::stroke(px(2.0));
                path.move_to(at(points[0]));
                for &p in &points[1..] {
                    path.line_to(at(p));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            }
            if let Some((fx, fy)) = live_at {
                stroke(at((fx, 0.0)), at((fx, 1.0)), 1.5, live.opacity(0.7), window);
                dot(at((fx, fy)), 7.0, live.opacity(0.25), window);
                dot(at((fx, fy)), 3.5, live, window);
            }
            for (i, &p) in points.iter().enumerate() {
                if selected.get(i).copied().unwrap_or(false) {
                    dot(at(p), 6.0, line.opacity(0.3), window);
                    dot(at(p), 4.5, line, window);
                } else {
                    dot(at(p), 4.0, point_fill, window);
                    dot(at(p), 2.5, ground, window);
                }
            }
        },
    )
    .size_full();

    let plot = div()
        .flex_1()
        .min_w_0()
        .relative()
        .bg(ground)
        .border_1()
        .border_color(frame)
        .rounded(px(10.))
        .overflow_hidden()
        .child(paint);
    // Labels are centred on their tick: a zero-size box at the tick, the
    // label overflowing it evenly both ways.
    let y_labels = div()
        .w(px(GUTTER_W))
        .h_full()
        .relative()
        .children(y_ticks.into_iter().map(|(f, s)| {
            div()
                .absolute()
                .right(px(8.))
                .bottom(relative(f))
                .h(px(0.))
                .flex()
                .items_center()
                .child(label(s))
        }));
    let x_labels =
        div()
            .ml(px(GUTTER_W))
            .h(px(LABELS_H))
            .relative()
            .children(x_ticks.into_iter().map(|(f, s)| {
                div()
                    .absolute()
                    .top(px(4.))
                    .left(relative(f))
                    .w(px(0.))
                    .flex()
                    .justify_center()
                    .child(label(s))
            }));
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(y_labels)
                .child(plot),
        )
        .child(x_labels)
}

/// The width a [`window_grip`] takes hold in.
pub const GRIP_W: f32 = 12.0;

/// A grip on one end of an overview's window (`.grip`): an accent pill,
/// ringed in the strip's colour so it reads over the frame's edge, at
/// `share` of the strip's width. The view adds what a press does.
pub fn window_grip(
    id: impl Into<gpui_kit::ElementId>,
    group: &'static str,
    share: f32,
    lt: &Lt,
) -> gpui_kit::Stateful<Div> {
    let colors = lt.colors;
    div()
        .id(id)
        .absolute()
        .top(px(8.))
        .bottom(px(8.))
        .left(relative(share.clamp(0.0, 1.0)))
        .ml(px(-GRIP_W / 2.0))
        .w(px(GRIP_W))
        .flex()
        .items_center()
        .justify_center()
        .cursor(gpui_kit::CursorStyle::ResizeLeftRight)
        .group(group)
        .child(
            div()
                .w(px(8.))
                .h(px(26.))
                .rounded(px(4.))
                .bg(colors.accent)
                .border_1()
                .border_color(colors.chrome)
                .group_hover(group, |s| s.h(px(32.))),
        )
}

/// How a [`line_plot`]'s line looks (`.lplot`, `.lkey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineLook {
    /// The values as they are: the text colour, firm.
    Now,
    /// Values proposed: the accent, dashed.
    After,
    /// Context (rows either side): thin and faint.
    Faint,
    /// A reading as it comes in: the accent, firm.
    Live,
}

/// One line of a [`line_plot`], its points as fractions.
pub struct PlotLine {
    pub points: Vec<(f32, f32)>,
    pub look: LineLook,
}

/// What a [`line_plot`] shows.
pub struct LinePlot {
    /// Drawn in order: the faint ones first, so the others lie over them.
    pub lines: Vec<PlotLine>,
    /// A point to mark (a cell): a vertical accent line with a dot.
    pub marker: Option<(f32, f32)>,
    pub x_ticks: Vec<(f32, SharedString)>,
    pub y_ticks: Vec<(f32, SharedString)>,
}

/// Lines through a table's values (`.lplot`): no frame, grid lines at Y's
/// ticks, labels outside, Y on the left and X below. For reading a shape,
/// not editing it (the slice under a grid).
pub fn line_plot(data: LinePlot, lt: &Lt) -> Div {
    let LinePlot {
        lines,
        marker,
        x_ticks,
        y_ticks,
    } = data;
    let y_lines: Vec<f32> = y_ticks.iter().map(|(f, _)| *f).collect();
    labelled(
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .child(line_paint(lines, marker, y_lines, lt)),
        x_ticks,
        y_ticks,
        LINE_GUTTER_W,
        lt,
    )
}

/// The drawing of a [`line_plot`]: grid lines at `y_lines`, the lines,
/// the marker.
fn line_paint(
    lines: Vec<PlotLine>,
    marker: Option<(f32, f32)>,
    y_lines: Vec<f32>,
    lt: &Lt,
) -> impl IntoElement {
    let c = lt.colors;
    let (grid, now, after, faint) = (c.border, c.text, c.accent, c.faint);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(fx, fy): (f32, f32)| -> Point<Pixels> {
                point(
                    bounds.origin.x + bounds.size.width * fx,
                    bounds.origin.y + bounds.size.height * (1.0 - fy),
                )
            };
            for &f in &y_lines {
                let mut path = PathBuilder::stroke(px(1.0));
                path.move_to(at((0.0, f)));
                path.line_to(at((1.0, f)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, grid);
                }
            }
            if let Some((fx, _)) = marker {
                let mut path = PathBuilder::stroke(px(1.0));
                path.move_to(at((fx, 0.0)));
                path.line_to(at((fx, 1.0)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, after.opacity(0.5));
                }
            }
            for line in &lines {
                if line.points.len() < 2 {
                    continue;
                }
                let (width, color, dashed) = match line.look {
                    LineLook::Now => (1.75, now, false),
                    LineLook::After => (2.0, after, true),
                    LineLook::Faint => (1.0, faint.opacity(0.55), false),
                    LineLook::Live => (2.0, after, false),
                };
                let mut path = PathBuilder::stroke(px(width));
                if dashed {
                    path = path.dash_array(&[px(5.0), px(4.0)]);
                }
                path.move_to(at(line.points[0]));
                for &p in &line.points[1..] {
                    path.line_to(at(p));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            if let Some(m) = marker {
                let (c, r) = (at(m), px(3.5));
                window.paint_quad(
                    gpui_kit::fill(
                        Bounds::new(point(c.x - r, c.y - r), gpui_kit::size(r * 2., r * 2.)),
                        after,
                    )
                    .corner_radii(r),
                );
            }
        },
    )
    .size_full()
}

/// A [`line_plot`]'s Y labels' gutter: narrower than a curve's, as its
/// values are a table's (a few digits).
const LINE_GUTTER_W: f32 = 40.0;

/// A plot with its tick labels: Y's in a gutter on the left, X's in a row
/// below, each centred on its tick.
fn labelled(
    plot: Div,
    x_ticks: Vec<(f32, SharedString)>,
    y_ticks: Vec<(f32, SharedString)>,
    gutter: f32,
    lt: &Lt,
) -> Div {
    let c = lt.colors;
    let label = |s: SharedString| {
        div()
            .text_size(lt.text(text::SMALL))
            .font_family(text::NUM_FONT)
            .text_color(c.faint)
            .whitespace_nowrap()
            .child(s)
    };
    let y_labels = div()
        .w(px(gutter))
        .h_full()
        .relative()
        .children(y_ticks.into_iter().map(|(f, s)| {
            div()
                .absolute()
                .right(px(6.))
                .bottom(relative(f))
                .h(px(0.))
                .flex()
                .items_center()
                .child(label(s))
        }));
    let x_labels =
        div()
            .ml(px(gutter))
            .h(px(LABELS_H))
            .relative()
            .children(x_ticks.into_iter().map(|(f, s)| {
                div()
                    .absolute()
                    .top(px(4.))
                    .left(relative(f))
                    .w(px(0.))
                    .flex()
                    .justify_center()
                    .child(label(s))
            }));
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(y_labels)
                .child(plot),
        )
        .child(x_labels)
}

/// One line of a [`series_plot`]: its own colour, firm or dashed (a run
/// it's compared with), as fractions of the plot.
pub struct Series {
    pub points: Vec<(f32, f32)>,
    pub color: Hsla,
    pub dashed: bool,
}

/// A point of a [`series_plot`] marked with a dot in its line's colour and a
/// label above it (a peak).
pub struct SeriesMark {
    pub at: (f32, f32),
    pub color: Hsla,
    pub label: SharedString,
}

/// What a [`series_plot`] shows: lines on two value axes, the left one's
/// ticks set the grid lines.
pub struct SeriesPlot {
    pub lines: Vec<Series>,
    pub marks: Vec<SeriesMark>,
    pub x_ticks: Vec<(f32, SharedString)>,
    pub y_ticks: Vec<(f32, SharedString)>,
    /// The right-hand axis (the second quantity's), if any.
    pub y2_ticks: Vec<(f32, SharedString)>,
}

/// Lines in their own colours with a value axis either side (`.splot`):
/// power and torque against RPM. No frame, grid lines at the left axis'
/// ticks, firm lines 2.25 px and dashed ones 1.5 px at 70 %, marks as 4 px
/// dots with their labels above; tick labels faint mono.
pub fn series_plot(data: SeriesPlot, lt: &Lt) -> Div {
    let SeriesPlot {
        lines,
        marks,
        x_ticks,
        y_ticks,
        y2_ticks,
    } = data;
    let c = lt.colors;
    let grid = c.border;
    let y_lines: Vec<f32> = y_ticks.iter().map(|(f, _)| *f).collect();
    let dots: Vec<((f32, f32), Hsla)> = marks.iter().map(|m| (m.at, m.color)).collect();
    let paint = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(fx, fy): (f32, f32)| -> Point<Pixels> {
                point(
                    bounds.origin.x + bounds.size.width * fx,
                    bounds.origin.y + bounds.size.height * (1.0 - fy),
                )
            };
            for &f in &y_lines {
                let mut path = PathBuilder::stroke(px(1.0));
                path.move_to(at((0.0, f)));
                path.line_to(at((1.0, f)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, grid);
                }
            }
            for line in &lines {
                if line.points.len() < 2 {
                    continue;
                }
                let mut path = PathBuilder::stroke(px(if line.dashed { 1.5 } else { 2.25 }));
                if line.dashed {
                    path = path.dash_array(&[px(5.0), px(4.0)]);
                }
                path.move_to(at(line.points[0]));
                for &p in &line.points[1..] {
                    path.line_to(at(p));
                }
                if let Ok(path) = path.build() {
                    let color = if line.dashed {
                        line.color.opacity(0.7)
                    } else {
                        line.color
                    };
                    window.paint_path(path, color);
                }
            }
            for &(m, color) in &dots {
                let (c, r) = (at(m), px(4.0));
                window.paint_quad(
                    gpui_kit::fill(
                        Bounds::new(point(c.x - r, c.y - r), gpui_kit::size(r * 2., r * 2.)),
                        color,
                    )
                    .corner_radii(r),
                );
            }
        },
    )
    .size_full();
    let label = |s: SharedString, color: Hsla| {
        div()
            .text_size(lt.text(text::SMALL))
            .font_family(text::NUM_FONT)
            .text_color(color)
            .whitespace_nowrap()
            .child(s)
    };
    let plot = div()
        .flex_1()
        .min_w_0()
        .relative()
        .child(paint)
        .children(marks.into_iter().map(|m| {
            div()
                .absolute()
                .left(relative(m.at.0))
                .bottom(relative(m.at.1))
                .w(px(0.))
                .h(px(0.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .absolute()
                        .bottom(px(8.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(c.text)
                        .whitespace_nowrap()
                        .child(m.label),
                )
        }));
    let gutter = |ticks: Vec<(f32, SharedString)>, right: bool| {
        div()
            .w(px(SERIES_GUTTER_W))
            .h_full()
            .flex_shrink_0()
            .relative()
            .children(ticks.into_iter().map(move |(f, s)| {
                let tick = div()
                    .absolute()
                    .bottom(relative(f))
                    .h(px(0.))
                    .flex()
                    .items_center()
                    .child(label(s, c.faint));
                if right {
                    tick.left(px(6.))
                } else {
                    tick.right(px(6.))
                }
            }))
    };
    let x_labels = div()
        .mx(px(SERIES_GUTTER_W))
        .h(px(LABELS_H))
        .relative()
        .children(x_ticks.into_iter().map(|(f, s)| {
            div()
                .absolute()
                .top(px(4.))
                .left(relative(f))
                .w(px(0.))
                .flex()
                .justify_center()
                .child(label(s, c.faint))
        }));
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(gutter(y_ticks, false))
                .child(plot)
                .child(gutter(y2_ticks, true)),
        )
        .child(x_labels)
}

/// A [`series_plot`]'s gutters, either side.
const SERIES_GUTTER_W: f32 = 44.0;

/// A line plot's key (`.lkey`): a short line drawn as the plot draws it,
/// and what it is.
pub fn line_key(label: impl Into<SharedString>, look: LineLook, lt: &Lt) -> Div {
    let c = lt.colors;
    let mark = div().w(px(16.)).h(px(0.));
    let mark = match look {
        LineLook::Now => mark.border_t_2().border_color(c.text),
        LineLook::After => mark.border_t_2().border_dashed().border_color(c.accent),
        LineLook::Faint => mark.border_t_1().border_color(c.faint),
        LineLook::Live => mark.border_t_2().border_color(c.accent),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_size(lt.text(text::SMALL))
        .text_color(c.muted)
        .whitespace_nowrap()
        .child(mark)
        .child(label.into())
}

/// What a [`step_plot`] shows: lines over time, a shaded stretch of it and
/// a labelled moment.
pub struct StepPlot {
    /// Drawn in order: the faint ones first.
    pub lines: Vec<PlotLine>,
    /// A stretch of X to shade (from, to), as fractions: the step.
    pub band: Option<(f32, f32)>,
    /// A moment to mark: a vertical accent line, its label at the top.
    pub mark: Option<(f32, SharedString)>,
    pub x_ticks: Vec<(f32, SharedString)>,
    pub y_ticks: Vec<(f32, SharedString)>,
}

/// A response over time (`.stepplot`): a [`line_plot`] with the stretch
/// something was applied shaded, and the moment it showed marked.
pub fn step_plot(data: StepPlot, lt: &Lt) -> Div {
    let c = lt.colors;
    let StepPlot {
        lines,
        band,
        mark,
        x_ticks,
        y_ticks,
    } = data;
    let y_lines: Vec<f32> = y_ticks.iter().map(|(f, _)| *f).collect();
    let plain = line_paint(lines, None, y_lines, lt);
    let mut over = div().absolute().inset_0();
    if let Some((from, to)) = band {
        let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
        over = over.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(from))
                .w(relative((to - from).max(0.0)))
                .bg(c.accent.opacity(0.10)),
        );
    }
    if let Some((at, label)) = mark {
        let at = at.clamp(0.0, 1.0);
        over = over.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(at))
                .w(px(1.5))
                .bg(c.accent),
        );
        over = over.child(
            div()
                .absolute()
                .top(px(2.))
                .left(relative(at))
                .ml(px(6.))
                .text_size(lt.text(text::SMALL))
                .font_family(text::NUM_FONT)
                .text_color(c.accent)
                .whitespace_nowrap()
                .child(label),
        );
    }
    labelled(
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .child(over)
            .child(div().absolute().inset_0().child(plain)),
        x_ticks,
        y_ticks,
        LINE_GUTTER_W,
        lt,
    )
}

/// What a [`dots_plot`] shows: lines over the readings behind them.
pub struct DotsPlot {
    /// The readings, small and quiet, under the lines.
    pub dots: Vec<(f32, f32)>,
    pub lines: Vec<PlotLine>,
    /// Points of a line to pick out.
    pub marks: Vec<(f32, f32)>,
    /// The live X.
    pub live: Option<f32>,
    pub x_ticks: Vec<(f32, SharedString)>,
    pub y_ticks: Vec<(f32, SharedString)>,
}

/// Lines and the readings they come from (`.dotsplot`): a [`line_plot`]
/// with dots under it and the points that matter marked.
pub fn dots_plot(data: DotsPlot, lt: &Lt) -> Div {
    let c = lt.colors;
    let DotsPlot {
        dots,
        lines,
        marks,
        live,
        x_ticks,
        y_ticks,
    } = data;
    let y_lines: Vec<f32> = y_ticks.iter().map(|(f, _)| *f).collect();
    let spots = |spots: Vec<(f32, f32)>, r: f32, color: Hsla| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let r = px(r);
                for (fx, fy) in &spots {
                    let at = point(
                        bounds.origin.x + bounds.size.width * *fx,
                        bounds.origin.y + bounds.size.height * (1.0 - *fy),
                    );
                    window.paint_quad(
                        gpui_kit::fill(
                            Bounds::new(point(at.x - r, at.y - r), gpui_kit::size(r * 2., r * 2.)),
                            color,
                        )
                        .corner_radii(r),
                    );
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    };
    let live = live.map(|at| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(at.clamp(0.0, 1.0)))
            .w(px(1.5))
            .bg(c.live_ring.opacity(0.7))
    });
    labelled(
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .children(live)
            .child(spots(dots, 2.0, c.series[1].opacity(0.75)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(line_paint(lines, None, y_lines, lt)),
            )
            .child(spots(marks, 3.5, c.accent)),
        x_ticks,
        y_ticks,
        LINE_GUTTER_W,
        lt,
    )
}

/// A key for a [`dots_plot`]'s readings: a dot and what it is.
pub fn dot_key(label: impl Into<SharedString>, lt: &Lt) -> Div {
    let c = lt.colors;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_size(lt.text(text::SMALL))
        .text_color(c.muted)
        .whitespace_nowrap()
        .child(div().size(px(5.)).rounded(px(3.)).bg(c.series[1]))
        .child(label.into())
}

/// A key for a [`dots_plot`]'s live X.
pub fn live_key(label: impl Into<SharedString>, lt: &Lt) -> Div {
    let c = lt.colors;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_size(lt.text(text::SMALL))
        .text_color(c.muted)
        .whitespace_nowrap()
        .child(div().w(px(1.5)).h(px(12.)).bg(c.live_ring.opacity(0.7)))
        .child(label.into())
}

/// A key for a [`step_plot`]'s shaded stretch: a swatch and what it is.
pub fn band_key(label: impl Into<SharedString>, lt: &Lt) -> Div {
    let c = lt.colors;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_size(lt.text(text::SMALL))
        .text_color(c.muted)
        .whitespace_nowrap()
        .child(
            div()
                .w(px(12.))
                .h(px(10.))
                .rounded(px(2.))
                .bg(c.accent.opacity(0.22)),
        )
        .child(label.into())
}
