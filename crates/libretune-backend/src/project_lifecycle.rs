//! create_project and open_project commands (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::types::{ConnectionSettingsResponse, CurrentProjectInfo};
use crate::{Backend, BackendResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::project::{load_math_channels, Project};
use libretune_core::tune::{TuneCache, TuneFile};

impl Backend {
    /// Open a project, and its change history.
    pub async fn open_project(&self, path: String) -> BackendResult<CurrentProjectInfo> {
        let opened = self.open_project_inner(path).await;
        if opened.is_ok() {
            self.start_history().await;
        }
        opened
    }

    pub async fn create_project(
        &self,
        name: String,
        ini_id: String,
        tune_path: Option<String>,
    ) -> BackendResult<CurrentProjectInfo> {
        // Get INI path from repository
        let mut repo_guard = self.ini_repository.lock().await;
        let repo = repo_guard
            .as_mut()
            .ok_or_else(|| "INI repository not initialized".to_string())?;

        let ini_path = repo
            .get_path(&ini_id)
            .ok_or_else(|| format!("INI '{}' not found in repository", ini_id))?;

        // Get signature from INI
        let mut def = EcuDefinition::from_file(&ini_path)
            .map_err(|e| format!("Failed to parse INI: {}", e))?;
        let signature = def.signature.clone();

        // Create the project with optional imported tune
        let mut project = Project::create(&name, &ini_path, &signature, Some(&self.projects_dir()))
            .map_err(|e| format!("Failed to create project: {}", e))?;

        // Store current project and load its definition first (needed for applying tune)
        let mut def_guard = self.definition.lock().await;
        *def_guard = Some(def.clone());
        drop(def_guard);
        self.stop_recording_on_definition_change().await;
        self.stop_streaming_on_definition_change().await;

        // Initialize TuneCache from definition
        let cache = TuneCache::from_definition(&def);
        {
            let mut cache_guard = self.tune_cache.lock().await;
            *cache_guard = Some(cache);
        }

        // Always initialize current_tune so base map apply and other operations work
        {
            let mut tune_guard = self.current_tune.lock().await;
            if tune_guard.is_none() {
                *tune_guard = Some(TuneFile::new(&signature));
            }
        }

        // If a tune path was provided, import it and apply to cache
        if let Some(tune_file) = tune_path {
            let tune_path_ref = std::path::Path::new(&tune_file);
            if tune_path_ref.exists() {
                // TuneFile::load handles both XML and MSQ formats automatically
                let tune = TuneFile::load(tune_path_ref)
                    .map_err(|e| format!("Failed to load tune: {}", e))?;

                // Apply tune constants to cache (same logic as load_tune)
                {
                    let mut cache_guard = self.tune_cache.lock().await;
                    if let Some(cache) = cache_guard.as_mut() {
                        crate::tune_apply::load_msq_pages_into_cache(cache, &tune);
                        crate::tune_apply::resolve_scales_for_tune(
                            &mut def,
                            Some(&tune),
                            Some(cache),
                        );

                        let stats = crate::tune_apply::apply_tune_to_cache(cache, &def, &tune);
                        eprintln!("[DEBUG] create_project: applied the imported tune: {stats:?}");
                    }
                }

                // Store tune in project
                project.current_tune = Some(tune);
                project
                    .save_current_tune()
                    .map_err(|e| format!("Failed to save imported tune: {}", e))?;
            }
        }

        let response = CurrentProjectInfo {
            name: project.config.name.clone(),
            path: project.path.to_string_lossy().to_string(),
            signature: project.config.signature.clone(),
            has_tune: project.current_tune.is_some(),
            tune_modified: project.dirty,
            connection: ConnectionSettingsResponse {
                port: project.config.connection.port.clone(),
                baud_rate: project.config.connection.baud_rate,
                auto_connect: project.config.settings.auto_connect,
            },
        };

        let mut proj_guard = self.current_project.lock().await;
        *proj_guard = Some(project);
        drop(proj_guard);

        // This function inlines its own copy of the tune-apply ("same logic as
        // load_tune"), so it must also run the deferred-scale resolution that
        // load_tune runs — otherwise a project opened offline keeps the 1.0
        // parse-time fallback and load axes render at raw scale.
        self.resolve_scales_from_tune().await;

        Ok(response)
    }

    async fn open_project_inner(&self, path: String) -> BackendResult<CurrentProjectInfo> {
        eprintln!("\n[INFO] ========================================");
        eprintln!("[INFO] OPENING PROJECT: {}", path);
        eprintln!("[INFO] ========================================");

        let project = Project::open(&path).map_err(|e| format!("Failed to open project: {}", e))?;

        eprintln!("[INFO] Project opened: {}", project.config.name);
        eprintln!(
            "[INFO] Project has tune file: {}",
            project.current_tune.is_some()
        );

        if let Some(ref tune) = project.current_tune {
            eprintln!("[INFO] Tune file signature: '{}'", tune.signature);
            eprintln!("[INFO] Tune file has {} constants", tune.constants.len());
            eprintln!("[INFO] Tune file has {} pages", tune.pages.len());
        } else {
            let tune_path = project.current_tune_path();
            eprintln!("[WARN] No tune file loaded. Expected at: {:?}", tune_path);
            eprintln!("[WARN] Tune file exists: {}", tune_path.exists());
        }

        // Load the project's INI definition.
        //
        // Seed the preprocessor symbols FIRST: `#if CELSIUS` and friends are
        // resolved during the parse, so a declaration read afterwards has no
        // effect on the definition it was meant to describe. Opening a project is
        // the path a user actually takes - `load_ini` is only reached by picking a
        // definition by hand - so without this a project whose
        // `ecuSettings=AFR|CELSIUS|...` says it was built in Celsius still parsed
        // the Fahrenheit arm, and the temperatures came out imperial with the
        // INI's generic "TEMP" label on them.
        let ini_path = project.ini_path();
        eprintln!("[INFO] Loading INI from: {:?}", ini_path);
        crate::settings::seed_symbols_from_project(&ini_path, &self.load_settings());
        let def = EcuDefinition::from_file(&ini_path)
            .map_err(|e| format!("Failed to parse project INI: {}", e))?;

        eprintln!("[INFO] INI signature: '{}'", def.signature);
        eprintln!("[INFO] INI has {} constants", def.constants.len());

        // Save as last opened project. `with_settings` always writes even when
        // the path is unchanged (the old code skipped the save in that case);
        // the extra atomic write of identical content is harmless and keeps the
        // whole read-modify-write cycle under one lock.
        self.with_settings(|settings| {
            if settings.last_project_path.as_deref() != Some(&path) {
                settings.last_project_path = Some(path.clone());
            }
        });

        // Load user math channels
        let math_channels_path = project.path.join("math_channels.json");
        let channels = match load_math_channels(&math_channels_path) {
            Ok(c) => {
                eprintln!("[INFO] Loaded {} math channels", c.len());
                c
            }
            Err(e) => {
                // It's normal for this to not exist in new projects
                if math_channels_path.exists() {
                    eprintln!("[WARN] Failed to load math_channels.json: {}", e);
                }
                Vec::new()
            }
        };
        *self.math_channels.lock().await = channels;

        let response = CurrentProjectInfo {
            name: project.config.name.clone(),
            path: project.path.to_string_lossy().to_string(),
            signature: project.config.signature.clone(),
            has_tune: project.current_tune.is_some(),
            tune_modified: project.dirty,
            connection: ConnectionSettingsResponse {
                port: project.config.connection.port.clone(),
                baud_rate: project.config.connection.baud_rate,
                auto_connect: project.config.settings.auto_connect,
            },
        };

        // Disconnect any existing connection when opening a new project
        // to avoid stale connection state from previous ECU. Taken under the
        // transition lock so this cannot land between another path's checks and
        // its own install.
        let _transition = self.connection_transition.lock().await;
        let mut conn_guard = self.connection.lock().await;
        if let Some(conn) = conn_guard.as_mut() {
            self.note_unburned(conn).await;
        }
        *conn_guard = None;
        drop(conn_guard);

        // Store current project and definition
        let mut def_guard = self.definition.lock().await;
        let mut def_clone = def.clone();
        *def_guard = Some(def);
        drop(def_guard);
        self.stop_recording_on_definition_change().await;
        self.stop_streaming_on_definition_change().await;

        // Save project path before moving project into mutex
        let project_path = project.path.clone();
        let project_tune = project.current_tune.as_ref().cloned();

        // Load project tune if it exists
        let mut proj_guard = self.current_project.lock().await;
        *proj_guard = Some(project);
        drop(proj_guard);

        // Always try to load CurrentTune.msq if it exists, even if project.current_tune wasn't set
        let tune_to_load = if let Some(tune) = project_tune {
            Some(tune)
        } else {
            // Try to load tune file directly if it wasn't auto-loaded
            let tune_path = project_path.join("CurrentTune.msq");
            if tune_path.exists() {
                eprintln!("[INFO] Auto-loading tune file: {:?}", tune_path);
                match TuneFile::load(&tune_path) {
                    Ok(tune) => {
                        eprintln!(
                            "[INFO] ✓ Successfully loaded tune file with {} constants",
                            tune.constants.len()
                        );
                        Some(tune)
                    }
                    Err(e) => {
                        eprintln!("[WARN] Failed to load tune file: {}", e);
                        None
                    }
                }
            } else {
                None
            }
        };

        // Initialize TuneCache and load project tune
        if let Some(tune) = tune_to_load {
            // Create TuneCache from definition
            let cache = TuneCache::from_definition(&def_clone);
            let mut cache_guard = self.tune_cache.lock().await;
            *cache_guard = Some(cache);

            // Populate cache from project tune
            if let Some(cache) = cache_guard.as_mut() {
                crate::tune_apply::load_msq_pages_into_cache(cache, &tune);
                crate::tune_apply::resolve_scales_for_tune(
                    &mut def_clone,
                    Some(&tune),
                    Some(cache),
                );

                let stats = crate::tune_apply::apply_tune_to_cache(cache, &def_clone, &tune);
                eprintln!(
                    "[INFO] open_project: applied {} of {} tune constants: {stats:?}",
                    stats.applied + stats.pc_variables,
                    tune.constants.len()
                );
            }
            drop(cache_guard);

            // Store tune in state
            *self.current_tune.lock().await = Some(tune.clone());
            *self.current_tune_path.lock().await = Some(project_path.join("CurrentTune.msq"));

            // Emit event to notify UI that tune was loaded
            self.host.emit(Event::TuneLoaded(TuneSource::Project));
            eprintln!("[INFO] ✓ Project opened successfully with tune file");
        } else {
            // No project tune - create empty cache
            eprintln!("[WARN] ⚠ Project opened but NO TUNE FILE found!");
            eprintln!(
                "[WARN]   Expected tune file at: {:?}",
                project_path.join("CurrentTune.msq")
            );
            eprintln!("[WARN]   You can load an MSQ file manually using File > Load Tune");
            let cache = TuneCache::from_definition(&def_clone);
            *self.tune_cache.lock().await = Some(cache);
        }

        // open_project inlines its own tune-apply ("same logic as load_tune"), so
        // it must also run load_tune's deferred-scale resolution — without it a
        // project opened offline keeps the 1.0 parse-time fallback and every
        // expression-scaled axis (Speeduino load axes) renders at raw scale.
        self.resolve_scales_from_tune().await;

        self.publish_load_audit().await;

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{make_project, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;

    #[tokio::test]
    async fn opening_a_project_loads_its_ini_and_publishes_the_audit() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let (_dir, project) = make_project(TEST_INI);

        let info = session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(info.name, "Fixture");
        assert_eq!(
            session
                .current_project
                .lock()
                .await
                .as_ref()
                .unwrap()
                .config
                .name,
            "Fixture"
        );
        let def = session.definition.lock().await;
        assert_eq!(def.as_ref().unwrap().signature, "loader test 1");
        assert!(
            matches!(host.events().last(), Some(Event::LoadAudit(_))),
            "{:?}",
            host.events()
        );
    }

    #[tokio::test]
    async fn a_folder_that_is_not_a_project_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let dir = tempfile::tempdir().unwrap();

        let Err(err) = session
            .open_project(dir.path().to_string_lossy().into_owned())
            .await
        else {
            panic!("opened a folder with no project in it");
        };

        assert!(
            err.to_string().starts_with("Failed to open project"),
            "{err}"
        );
        assert!(session.current_project.lock().await.is_none());
    }

    use crate::cache_read::{read_constant_from_cache, read_constant_from_cache_or_tune};
    use crate::test_fixtures::{parse, sample_tune};

    /// A project on disk whose `CurrentTune.msq` is [`sample_tune`].
    fn project_with_saved_tune(page_image: Option<usize>) -> (tempfile::TempDir, Project) {
        let (dir, project) = make_project(TEST_INI);
        let def = parse(TEST_INI);
        sample_tune(&def, page_image)
            .save(project.path.join("CurrentTune.msq"))
            .unwrap();
        (dir, project)
    }

    /// A page image shorter than the INI's page (an older firmware's MSQ) is
    /// loaded, and the named values are written over it.
    #[tokio::test]
    async fn opening_a_project_applies_its_saved_tune_to_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let (_dir, project) = project_with_saved_tune(Some(8));
        let path = project.path.to_string_lossy().into_owned();

        let info = session.open_project(path.clone()).await.unwrap();

        assert!(info.has_tune);
        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        let read =
            |name: &str| read_constant_from_cache(&def.constants[name], def.endianness, cache);
        assert!((read("reqFuel") - 12.0).abs() < 1e-9);
        assert_eq!(read("nCylinders"), 3.0, "the label \"4\" is option index 3");
        let ve = &def.constants["veRow"];
        assert_eq!(
            cache.read_bytes(ve.page, ve.offset, 4).unwrap(),
            &[10, 20, 30, 40]
        );
        assert_eq!(cache.local_values.get("rpmwarn"), Some(&6500.0));
        assert!(session.current_tune.lock().await.is_some());
        assert_eq!(
            *session.current_tune_path.lock().await,
            Some(project.path.join("CurrentTune.msq"))
        );
        assert_eq!(session.load_settings().last_project_path, Some(path));
        let events = host.events();
        let tune_loaded = events
            .iter()
            .position(|e| *e == Event::TuneLoaded(TuneSource::Project));
        let audit = events.iter().position(|e| matches!(e, Event::LoadAudit(_)));
        assert!(tune_loaded.is_some() && tune_loaded < audit, "{events:?}");
    }

    /// A full-size page image is authoritative: the named values on that page
    /// are not written over it. PC variables, which have no page, still are.
    #[tokio::test]
    async fn a_full_page_image_wins_over_the_named_values_on_that_page() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let (_dir, project) = project_with_saved_tune(Some(16));

        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        let req_fuel = read_constant_from_cache(&def.constants["reqFuel"], def.endianness, cache);
        assert!(
            (req_fuel - 17.0).abs() < 1e-9,
            "0xAA at scale 0.1, not 12: {req_fuel}"
        );
        assert_eq!(cache.local_values.get("rpmwarn"), Some(&6500.0));
    }

    /// An MSQ that stores only named values has no page images, so the cache
    /// refuses every constant write (it never invents bytes that could be
    /// burned). The project still opens, and offline reads come from the tune.
    #[tokio::test]
    async fn a_tune_without_page_images_opens_and_is_read_from_the_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let (_dir, project) = project_with_saved_tune(None);

        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let req_fuel = &def.constants["reqFuel"];
        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        assert!(cache
            .read_bytes(req_fuel.page, req_fuel.offset, 1)
            .is_none());
        let tune = session.current_tune.lock().await;
        let value = read_constant_from_cache_or_tune(
            "reqFuel",
            req_fuel,
            def.endianness,
            tune.as_ref(),
            Some(cache),
        );
        assert_eq!(value, 12.0);
    }

    #[tokio::test]
    async fn a_project_without_a_tune_opens_with_an_empty_cache_and_no_tune_event() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let (_dir, project) = make_project(TEST_INI);

        let info = session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert!(!info.has_tune);
        assert!(session.tune_cache.lock().await.is_some());
        assert!(session.current_tune.lock().await.is_none());
        assert!(!host
            .events()
            .iter()
            .any(|e| matches!(e, Event::TuneLoaded(_))));
    }

    /// A session with the INI repository open and [`TEST_INI`] imported.
    async fn session_with_repository() -> (Backend, String) {
        let session = Backend::for_test();
        session.init_ini_repository().await.unwrap();
        let source = session.app_data_dir().join("loader.ini");
        std::fs::write(&source, TEST_INI).unwrap();
        let entry = session
            .import_ini(source.to_string_lossy().into_owned())
            .await
            .unwrap();
        let id = id_of(&entry);
        (session, id)
    }

    fn id_of(entry: &crate::ini_repository::IniEntryResponse) -> String {
        serde_json::to_value(entry).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[tokio::test]
    async fn creating_a_project_puts_it_in_the_projects_folder_and_opens_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ini_id) = session_with_repository().await;

        let info = session
            .create_project("My Car".into(), ini_id, None)
            .await
            .unwrap();

        assert_eq!(info.name, "My Car");
        assert_eq!(info.signature, "loader test 1");
        assert!(std::path::Path::new(&info.path).starts_with(session.projects_dir()));
        assert_eq!(
            session
                .current_project
                .lock()
                .await
                .as_ref()
                .unwrap()
                .config
                .name,
            "My Car"
        );
        let def = session.definition.lock().await;
        assert_eq!(def.as_ref().unwrap().signature, "loader test 1");
        let tune = session.current_tune.lock().await;
        assert_eq!(tune.as_ref().unwrap().signature, "loader test 1");
        assert_eq!(session.list_projects().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn creating_a_project_from_a_tune_imports_and_applies_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ini_id) = session_with_repository().await;
        let msq = session.app_data_dir().join("base.msq");
        sample_tune(&parse(TEST_INI), Some(8)).save(&msq).unwrap();

        let info = session
            .create_project(
                "From Tune".into(),
                ini_id,
                Some(msq.to_string_lossy().into_owned()),
            )
            .await
            .unwrap();

        assert!(info.has_tune);
        let saved = Project::open(&info.path).unwrap();
        assert!(matches!(
            saved.current_tune.unwrap().constants.get("reqFuel"),
            Some(libretune_core::tune::TuneValue::Scalar(v)) if *v == 12.0
        ));
        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let cache = session.tune_cache.lock().await;
        let value = read_constant_from_cache(
            &def.constants["reqFuel"],
            def.endianness,
            cache.as_ref().unwrap(),
        );
        assert!((value - 12.0).abs() < 1e-9, "{value}");
    }

    #[tokio::test]
    async fn creating_a_project_needs_the_repository_and_a_known_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let err = session
            .create_project("Car".into(), "any".into(), None)
            .await
            .err()
            .unwrap();
        assert_eq!(err.to_string(), "INI repository not initialized");

        session.init_ini_repository().await.unwrap();
        let err = session
            .create_project("Car".into(), "missing".into(), None)
            .await
            .err()
            .unwrap();
        assert_eq!(err.to_string(), "INI 'missing' not found in repository");
        assert!(session.list_projects().await.unwrap().is_empty());
    }
}
