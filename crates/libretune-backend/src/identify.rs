//! Identifying an ECU before there is a project for it: read its signature
//! over a connection of its own (closed again, nothing installed), then find
//! the definition that goes with it. The Connect ECU wizard runs on these.

use libretune_core::ini::{EcuType, Endianness};
use libretune_core::protocol::{Connection, ConnectionConfig, ProtocolError};
use serde::Serialize;

use crate::online_ini::OnlineIniEntryResponse;
use crate::types::SignatureMatchType;
use crate::{Backend, BackendResult};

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
    use super::{clean_signature, published_ini_url, FoundIn};
    use crate::test_fixtures::{parse, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::protocol::ConnectionConfig;
    use libretune_core::simulator::EcuSimulator;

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
