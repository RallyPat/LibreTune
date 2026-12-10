//! Adaptive timing: tuning the connection's read timeouts to how fast the
//! ECU actually answers.

use crate::{Backend, BackendResult};
use libretune_core::ini::AdaptiveTimingConfig;
use serde::Serialize;

/// Response for adaptive timing stats
#[derive(Serialize)]
pub struct AdaptiveTimingStats {
    pub enabled: bool,
    pub avg_response_ms: Option<f64>,
    pub sample_count: usize,
    pub current_timeout_ms: Option<u64>,
}

impl Backend {
    /// Enable adaptive timing (experimental feature that dynamically adjusts communication speed)
    pub async fn enable_adaptive_timing(
        &self,
        multiplier: Option<f32>,
        min_timeout_ms: Option<u32>,
        max_timeout_ms: Option<u32>,
    ) -> BackendResult<AdaptiveTimingStats> {
        let mut guard = self.connection.lock().await;
        let conn = guard.as_mut().ok_or("Not connected to ECU")?;

        let config = AdaptiveTimingConfig {
            enabled: true,
            multiplier: multiplier.unwrap_or(2.5),
            min_timeout_ms: min_timeout_ms.unwrap_or(10),
            max_timeout_ms: max_timeout_ms.unwrap_or(500),
            sample_count: 20,
        };

        conn.enable_adaptive_timing(Some(config));

        Ok(AdaptiveTimingStats {
            enabled: true,
            avg_response_ms: None,
            sample_count: 0,
            current_timeout_ms: None,
        })
    }

    /// Disable adaptive timing (return to INI-specified timing)
    pub async fn disable_adaptive_timing(&self) -> BackendResult<()> {
        let mut guard = self.connection.lock().await;
        let conn = guard.as_mut().ok_or("Not connected to ECU")?;

        conn.disable_adaptive_timing();
        Ok(())
    }

    /// Get adaptive timing statistics
    pub async fn get_adaptive_timing_stats(&self) -> BackendResult<AdaptiveTimingStats> {
        let guard = self.connection.lock().await;
        let conn = guard.as_ref().ok_or("Not connected to ECU")?;

        let enabled = conn.is_adaptive_timing_enabled();
        let stats = conn.adaptive_timing_stats();

        Ok(AdaptiveTimingStats {
            enabled,
            avg_response_ms: stats
                .as_ref()
                .map(|(avg, _)| avg.as_micros() as f64 / 1000.0),
            sample_count: stats.as_ref().map(|(_, count)| *count).unwrap_or(0),
            current_timeout_ms: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, parse, INI_SYMBOLS, TEST_INI};
    use std::sync::Arc;

    #[tokio::test]
    async fn adaptive_timing_needs_a_connection() {
        let session = Backend::for_test();
        for err in [
            session
                .enable_adaptive_timing(None, None, None)
                .await
                .err()
                .map(|e| e.to_string()),
            session
                .disable_adaptive_timing()
                .await
                .err()
                .map(|e| e.to_string()),
            session
                .get_adaptive_timing_stats()
                .await
                .err()
                .map(|e| e.to_string()),
        ] {
            assert_eq!(err.as_deref(), Some("Not connected to ECU"));
        }
    }

    #[tokio::test]
    async fn adaptive_timing_is_switched_on_and_off_on_the_connection() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(TEST_INI));
        connect_simulator(&session).await;
        assert!(!session.get_adaptive_timing_stats().await.unwrap().enabled);

        let enabled = session
            .enable_adaptive_timing(Some(3.0), Some(20), Some(400))
            .await
            .unwrap();
        assert!(enabled.enabled);
        assert_eq!((enabled.sample_count, enabled.avg_response_ms), (0, None));
        assert!(
            session
                .connection
                .lock()
                .await
                .as_ref()
                .unwrap()
                .is_adaptive_timing_enabled(),
            "the connection itself is switched over"
        );
        assert!(session.get_adaptive_timing_stats().await.unwrap().enabled);

        session.disable_adaptive_timing().await.unwrap();
        let stats = session.get_adaptive_timing_stats().await.unwrap();
        assert!(!stats.enabled);
        assert_eq!(stats.sample_count, 0);
    }
}
