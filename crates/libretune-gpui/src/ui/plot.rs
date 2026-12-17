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
