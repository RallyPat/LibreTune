//! Single realtime read diagnostic command.

use crate::{Backend, BackendResult};

impl Backend {
    /// Retrieves current realtime data from the ECU.
    ///
    /// Diagnostic: perform a single realtime read and return raw + parsed info
    pub async fn debug_single_realtime_read(&self) -> BackendResult<String> {
        let mut report = String::new();

        // 1) Check definition
        {
            let def_guard = self.definition.lock().await;
            if let Some(def) = &*def_guard {
                report.push_str(&format!("INI loaded: sig={}\n", def.signature));
                report.push_str(&format!(
                    "output_channels count: {}\n",
                    def.output_channels.len()
                ));
                report.push_str(&format!(
                    "och_get_command: {:?}\n",
                    def.protocol.och_get_command
                ));
                report.push_str(&format!(
                    "och_block_size: {}\n",
                    def.protocol.och_block_size
                ));
                report.push_str(&format!(
                    "message_envelope: {:?}\n",
                    def.protocol.message_envelope_format
                ));
                report.push_str(&format!("endianness: {:?}\n", def.endianness));
            } else {
                return Ok("ERROR: No definition loaded".to_string());
            }
        }

        // 2) Check connection
        {
            let mut conn_guard = self.connection.lock().await;
            if let Some(conn) = conn_guard.as_mut() {
                report.push_str(&format!(
                    "Connected: sig={:?}, modern={}\n",
                    conn.signature(),
                    conn.is_modern_protocol()
                ));

                // 3) Try to read realtime data
                match conn.get_realtime_data() {
                    Ok(raw) => {
                        report.push_str(&format!("Raw data: {} bytes\n", raw.len()));
                        if raw.len() >= 8 {
                            report.push_str(&format!("First 8 bytes: {:02x?}\n", &raw[..8]));
                        }
                    }
                    Err(e) => {
                        report.push_str(&format!("get_realtime_data ERROR: {:?}\n", e));
                    }
                }
            } else {
                report.push_str("ERROR: No connection\n");
            }
        }

        // 4) Check streaming task
        {
            let task_guard = self.streaming_task.lock().await;
            report.push_str(&format!(
                "Streaming task active: {}\n",
                task_guard.is_some()
            ));
        }

        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{connect_simulator, stream_session, INI_SYMBOLS};
    use crate::Backend;

    #[tokio::test]
    async fn without_a_definition_the_report_says_so() {
        let report = Backend::for_test()
            .debug_single_realtime_read()
            .await
            .unwrap();
        assert_eq!(report, "ERROR: No definition loaded");
    }

    #[tokio::test]
    async fn the_report_covers_the_definition_connection_and_stream() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = stream_session().await;

        let report = session.debug_single_realtime_read().await.unwrap();
        assert!(report.contains("INI loaded: sig=stream test 1"), "{report}");
        assert!(report.contains("output_channels count: 6"), "{report}");
        assert!(report.contains("ERROR: No connection"), "{report}");
        assert!(report.contains("Streaming task active: false"), "{report}");

        let simulator = connect_simulator(&session).await;
        let report = session.debug_single_realtime_read().await.unwrap();
        assert!(
            report.contains("Connected: sig=Some(\"stream test 1\")"),
            "{report}"
        );
        assert!(report.contains("Raw data: 16 bytes"), "{report}");
        assert!(report.contains("First 8 bytes:"), "{report}");

        simulator.set_link_dropped(true);
        let report = session.debug_single_realtime_read().await.unwrap();
        assert!(report.contains("get_realtime_data ERROR"), "{report}");
    }
}
