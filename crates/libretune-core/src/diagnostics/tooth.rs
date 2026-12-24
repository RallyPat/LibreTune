//! A tooth log read: how fast, how even, where the missing tooth falls,
//! and which teeth don't fit.
//!
//! Each record is one tooth's time: from one edge of the crank wheel to the
//! next. On a missing-tooth wheel (36−1) the time across the gap is about
//! twice a tooth's, which is how the ECU finds its place, and how this
//! finds the revolutions. A tooth far off its neighbours (an extra edge from
//! noise splits one tooth in two) is "odd", and a revolution with the wrong
//! number of teeth is what loses sync.

/// The crank wheel: its tooth positions and how many are missing
/// (`36 − 1`: 36 and 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wheel {
    pub teeth: u32,
    pub missing: u32,
}

impl Wheel {
    /// The teeth that are there, so the times one revolution has.
    pub fn per_rev(&self) -> usize {
        self.teeth.saturating_sub(self.missing).max(1) as usize
    }
}

/// A gap is a time at least this many times its neighbours'.
const GAP_RATIO: f64 = 1.5;
/// An odd tooth is more than this far (as a share) from its neighbours.
const ODD_SHARE: f64 = 0.3;
/// Neighbours each side a tooth is weighed against.
const AROUND: usize = 4;

/// Where a tooth falls: its revolution (counted from 1 at the first gap)
/// and its number in it (1 after the gap; the gap itself is the last).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub rev: usize,
    pub tooth: usize,
}

/// A revolution, from the tooth after a gap to the gap that ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rev {
    /// Index of its first tooth.
    pub start: usize,
    /// Its times, the gap's included.
    pub teeth: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToothSummary {
    pub teeth: usize,
    pub duration_s: f64,
    pub rpm: Option<f64>,
    /// Over the teeth that are neither gaps nor odd.
    pub mean_us: f64,
    /// Their spread: standard deviation over the mean, in percent.
    pub variability_pct: f64,
    /// Over every tooth but the gaps.
    pub shortest_us: f64,
    pub longest_us: f64,
    /// The gaps' mean time, and its ratio to the teeth either side.
    pub gap_us: Option<f64>,
    pub gap_ratio: Option<f64>,
    /// The indexes of the gaps and of the odd teeth.
    pub gaps: Vec<usize>,
    pub odd: Vec<usize>,
    /// Whole revolutions (from a gap to the next).
    pub revs: Vec<Rev>,
    /// The teeth a revolution has most often.
    pub usual_per_rev: Option<usize>,
    /// Each tooth's place, once the first gap has been seen.
    pub places: Vec<Option<Place>>,
}

impl ToothSummary {
    /// The revolutions with a count other than the wheel's (or the usual
    /// one, with no wheel given).
    pub fn wrong_revs(&self, wheel: Option<Wheel>) -> Vec<Rev> {
        let Some(want) = wheel.map(|w| w.per_rev()).or(self.usual_per_rev) else {
            return Vec::new();
        };
        self.revs
            .iter()
            .copied()
            .filter(|r| r.teeth != want)
            .collect()
    }

    /// The engine speed one tooth gives: its time stretched over the whole
    /// wheel (a gap covers its missing teeth too).
    pub fn tooth_rpm(&self, times: &[f64], i: usize, wheel: Option<Wheel>) -> Option<f64> {
        let t = *times.get(i)?;
        let positions = wheel.map(|w| w.teeth as usize).or(self
            .usual_per_rev
            .map(|n| n + usize::from(!self.gaps.is_empty())))?;
        let span = if self.gaps.binary_search(&i).is_ok() {
            wheel.map_or(2, |w| w.missing as usize + 1)
        } else {
            1
        };
        (t > 0.0).then_some(60e6 * span as f64 / (t * positions as f64))
    }

    /// How far a tooth is from its neighbours, as a share (−0.38: 38 %
    /// shorter).
    pub fn off_neighbours(&self, times: &[f64], i: usize) -> Option<f64> {
        let m = local_median(times, &self.gaps, i)?;
        Some(times[i] / m - 1.0)
    }
}

/// Read a tooth log: `times` in µs, one per tooth, in order.
pub fn summarise(times: &[f64], wheel: Option<Wheel>) -> ToothSummary {
    let n = times.len();
    if n == 0 {
        return ToothSummary::default();
    }
    let look_for_gaps = wheel.is_none_or(|w| w.missing > 0);
    let gaps: Vec<usize> = if look_for_gaps {
        (0..n)
            .filter(|&i| local_median(times, &[], i).is_some_and(|m| times[i] >= GAP_RATIO * m))
            .collect()
    } else {
        Vec::new()
    };
    let odd: Vec<usize> = (0..n)
        .filter(|i| gaps.binary_search(i).is_err())
        .filter(|&i| {
            local_median(times, &gaps, i).is_some_and(|m| (times[i] / m - 1.0).abs() > ODD_SHARE)
        })
        .collect();
    let even: Vec<f64> = (0..n)
        .filter(|i| gaps.binary_search(i).is_err() && odd.binary_search(i).is_err())
        .map(|i| times[i])
        .collect();
    let (mean_us, variability_pct) = if even.is_empty() {
        (0.0, 0.0)
    } else {
        let mean = even.iter().sum::<f64>() / even.len() as f64;
        let var = even.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / even.len() as f64;
        (
            mean,
            if mean > 0.0 {
                var.sqrt() / mean * 100.0
            } else {
                0.0
            },
        )
    };
    let not_gaps = (0..n)
        .filter(|i| gaps.binary_search(i).is_err())
        .map(|i| times[i]);
    let (shortest_us, longest_us) = not_gaps.fold((f64::INFINITY, 0.0f64), |(lo, hi), t| {
        (lo.min(t), hi.max(t))
    });
    let gap_us =
        (!gaps.is_empty()).then(|| gaps.iter().map(|&i| times[i]).sum::<f64>() / gaps.len() as f64);
    let gap_ratio = gap_us
        .zip((!gaps.is_empty()).then(|| {
            gaps.iter()
                .filter_map(|&g| local_median(times, &gaps, g))
                .sum::<f64>()
                / gaps.len() as f64
        }))
        .and_then(|(g, m)| (m > 0.0).then_some(g / m));

    let revs: Vec<Rev> = gaps
        .windows(2)
        .map(|w| Rev {
            start: w[0] + 1,
            teeth: w[1] - w[0],
        })
        .collect();
    let mut counts = std::collections::BTreeMap::<usize, usize>::new();
    for r in &revs {
        *counts.entry(r.teeth).or_default() += 1;
    }
    let usual_per_rev = counts
        .into_iter()
        .max_by_key(|&(teeth, times)| (times, teeth))
        .map(|(teeth, _)| teeth);

    let mut places = vec![None; n];
    if let Some(&first) = gaps.first() {
        let (mut rev, mut tooth) = (1, 0);
        for (i, place) in places.iter_mut().enumerate().skip(first + 1) {
            tooth += 1;
            *place = Some(Place { rev, tooth });
            if gaps.binary_search(&i).is_ok() {
                rev += 1;
                tooth = 0;
            }
        }
    }

    let total_us: f64 = times.iter().sum();
    let rpm = if revs.is_empty() {
        wheel
            .filter(|_| mean_us > 0.0)
            .map(|w| 60e6 / (mean_us * w.teeth as f64))
    } else {
        let rev_us: f64 = revs
            .iter()
            .map(|r| times[r.start..r.start + r.teeth].iter().sum::<f64>())
            .sum::<f64>()
            / revs.len() as f64;
        (rev_us > 0.0).then_some(60e6 / rev_us)
    };

    ToothSummary {
        teeth: n,
        duration_s: total_us / 1e6,
        rpm,
        mean_us,
        variability_pct,
        shortest_us: if shortest_us.is_finite() {
            shortest_us
        } else {
            0.0
        },
        longest_us,
        gap_us,
        gap_ratio,
        gaps,
        odd,
        revs,
        usual_per_rev,
        places,
    }
}

/// The median of up to [`AROUND`] teeth each side of `i`, gaps left out.
fn local_median(times: &[f64], gaps: &[usize], i: usize) -> Option<f64> {
    let lo = i.saturating_sub(AROUND);
    let hi = (i + AROUND).min(times.len() - 1);
    let mut near: Vec<f64> = (lo..=hi)
        .filter(|&j| j != i && gaps.binary_search(&j).is_err())
        .map(|j| times[j])
        .filter(|t| *t > 0.0)
        .collect();
    if near.len() < 2 {
        return None;
    }
    near.sort_by(f64::total_cmp);
    let mid = near.len() / 2;
    Some(if near.len().is_multiple_of(2) {
        (near[mid - 1] + near[mid]) / 2.0
    } else {
        near[mid]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHEEL: Wheel = Wheel {
        teeth: 36,
        missing: 1,
    };

    /// `revs` revolutions of a 36−1 wheel at 2000 µs a tooth, starting
    /// part-way through one (10 teeth before the first gap).
    fn log(revs: usize) -> Vec<f64> {
        let mut t = vec![2000.0; 10];
        for _ in 0..revs {
            t.push(4000.0);
            t.extend(std::iter::repeat_n(2000.0, 34));
        }
        t.push(4000.0);
        t
    }

    #[test]
    fn a_clean_wheel_reads_as_even_teeth_and_one_gap_a_rev() {
        let t = log(3);
        let s = summarise(&t, Some(WHEEL));
        assert_eq!(s.gaps, [10, 45, 80, 115]);
        assert!(s.odd.is_empty());
        assert_eq!(s.revs.len(), 3);
        assert_eq!(s.usual_per_rev, Some(35));
        assert!(s.wrong_revs(Some(WHEEL)).is_empty());
        assert_eq!(s.mean_us, 2000.0);
        assert_eq!(s.variability_pct, 0.0);
        assert_eq!(s.gap_us, Some(4000.0));
        assert_eq!(s.gap_ratio, Some(2.0));
        // 35 times making 72 000 µs a rev: 833 rpm.
        assert!((s.rpm.unwrap() - 60e6 / 72_000.0).abs() < 1e-9);
        assert!((s.tooth_rpm(&t, 20, Some(WHEEL)).unwrap() - 833.33).abs() < 0.01);
        assert!(
            (s.tooth_rpm(&t, 45, Some(WHEEL)).unwrap() - 833.33).abs() < 0.01,
            "a gap spans two"
        );
        assert_eq!(s.places[9], None, "before the first gap nothing is known");
        assert_eq!(s.places[11], Some(Place { rev: 1, tooth: 1 }));
        assert_eq!(s.places[45], Some(Place { rev: 1, tooth: 35 }));
        assert_eq!(s.places[46], Some(Place { rev: 2, tooth: 1 }));
        assert_eq!(s.teeth, t.len());
    }

    #[test]
    fn a_split_tooth_is_odd_and_its_rev_has_one_too_many() {
        let mut t = log(3);
        // An extra edge in rev 2's 18th tooth.
        let i = 45 + 18;
        t.splice(i..=i, [1240.0, 760.0]);
        let s = summarise(&t, Some(WHEEL));
        assert_eq!(s.odd, [i, i + 1]);
        assert_eq!(
            s.wrong_revs(Some(WHEEL)),
            [Rev {
                start: 46,
                teeth: 36
            }]
        );
        assert_eq!(s.shortest_us, 760.0);
        assert_eq!(s.mean_us, 2000.0, "the odd teeth are left out");
        assert!((s.off_neighbours(&t, i).unwrap() + 0.38).abs() < 1e-9);
        assert_eq!(s.places[i], Some(Place { rev: 2, tooth: 18 }));
    }

    #[test]
    fn no_wheel_given_still_finds_the_gaps_and_a_wheel_without_one_has_none() {
        let t = log(2);
        let s = summarise(&t, None);
        assert_eq!(s.revs.len(), 2);
        assert!((s.tooth_rpm(&t, 20, None).unwrap() - 833.33).abs() < 0.01);
        let even = vec![1000.0; 50];
        let s = summarise(
            &even,
            Some(Wheel {
                teeth: 24,
                missing: 0,
            }),
        );
        assert!(s.gaps.is_empty() && s.revs.is_empty());
        assert!((s.rpm.unwrap() - 2500.0).abs() < 1e-9, "60e6 / (1000 × 24)");
        assert_eq!(summarise(&[], None), ToothSummary::default());
    }
}
