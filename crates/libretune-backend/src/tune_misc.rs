//! String constant edits, and choosing between the project's and the ECU's
//! tune after a mismatch.

use crate::events::{Event, TuneSource};
use crate::tune_apply::materialize_project_pages;
use crate::{Backend, BackendResult};
use libretune_core::ini::DataType;
use libretune_core::tune::TuneFile;
use std::sync::Arc;

/// Snapshot the project's tune path plus the signature to stamp on it.
///
/// Lock order: `definition` **before** `current_project`, the convention
/// `project_mgmt.rs` documents and `save_tune.rs` follows. Taking them the
/// other way round (which `use_project_tune` used to do) closes an AB-BA
/// cycle against `save_tune`, and `tokio::Mutex` is FIFO-fair so neither
/// side yields. `definition` is released before `current_project` is taken,
/// so the two are never held together at all.
pub(crate) async fn project_tune_target(
    session: &Backend,
) -> Result<(std::path::PathBuf, String), String> {
    let def_signature = {
        let def_guard = session.definition.lock().await;
        def_guard.as_ref().map(|d| d.signature.clone())
    };

    let project_guard = session.current_project.lock().await;
    let project = project_guard.as_ref().ok_or("No project loaded")?;
    let tune_path = project.current_tune_path();
    let ini_signature = def_signature.unwrap_or_else(|| project.config.signature.clone());
    Ok((tune_path, ini_signature))
}

impl Backend {
    /// Merge the project's tune onto the ECU's, write and burn it; an entry
    /// and a burn marker in the change history.
    ///
    /// A tune made for other firmware (see [`crate::carry_over`]) is brought
    /// over by name and written, but not burned: the user looks at it first.
    ///
    /// Returns: whether it was burned
    pub async fn use_project_tune(self: &Arc<Self>) -> BackendResult<bool> {
        use libretune_core::tune::history::{Mark, Source};
        self.record_history(Source::You).await;
        let mut carried = false;
        let done = self.use_project_tune_inner(&mut carried).await;
        let what = if carried {
            "Your tune, brought over to the new firmware"
        } else {
            "The project's tune, sent to the ECU"
        };
        self.record_history_as(Source::Loaded, what.into()).await;
        done?;
        if !carried {
            self.mark_history(Mark::Burned).await;
        }
        Ok(!carried)
    }

    /// Update a string-type constant
    pub async fn update_constant_string(&self, name: String, value: String) -> BackendResult<()> {
        // Snapshot only what we need from the definition, then drop the lock
        // before doing any ECU I/O below — holding it across a blocking
        // conn.write_memory() call starves every other command that needs the
        // definition. This command is also used by LuaConsole's script-upload
        // flow ("Upload + Burn + Reset"), not just direct string-constant edits.
        let constant = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;

            let constant = def
                .constants
                .get(&name)
                .ok_or_else(|| format!("Constant {} not found", name))?
                .clone();

            // Validate it's a string type
            if constant.data_type != DataType::String {
                return Err(format!("Constant {} is not a string type", name).into());
            }

            constant
        };

        let max_len = constant.size_bytes();
        if max_len == 0 {
            return Err(format!("String constant {} has zero length", name).into());
        }

        // Encode string to bytes: fixed-length, null-padded
        let mut raw_data = vec![0u8; max_len];
        let copy_len = value.len().min(max_len);
        raw_data[..copy_len].copy_from_slice(&value.as_bytes()[..copy_len]);
        // Remaining bytes are already 0 (null padding)

        // Write to TuneCache if available
        let mut cache_guard = self.tune_cache.lock().await;
        if let Some(cache) = cache_guard.as_mut() {
            cache.write_bytes(constant.page, constant.offset, &raw_data);
        }

        // Update TuneFile in memory
        let mut tune_guard = self.current_tune.lock().await;
        if let Some(tune) = tune_guard.as_mut() {
            tune.patch_page_bytes(constant.page, constant.offset, &raw_data);
            tune.constants.insert(
                name.clone(),
                libretune_core::tune::TuneValue::String(value.clone()),
            );
        }

        // Mark tune as modified
        *self.tune_modified.lock().await = true;

        // Write to ECU if connected
        let mut conn_guard = self.connection.lock().await;
        if let Some(conn) = conn_guard.as_mut() {
            let params = libretune_core::protocol::commands::WriteMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: constant.offset,
                data: raw_data,
            };
            // A failed ECU write must not report success: the cache, `current_tune`
            // and `tune_modified` are already committed at this point, so swallowing
            // the error leaves the app's copy silently diverged from the ECU.
            // Offline editing is the `conn_guard == None` case above, not this one.
            conn.write_memory(params)
                .map_err(|e| format!("Failed to write string constant '{name}' to ECU: {e}"))?;
        }

        tracing::debug!("Updated string constant '{}' ({} bytes)", name, value.len());

        Ok(())
    }

    /// Use LibreTune / project settings: merge MSQ constants onto the ECU base, save, write, burn.
    ///
    /// Never bulk-writes zero-padded "project pages" from Load Tune — that corrupts the ECU.
    /// `carried` is set when the tune came from other firmware.
    async fn use_project_tune_inner(self: &Arc<Self>, carried: &mut bool) -> BackendResult<()> {
        let (tune_path, _) = project_tune_target(self).await?;

        let project_msq = if tune_path.exists() {
            TuneFile::load(&tune_path).map_err(|e| format!("Failed to load project tune: {}", e))?
        } else {
            return Err("Project tune file not found".into());
        };

        // Safe pages = ECU base (from mismatch snapshot) + MSQ constants / full pageData.
        // Without one, the cache's: the ECU's pages since the sync, with a
        // tune loaded from a file (which may have no images) written over them.
        let snapshot = self
            .tune_mismatch_snapshot
            .lock()
            .await
            .as_ref()
            .map(|s| s.ecu_pages.clone());
        let ecu_base = match snapshot {
            Some(pages) => pages,
            None => {
                let cache_guard = self.tune_cache.lock().await;
                let tune_guard = self.current_tune.lock().await;
                let mut pages = tune_guard
                    .as_ref()
                    .map(|t| t.pages.clone())
                    .unwrap_or_default();
                if let Some(cache) = cache_guard.as_ref() {
                    pages.extend(
                        (0..cache.page_count())
                            .filter_map(|p| Some((p, cache.get_page(p)?.to_vec()))),
                    );
                }
                pages
            }
        };

        if ecu_base.is_empty() {
            return Err(
                "No ECU page data available to merge. Connect and sync first, then choose LibreTune settings."
                    .into(),
            );
        }

        let (merged_pages, from_other_firmware) = {
            let mut def_guard = self.definition.lock().await;
            let def = def_guard.as_mut().ok_or("Definition not loaded")?;
            let other = crate::carry_over::carried_over(def, &project_msq).is_some();
            (
                materialize_project_pages(def, &project_msq, &ecu_base),
                other,
            )
        };
        if from_other_firmware {
            self.keep_carried_tune(&project_msq).await?;
            *carried = true;
        }

        {
            // Lock order: definition, cache, tune, path (see `save_tune`).
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let mut cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_mut() {
                for (page_num, page_data) in &merged_pages {
                    cache.load_page(*page_num, page_data.clone());
                }
            }
            // From here on it's a tune for this firmware, with a value for
            // every setting.
            let mut tune = crate::carry_over::fit_to(def, project_msq);
            tune.constants
                .retain(|name, _| def.constants.contains_key(name));
            tune.signature = def.signature.clone();
            tune.pages = merged_pages;
            *self.current_tune.lock().await = Some(tune);
        }
        self.save_tune_to_project().await?;
        *self.tune_mismatch_snapshot.lock().await = None;

        self.host.emit(Event::TuneLoaded(TuneSource::Project));

        if self.connection.lock().await.is_none() {
            return Ok(());
        }
        // Writes every page and restarts the realtime stream on both paths,
        // and burns once unless the user is to look at the tune first — do
        // not burn again here.
        //
        // No pin-conflict scan runs on this path, matching the previous
        // `burn_to_ecu(.., force = true)`: loading an existing tune is not a
        // pin-assignment action, so the lint must not block persisting a tune
        // the user already runs. Interactive conflict resolution lives in
        // BurnDialog, which surfaces the same scan with an explicit
        // acknowledge-and-force checkbox before its own burn.
        let written = if *carried {
            self.write_project_tune_to_ecu_inner(false).await
        } else {
            self.write_project_tune_to_ecu().await
        };
        written
            .map_err(|e| format!("Saved CurrentTune.msq, but failed to write to ECU: {}", e).into())
    }

    /// Use ECU settings: overwrite CurrentTune.msq on disk with the ECU tune.
    ///
    /// Must use the mismatch snapshot's ECU pages. Saving via `save_tune_to_project`
    /// alone is wrong after a mismatch: cache/`current_tune` hold *project* pages,
    /// and stale MSQ constants are left in place. On the next connect those stale
    /// constants get re-applied whenever `<pageData>` is not exact-length-complete,
    /// so the mismatch dialog returns forever.
    pub async fn use_ecu_tune(&self) -> BackendResult<()> {
        use libretune_core::tune::history::Source;
        self.record_history(Source::You).await;
        let used = self.use_ecu_tune_inner().await;
        self.record_history_as(Source::Ecu, "The ECU's tune".into())
            .await;
        used
    }

    async fn use_ecu_tune_inner(&self) -> BackendResult<()> {
        let tune_path = {
            let project_guard = self.current_project.lock().await;
            project_guard
                .as_ref()
                .ok_or("No project loaded")?
                .current_tune_path()
        };

        let ecu_pages = {
            let snapshot_guard = self.tune_mismatch_snapshot.lock().await;
            snapshot_guard
                .as_ref()
                .ok_or(
                    "No tune mismatch snapshot. Reconnect and sync, then choose Use ECU Settings.",
                )?
                .ecu_pages
                .clone()
        };

        if ecu_pages.is_empty() {
            return Err("ECU tune snapshot has no page data".into());
        }

        let (ini_signature, page_sizes) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            (def.signature.clone(), def.page_sizes.clone())
        };

        // The tune this replaces may be one for other firmware that was never
        // brought over.
        let replaced = TuneFile::load(&tune_path).ok();
        let carried = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            replaced.filter(|t| crate::carry_over::carried_over(def, t).is_some())
        };
        if let Some(tune) = carried {
            self.keep_carried_tune(&tune).await?;
        }

        let mut normalized = std::collections::HashMap::new();
        for (page_num, mut page_data) in ecu_pages {
            let expected = page_sizes
                .get(page_num as usize)
                .copied()
                .unwrap_or(page_data.len() as u16) as usize;
            if expected > 0 && page_data.len() > expected {
                page_data.truncate(expected);
            }
            normalized.insert(page_num, page_data);
        }

        {
            let mut cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_mut() {
                for (page_num, page_data) in &normalized {
                    cache.load_page(*page_num, page_data.clone());
                }
            }
        }

        {
            let mut tune_guard = self.current_tune.lock().await;
            let pc_variables = tune_guard
                .as_ref()
                .map(|t| t.pc_variables.clone())
                .unwrap_or_default();
            let mut tune = TuneFile::new(&ini_signature);
            tune.pages = normalized;
            tune.pc_variables = pc_variables;
            *tune_guard = Some(tune);
        }

        *self.tune_mismatch_snapshot.lock().await = None;

        self.save_tune(Some(tune_path.to_string_lossy().to_string()))
            .await?;

        {
            let saved = self.current_tune.lock().await.clone();
            let mut project_guard = self.current_project.lock().await;
            if let Some(project) = project_guard.as_mut() {
                project.current_tune = saved;
            }
        }

        self.host.emit(Event::TuneLoaded(TuneSource::Ecu));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::events::{Event, TuneSource};
    use crate::state::TuneMismatchSnapshot;
    use crate::test_fixtures::{
        connect_simulator, ecu_page, parse, session_with_project, INI_SYMBOLS, TEST_INI,
    };
    use crate::Backend;
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    /// [`TEST_INI`] with a six-byte string constant at offset 8.
    fn string_ini() -> String {
        TEST_INI.replace(
            "[PcVariables]",
            "label = string, ASCII, 8, 6\n\n[PcVariables]",
        )
    }

    async fn tune_path(session: &Backend) -> PathBuf {
        session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path()
    }

    fn cache_bytes(session: &Backend, offset: usize, len: usize) -> Vec<u8> {
        let cache = session.tune_cache.try_lock().unwrap();
        cache.as_ref().unwrap().get_page(0).unwrap()[offset..offset + len].to_vec()
    }

    #[tokio::test]
    async fn a_string_constant_must_exist_and_be_a_string() {
        let session = Backend::for_test();
        let err = session
            .update_constant_string("label".into(), "x".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");

        let _symbols = INI_SYMBOLS.lock().await;
        *session.definition.lock().await = Some(parse(&string_ini()));
        let err = session
            .update_constant_string("nope".into(), "x".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Constant nope not found");
        let err = session
            .update_constant_string("reqFuel".into(), "x".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Constant reqFuel is not a string type");
    }

    /// Offline, the string goes into the loaded page and the tune,
    /// null-padded to the constant's length or cut to fit it, and the tune
    /// is flagged.
    #[tokio::test]
    async fn a_string_is_stored_padded_or_cut_to_its_length() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(&string_ini()).await;
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, vec![0xFF; 16]);
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0xFF; 16]);
        *session.current_tune.lock().await = Some(tune);

        session
            .update_constant_string("label".into(), "ab".into())
            .await
            .unwrap();
        assert_eq!(cache_bytes(&session, 8, 6), b"ab\0\0\0\0");
        let tune = session.current_tune.lock().await.clone().unwrap();
        assert_eq!(&tune.pages[&0][8..14], b"ab\0\0\0\0");
        assert!(matches!(
            tune.constants.get("label"),
            Some(TuneValue::String(v)) if v == "ab"
        ));
        assert!(*session.tune_modified.lock().await);

        session
            .update_constant_string("label".into(), "too long".into())
            .await
            .unwrap();
        assert_eq!(cache_bytes(&session, 8, 6), b"too lo");
    }

    #[tokio::test]
    async fn a_connected_string_edit_reaches_the_ecu_or_fails() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(&string_ini()).await;
        let session = Arc::new(session);
        let simulator = connect_simulator(&session).await;

        session
            .update_constant_string("label".into(), "LT".into())
            .await
            .unwrap();
        assert_eq!(&ecu_page(&session, 0).await[8..14], b"LT\0\0\0\0");

        simulator.set_link_dropped(true);
        let err = session
            .update_constant_string("label".into(), "XY".into())
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Failed to write string constant 'label' to ECU"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn using_the_project_tune_needs_its_file_and_an_ecu_base() {
        let session = Arc::new(Backend::for_test());
        let err = session.use_project_tune().await.unwrap_err();
        assert_eq!(err.to_string(), "No project loaded");

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let err = session.use_project_tune().await.unwrap_err();
        assert_eq!(err.to_string(), "Project tune file not found");

        TuneFile::new("loader test 1")
            .save(tune_path(&session).await)
            .unwrap();
        *session.current_tune.lock().await = None;
        let err = session.use_project_tune().await.unwrap_err();
        assert!(err.to_string().starts_with("No ECU page data"), "{err}");
    }

    /// The project's constants go over the ECU's pages from the mismatch
    /// snapshot; the result is saved, loaded, and written to the ECU.
    #[tokio::test]
    async fn using_the_project_tune_merges_it_onto_the_ecu_pages() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let _simulator = connect_simulator(&session).await;
        let path = tune_path(&session).await;
        let mut project = TuneFile::new("an older signature");
        project
            .constants
            .insert("reqFuel".into(), TuneValue::Scalar(2.5));
        project.save(&path).unwrap();
        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: HashMap::new(),
            ecu_pages: HashMap::from([(0, vec![0x11; 16])]),
        });
        *session.tune_modified.lock().await = true;

        session.use_project_tune().await.unwrap();
        session.stop_realtime_stream().await.unwrap();

        let mut expected = vec![0x11; 16];
        expected[0] = 25;
        let saved = TuneFile::load(&path).unwrap();
        assert_eq!(saved.pages[&0], expected);
        assert_eq!(saved.signature, "loader test 1");
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(cache_bytes(&session, 0, 16), expected);
        assert!(session.tune_mismatch_snapshot.lock().await.is_none());
        assert!(!*session.tune_modified.lock().await);
        assert!(host
            .events()
            .contains(&Event::TuneLoaded(TuneSource::Project)));
    }

    #[tokio::test]
    async fn using_the_ecu_tune_needs_a_project_and_a_snapshot_with_pages() {
        let err = Backend::for_test().use_ecu_tune().await.unwrap_err();
        assert_eq!(err.to_string(), "No project loaded");

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let err = session.use_ecu_tune().await.unwrap_err();
        assert!(
            err.to_string().starts_with("No tune mismatch snapshot"),
            "{err}"
        );

        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: HashMap::new(),
            ecu_pages: HashMap::new(),
        });
        let err = session.use_ecu_tune().await.unwrap_err();
        assert_eq!(err.to_string(), "ECU tune snapshot has no page data");
    }

    /// The ECU's pages, cut to the INI's page size, become the project's tune
    /// file; the PC variables, which the ECU does not hold, are kept.
    #[tokio::test]
    async fn using_the_ecu_tune_saves_it_as_the_project_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let mut current = TuneFile::new("loader test 1");
        current
            .pc_variables
            .insert("rpmwarn".into(), TuneValue::Scalar(6500.0));
        *session.current_tune.lock().await = Some(current);
        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: HashMap::new(),
            ecu_pages: HashMap::from([(0, vec![0x33; 20])]),
        });

        session.use_ecu_tune().await.unwrap();

        let saved = TuneFile::load(tune_path(&session).await).unwrap();
        assert_eq!(saved.pages[&0], vec![0x33; 16]);
        assert!(matches!(
            saved.pc_variables.get("rpmwarn"),
            Some(TuneValue::Scalar(v)) if *v == 6500.0
        ));
        assert_eq!(cache_bytes(&session, 0, 16), vec![0x33; 16]);
        let project_tune = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune
            .clone()
            .unwrap();
        assert_eq!(project_tune.pages[&0], vec![0x33; 16]);
        assert!(session.tune_mismatch_snapshot.lock().await.is_none());
        assert!(host.events().contains(&Event::TuneLoaded(TuneSource::Ecu)));
    }

    /// Regression test for the AB-BA deadlock between `use_project_tune`
    /// (which took `current_project` and then `definition`) and `save_tune`
    /// (which holds `definition` and then takes `current_project`).
    ///
    /// Asserted directly rather than by racing the two: a deadlock hangs a
    /// test instead of failing it. With `definition` held, a correctly
    /// ordered `use_project_tune` must be blocked on it and must not yet
    /// hold `current_project`. The buggy order takes `current_project`
    /// first, which the try_lock would then see as unavailable.
    #[tokio::test]
    async fn use_project_tune_locks_definition_before_current_project() {
        let state = Arc::new(Backend::for_test());
        *state.definition.lock().await = Some(parse(TEST_INI));

        let held_definition = state.definition.lock().await;

        let s = state.clone();
        let snapshot = tokio::spawn(async move { super::project_tune_target(&s).await });

        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(
            state.current_project.try_lock().is_ok(),
            "use_project_tune must take definition before current_project \
             (canonical order: definition -> current_project)"
        );

        drop(held_definition);
        let result = tokio::time::timeout(Duration::from_secs(2), snapshot)
            .await
            .expect("project_tune_target did not finish once definition was released")
            .expect("snapshot task panicked");
        // No project is loaded in the fixture, so it refuses — the point of the
        // test is the order in which it got there.
        assert!(result.is_err());
    }
}
