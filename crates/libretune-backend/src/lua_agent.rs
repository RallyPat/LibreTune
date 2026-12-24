//! What an AI reads before it writes a Lua script (the script, and what this
//! ECU offers one), and the scripts other apps propose over MCP.
//!
//! A proposal is only kept here for the Lua tab to take: the user accepts or
//! rejects it there, and only the user sends a script to the ECU.

use std::collections::BTreeMap;
use std::path::PathBuf;

use libretune_core::ini::{Constant, DataType, EcuDefinition, Shape};
use libretune_core::lua_assist::{lua_sensors, LuaSeverity};
use libretune_core::pin_conflict::{is_pin_assignment_constant, is_unassigned_pin_label};
use libretune_core::tune::{TuneCache, TuneFile, TuneValue};
use serde_json::{json, Value};

use crate::cache_read::read_constant_from_cache_or_tune;
use crate::{Backend, BackendResult, Event};

/// The most channels one `read_lua_context` lists.
const CHANNELS_LISTED: usize = 60;

/// A script another app proposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedLua {
    pub script: String,
    pub reason: Option<String>,
}

/// How far the last proposal has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Not in the editor yet.
    Waiting,
    /// In the editor, not accepted or rejected.
    InEditor,
    Accepted,
    Rejected,
}

/// The last script another app proposed. A newer one replaces it.
#[derive(Debug)]
pub(crate) struct LuaProposal {
    /// The project it was written for (none in the demo): it isn't offered
    /// in another.
    project: Option<PathBuf>,
    proposed: ProposedLua,
    stage: Stage,
}

/// Whether a setting is one scripts use: "luaOutputPins1", "scriptTable1".
fn is_script_setting(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("lua") || name.starts_with("script")
}

/// Whether a setting is about the CAN bus: "canBaudRate", "can2TxPin", but
/// not "cancelLaunch".
fn is_can_setting(name: &str) -> bool {
    name.strip_prefix("can")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A text setting's value, from the tune's copy.
fn text_value(c: &Constant, tune: Option<&TuneFile>, cache: Option<&TuneCache>) -> Option<String> {
    if let Some(TuneValue::String(s)) = tune.and_then(|t| t.constants.get(&c.name)) {
        return Some(s.clone());
    }
    let raw = cache?.read_bytes(c.page, c.offset, c.shape.element_count() as u16)?;
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    Some(String::from_utf8_lossy(&raw[..end]).into_owned())
}

/// A setting as an AI reads it: its text, its picked option or its number.
/// `None` when it says nothing (an unused option, no text) or is an array.
fn setting_value(
    def: &EcuDefinition,
    c: &Constant,
    tune: Option<&TuneFile>,
    cache: Option<&TuneCache>,
) -> Option<Value> {
    if c.data_type == DataType::String {
        return text_value(c, tune, cache)
            .filter(|s| !s.trim().is_empty())
            .map(Value::from);
    }
    if c.shape != Shape::Scalar {
        return None;
    }
    let number = read_constant_from_cache_or_tune(&c.name, c, def.endianness, tune, cache);
    if c.data_type == DataType::Bits && !c.bit_options.is_empty() {
        let label = c.bit_options.get(number as usize)?;
        return (label != "INVALID").then(|| json!(label));
    }
    Some(json!(number))
}

/// Every pin the script pins' lists offer that no setting uses, by list:
/// "luaOutputPins" for luaOutputPins1…8.
fn free_pins(
    def: &EcuDefinition,
    used: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for c in def.constants.values() {
        if !is_script_setting(&c.name) || !is_pin_assignment_constant(c) {
            continue;
        }
        let list = c.name.trim_end_matches(|ch: char| ch.is_ascii_digit());
        out.entry(list.to_string()).or_insert_with(|| {
            c.bit_options
                .iter()
                .filter(|o| !is_unassigned_pin_label(o) && !used.contains_key(o.as_str()))
                .cloned()
                .collect()
        });
    }
    out
}

impl Backend {
    /// `read_lua_script`'s answer: the script, its size and how the last
    /// proposal over MCP went.
    pub(crate) async fn lua_script_json(&self) -> String {
        let info = self.lua_info().await;
        let script = match self.read_lua_script().await {
            Ok(script) => script,
            Err(e) => return json!({ "error": e.to_string() }).to_string(),
        };
        let connected = self.connection.lock().await.is_some();
        json!({
            "firmware": info.ecu,
            "script": script,
            "bytes": script.len(),
            "max_bytes": info.max_len,
            "read_from": if connected { "the ECU" } else { "the tune" },
            "last_proposal": self.lua_proposal_stage().await,
        })
        .to_string()
    }

    /// `read_lua_context`'s answer: what this ECU offers a script. `find`
    /// lists the channels whose name holds it, with their values now.
    pub(crate) async fn lua_context_json(&self, find: Option<&str>) -> String {
        let info = self.lua_info().await;
        let used = crate::pin_conflicts::scan_pins_in_use(self)
            .await
            .unwrap_or_default();
        let connected = self.connection.lock().await.is_some();
        let live = match find {
            Some(_) => self.get_realtime_data().await.unwrap_or_default(),
            None => Default::default(),
        };

        let def = self.definition.lock().await;
        let Some(def) = def.as_ref() else {
            return json!({ "error": "No INI definition loaded" }).to_string();
        };
        let Some(script) = info.constant.as_ref() else {
            return json!({ "error": format!("{} has no Lua script in its definition", info.ecu) })
                .to_string();
        };
        let cache = self.tune_cache.lock().await;
        let tune = self.current_tune.lock().await;

        let mut settings = BTreeMap::new();
        let mut can = BTreeMap::new();
        let mut arrays = Vec::new();
        for c in def.constants.values() {
            let group = if is_script_setting(&c.name) && c.name != *script {
                &mut settings
            } else if is_can_setting(&c.name) {
                &mut can
            } else {
                continue;
            };
            if c.data_type != DataType::String && c.shape != Shape::Scalar {
                arrays.push(c.name.as_str());
            } else if let Some(value) = setting_value(def, c, tune.as_ref(), cache.as_ref()) {
                group.insert(c.name.as_str(), value);
            }
        }
        arrays.sort_unstable();
        let mut tables: Vec<&str> = def
            .tables
            .values()
            .map(|t| t.name.as_str())
            .filter(|n| is_script_setting(n))
            .collect();
        tables.sort_unstable();

        let channels = match find.map(str::to_ascii_lowercase) {
            None => json!({
                "count": def.output_channels.len(),
                "note": "Call again with 'find' to list the ones whose name holds a word.",
            }),
            Some(word) => {
                let mut found: Vec<_> = def
                    .output_channels
                    .values()
                    .filter(|c| c.name.to_ascii_lowercase().contains(&word))
                    .collect();
                found.sort_unstable_by(|a, b| a.name.cmp(&b.name));
                json!({
                    "matching": found.len(),
                    "channels": found
                        .iter()
                        .take(CHANNELS_LISTED)
                        .map(|c| json!({
                            "name": c.name, "units": c.units, "now": live.get(&c.name),
                        }))
                        .collect::<Vec<_>>(),
                })
            }
        };

        json!({
            "firmware": info.ecu,
            "signature": def.signature,
            "connected": connected,
            "script_max_bytes": info.max_len,
            "sensors": lua_sensors(info.kind),
            "output_channels": channels,
            "script_settings": settings,
            "script_arrays": arrays,
            "script_tables": tables,
            "can_settings": can,
            "pins_in_use": used,
            "pins_no_setting_uses": free_pins(def, &used),
            "note": "Settings are the tune's. A pin no setting uses may still be wired \
                     to something on the board, or used by the script itself: ask the user.",
        })
        .to_string()
    }

    /// Another app proposes a whole new script: kept for the Lua tab, which
    /// the event tells about it. Refused when it can't run at all.
    pub async fn propose_lua_script(
        &self,
        script: String,
        reason: Option<String>,
    ) -> BackendResult<()> {
        let info = self.lua_info().await;
        if info.constant.is_none() {
            return Err(format!("{} has no Lua script in its definition", info.ecu).into());
        }
        if script.trim().is_empty() {
            return Err("propose_lua_script needs the whole script".into());
        }
        if script.len() > info.max_len {
            return Err(format!(
                "The script is {} bytes; the ECU keeps at most {}",
                script.len(),
                info.max_len
            )
            .into());
        }
        if let Some(error) = libretune_core::lua_assist::lua_check(&script, info.kind)
            .into_iter()
            .find(|i| i.severity == LuaSeverity::Error)
        {
            return Err(format!(
                "The script won't load: {}. Fix it with check_lua_script first",
                error.message.trim_end_matches('.')
            )
            .into());
        }
        let project = self.project_path().await;
        *self.lua_proposal.lock().await = Some(LuaProposal {
            project,
            proposed: ProposedLua { script, reason },
            stage: Stage::Waiting,
        });
        self.host.emit(Event::LuaProposed);
        Ok(())
    }

    /// The waiting script, for the Lua tab's editor; it is given once.
    pub async fn take_lua_proposal(&self) -> Option<ProposedLua> {
        let project = self.project_path().await;
        let mut kept = self.lua_proposal.lock().await;
        let p = kept
            .as_mut()
            .filter(|p| p.stage == Stage::Waiting && p.project == project)?;
        p.stage = Stage::InEditor;
        Some(p.proposed.clone())
    }

    /// The user accepted or rejected the script in the editor, for the app
    /// that proposed it to read.
    pub async fn decide_lua_proposal(&self, accepted: bool) {
        if let Some(p) = self.lua_proposal.lock().await.as_mut() {
            if p.stage == Stage::InEditor {
                p.stage = if accepted {
                    Stage::Accepted
                } else {
                    Stage::Rejected
                };
            }
        }
    }

    async fn lua_proposal_stage(&self) -> Option<&'static str> {
        let project = self.project_path().await;
        let kept = self.lua_proposal.lock().await;
        let p = kept.as_ref().filter(|p| p.project == project)?;
        Some(match p.stage {
            Stage::Waiting | Stage::InEditor => "waiting for the user",
            Stage::Accepted => "accepted into the editor; only the user sends it to the ECU",
            Stage::Rejected => "rejected",
        })
    }

    async fn project_path(&self) -> Option<PathBuf> {
        self.current_project
            .lock()
            .await
            .as_ref()
            .map(|p| p.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{is_can_setting, ProposedLua};
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use crate::{Backend, Event};
    use libretune_core::ini::EcuType;
    use libretune_core::tune::TuneValue;
    use serde_json::Value;
    use std::sync::Arc;

    const SCRIPT_INI: &str = r#"
[MegaTune]
signature = "FOME lua test 1"

[TunerStudio]
signature = "FOME lua test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 128

page = 1
injPin1 = bits, U08, 0, [0:2], "NONE", "PD1", "PD2", "PD3", "PD4", "INVALID", "INVALID", "INVALID"
luaOutputPins1 = bits, U08, 1, [0:2], "NONE", "PD1", "PD2", "PD3", "PD4", "INVALID", "INVALID", "INVALID"
luaOutputPins2 = bits, U08, 2, [0:2], "NONE", "PD1", "PD2", "PD3", "PD4", "INVALID", "INVALID", "INVALID"
scriptSetting1 = scalar, U08, 3, "", 1, 0, 0, 255, 0
scriptSettingName1 = string, ASCII, 4, 16
scriptCurve1 = array, U08, 20, [4], "", 1, 0, 0, 255, 0
canBaudRate = bits, U08, 24, [0:1], "125kbps", "250kbps", "500kbps", "1Mbps"
cancelLaunch = bits, U08, 25, [0:0], "false", "true"
luaScript = string, ASCII, 32, 64

[OutputChannels]
ochBlockSize = 8
rpm = scalar, U16, 4, "rpm", 1, 0
boostTarget = scalar, U16, 6, "kPa", 1, 0
"#;

    async fn session() -> (Backend, Arc<RecordingHost>, tempfile::TempDir) {
        let (session, host, dir) = session_with_project(SCRIPT_INI).await;
        session.definition.lock().await.as_mut().unwrap().ecu_type = EcuType::FOME;
        let mut tune = session.current_tune.lock().await;
        let tune_values = &mut tune.get_or_insert_with(Default::default).constants;
        for (name, value) in [
            ("injPin1", TuneValue::String("PD1".into())),
            ("luaOutputPins1", TuneValue::String("PD3".into())),
            ("luaOutputPins2", TuneValue::String("NONE".into())),
            ("scriptSetting1", TuneValue::Scalar(42.0)),
            ("scriptSettingName1", TuneValue::String("launchRpm".into())),
            ("canBaudRate", TuneValue::String("500kbps".into())),
            ("luaScript", TuneValue::String("print(1)".into())),
        ] {
            tune_values.insert(name.into(), value);
        }
        drop(tune);
        (session, host, dir)
    }

    fn parse(answer: String) -> Value {
        serde_json::from_str(&answer).unwrap()
    }

    #[tokio::test]
    async fn the_context_says_what_a_script_can_use() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session().await;
        let c = parse(session.lua_context_json(None).await);
        assert_eq!(c["firmware"], "FOME");
        assert_eq!(c["signature"], "FOME lua test 1");
        assert_eq!(c["connected"], false);
        assert_eq!(c["script_max_bytes"], 64);
        assert!(c["sensors"].as_array().unwrap().iter().any(|s| s == "Rpm"));
        assert_eq!(c["script_settings"]["scriptSetting1"], 42.0);
        assert_eq!(c["script_settings"]["scriptSettingName1"], "launchRpm");
        assert_eq!(c["script_settings"]["luaOutputPins1"], "PD3");
        assert!(c["script_settings"].get("luaScript").is_none());
        assert_eq!(c["script_arrays"], serde_json::json!(["scriptCurve1"]));
        assert_eq!(
            c["can_settings"],
            serde_json::json!({ "canBaudRate": "500kbps" })
        );
        assert_eq!(
            c["pins_in_use"],
            serde_json::json!({ "PD1": ["injPin1"], "PD3": ["luaOutputPins1"] })
        );
        assert_eq!(
            c["pins_no_setting_uses"],
            serde_json::json!({ "luaOutputPins": ["PD2", "PD4"] })
        );
        assert_eq!(c["output_channels"]["count"], 2);

        let c = parse(session.lua_context_json(Some("BOOST")).await);
        assert_eq!(c["output_channels"]["matching"], 1);
        assert_eq!(c["output_channels"]["channels"][0]["name"], "boostTarget");
        assert_eq!(c["output_channels"]["channels"][0]["units"], "kPa");
    }

    #[tokio::test]
    async fn a_proposal_waits_for_the_user_and_its_outcome_can_be_read() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session().await;
        let read = parse(session.lua_script_json().await);
        assert_eq!(read["script"], "print(1)");
        assert_eq!(
            (&read["bytes"], &read["max_bytes"]),
            (&8.into(), &64.into())
        );
        assert_eq!(read["read_from"], "the tune");
        assert_eq!(read["last_proposal"], Value::Null);
        assert_eq!(session.take_lua_proposal().await, None);

        session
            .propose_lua_script("print(2)".into(), Some("counts on".into()))
            .await
            .unwrap();
        assert!(host.events().contains(&Event::LuaProposed));
        let stage = |v: Value| v["last_proposal"].as_str().unwrap().to_string();
        assert!(stage(parse(session.lua_script_json().await)).starts_with("waiting"));
        session.decide_lua_proposal(true).await;
        assert_eq!(
            session.take_lua_proposal().await,
            Some(ProposedLua {
                script: "print(2)".into(),
                reason: Some("counts on".into()),
            }),
            "nothing is decided before the editor has it"
        );
        assert_eq!(session.take_lua_proposal().await, None, "given once");
        session.decide_lua_proposal(false).await;
        assert_eq!(stage(parse(session.lua_script_json().await)), "rejected");
        // Proposing never touched the script itself.
        assert_eq!(session.read_lua_script().await.unwrap(), "print(1)");
    }

    #[tokio::test]
    async fn a_script_that_cannot_run_is_not_taken() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session().await;
        for (script, why) in [
            ("  ", "whole script"),
            ("local x = (", "won't load"),
            (&"-".repeat(65) as &str, "at most 64"),
        ] {
            let e = session.propose_lua_script(script.into(), None).await;
            assert!(e.unwrap_err().to_string().contains(why), "{script}");
        }
        assert!(!host.events().contains(&Event::LuaProposed));

        let (session, _host, _dir) = session_with_project(crate::test_fixtures::TOOTH_INI).await;
        let e = session.propose_lua_script("print(1)".into(), None).await;
        assert!(e.unwrap_err().to_string().contains("no Lua script"));
        assert!(session.lua_context_json(None).await.contains("error"));
    }

    #[tokio::test]
    async fn a_proposal_is_not_offered_in_another_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session().await;
        session
            .propose_lua_script("print(2)".into(), None)
            .await
            .unwrap();
        *session.current_project.lock().await = None;
        assert_eq!(session.take_lua_proposal().await, None);
        assert_eq!(session.lua_proposal_stage().await, None);
    }

    #[test]
    fn can_settings_are_told_from_words_starting_with_can() {
        assert!(is_can_setting("canBaudRate") && is_can_setting("can2TxPin"));
        assert!(!is_can_setting("cancelLaunch") && !is_can_setting("scan"));
    }
}
