//! A table as a surface: its values are heights over the X × Y bins,
//! turned and tilted, then flattened onto the screen. No 3D engine: the
//! cells are four-cornered shapes, drawn farthest first so nearer ones
//! cover them (the painter's way), each shaded by how it faces the light.
//!
//! Also where the engine is in a table: the live position, as fractional
//! columns and rows, from the values of the table's axis channels.

use std::f64::consts::FRAC_PI_2;

/// Where a table is seen from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Turn around the upright axis, in radians. 0 looks along the rows,
    /// the first column on the left.
    pub yaw: f64,
    /// How far down it looks, in radians: 0 is level, π/2 straight down.
    pub pitch: f64,
    /// 1 fits the table in the view.
    pub zoom: f64,
}

impl Default for Camera {
    /// From the front left and above, as tuning tools usually show a map.
    fn default() -> Self {
        Self {
            yaw: -0.3,
            pitch: 0.6,
            zoom: 1.0,
        }
    }
}

/// Lowest and highest tilt: never edge-on, never past straight down.
const PITCH_MIN: f64 = 0.08;
const PITCH_MAX: f64 = FRAC_PI_2 - 0.02;
const ZOOM_MIN: f64 = 0.4;
const ZOOM_MAX: f64 = 4.0;
/// Radians per unit dragged (the view's size is 1).
const TURN_PER_UNIT: f64 = 3.0;

impl Camera {
    /// Dragged by `(dx, dy)`, as a share of the view's size: across turns
    /// it, down tilts it to look more from above.
    pub fn turned(self, dx: f64, dy: f64) -> Self {
        Self {
            yaw: self.yaw + dx * TURN_PER_UNIT,
            pitch: (self.pitch + dy * TURN_PER_UNIT).clamp(PITCH_MIN, PITCH_MAX),
            ..self
        }
    }

    /// Zoomed by `factor` (above 1 nearer).
    pub fn zoomed(self, factor: f64) -> Self {
        Self {
            zoom: (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX),
            ..self
        }
    }
}

/// A point on the screen in view units: 0 is the view's centre, and a
/// table at zoom 1 fits within -1..1 both ways; y grows downwards.
pub type Flat = (f64, f64);

/// One shape of the surface: the four values `cells` (column, row) at its
/// corners, as they land on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Quad {
    pub corners: [Flat; 4],
    pub cells: [(usize, usize); 4],
    /// The mean of its corners' values, for its colour.
    pub value: f64,
    /// How much it faces the light, 0 (away) to 1 (straight at it).
    pub light: f64,
    /// Distance from the viewer, larger is farther.
    depth: f64,
}

/// The surface of a table, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Farthest first.
    pub quads: Vec<Quad>,
    /// The floor's corners, as a closed outline.
    pub floor: [Flat; 4],
    /// Upright edges of the box behind the surface, floor to top.
    pub back_edges: Vec<(Flat, Flat)>,
    /// Every value as a point on the screen, `points[row][col]`.
    pub points: Vec<Vec<Flat>>,
    projector: Projector,
    /// Where each column and row sits across -1..1.
    xs: Vec<f64>,
    ys: Vec<f64>,
}

/// How tall the highest value stands over the floor, as a share of the
/// table's width.
const HEIGHT: f64 = 0.85;
/// A table fills this much of the view at zoom 1, turned any way.
const FIT: f64 = 1.0 / 1.55;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Projector {
    camera: Camera,
    lo: f64,
    hi: f64,
}

impl Projector {
    /// A point of the table's own space, `x` and `y` across -1..1 and
    /// `h` 0..1 floor to top, onto the screen; also its depth.
    fn project(&self, x: f64, y: f64, h: f64) -> (Flat, f64) {
        let (sin_yaw, cos_yaw) = self.camera.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.camera.pitch.sin_cos();
        // Rows run away from the viewer: Y is depth before turning.
        let across = x * cos_yaw - y * sin_yaw;
        let away = x * sin_yaw + y * cos_yaw;
        let up = (h - 0.5) * HEIGHT;
        let screen_up = up * cos_pitch + away * sin_pitch;
        let depth = away * cos_pitch - up * sin_pitch;
        let scale = FIT * self.camera.zoom;
        ((across * scale, -screen_up * scale), depth)
    }

    fn height(&self, value: f64) -> f64 {
        if self.hi > self.lo {
            ((value - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0)
        } else {
            0.5
        }
    }
}

/// Where each bin sits across -1..1: by its value when the bins rise, so
/// uneven bins look uneven, otherwise evenly.
fn spread(bins: &[f64], count: usize) -> Vec<f64> {
    let even = |i: usize| {
        if count > 1 {
            i as f64 / (count - 1) as f64 * 2.0 - 1.0
        } else {
            0.0
        }
    };
    let rising = bins.len() == count && count > 1 && bins.windows(2).all(|w| w[1] > w[0]);
    if !rising {
        return (0..count).map(even).collect();
    }
    let (first, last) = (bins[0], bins[count - 1]);
    bins.iter()
        .map(|b| (b - first) / (last - first) * 2.0 - 1.0)
        .collect()
}

/// Whether a surface's first row is the one nearest the viewer from the
/// default side: it is, unless the bins fall.
pub fn first_row_near(y_bins: &[f64]) -> bool {
    match (y_bins.first(), y_bins.last()) {
        (Some(first), Some(last)) => first <= last,
        _ => true,
    }
}

/// The surface of `z` (`z[row][col]`) over `x_bins` (columns) and
/// `y_bins` (rows), seen from `camera`.
///
/// From the default side the lowest Y bin is nearest the viewer, whichever
/// way up the grid is: seen from the high end, the hill hides what is
/// behind it.
pub fn surface(x_bins: &[f64], y_bins: &[f64], z: &[Vec<f64>], camera: Camera) -> Surface {
    let rows = z.len();
    let cols = z.first().map_or(0, Vec::len);
    let (lo, hi) = crate::table_grid::value_range(z);
    let projector = Projector { camera, lo, hi };
    let xs = spread(x_bins, cols);
    let mut ys = spread(y_bins, rows);
    if !first_row_near(y_bins) {
        for y in &mut ys {
            *y = -*y;
        }
    }

    let mut world = vec![vec![(0.0, 0.0, 0.0); cols]; rows];
    let mut points = vec![vec![(0.0, 0.0); cols]; rows];
    let mut depths = vec![vec![0.0; cols]; rows];
    for row in 0..rows {
        for col in 0..cols {
            let h = projector.height(z[row][col]);
            world[row][col] = (xs[col], ys[row], h);
            let (flat, depth) = projector.project(xs[col], ys[row], h);
            points[row][col] = flat;
            depths[row][col] = depth;
        }
    }
    let light = light_direction(camera);
    let mut quads = Vec::with_capacity(rows.saturating_sub(1) * cols.saturating_sub(1));
    for row in 0..rows.saturating_sub(1) {
        for col in 0..cols.saturating_sub(1) {
            let cells = [
                (col, row),
                (col + 1, row),
                (col + 1, row + 1),
                (col, row + 1),
            ];
            let corners = cells.map(|(c, r)| points[r][c]);
            let depth = cells.iter().map(|&(c, r)| depths[r][c]).sum::<f64>() / 4.0;
            let value = cells.iter().map(|&(c, r)| z[r][c]).sum::<f64>() / 4.0;
            let [a, b, c, d] = cells.map(|(c, r)| world[r][c]);
            quads.push(Quad {
                corners,
                cells,
                value,
                light: facing(a, b, c, d, light),
                depth,
            });
        }
    }
    quads.sort_by(|a, b| b.depth.total_cmp(&a.depth));

    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let floor = corners.map(|(x, y)| projector.project(x, y, 0.0).0);
    // The two corners farthest away and the one between them: the box's
    // upright edges the surface stands in front of.
    let mut by_depth: Vec<(f64, f64, f64)> = corners
        .iter()
        .map(|&(x, y)| (x, y, projector.project(x, y, 0.0).1))
        .collect();
    by_depth.sort_by(|a, b| b.2.total_cmp(&a.2));
    let back_edges = by_depth
        .iter()
        .take(3)
        .map(|&(x, y, _)| {
            (
                projector.project(x, y, 0.0).0,
                projector.project(x, y, 1.0).0,
            )
        })
        .collect();
    Surface {
        quads,
        floor,
        back_edges,
        points,
        projector,
        xs,
        ys,
    }
}

impl Surface {
    /// Where a value at the fractional cell `(col, row)` lands: on the
    /// surface, and on the floor under it.
    pub fn point(&self, col: f64, row: f64, value: f64) -> (Flat, Flat) {
        // Evenly between the bins it falls in, as the shapes join their
        // corners.
        let x = lerp_along(&self.xs, col).unwrap_or(0.0);
        let y = lerp_along(&self.ys, row).unwrap_or(0.0);
        let h = self.projector.height(value);
        (
            self.projector.project(x, y, h).0,
            self.projector.project(x, y, 0.0).0,
        )
    }
}

/// `spread` at a fractional index, between its neighbours.
fn lerp_along(spread: &[f64], i: f64) -> Option<f64> {
    if spread.is_empty() {
        return None;
    }
    let last = spread.len() - 1;
    let i = i.clamp(0.0, last as f64);
    let lo = i.floor() as usize;
    let hi = (lo + 1).min(last);
    let t = i - lo as f64;
    Some(spread[lo] + (spread[hi] - spread[lo]) * t)
}

/// The light comes from over the viewer's left shoulder, turning with
/// the camera, so the shading reads the same from any side.
fn light_direction(camera: Camera) -> (f64, f64, f64) {
    let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
    // In front of the viewer, left and up, in the table's space.
    let (left, towards, up) = (-0.45, -0.6, 0.9);
    let x = left * cos_yaw + towards * sin_yaw;
    let y = -left * sin_yaw + towards * cos_yaw;
    normalise((x, y, up))
}

fn normalise((x, y, z): (f64, f64, f64)) -> (f64, f64, f64) {
    let len = (x * x + y * y + z * z).sqrt();
    if len == 0.0 {
        (0.0, 0.0, 1.0)
    } else {
        (x / len, y / len, z / len)
    }
}

type World = (f64, f64, f64);

/// How much the shape `a b c d` faces `light`, 0 to 1. Its normal is from
/// the diagonals, so a bent shape gets their mean.
fn facing(a: World, b: World, c: World, d: World, light: World) -> f64 {
    let scaled = |p: World| (p.0, p.1, (p.2 - 0.5) * HEIGHT);
    let (a, b, c, d) = (scaled(a), scaled(b), scaled(c), scaled(d));
    let u = (c.0 - a.0, c.1 - a.1, c.2 - a.2);
    let v = (d.0 - b.0, d.1 - b.1, d.2 - b.2);
    let n = normalise((
        u.1 * v.2 - u.2 * v.1,
        u.2 * v.0 - u.0 * v.2,
        u.0 * v.1 - u.1 * v.0,
    ));
    // Facing up, whichever way round the corners go.
    let n = if n.2 < 0.0 { (-n.0, -n.1, -n.2) } else { n };
    (n.0 * light.0 + n.1 * light.1 + n.2 * light.2).clamp(0.0, 1.0)
}

/// Where `value` falls along `bins`, as a fractional index: 1.5 is half
/// way between the second and third bin. Clamped to the ends; bins may
/// fall as well as rise.
pub fn bin_position(bins: &[f64], value: f64) -> Option<f64> {
    if bins.is_empty() || !value.is_finite() {
        return None;
    }
    if bins.len() == 1 {
        return Some(0.0);
    }
    let rising = bins[bins.len() - 1] >= bins[0];
    let before = |a: f64, b: f64| if rising { a <= b } else { a >= b };
    if before(value, bins[0]) {
        return Some(0.0);
    }
    for (i, pair) in bins.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if before(value, b) {
            let t = if b == a { 0.0 } else { (value - a) / (b - a) };
            return Some(i as f64 + t.clamp(0.0, 1.0));
        }
    }
    Some((bins.len() - 1) as f64)
}

/// The value of `z` at a fractional cell, between its four neighbours.
pub fn value_at(z: &[Vec<f64>], col: f64, row: f64) -> Option<f64> {
    let rows = z.len();
    let cols = z.first()?.len();
    if rows == 0 || cols == 0 {
        return None;
    }
    let split = |i: f64, n: usize| {
        let i = i.clamp(0.0, (n - 1) as f64);
        let lo = i.floor() as usize;
        (lo, (lo + 1).min(n - 1), i - lo as f64)
    };
    let (c0, c1, tc) = split(col, cols);
    let (r0, r1, tr) = split(row, rows);
    let near = z[r0][c0] + (z[r0][c1] - z[r0][c0]) * tc;
    let far = z[r1][c0] + (z[r1][c1] - z[r1][c0]) * tc;
    Some(near + (far - near) * tr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(cols: usize, rows: usize) -> Vec<Vec<f64>> {
        (0..rows)
            .map(|r| (0..cols).map(|c| (r * 10 + c) as f64).collect())
            .collect()
    }

    #[test]
    fn the_live_position_falls_between_bins() {
        let rpm = [500.0, 1000.0, 2000.0, 4000.0];
        assert_eq!(bin_position(&rpm, 750.0), Some(0.5));
        assert_eq!(bin_position(&rpm, 3000.0), Some(2.5));
        assert_eq!(bin_position(&rpm, 100.0), Some(0.0), "clamped low");
        assert_eq!(bin_position(&rpm, 9000.0), Some(3.0), "clamped high");
        assert_eq!(
            bin_position(&[40.0, 30.0, 20.0], 25.0),
            Some(1.5),
            "falling"
        );
        assert_eq!(bin_position(&[], 1.0), None);
        assert_eq!(bin_position(&rpm, f64::NAN), None);
    }

    #[test]
    fn values_between_cells_are_blended() {
        let z = vec![vec![0.0, 10.0], vec![20.0, 30.0]];
        assert_eq!(value_at(&z, 0.5, 0.0), Some(5.0));
        assert_eq!(value_at(&z, 0.5, 0.5), Some(15.0));
        assert_eq!(value_at(&z, 9.0, 9.0), Some(30.0), "clamped");
    }

    #[test]
    fn a_surface_has_a_shape_per_four_values_farthest_first() {
        let z = ramp(4, 3);
        let s = surface(
            &[1.0, 2.0, 3.0, 4.0],
            &[1.0, 2.0, 3.0],
            &z,
            Camera::default(),
        );
        assert_eq!(s.quads.len(), 3 * 2);
        assert!(s.quads.windows(2).all(|w| w[0].depth >= w[1].depth));
        assert_eq!(s.back_edges.len(), 3);
        // At the default view the far row (the last) is drawn before the
        // near one.
        let first_far = s.quads.iter().position(|q| q.cells[0].1 == 1).unwrap();
        let last_near = s.quads.iter().rposition(|q| q.cells[0].1 == 0).unwrap();
        assert!(first_far < last_near);
    }

    #[test]
    fn the_whole_table_fits_the_view_from_any_side() {
        let z = ramp(8, 8);
        let bins: Vec<f64> = (0..8).map(|i| i as f64).collect();
        for step in 0..16 {
            let camera = Camera::default().turned(step as f64 * 0.13, step as f64 * 0.05);
            let s = surface(&bins, &bins, &z, camera);
            for &(x, y) in s.points.iter().flatten().chain(&s.floor) {
                assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "{step}: {x}, {y}");
            }
        }
    }

    #[test]
    fn higher_values_stand_higher_on_the_screen() {
        let z = vec![vec![0.0, 100.0], vec![0.0, 100.0]];
        let camera = Camera {
            yaw: 0.0,
            ..Camera::default()
        };
        let s = surface(&[0.0, 1.0], &[0.0, 1.0], &z, camera);
        // Screen y grows downwards.
        assert!(s.points[0][1].1 < s.points[0][0].1);
        let (top, floor) = s.point(1.0, 0.0, 100.0);
        assert!(top.1 < floor.1, "the drop line runs down to the floor");
        assert!((top.0 - s.points[0][1].0).abs() < 1e-9);
    }

    #[test]
    fn a_flat_table_faces_up_and_tilting_stays_in_range() {
        let z = vec![vec![5.0; 3]; 3];
        let s = surface(&[0.0, 1.0, 2.0], &[0.0, 1.0, 2.0], &z, Camera::default());
        let light = s.quads[0].light;
        assert!(s.quads.iter().all(|q| (q.light - light).abs() < 1e-9));
        assert!(light > 0.5);
        let steep = Camera::default().turned(0.0, 10.0);
        assert!((steep.pitch - PITCH_MAX).abs() < 1e-9);
        assert_eq!(Camera::default().zoomed(100.0).zoom, ZOOM_MAX);
    }

    #[test]
    fn uneven_bins_space_the_surface_unevenly() {
        assert_eq!(spread(&[0.0, 1.0, 4.0], 3), vec![-1.0, -0.5, 1.0]);
        assert_eq!(
            spread(&[3.0, 2.0, 1.0], 3),
            vec![-1.0, 0.0, 1.0],
            "not rising: even"
        );
        assert_eq!(spread(&[], 2), vec![-1.0, 1.0]);
    }

    /// Seen from the default side, the first column is on the left and the
    /// lowest Y bin nearest the viewer, whichever row it is in.
    #[test]
    fn the_default_view_is_from_the_low_end() {
        let z = vec![vec![0.0; 3]; 3];
        let bins = [0.0, 1.0, 2.0];
        let depth = |s: &Surface, row: usize| {
            s.quads
                .iter()
                .find(|q| q.cells[0] == (0, row))
                .map(|q| q.depth)
                .unwrap()
        };
        let x_of = |s: &Surface, col: usize| s.points[1][col].0;
        let falling = [2.0, 1.0, 0.0];
        for (y_bins, near) in [(bins, true), (falling, false)] {
            assert_eq!(first_row_near(&y_bins), near);
            let s = surface(&bins, &y_bins, &z, Camera::default());
            assert!(x_of(&s, 0) < x_of(&s, 2), "first column on the left");
            let first_nearer = depth(&s, 0) < depth(&s, 1);
            assert_eq!(first_nearer, near, "first row near: {near}");
            // And a value placed on a cell lands on that cell.
            let (top, _) = s.point(0.0, 0.0, 0.0);
            assert_eq!(top, s.points[0][0]);
        }
    }
}
