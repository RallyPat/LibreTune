//! The connection metrics task: once a second it tells the UI how fast the
//! link to the ECU is moving bytes and packets.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::events::Event;
use crate::state::StreamStats;
use crate::Backend;

/// The `connection:metrics` payload.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionMetrics {
    pub tx_bps: f64,
    pub rx_bps: f64,
    pub tx_pkts_s: f64,
    pub rx_pkts_s: f64,
    pub tx_total: u64,
    pub rx_total: u64,
    pub timestamp_ms: i64,
    /// The realtime stream's counters, when the stream task isn't holding
    /// them at that moment. Left out of the payload when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamStats>,
}

/// The connection's cumulative byte and packet counters at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counters {
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub tx_packets: u64,
    pub rx_packets: u64,
}

/// Rates between two samples `dt` seconds apart. A counter that went
/// backwards (a new connection) counts as no traffic, not a negative rate.
pub fn rates(prev: Counters, now: Counters, dt: f64) -> (f64, f64, f64, f64) {
    if dt <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let rate = |a: u64, b: u64| b.saturating_sub(a) as f64 / dt;
    (
        rate(prev.tx_bytes, now.tx_bytes),
        rate(prev.rx_bytes, now.rx_bytes),
        rate(prev.tx_packets, now.tx_packets),
        rate(prev.rx_packets, now.rx_packets),
    )
}

impl Backend {
    /// Start sending [`Event::ConnectionMetrics`] once a second, unless the
    /// task already runs.
    pub async fn start_metrics_task(self: &Arc<Self>) {
        let mut guard = self.metrics_task.lock().await;
        if guard.is_some() {
            return;
        }
        let session = Arc::clone(self);
        *guard = Some(tokio::spawn(async move {
            let mut prev = Counters::default();
            let mut prev_ts = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let metrics = session.sample_metrics(&mut prev, &mut prev_ts).await;
                session.host.emit(Event::ConnectionMetrics(metrics));
            }
        }));
    }

    /// Stop the metrics task, if it runs.
    pub async fn stop_metrics_task(&self) {
        if let Some(handle) = self.metrics_task.lock().await.take() {
            handle.abort();
        }
    }

    /// One metrics sample: rates since `prev`, which it then updates.
    async fn sample_metrics(
        &self,
        prev: &mut Counters,
        prev_ts: &mut Instant,
    ) -> ConnectionMetrics {
        let now_counters = {
            let conn_guard = self.connection.lock().await;
            conn_guard.as_ref().map(|conn| {
                let (tx_bytes, rx_bytes, tx_packets, rx_packets) = conn.get_counters();
                Counters {
                    tx_bytes,
                    rx_bytes,
                    tx_packets,
                    rx_packets,
                }
            })
        };
        let now = Instant::now();
        let dt = now.duration_since(*prev_ts).as_secs_f64();
        *prev_ts = now;
        let timestamp_ms = chrono::Utc::now().timestamp_millis();

        match now_counters {
            Some(counters) => {
                let (tx_bps, rx_bps, tx_pkts_s, rx_pkts_s) = rates(*prev, counters, dt);
                *prev = counters;
                ConnectionMetrics {
                    tx_bps,
                    rx_bps,
                    tx_pkts_s,
                    rx_pkts_s,
                    tx_total: counters.tx_bytes,
                    rx_total: counters.rx_bytes,
                    timestamp_ms,
                    // try_lock: the stream task updates these every tick, and
                    // a sample is not worth waiting for it.
                    stream: self.stream_stats.try_lock().ok().map(|s| s.clone()),
                }
            }
            // Not connected: zeros, so the UI's meters drop to nothing.
            None => ConnectionMetrics {
                tx_bps: 0.0,
                rx_bps: 0.0,
                tx_pkts_s: 0.0,
                rx_pkts_s: 0.0,
                tx_total: 0,
                rx_total: 0,
                timestamp_ms,
                stream: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;

    fn counters(tx_bytes: u64, rx_bytes: u64, tx_packets: u64, rx_packets: u64) -> Counters {
        Counters {
            tx_bytes,
            rx_bytes,
            tx_packets,
            rx_packets,
        }
    }

    #[test]
    fn rates_are_the_growth_per_second() {
        let prev = counters(100, 1_000, 10, 20);
        let now = counters(300, 5_000, 14, 28);
        assert_eq!(rates(prev, now, 2.0), (100.0, 2_000.0, 2.0, 4.0));
    }

    #[test]
    fn a_counter_that_went_backwards_is_no_traffic() {
        // A new connection starts its counters again from zero.
        let prev = counters(500, 500, 50, 50);
        let now = counters(100, 700, 10, 60);
        assert_eq!(rates(prev, now, 1.0), (0.0, 200.0, 0.0, 10.0));
    }

    #[test]
    fn no_elapsed_time_gives_zero_rates_not_infinity() {
        let prev = counters(0, 0, 0, 0);
        let now = counters(10, 10, 1, 1);
        assert_eq!(rates(prev, now, 0.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(rates(prev, now, -1.0), (0.0, 0.0, 0.0, 0.0));
    }

    #[tokio::test]
    async fn a_disconnected_sample_is_all_zeros() {
        let session = Backend::for_test();
        let mut prev = counters(10, 10, 1, 1);
        let mut prev_ts = Instant::now();

        let m = session.sample_metrics(&mut prev, &mut prev_ts).await;

        assert_eq!(
            (m.tx_bps, m.rx_bps, m.tx_pkts_s, m.rx_pkts_s),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!((m.tx_total, m.rx_total), (0, 0));
        assert_eq!(m.stream, None);
        assert!(m.timestamp_ms > 0);
    }

    #[tokio::test]
    async fn a_connected_sample_counts_the_traffic_since_the_last() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(TEST_INI));
        connect_simulator(&session).await;
        session.stop_metrics_task().await;
        session.stream_stats.lock().await.ticks_total = 3;
        let mut prev = Counters::default();
        let mut prev_ts = Instant::now() - Duration::from_secs(1);

        let first = session.sample_metrics(&mut prev, &mut prev_ts).await;

        // The handshake's reply is the traffic so far.
        assert!(first.rx_total > 0, "{first:?}");
        assert!(first.rx_bps > 0.0 && first.rx_pkts_s > 0.0, "{first:?}");
        assert_eq!(
            prev,
            Counters {
                tx_bytes: first.tx_total,
                rx_bytes: first.rx_total,
                ..prev
            },
            "the sample becomes the next baseline"
        );
        assert_eq!(first.stream.map(|s| s.ticks_total), Some(3));

        ecu_page(&session, 0).await;
        let stats = session.stream_stats.lock().await;
        let second = session.sample_metrics(&mut prev, &mut prev_ts).await;
        drop(stats);

        assert!(second.rx_total > first.rx_total, "the page read is counted");
        assert_eq!(
            second.stream, None,
            "a busy stream counter is skipped, not waited for"
        );
    }

    #[tokio::test]
    async fn the_task_starts_once_sends_metrics_and_stops() {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));

        session.start_metrics_task().await;
        let id = session.metrics_task.lock().await.as_ref().unwrap().id();
        session.start_metrics_task().await;
        assert_eq!(
            session.metrics_task.lock().await.as_ref().unwrap().id(),
            id,
            "a second start keeps the running task"
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while !host
            .events()
            .iter()
            .any(|e| matches!(e, Event::ConnectionMetrics(_)))
        {
            assert!(Instant::now() < deadline, "no metrics within 5 s");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        session.stop_metrics_task().await;
        assert!(session.metrics_task.lock().await.is_none());
        let sent = host.events().len();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        assert_eq!(host.events().len(), sent, "a stopped task sends nothing");
    }
}
