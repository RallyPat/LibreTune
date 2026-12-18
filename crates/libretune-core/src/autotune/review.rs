//! Reviewing a session's proposals: which of them are changes worth
//! taking, the changes smoothed, and what they add up to.
//!
//! A proposal is AutoTune's value for a cell. It is a *change* when enough
//! samples back it ([`FEW`]) and it moves the cell by at least the step
//! the table shows. The review lists the changes, largest first; the rest
//! stay on the grid as they are.

use std::collections::HashMap;

use serde::Serialize;

use super::AutoTuneRecommendation;

/// A cell with fewer samples than this has too few to go by: its proposal
/// shows, hatched, but is not offered as a change.
pub const FEW: u32 = 20;

/// AutoTune's value for one cell.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Proposal {
    /// Column and row.
    pub x: usize,
    pub y: usize,
    /// The cell's value when the session began, and AutoTune's.
    pub before: f64,
    pub after: f64,
    pub hits: u32,
    /// How much the samples count (nearer the cell's centre counts more).
    pub weight: f64,
}

impl Proposal {
    pub fn from_recommendation(r: &AutoTuneRecommendation) -> Self {
        Self {
            x: r.cell_x,
            y: r.cell_y,
            before: r.beginning_value,
            after: r.recommended_value,
            hits: r.hit_count,
            weight: r.hit_weighting,
        }
    }

    /// The change, in % of the value before; 0 when that is 0 (a trim
    /// table's centre).
    pub fn pct(&self) -> f64 {
        if self.before.abs() < 1e-9 {
            0.0
        } else {
            (self.after - self.before) / self.before * 100.0
        }
    }

    pub fn cell(&self) -> (usize, usize) {
        (self.x, self.y)
    }
}

/// The changes smoothed: each cell with enough samples takes the weighted
/// mean of its own change (counted twice) and its eight neighbours' that
/// have enough samples too, by how much their samples count. The changes,
/// not the values, are smoothed, so the table's own shape stays; a lone
/// cell keeps its change. Cells with too few samples are left as they
/// are and don't pull on their neighbours.
pub fn smooth(proposals: &[Proposal]) -> Vec<Proposal> {
    let by_cell: HashMap<(usize, usize), &Proposal> = proposals
        .iter()
        .filter(|p| p.hits >= FEW)
        .map(|p| (p.cell(), p))
        .collect();
    // A cell whose samples count for nothing still counts a little, so a
    // weighting that zeroes far samples can't divide by zero.
    let weight = |p: &Proposal| p.weight.max(1e-6);
    proposals
        .iter()
        .map(|p| {
            if p.hits < FEW {
                return p.clone();
            }
            let mut sum = 2.0 * weight(p) * (p.after - p.before);
            let mut total = 2.0 * weight(p);
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let (nx, ny) = (p.x as i64 + dx, p.y as i64 + dy);
                    if nx < 0 || ny < 0 {
                        continue;
                    }
                    if let Some(n) = by_cell.get(&(nx as usize, ny as usize)) {
                        sum += weight(n) * (n.after - n.before);
                        total += weight(n);
                    }
                }
            }
            Proposal {
                after: p.before + sum / total,
                ..p.clone()
            }
        })
        .collect()
}

/// The proposals that are changes: enough samples, and a move of at least
/// `step` (half the table's shown step, so a change that would show as
/// the same number isn't one). Largest first, by %, then by cell.
pub fn changes(proposals: &[Proposal], step: f64) -> Vec<Proposal> {
    let mut out: Vec<Proposal> = proposals
        .iter()
        .filter(|p| p.hits >= FEW && (p.after - p.before).abs() >= step.max(1e-9))
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        b.pct()
            .abs()
            .total_cmp(&a.pct().abs())
            .then((a.y, a.x).cmp(&(b.y, b.x)))
    });
    out
}

/// What a set of changes adds up to.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Summary {
    pub count: usize,
    /// The mean change and the largest (by size, with its sign), in %.
    pub mean_pct: f64,
    pub largest_pct: f64,
}

pub fn summary(changes: &[Proposal]) -> Summary {
    if changes.is_empty() {
        return Summary::default();
    }
    let mean_pct = changes.iter().map(Proposal::pct).sum::<f64>() / changes.len() as f64;
    let largest_pct = changes
        .iter()
        .map(Proposal::pct)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.0);
    Summary {
        count: changes.len(),
        mean_pct,
        largest_pct,
    }
}

/// Puts the changes into `values` (`[row][column]`); cells outside the
/// table are skipped. Returns how many were put in.
pub fn apply(values: &mut [Vec<f64>], changes: &[Proposal]) -> usize {
    let mut put = 0;
    for p in changes {
        if let Some(v) = values.get_mut(p.y).and_then(|row| row.get_mut(p.x)) {
            *v = p.after;
            put += 1;
        }
    }
    put
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: usize, y: usize, before: f64, after: f64, hits: u32) -> Proposal {
        Proposal {
            x,
            y,
            before,
            after,
            hits,
            weight: 1.0,
        }
    }

    #[test]
    fn a_change_needs_samples_and_a_visible_move() {
        let all = [
            p(0, 0, 50.0, 53.0, 40),
            p(1, 0, 50.0, 53.0, 5),   // too few samples
            p(2, 0, 50.0, 50.04, 40), // shows as the same number
            p(3, 0, 50.0, 48.0, 40),
        ];
        let c = changes(&all, 0.05);
        assert_eq!(
            c.iter().map(Proposal::cell).collect::<Vec<_>>(),
            [(0, 0), (3, 0)]
        );
    }

    #[test]
    fn changes_come_largest_first() {
        let all = [
            p(0, 0, 50.0, 51.0, 40),
            p(1, 0, 50.0, 46.0, 40),
            p(2, 0, 50.0, 52.0, 40),
        ];
        let order: Vec<_> = changes(&all, 0.05).iter().map(|c| c.x).collect();
        assert_eq!(order, [1, 2, 0]);
    }

    #[test]
    fn the_summary_keeps_the_largest_sign() {
        let all = [p(0, 0, 50.0, 51.0, 40), p(1, 0, 50.0, 46.0, 40)];
        let s = summary(&changes(&all, 0.05));
        assert_eq!(s.count, 2);
        assert!((s.mean_pct - (-3.0)).abs() < 1e-9);
        assert!((s.largest_pct - (-8.0)).abs() < 1e-9);
    }

    #[test]
    fn smoothing_evens_the_changes_not_the_values() {
        // Three in a row: +2, +8, +2 on different values.
        let all = [
            p(0, 0, 40.0, 42.0, 40),
            p(1, 0, 60.0, 68.0, 40),
            p(2, 0, 80.0, 82.0, 40),
        ];
        let s = smooth(&all);
        // The middle: (2·8 + 2 + 2) / 4 = 5.
        assert!((s[1].after - 65.0).abs() < 1e-9);
        // An end: (2·2 + 8) / 3 = 4.
        assert!((s[0].after - 44.0).abs() < 1e-9);
        assert_eq!(s[0].before, 40.0, "the values before stay");
    }

    #[test]
    fn a_lone_cell_and_a_thin_one_are_left_alone() {
        let all = [
            p(0, 0, 50.0, 55.0, 40),
            p(1, 0, 50.0, 40.0, 3),
            p(5, 5, 50.0, 52.0, 40),
        ];
        let s = smooth(&all);
        assert_eq!(s[0].after, 55.0, "its only neighbour has too few samples");
        assert_eq!(s[1].after, 40.0);
        assert_eq!(s[2].after, 52.0);
    }

    #[test]
    fn applying_puts_the_changes_in_and_skips_what_is_outside() {
        let mut values = vec![vec![1.0, 2.0], vec![3.0, 4.0]];
        let put = apply(&mut values, &[p(1, 0, 2.0, 9.0, 40), p(7, 7, 0.0, 1.0, 40)]);
        assert_eq!(put, 1);
        assert_eq!(values, vec![vec![1.0, 9.0], vec![3.0, 4.0]]);
    }
}
