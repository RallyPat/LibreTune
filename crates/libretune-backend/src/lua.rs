//! The ECU's Lua script (rusEFI family): reading it, sending it back,
//! and what the ECU prints while it runs.
//!
//! The script is the INI's `luaScript` string constant. Sending it writes
//! the constant, burns, and restarts the script (`luareset`), which is when
//! the ECU loads the new text.

use std::sync::Arc;

use libretune_core::ini::EcuType;
use libretune_core::lua_reference::LuaApi;

use crate::{Backend, BackendResult};

/// What the Lua tab needs to know about this ECU's script.
#[derive(Debug, Clone, PartialEq)]
pub struct LuaInfo {
    /// "FOME": whose scripts the reference is for (FOME's in the demo).
    pub ecu: String,
    /// The script's constant, when the definition has one.
    pub constant: Option<String>,
    /// The most bytes the script can have.
    pub max_len: usize,
    /// Why it can't be read from or sent to the ECU now, if it can't.
    pub blocker: Option<String>,
    /// What a script can use on this ECU's firmware (empty when LibreTune
    /// has no list for it).
    pub api: Arc<LuaApi>,
}

/// How the script stands, from what the ECU printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LuaRun {
    /// Loaded and running.
    Running,
    /// Didn't load (a syntax error): stopped, at this line when the ECU
    /// said.
    Stopped(Option<u32>),
    /// Loaded, but erring while it runs, at this line when the ECU said.
    /// The ECU keeps calling it, so the error comes back every tick.
    Failing(Option<u32>),
}

/// What a line the ECU printed says about the script: loaded, or stopped
/// by an error (the firmware tags its own lines "LUA ").
pub fn lua_run_of(line: &str) -> Option<LuaRun> {
    let line = line.trim();
    // rusEFI gives what fails while running as a warning, with its code:
    // "WARNING: C6730: Lua onTick failed: script.lua:7: …".
    if let Some((_, said)) = line
        .strip_prefix("WARNING: ")
        .and_then(|w| w.split_once(": Lua "))
    {
        return if said.starts_with("onTick failed") || said.starts_with("CAN RX failed") {
            Some(LuaRun::Failing(lua_error_line(line)))
        } else if said.starts_with("initialization failed")
            || said.starts_with("script loading failed")
        {
            Some(LuaRun::Stopped(lua_error_line(line)))
        } else {
            None
        };
    }
    let rest = line.strip_prefix("LUA ")?;
    if rest.starts_with("script loaded successfully") {
        return Some(LuaRun::Running);
    }
    // "LUA ERROR loading script: …" stops it; "LUA error …" (a call that
    // failed) and "LUA interactive error: …" leave it running.
    if rest.starts_with("ERROR loading script") {
        return Some(LuaRun::Stopped(lua_error_line(line)));
    }
    if rest.starts_with("error") {
        return Some(LuaRun::Failing(lua_error_line(line)));
    }
    None
}

/// The script line an error names: Lua says `[string "..."]:7: ...`, or
/// `script.lua:7: ...` on newer rusEFI.
pub fn lua_error_line(text: &str) -> Option<u32> {
    ["]:", "script.lua:"].iter().find_map(|mark| {
        let mut rest = text;
        while let Some(at) = rest.find(mark) {
            let after = &rest[at + mark.len()..];
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() && after[digits.len()..].starts_with(':') {
                return digits.parse().ok();
            }
            rest = after;
        }
        None
    })
}

/// Whether a line of the ECU's output is an error.
pub fn lua_line_is_error(line: &str) -> bool {
    matches!(
        lua_run_of(line),
        Some(LuaRun::Stopped(_) | LuaRun::Failing(_))
    ) || line.trim_start().starts_with("LUA interactive error")
        || crate::console::console_reply_is_error(line)
}

impl Backend {
    /// What the Lua tab needs: the script's constant and size, why it
    /// can't reach the ECU now, and the reference.
    pub async fn lua_info(&self) -> LuaInfo {
        let (ecu, constant, max_len) = match self.definition.lock().await.as_ref() {
            Some(def) => {
                let constant = def.capabilities().lua_script_constant;
                let max_len = constant
                    .as_ref()
                    .and_then(|c| def.constants.get(c))
                    .map_or(0, |c| c.size_bytes());
                (def.ecu_type, constant, max_len)
            }
            None => (EcuType::Unknown, None, 0),
        };
        let api = self.lua_api().await;
        let ecu = if *self.demo_mode.lock().await {
            EcuType::FOME
        } else {
            ecu
        };
        let blocker = if *self.demo_mode.lock().await {
            Some("The demo ECU runs no Lua: connect to a real one.".to_string())
        } else if constant.is_none() {
            Some(format!(
                "{} has no Lua script in its definition.",
                ecu.display_name()
            ))
        } else if self.connection.lock().await.is_none() {
            Some("Not connected: the script shown is the tune's copy.".to_string())
        } else {
            None
        };
        LuaInfo {
            ecu: ecu.display_name().to_string(),
            constant,
            max_len,
            blocker,
            api,
        }
    }

    /// The script: the ECU's when connected, else the tune's.
    pub async fn read_lua_script(&self) -> BackendResult<String> {
        let name = self.lua_constant().await?;
        self.get_constant_string_value(name).await
    }

    /// Write `script` to the ECU, burn it, and restart it. Returns what
    /// was done and what the ECU printed, as lines for the output.
    pub async fn send_lua_script(&self, script: String) -> BackendResult<Vec<String>> {
        let name = self.lua_constant().await?;
        let max_len = self.lua_info().await.max_len;
        if script.len() > max_len {
            return Err(format!(
                "The script is {} bytes; the ECU keeps at most {max_len}.",
                script.len()
            )
            .into());
        }
        if self.connection.lock().await.is_none() {
            return Err("Not connected to ECU".into());
        }
        let bytes = script.len();
        self.update_constant_string(name.clone(), script).await?;
        self.burn_to_ecu(None).await?;
        let mut lines = vec![
            format!("Sent {bytes} bytes to {name} and burned"),
            "› luareset".to_string(),
        ];
        let reply = self.console_exchange("luareset").await?;
        lines.extend(
            reply
                .lines()
                .filter(|l| *l != crate::console::NO_OUTPUT)
                .map(str::to_string),
        );
        Ok(lines)
    }

    /// What the ECU has printed since the last read (none when not
    /// connected), as lines.
    pub async fn poll_ecu_text(&self) -> BackendResult<Vec<String>> {
        let ecu = match self.definition.lock().await.as_ref() {
            Some(def) => def.ecu_type,
            None => return Ok(Vec::new()),
        };
        if !ecu.supports_console() {
            return Ok(Vec::new());
        }
        let mut conn = self.connection.lock().await;
        let Some(conn) = conn.as_mut() else {
            return Ok(Vec::new());
        };
        let text = conn
            .poll_text()
            .map_err(|e| format!("Reading the ECU's output failed: {e}"))?;
        Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect())
    }

    async fn lua_constant(&self) -> BackendResult<String> {
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("No INI definition loaded")?;
        Ok(def
            .capabilities()
            .lua_script_constant
            .ok_or("This ECU's definition has no Lua script")?)
    }
}

#[cfg(test)]
mod tests {
    use super::{lua_error_line, lua_line_is_error, lua_run_of, LuaRun};
    use crate::test_fixtures::{connected_session, INI_SYMBOLS};
    use libretune_core::ini::EcuType;

    /// The tooth INI with a Lua script constant, as FOME's.
    fn lua_ini() -> String {
        crate::test_fixtures::TOOTH_INI.replace(
            "pageSize = 16\n",
            "pageSize = 64\n",
        )
        .replace(
            "reqFuel = scalar, U08, 0, \"ms\", 0.1, 0, 0, 25.5, 1\n",
            "reqFuel = scalar, U08, 0, \"ms\", 0.1, 0, 0, 25.5, 1\nluaScript = string, ASCII, 8, 48\n",
        )
    }

    #[test]
    fn the_ecu_s_lines_say_how_the_script_stands() {
        assert_eq!(
            lua_run_of("LUA script loaded successfully!"),
            Some(LuaRun::Running)
        );
        assert_eq!(
            lua_run_of("LUA error [string \"-- Launch\"]:7: attempt to compare nil with number"),
            Some(LuaRun::Failing(Some(7)))
        );
        assert_eq!(
            lua_run_of("LUA ERROR loading script: [string \"x\"]:12: 'end' expected near <eof>"),
            Some(LuaRun::Stopped(Some(12)))
        );
        assert_eq!(lua_run_of("LUA loading script length: 612..."), None);
        assert_eq!(lua_run_of("print from the script"), None);
        assert_eq!(lua_error_line("a]:b]:42: c"), Some(42));
        assert_eq!(lua_error_line("no line here"), None);
        assert!(lua_line_is_error("LUA error x"));
        assert!(!lua_line_is_error("rpm 4000"));
    }

    #[test]
    fn newer_rusefi_says_it_its_own_way() {
        assert_eq!(
            lua_run_of("LUA ERROR loading script: script.lua:12: 'end' expected near <eof>"),
            Some(LuaRun::Stopped(Some(12)))
        );
        assert_eq!(
            lua_run_of(
                "WARNING: C6730: Lua onTick failed: script.lua:7: attempt to call a nil value"
            ),
            Some(LuaRun::Failing(Some(7)))
        );
        assert_eq!(
            lua_run_of("WARNING: C6730: Lua initialization failed: not enough memory"),
            Some(LuaRun::Stopped(None))
        );
        assert_eq!(lua_run_of("WARNING: P0118: Coolant sensor failed"), None);
        assert_eq!(lua_run_of("LUA: WARNING: from a script"), None);
        assert_eq!(lua_error_line("interactive.lua:3: x"), None);
    }

    #[tokio::test]
    async fn a_script_is_sent_burned_and_restarted() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, simulator, _dir) = connected_session(&lua_ini()).await;
        session.definition.lock().await.as_mut().unwrap().ecu_type = EcuType::FOME;
        simulator.script_console(&[(
            "luareset",
            &[
                "LUA loading script length: 14...",
                "LUA script loaded successfully!",
            ],
        )]);

        let info = session.lua_info().await;
        assert_eq!(info.constant.as_deref(), Some("luaScript"));
        assert_eq!(info.max_len, 48);
        assert_eq!(info.blocker, None);
        assert_eq!(info.api.functions.len(), 77);

        let lines = session
            .send_lua_script("print(\"hi\")\n".into())
            .await
            .unwrap();
        assert_eq!(lines[0], "Sent 12 bytes to luaScript and burned");
        assert_eq!(lines.last().unwrap(), "LUA script loaded successfully!");
        assert_eq!(simulator.console_commands_run(), ["luareset"]);
        assert_eq!(session.read_lua_script().await.unwrap(), "print(\"hi\")\n");

        simulator.console_print("rpm 4000");
        simulator.console_print("LUA error [string \"x\"]:3: boom");
        let printed = session.poll_ecu_text().await.unwrap();
        assert_eq!(printed, ["rpm 4000", "LUA error [string \"x\"]:3: boom"]);
        assert!(
            session.poll_ecu_text().await.unwrap().is_empty(),
            "read once"
        );

        let err = session.send_lua_script("x".repeat(49)).await.unwrap_err();
        assert!(err.to_string().contains("at most 48"), "{err}");
    }

    #[tokio::test]
    async fn without_a_script_constant_or_connection_it_says_why() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) =
            connected_session(crate::test_fixtures::TOOTH_INI).await;
        let info = session.lua_info().await;
        assert_eq!(info.constant, None);
        assert!(info.blocker.unwrap().contains("no Lua script"));
        assert!(session.read_lua_script().await.is_err());
        assert!(info.api.is_empty(), "no list for an unknown ECU");

        *session.demo_mode.lock().await = true;
        let info = session.lua_info().await;
        assert_eq!(info.api.ecu, EcuType::FOME, "the demo tries FOME's list");
        assert_eq!(info.ecu, "FOME");
        assert_eq!(info.api.functions.len(), 77);
        assert!(info.blocker.unwrap().contains("demo"));
    }
}
