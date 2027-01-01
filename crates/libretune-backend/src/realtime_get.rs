//! One-shot realtime read.

use crate::realtime_stream::apply_channel_aliases;
use crate::{Backend, BackendResult};
use std::collections::HashMap;
use std::sync::Arc;

impl Backend {
    /// Read the ECU's current frame once: raw channels, computed channels and
    /// the canonical aliases (RPM, MAP, ...). Gauges, the status bar, table
    /// highlighting and the AI assistant's realtime snapshot use it.
    pub async fn get_realtime_data(&self) -> BackendResult<HashMap<String, f64>> {
        // Use cached output channels to avoid expensive cloning.
        // IMPORTANT: acquire each lock independently to avoid deadlocks.
        let (channels_arc, endianness) = {
            let cached: Option<Arc<HashMap<String, libretune_core::ini::OutputChannel>>>;
            {
                let channels_cache_guard = self.cached_output_channels.lock().await;
                cached = channels_cache_guard.as_ref().map(Arc::clone);
            } // cached_output_channels lock released

            let def_guard = self.definition.lock().await;
            if let Some(channels) = cached {
                let endianness = def_guard
                    .as_ref()
                    .map(|d| d.endianness)
                    .unwrap_or(libretune_core::ini::Endianness::Little);
                (channels, endianness)
            } else if let Some(def) = &*def_guard {
                (Arc::new(def.output_channels.clone()), def.endianness)
            } else {
                return Err("Connection or definition missing".into());
            }
        };

        // Now lock connection only for I/O
        let raw_data = {
            let mut conn_guard = self.connection.lock().await;
            let conn = match conn_guard.as_mut() {
                Some(c) => c,
                None => return Err("Connection or definition missing".into()),
            };
            conn.get_realtime_data().map_err(|e| e.to_string())?
        };

        // Use Evaluator if available, otherwise fallback (should exist if INI loaded)
        let evaluator_guard = self.evaluator.lock().await;

        let data = if let Some(evaluator) = &*evaluator_guard {
            let def_guard = self.definition.lock().await;
            if let Some(def) = &*def_guard {
                evaluator.process(&raw_data, def)
            } else {
                // Fallback if definition locking fails
                return Err("Definition missing during evaluation".into());
            }
        } else {
            // Fallback: Manual parsing (basic channels only) if Evaluator not available
            let mut results = HashMap::new();

            // First pass: Parse all raw channels
            for (name, channel) in channels_arc.iter() {
                if !channel.is_computed() {
                    if let Some(val) = channel.parse(&raw_data, endianness) {
                        results.insert(name.clone(), val);
                    }
                }
            }

            results
        };

        let mut data = data;
        apply_channel_aliases(&mut data);

        Ok(data)
    }

    /// The engine speed if the connected ECU says it is turning. `None` with
    /// the engine stopped, and without an ECU or live data to ask.
    pub(crate) async fn turning_rpm(&self) -> Option<f64> {
        let snapshot = self.get_realtime_data().await.ok()?;
        snapshot
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("rpm"))
            .map(|(_, v)| *v)
            .filter(|rpm| *rpm > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{connect_simulator, parse, stream_session, INI_SYMBOLS, STREAM_INI};
    use crate::Backend;
    use libretune_core::simulator::EngineMode;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn reading_needs_a_definition_and_a_connection() {
        let _symbols = INI_SYMBOLS.lock().await;
        let err = Backend::for_test().get_realtime_data().await.unwrap_err();
        assert_eq!(err.to_string(), "Connection or definition missing");

        let (session, _host, _dir) = stream_session().await;
        let err = session.get_realtime_data().await.unwrap_err();
        assert_eq!(err.to_string(), "Connection or definition missing");
    }

    #[tokio::test]
    async fn a_read_evaluates_computed_channels_and_adds_aliases() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        simulator.set_mode(EngineMode::Idle);
        simulator.tick_engine(Duration::from_secs(2));

        let data = session.get_realtime_data().await.unwrap();
        let rpm = data["rpm"];
        assert!(rpm > 0.0);
        assert_eq!(data["rpmDoubled"], rpm * 2.0);
        assert!(data.contains_key("map"));
    }

    /// Without the evaluator (a definition set directly, not through
    /// `load_ini`) the read falls back to the raw channels.
    #[tokio::test]
    async fn without_an_evaluator_a_read_returns_the_raw_channels() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(STREAM_INI));
        let simulator = connect_simulator(&session).await;
        simulator.set_mode(EngineMode::Idle);
        simulator.tick_engine(Duration::from_secs(2));

        let data = session.get_realtime_data().await.unwrap();
        assert!(data["rpm"] > 0.0);
        assert!(!data.contains_key("rpmDoubled"));
    }

    #[tokio::test]
    async fn a_failed_read_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = stream_session().await;
        let simulator = connect_simulator(&session).await;
        simulator.set_link_dropped(true);
        assert!(session.get_realtime_data().await.is_err());
    }
}
