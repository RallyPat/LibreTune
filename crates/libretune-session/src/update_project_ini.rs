//! Update project INI command (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::{Session, SessionResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::tune::TuneCache;

impl Session {
    /// Update the project's INI file and optionally force re-sync
    pub async fn update_project_ini(
        &self,
        ini_path: String,
        force_resync: bool,
    ) -> SessionResult<()> {
        // Load the new INI definition
        let new_def = EcuDefinition::from_file(&ini_path)
            .map_err(|e| format!("Failed to parse INI file: {}", e))?;

        // Update the project config if we have a project open
        let mut proj_guard = self.current_project.lock().await;
        if let Some(ref mut project) = *proj_guard {
            // Copy the new INI to the project directory
            let project_ini_path = project.ini_path();
            std::fs::copy(&ini_path, &project_ini_path)
                .map_err(|e| format!("Failed to copy INI to project: {}", e))?;

            // Update project signature
            project.config.signature = new_def.signature.clone();
            project
                .save_config()
                .map_err(|e| format!("Failed to save project config: {}", e))?;
        }
        drop(proj_guard);

        // Update the loaded definition
        let mut def_guard = self.definition.lock().await;
        let mut def_clone = new_def.clone();
        *def_guard = Some(new_def);
        drop(def_guard);
        self.stop_recording_on_definition_change().await;
        self.stop_streaming_on_definition_change().await;

        // Update settings with new INI path
        self.with_settings(|settings| settings.last_ini_path = Some(ini_path));

        // Re-initialize cache with new definition and re-apply project tune constants
        let project_tune = {
            let proj_guard = self.current_project.lock().await;
            proj_guard
                .as_ref()
                .and_then(|p| p.current_tune.as_ref().cloned())
        };

        // Create new cache from updated definition
        let cache = TuneCache::from_definition(&def_clone);
        let mut cache_guard = self.tune_cache.lock().await;
        *cache_guard = Some(cache);

        // Re-apply project tune constants with new definition
        if let Some(tune) = project_tune {
            if let Some(cache) = cache_guard.as_mut() {
                crate::tune_apply::load_msq_pages_into_cache(cache, &tune);
                crate::tune_apply::resolve_scales_for_tune(
                    &mut def_clone,
                    Some(&tune),
                    Some(cache),
                );

                // Apply constants from tune file to cache (same logic as open_project)
                use libretune_core::tune::TuneValue;

                let mut applied_count = 0;
                let mut skipped_count = 0;
                let mut failed_count = 0;

                for (name, tune_value) in &tune.constants {
                    if let Some(constant) = def_clone.constants.get(name) {
                        // PC variables are stored locally
                        if constant.is_pc_variable {
                            match tune_value {
                                TuneValue::Scalar(v) => {
                                    cache.local_values.insert(name.clone(), *v);
                                    applied_count += 1;
                                }
                                TuneValue::Array(arr) if !arr.is_empty() => {
                                    cache.local_values.insert(name.clone(), arr[0]);
                                    applied_count += 1;
                                }
                                _ => {
                                    skipped_count += 1;
                                }
                            }
                            continue;
                        }

                        let length = constant.size_bytes() as u16;
                        if length == 0 {
                            skipped_count += 1;
                            continue;
                        }

                        let element_size = constant.data_type.size_bytes();
                        let element_count = constant.shape.element_count();
                        let mut raw_data = vec![0u8; length as usize];

                        match tune_value {
                            TuneValue::Scalar(v) => {
                                let raw_val = constant.display_to_raw_unclamped(*v);
                                constant.data_type.write_to_bytes(
                                    &mut raw_data,
                                    0,
                                    raw_val,
                                    def_clone.endianness,
                                );
                                if cache.write_bytes(constant.page, constant.offset, &raw_data) {
                                    applied_count += 1;
                                } else {
                                    failed_count += 1;
                                }
                            }
                            TuneValue::Array(arr) => {
                                // Handle size mismatches
                                let last_value = arr.last().copied().unwrap_or(0.0);

                                for i in 0..element_count {
                                    let val = if i < arr.len() { arr[i] } else { last_value };
                                    let raw_val = constant.display_to_raw_unclamped(val);
                                    let offset = i * element_size;
                                    constant.data_type.write_to_bytes(
                                        &mut raw_data,
                                        offset,
                                        raw_val,
                                        def_clone.endianness,
                                    );
                                }

                                if cache.write_bytes(constant.page, constant.offset, &raw_data) {
                                    applied_count += 1;
                                } else {
                                    failed_count += 1;
                                }
                            }
                            TuneValue::String(_) | TuneValue::Bool(_) => {
                                skipped_count += 1;
                            }
                        }
                    } else {
                        skipped_count += 1;
                    }
                }

                eprintln!("[DEBUG] update_project_ini: Re-applied tune constants - applied: {}, failed: {}, skipped: {}, total: {}", 
                    applied_count, failed_count, skipped_count, tune.constants.len());

                // Emit event to notify UI that tune data was re-applied
                self.host.emit(Event::TuneLoaded(TuneSource::IniUpdated));
            }
        }
        drop(cache_guard);
        self.resolve_scales_from_tune().await;

        // If force_resync is requested and we're connected, trigger re-sync
        if force_resync {
            let conn_guard = self.connection.lock().await;
            if conn_guard.is_some() {
                drop(conn_guard);
                // Emit event to notify frontend to re-sync
                self.host.emit(Event::IniResyncRequired);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::cache_read::read_constant_from_cache;
    use crate::events::{Event, TuneSource};
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS, TEST_INI};
    use libretune_core::project::Project;
    use libretune_core::tune::{TuneFile, TuneValue};

    fn newer_ini(dir: &std::path::Path) -> String {
        let path = dir.join("newer.ini");
        std::fs::write(&path, TEST_INI.replace("loader test 1", "loader test 2")).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn the_new_ini_replaces_the_projects_copy_and_definition() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let before = host.events().len();
        let new_ini = newer_ini(dir.path());

        session
            .update_project_ini(new_ini.clone(), false)
            .await
            .unwrap();

        let def = session.definition.lock().await;
        assert_eq!(def.as_ref().unwrap().signature, "loader test 2");
        let project = session.current_project.lock().await;
        let project = project.as_ref().unwrap();
        assert_eq!(project.config.signature, "loader test 2");
        let copied = std::fs::read_to_string(project.ini_path()).unwrap();
        assert!(copied.contains("loader test 2"));
        assert_eq!(
            Project::open(&project.path).unwrap().config.signature,
            "loader test 2"
        );
        assert_eq!(session.load_settings().last_ini_path, Some(new_ini));
        // No tune to re-apply and no ECU to resync: the UI is not told anything.
        assert_eq!(host.events().len(), before);
    }

    /// Like `load_ini` and unlike `open_project`, this writes the named values
    /// even over a full-size page image (pinned until the tune-apply copies are
    /// merged).
    #[tokio::test]
    async fn the_projects_tune_is_reapplied_under_the_new_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        // The tune carries the page image, as an MSQ with `<pageData>` does;
        // the cache refuses constant writes into a page it has no image of.
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0xAA; 16]);
        tune.constants
            .insert("reqFuel".into(), TuneValue::Scalar(12.0));
        session
            .current_project
            .lock()
            .await
            .as_mut()
            .unwrap()
            .current_tune = Some(tune);

        session
            .update_project_ini(newer_ini(dir.path()), true)
            .await
            .unwrap();

        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let cache = session.tune_cache.lock().await;
        let req_fuel = read_constant_from_cache(
            &def.constants["reqFuel"],
            def.endianness,
            cache.as_ref().unwrap(),
        );
        assert!((req_fuel - 12.0).abs() < 1e-9, "{req_fuel}");
        let events = host.events();
        assert_eq!(
            events.last(),
            Some(&Event::TuneLoaded(TuneSource::IniUpdated)),
            "force_resync with no ECU connected must not ask for a resync"
        );
    }

    #[tokio::test]
    async fn an_unreadable_ini_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;

        let err = session
            .update_project_ini("/nonexistent/newer.ini".into(), false)
            .await
            .unwrap_err();

        assert!(
            err.to_string().starts_with("Failed to parse INI file"),
            "{err}"
        );
        let def = session.definition.lock().await;
        assert_eq!(def.as_ref().unwrap().signature, "loader test 1");
    }
}
