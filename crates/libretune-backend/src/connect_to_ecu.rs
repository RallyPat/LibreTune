//! Connecting to an ECU: the handshake, the signature check against the
//! loaded INI, and installing the connection in the session.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use libretune_core::ini::EcuType;
use libretune_core::protocol::{
    Connection, ConnectionConfig, ConnectionType, ProtocolError, DEFAULT_BAUD_RATE,
};

use crate::connection::parse_runtime_packet_mode;
use crate::events::Event;
use crate::signature::{
    call_connection_factory_and_build_result, compare_signatures_with_prefix,
    find_matching_inis_internal,
};
use crate::types::{ConnectResult, SignatureMatchType, SignatureMismatchInfo};
use crate::{Backend, BackendResult};

/// How long the handshake may take before the connect gives up. Long, to
/// allow for USB latency and bootloaders that settle slowly.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// The connection settings the UI asked for. A baud rate of 0 means the
/// default; an unknown runtime packet mode means `Auto`.
#[allow(clippy::too_many_arguments)]
pub fn connection_config(
    port_name: String,
    baud_rate: u32,
    timeout_ms: Option<u64>,
    runtime_packet_mode: Option<String>,
    connection_type: Option<String>,
    tcp_host: Option<String>,
    tcp_port: Option<u16>,
) -> ConnectionConfig {
    let connection_type = match connection_type.as_deref() {
        Some(t) if t.eq_ignore_ascii_case("tcp") => ConnectionType::Tcp,
        _ => ConnectionType::Serial,
    };
    let mut config = ConnectionConfig {
        connection_type,
        port_name,
        tcp_host,
        tcp_port,
        ..Default::default()
    };
    if let Some(mode) = runtime_packet_mode {
        config.runtime_packet_mode = parse_runtime_packet_mode(&mode);
    }
    if baud_rate == 0 {
        tracing::warn!("connect_to_ecu: received baud_rate 0, defaulting to {DEFAULT_BAUD_RATE}");
        config.baud_rate = DEFAULT_BAUD_RATE;
    } else {
        config.baud_rate = baud_rate;
    }
    if let Some(t) = timeout_ms {
        config.timeout_ms = t;
    }
    config
}

impl Backend {
    /// Connect to the ECU on the port or TCP address given, and start the
    /// metrics task. The result carries the ECU's signature and, when it
    /// differs from the loaded INI's, the INIs that match it better.
    #[allow(clippy::too_many_arguments)]
    pub async fn connect_to_ecu(
        self: &Arc<Self>,
        port_name: String,
        baud_rate: u32,
        timeout_ms: Option<u64>,
        runtime_packet_mode: Option<String>,
        connection_type: Option<String>,
        tcp_host: Option<String>,
        tcp_port: Option<u16>,
    ) -> BackendResult<ConnectResult> {
        let config = connection_config(
            port_name,
            baud_rate,
            timeout_ms,
            runtime_packet_mode,
            connection_type,
            tcp_host,
            tcp_port,
        );
        self.connect_with(config, |conn| conn.connect()).await
    }

    /// Connect with `config`, letting `open` reach the ECU and handshake:
    /// [`Backend::connect_to_ecu`] opens the configured port, tests pass the
    /// in-process simulator's channel.
    ///
    /// `open` runs on its own OS thread, because the handshake blocks; a
    /// panic in it comes back as an error. A disconnect that happens while
    /// it runs wins: the new connection is dropped, not installed.
    pub async fn connect_with<F>(
        self: &Arc<Self>,
        config: ConnectionConfig,
        open: F,
    ) -> BackendResult<ConnectResult>
    where
        F: FnOnce(&mut Connection) -> Result<(), ProtocolError> + Send + 'static,
    {
        tracing::info!(
            "connect_to_ecu: type={:?} port='{}' baud={} tcp={:?}:{:?} timeout_ms={}",
            config.connection_type,
            config.port_name,
            config.baud_rate,
            config.tcp_host,
            config.tcp_port,
            config.timeout_ms
        );

        // The definition read again below, the tune's pages and their cache go
        // together: no save in between.
        let switch = self.project_switch.lock().await;

        // Held until the new connection is installed, so a demo-mode
        // transition cannot slip its simulator in between the handshake and
        // the store, or tear this connection down having already decided
        // demo mode was off.
        let _transition = self.connection_transition.lock().await;
        let generation = self.connection_generation.load(Ordering::SeqCst);

        let has_factory = self.connection_factory.lock().await.is_some();

        // Re-read the project INI before reading protocol settings, so an
        // on-disk edit (the classic one: uncommenting
        // `messageEnvelopeFormat` to move a Speeduino onto the CRC protocol)
        // is picked up on reconnect instead of only after a restart. A bad
        // edit just logs and leaves the cached definition in place.
        //
        // The open project's own INI, not `last_ini_path`: that setting is
        // whichever INI was last loaded by hand, and opening a project
        // doesn't change it, so after switching projects it named another
        // project's definition and the connect loaded that one.
        if !has_factory {
            if let Some(ini_path) = self.project_ini_path().await {
                if let Err(e) = self.load_ini(ini_path).await {
                    tracing::warn!(
                        "connect_to_ecu: INI re-read failed ({e}); using cached definition"
                    );
                }
            }
        }

        // The handshake can take long, and changes nothing a save reads.
        drop(switch);

        // The test seam: a factory produces a signature without any port.
        if has_factory {
            let result = call_connection_factory_and_build_result(self, config).await?;
            self.start_metrics_task().await;
            return Ok(result);
        }

        let (protocol, endianness, ecu_type, expected_signature, expected_prefix) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref();
            (
                def.map(|d| d.protocol.clone()),
                def.map(|d| d.endianness).unwrap_or_default(),
                // Drives conservative runtime-command selection (Issue #71):
                // Speeduino/MS2/MS3 stay on Burst in Auto mode.
                def.map(|d| d.ecu_type).unwrap_or(EcuType::Unknown),
                def.map(|d| d.signature.clone()),
                def.and_then(|d| d.signature_prefix.clone()),
            )
        };

        let log_port = config.port_name.clone();
        let log_baud = config.baud_rate;
        let log_timeout = config.timeout_ms;

        let conn = match handshake_on_thread(config, protocol, endianness, ecu_type, open).await {
            Ok(conn) => conn,
            Err(e) => {
                tracing::error!(
                    "connect_to_ecu failed: {e} (port='{log_port}' baud={log_baud} timeout_ms={log_timeout})"
                );
                return Err(e.into());
            }
        };

        let signature = conn.signature().unwrap_or("Unknown").to_string();
        let mismatch_info = match expected_signature {
            Some(expected) => {
                self.signature_mismatch(&signature, expected, expected_prefix)
                    .await
            }
            None => None,
        };

        // Issue #71: keep the cancel handle outside the connection mutex, so
        // `disconnect_ecu` can interrupt a blocking read without first
        // waiting for the very lock that read is holding.
        crate::state::set_ecu_cancel_handle(conn.cancel_handle());

        {
            let mut guard = self.connection.lock().await;
            // A disconnect that ran past the transition budget while we were
            // handshaking wins: installing now would leave the ECU connected
            // after the user's disconnect reported success.
            if self.connection_generation.load(Ordering::SeqCst) != generation {
                let mut conn = conn;
                conn.disconnect();
                return Err("Connection was cancelled by a disconnect".into());
            }
            *guard = Some(conn);
        }

        self.start_metrics_task().await;

        Ok(ConnectResult {
            signature,
            mismatch_info,
        })
    }

    /// The open project's INI file, if a project is open.
    pub(crate) async fn project_ini_path(&self) -> Option<String> {
        self.current_project
            .lock()
            .await
            .as_ref()
            .map(|p| p.ini_path().to_string_lossy().into_owned())
    }

    /// When `signature` doesn't exactly match the INI's: what to tell the
    /// user, also sent as [`Event::SignatureMismatch`].
    async fn signature_mismatch(
        &self,
        signature: &str,
        expected: String,
        expected_prefix: Option<String>,
    ) -> Option<SignatureMismatchInfo> {
        let match_type =
            compare_signatures_with_prefix(signature, &expected, expected_prefix.as_deref());
        if match_type == SignatureMatchType::Exact {
            return None;
        }
        tracing::warn!(
            "ECU signature '{signature}' {} INI signature '{expected}'",
            if match_type == SignatureMatchType::Partial {
                "partially matches"
            } else {
                "does not match"
            },
        );
        let info = SignatureMismatchInfo {
            ecu_signature: signature.to_string(),
            ini_signature: expected,
            match_type,
            current_ini_path: match self.project_ini_path().await {
                Some(path) => Some(path),
                None => self.load_settings().last_ini_path,
            },
            matching_inis: find_matching_inis_internal(self, signature).await,
        };
        self.host.emit(Event::SignatureMismatch(info.clone()));
        Some(info)
    }
}

/// Build the connection and run `open` on a dedicated OS thread (not Tokio's
/// blocking pool), waiting at most [`HANDSHAKE_TIMEOUT`].
pub(crate) async fn handshake_on_thread<F>(
    config: ConnectionConfig,
    protocol: Option<libretune_core::ini::ProtocolSettings>,
    endianness: libretune_core::ini::Endianness,
    ecu_type: EcuType,
    open: F,
) -> Result<Connection, String>
where
    F: FnOnce(&mut Connection) -> Result<(), ProtocolError> + Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut conn = match protocol {
                Some(protocol) => Connection::with_protocol(config, protocol, endianness),
                None => Connection::new(config),
            };
            conn.set_ecu_type(ecu_type);
            open(&mut conn).map(|()| conn).map_err(|e| e.to_string())
        }));
        let _ = tx.send(result.unwrap_or_else(|panic| {
            let message = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            Err(format!("Connection thread panicked: {message}"))
        }));
    });

    match tokio::time::timeout(HANDSHAKE_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("Connection thread crashed or disconnected".to_string()),
        Err(_) => Err(format!(
            "Connection timed out after {} seconds",
            HANDSHAKE_TIMEOUT.as_secs()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;
    use libretune_core::protocol::ConnectionState;
    use libretune_core::simulator::EcuSimulator;

    /// A session with the test INI loaded and no project.
    async fn session() -> (Arc<Backend>, Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        *session.definition.lock().await = Some(parse(TEST_INI));
        (session, host)
    }

    /// Connect over a simulator of `def` (which may differ from the
    /// session's), and return what the connect returned.
    async fn connect_to(
        session: &Arc<Backend>,
        def: &libretune_core::ini::EcuDefinition,
    ) -> BackendResult<ConnectResult> {
        let channel = EcuSimulator::from_definition(def).channel();
        session
            .connect_with(ConnectionConfig::default(), move |conn| {
                conn.connect_with_channel(Box::new(channel))
            })
            .await
    }

    #[tokio::test]
    async fn a_connect_rereads_the_open_projects_ini_not_the_last_one_loaded() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        let (_dir, project) = crate::test_fixtures::make_project(TEST_INI);
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        // Another project's INI was the last one loaded by hand.
        let other = tempfile::tempdir().unwrap();
        let other_ini = other.path().join("other.ini");
        std::fs::write(&other_ini, TEST_INI.replace("loader test 1", "other ecu 9")).unwrap();
        let other_ini = other_ini.to_string_lossy().into_owned();
        session.with_settings(|s| s.last_ini_path = Some(other_ini.clone()));

        let result = connect_to(&session, &parse(TEST_INI)).await.unwrap();

        assert_eq!(result.signature, "loader test 1");
        assert!(result.mismatch_info.is_none(), "{:?}", result.mismatch_info);
        let loaded = session
            .definition
            .lock()
            .await
            .as_ref()
            .unwrap()
            .signature
            .clone();
        assert_eq!(loaded, "loader test 1");
    }

    #[tokio::test]
    async fn a_matching_ecu_is_connected_and_the_metrics_start() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session().await;

        connect_simulator(&session).await;

        let status = session.get_connection_status().await.unwrap();
        assert_eq!(status.state, ConnectionState::Connected);
        assert_eq!(status.signature.as_deref(), Some("loader test 1"));
        assert!(session.metrics_task.lock().await.is_some());
        assert_eq!(
            ecu_page(&session, 0).await.len(),
            16,
            "the link carries pages"
        );
        assert!(
            !host
                .events()
                .iter()
                .any(|e| matches!(e, Event::SignatureMismatch(_))),
            "an exact match is not a mismatch"
        );
    }

    #[tokio::test]
    async fn an_ecu_with_another_signature_is_connected_and_reported() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session().await;
        let other = parse(&TEST_INI.replace("loader test 1", "other firmware 9"));

        let result = connect_to(&session, &other).await.unwrap();

        assert_eq!(result.signature, "other firmware 9");
        let info = result.mismatch_info.expect("the mismatch is reported");
        assert_eq!(info.ecu_signature, "other firmware 9");
        assert_eq!(info.ini_signature, "loader test 1");
        assert_eq!(info.match_type, SignatureMatchType::Mismatch);
        assert!(host.events().contains(&Event::SignatureMismatch(info)));
        assert!(
            session.connection.lock().await.is_some(),
            "a mismatch still connects; the user decides what to do"
        );
    }

    #[tokio::test]
    async fn a_failed_handshake_installs_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host) = session().await;
        let simulator = EcuSimulator::from_definition(&parse(TEST_INI));
        simulator.set_link_dropped(true);
        let channel = simulator.channel();

        let err = session
            .connect_with(
                ConnectionConfig {
                    timeout_ms: 200,
                    ..Default::default()
                },
                move |conn| conn.connect_with_channel(Box::new(channel)),
            )
            .await
            .unwrap_err();

        assert!(!err.to_string().is_empty());
        assert!(session.connection.lock().await.is_none());
        assert!(session.metrics_task.lock().await.is_none());
    }

    #[tokio::test]
    async fn a_panicking_handshake_comes_back_as_an_error() {
        let session = Arc::new(Backend::for_test());

        let err = session
            .connect_with(ConnectionConfig::default(), |_| panic!("boom"))
            .await
            .unwrap_err();

        assert_eq!(err.to_string(), "Connection thread panicked: boom");
        assert!(session.connection.lock().await.is_none());
    }

    /// Issue #71: a disconnect that gives up waiting for the transition lock
    /// bumps the generation instead. A connect still handshaking must then
    /// drop its connection, or the ECU stays connected after the user's
    /// disconnect reported success.
    #[tokio::test]
    async fn a_disconnect_during_the_handshake_wins() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host) = session().await;
        let channel = EcuSimulator::from_definition(&parse(TEST_INI)).channel();
        let racing = Arc::clone(&session);

        let err = session
            .connect_with(ConnectionConfig::default(), move |conn| {
                racing.connection_generation.fetch_add(1, Ordering::SeqCst);
                conn.connect_with_channel(Box::new(channel))
            })
            .await
            .unwrap_err();

        assert_eq!(err.to_string(), "Connection was cancelled by a disconnect");
        assert!(session.connection.lock().await.is_none());
    }

    #[tokio::test]
    async fn a_connection_factory_answers_without_a_port() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host) = session().await;
        let factory: Arc<crate::state::ConnectionFactory> =
            Arc::new(|_, _, _| Ok("loader test 1".to_string()));
        *session.connection_factory.lock().await = Some(factory);

        let result = session
            .connect_to_ecu("COM9".into(), 115_200, None, None, None, None, None)
            .await
            .unwrap();

        assert_eq!(result.signature, "loader test 1");
        assert!(result.mismatch_info.is_none());
        assert!(session.metrics_task.lock().await.is_some());
    }

    #[test]
    fn the_ui_settings_become_a_connection_config() {
        let config = connection_config("COM3".into(), 0, None, None, None, None, None);
        assert_eq!(config.connection_type, ConnectionType::Serial);
        assert_eq!(config.port_name, "COM3");
        assert_eq!(config.baud_rate, DEFAULT_BAUD_RATE, "0 means the default");
        assert_eq!(config.timeout_ms, ConnectionConfig::default().timeout_ms);

        let config = connection_config(
            String::new(),
            57_600,
            Some(750),
            Some("ForceOCH".into()),
            Some("TCP".into()),
            Some("10.0.0.2".into()),
            Some(29001),
        );
        assert_eq!(config.connection_type, ConnectionType::Tcp);
        assert_eq!(config.baud_rate, 57_600);
        assert_eq!(config.timeout_ms, 750);
        assert_eq!(
            config.runtime_packet_mode,
            libretune_core::protocol::RuntimePacketMode::ForceOCH
        );
        assert_eq!(config.tcp_host.as_deref(), Some("10.0.0.2"));
        assert_eq!(config.tcp_port, Some(29001));
    }
}
