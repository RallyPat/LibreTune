//! Identifying an ECU before there is a project for it: read its signature
//! over a connection of its own (closed again, nothing installed), then find
//! the definition that goes with it. The Connect ECU wizard runs on these.

use libretune_core::ini::{EcuType, Endianness};
use libretune_core::protocol::{Connection, ConnectionConfig, ProtocolError};
use serde::Serialize;

use crate::online_ini::OnlineIniEntryResponse;
use crate::signature::compare_signatures_with_prefix;
use crate::types::SignatureMatchType;
use crate::{Backend, BackendResult};

/// What to call the firmware with this signature in a sentence: its name and
/// date for the rusEFI family ("FOME 2026.06.03"), whose signatures also hold
/// the branch, the board and a hash. Else the signature itself.
pub fn firmware_name(signature: &str) -> String {
    let kind = EcuType::detect(signature, None);
    if matches!(kind, EcuType::RusEFI | EcuType::FOME | EcuType::EpicEFI) {
        let parts: Vec<&str> = signature.split(['.', ' ']).collect();
        let date = parts.windows(3).find(|w| {
            let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
            digits(w[0], 4) && digits(w[1], 2) && digits(w[2], 2)
        });
        return match date {
            Some(d) => format!("{} {}", kind.display_name(), d.join(".")),
            None => kind.display_name().to_string(),
        };
    }
    signature.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The signature as an ECU sends it, ready to compare and to build a URL
/// from: control characters (a trailing NUL some firmwares pad with) dropped
/// and the ends trimmed.
pub fn clean_signature(signature: &str) -> String {
    signature
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// Where the firmware itself publishes the definition for `signature`, and
/// the online source it counts as. rusEFI and FOME publish one per build at
/// a path made from the signature ("rusEFI master.2026.08.17.mre_f4.245" →
/// `…/rusefi/master/2026/08/17/mre_f4/245.ini`); Speeduino one for the
/// current release.
pub fn published_ini_url(signature: &str) -> Option<(String, &'static str)> {
    let sig = clean_signature(signature).to_lowercase();
    let first = sig.split([' ', '.']).next().unwrap_or_default();
    if first == "rusefi" || first == "fome" {
        let path = sig.replace([' ', '.'], "/");
        return Some((
            format!("https://rusefi.com/online/ini/{path}.ini"),
            "rusefi",
        ));
    }
    if sig.starts_with("speeduino") {
        return Some((
            "https://raw.githubusercontent.com/noisymime/speeduino/master/reference/speeduino.ini"
                .into(),
            "speeduino",
        ));
    }
    None
}

/// What a serial port said when asked for an ECU's signature.
#[derive(Debug, Clone, PartialEq)]
pub enum Probe {
    Answered {
        signature: String,
        baud: u32,
        /// How it goes with the loaded definition; `None` without one.
        fits: Option<SignatureMatchType>,
    },
    /// Nothing at any speed asked.
    Silent,
    /// Something came back that no ECU says: another device, or a speed
    /// that wasn't asked.
    Garbled,
    /// The port couldn't be opened because another program has it.
    Busy,
    /// The user isn't allowed to use the port (Linux): what to do about it.
    NotAllowed(String),
    /// It couldn't be opened, or failed: why.
    Failed(String),
}

/// How long each question waits for its answer.
const PROBE_TIMEOUT_MS: u64 = 1000;

/// Whether `text` could be a signature: a few printable characters, among
/// them a run of letters. The legacy protocol has no checksum, so at the
/// wrong speed line noise comes back as an "answer".
pub fn looks_like_signature(text: &str) -> bool {
    let text = clean_signature(text);
    let run = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::len)
        .max()
        .unwrap_or(0);
    text.chars().all(|c| c.is_ascii_graphic() || c == ' ')
        && text.chars().any(|c| c.is_ascii_alphabetic())
        && run >= 3
}

/// What an error from opening or asking a port says about it.
fn probe_error(e: &str) -> Probe {
    let lower = e.to_lowercase();
    if lower.contains("permission denied") {
        Probe::NotAllowed(e.to_string())
    } else if [
        "busy",
        "access is denied",
        "access denied",
        "exclusive lock",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        Probe::Busy
    } else if lower.contains("timeout") || lower.contains("timed out") {
        Probe::Silent
    } else if lower.contains("invalid response") || lower.contains("crc") {
        Probe::Garbled
    } else {
        Probe::Failed(e.to_string())
    }
}

/// Where a definition for the ECU came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum FoundIn {
    /// The INI library: its signature is the ECU's.
    Library { exact: bool },
    /// The firmware's own published definition, just downloaded.
    Published { url: String },
}

/// A definition in the library, ready for `create_project`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FoundDefinition {
    pub id: String,
    pub name: String,
    pub signature: String,
    pub found_in: FoundIn,
}

/// What looking for the ECU's definition found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DefinitionSearch {
    pub found: Option<FoundDefinition>,
    /// The published definition's URL and why it couldn't be had.
    pub published_failed: Option<(String, String)>,
    /// Online candidates, when nothing was found.
    pub online: Vec<OnlineIniEntryResponse>,
}

impl Backend {
    /// The signature of the ECU `config` reaches, read over a connection
    /// that is closed again: nothing is installed, no project is needed.
    pub async fn read_ecu_signature(&self, config: ConnectionConfig) -> BackendResult<String> {
        self.read_ecu_signature_with(config, |conn| conn.connect())
            .await
    }

    /// [`Backend::read_ecu_signature`], with `open` reaching the ECU (tests
    /// pass a simulator's channel).
    pub async fn read_ecu_signature_with<F>(
        &self,
        config: ConnectionConfig,
        open: F,
    ) -> BackendResult<String>
    where
        F: FnOnce(&mut Connection) -> Result<(), ProtocolError> + Send + 'static,
    {
        let mut conn = crate::connect_to_ecu::handshake_on_thread(
            config,
            None,
            Endianness::default(),
            EcuType::Unknown,
            open,
        )
        .await?;
        let signature = conn.signature().map(clean_signature);
        conn.disconnect();
        match signature {
            Some(s) if !s.is_empty() => Ok(s),
            _ => Err("The ECU answered, but without a signature"
                .to_string()
                .into()),
        }
    }

    /// Ask the serial port `port` for an ECU at each of `speeds` until one
    /// answers. Every connection is closed again; nothing is written.
    pub async fn probe_port(&self, port: String, speeds: Vec<u32>) -> Probe {
        self.probe_with(speeds, move |baud| {
            let config = ConnectionConfig {
                port_name: port.clone(),
                baud_rate: baud,
                timeout_ms: PROBE_TIMEOUT_MS,
                ..Default::default()
            };
            (config, |conn: &mut Connection| conn.connect())
        })
        .await
    }

    /// [`Backend::probe_port`], with `reach` giving the way to the ECU at a
    /// speed (tests pass a simulator's channel).
    async fn probe_with<R, F>(&self, speeds: Vec<u32>, reach: R) -> Probe
    where
        R: Fn(u32) -> (ConnectionConfig, F),
        F: FnOnce(&mut Connection) -> Result<(), ProtocolError> + Send + 'static,
    {
        // As the loaded definition speaks: asking a Speeduino the way a
        // rusEFI is asked gets another answer.
        let (protocol, endianness, ecu_type, expected) = {
            let def = self.definition.lock().await;
            let def = def.as_ref();
            (
                def.map(|d| d.protocol.clone()),
                def.map(|d| d.endianness).unwrap_or_default(),
                def.map(|d| d.ecu_type).unwrap_or(EcuType::Unknown),
                def.map(|d| (d.signature.clone(), d.signature_prefix.clone())),
            )
        };
        let mut outcome = Probe::Silent;
        for baud in speeds {
            let (config, open) = reach(baud);
            let answer = crate::connect_to_ecu::handshake_on_thread(
                config,
                protocol.clone(),
                endianness,
                ecu_type,
                open,
            )
            .await;
            match answer {
                Ok(mut conn) => {
                    let signature = conn.signature().map(clean_signature).unwrap_or_default();
                    conn.disconnect();
                    if looks_like_signature(&signature) {
                        let fits = expected.as_ref().map(|(ini, prefix)| {
                            compare_signatures_with_prefix(&signature, ini, prefix.as_deref())
                        });
                        return Probe::Answered {
                            signature,
                            baud,
                            fits,
                        };
                    }
                    outcome = Probe::Garbled;
                }
                Err(e) => match probe_error(&e) {
                    // The same at any speed.
                    p @ (Probe::Busy | Probe::NotAllowed(_) | Probe::Failed(_)) => return p,
                    Probe::Garbled => outcome = Probe::Garbled,
                    _ => {}
                },
            }
        }
        outcome
    }

    /// The definition for `signature`: from the library (an exact match,
    /// else a close one), else the firmware's published one, downloaded into
    /// the library; else the online candidates to pick from.
    pub async fn find_definition(&self, signature: String) -> BackendResult<DefinitionSearch> {
        let signature = clean_signature(&signature);
        let matches = self.find_matching_inis(signature.clone()).await?;
        let best = matches
            .iter()
            .find(|m| m.match_type == SignatureMatchType::Exact)
            .or_else(|| {
                matches
                    .iter()
                    .find(|m| m.match_type == SignatureMatchType::Partial)
            });
        if let Some(m) = best {
            return Ok(DefinitionSearch {
                found: Some(FoundDefinition {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    signature: m.signature.clone(),
                    found_in: FoundIn::Library {
                        exact: m.match_type == SignatureMatchType::Exact,
                    },
                }),
                ..Default::default()
            });
        }
        let mut search = DefinitionSearch::default();
        if let Some((url, source)) = published_ini_url(&signature) {
            let name = url
                .rsplit('/')
                .next()
                .filter(|n| !n.is_empty())
                .unwrap_or("definition.ini")
                .to_string();
            let fetched = async {
                let path = self
                    .download_ini(url.clone(), name.clone(), source.into())
                    .await?;
                self.import_ini(path).await
            }
            .await;
            match fetched {
                Ok(entry) => {
                    search.found = Some(FoundDefinition {
                        id: entry.id,
                        name: entry.name,
                        signature: entry.signature,
                        found_in: FoundIn::Published { url },
                    });
                    return Ok(search);
                }
                Err(e) => search.published_failed = Some((url, e.to_string())),
            }
        }
        search.online = self
            .search_online_inis(Some(signature))
            .await
            .map(|r| r.entries)
            .unwrap_or_default();
        Ok(search)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clean_signature, firmware_name, looks_like_signature, probe_error, published_ini_url,
        FoundIn, Probe,
    };
    use crate::test_fixtures::{parse, INI_SYMBOLS, TEST_INI};
    use crate::types::SignatureMatchType;
    use crate::Backend;
    use libretune_core::protocol::{Connection, ConnectionConfig, ProtocolError};
    use libretune_core::simulator::EcuSimulator;

    #[test]
    fn firmware_is_called_by_its_name_and_date() {
        let name = firmware_name;
        assert_eq!(
            name("rusEFI master.2026.05.01.proteus_f7.7654321"),
            "rusEFI 2026.05.01"
        );
        // A build without a branch name has two dots there.
        assert_eq!(
            name("rusEFI (FOME) .2026.06.03.uaefi.11"),
            "FOME 2026.06.03"
        );
        assert_eq!(name("speeduino 202501"), "speeduino 202501");
        assert_eq!(name("MS2Extra  comms342hU"), "MS2Extra comms342hU");
    }

    #[test]
    fn a_signature_loses_its_padding() {
        assert_eq!(clean_signature(" speeduino 202501\0"), "speeduino 202501");
        assert_eq!(clean_signature("rusEFI\r\n"), "rusEFI");
        assert_eq!(clean_signature("\u{7f}"), "");
    }

    #[test]
    fn rusefi_fome_and_speeduino_publish_their_definitions() {
        assert_eq!(
            published_ini_url("rusEFI master.2026.08.17.mre_f4.2452009527\0"),
            Some((
                "https://rusefi.com/online/ini/rusefi/master/2026/08/17/mre_f4/2452009527.ini"
                    .into(),
                "rusefi"
            ))
        );
        assert!(published_ini_url("FOME 2025.01.proteus_f4.1")
            .unwrap()
            .0
            .ends_with("/fome/2025/01/proteus_f4/1.ini"));
        assert_eq!(
            published_ini_url("speeduino 202501").map(|(_, s)| s),
            Some("speeduino")
        );
        assert_eq!(published_ini_url("MS3 Format 0566.07"), None);
        assert_eq!(published_ini_url("rusEFIish thing"), None);
    }

    #[tokio::test]
    async fn the_signature_is_read_and_the_link_closed_again() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let simulator = EcuSimulator::from_definition(&parse(TEST_INI));
        let channel = simulator.channel();
        let signature = session
            .read_ecu_signature_with(ConnectionConfig::default(), move |conn| {
                conn.connect_with_channel(Box::new(channel))
            })
            .await
            .unwrap();
        // The simulator answers as a Speeduino, whatever the INI says.
        assert_eq!(signature, "Speeduino 2025.04-dev");
        assert!(
            session.connection.lock().await.is_none(),
            "nothing installed"
        );
    }

    #[test]
    fn line_noise_is_no_signature() {
        for real in [
            "speeduino 202501",
            "MS3 Format 0566.07 ",
            "rusEFI master.1",
            "FOME\0",
        ] {
            assert!(looks_like_signature(real), "{real}");
        }
        for noise in [
            "",
            "\u{fffd}x\u{fffd}",
            "~ x",
            "12",
            "\0\0\0",
            "é speeduino",
        ] {
            assert!(!looks_like_signature(noise), "{noise}");
        }
    }

    #[test]
    fn a_ports_error_says_what_is_wrong_with_it() {
        assert_eq!(
            probe_error("Serial port error: Device or resource busy"),
            Probe::Busy
        );
        assert_eq!(
            probe_error("Serial port error: Access is denied."),
            Probe::Busy
        );
        let refused = ProtocolError::PortNotAllowed {
            port: "/dev/ttyACM0".into(),
            help: "Log out and in again.".into(),
        };
        let Probe::NotAllowed(why) = probe_error(&refused.to_string()) else {
            panic!("{refused}");
        };
        assert!(why.contains("/dev/ttyACM0") && why.contains("Log out"));
        assert_eq!(probe_error("Connection timeout"), Probe::Silent);
        assert_eq!(probe_error("Invalid response from ECU"), Probe::Garbled);
        assert!(matches!(probe_error("No such file"), Probe::Failed(_)));
    }

    #[tokio::test]
    async fn a_port_is_asked_at_each_speed_until_one_answers() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        let simulator = EcuSimulator::from_definition(&def);
        *session.definition.lock().await = Some(def);
        type Open = Box<dyn FnOnce(&mut Connection) -> Result<(), ProtocolError> + Send>;
        let asked = std::sync::Mutex::new(Vec::new());
        let reach = |baud: u32| {
            asked.lock().unwrap().push(baud);
            let channel = simulator.channel();
            let open: Open = if baud == 57_600 {
                Box::new(move |c| c.connect_with_channel(Box::new(channel)))
            } else {
                Box::new(|_| Err(ProtocolError::Timeout))
            };
            (ConnectionConfig::default(), open)
        };
        let found = session
            .probe_with(vec![115_200, 57_600, 9_600], reach)
            .await;
        let Probe::Answered { baud, fits, .. } = found else {
            panic!("{found:?}");
        };
        assert_eq!(baud, 57_600);
        assert_eq!(fits, Some(SignatureMatchType::Exact));
        assert_eq!(*asked.lock().unwrap(), vec![115_200, 57_600]);
        assert_eq!(session.probe_with(vec![9_600], reach).await, Probe::Silent);
        // A project for another firmware is told so.
        if let Some(def) = session.definition.lock().await.as_mut() {
            def.signature = "rusEFI other.1".into();
        }
        let found = session.probe_with(vec![57_600], reach).await;
        assert!(matches!(
            found,
            Probe::Answered {
                fits: Some(SignatureMatchType::Mismatch),
                ..
            }
        ));
        // Held by another program: no need to ask again slower.
        asked.lock().unwrap().clear();
        let busy = |baud: u32| {
            asked.lock().unwrap().push(baud);
            let open: Open = Box::new(|_| Err(ProtocolError::SerialError("busy".into())));
            (ConnectionConfig::default(), open)
        };
        assert_eq!(
            session.probe_with(vec![115_200, 9_600], busy).await,
            Probe::Busy
        );
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(session.connection.lock().await.is_none());
    }

    #[tokio::test]
    async fn the_librarys_definition_is_found_first() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        session.init_ini_repository().await.unwrap();
        let source = session.app_data_dir().join("loader.ini");
        std::fs::write(&source, TEST_INI).unwrap();
        let entry = session
            .import_ini(source.to_string_lossy().into_owned())
            .await
            .unwrap();
        let search = session
            .find_definition("loader test 1\0".into())
            .await
            .unwrap();
        let found = search.found.unwrap();
        assert_eq!(found.id, entry.id);
        assert_eq!(found.found_in, FoundIn::Library { exact: true });
        assert!(search.online.is_empty());
    }
}
