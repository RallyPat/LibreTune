//! A table drawn as a surface (`.surface`): the shapes
//! `libretune_core::table_surface` worked out, painted farthest first in
//! the heat colours, made stronger than the grid's (which sit under text)
//! and shaded by how each faces the light.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, point, px, Bounds, Hsla, PathBuilder, Pixels, Point, SharedString, TextRun, Window,
};
use libretune_core::table_surface::{Flat, Surface};

use crate::look::Lt;
use crate::theme::{text, Colors};

/// What the surface shows besides its shape.
#[derive(Clone)]
pub struct SurfaceLook {
    /// The value range the colours run over.
    pub lo: f64,
    pub hi: f64,
    /// The selected values, as points.
    pub selected: Vec<Flat>,
}

/// How much of the view's shorter side a zoom-1 table spans.
const FILL: f32 = 0.92;

/// The surface. It repaints whole, so it is meant for a cached view; the
/// live point goes over it in [`surface_live`].
pub fn table_surface(surface: Rc<Surface>, look: SurfaceLook, lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint(&surface, &look, colors, bounds, window),
    )
    .size_full()
}

/// The value being edited, marked on the surface.
pub struct Picked {
    /// On the surface, and on the floor under it.
    pub top: Flat,
    pub floor: Flat,
    /// Its value as shown.
    pub label: SharedString,
}

/// What goes over a [`table_surface`] of the same size, redrawn without
/// it: the value being edited (`picked`), and where the engine is
/// (`live`, on the surface and the floor under it).
pub fn surface_marks(
    picked: Option<Picked>,
    live: Option<(Flat, Flat)>,
    lt: &Lt,
) -> impl IntoElement {
    let colors = lt.colors;
    let label_size = lt.text(text::SMALL);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let at = place(bounds);
            let line = |from: Flat, to: Flat, color: Hsla, window: &mut Window| {
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(from));
                path.line_to(at(to));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            let square =
                |c: Point<Pixels>, r: Pixels, round: bool, color: Hsla, window: &mut Window| {
                    let quad = gpui_kit::fill(
                        Bounds::new(point(c.x - r, c.y - r), gpui_kit::size(r * 2., r * 2.)),
                        color,
                    );
                    window.paint_quad(if round { quad.corner_radii(r) } else { quad });
                };
            if let Some((top, floor)) = live {
                line(floor, top, colors.live_ring, window);
                let c = at(top);
                square(c, px(6.), true, colors.live_ring, window);
                square(c, px(3.5), true, colors.danger, window);
            }
            if let Some(picked) = &picked {
                line(picked.floor, picked.top, colors.accent, window);
                let c = at(picked.top);
                square(c, px(6.), false, colors.bg, window);
                square(c, px(4.5), false, colors.accent, window);
                // The value in a tag above and to the right.
                let runs = [TextRun {
                    len: picked.label.len(),
                    font: gpui_kit::font(text::NUM_FONT),
                    color: colors.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }];
                let shaped =
                    window
                        .text_system()
                        .shape_line(picked.label.clone(), label_size, &runs, None);
                let pad = px(5.);
                let h = label_size * 1.5;
                let origin = point(c.x + px(10.), c.y - px(12.) - h);
                let tag = Bounds::new(origin, gpui_kit::size(shaped.width + pad * 2., h));
                window.paint_quad(
                    gpui_kit::fill(tag, colors.overlay)
                        .corner_radii(px(4.))
                        .border_widths(px(1.))
                        .border_color(colors.accent),
                );
                let _ = shaped.paint(
                    point(origin.x + pad, origin.y),
                    h,
                    gpui_kit::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        },
    )
    .size_full()
}

/// The table's numbers at the value being edited, top left over a surface
/// (`.surface-info`): name, value.
pub fn surface_info(lines: Vec<(SharedString, SharedString)>, lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    div()
        .absolute()
        .top(px(12.))
        .left(px(14.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_size(lt.text(text::SMALL))
        .children(lines.into_iter().map(move |(name, value)| {
            div()
                .flex()
                .gap(px(8.))
                .child(div().w(px(84.)).text_color(colors.muted).child(name))
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.text)
                        .child(value),
                )
        }))
}

/// View units onto `bounds`: centred, a zoom-1 table spanning [`FILL`] of
/// the shorter side.
fn place(bounds: Bounds<Pixels>) -> impl Fn(Flat) -> Point<Pixels> {
    let centre = bounds.center();
    let half = f32::from(bounds.size.width.min(bounds.size.height)) / 2.0 * FILL;
    move |(x, y): Flat| {
        point(
            centre.x + px(x as f32 * half),
            centre.y + px(y as f32 * half),
        )
    }
}

fn paint(
    surface: &Surface,
    look: &SurfaceLook,
    colors: Colors,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let at = place(bounds);
    let line = |from: Flat, to: Flat, width: f32, color: Hsla, window: &mut Window| {
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(at(from));
        path.line_to(at(to));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    let shape = |corners: &[Flat], mut path: PathBuilder| {
        let (first, rest) = corners.split_first()?;
        path.move_to(at(*first));
        for corner in rest {
            path.line_to(at(*corner));
        }
        path.close();
        path.build().ok()
    };

    // The box behind: the floor and its far upright edges.
    let frame = colors.border_strong;
    if let Some(path) = shape(&surface.floor, PathBuilder::stroke(px(1.))) {
        window.paint_path(path, frame);
    }
    for &(floor, top) in &surface.back_edges {
        line(floor, top, 1.0, frame, window);
    }

    // The surface, farthest first. Each shape is filled a little inside
    // its corners: the seams between them read as the cells' lines, and
    // a nearer shape still covers a farther one (lines drawn on top
    // would show through a hill). One path per shape.
    for quad in &surface.quads {
        let fill = surface_colour(&colors.heat, look.lo, look.hi, quad.value, quad.light);
        if let Some(path) = inset(&quad.corners, &at, SEAM) {
            window.paint_path(path, fill);
        }
    }

    // The selected values.
    for &p in &look.selected {
        let c = at(p);
        let r = px(3.5);
        window.paint_quad(gpui_kit::fill(
            Bounds::new(point(c.x - r, c.y - r), gpui_kit::size(r * 2., r * 2.)),
            colors.accent,
        ));
    }
}

/// How far each shape is drawn inside its corners, in pixels.
const SEAM: f32 = 0.7;

/// A shape filled `by` pixels inside its corners (towards its middle).
fn inset(
    corners: &[Flat; 4],
    at: &impl Fn(Flat) -> Point<Pixels>,
    by: f32,
) -> Option<gpui_kit::Path> {
    let points = corners.map(at);
    let n = points.len() as f32;
    let mid = point(
        points.iter().map(|p| f32::from(p.x)).sum::<f32>() / n,
        points.iter().map(|p| f32::from(p.y)).sum::<f32>() / n,
    );
    let mut path = PathBuilder::fill();
    for (i, p) in points.iter().enumerate() {
        let (dx, dy) = (mid.x - f32::from(p.x), mid.y - f32::from(p.y));
        let len = (dx * dx + dy * dy).sqrt();
        let k = if len > by * 2.0 { by / len } else { 0.0 };
        let q = point(p.x + px(dx * k), p.y + px(dy * k));
        if i == 0 {
            path.move_to(q);
        } else {
            path.line_to(q);
        }
    }
    path.close();
    path.build().ok()
}

/// The heat ramp's hue at `value`, at a strength a surface needs, darker
/// the more a shape turns from the light.
fn surface_colour(heat: &[Hsla], lo: f64, hi: f64, value: f64, light: f64) -> Hsla {
    let t = if hi > lo {
        ((value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
    } else {
        0.5
    };
    let steps = heat.len().max(1) - 1;
    let at = t * steps as f32;
    let i = (at.floor() as usize).min(steps);
    let j = (i + 1).min(steps);
    let f = at - i as f32;
    let (a, b) = (heat[i], heat[j]);
    Hsla {
        h: a.h + (b.h - a.h) * f,
        s: 0.62,
        l: 0.24 + 0.34 * light as f32,
        a: 1.0,
    }
}
