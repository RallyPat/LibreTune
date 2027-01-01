//! load_ini command (extracted from lib.rs).

use crate::{Backend, BackendResult};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::events::{DefinitionSummary, Event, TuneSource};
use crate::string_context::refresh_inc_table_paths;
use libretune_core::ini::EcuDefinition;
use libretune_core::realtime::Evaluator;
use libretune_core::tune::TuneCache;

impl Backend {
    pub async fn load_ini(&self, path: String) -> BackendResult<()> {
        // Resolve path: absolute paths stay as-is, relative paths are resolved from definitions dir
        let full_path = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            self.definitions_dir().join(&path)
        };

        println!("Loading INI from: {:?}", full_path);

        // Seed the INI's conditional symbols from the project's own declaration
        // before parsing, because `#if CELSIUS` blocks are resolved during the
        // parse. TunerStudio writes them next to the INI in project.properties as
        // `ecuSettings=AFR|CELSIUS|...`, so the project states which units its
        // tune was built in and nothing has to be inferred from a UI preference.
        crate::settings::seed_symbols_from_project(&full_path, &self.load_settings());

        match EcuDefinition::from_file(full_path.to_string_lossy().as_ref()) {
            Ok(def) => {
                println!(
                    "Successfully loaded INI: {} ({} tables, {} pages)",
                    def.signature,
                    def.tables.len(),
                    def.n_pages
                );

                // Get current tune before updating definition (if any). Read
                // again unchanged (as every connect does), the tune stays as
                // it is.
                let mut current_tune = self.current_tune.lock().await.clone();
                let mut converted = None;
                if let Some(mut tune) = self.tune_as_it_is().await {
                    let old = tune.clone();
                    converted = crate::tune_convert::convert(&def, &mut tune)?;
                    if converted.is_some() {
                        if let Some(project) = self.current_project.lock().await.as_mut() {
                            crate::tune_convert::keep_the_old_one(project, old)?;
                        }
                        self.record_history(libretune_core::tune::history::Source::You)
                            .await;
                        current_tune = Some(tune.clone());
                        *self.current_tune.lock().await = Some(tune);
                    }
                }

                // What is being read from an ECU is for the one before.
                self.session_generation.fetch_add(1, Ordering::SeqCst);

                // Update definition
                let mut def_clone = def.clone();
                let mut guard = self.definition.lock().await;
                *guard = Some(def);
                drop(guard);

                {
                    let project_path = self
                        .current_project
                        .lock()
                        .await
                        .as_ref()
                        .map(|p| p.path.clone());
                    refresh_inc_table_paths(
                        &self.inc_table_cache,
                        project_path.as_ref(),
                        Some(self.definitions_dir()),
                    );
                }

                // An in-progress recording's channels were resolved against the
                // OLD definition — stop it rather than silently mixing
                // incompatible data into the same log. See
                // stop_recording_on_definition_change for details.
                self.stop_recording_on_definition_change().await;
                // Same problem for a running realtime stream: its cached
                // output-channel layout/endianness would go stale. See
                // stop_streaming_on_definition_change for details.
                self.stop_streaming_on_definition_change().await;

                // Cache output channels to avoid repeated cloning in realtime streaming loop
                let mut channels_cache_guard = self.cached_output_channels.lock().await;
                *channels_cache_guard = Some(Arc::new(def_clone.output_channels.clone()));
                drop(channels_cache_guard);

                // Initialize Math Channel Evaluator
                let evaluator = Evaluator::new(&def_clone);
                let mut evaluator_guard = self.evaluator.lock().await;
                *evaluator_guard = Some(evaluator);
                drop(evaluator_guard);

                // Initialize TuneCache from new definition
                let cache = TuneCache::from_definition(&def_clone);
                let mut cache_guard = self.tune_cache.lock().await;
                *cache_guard = Some(cache);

                // Re-apply current tune to new cache if we have one
                if let Some(tune) = current_tune {
                    eprintln!("[DEBUG] load_ini: Re-applying tune data to new INI definition");
                    crate::tune_apply::load_msq_pages_into_cache(
                        cache_guard.as_mut().unwrap(),
                        &def_clone,
                        &tune,
                    );
                    crate::tune_apply::resolve_scales_for_tune(
                        &mut def_clone,
                        Some(&tune),
                        cache_guard.as_ref(),
                    );
                    let stats = crate::tune_apply::apply_tune_to_cache(
                        cache_guard.as_mut().unwrap(),
                        &def_clone,
                        &tune,
                    );
                    eprintln!("[DEBUG] load_ini: re-applied tune constants: {stats:?}");

                    // Emit event to notify UI that tune was re-applied
                    self.host.emit(Event::TuneLoaded(TuneSource::IniChanged));
                }
                drop(cache_guard);
                self.resolve_scales_from_tune().await;
                if let Some(report) = converted {
                    if let Err(e) = self.restart_history().await {
                        tracing::warn!("load_ini: {e}");
                    }
                    self.tune_was_converted(report).await;
                }

                // Emit event to notify UI that definition is fully loaded with stats
                self.host.emit(Event::DefinitionLoaded(DefinitionSummary {
                    signature: def_clone.signature.clone(),
                    tables: def_clone.tables.len(),
                    curves: def_clone.curves.len(),
                    dialogs: def_clone.dialogs.len(),
                    constants: def_clone.constants.len(),
                }));
                eprintln!("[INFO] load_ini: Emitted definition:loaded event (tables={}, curves={}, dialogs={})",
                    def_clone.tables.len(), def_clone.curves.len(), def_clone.dialogs.len());

                // Save as last INI
                let ini_path = full_path.to_string_lossy().to_string();
                self.with_settings(|settings| settings.last_ini_path = Some(ini_path));

                Ok(())
            }
            Err(e) => {
                let err_msg = format!("Failed to parse INI {:?}: {}", full_path, e);
                eprintln!("{}", err_msg);
                Err(err_msg.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Event;
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;

    #[tokio::test]
    async fn loading_an_ini_sets_the_definition_and_tells_the_ui() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let ini = session.app_data_dir().join("test.ini");
        std::fs::write(&ini, TEST_INI).unwrap();

        session
            .load_ini(ini.to_string_lossy().into_owned())
            .await
            .unwrap();

        let def = session.definition.lock().await;
        let def = def.as_ref().expect("definition loaded");
        assert_eq!(def.signature, "loader test 1");
        assert_eq!(
            host.events(),
            vec![Event::DefinitionLoaded(DefinitionSummary {
                signature: "loader test 1".into(),
                tables: 0,
                curves: 0,
                dialogs: 0,
                constants: def.constants.len(),
            })]
        );
    }

    /// A bare file name is looked up in the app's definitions folder.
    #[tokio::test]
    async fn a_relative_ini_name_is_found_in_the_definitions_folder() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        std::fs::create_dir_all(session.definitions_dir()).unwrap();
        std::fs::write(session.definitions_dir().join("test.ini"), TEST_INI).unwrap();

        session.load_ini("test.ini".into()).await.unwrap();

        assert!(session.definition.lock().await.is_some());
    }

    #[tokio::test]
    async fn an_ini_that_does_not_exist_is_an_error_and_loads_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());

        let err = session.load_ini("missing.ini".into()).await.unwrap_err();

        assert!(err.to_string().starts_with("Failed to parse INI"), "{err}");
        assert!(session.definition.lock().await.is_none());
        assert!(host.events().is_empty());
    }

    /// Loading another INI while a tune is open re-applies the tune under the
    /// new definition and tells the UI to re-read its views.
    ///
    /// Unlike `open_project`, this path writes the named values even over a
    /// full-size page image. The three copies of the tune apply are to be
    /// merged in the next part; this pins today's behaviour until then.
    #[tokio::test]
    async fn an_open_tune_is_reapplied_under_the_new_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let ini = session.app_data_dir().join("test.ini");
        std::fs::write(&ini, TEST_INI).unwrap();
        let def = crate::test_fixtures::parse(TEST_INI);
        *session.current_tune.lock().await = Some(crate::test_fixtures::sample_tune(&def, Some(8)));

        session
            .load_ini(ini.to_string_lossy().into_owned())
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        let value = crate::cache_read::read_constant_from_cache(
            &def.constants["reqFuel"],
            def.endianness,
            cache,
        );
        assert!((value - 12.0).abs() < 1e-9, "{value}");
        assert_eq!(cache.local_values.get("rpmwarn"), Some(&6500.0));
        let events = host.events();
        assert_eq!(
            events[0],
            Event::TuneLoaded(crate::events::TuneSource::IniChanged)
        );
        assert!(
            matches!(events[1], Event::DefinitionLoaded(_)),
            "{events:?}"
        );
    }

    /// The tune's full page image wins over its named values here too, as it
    /// does when a project opens; this path used to write them over it.
    #[tokio::test]
    async fn a_full_page_image_wins_when_the_ini_changes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::new(RecordingHost::new());
        let ini = session.app_data_dir().join("test.ini");
        std::fs::write(&ini, TEST_INI).unwrap();
        let def = crate::test_fixtures::parse(TEST_INI);
        *session.current_tune.lock().await =
            Some(crate::test_fixtures::sample_tune(&def, Some(16)));

        session
            .load_ini(ini.to_string_lossy().into_owned())
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().get_page(0).unwrap(),
            &[0xAA; 16][..]
        );
    }
}
