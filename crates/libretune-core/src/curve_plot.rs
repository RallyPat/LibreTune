//! A curve's plot, the parts a UI needs to draw and edit one: the range its
//! axes show, the ticks along them, where a value lands on the plot and
//! which point a press grabs, and the value at a live X.
//!
//! Positions are fractions of the plot, 0.0 to 1.0, from the left and from
//! the bottom; the UI scales them to pixels.

/// The span an axis shows: from the INI's `xAxis` / `yAxis` (min, max) when
/// it gives a usable one, else the values' own range with a little room
/// around it (so the lowest and highest points are not on the frame).
pub fn axis_span(declared: Option<(f32, f32, f32)>, values: &[f64]) -> (f64, f64) {
    if let Some((lo, hi, _)) = declared {
        let (lo, hi) = (lo as f64, hi as f64);
        if lo.is_finite() && hi.is_finite() && hi > lo {
            return (lo, hi);
        }
    }
    let finite = values.iter().copied().filter(|v| v.is_finite());
    let lo = finite.clone().fold(f64::INFINITY, f64::min);
    let hi = finite.fold(f64::NEG_INFINITY, f64::max);
    if !lo.is_finite() {
        return (0.0, 1.0);
    }
    if hi - lo < 1e-9 {
        let pad = if lo.abs() < 1e-9 { 1.0 } else { lo.abs() * 0.1 };
        return (lo - pad, hi + pad);
    }
    let pad = (hi - lo) * 0.08;
    (lo - pad, hi + pad)
}

/// Round values from `lo` to `hi` to mark an axis with: about `wanted` of
/// them, a step of 1, 2 or 5 times a power of ten.
pub fn ticks(lo: f64, hi: f64, wanted: usize) -> Vec<f64> {
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater)
        || wanted == 0
        || !lo.is_finite()
        || !hi.is_finite()
    {
        return Vec::new();
    }
    let rough = (hi - lo) / wanted as f64;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * power)
        .find(|s| *s >= rough)
        .unwrap_or(10.0 * power);
    let mut at = (lo / step).ceil() * step;
    let mut out = Vec::new();
    while at <= hi + step * 1e-9 && out.len() < 100 {
        // -0 and float dust (0.30000000000000004) read badly as labels.
        let clean = (at / step).round() * step;
        out.push(if clean == 0.0 { 0.0 } else { clean });
        at += step;
    }
    out
}

/// [`ticks`] for an axis that ends on them: from the round value at or
/// below `lo` to the one at or above `hi`, so both ends are labelled and
/// everything in between fits. Empty when `hi` isn't above `lo`.
pub fn rounded_ticks(lo: f64, hi: f64, wanted: usize) -> Vec<f64> {
    let inner = ticks(lo, hi, wanted);
    let step = match inner.as_slice() {
        [a, b, ..] => b - a,
        _ if hi > lo => (hi - lo) / 2.0,
        _ => return Vec::new(),
    };
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    (0..=((hi - lo) / step).round() as usize)
        .map(|i| lo + step * i as f64)
        .map(|t| if t.abs() < step * 1e-6 { 0.0 } else { t })
        .collect()
}

/// Where `value` is along a span, as a fraction (not clamped).
pub fn fraction(value: f64, (lo, hi): (f64, f64)) -> f64 {
    if hi > lo {
        (value - lo) / (hi - lo)
    } else {
        0.5
    }
}

/// The value at fraction `f` along a span.
pub fn value_at(f: f64, (lo, hi): (f64, f64)) -> f64 {
    lo + f * (hi - lo)
}

/// The point a press at fraction `fx` across the plot grabs: the one
/// nearest along X.
pub fn nearest(x_bins: &[f64], span: (f64, f64), fx: f64) -> Option<usize> {
    x_bins
        .iter()
        .enumerate()
        .filter(|(_, x)| x.is_finite())
        .min_by(|(_, a), (_, b)| {
            let da = (fraction(**a, span) - fx).abs();
            let db = (fraction(**b, span) - fx).abs();
            da.total_cmp(&db)
        })
        .map(|(i, _)| i)
}

/// The curve's value at `x`, between its points (held flat past the ends,
/// as the ECU does).
pub fn value_at_x(x_bins: &[f64], y: &[f64], x: f64) -> Option<f64> {
    let at = crate::table_surface::bin_position(x_bins, x)?;
    let i = at.floor() as usize;
    let t = at - i as f64;
    let a = *y.get(i)?;
    Some(match y.get(i + 1) {
        Some(b) if t > 0.0 => a + (b - a) * t,
        _ => a,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_span_wins_when_it_is_usable() {
        assert_eq!(
            axis_span(Some((-40.0, 120.0, 10.0)), &[0.0, 50.0]),
            (-40.0, 120.0)
        );
        let (lo, hi) = axis_span(Some((5.0, 5.0, 1.0)), &[0.0, 100.0]);
        assert!(lo < 0.0 && hi > 100.0, "an empty declared span falls back");
        let (lo, hi) = axis_span(None, &[7.0, 7.0]);
        assert!(lo < 7.0 && hi > 7.0, "a flat curve still has room");
        assert_eq!(axis_span(None, &[]), (0.0, 1.0));
    }

    #[test]
    fn ticks_are_round_and_inside() {
        assert_eq!(
            ticks(0.0, 100.0, 5),
            vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]
        );
        assert_eq!(ticks(-40.0, 120.0, 4), vec![0.0, 50.0, 100.0]);
        assert_eq!(ticks(-40.0, 120.0, 8).len(), 9, "-40 to 120 by 20");
        let t: Vec<f64> = ticks(0.1, 0.7, 6)
            .iter()
            .map(|v| (v * 1e9).round() / 1e9)
            .collect();
        assert_eq!(t, vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7]);
        assert!(ticks(5.0, 5.0, 4).is_empty());
    }

    #[test]
    fn a_press_grabs_the_nearest_point_along_x() {
        let x = [0.0, 10.0, 20.0, 40.0];
        let span = (0.0, 40.0);
        assert_eq!(nearest(&x, span, 0.0), Some(0));
        assert_eq!(nearest(&x, span, 0.3), Some(1));
        assert_eq!(nearest(&x, span, 0.8), Some(3));
        assert_eq!(nearest(&[], span, 0.5), None);
    }

    #[test]
    fn the_live_value_is_between_points_and_flat_past_the_ends() {
        let x = [0.0, 10.0, 20.0];
        let y = [100.0, 50.0, 0.0];
        assert_eq!(value_at_x(&x, &y, 5.0), Some(75.0));
        assert_eq!(value_at_x(&x, &y, -5.0), Some(100.0));
        assert_eq!(value_at_x(&x, &y, 30.0), Some(0.0));
        assert_eq!(value_at_x(&x, &y, 20.0), Some(0.0));
        assert_eq!(fraction(value_at(0.25, (10.0, 30.0)), (10.0, 30.0)), 0.25);
    }
}
