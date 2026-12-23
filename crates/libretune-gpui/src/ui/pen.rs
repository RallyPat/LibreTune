//! A small canvas-style pen over GPUI's painting: boxes, gradients, arcs,
//! bands and aligned text in a box's own coordinates (0,0 at its top
//! left). The dashboard's gauge graphics are drawn with it.
//!
//! Angles are in radians, 0 pointing right and growing clockwise (y points
//! down), as in a 2D canvas.

use std::f32::consts::TAU;

use gpui_kit::{
    linear_color_stop, linear_gradient, point, px, Background, Bounds, Hsla, PathBuilder, Pixels,
    Point, Rgba, SharedString, TextAlign, TextRun, Window,
};

use crate::theme::text;

/// The colour with `a` as its alpha.
pub fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// A fill: a colour, or a two-stop gradient along an angle (degrees, 0 =
/// towards the top, 180 = towards the bottom, 90 = towards the right).
#[derive(Clone, Copy)]
pub enum Fill {
    Solid(Rgba),
    Gradient(f32, Rgba, Rgba),
}

impl Fill {
    /// Top to bottom.
    pub fn down(top: Rgba, bottom: Rgba) -> Self {
        Fill::Gradient(180., top, bottom)
    }

    fn background(self) -> Background {
        match self {
            Fill::Solid(c) => c.into(),
            Fill::Gradient(angle, a, b) => {
                linear_gradient(angle, linear_color_stop(a, 0.), linear_color_stop(b, 1.))
            }
        }
    }
}

impl From<Rgba> for Fill {
    fn from(c: Rgba) -> Self {
        Fill::Solid(c)
    }
}

/// Where text sits across its point (all three, for any graphic).
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Where text sits down from its point.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub enum Base {
    Top,
    Middle,
    Bottom,
}

/// How a text is set: bold, in the number font, italic.
#[derive(Clone, Copy, Default)]
pub struct Font {
    pub bold: bool,
    pub mono: bool,
    pub italic: bool,
}

impl Font {
    pub const PLAIN: Font = Font {
        bold: false,
        mono: false,
        italic: false,
    };
    /// Numbers: bold, fixed width.
    pub const NUM: Font = Font {
        bold: true,
        mono: true,
        italic: false,
    };
}

pub struct Pen<'a> {
    pub window: &'a mut Window,
    pub cx: &'a mut gpui_kit::App,
    origin: Point<Pixels>,
}

/// Points along an arc from `a0` to `a1`, clockwise unless `ccw` (a
/// canvas's `arc`): clockwise, an end before the start goes round once.
pub fn arc_points(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, ccw: bool) -> Vec<(f32, f32)> {
    let d = a1 - a0;
    let sweep = match ccw {
        false if d >= TAU => TAU,
        false => d.rem_euclid(TAU),
        true if -d >= TAU => -TAU,
        true => -(-d).rem_euclid(TAU),
    };
    // About one point every 3 degrees, and more on big arcs.
    let steps = ((sweep.abs() / 0.05).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let a = a0 + sweep * i as f32 / steps as f32;
            (cx + a.cos() * r, cy + a.sin() * r)
        })
        .collect()
}

/// A point at `angle`, `r` from the centre.
pub fn polar(cx: f32, cy: f32, r: f32, angle: f32) -> (f32, f32) {
    (cx + angle.cos() * r, cy + angle.sin() * r)
}

impl<'a> Pen<'a> {
    pub fn new(bounds: Bounds<Pixels>, window: &'a mut Window, cx: &'a mut gpui_kit::App) -> Self {
        Self {
            window,
            cx,
            origin: bounds.origin,
        }
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.origin.x + px(x), self.origin.y + px(y))
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(self.at(x, y), gpui_kit::size(px(w.max(0.)), px(h.max(0.))))
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: impl Into<Fill>) {
        self.round_rect(x, y, w, h, 0., fill);
    }

    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: impl Into<Fill>) {
        if w <= 0. || h <= 0. {
            return;
        }
        let r = r.min(w / 2.).min(h / 2.).max(0.);
        let quad =
            gpui_kit::fill(self.rect(x, y, w, h), fill.into().background()).corner_radii(px(r));
        self.window.paint_quad(quad);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, fill: impl Into<Fill>) {
        if r > 0. {
            self.round_rect(cx - r, cy - r, r * 2., r * 2., r, fill);
        }
    }

    /// A filled shape through the points.
    pub fn polygon(&mut self, points: &[(f32, f32)], fill: impl Into<Fill>) {
        if points.len() < 3 {
            return;
        }
        let mut path = PathBuilder::fill();
        path.move_to(self.at(points[0].0, points[0].1));
        for p in &points[1..] {
            path.line_to(self.at(p.0, p.1));
        }
        path.close();
        if let Ok(path) = path.build() {
            self.window.paint_path(path, fill.into().background());
        }
    }

    /// A line through the points.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, fill: impl Into<Fill>) {
        if points.len() < 2 || width <= 0. {
            return;
        }
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(self.at(points[0].0, points[0].1));
        for p in &points[1..] {
            path.line_to(self.at(p.0, p.1));
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, fill.into().background());
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: impl Into<Fill>) {
        self.polyline(&[(x0, y0), (x1, y1)], width, c);
    }

    /// A stroked arc with square ends.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        a0: f32,
        a1: f32,
        ccw: bool,
        width: f32,
        c: impl Into<Fill>,
    ) {
        // A band between two radii, so the ends are square (a stroke's ends
        // are not).
        self.band(cx, cy, r - width / 2., r + width / 2., a0, a1, ccw, c);
    }

    /// A stroked arc with round ends.
    #[allow(clippy::too_many_arguments)]
    pub fn round_arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        a0: f32,
        a1: f32,
        ccw: bool,
        width: f32,
        c: Rgba,
    ) {
        self.arc(cx, cy, r, a0, a1, ccw, width, c);
        let ends = arc_points(cx, cy, r, a0, a1, ccw);
        if let (Some(a), Some(b)) = (ends.first(), ends.last()) {
            self.circle(a.0, a.1, width / 2., c);
            self.circle(b.0, b.1, width / 2., c);
        }
    }

    /// The ring between `inner` and `outer`, from `a0` to `a1`.
    #[allow(clippy::too_many_arguments)]
    pub fn band(
        &mut self,
        cx: f32,
        cy: f32,
        inner: f32,
        outer: f32,
        a0: f32,
        a1: f32,
        ccw: bool,
        fill: impl Into<Fill>,
    ) {
        let mut pts = arc_points(cx, cy, outer.max(0.), a0, a1, ccw);
        let mut inner_pts = arc_points(cx, cy, inner.max(0.), a0, a1, ccw);
        inner_pts.reverse();
        pts.extend(inner_pts);
        // One shape, so a gradient spans it whole (pieces showed seams).
        self.polygon(&pts, fill);
    }

    fn font(&self, f: Font) -> gpui_kit::Font {
        let mut font = gpui_kit::font(if f.mono {
            text::NUM_FONT
        } else {
            text::UI_FONT
        });
        if f.bold {
            font = font.bold();
        }
        if f.italic {
            font = font.italic();
        }
        font
    }

    fn shape(&mut self, s: &str, size: f32, c: Rgba, f: Font) -> gpui_kit::ShapedLine {
        let runs = [TextRun {
            len: s.len(),
            font: self.font(f),
            color: Hsla::from(c),
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        self.window.text_system().shape_line(
            SharedString::from(s.to_string()),
            px(size.max(1.)),
            &runs,
            None,
        )
    }

    /// Text at (x, y), placed by `align` and `base`; returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        c: Rgba,
        align: Align,
        base: Base,
        f: Font,
    ) -> f32 {
        if s.is_empty() {
            return 0.;
        }
        let line = self.shape(s, size, c, f);
        let w = f32::from(line.width);
        let h = f32::from(line.ascent + line.descent);
        let left = match align {
            Align::Left => x,
            Align::Center => x - w / 2.,
            Align::Right => x - w,
        };
        let top = match base {
            Base::Top => y,
            Base::Middle => y - h / 2.,
            Base::Bottom => y - h,
        };
        let origin = self.at(left, top);
        let _ = line.paint(origin, px(h), TextAlign::Left, None, self.window, self.cx);
        w
    }
}

#[cfg(test)]
mod tests {
    use super::arc_points;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn arcs_run_like_a_canvas() {
        // Clockwise from right to down: a quarter.
        let p = arc_points(0., 0., 1., 0., FRAC_PI_2, false);
        assert!(close(p[0], (1., 0.)) && close(*p.last().unwrap(), (0., 1.)));
        assert!(p[1].1 > 0.);
        // Counter-clockwise the same ends go the long way, through the top.
        let p = arc_points(0., 0., 1., 0., FRAC_PI_2, true);
        assert!(close(*p.last().unwrap(), (0., 1.)));
        assert!(p.iter().any(|q| q.1 < -0.9));
        // Clockwise with the end before the start goes round.
        let p = arc_points(0., 0., 1., PI, 0., false);
        assert!(p.iter().any(|q| q.1 < -0.9));
    }
}
