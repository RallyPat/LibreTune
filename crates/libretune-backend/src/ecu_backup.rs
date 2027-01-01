//! A copy of the connected ECU's memory, saved before the project's
//! definition is swapped for another (the signature mismatch dialog).

use crate::connection::set_conn_lock_holder;
use crate::{Backend, BackendResult};
use libretune_core::ini::signature::is_same_firmware;
use libretune_core::tune::{TuneCache, TuneFile};
use std::path::PathBuf;

/// Where an ECU backup goes: `ecuBackups/` in the project folder, named by
/// the ECU's signature and the time.
fn backup_path(project: &std::path::Path, signature: &str, at: chrono::NaiveDateTime) -> PathBuf {
    let name: String = signature
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('_');
    let name = if name.is_empty() { "ECU" } else { name };
    project
        .join("ecuBackups")
        .join(format!("{name}_{}.msq", at.format("%Y-%m-%d_%H.%M.%S")))
}

impl Backend {
    /// Read every page from the connected ECU and save them to a file in the
    /// project, as they are: nothing the session holds changes (the tune
    /// shown, the cache, the project's tune file, its "modified" flag).
    ///
    /// The pages are laid out as the loaded definition says, which may not be
    /// the ECU's; the file is the bytes, kept so they can be written back.
    /// Returns the file's path.
    pub async fn backup_ecu_tune(&self) -> BackendResult<String> {
        let folder = self
            .current_project
            .lock()
            .await
            .as_ref()
            .map(|p| p.path.clone())
            .ok_or("No project is open")?;
        let (n_pages, page_sizes) = {
            let def = self.definition.lock().await;
            let def = def.as_ref().ok_or("Definition not loaded")?;
            (def.n_pages, def.protocol.page_sizes.clone())
        };

        set_conn_lock_holder("backup_ecu_tune");
        let read = {
            let mut conn_guard = self.connection.lock().await;
            match conn_guard.as_mut() {
                None => Err("Not connected to an ECU".to_string()),
                Some(conn) => {
                    let signature = conn.signature().unwrap_or_default().to_string();
                    let mut tune = TuneFile::new(&signature);
                    let mut failed = None;
                    for page in 0..n_pages {
                        if page_sizes.get(page as usize).copied().unwrap_or(0) == 0 {
                            continue;
                        }
                        match conn.read_page(page) {
                            Ok(data) => {
                                tune.pages.insert(page, data);
                            }
                            Err(e) => {
                                failed = Some(format!("Couldn't read page {page}: {e}"));
                                break;
                            }
                        }
                    }
                    match failed {
                        Some(e) => Err(e),
                        None => Ok((signature, tune)),
                    }
                }
            }
        };
        set_conn_lock_holder("(none)");
        let (signature, mut tune) = read?;
        self.name_values(&mut tune).await;
        tune.touch();

        let path = backup_path(&folder, &signature, chrono::Local::now().naive_local());
        let write = path.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if let Some(parent) = write.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Couldn't make the backup folder: {e}"))?;
            }
            tune.save(&write)
                .map_err(|e| format!("Couldn't save the backup: {e}"))
        })
        .await
        .map_err(|e| format!("The backup failed: {e}"))??;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Add to `tune`, an ECU's pages, its values by name and how it is laid
    /// out, if the definition is for that ECU: pages alone can't be read
    /// after a firmware update.
    async fn name_values(&self, tune: &mut TuneFile) {
        let Some(mut def) = self.definition.lock().await.clone() else {
            return;
        };
        let prefix = def.signature_prefix.as_deref();
        if !is_same_firmware(&tune.signature, &def.signature, prefix) {
            return;
        }
        let mut cache = TuneCache::from_definition(&def);
        for (page, data) in &tune.pages {
            cache.load_page(*page, data.clone());
        }
        crate::tune_apply::resolve_scales_for_tune(&mut def, None, Some(&cache));
        crate::save_tune::copy_cache_into_tune(tune, &cache, &def);
        libretune_core::tune::layout::mark_layout(tune, &def, "definition.ini");
    }
}

#[cfg(test)]
mod tests {
    use super::backup_path;
    use crate::test_fixtures::{connect_simulator, session_with_project, INI_SYMBOLS, TEST_INI};
    use libretune_core::tune::TuneFile;
    use std::sync::Arc;

    #[test]
    fn a_backup_is_named_by_the_ecu_and_the_time() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 12)
            .unwrap()
            .and_hms_opt(15, 4, 5)
            .unwrap();
        let path = backup_path(std::path::Path::new("proj"), "rusEFI 2025.06/x y", at);
        let rel: Vec<_> = path
            .iter()
            .map(|c| c.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            rel,
            [
                "proj",
                "ecuBackups",
                "rusEFI_2025.06_x_y_2026-12-12_15.04.05.msq"
            ]
        );
        let unnamed = backup_path(std::path::Path::new("p"), " ", at);
        assert!(unnamed.ends_with("ECU_2026-12-12_15.04.05.msq"));
    }

    #[tokio::test]
    async fn a_backup_saves_the_ecus_pages_and_changes_nothing_else() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let _simulator = connect_simulator(&session).await;
        let ecu = crate::test_fixtures::ecu_page(&session, 0).await;
        let before_tune = session.current_tune.lock().await.clone().map(|t| t.pages);
        let before_path = session.current_tune_path.lock().await.clone();
        let before_modified = *session.tune_modified.lock().await;

        let saved = session.backup_ecu_tune().await.unwrap();

        let file = TuneFile::load(&saved).unwrap();
        assert_eq!(file.pages.get(&0), Some(&ecu));
        assert!(std::path::Path::new(&saved)
            .parent()
            .unwrap()
            .ends_with("ecuBackups"));
        assert_eq!(
            session.current_tune.lock().await.clone().map(|t| t.pages),
            before_tune
        );
        assert_eq!(*session.current_tune_path.lock().await, before_path);
        assert_eq!(*session.tune_modified.lock().await, before_modified);
    }

    #[tokio::test]
    async fn without_a_connection_there_is_nothing_to_back_up() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let e = session.backup_ecu_tune().await.unwrap_err().to_string();
        assert!(e.contains("Not connected"), "{e}");
    }

    /// The app connects to this ECU with this definition, so it can also read
    /// the copy it made of it.
    #[tokio::test]
    async fn a_backup_of_an_ecu_the_definition_is_for_can_be_loaded() {
        let _symbols = INI_SYMBOLS.lock().await;
        let prefix = "signature = \"loader test 1\"\nsignaturePrefix = \"loader\"";
        for (ini, ecu) in [
            (TEST_INI.to_string(), "Loader-Test 1"),
            (
                TEST_INI.replacen("signature = \"loader test 1\"", prefix, 1),
                "loader test 1b",
            ),
        ] {
            let (session, _host, _dir) = session_with_project(&ini).await;
            let session = Arc::new(session);
            let simulator = libretune_core::simulator::EcuSimulator::from_definition(
                &crate::test_fixtures::parse(&TEST_INI.replace("loader test 1", ecu)),
            );
            let channel = simulator.channel();
            session
                .connect_with(Default::default(), move |c| {
                    c.connect_with_channel(Box::new(channel))
                })
                .await
                .unwrap();
            let mut raw = TuneFile::new(ecu);
            raw.pages.insert(0, vec![9; 16]);
            let older = _dir.path().join("older.msq");
            raw.save(&older).unwrap();

            // One made before backups said how they are laid out.
            for path in [
                session.backup_ecu_tune().await.unwrap(),
                older.to_string_lossy().into_owned(),
            ] {
                let loaded = session.load_tune(path).await;
                assert!(loaded.is_ok(), "{ecu}: {:?}", loaded.err());
            }
        }
    }
}
