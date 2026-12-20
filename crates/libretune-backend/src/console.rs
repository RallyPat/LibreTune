//! The ECU's text console.
//!
//! Used by rusEFI/FOME/epicEFI ECUs that support a text-based console
//! interface alongside the binary tuning protocol.

use serde::Serialize;

use crate::{Backend, BackendResult};

const MAX_HISTORY: usize = 1000;

/// A command the ECU's console knows, from its own `help`, with what
/// LibreTune knows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConsoleCommandInfo {
    pub name: String,
    /// How many arguments it takes, as the ECU says.
    pub args: u32,
    /// The group it's listed under ("Sensors"), for the commands LibreTune
    /// describes; `None` for the rest.
    pub group: Option<&'static str>,
    /// What it does, in a few words.
    pub about: Option<&'static str>,
    /// For a command that changes the ECU: what it does, said before it's
    /// sent ("puts every setting … back to the firmware's defaults."), and
    /// what follows.
    pub asks: Option<Asks>,
}

/// What a command that asks first says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Asks {
    /// Follows the command's name: "resetconfig puts every setting …".
    pub what: &'static str,
    pub detail: &'static str,
}

/// The console's groups, in their order, with a word on each (or "").
pub const CONSOLE_GROUPS: &[(&str, &str)] = &[
    ("Sensors", ""),
    ("Lua", ""),
    ("Information", ""),
    ("Bench tests", "Run outputs"),
    ("Asks first", "Changes the ECU"),
];

const IN_MEMORY: &str = "In the ECU's memory: the engine runs on it at once.";

/// What LibreTune knows of the rusEFI family's console commands: group,
/// what each does, and the ones that ask first. Read from the firmware's
/// own sources; any command not here is still listed, as the ECU names it.
const CATALOG: &[(&str, &str, &str, Option<Asks>)] = &[
    ("show_sensors", "Sensors", "Every sensor: raw, valid, value", None),
    ("sensorinfo", "Sensors", "The same, with the analog inputs", None),
    ("get", "Sensors", "A setting's value, by its name", None),
    ("show_sensor", "Sensors", "One sensor, by its number", None),
    ("reset_sensor_mocks", "Sensors", "Sensors read for real again", None),
    ("luamemory", "Lua", "Memory the script uses", None),
    ("luareset", "Lua", "Restart the script", None),
    ("help", "Information", "Every command this ECU knows", None),
    ("hello", "Information", "Firmware version and build", None),
    ("tsinfo", "Information", "The tuning link's counters", None),
    ("caninfo", "Information", "CAN bus state and counters", None),
    ("threadsinfo", "Information", "The firmware's tasks", None),
    ("bootloaderinfo", "Information", "The bootloader's version", None),
    ("gpio_pins", "Information", "Pins in use", None),
    ("trigger_shape_info", "Information", "The trigger wheel's shape", None),
    ("mc33_stats", "Information", "The injector driver chip", None),
    ("fuelpumpbench", "Bench tests", "The fuel pump for a moment", None),
    ("mainrelaybench", "Bench tests", "Click the main relay", None),
    ("idlebench", "Bench tests", "Move the idle valve", None),
    ("fuelpumpbench2", "Bench tests", "The fuel pump, timed", None),
    ("fuelbench2", "Bench tests", "Pulse an injector", None),
    ("sparkbench2", "Bench tests", "Fire a coil", None),
    ("luabench2", "Bench tests", "Pulse a Lua output", None),
    (
        "resetconfig",
        "Asks first",
        "Every setting back to defaults",
        Some(Asks {
            what: "puts every setting in the ECU back to the firmware's defaults.",
            detail: "The engine runs on them at once. Your tune in LibreTune isn't touched.",
        }),
    ),
    (
        "readconfig",
        "Asks first",
        "Settings back to the last burn",
        Some(Asks {
            what: "reloads the settings last burned, dropping the changes since.",
            detail: "The engine runs on them at once, and LibreTune's copy can then differ from the ECU's.",
        }),
    ),
    (
        "stopengine",
        "Asks first",
        "Stop the engine now",
        Some(Asks {
            what: "stops the engine now.",
            detail: "Like switching the ignition off.",
        }),
    ),
    (
        "set_whole_timing_map",
        "Asks first",
        "Every timing cell to one value",
        Some(Asks {
            what: "sets every cell of the ignition timing table to one value.",
            detail: IN_MEMORY,
        }),
    ),
    (
        "set_individual_coils_ignition",
        "Asks first",
        "One coil per cylinder",
        Some(Asks {
            what: "switches the ignition to one coil per cylinder.",
            detail: IN_MEMORY,
        }),
    ),
    (
        "set_sensor_mock",
        "Asks first",
        "A sensor reads a fixed value",
        Some(Asks {
            what: "makes a sensor read a value you give.",
            detail: "The engine runs on it until reset_sensor_mocks.",
        }),
    ),
    (
        "set_analog_input_pin",
        "Asks first",
        "Move an analog input",
        Some(Asks {
            what: "moves an analog input to another pin.",
            detail: IN_MEMORY,
        }),
    ),
    (
        "update_wideband",
        "Asks first",
        "Update the wideband's firmware",
        Some(Asks {
            what: "updates the wideband controller's firmware.",
            detail: "Don't switch off until it's done.",
        }),
    ),
    (
        "stm32_standby",
        "Asks first",
        "Put the ECU to sleep",
        Some(Asks {
            what: "puts the ECU to sleep.",
            detail: "It stops answering until it's switched off and on again.",
        }),
    ),
    (
        "stm32_stop",
        "Asks first",
        "Put the ECU to sleep",
        Some(Asks {
            what: "puts the ECU to sleep.",
            detail: "It stops answering until it's switched off and on again.",
        }),
    ),
    (
        "mc33_restart",
        "Asks first",
        "Restart the injector driver chip",
        Some(Asks {
            what: "restarts the injector driver chip.",
            detail: "Its outputs stop for a moment.",
        }),
    ),
    (
        "tle8888init",
        "Asks first",
        "Restart the output driver chip",
        Some(Asks {
            what: "restarts the output driver chip.",
            detail: "Its outputs stop for a moment.",
        }),
    ),
    (
        "critical",
        "Asks first",
        "A firmware fault, for testing",
        Some(Asks {
            what: "raises a firmware fault, for testing.",
            detail: "The ECU stops running the engine.",
        }),
    ),
    (
        "error",
        "Asks first",
        "A firmware error, for testing",
        Some(Asks {
            what: "raises a firmware error, for testing.",
            detail: "It shows on the ECU's error list.",
        }),
    ),
    (
        "stackoverflow",
        "Asks first",
        "A firmware crash, for testing",
        Some(Asks {
            what: "crashes the firmware, for testing.",
            detail: "The ECU resets.",
        }),
    ),
];

fn catalog(
    name: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, Option<Asks>)> {
    CATALOG.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name))
}

/// What a typed command line asks before it's sent, from its first word.
pub fn console_asks(line: &str) -> Option<Asks> {
    catalog(line.split_whitespace().next()?).and_then(|(.., asks)| *asks)
}

/// Whether a line of the ECU's reply says something went wrong.
pub fn console_reply_is_error(line: &str) -> bool {
    let line = line.trim_start();
    [
        "unknown command",
        "Invalid Parameter",
        "ERROR",
        "Error:",
        "Console command failed",
    ]
    .iter()
    .any(|p| line.starts_with(p))
}

/// The core's word for a command that printed nothing.
pub const NO_OUTPUT: &str = "(command accepted, no output)";

/// The commands in an ECU's `help`: lines like "  get: 1 parameters",
/// those LibreTune describes first (in its order), then the rest by name.
pub fn parse_console_help(text: &str) -> Vec<ConsoleCommandInfo> {
    let mut out: Vec<ConsoleCommandInfo> = text
        .lines()
        .filter_map(|line| {
            let (name, rest) = line.trim().split_once(':')?;
            let args = rest
                .trim()
                .strip_suffix("parameters")?
                .trim()
                .parse()
                .ok()?;
            let name = name.trim();
            if name.is_empty() || name.contains(char::is_whitespace) {
                return None;
            }
            let known = catalog(name);
            Some(ConsoleCommandInfo {
                name: name.to_string(),
                args,
                group: known.map(|k| k.1),
                about: known.map(|k| k.2),
                asks: known.and_then(|k| k.3),
            })
        })
        .collect();
    out.dedup_by(|a, b| a.name == b.name);
    let rank = |c: &ConsoleCommandInfo| {
        CATALOG
            .iter()
            .position(|(n, ..)| *n == c.name)
            .unwrap_or(usize::MAX)
    };
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name)));
    out
}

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
        let response = self.console_exchange(&command).await?;
        let mut history = self.console_history.lock().await;
        history.push(format!("{}: {}", command, response));
        if history.len() > MAX_HISTORY {
            history.remove(0);
        }
        Ok(response)
    }

    /// Why the console can't be used now, if it can't: no ECU, one without
    /// a console, the demo, not connected.
    pub async fn console_blocker(&self) -> Option<String> {
        if *self.demo_mode.lock().await {
            return Some("The demo ECU has no text console: connect to a real one.".into());
        }
        let ecu_type = match self.definition.lock().await.as_ref() {
            Some(def) => def.ecu_type,
            None => return Some("Open a project to use the console.".into()),
        };
        if !ecu_type.supports_console() {
            return Some(format!(
                "{} has no text console: rusEFI, FOME and epicEFI do.",
                ecu_type.display_name()
            ));
        }
        if self.connection.lock().await.is_none() {
            return Some("Not connected. Connect to the ECU to send commands.".into());
        }
        None
    }

    /// The commands the ECU's console knows, from its `help` (not kept in
    /// the history).
    pub async fn console_commands(&self) -> BackendResult<Vec<ConsoleCommandInfo>> {
        let text = self.console_exchange("help").await?;
        Ok(parse_console_help(&text))
    }

    /// Send `command` and return the reply, without keeping either.
    pub(crate) async fn console_exchange(&self, command: &str) -> BackendResult<String> {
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
        Ok(conn
            .send_console_command(&libretune_core::protocol::ConsoleCommand::new(command))
            .map_err(|e| format!("Console command failed: {}", e))?)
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

    /// A session on the framed protocol, connected to a simulated FOME
    /// whose console answers `replies`.
    async fn fome_console(
        replies: &[(&str, &[&str])],
    ) -> (
        Arc<Backend>,
        libretune_core::simulator::EcuSimulator,
        tempfile::TempDir,
    ) {
        let (session, _host, simulator, dir) =
            crate::test_fixtures::connected_session(crate::test_fixtures::TOOTH_INI).await;
        session.definition.lock().await.as_mut().unwrap().ecu_type = EcuType::FOME;
        simulator.script_console(replies);
        (session, simulator, dir)
    }

    const HELP: &[&str] = &[
        "4 actions available",
        "  zzz_custom: 0 parameters",
        "  get: 1 parameters",
        "  resetconfig: 0 parameters",
        "  help: 0 parameters",
        "For more visit http://example.invalid",
    ];

    #[tokio::test]
    async fn the_commands_come_from_the_ecu_s_help() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, simulator, _dir) = fome_console(&[("help", HELP)]).await;

        let commands = session.console_commands().await.unwrap();

        let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["get", "help", "resetconfig", "zzz_custom"],
            "known first, in order"
        );
        assert_eq!(commands[0].args, 1);
        assert_eq!(commands[0].group, Some("Sensors"));
        assert!(commands[2].asks.is_some(), "resetconfig asks first");
        assert_eq!(commands[3].about, None, "an unknown one is still listed");
        assert_eq!(simulator.console_commands_run(), ["help"]);
        assert!(
            session.get_console_history().await.unwrap().is_empty(),
            "reading the list isn't a command the user sent"
        );
    }

    #[tokio::test]
    async fn a_reply_comes_back_and_an_unknown_command_is_an_error_line() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _simulator, _dir) =
            fome_console(&[("get rpmHardLimit", &["rpmHardLimit value: 7000.00"])]).await;

        let reply = session
            .send_console_command("get rpmHardLimit".into())
            .await
            .unwrap();
        assert_eq!(reply, "rpmHardLimit value: 7000.00");
        assert!(!console_reply_is_error(&reply));

        let reply = session
            .send_console_command("frobnicate".into())
            .await
            .unwrap();
        assert_eq!(reply, "unknown command [frobnicate]");
        assert!(console_reply_is_error(&reply));
        assert_eq!(session.get_console_history().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn the_console_says_why_it_cant_be_used() {
        let _symbols = INI_SYMBOLS.lock().await;
        let bare = Backend::for_test();
        assert_eq!(
            bare.console_blocker().await.as_deref(),
            Some("Open a project to use the console.")
        );
        *bare.demo_mode.lock().await = true;
        assert!(bare.console_blocker().await.unwrap().contains("demo"));

        let speeduino = session(EcuType::Speeduino).await;
        assert_eq!(
            speeduino.console_blocker().await.as_deref(),
            Some("Speeduino has no text console: rusEFI, FOME and epicEFI do.")
        );
        let offline = session(EcuType::FOME).await;
        assert!(offline
            .console_blocker()
            .await
            .unwrap()
            .starts_with("Not connected"));

        let (live, _simulator, _dir) = fome_console(&[]).await;
        assert_eq!(live.console_blocker().await, None);
    }

    #[test]
    fn risky_commands_ask_first_by_their_first_word() {
        let asks = console_asks("  resetconfig").unwrap();
        assert!(asks.what.contains("defaults"));
        assert!(console_asks("set_sensor_mock 2 40").is_some());
        assert_eq!(console_asks("get rpmHardLimit"), None);
        assert_eq!(console_asks(""), None);
        assert!(console_reply_is_error("Invalid Parameter: rpmLimit"));
        assert!(!console_reply_is_error(
            "Sensor \"OilPressure\" is not configured."
        ));
    }

    #[test]
    fn every_catalogued_command_has_a_known_group() {
        for (name, group, about, _) in CATALOG {
            assert!(
                CONSOLE_GROUPS.iter().any(|(g, _)| g == group),
                "{name} is in {group}"
            );
            assert!(!about.is_empty(), "{name}");
        }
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
