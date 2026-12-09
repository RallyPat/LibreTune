//! The connection metrics task: once a second it tells the UI how fast the
//! link to the ECU is moving bytes and packets.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::events::Event;
use crate::state::StreamStats;
use crate::Session;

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

impl Session {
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
