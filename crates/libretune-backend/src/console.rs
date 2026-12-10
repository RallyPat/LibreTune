//! The ECU's text console.
//!
//! Used by rusEFI/FOME/epicEFI ECUs that support a text-based console
//! interface alongside the binary tuning protocol.

use crate::{Backend, BackendResult};

const MAX_HISTORY: usize = 1000;

impl Backend {
    /// Get the current ECU type (for console and other ECU-specific features).
    ///
    /// Returns the stylized display name: "Speeduino", "rusEFI", "FOME",
    /// "epicEFI", "MegaSquirt 2", "MegaSquirt 3", or "Unknown".
    pub async fn get_ecu_type(&self) -> BackendResult<String> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No INI definition loaded")?;

        Ok(def.ecu_type.display_name().to_string())
    }

    /// Send a console command to the ECU (rusEFI/FOME/epicEFI only) and keep
    /// it, with the reply, in the console history.
    ///
    /// Returns the response from the ECU with trailing whitespace trimmed.
    pub async fn send_console_command(&self, command: String) -> BackendResult<String> {
        // Snapshot the ECU type and drop the definition lock before the blocking
        // conn.send_console_command() call below — holding it across ECU I/O
        // starves every other command that needs the definition (e.g. load_tune).
        let ecu_type = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("No INI definition loaded")?;
            def.ecu_type
        };

        if !ecu_type.supports_console() {
            return Err(format!(
                "ECU type {:?} does not support text-based console",
                ecu_type
            )
            .into());
        }

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        let response = conn
            .send_console_command(&libretune_core::protocol::ConsoleCommand::new(&command))
            .map_err(|e| format!("Console command failed: {}", e))?;

        let mut history = self.console_history.lock().await;
        history.push(format!("{}: {}", command, response));
        if history.len() > MAX_HISTORY {
            history.remove(0);
        }

        Ok(response)
    }

    /// Get full console command history.
    pub async fn get_console_history(&self) -> BackendResult<Vec<String>> {
        let history = self.console_history.lock().await;
        Ok(history.clone())
    }

    /// Clear console command history.
    pub async fn clear_console_history(&self) -> BackendResult<()> {
        let mut history = self.console_history.lock().await;
        history.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, parse, INI_SYMBOLS, TEST_INI};
    use libretune_core::ini::EcuType;
    use std::sync::Arc;

    /// A session with the test INI loaded as an ECU of `ecu_type`.
    async fn session(ecu_type: EcuType) -> Arc<Backend> {
        let session = Arc::new(Backend::for_test());
        let mut def = parse(TEST_INI);
        def.ecu_type = ecu_type;
        *session.definition.lock().await = Some(def);
        session
    }

    #[tokio::test]
    async fn the_ecu_type_comes_from_the_loaded_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let err = Backend::for_test().get_ecu_type().await.unwrap_err();
        assert_eq!(err.to_string(), "No INI definition loaded");

        let fome = session(EcuType::FOME).await;
        assert_eq!(fome.get_ecu_type().await.unwrap(), "FOME");
        let speeduino = session(EcuType::Speeduino).await;
        assert_eq!(speeduino.get_ecu_type().await.unwrap(), "Speeduino");
    }

    #[tokio::test]
    async fn an_ecu_without_a_console_is_not_sent_anything() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(EcuType::Speeduino).await;
        connect_simulator(&session).await;

        let err = session
            .send_console_command("help".into())
            .await
            .unwrap_err();

        assert_eq!(
            err.to_string(),
            "ECU type Speeduino does not support text-based console"
        );
        assert!(session.get_console_history().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn console_commands_need_an_ini_and_a_connection() {
        let _symbols = INI_SYMBOLS.lock().await;
        let err = Backend::for_test()
            .send_console_command("help".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "No INI definition loaded");

        let session = session(EcuType::RusEFI).await;
        let err = session
            .send_console_command("help".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Not connected to ECU");
    }

    /// The simulator has no console, so the command times out. A command
    /// that got no answer must not show up in the history as if it had.
    #[tokio::test]
    async fn an_unanswered_command_stays_out_of_the_history() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(EcuType::RusEFI).await;
        connect_simulator(&session).await;

        let err = session
            .send_console_command("help".into())
            .await
            .unwrap_err();

        assert!(
            err.to_string().starts_with("Console command failed"),
            "{err}"
        );
        assert!(session.get_console_history().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_history_is_returned_in_order_and_cleared() {
        let session = Backend::for_test();
        session
            .console_history
            .lock()
            .await
            .extend(["help: ok".to_string(), "status: running".to_string()]);

        assert_eq!(
            session.get_console_history().await.unwrap(),
            ["help: ok", "status: running"]
        );
        session.clear_console_history().await.unwrap();
        assert!(session.get_console_history().await.unwrap().is_empty());
    }
}
