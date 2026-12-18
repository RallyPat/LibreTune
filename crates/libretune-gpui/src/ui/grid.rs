//! The data grid (`lt.css` `.grid`): a framed table of number cells with
//! header cells, for tables and curves. Cells take a heat colour and the
//! states the design draws on top of it: selected, live, locked, modified,
//! out of range.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, point, px, Bounds, Div, Entity, Hsla, PathBuilder, Pixels, Point, SharedString,
};

use crate::look::Lt;
use crate::theme::text;

/// Narrowest a value cell gets before the grid scrolls sideways.
pub const CELL_MIN_W: f32 = 52.0;
/// Widest a value cell grows to fill the page.
pub const CELL_MAX_W: f32 = 88.0;
/// The Y axis' label column.
pub const HEAD_W: f32 = 64.0;

/// How a value cell is drawn, beyond its text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CellLook {
    /// Heat step 0–7 (`.h0`–`.h7`); `None` for no colour.
    pub heat: Option<usize>,
    /// A change or an error on the diverging ramp, 0–7 (`.d0`–`.d7`):
    /// down (blue, richer) to up (orange, leaner). Wins over `heat`.
    pub change: Option<usize>,
    pub selected: bool,
    /// Where the engine is now (`.live`).
    pub live: bool,
    /// Kept as is by every operation (`.lock`, greyed).
    pub locked: bool,
    /// Changed and not burned yet (`.mod`, a dot top left).
    pub modified: bool,
    /// Outside the INI's range (`.bad`).
    pub bad: bool,
    /// Showing a value still being typed (`.pending`, accent text).
    pub pending: bool,
    /// Too few samples to go by (`.few`): muted text, hatched.
    pub few: bool,
}

/// The lines between cells (`--cell-line`).
fn cell_line(lt: &Lt) -> Hsla {
    let alpha = if lt.colors.dark { 0.18 } else { 0.07 };
    gpui_kit::black().opacity(alpha)
}

/// The grid's frame: rows go inside, top to bottom.
pub fn grid_frame(lt: &Lt) -> Div {
    div()
        .flex()
        .flex_col()
        .border_1()
        .border_color(lt.colors.border)
        .rounded(px(10.))
        .overflow_hidden()
}

/// One row of the grid.
pub fn grid_row(lt: &Lt) -> Div {
    div().flex().flex_row().h(px(lt.metrics.row))
}

/// A header cell (`.grid th`): an axis bin, or the corner. `edit` marks the
/// bin being edited (`th.edit`).
pub fn grid_head(label: impl Into<SharedString>, edit: bool, lt: &Lt) -> Div {
    let colors = lt.colors;
    div()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .px(px(8.))
        .bg(colors.raised)
        .border_r_1()
        .border_b_1()
        .border_color(colors.border)
        .font_family(text::NUM_FONT)
        .text_size(lt.text(text::CELL - 1.))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(if edit { colors.text } else { colors.muted })
        .when(edit, |d| d.border_1().border_color(colors.accent))
        .overflow_hidden()
        .whitespace_nowrap()
        .child(label.into())
}

/// The corner over the Y labels: the X axis' name top right, the Y
/// axis' bottom left (each cut short to fit; hover shows both).
pub fn grid_corner(x_name: &str, y_name: &str, lt: &Lt) -> Div {
    let colors = lt.colors;
    let line = |name: &str| {
        div()
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(SharedString::from(name.to_string()))
    };
    div()
        .h_full()
        .flex()
        .flex_col()
        .justify_center()
        .px(px(6.))
        .bg(colors.raised)
        .border_r_1()
        .border_b_1()
        .border_color(colors.border)
        .text_size(lt.text(text::TINY - 1.))
        .line_height(lt.text(text::TINY + 1.))
        .text_color(colors.faint)
        .child(line(x_name).text_right())
        .child(line(y_name))
}

/// A value cell being typed into (`.grid td.editing`): the cell's own
/// size and number font, on the panel colour with an accent edge.
pub fn grid_editor(input: &Entity<InputState>, lt: &Lt) -> Div {
    let colors = lt.colors;
    div()
        .h(px(lt.metrics.row))
        .px(px(6.))
        .bg(colors.panel)
        .border_1()
        .border_color(colors.accent)
        .child(
            Input::new(input)
                .appearance(false)
                .h_full()
                .px_0()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::CELL))
                .font_weight(gpui_kit::FontWeight::NORMAL)
                .text_color(colors.cell_text),
        )
}

/// A value cell (`.grid td`).
pub fn grid_cell(label: impl Into<SharedString>, look: CellLook, lt: &Lt) -> Div {
    let colors = lt.colors;
    let bg = match (look.change, look.heat) {
        (Some(step), _) => colors.div[step.min(colors.div.len() - 1)],
        (None, Some(step)) => colors.heat[step.min(colors.heat.len() - 1)],
        (None, None) => colors.panel,
    };
    div()
        .relative()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .px(px(4.))
        .bg(bg)
        .border_r_1()
        .border_b_1()
        .border_color(cell_line(lt))
        .font_family(text::NUM_FONT)
        .text_size(lt.text(text::CELL))
        .font_weight(if look.live {
            gpui_kit::FontWeight::SEMIBOLD
        } else {
            gpui_kit::FontWeight::NORMAL
        })
        .text_color(if look.pending {
            colors.accent
        } else if look.locked || look.few {
            colors.faint
        } else {
            colors.cell_text
        })
        .overflow_hidden()
        .whitespace_nowrap()
        .child(label.into())
        // States are layers over the heat colour, as the design's inset
        // shadows are.
        .when(look.locked, |d| {
            d.child(layer().bg(gpui_kit::black().opacity(0.18)))
        })
        .when(look.few, |d| d.child(layer().child(hatch())))
        .when(look.selected, |d| {
            d.child(
                layer()
                    .bg(colors.accent_tint)
                    .border_1()
                    .border_color(colors.accent),
            )
        })
        .when(look.bad, |d| {
            d.child(layer().border_1().border_color(colors.danger))
        })
        .when(look.live, |d| {
            d.child(layer().border_2().border_color(colors.live_ring))
        })
        .when(look.modified, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(3.))
                    .size(px(5.))
                    .rounded_full()
                    .bg(colors.accent),
            )
        })
}

/// Thin diagonal lines over a cell (`.few::after`), 6 px apart.
fn hatch() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |b, _, window, _| {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            let color = gpui_kit::hsla(0., 0., 0.5, 0.22);
            let mut k = -h;
            while k < w {
                // The line from (k, h) up to (k + h, 0), kept inside.
                let (t0, t1) = ((-k).max(0.), h.min(w - k));
                if t0 < t1 {
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(b.origin + point(px(k + t0), px(h - t0)));
                    path.line_to(b.origin + point(px(k + t1), px(h - t1)));
                    if let Ok(p) = path.build() {
                        window.paint_path(p, color);
                    }
                }
                k += 6.;
            }
        },
    )
    .size_full()
}

/// A layer over a whole cell.
fn layer() -> Div {
    div().absolute().top_0().left_0().right_0().bottom_0()
}

/// Where the engine has been (`.trail`): a line through the points, oldest
/// first, a dot at each and a light halo round the newest. Each point is its
/// place in pixels from the top left of the values, and how strongly it
/// shows (1 new, fading to 0). Lay it over the values, as big as they are.
pub fn grid_trail(points: Vec<((f32, f32), f64)>, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(x, y): (f32, f32)| -> Point<Pixels> {
                point(bounds.origin.x + px(x), bounds.origin.y + px(y))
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
            for pair in points.windows(2) {
                let (from, a) = pair[0];
                let (to, b) = pair[1];
                let mut path = PathBuilder::stroke(px(2.5));
                path.move_to(at(from));
                path.line_to(at(to));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color.opacity((a.min(b) * 0.6) as f32));
                }
            }
            for &(p, strength) in &points {
                dot(at(p), 3.0, color.opacity((strength * 0.75) as f32), window);
            }
            if let Some(&(head, _)) = points.last() {
                // Light enough to read the live cell's value through.
                dot(at(head), 8.0, color.opacity(0.18), window);
                dot(at(head), 3.5, color.opacity(0.85), window);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
