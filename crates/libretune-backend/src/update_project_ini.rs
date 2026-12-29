//! Update project INI command (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::tune_convert::{convert, keep_the_old_one};
use crate::{Backend, BackendResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::tune::TuneCache;
use std::sync::atomic::Ordering;

impl Backend {
    /// Update the project's INI file and optionally force re-sync
    pub async fn update_project_ini(
        &self,
        ini_path: String,
        force_resync: bool,
    ) -> BackendResult<()> {
        let _switch = self.project_switch.lock().await;
        // In the open project's units, whatever was read since it opened.
        if self.current_project.lock().await.is_some() {
            self.seed_open_projects_symbols().await;
        }
        // Load the new INI definition
        let new_def = EcuDefinition::from_file(&ini_path)
            .map_err(|e| format!("Failed to parse INI file: {}", e))?;

        // Everything changed so far belongs to the old definition: saved with
        // it, then taken along.
        self.save_open_project().await?;
        let project_tune = match self.tune_as_it_is().await {
            Some(tune) => Some(tune),
            None => {
                let mut tune = self
                    .current_project
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|p| p.current_tune.clone());
                if let (Some(tune), Some(old)) = (&mut tune, self.definition.lock().await.as_ref())
                {
                    convert(old, tune)?;
                }
                tune
            }
        };
        let mut converted = None;
        let mut new_tune = project_tune.clone();
        if let Some(tune) = &mut new_tune {
            converted = convert(&new_def, tune)?;
            if let Some(old) = &project_tune {
                self.with_loaded_file(&new_def, old, tune, &mut converted)
                    .await;
            }
            tune.signature = new_def.signature.clone();
        }

        // Update the project config if we have a project open
        let mut proj_guard = self.current_project.lock().await;
        if let Some(ref mut project) = *proj_guard {
            if let (Some(_), Some(old)) = (&converted, project_tune) {
                keep_the_old_one(project, old)?;
            }

            // Copy the new INI to the project directory
            let project_ini_path = project.ini_path();
            let old_ini = std::fs::read(&project_ini_path).ok();
            std::fs::read(&ini_path)
                .and_then(|ini| libretune_core::safe_file::write(&project_ini_path, ini))
                .map_err(|e| format!("Failed to copy INI to project: {}", e))?;

            // Update project signature
            let old_signature =
                std::mem::replace(&mut project.config.signature, new_def.signature.clone());
            if let Err(e) = project.save_config() {
                // Both or none: the tune is still the old definition's.
                project.config.signature = old_signature;
                if let Some(ini) = old_ini {
                    libretune_core::safe_file::write(&project_ini_path, ini)
                        .map_err(|e| format!("Failed to put the old INI back: {e}"))?;
                }
                return Err(format!("Failed to save project config: {}", e).into());
            }
        }
        drop(proj_guard);

        // From here on the project is on the new definition, and nothing
        // that fails may say otherwise.
        self.session_generation.fetch_add(1, Ordering::SeqCst);
        *self.loaded_file.lock().await = None;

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
        let cache = TuneCache::from_definition(&def_clone);
        let mut cache_guard = self.tune_cache.lock().await;
        *cache_guard = Some(cache);

        // Re-apply project tune constants with new definition
        if let Some(tune) = new_tune {
            if let Some(cache) = cache_guard.as_mut() {
                crate::tune_apply::load_msq_pages_into_cache(cache, &def_clone, &tune);
                crate::tune_apply::resolve_scales_for_tune(
                    &mut def_clone,
                    Some(&tune),
                    Some(cache),
                );

                let stats = crate::tune_apply::apply_tune_to_cache(cache, &def_clone, &tune);
                eprintln!("[DEBUG] update_project_ini: re-applied tune constants: {stats:?}");
                *self.current_tune.lock().await = Some(tune);

                // Emit event to notify UI that tune data was re-applied
                self.host.emit(Event::TuneLoaded(TuneSource::IniUpdated));
            }
        }
        drop(cache_guard);
        self.resolve_scales_from_tune().await;

        // The file is still the old definition's.
        *self.tune_modified.lock().await = self.current_tune.lock().await.is_some();
        if let Some(report) = converted {
            if let Err(e) = self.restart_history().await {
                tracing::warn!("update_project_ini: {e}");
            }
            self.tune_was_converted(report).await;
        }
        // The autosave tries again, and tells the user.
        if let Err(e) = self.save_open_project().await {
            tracing::warn!("update_project_ini: the tune isn't saved yet: {e}");
        }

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
        // The tune carries a page image, as an MSQ with `<pageData>` does;
        // the cache refuses constant writes into a page it has no image of.
        // A short one, so the named value is what lands (a full one wins).
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0xAA; 8]);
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
