//! Keeping a steady rate out of a stream of readings.

use std::time::Duration;

/// Picks which readings to keep so that one is kept every `period`.
///
/// Readings never come exactly on time. Asking for "at least a period since
/// the last" drops one that is a hair early, and the next is then a whole
/// period late: a 20 Hz log of a 20 Hz stream lost samples that way. Here
/// each is measured against a schedule instead, and may be early by half
/// the time between readings (no later one is nearer).
#[derive(Debug, Clone)]
pub struct Pacer {
    period: Duration,
    /// When the next is due; `None` before the first.
    due: Option<Duration>,
    last: Option<Duration>,
    /// The usual time between readings.
    gap: Option<Duration>,
}

impl Pacer {
    pub fn new(period: Duration) -> Self {
        Self {
            period,
            due: None,
            last: None,
            gap: None,
        }
    }

    pub fn period(&self) -> Duration {
        self.period
    }

    /// Whether to keep the reading that came at `now`.
    pub fn take(&mut self, now: Duration) -> bool {
        if let Some(last) = self.last {
            let gap = now.saturating_sub(last);
            self.gap = Some(self.gap.map_or(gap, |g| (g * 7 + gap) / 8));
        }
        self.last = Some(now);
        let Some(due) = self.due else {
            self.due = Some(now + self.period);
            return true;
        };
        let slack = self.gap.unwrap_or(self.period).min(self.period) / 2;
        if now + slack < due {
            return false;
        }
        // Later by a whole reading (a stall, or a stream slower than the rate): on
        // from here, with no burst to catch up.
        let from = if now > due + slack * 2 { now } else { due };
        self.due = Some(from + self.period);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Pacer;
    use std::time::Duration;

    /// Readings every `every` ms for a minute, each up to `jitter` ms late.
    fn arrivals(every: f64, jitter: f64) -> Vec<Duration> {
        let mut x = 7u64;
        (0..(60_000.0 / every) as u64)
            .map(|k| {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let late = (x >> 40) as f64 / (1u64 << 24) as f64 * jitter;
                Duration::from_secs_f64((k as f64 * every + late) / 1000.0)
            })
            .collect()
    }

    fn kept(rate: f64, readings: &[Duration]) -> Vec<Duration> {
        let mut pace = Pacer::new(Duration::from_secs_f64(1.0 / rate));
        readings.iter().copied().filter(|t| pace.take(*t)).collect()
    }

    #[test]
    fn a_rate_equal_to_the_streams_keeps_every_reading() {
        for (rate, every) in [(20.0, 50.0), (10.0, 100.0), (100.0, 10.0), (50.0, 20.0)] {
            let readings = arrivals(every, every * 0.4);
            assert_eq!(kept(rate, &readings).len(), readings.len(), "{rate} Hz");
        }
    }

    #[test]
    fn every_rate_is_held_or_the_streams_when_that_is_slower() {
        for every in [10.0, 20.0, 50.0, 100.0] {
            let readings = arrivals(every, every * 0.3);
            for rate in [1.0, 2.5, 5.0, 10.0, 13.0, 19.0, 20.0, 30.0, 50.0, 100.0] {
                let want = 60.0 * f64::min(rate, 1000.0 / every);
                let got = kept(rate, &readings);
                assert!(
                    (got.len() as f64 - want).abs() <= want * 0.02 + 1.0,
                    "{rate} Hz from a reading each {every} ms: {} not {want}",
                    got.len()
                );
                let most = got.windows(2).map(|w| w[1] - w[0]).max().unwrap();
                let period = Duration::from_secs_f64((1.0 / rate).max(every / 1000.0));
                assert!(
                    most <= period + Duration::from_secs_f64(every * 1.3 / 1000.0),
                    "{rate} Hz from {every} ms: a hole of {most:?}"
                );
            }
        }
    }

    #[test]
    fn a_stall_is_not_followed_by_a_burst() {
        let ms = Duration::from_millis;
        let mut pace = Pacer::new(ms(50));
        for k in 0..20 {
            assert!(pace.take(ms(k * 50)));
        }
        // Two seconds of nothing, then readings all at once.
        assert!(pace.take(ms(3000)));
        assert!(!pace.take(ms(3001)));
        assert!(!pace.take(ms(3010)));
        assert!(pace.take(ms(3050)));
        assert!(pace.take(ms(3100)));
    }
}
