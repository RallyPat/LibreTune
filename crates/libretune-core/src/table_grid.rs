//! What a table editor shows and how its selection moves, apart from any
//! UI: heat steps, number labels, which way the Y axis runs, and the
//! selected rectangle.
//!
//! Cells are `(col, row)` in the table's own order: row 0 holds the first
//! Y bin. Where that row is drawn (top or bottom) is the UI's choice,
//! [`data_row`] translates.

/// A cell, `(col, row)` in the table's order.
pub type Cell = (usize, usize);

/// The lowest and highest value in `z` (`(0, 0)` for an empty table).
pub fn value_range(z: &[Vec<f64>]) -> (f64, f64) {
    let mut values = z.iter().flatten().copied().filter(|v| v.is_finite());
    let Some(first) = values.next() else {
        return (0.0, 0.0);
    };
    values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// How far `value` is from `lo` (0) to `hi` (1), for its heat colour. A
/// flat table is all in the middle.
pub fn heat_place(value: f64, lo: f64, hi: f64) -> f64 {
    // NaN bounds compare false too: also the middle.
    let flat = hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater);
    if flat || !value.is_finite() {
        return 0.5;
    }
    ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Which of `steps` heat colours `value` takes between `lo` and `hi`.
/// A flat table is all in the middle.
pub fn heat_step(value: f64, lo: f64, hi: f64, steps: usize) -> usize {
    if steps == 0 {
        return 0;
    }
    ((heat_place(value, lo, hi) * steps as f64) as usize).min(steps - 1)
}

/// A value as the INI shows it: `digits` decimals.
pub fn format_value(value: f64, digits: u8) -> String {
    format!("{value:.*}", digits as usize)
}

/// An axis bin's label: up to `digits` decimals, without trailing zeros
/// ("1500", "97.5", not "1500.0").
pub fn bin_label(value: f64, digits: u8) -> String {
    let text = format_value(value, digits);
    if text.contains('.') {
        let trimmed = text.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" {
            "0".into()
        } else {
            trimmed.into()
        }
    } else {
        text
    }
}

/// The table row drawn at `display_row` (0 = top) of `rows`: with the Y
/// axis' zero at the bottom, the first bin is drawn last.
pub fn data_row(display_row: usize, rows: usize, zero_at_bottom: bool) -> usize {
    if zero_at_bottom {
        rows.saturating_sub(1).saturating_sub(display_row)
    } else {
        display_row
    }
}

/// A rectangle of cells by its corners: `(first col, first row)`,
/// `(last col, last row)`.
pub type Block = (Cell, Cell);

/// The selected cells: the rectangle being drawn, from where it started
/// (`anchor`) to where it is now (`focus`), both included, plus any blocks
/// added before it with Shift (`kept`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Cell,
    pub focus: Cell,
    pub kept: Vec<Block>,
}

impl Selection {
    pub fn cell(cell: Cell) -> Self {
        Self::block(cell, cell)
    }

    fn block(anchor: Cell, focus: Cell) -> Self {
        Self {
            anchor,
            focus,
            kept: Vec::new(),
        }
    }

    /// Every cell of a `cols` × `rows` table.
    pub fn all(cols: usize, rows: usize) -> Self {
        Self::block((0, 0), (cols.saturating_sub(1), rows.saturating_sub(1)))
    }

    /// Column `col`, all its rows.
    pub fn column(col: usize, rows: usize) -> Self {
        Self::block((col, 0), (col, rows.saturating_sub(1)))
    }

    /// Row `row`, all its columns.
    pub fn row(row: usize, cols: usize) -> Self {
        Self::block((0, row), (cols.saturating_sub(1), row))
    }

    /// The rectangle being drawn, by its corners.
    pub fn bounds(&self) -> Block {
        let (ax, ay) = self.anchor;
        let (fx, fy) = self.focus;
        ((ax.min(fx), ay.min(fy)), (ax.max(fx), ay.max(fy)))
    }

    /// Every block, the one being drawn last.
    pub fn blocks(&self) -> impl Iterator<Item = Block> + '_ {
        self.kept
            .iter()
            .copied()
            .chain(std::iter::once(self.bounds()))
    }

    pub fn contains(&self, (col, row): Cell) -> bool {
        self.blocks()
            .any(|((x0, y0), (x1, y1))| (x0..=x1).contains(&col) && (y0..=y1).contains(&row))
    }

    /// How many cells, each counted once where blocks overlap.
    pub fn count(&self) -> usize {
        if self.kept.is_empty() {
            let ((x0, y0), (x1, y1)) = self.bounds();
            return (x1 - x0 + 1) * (y1 - y0 + 1);
        }
        self.cells().len()
    }

    /// Every selected cell once, row by row.
    pub fn cells(&self) -> Vec<Cell> {
        let mut cells: std::collections::BTreeSet<(usize, usize)> = Default::default();
        for ((x0, y0), (x1, y1)) in self.blocks() {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells.insert((y, x));
                }
            }
        }
        cells.into_iter().map(|(y, x)| (x, y)).collect()
    }

    /// Stretch the rectangle being drawn to `cell`, keeping where it
    /// started (drag, Shift+arrow).
    pub fn extend_to(self, cell: Cell) -> Self {
        Self {
            focus: cell,
            ..self
        }
    }

    /// Keep what is selected and start a new block at `pick` (Shift+click,
    /// Shift on a header); a drag then stretches the new one.
    pub fn add_block(mut self, pick: Selection) -> Self {
        let current = self.bounds();
        self.kept.retain(|b| *b != current);
        self.kept.push(current);
        Self {
            anchor: pick.anchor,
            focus: pick.focus,
            kept: self.kept,
        }
    }

    /// An arrow key: move the focus by `(dcol, drow)` in table rows,
    /// stopping at the edges of a `cols` × `rows` table. Without `extend`
    /// the selection becomes that one cell.
    pub fn moved(self, dcol: isize, drow: isize, cols: usize, rows: usize, extend: bool) -> Self {
        let step = |at: usize, by: isize, len: usize| {
            (at as isize + by).clamp(0, len.saturating_sub(1) as isize) as usize
        };
        let focus = (
            step(self.focus.0, dcol, cols),
            step(self.focus.1, drow, rows),
        );
        if extend {
            self.extend_to(focus)
        } else {
            Self::cell(focus)
        }
    }

    /// Kept inside a `cols` × `rows` table (after it shrank).
    pub fn clamped(self, cols: usize, rows: usize) -> Self {
        let fit = |(x, y): Cell| (x.min(cols.saturating_sub(1)), y.min(rows.saturating_sub(1)));
        Self {
            anchor: fit(self.anchor),
            focus: fit(self.focus),
            kept: self
                .kept
                .into_iter()
                .map(|(a, b)| (fit(a), fit(b)))
                .collect(),
        }
    }
}

/// How many changes one table can step back through.
pub const HISTORY_LIMIT: usize = 200;

/// Undo and redo for one table: its values before each change.
#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Vec<Vec<f64>>>,
    redo: Vec<Vec<Vec<f64>>>,
}

impl History {
    /// A change was made; `before` is what the table held. Ends any redo.
    pub fn record(&mut self, before: Vec<Vec<f64>>) {
        self.undo.push(before);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// The values to go back to, given what the table holds `now`.
    pub fn undo(&mut self, now: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
        let back = self.undo.pop()?;
        self.redo.push(now.to_vec());
        Some(back)
    }

    /// The values an undo left, given what the table holds `now`.
    pub fn redo(&mut self, now: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
        let forward = self.redo.pop()?;
        self.undo.push(now.to_vec());
        Some(forward)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// Why a typed cell value was not taken.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryError {
    /// Not a number at all.
    NotANumber,
    /// A number the table cannot hold: outside its limits, in the units
    /// they were checked in.
    OutOfRange { lo: f64, hi: f64 },
}

/// A typed cell value: a plain number, with a comma accepted as the
/// decimal point ("12,5"). Blank or anything else is [`EntryError::NotANumber`].
pub fn parse_entry(text: &str) -> Result<f64, EntryError> {
    let text = text.trim().replace(',', ".");
    match text.parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err(EntryError::NotANumber),
    }
}

/// `value` if it lies within `lo..=hi`, allowing for the rounding of a
/// value converted from other units.
pub fn check_range(value: f64, lo: f64, hi: f64) -> Result<f64, EntryError> {
    let slack = (hi - lo).abs() * 1e-9;
    if value < lo - slack || value > hi + slack {
        Err(EntryError::OutOfRange { lo, hi })
    } else {
        Ok(value.clamp(lo.min(hi), hi.max(lo)))
    }
}

/// Set every selected cell of `z` (row-major, `z[row][col]`) to `value`.
/// Cells outside `z` are skipped.
pub fn set_cells(z: &mut [Vec<f64>], selection: &Selection, value: f64) {
    for (col, row) in selection.cells() {
        if let Some(cell) = z.get_mut(row).and_then(|r| r.get_mut(col)) {
            *cell = value;
        }
    }
}

/// Whether `text` can be on its way to a cell value: a minus, digits and
/// one decimal mark (point or comma). The editor refuses anything else.
pub fn is_entry_prefix(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let mut marks = 0;
    body.chars().all(|c| {
        if c == '.' || c == ',' {
            marks += 1;
            marks == 1
        } else {
            c.is_ascii_digit()
        }
    })
}

/// One step of Increase/Decrease: a unit of the last digit shown.
pub fn step(digits: u8) -> f64 {
    10f64.powi(-i32::from(digits))
}

/// Change every selected cell of `z` by `f`, kept within `lo..=hi`.
/// Returns how many stopped at a limit.
pub fn adjust_cells(
    z: &mut [Vec<f64>],
    selection: &Selection,
    lo: f64,
    hi: f64,
    f: impl Fn(f64) -> f64,
) -> usize {
    let mut stopped = 0;
    for (col, row) in selection.cells() {
        if let Some(cell) = z.get_mut(row).and_then(|r| r.get_mut(col)) {
            let wanted = f(*cell);
            *cell = wanted.clamp(lo.min(hi), hi.max(lo));
            if *cell != wanted {
                stopped += 1;
            }
        }
    }
    stopped
}

/// The average of the selected cells (`None` when none are in `z`).
pub fn mean(z: &[Vec<f64>], selection: &Selection) -> Option<f64> {
    let values: Vec<f64> = selection
        .cells()
        .into_iter()
        .filter_map(|(col, row)| z.get(row).and_then(|r| r.get(col)).copied())
        .collect();
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

/// A table operation that works the selected cells out from others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Each block from its four corners; a single row or column from its
    /// ends.
    Interpolate,
    /// Each row of each block from its first and last cell.
    InterpolateAcross,
    /// Each column of each block from its first and last cell.
    InterpolateDown,
    /// Each cell towards its neighbours.
    Smooth,
}

/// Apply `op` to the selected cells of `z`, kept within `lo..=hi`; cells
/// outside the selection never change. Returns how many stopped at a
/// limit.
pub fn apply(z: &mut [Vec<f64>], selection: &Selection, op: Operation, lo: f64, hi: f64) -> usize {
    use crate::table_ops::{self, InterpolationAxis};
    // table_ops takes cells as (row, col).
    let block_cells = |((x0, y0), (x1, y1)): Block| -> Vec<(usize, usize)> {
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (y, x)))
            .collect()
    };
    let mut worked = z.to_vec();
    if op == Operation::Smooth {
        let all = selection.cells().into_iter().map(|(x, y)| (y, x)).collect();
        worked = table_ops::smooth_table(&worked, all, 1.0);
    } else {
        for block in selection.blocks() {
            let ((x0, y0), (x1, y1)) = block;
            let axis = match op {
                Operation::InterpolateAcross => Some(InterpolationAxis::Row),
                Operation::InterpolateDown => Some(InterpolationAxis::Col),
                // A line of cells is interpolated along it.
                _ if y0 == y1 => Some(InterpolationAxis::Row),
                _ if x0 == x1 => Some(InterpolationAxis::Col),
                _ => None,
            };
            let cells = block_cells(block);
            worked = match axis {
                Some(axis) => table_ops::interpolate_linear(&worked, cells, axis),
                None => table_ops::interpolate_cells(&worked, cells),
            };
        }
    }
    let mut stopped = 0;
    for (col, row) in selection.cells() {
        let (Some(cell), Some(wanted)) = (
            z.get_mut(row).and_then(|r| r.get_mut(col)),
            worked.get(row).and_then(|r| r.get(col)).copied(),
        ) else {
            continue;
        };
        if !wanted.is_finite() {
            continue;
        }
        *cell = wanted.clamp(lo.min(hi), hi.max(lo));
        if *cell != wanted {
            stopped += 1;
        }
    }
    stopped
}

/// A value as copied: up to six decimals, without trailing zeros, so
/// nothing shown is lost and float noise is.
pub fn copy_value(value: f64) -> String {
    let text = format!("{:.6}", value);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// `block` as tab-separated text, one line per row as the grid shows them
/// (`zero_at_bottom` puts the last row first), each value through `shown`.
pub fn copy_text(
    z: &[Vec<f64>],
    ((x0, y0), (x1, y1)): Block,
    zero_at_bottom: bool,
    shown: impl Fn(f64) -> f64,
) -> String {
    let mut rows: Vec<usize> = (y0..=y1).collect();
    if zero_at_bottom {
        rows.reverse();
    }
    rows.iter()
        .filter_map(|&row| z.get(row))
        .map(|r| {
            (x0..=x1)
                .filter_map(|col| r.get(col))
                .map(|&v| copy_value(shown(v)))
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Pasted text as rows of numbers: tab-separated (a spreadsheet), else
/// comma- or semicolon-separated, else spaces. Decimal commas are read in
/// tab-, semicolon- and space-separated text. `None` when any piece is not
/// a number or nothing is there.
pub fn parse_pasted(text: &str) -> Option<Vec<Vec<f64>>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let split: fn(&str) -> Vec<&str> = if text.contains('\t') {
        |l| l.split('\t').collect()
    } else if text.contains(';') {
        |l| l.split(';').collect()
    } else if text.contains(',') && text.contains(' ') && !text.contains(", ") {
        // "1,5 2,5": decimal commas between spaces.
        |l| l.split_whitespace().collect()
    } else if text.contains(',') {
        |l| l.split(',').collect()
    } else {
        |l| l.split_whitespace().collect()
    };
    lines
        .iter()
        .map(|line| {
            split(line)
                .into_iter()
                .map(|piece| parse_entry(piece.trim()).ok())
                .collect::<Option<Vec<f64>>>()
        })
        .collect()
}

/// Paste `values` (rows as the grid shows them, top first) with their top
/// left at the selection's top left on screen; what falls off the table is
/// dropped. One value fills the whole selection instead. Each value goes
/// through `stored` and is kept within `lo..=hi`; cells `locked` are
/// skipped. Returns the cells pasted over (to select them) and how many
/// stopped at a limit.
#[allow(clippy::too_many_arguments)]
pub fn paste(
    z: &mut [Vec<f64>],
    selection: &Selection,
    values: &[Vec<f64>],
    zero_at_bottom: bool,
    lo: f64,
    hi: f64,
    stored: impl Fn(f64) -> f64,
    locked: impl Fn(Cell) -> bool,
) -> (Selection, usize) {
    let rows = z.len();
    let cols = z.first().map_or(0, Vec::len);
    let mut stopped = 0;
    let mut put = |z: &mut [Vec<f64>], (col, row): Cell, value: f64| {
        if locked((col, row)) {
            return;
        }
        if let Some(cell) = z.get_mut(row).and_then(|r| r.get_mut(col)) {
            let wanted = stored(value);
            if !wanted.is_finite() {
                return;
            }
            *cell = wanted.clamp(lo.min(hi), hi.max(lo));
            if *cell != wanted {
                stopped += 1;
            }
        }
    };
    if let [row] = values {
        if let [value] = row.as_slice() {
            for cell in selection.cells() {
                put(z, cell, *value);
            }
            return (selection.clone(), stopped);
        }
    }
    if rows == 0 || cols == 0 {
        return (selection.clone(), 0);
    }
    // Where the selection's top left is drawn, in screen rows.
    let ((x0, y0), (_, y1)) = selection.bounds();
    let top = if zero_at_bottom { y1 } else { y0 };
    let screen_top = if zero_at_bottom { rows - 1 - top } else { top };
    let width = values.iter().map(Vec::len).max().unwrap_or(0);
    let last_col = (x0 + width).min(cols) - 1;
    let last_screen = (screen_top + values.len()).min(rows) - 1;
    for (i, line) in values.iter().enumerate() {
        let screen = screen_top + i;
        if screen >= rows {
            break;
        }
        let row = data_row(screen, rows, zero_at_bottom);
        for (j, &value) in line.iter().enumerate() {
            let col = x0 + j;
            if col < cols {
                put(z, (col, row), value);
            }
        }
    }
    let first = (x0, data_row(screen_top, rows, zero_at_bottom));
    let last = (last_col, data_row(last_screen, rows, zero_at_bottom));
    (Selection::cell(first).extend_to(last), stopped)
}

/// How often the live position is added to a table's trail, in seconds.
pub const TRAIL_EVERY: f64 = 0.25;
/// How many points a trail keeps.
pub const TRAIL_POINTS: usize = 50;

/// Where the engine has been in a table: its fractional `(col, row)` every
/// [`TRAIL_EVERY`] seconds, the last [`TRAIL_POINTS`], newest last. Times
/// are seconds on any steady clock.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trail {
    points: std::collections::VecDeque<((f64, f64), f64)>,
    last: Option<f64>,
}

impl Trail {
    /// Add `at` if a sample is due at time `now`; whether it was (a due
    /// sample is also when the trail's look changes as it fades).
    pub fn sample(&mut self, at: Option<(f64, f64)>, now: f64) -> bool {
        if self.last.is_some_and(|last| now - last < TRAIL_EVERY) {
            return false;
        }
        self.last = Some(now);
        if let Some(at) = at {
            self.points.push_back((at, now));
            while self.points.len() > TRAIL_POINTS {
                self.points.pop_front();
            }
        }
        true
    }

    /// The points still showing at `now`, oldest first, each with how
    /// strongly (1 new, towards 0 as it reaches `fade` seconds old; `fade`
    /// 0 never fades).
    pub fn visible(&self, now: f64, fade: f64) -> Vec<((f64, f64), f64)> {
        self.points
            .iter()
            .filter_map(|&(at, t)| {
                let age = (now - t).max(0.0);
                let strength = if fade > 0.0 { 1.0 - age / fade } else { 1.0 };
                (strength > 0.0).then_some((at, strength))
            })
            .collect()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Whether `value` can be bin `index` of `bins` and keep their order
/// (rising or falling, as they do now). When not, the values it has to stay
/// strictly between (either may be missing at an end).
pub fn check_bin(bins: &[f64], index: usize, value: f64) -> Result<(), (Option<f64>, Option<f64>)> {
    let falling = bins.len() > 1 && bins[bins.len() - 1] < bins[0];
    let before = index.checked_sub(1).and_then(|i| bins.get(i)).copied();
    let after = bins.get(index + 1).copied();
    let fits = |a: Option<f64>, b: f64| a.is_none_or(|a| if falling { a > b } else { a < b });
    let fits_after = |b: f64, c: Option<f64>| c.is_none_or(|c| if falling { b > c } else { b < c });
    if fits(before, value) && fits_after(value, after) {
        Ok(())
    } else {
        Err((before, after))
    }
}

/// Why a new set of axis bins can't be taken.
#[derive(Debug, Clone, PartialEq)]
pub enum BinsError {
    /// Bin `index` (from 0) is not a number.
    NotANumber(usize),
    /// Bin `index` is outside the axis's range.
    OutOfRange { index: usize, lo: f64, hi: f64 },
    /// Two bins are the same value.
    Repeated(f64),
}

/// New bins for an axis, as typed: each a number within `lo..=hi`, put in
/// rising order, no two the same.
pub fn check_bins(typed: &[&str], lo: f64, hi: f64) -> Result<Vec<f64>, BinsError> {
    let mut bins = Vec::with_capacity(typed.len());
    for (index, text) in typed.iter().enumerate() {
        let value = parse_entry(text).map_err(|_| BinsError::NotANumber(index))?;
        check_range(value, lo, hi).map_err(|_| BinsError::OutOfRange { index, lo, hi })?;
        bins.push(value);
    }
    bins.sort_by(f64::total_cmp);
    if let Some(pair) = bins.windows(2).find(|p| p[0] == p[1]) {
        return Err(BinsError::Repeated(pair[0]));
    }
    Ok(bins)
}

/// `count` bins evenly from `first` to `last`, each rounded to `digits`.
pub fn even_bins(first: f64, last: f64, count: usize, digits: u8) -> Vec<f64> {
    let scale = 10f64.powi(i32::from(digits));
    match count {
        0 => Vec::new(),
        1 => vec![first],
        n => (0..n)
            .map(|i| {
                let v = first + (last - first) * i as f64 / (n - 1) as f64;
                (v * scale).round() / scale
            })
            .collect(),
    }
}

/// Cells a change moved a lot: by `abs` or more, or by `percent` or more
/// of what they were (a value of 0 counts as a tiny one, so any move from 0
/// is large in percent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LargeChange {
    pub cells: usize,
    /// The largest move, and the largest in percent.
    pub max_abs: f64,
    pub max_percent: f64,
}

pub fn large_change(
    before: &[Vec<f64>],
    after: &[Vec<f64>],
    abs: f64,
    percent: f64,
) -> Option<LargeChange> {
    let mut found = LargeChange {
        cells: 0,
        max_abs: 0.0,
        max_percent: 0.0,
    };
    for (was_row, now_row) in before.iter().zip(after) {
        for (&was, &now) in was_row.iter().zip(now_row) {
            let moved = (now - was).abs();
            let pct = moved / was.abs().max(1e-6) * 100.0;
            if moved > 0.0 && (moved >= abs || pct >= percent) {
                found.cells += 1;
                found.max_abs = found.max_abs.max(moved);
                found.max_percent = found.max_percent.max(pct);
            }
        }
    }
    (found.cells > 0).then_some(found)
}

/// Fill Right (`down` false): each row of each selected block takes the
/// value of the block's left column. Fill Down: each column takes the value
/// of the block's top row as shown, which is its last data row when the
/// first Y bin is drawn at the bottom (`zero_at_bottom`).
pub fn fill(z: &mut [Vec<f64>], selection: &Selection, down: bool, zero_at_bottom: bool) {
    for ((c0, r0), (c1, r1)) in selection.blocks() {
        let (c0, c1) = (c0.min(c1), c0.max(c1));
        let (r0, r1) = (r0.min(r1), r0.max(r1));
        if z.get(r1).is_none_or(|r| r.get(c1).is_none()) {
            continue;
        }
        if down {
            let source = if zero_at_bottom { r1 } else { r0 };
            for col in c0..=c1 {
                let v = z[source][col];
                for row in &mut z[r0..=r1] {
                    row[col] = v;
                }
            }
        } else {
            for row in z.iter_mut().take(r1 + 1).skip(r0) {
                let v = row[c0];
                for cell in &mut row[c0..=c1] {
                    *cell = v;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_spreads_the_table_over_the_steps() {
        assert_eq!(heat_place(40.0, 20.0, 100.0), 0.25);
        assert_eq!(heat_step(20.0, 20.0, 100.0, 8), 0);
        assert_eq!(heat_step(100.0, 20.0, 100.0, 8), 7);
        assert_eq!(heat_step(60.0, 20.0, 100.0, 8), 4);
        // Out of range clamps; a flat table sits in the middle.
        assert_eq!(heat_step(500.0, 20.0, 100.0, 8), 7);
        assert_eq!(heat_step(5.0, 5.0, 5.0, 8), 4);
        assert_eq!(heat_step(f64::NAN, 0.0, 1.0, 8), 4);
    }

    #[test]
    fn the_range_skips_values_that_are_not_numbers() {
        let z = vec![vec![3.0, f64::NAN], vec![-1.0, 7.5]];
        assert_eq!(value_range(&z), (-1.0, 7.5));
        assert_eq!(value_range(&[]), (0.0, 0.0));
    }

    #[test]
    fn values_keep_their_decimals_bins_drop_noise() {
        assert_eq!(format_value(55.0, 1), "55.0");
        assert_eq!(format_value(55.04, 0), "55");
        assert_eq!(bin_label(1500.0, 0), "1500");
        assert_eq!(bin_label(97.5, 1), "97.5");
        assert_eq!(bin_label(100.0, 2), "100");
        assert_eq!(bin_label(-0.001, 1), "0");
    }

    #[test]
    fn with_zero_at_the_bottom_the_first_bin_is_drawn_last() {
        assert_eq!(data_row(0, 16, true), 15);
        assert_eq!(data_row(15, 16, true), 0);
        assert_eq!(data_row(3, 16, false), 3);
    }

    #[test]
    fn a_selection_is_the_rectangle_between_its_corners() {
        let s = Selection::cell((3, 1)).extend_to((1, 2));
        assert_eq!(s.bounds(), ((1, 1), (3, 2)));
        assert_eq!(s.count(), 6);
        assert!(s.contains((2, 2)) && !s.contains((0, 1)));
        assert_eq!(s.cells()[..3], [(1, 1), (2, 1), (3, 1)]);
        assert_eq!(Selection::all(4, 3).count(), 12);
        assert_eq!(Selection::column(2, 3).cells(), [(2, 0), (2, 1), (2, 2)]);
        assert_eq!(Selection::row(1, 2).cells(), [(0, 1), (1, 1)]);
    }

    #[test]
    fn arrows_move_or_extend_and_stop_at_the_edges() {
        let s = Selection::cell((0, 0));
        assert_eq!(
            s.clone().moved(-1, -1, 4, 3, false),
            Selection::cell((0, 0))
        );
        let s = s.moved(1, 0, 4, 3, false);
        assert_eq!(s, Selection::cell((1, 0)));
        let s = s.moved(5, 5, 4, 3, true);
        assert_eq!(s.anchor, (1, 0));
        assert_eq!(s.focus, (3, 2));
        assert_eq!(s.clamped(2, 2).focus, (1, 1));
    }

    #[test]
    fn typed_values_parse_with_either_decimal_mark() {
        assert_eq!(parse_entry("12.5"), Ok(12.5));
        assert_eq!(parse_entry(" 12,5 "), Ok(12.5));
        assert_eq!(parse_entry("-3"), Ok(-3.0));
        assert_eq!(parse_entry(""), Err(EntryError::NotANumber));
        assert_eq!(parse_entry("abc"), Err(EntryError::NotANumber));
        assert_eq!(parse_entry("inf"), Err(EntryError::NotANumber));
    }

    #[test]
    fn values_outside_the_limits_are_refused_and_rounding_is_forgiven() {
        assert_eq!(check_range(50.0, 0.0, 100.0), Ok(50.0));
        assert_eq!(check_range(100.0, 0.0, 100.0), Ok(100.0));
        assert_eq!(
            check_range(100.5, 0.0, 100.0),
            Err(EntryError::OutOfRange { lo: 0.0, hi: 100.0 })
        );
        // A value round-tripped through °F lands a hair past the limit.
        assert_eq!(check_range(100.000_000_01, 0.0, 100.0), Ok(100.0));
    }

    #[test]
    fn setting_a_selection_changes_only_its_cells() {
        let mut z = vec![vec![0.0; 3]; 2];
        set_cells(&mut z, &Selection::cell((1, 0)).extend_to((2, 1)), 7.0);
        assert_eq!(z, vec![vec![0.0, 7.0, 7.0], vec![0.0, 7.0, 7.0]]);
    }

    #[test]
    fn the_editor_takes_only_what_can_become_a_number() {
        for ok in ["", "-", "1", "10", "-1.5", "1,5", ".5", "12."] {
            assert!(is_entry_prefix(ok), "{ok:?}");
        }
        for not in ["a", "1-", "1.2.3", "1,2.3", "--1", "1e5", " 1", "+1"] {
            assert!(!is_entry_prefix(not), "{not:?}");
        }
    }

    #[test]
    fn steps_follow_the_shown_digits_and_stay_within_limits() {
        assert_eq!(step(0), 1.0);
        assert!((step(2) - 0.01).abs() < 1e-12);
        let mut z = vec![vec![1.0, 99.5]];
        adjust_cells(&mut z, &Selection::all(2, 1), 0.0, 100.0, |v| v + 1.0);
        assert_eq!(z, vec![vec![2.0, 100.0]]);
        adjust_cells(&mut z, &Selection::cell((0, 0)), 0.0, 100.0, |v| v - 5.0);
        assert_eq!(z[0][0], 0.0);
    }

    #[test]
    fn shift_adds_blocks_and_a_plain_move_starts_again() {
        let picked = Selection::cell((0, 0))
            .extend_to((1, 1))
            .add_block(Selection::cell((3, 3)))
            .extend_to((4, 3));
        assert_eq!(picked.count(), 4 + 2);
        assert!(picked.contains((1, 1)) && picked.contains((4, 3)));
        assert!(!picked.contains((2, 2)));
        assert_eq!(
            picked.cells(),
            vec![(0, 0), (1, 0), (0, 1), (1, 1), (3, 3), (4, 3)]
        );
        // Overlapping blocks count each cell once.
        let overlap = Selection::all(2, 2).add_block(Selection::row(1, 3));
        assert_eq!(overlap.count(), 5);
        // Shift+arrow stretches the newest block; a plain arrow drops them all.
        assert_eq!(picked.clone().moved(0, 1, 9, 9, true).count(), 4 + 4);
        assert_eq!(picked.moved(0, 1, 9, 9, false).count(), 1);
    }

    #[test]
    fn undo_and_redo_walk_the_changes() {
        let mut history = History::default();
        let (a, b, c) = (vec![vec![1.0]], vec![vec![2.0]], vec![vec![3.0]]);
        assert!(!history.can_undo());
        history.record(a.clone());
        history.record(b.clone());
        assert_eq!(history.undo(&c), Some(b.clone()));
        assert_eq!(history.undo(&b), Some(a.clone()));
        assert_eq!(history.undo(&a), None);
        assert_eq!(history.redo(&a), Some(b.clone()));
        assert!(history.can_redo());
        // A new change ends the redo.
        history.record(b);
        assert!(!history.can_redo());
        for _ in 0..HISTORY_LIMIT + 5 {
            history.record(a.clone());
        }
        assert_eq!(history.undo.len(), HISTORY_LIMIT);
    }

    #[test]
    fn interpolate_fills_a_block_from_its_corners_and_a_line_from_its_ends() {
        let mut z = vec![
            vec![0.0, 9.0, 9.0, 30.0],
            vec![9.0, 9.0, 9.0, 9.0],
            vec![60.0, 9.0, 9.0, 90.0],
        ];
        let all = Selection::all(4, 3);
        assert_eq!(apply(&mut z, &all, Operation::Interpolate, 0.0, 255.0), 0);
        assert_eq!(z[0], vec![0.0, 10.0, 20.0, 30.0]);
        assert_eq!(z[1], vec![30.0, 40.0, 50.0, 60.0]);
        // Three cells in a row: the middle one from its ends.
        let mut line = vec![vec![10.0, 0.0, 30.0]];
        let row = Selection::cell((0, 0)).extend_to((2, 0));
        apply(&mut line, &row, Operation::Interpolate, 0.0, 255.0);
        assert_eq!(line[0], vec![10.0, 20.0, 30.0]);
    }

    #[test]
    fn across_and_down_work_each_line_on_its_own() {
        let base = vec![
            vec![0.0, 5.0, 10.0],
            vec![5.0, 0.0, 0.0],
            vec![10.0, 5.0, 30.0],
        ];
        let all = Selection::all(3, 3);
        let mut across = base.clone();
        apply(&mut across, &all, Operation::InterpolateAcross, 0.0, 255.0);
        assert_eq!(across[1], vec![5.0, 2.5, 0.0]);
        let mut down = base.clone();
        apply(&mut down, &all, Operation::InterpolateDown, 0.0, 255.0);
        assert_eq!(
            down.iter().map(|r| r[1]).collect::<Vec<_>>(),
            vec![5.0, 5.0, 5.0]
        );
        assert_eq!(down[1][2], 20.0);
    }

    #[test]
    fn operations_leave_the_rest_alone_and_stop_at_the_limits() {
        let mut z = vec![
            vec![0.0, 0.0, 0.0],
            vec![0.0, 100.0, 0.0],
            vec![0.0, 0.0, 0.0],
        ];
        let centre = Selection::cell((1, 1));
        apply(&mut z, &centre, Operation::Smooth, 0.0, 255.0);
        assert!(z[1][1] < 100.0 && z[1][1] > 0.0);
        assert_eq!(z[0], vec![0.0, 0.0, 0.0]);
        // Two blocks: each interpolated from its own corners.
        let mut z = vec![vec![0.0, 7.0, 100.0, 0.0, 7.0, 300.0]];
        let two = Selection::cell((0, 0))
            .extend_to((2, 0))
            .add_block(Selection::cell((3, 0)).extend_to((5, 0)));
        apply(&mut z, &two, Operation::Interpolate, 0.0, 255.0);
        assert_eq!(z[0][1], 50.0);
        assert_eq!(z[0][4], 150.0);
        // Scaling past the top stops there and says how many did.
        let mut z = vec![vec![100.0, 200.0]];
        let both = Selection::all(2, 1);
        assert_eq!(adjust_cells(&mut z, &both, 0.0, 255.0, |v| v * 1.5), 1);
        assert_eq!(z[0], vec![150.0, 255.0]);
        assert_eq!(mean(&z, &both), Some(202.5));
    }

    #[test]
    fn copying_gives_the_rows_as_shown_and_pasting_puts_them_back() {
        let z = vec![
            vec![1.0, 2.0, 3.0],
            vec![4.0, 5.5, 6.0],
            vec![7.0, 8.0, 9.125],
        ];
        let block = ((1, 0), (2, 2));
        assert_eq!(copy_text(&z, block, false, |v| v), "2\t3\n5.5\t6\n8\t9.125");
        // Zero at the bottom: the last row is on top.
        let text = copy_text(&z, block, true, |v| v);
        assert_eq!(text, "8\t9.125\n5.5\t6\n2\t3");
        let mut grid = vec![vec![0.0; 3]; 3];
        let at = Selection::cell((0, 2)); // the top left on screen
        let (pasted, stopped) = paste(
            &mut grid,
            &at,
            &parse_pasted(&text).unwrap(),
            true,
            0.0,
            100.0,
            |v| v,
            |_| false,
        );
        assert_eq!(stopped, 0);
        assert_eq!(grid[2], vec![8.0, 9.125, 0.0]);
        assert_eq!(grid[0], vec![2.0, 3.0, 0.0]);
        assert_eq!(pasted.bounds(), ((0, 0), (1, 2)));
    }

    #[test]
    fn pasting_clips_at_the_edges_skips_locked_cells_and_one_value_fills() {
        let mut z = vec![vec![0.0; 3]; 2];
        let values = parse_pasted("1\t2\t3\t4\n5\t6\t7\t8\n9\t9\t9\t9").unwrap();
        let (pasted, _) = paste(
            &mut z,
            &Selection::cell((1, 0)),
            &values,
            false,
            0.0,
            100.0,
            |v| v,
            |cell| cell == (2, 1),
        );
        assert_eq!(z, vec![vec![0.0, 1.0, 2.0], vec![0.0, 5.0, 0.0]]);
        assert_eq!(pasted.bounds(), ((1, 0), (2, 1)));
        let all = Selection::all(3, 2);
        let (_, stopped) = paste(
            &mut z,
            &all,
            &[vec![500.0]],
            false,
            0.0,
            100.0,
            |v| v,
            |_| false,
        );
        assert_eq!(stopped, 6);
        assert!(z.iter().flatten().all(|&v| v == 100.0));
    }

    #[test]
    fn pasted_text_is_read_from_spreadsheets_and_lists() {
        assert_eq!(
            parse_pasted("1\t2,5\r\n3\t4\n"),
            Some(vec![vec![1.0, 2.5], vec![3.0, 4.0]])
        );
        assert_eq!(parse_pasted("1,2,3"), Some(vec![vec![1.0, 2.0, 3.0]]));
        assert_eq!(parse_pasted("1;2,5"), Some(vec![vec![1.0, 2.5]]));
        assert_eq!(parse_pasted("1.5 2.5"), Some(vec![vec![1.5, 2.5]]));
        assert_eq!(parse_pasted("1 abc"), None);
        assert_eq!(parse_pasted("  \n"), None);
        assert_eq!(copy_value(61.94999999999), "61.95");
        assert_eq!(copy_value(-0.0000001), "0");
    }

    #[test]
    fn a_trail_samples_four_times_a_second_keeps_fifty_and_fades() {
        let mut trail = Trail::default();
        assert!(trail.sample(Some((1.0, 1.0)), 0.0));
        assert!(!trail.sample(Some((2.0, 1.0)), 0.1));
        assert!(trail.sample(Some((2.0, 1.0)), 0.25));
        assert_eq!(trail.visible(0.25, 8.0).len(), 2);
        // Halfway through the fade, the first is half as strong.
        let shown = trail.visible(4.0, 8.0);
        assert!((shown[0].1 - 0.5).abs() < 1e-9);
        assert!(trail.visible(9.0, 8.0).is_empty());
        assert_eq!(trail.visible(100.0, 0.0).len(), 2);
        for i in 0..100 {
            trail.sample(Some((0.0, 0.0)), 1.0 + f64::from(i));
        }
        assert_eq!(trail.visible(101.0, 0.0).len(), TRAIL_POINTS);
        // No live position: nothing added, but the sample was due.
        assert!(trail.sample(None, 200.0));
        assert_eq!(trail.visible(200.0, 0.0).len(), TRAIL_POINTS);
    }

    #[test]
    fn a_bin_keeps_the_axis_in_order() {
        let rising = [500.0, 1000.0, 1500.0];
        assert_eq!(check_bin(&rising, 1, 1200.0), Ok(()));
        assert_eq!(
            check_bin(&rising, 1, 1500.0),
            Err((Some(500.0), Some(1500.0)))
        );
        assert_eq!(check_bin(&rising, 0, 100.0), Ok(()));
        assert_eq!(check_bin(&rising, 2, 900.0), Err((Some(1000.0), None)));
        let falling = [100.0, 50.0, 0.0];
        assert_eq!(check_bin(&falling, 1, 70.0), Ok(()));
        assert!(check_bin(&falling, 1, 120.0).is_err());
    }

    #[test]
    fn new_bins_are_numbers_in_range_sorted_and_distinct() {
        assert_eq!(
            check_bins(&["3000", "500", "1000"], 0.0, 8000.0),
            Ok(vec![500.0, 1000.0, 3000.0])
        );
        assert_eq!(
            check_bins(&["500", "x"], 0.0, 8000.0),
            Err(BinsError::NotANumber(1))
        );
        assert_eq!(
            check_bins(&["500", "9000"], 0.0, 8000.0),
            Err(BinsError::OutOfRange {
                index: 1,
                lo: 0.0,
                hi: 8000.0
            })
        );
        assert_eq!(
            check_bins(&["500", "500"], 0.0, 8000.0),
            Err(BinsError::Repeated(500.0))
        );
    }

    #[test]
    fn even_bins_run_from_first_to_last() {
        assert_eq!(
            even_bins(500.0, 6500.0, 4, 0),
            vec![500.0, 2500.0, 4500.0, 6500.0]
        );
        assert_eq!(even_bins(0.0, 1.0, 4, 2), vec![0.0, 0.33, 0.67, 1.0]);
        assert_eq!(even_bins(7.0, 9.0, 1, 0), vec![7.0]);
        assert!(even_bins(0.0, 1.0, 0, 0).is_empty());
    }

    #[test]
    fn large_changes_trip_either_threshold() {
        let before = vec![vec![50.0, 50.0, 0.0]];
        assert_eq!(large_change(&before, &before, 5.0, 10.0), None);
        let small = vec![vec![52.0, 50.0, 0.0]];
        assert_eq!(large_change(&before, &small, 5.0, 10.0), None);
        let big = vec![vec![56.0, 50.0, 0.5]];
        let found = large_change(&before, &big, 5.0, 10.0).unwrap();
        assert_eq!(found.cells, 2, "6 over 5 absolute, and any move from 0");
        assert_eq!(found.max_abs, 6.0);
    }

    #[test]
    fn fill_copies_the_first_column_or_the_top_row_as_shown() {
        let base = vec![
            vec![1.0, 2.0, 3.0],
            vec![4.0, 5.0, 6.0],
            vec![7.0, 8.0, 9.0],
        ];
        let block = Selection::cell((0, 0)).extend_to((2, 1));
        let mut z = base.clone();
        fill(&mut z, &block, false, false);
        assert_eq!(z[0], vec![1.0, 1.0, 1.0]);
        assert_eq!(z[1], vec![4.0, 4.0, 4.0]);
        assert_eq!(z[2], base[2], "outside the block");
        let mut z = base.clone();
        fill(&mut z, &block, true, false);
        assert_eq!(z[1], vec![1.0, 2.0, 3.0], "data row 0 is on top");
        let mut z = base.clone();
        fill(&mut z, &block, true, true);
        assert_eq!(
            z[0],
            vec![4.0, 5.0, 6.0],
            "row 1 is on top when 0 is at the bottom"
        );
    }
}
