//! A table's slice through one cell: its row across X and its column
//! across Y, each as a line, with the rows (or columns) either side faint
//! and a second line where it differs: the values proposed (AutoTune) or
//! the values before (the table when opened). The parts a UI needs to draw
//! them as two plots side by side.
//!
//! Positions are fractions of the plot, 0.0 to 1.0, from the left and from
//! the bottom (as `curve_plot` has them). X follows the bins' values, so
//! uneven bins stay uneven; Y is shared by both plots, so a slope reads the
//! same in each.

use crate::curve_plot::{axis_span, fraction, ticks};

/// What a slice's second line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Second {
    /// Values proposed: the cell is marked on them, where it would go.
    Proposed,
    /// Values before (when the table opened): the cell is marked on now.
    Before,
}

/// One of the two plots.
#[derive(Debug, Clone, PartialEq)]
pub struct SlicePlot {
    /// The values now, one point per bin.
    pub now: Vec<(f32, f32)>,
    /// The second line (proposed, or before), where any differs from now.
    pub second: Option<Vec<(f32, f32)>>,
    /// The rows (or columns) either side, nearest first.
    pub either_side: Vec<Vec<(f32, f32)>>,
    /// The cell: where it is along the line, and its value (the proposed
    /// one when the second line is proposals).
    pub marker: (f32, f32),
    /// Where X's grid lines go, with the values they mark.
    pub x_ticks: Vec<(f32, f64)>,
}

/// The two plots through a cell, and the Y they share.
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    /// The cell's row, across the X bins.
    pub row: SlicePlot,
    /// The cell's column, across the Y bins.
    pub column: SlicePlot,
    /// Where Y's grid lines go, with the values they mark.
    pub y_ticks: Vec<(f32, f64)>,
}

/// About how many ticks an axis gets.
const X_TICKS: usize = 6;
const Y_TICKS: usize = 5;

/// The slice through `cell` (column, row) of `values` (rows of columns, as
/// the table stores them). `second` has the same shape: the values once
/// proposals are taken, or as they were before; the bins are the table's own, in the order the
/// columns and rows are. `None` when the cell is outside the table or the
/// bins don't match it.
pub fn slice(
    values: &[Vec<f64>],
    second: Option<(&[Vec<f64>], Second)>,
    x_bins: &[f64],
    y_bins: &[f64],
    (c, r): (usize, usize),
) -> Option<Slice> {
    let rows = values.len();
    let cols = values.first().map_or(0, Vec::len);
    if c >= cols || r >= rows || x_bins.len() < cols || y_bins.len() < rows {
        return None;
    }
    if values.iter().any(|row| row.len() != cols) {
        return None;
    }
    let kind = second.map(|(_, k)| k);
    let other = second
        .map(|(grid, _)| grid)
        .filter(|a| a.len() == rows && a.iter().all(|row| row.len() == cols));
    let at = |grid: &[Vec<f64>], c: usize, r: usize| grid[r][c];
    let row_of =
        |grid: &[Vec<f64>], r: usize| (0..cols).map(|c| at(grid, c, r)).collect::<Vec<_>>();
    let col_of =
        |grid: &[Vec<f64>], c: usize| (0..rows).map(|r| at(grid, c, r)).collect::<Vec<_>>();
    let near = |i: usize, n: usize| -> Vec<usize> {
        [i.checked_sub(1), (i + 1 < n).then_some(i + 1)]
            .into_iter()
            .flatten()
            .collect()
    };

    let row_now = row_of(values, r);
    let col_now = col_of(values, c);
    let row_second = other.map(|a| row_of(a, r)).filter(|a| differs(a, &row_now));
    let col_second = other.map(|a| col_of(a, c)).filter(|a| differs(a, &col_now));
    let row_sides: Vec<Vec<f64>> = near(r, rows)
        .into_iter()
        .map(|i| row_of(values, i))
        .collect();
    let col_sides: Vec<Vec<f64>> = near(c, cols)
        .into_iter()
        .map(|i| col_of(values, i))
        .collect();

    // One Y for both plots: everything either shows.
    let all: Vec<f64> = [&row_now, &col_now]
        .into_iter()
        .chain(row_second.iter())
        .chain(col_second.iter())
        .chain(row_sides.iter())
        .chain(col_sides.iter())
        .flatten()
        .copied()
        .collect();
    let y_span = axis_span(None, &all);
    let fy = |v: f64| fraction(v, y_span) as f32;

    let plot =
        |bins: &[f64], now: &[f64], other: Option<Vec<f64>>, sides: Vec<Vec<f64>>, i: usize| {
            let x_span = bins_span(bins);
            let fx = |b: f64| fraction(b, x_span) as f32;
            let line = |vs: &[f64]| -> Vec<(f32, f32)> {
                bins.iter().zip(vs).map(|(&b, &v)| (fx(b), fy(v))).collect()
            };
            let cell = match (&other, kind) {
                (Some(a), Some(Second::Proposed)) => a[i],
                _ => now[i],
            };
            SlicePlot {
                now: line(now),
                second: other.as_deref().map(line),
                either_side: sides.iter().map(|s| line(s)).collect(),
                marker: (fx(bins[i]), fy(cell)),
                x_ticks: ticks(x_span.0, x_span.1, X_TICKS)
                    .into_iter()
                    .map(|t| (fx(t), t))
                    .collect(),
            }
        };
    let y_ticks = ticks(y_span.0, y_span.1, Y_TICKS)
        .into_iter()
        .map(|t| (fy(t), t))
        .collect();
    Some(Slice {
        row: plot(&x_bins[..cols], &row_now, row_second, row_sides, c),
        column: plot(&y_bins[..rows], &col_now, col_second, col_sides, r),
        y_ticks,
    })
}

/// The bins' span, edge to edge: the first bin on the left, the last on
/// the right.
fn bins_span(bins: &[f64]) -> (f64, f64) {
    let finite = bins.iter().copied().filter(|b| b.is_finite());
    let lo = finite.clone().fold(f64::INFINITY, f64::min);
    let hi = finite.fold(f64::NEG_INFINITY, f64::max);
    if lo.is_finite() && hi > lo {
        (lo, hi)
    } else {
        axis_span(None, bins)
    }
}

/// Whether any value moved by more than float dust.
fn differs(a: &[f64], b: &[f64]) -> bool {
    a.iter().zip(b).any(|(x, y)| (x - y).abs() > 1e-9)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Vec<Vec<f64>> {
        // 3 rows × 4 columns: value = 10·row + column.
        (0..3)
            .map(|r| (0..4).map(|c| (10 * r + c) as f64).collect())
            .collect()
    }

    const X: [f64; 4] = [1000.0, 2000.0, 3000.0, 5000.0];
    const Y: [f64; 3] = [20.0, 60.0, 100.0];

    #[test]
    fn a_row_and_a_column_through_the_cell() {
        let s = slice(&grid(), None, &X, &Y, (1, 1)).unwrap();
        assert_eq!(s.row.now.len(), 4);
        assert_eq!(s.column.now.len(), 3);
        // Uneven bins stay uneven: 3000 is half-way from 1000 to 5000.
        assert_eq!(s.row.now[0].0, 0.0);
        assert_eq!(s.row.now[2].0, 0.5);
        assert_eq!(s.row.now[3].0, 1.0);
        // The marker is the cell itself, on the row's X and the column's.
        assert_eq!(s.row.marker.0, 0.25);
        assert_eq!(s.column.marker.0, 0.5);
        assert_eq!(s.row.marker.1, s.column.marker.1);
        assert!(s.row.second.is_none());
    }

    #[test]
    fn both_plots_share_one_y() {
        let s = slice(&grid(), None, &X, &Y, (1, 1)).unwrap();
        // Values 0 to 23 across both plots and their sides: every point
        // inside the plot, the lowest and highest off the frame.
        let ys: Vec<f32> = [&s.row, &s.column]
            .iter()
            .flat_map(|p| p.now.iter().chain(p.either_side.iter().flatten()))
            .map(|p| p.1)
            .collect();
        assert!(ys.iter().all(|y| *y > 0.0 && *y < 1.0));
        assert!(!s.y_ticks.is_empty());
        // Row 1 column 1 (11) is above row 1 column 0 (10).
        assert!(s.row.now[1].1 > s.row.now[0].1);
    }

    #[test]
    fn the_rows_and_columns_either_side() {
        let middle = slice(&grid(), None, &X, &Y, (1, 1)).unwrap();
        assert_eq!(middle.row.either_side.len(), 2);
        assert_eq!(middle.column.either_side.len(), 2);
        // At an edge there is one side only.
        let corner = slice(&grid(), None, &X, &Y, (0, 0)).unwrap();
        assert_eq!(corner.row.either_side.len(), 1);
        assert_eq!(corner.column.either_side.len(), 1);
    }

    #[test]
    fn proposals_make_a_second_line_where_they_change_it() {
        let values = grid();
        let mut after = values.clone();
        after[1][2] += 5.0;
        // The row through (2, 1) and its column change; the cell's marker
        // is on the proposed value.
        let s = slice(&values, Some((&after, Second::Proposed)), &X, &Y, (2, 1)).unwrap();
        let row_after = s.row.second.as_ref().unwrap();
        assert!(row_after[2].1 > s.row.now[2].1);
        assert_eq!(s.row.marker.1, row_after[2].1);
        assert!(s.column.second.is_some());
        // Through (0, 0) neither its row nor its column changes.
        let s = slice(&values, Some((&after, Second::Proposed)), &X, &Y, (0, 0)).unwrap();
        assert!(s.row.second.is_none());
        assert!(s.column.second.is_none());
    }

    #[test]
    fn values_before_are_a_second_line_with_the_cell_on_now() {
        let values = grid();
        let mut before = values.clone();
        before[1][2] -= 5.0;
        let s = slice(&values, Some((&before, Second::Before)), &X, &Y, (2, 1)).unwrap();
        let row_before = s.row.second.as_ref().unwrap();
        assert!(row_before[2].1 < s.row.now[2].1);
        assert_eq!(s.row.marker.1, s.row.now[2].1);
    }

    #[test]
    fn a_cell_outside_the_table_has_no_slice() {
        assert!(slice(&grid(), None, &X, &Y, (4, 0)).is_none());
        assert!(slice(&grid(), None, &X, &Y, (0, 3)).is_none());
        assert!(slice(&grid(), None, &X[..2], &Y, (0, 0)).is_none());
        assert!(slice(&[], None, &X, &Y, (0, 0)).is_none());
    }
}
