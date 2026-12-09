//! The ECU's text console.
//!
//! Used by rusEFI/FOME/epicEFI ECUs that support a text-based console
//! interface alongside the binary tuning protocol.

use crate::{Session, SessionResult};

const MAX_HISTORY: usize = 1000;

impl Session {
    /// Get the current ECU type (for console and other ECU-specific features).
    ///
    /// Returns the stylized display name: "Speeduino", "rusEFI", "FOME",
    /// "epicEFI", "MegaSquirt 2", "MegaSquirt 3", or "Unknown".
    pub async fn get_ecu_type(&self) -> SessionResult<String> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No INI definition loaded")?;

        Ok(def.ecu_type.display_name().to_string())
    }

    /// Send a console command to the ECU (rusEFI/FOME/epicEFI only) and keep
    /// it, with the reply, in the console history.
    ///
    /// Returns the response from the ECU with trailing whitespace trimmed.
    pub async fn send_console_command(&self, command: String) -> SessionResult<String> {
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
    pub async fn get_console_history(&self) -> SessionResult<Vec<String>> {
        let history = self.console_history.lock().await;
        Ok(history.clone())
    }

    /// Clear console command history.
    pub async fn clear_console_history(&self) -> SessionResult<()> {
        let mut history = self.console_history.lock().await;
        history.clear();
        Ok(())
    }
}
