//! Listing tune files, burning to the ECU, and the INI's controller commands.

use crate::{Session, SessionResult};
use libretune_core::ini::{CommandPart, EcuDefinition};

/// Resolve a controller command name to raw bytes (for reuse by firmware update, etc.)
pub async fn resolve_controller_command(
    state: &Session,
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
pub async fn send_controller_command_bytes(state: &Session, bytes: &[u8]) -> Result<(), String> {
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
    // Prevent infinite recursion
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

impl Session {
    /// Lists all tune files in the projects directory.
    ///
    /// Scans for MSQ and JSON tune files.
    ///
    /// Returns: Sorted vector of tune file paths
    pub async fn list_tune_files(&self) -> SessionResult<Vec<String>> {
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
    pub async fn burn_to_ecu(&self, force: Option<bool>) -> SessionResult<()> {
        if !force.unwrap_or(false) {
            let report = crate::pin_conflicts::scan_pin_conflicts(self).await?;
            if report.has_conflicts() {
                return Err(report.summary().into());
            }
        }

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        // Send burn command to ECU
        // The 'b' command tells the ECU to write RAM to flash
        conn.send_burn_command()
            .map_err(|e| format!("Burn failed: {}", e))?;

        *self.tune_modified.lock().await = false;

        Ok(())
    }

    /// Execute a controller command by name
    /// Resolves command chains and sends raw bytes to ECU
    pub async fn execute_controller_command(&self, command_name: String) -> SessionResult<()> {
        let bytes = resolve_controller_command(self, &command_name).await?;
        Ok(send_controller_command_bytes(self, &bytes).await?)
    }
}

#[cfg(test)]
mod list_tests {
    use crate::Session;

    #[tokio::test]
    async fn tune_files_are_listed_from_the_hosts_projects_folder() {
        let session = Session::for_test();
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
