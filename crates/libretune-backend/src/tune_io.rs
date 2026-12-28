//! Listing tune files, burning to the ECU, and the INI's controller commands.

use crate::{Backend, BackendResult};
use libretune_core::ini::{CommandPart, EcuDefinition};
use libretune_core::protocol::ProtocolError;

/// Resolve a controller command name to raw bytes (for reuse by firmware update, etc.)
pub async fn resolve_controller_command(
    state: &Backend,
    command_name: &str,
) -> Result<Vec<u8>, String> {
    // Current PcVariable values (dialog dropdowns) live in the tune cache,
    // not in the definition's parse-time defaults
    let mut current = std::collections::HashMap::new();
    if let Some(cache) = state.tune_cache.lock().await.as_ref() {
        for (name, value) in &cache.local_values {
            current.insert(name.clone(), *value as u8);
        }
    }

    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref().ok_or("No INI definition loaded")?;
    resolve_command_bytes(
        def,
        command_name,
        &current,
        &mut std::collections::HashSet::new(),
    )
}

/// Send pre-resolved controller command bytes to the connected ECU.
pub async fn send_controller_command_bytes(state: &Backend, bytes: &[u8]) -> Result<(), String> {
    let mut conn_guard = state.connection.lock().await;
    let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;
    conn.send_raw_bytes(bytes)
        .map_err(|e| format!("Failed to send command: {}", e))
}

/// Recursively resolve a command to raw bytes, handling command chaining
fn resolve_command_bytes(
    def: &EcuDefinition,
    command_name: &str,
    current_values: &std::collections::HashMap<String, u8>,
    visited: &mut std::collections::HashSet<String>,
) -> Result<Vec<u8>, String> {
    // Prevent infinite recursion. `visited` holds the commands being
    // resolved right now, not every one seen: a chain may use the same
    // command twice, and only a command that reaches itself is a loop.
    if visited.contains(command_name) {
        return Err(format!(
            "Circular command reference detected: {}",
            command_name
        ));
    }
    visited.insert(command_name.to_string());

    let cmd = def
        .controller_commands
        .get(command_name)
        .ok_or_else(|| format!("Command not found: {}", command_name))?;

    let mut result = Vec::new();

    for part in &cmd.parts {
        match part {
            CommandPart::Raw(raw_str) => {
                // Parse hex escapes and variable substitution
                let bytes = parse_command_string(def, raw_str, current_values)?;
                result.extend(bytes);
            }
            CommandPart::Reference(ref_name) => {
                // Recursively resolve referenced command
                let ref_bytes = resolve_command_bytes(def, ref_name, current_values, visited)?;
                result.extend(ref_bytes);
            }
        }
    }

    visited.remove(command_name);
    Ok(result)
}

/// Parse a command string with hex escapes (\x00) and variable substitution ($tsCanId)
///
/// Shared with the diagnostic loggers, whose start/stop/read commands use the
/// same escaping - decoding them a second way is how they came to be invented.
pub fn parse_command_string(
    def: &EcuDefinition,
    s: &str,
    current_values: &std::collections::HashMap<String, u8>,
) -> Result<Vec<u8>, String> {
    let mut result = Vec::new();
    let mut chars = s.chars().peekable();

    // Consume a variable name and push its current value.
    // Lookup chain matches what the UI shows: edited value, INI default, legacy map.
    let substitute_var = |chars: &mut std::iter::Peekable<std::str::Chars>,
                          result: &mut Vec<u8>| {
        let mut var_name = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_alphanumeric() || c == '_' {
                var_name.push(chars.next().unwrap());
            } else {
                break;
            }
        }
        // Same chain the UI displays: edited value, INI default, constant min.
        // The legacy pc_variables map is parse-time zeros — only use it for
        // names that aren't real constants.
        let value = current_values
            .get(&var_name)
            .copied()
            .or_else(|| def.default_values.get(&var_name).map(|v| *v as u8))
            .or_else(|| def.constants.get(&var_name).map(|c| c.min as u8))
            .or_else(|| def.pc_variables.get(&var_name).copied())
            .unwrap_or(0);
        result.push(value);
    };

    while let Some(ch) = chars.next() {
        if ch == '\\' {
            // Escape sequence
            match chars.next() {
                Some('x') | Some('X') => {
                    // Hex byte: \x00
                    let mut hex = String::new();
                    for _ in 0..2 {
                        if let Some(&c) = chars.peek() {
                            if c.is_ascii_hexdigit() {
                                hex.push(chars.next().unwrap());
                            } else {
                                break;
                            }
                        }
                    }
                    if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                        result.push(byte);
                    }
                }
                Some('n') => result.push(b'\n'),
                Some('r') => result.push(b'\r'),
                Some('t') => result.push(b'\t'),
                Some('\\') => result.push(b'\\'),
                // TS marks variables in controller commands as \$name
                Some('$') => substitute_var(&mut chars, &mut result),
                Some(c) => result.push(c as u8),
                None => {}
            }
        } else if ch == '$' {
            substitute_var(&mut chars, &mut result);
        } else {
            result.push(ch as u8);
        }
    }

    Ok(result)
}

impl Backend {
    /// Burn the ECU's RAM to flash, and mark it in the change history.
    pub async fn burn_to_ecu(&self, force: Option<bool>) -> BackendResult<()> {
        let burned = self.burn_to_ecu_inner(force).await;
        if burned.is_ok() {
            self.mark_history(libretune_core::tune::history::Mark::Burned)
                .await;
        }
        burned
    }

    /// Lists all tune files in the projects directory.
    ///
    /// Scans for MSQ and JSON tune files.
    ///
    /// Returns: Sorted vector of tune file paths
    pub async fn list_tune_files(&self) -> BackendResult<Vec<String>> {
        let projects_dir = self.projects_dir();

        // Ensure directory exists
        std::fs::create_dir_all(&projects_dir)
            .map_err(|e| format!("Failed to create projects directory: {}", e))?;

        let mut tunes = Vec::new();

        let entries = std::fs::read_dir(&projects_dir)
            .map_err(|e| format!("Failed to read projects directory: {}", e))?;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // Tunes live inside project folders (e.g. <project>/CurrentTune.msq)
                if let Ok(sub) = std::fs::read_dir(&path) {
                    for sub_entry in sub.flatten() {
                        let sub_path = sub_entry.path();
                        if sub_path.extension().is_some_and(|e| e == "msq") {
                            tunes.push(sub_path.to_string_lossy().to_string());
                        }
                    }
                }
            } else if let Some(name) = entry.file_name().to_str() {
                if name.ends_with(".msq") || name.ends_with(".json") {
                    tunes.push(path.to_string_lossy().to_string());
                }
            }
        }

        tunes.sort();
        Ok(tunes)
    }

    /// Burns (writes) tune data from ECU RAM to non-volatile flash memory.
    ///
    /// This is the critical "save to ECU" operation that persists changes.
    ///
    /// When `force` is not true, overlapping pin assignments abort the burn with
    /// a conflict summary (TunerStudio does not catch this; rusEFI reports it only
    /// after the fact as a Settings Error).
    ///
    /// Returns: Nothing on success
    async fn burn_to_ecu_inner(&self, force: Option<bool>) -> BackendResult<()> {
        if !force.unwrap_or(false) {
            let report = crate::pin_conflicts::scan_pin_conflicts(self).await?;
            if report.has_conflicts() {
                return Err(report.summary().into());
            }
        }

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        // Edits the ECU didn't take go first: "Burned" means the tune on
        // screen is in flash.
        let resent = {
            let cache = self.tune_cache.lock().await;
            let mut unsent = self.ecu_unsent.lock().await;
            match cache.as_ref() {
                Some(cache) => unsent.resend(conn, cache),
                None => Ok(()),
            }
        };
        if let Err(e) = resent {
            // What the ECU refuses can't keep the rest out of flash.
            let burned = matches!(e, ProtocolError::EcuStatusError { .. })
                && conn.send_burn_command().is_ok();
            drop(conn_guard);
            let what = self.unsent_label().await;
            return Err(if burned {
                format!("The ECU refuses the change to {what}: {e}. Everything else is burned.")
            } else {
                format!("The change to {what} doesn't reach the ECU, so nothing was burned: {e}")
            }
            .into());
        }

        // Send burn command to ECU
        // The 'b' command tells the ECU to write RAM to flash
        conn.send_burn_command()
            .map_err(|e| format!("Burn failed: {}", e))?;

        *self.tune_modified.lock().await = false;

        Ok(())
    }

    /// Execute a controller command by name
    /// Resolves command chains and sends raw bytes to ECU
    pub async fn execute_controller_command(&self, command_name: String) -> BackendResult<()> {
        let bytes = resolve_controller_command(self, &command_name).await?;
        Ok(send_controller_command_bytes(self, &bytes).await?)
    }
}

#[cfg(test)]
mod list_tests {
    use crate::Backend;

    #[tokio::test]
    async fn tune_files_are_listed_from_the_hosts_projects_folder() {
        let session = Backend::for_test();
        let projects = session.projects_dir();
        std::fs::create_dir_all(projects.join("Miata")).unwrap();
        std::fs::write(projects.join("Miata").join("CurrentTune.msq"), "").unwrap();
        std::fs::write(projects.join("Miata").join("notes.txt"), "").unwrap();
        std::fs::write(projects.join("loose.msq"), "").unwrap();
        std::fs::write(projects.join("loose.json"), "").unwrap();
        std::fs::write(projects.join("readme.md"), "").unwrap();

        let tunes = session.list_tune_files().await.unwrap();

        let expected: Vec<String> = [
            projects.join("Miata").join("CurrentTune.msq"),
            projects.join("loose.json"),
            projects.join("loose.msq"),
        ]
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
        assert_eq!(tunes, expected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin_conflicts::tests::session_with_pins;
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS, TEST_INI};
    use libretune_core::tune::TuneCache;
    use std::collections::HashMap;
    use std::sync::Arc;

    /// The test INI plus controller commands: plain bytes, a chain through a
    /// reference, a loop, a dangling reference, a variable, and a memory
    /// write the simulator acts on.
    fn commands_ini() -> String {
        format!(
            "{TEST_INI}\n[ControllerCommands]\n{}",
            r#"
cmd_a = "\x01\x02"
cmd_b = cmd_a, "\x03"
cmd_twice = cmd_a, "\x03", cmd_a
cmd_diamond = cmd_b, cmd_a
loop_a = loop_b
loop_b = loop_a
dangling = "\x09", nowhere
cmd_var = "\x10$myVar"
set_byte = "M\x00\x00\x02\x00\x01\x00", poke
poke = "\x2A"
"#
        )
    }

    /// A session with `ini` loaded and a cache built from it.
    async fn session(ini: &str) -> Arc<Backend> {
        let session = Arc::new(Backend::for_test());
        let def = parse(ini);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        session
    }

    #[tokio::test]
    async fn burning_needs_a_connection() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(TEST_INI).await;
        *session.tune_modified.lock().await = true;

        let err = session.burn_to_ecu(None).await.unwrap_err();

        assert_eq!(err.to_string(), "Not connected to ECU");
        assert!(*session.tune_modified.lock().await, "nothing was burned");
    }

    #[tokio::test]
    async fn a_burn_clears_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(TEST_INI).await;
        connect_simulator(&session).await;
        *session.tune_modified.lock().await = true;

        session.burn_to_ecu(None).await.unwrap();

        assert!(!*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn pin_conflicts_stop_a_burn_unless_forced() {
        // Fuel pump, fan and knock pins all on pin "3", knock switched on.
        let session = session_with_pins(1.0).await;

        let err = session.burn_to_ecu(None).await.unwrap_err().to_string();
        assert!(err.contains("fuelPumpPin"), "the conflict is named: {err}");
        let err = session
            .burn_to_ecu(Some(false))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("fuelPumpPin"), "false is not forced: {err}");

        // Forced, the scan is skipped and the burn goes on to the ECU.
        let err = session.burn_to_ecu(Some(true)).await.unwrap_err();
        assert_eq!(err.to_string(), "Not connected to ECU");
    }

    #[tokio::test]
    async fn commands_resolve_through_their_references() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(&commands_ini()).await;

        assert_eq!(
            resolve_controller_command(&session, "cmd_a").await.unwrap(),
            [1, 2]
        );
        assert_eq!(
            resolve_controller_command(&session, "cmd_b").await.unwrap(),
            [1, 2, 3]
        );
    }

    /// A chain may use the same command more than once, directly or through
    /// another command. Only a command that reaches itself is a loop.
    #[tokio::test]
    async fn a_command_used_twice_is_not_a_loop() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(&commands_ini()).await;

        assert_eq!(
            resolve_controller_command(&session, "cmd_twice")
                .await
                .unwrap(),
            [1, 2, 3, 1, 2]
        );
        assert_eq!(
            resolve_controller_command(&session, "cmd_diamond")
                .await
                .unwrap(),
            [1, 2, 3, 1, 2]
        );
    }

    #[tokio::test]
    async fn bad_command_references_are_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(&commands_ini()).await;

        let err = resolve_controller_command(&session, "loop_a")
            .await
            .unwrap_err();
        assert!(
            err.starts_with("Circular command reference detected"),
            "{err}"
        );
        let err = resolve_controller_command(&session, "dangling")
            .await
            .unwrap_err();
        assert_eq!(err, "Command not found: nowhere");
        let err = resolve_controller_command(&session, "missing")
            .await
            .unwrap_err();
        assert_eq!(err, "Command not found: missing");

        let empty = Backend::for_test();
        let err = resolve_controller_command(&empty, "cmd_a")
            .await
            .unwrap_err();
        assert_eq!(err, "No INI definition loaded");
    }

    #[tokio::test]
    async fn a_command_uses_the_edited_value_of_its_variable() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(&commands_ini()).await;
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .local_values
            .insert("myVar".into(), 7.0);

        assert_eq!(
            resolve_controller_command(&session, "cmd_var")
                .await
                .unwrap(),
            [0x10, 7]
        );
    }

    #[tokio::test]
    async fn executing_a_command_sends_its_bytes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(&commands_ini()).await;

        let err = session
            .execute_controller_command("cmd_b".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Not connected to ECU");

        connect_simulator(&session).await;
        assert_eq!(ecu_page(&session, 0).await[2], 0);
        // `set_byte` is the simulator's memory write, `M` page 0 offset 2
        // count 1, with its value in a referenced command: the ECU only
        // stores 0x2A if every resolved byte arrived, in order.
        session
            .execute_controller_command("set_byte".into())
            .await
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await[2], 0x2A);

        let err = session
            .execute_controller_command("missing".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Command not found: missing");
    }

    #[tokio::test]
    async fn escapes_in_a_command_string_become_bytes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let def = parse(TEST_INI);
        let none = HashMap::new();

        let bytes = parse_command_string(&def, r"a\x0A\x0f\n\r\t\\\qz", &none).unwrap();
        assert_eq!(bytes, b"a\x0a\x0f\n\r\t\\qz");
        // At most two hex digits; anything else after `\x` is kept as text.
        let bytes = parse_command_string(&def, r"\x123\xZ", &none).unwrap();
        assert_eq!(bytes, [0x12, b'3', b'Z']);
    }

    #[tokio::test]
    async fn variables_take_the_edited_value_then_the_ini_ones() {
        let _symbols = INI_SYMBOLS.lock().await;
        let mut def = parse(TEST_INI);
        // `reqFuel` is a constant with min 0; give it a default too.
        def.default_values.insert("reqFuel".into(), 12.0);
        def.default_values.insert("onlyDefault".into(), 5.0);
        def.pc_variables.insert("onlyPc".into(), 9);
        def.pc_variables.insert("reqFuel".into(), 99);
        let mut ve_row = def.constants["veRow"].clone();
        ve_row.min = 3.0;
        def.constants.insert("veRow".into(), ve_row);
        let edited = HashMap::from([("reqFuel".to_string(), 42u8)]);
        let none = HashMap::new();

        let at =
            |s: &str, values: &HashMap<String, u8>| parse_command_string(&def, s, values).unwrap();
        assert_eq!(at("$reqFuel", &edited), [42], "the edited value wins");
        assert_eq!(at("$reqFuel", &none), [12], "then the INI default");
        assert_eq!(at("$onlyDefault", &none), [5]);
        assert_eq!(at("$veRow", &none), [3], "then the constant's minimum");
        assert_eq!(at("$onlyPc", &none), [9], "then the PC variable");
        assert_eq!(at("$unknown", &none), [0], "and 0 for a name nobody knows");
        // TS writes variables as `\$name`; both forms substitute, and the
        // name ends at the first character that can't be part of it.
        assert_eq!(at(r"\x01\$reqFuel-$onlyPc", &edited), [1, 42, b'-', 9]);
    }
}
