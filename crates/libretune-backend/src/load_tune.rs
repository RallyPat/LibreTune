//! load_tune command (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::signature::find_matching_inis_internal;
use crate::tune_info::TuneInfo;
use crate::types::{SignatureMatchType, SignatureMismatchInfo};
use crate::{Backend, BackendResult};
use libretune_core::ini::signature::is_same_firmware;
use libretune_core::tune::layout::{fit_to, rename_options};
use libretune_core::tune::{PageState, TuneCache, TuneFile};
use std::path::PathBuf;

impl Backend {
    /// Load a tune file over the project's; one entry in the change
    /// history, named after the file.
    pub async fn load_tune(&self, path: String) -> BackendResult<TuneInfo> {
        use libretune_core::tune::history::Source;
        let _switch = self.project_switch.lock().await;
        self.record_history(Source::You).await;
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let loaded = self.load_tune_inner(path).await;
        self.record_history_as(Source::Loaded, name).await;
        loaded
    }

    async fn load_tune_inner(&self, path: String) -> BackendResult<TuneInfo> {
        eprintln!("\n[INFO] ========================================");
        eprintln!("[INFO] LOADING TUNE FILE: {}", path);
        eprintln!("[INFO] ========================================");

        let mut tune = TuneFile::load(&path).map_err(|e| format!("Failed to load tune: {}", e))?;
        // Compared below; from here on the tune is the open definition's.
        let saved_manifest = tune.constant_manifest.clone();
        let mut other_firmware = None;
        let mut converted = false;
        let mut renamed = Vec::new();
        if let Some(def) = self.definition.lock().await.as_ref() {
            let own = def.signature_prefix.as_deref();
            if !is_same_firmware(&tune.signature, &def.signature, own) {
                other_firmware = Some(tune.clone());
            }
            renamed = rename_options(def, &mut tune);
            converted = fit_to(def, &mut tune).map_err(|e| format!("Failed to load tune: {e}"))?;
        }
        let tune = tune;

        eprintln!("[INFO] ✓ Tune file loaded successfully");
        eprintln!("[INFO]   Signature: '{}'", tune.signature);
        eprintln!("[INFO]   Constants: {}", tune.constants.len());
        eprintln!("[INFO]   Pages: {}", tune.pages.len());

        // Debug: List first 20 constant names to see what we parsed
        let constant_names: Vec<String> = tune.constants.keys().take(20).cloned().collect();
        eprintln!(
            "[DEBUG] load_tune: Sample constants from MSQ: {:?}",
            constant_names
        );

        // Debug: Check VE table constants specifically
        let ve_table_in_tune = tune.constants.contains_key("veTable");
        let ve_rpm_bins_in_tune = tune.constants.contains_key("veRpmBins");
        let ve_load_bins_in_tune = tune.constants.contains_key("veLoadBins");
        eprintln!(
            "[DEBUG] load_tune: VE constants in tune - veTable: {}, veRpmBins: {}, veLoadBins: {}",
            ve_table_in_tune, ve_rpm_bins_in_tune, ve_load_bins_in_tune
        );

        // Check if MSQ signature matches current INI definition (informational only)
        // We'll still apply constants by name match regardless of signature match
        let def_guard = self.definition.lock().await;
        let current_ini_signature = def_guard.as_ref().map(|d| d.signature.clone());
        let current_ini_prefix = def_guard.as_ref().and_then(|d| d.signature_prefix.clone());
        drop(def_guard);

        if let Some(ref ini_sig) = current_ini_signature {
            let match_type = crate::signature::compare_signatures_with_prefix(
                &tune.signature,
                ini_sig,
                current_ini_prefix.as_deref(),
            );
            if match_type != SignatureMatchType::Exact {
                eprintln!("[INFO] load_tune: MSQ signature '{}' {} current INI signature '{}' - will apply constants by name match", 
                    tune.signature,
                    if match_type == SignatureMatchType::Partial { "partially matches" } else { "does not match" },
                    ini_sig);
                eprintln!("[INFO] load_tune: This is normal - many constants (like VE table, ignition tables) will still work across different INI versions");

                // Only show dialog for complete mismatches, and only if we find better matching INIs
                if match_type == SignatureMatchType::Mismatch {
                    let matching_inis = find_matching_inis_internal(self, &tune.signature).await;
                    let matching_count = matching_inis.len();

                    // Only show dialog if we found better matching INIs
                    if matching_count > 0 {
                        let current_ini_path = {
                            let settings = self.load_settings();
                            settings.last_ini_path.clone()
                        };

                        let mismatch_info = SignatureMismatchInfo {
                            ecu_signature: tune.signature.clone(),
                            ini_signature: ini_sig.clone(),
                            match_type,
                            current_ini_path,
                            matching_inis,
                        };

                        self.host.emit(Event::SignatureMismatch(mismatch_info));
                        eprintln!("[INFO] load_tune: Found {} better matching INI file(s). You can switch in the dialog, or continue with current INI.", matching_count);
                    }
                }
            } else {
                eprintln!("[INFO] load_tune: MSQ signature matches current INI definition");
            }
        } else {
            eprintln!("[WARN] load_tune: No INI definition loaded - will apply constants by name match if definition is loaded later");
        }

        // Check for INI version migration if tune has a saved manifest (LibreTune 1.1+ tunes)
        // This helps users understand what changed between INI versions
        {
            use libretune_core::tune::migration::compare_manifests;

            let def_guard = self.definition.lock().await;
            if let (Some(saved_manifest), Some(def)) = (&saved_manifest, def_guard.as_ref()) {
                let mut migration_report = compare_manifests(saved_manifest, def);
                migration_report.add_renamed_options(renamed);

                // Only report if there are actual changes
                if migration_report.severity != "none" {
                    eprintln!(
                        "[INFO] load_tune: INI version migration detected (severity: {})",
                        migration_report.severity
                    );
                    eprintln!(
                        "[INFO]   Missing in tune (new in INI): {}",
                        migration_report.missing_in_tune.len()
                    );
                    eprintln!(
                        "[INFO]   Missing in INI (removed): {}",
                        migration_report.missing_in_ini.len()
                    );
                    eprintln!(
                        "[INFO]   Type changed: {}",
                        migration_report.type_changed.len()
                    );
                    eprintln!(
                        "[INFO]   Scale/offset changed: {}",
                        migration_report.scale_changed.len()
                    );

                    // Store in state for frontend access
                    *self.migration_report.lock().await = Some(migration_report.clone());

                    // Emit event to notify frontend
                    self.host.emit(Event::MigrationNeeded(migration_report));
                } else {
                    // Clear any previous migration report
                    *self.migration_report.lock().await = None;
                }
            } else if saved_manifest.is_some() {
                eprintln!(
                    "[DEBUG] load_tune: Tune has manifest but no INI loaded - migration check deferred"
                );
            } else {
                eprintln!("[DEBUG] load_tune: Tune has no manifest (pre-1.1 format) - migration check skipped");
                // Clear any previous migration report
                *self.migration_report.lock().await = None;
            }
            drop(def_guard);
        }

        let info = TuneInfo {
            path: Some(path.clone()),
            signature: tune.signature.clone(),
            modified: false,
            has_tune: true,
        };

        // Populate TuneCache from loaded tune data
        // This allows table operations to use cached data instead of reading from ECU
        {
            let mut def_guard = self.definition.lock().await;
            let def = def_guard.as_mut();
            let mut cache_guard = self.tune_cache.lock().await;

            // Keep any ECU pages already in the cache. Resetting to a zero-filled
            // definition and then overlaying MSQ constants is what later gets
            // burned as a full page of zeros.
            if cache_guard.is_none() {
                if let Some(def) = def.as_deref() {
                    *cache_guard = Some(TuneCache::from_definition(def));
                } else {
                    eprintln!("[WARN] load_tune: No definition loaded, cannot initialize cache");
                    return Err("No ECU definition loaded. Please open a project first."
                        .to_string()
                        .into());
                }
            }

            if let Some(cache) = cache_guard.as_mut() {
                if let Some(def) = def {
                    crate::tune_apply::load_msq_pages_into_cache(cache, def, &tune);
                    crate::tune_apply::resolve_scales_for_tune(def, Some(&tune), Some(cache));
                    let stats = crate::tune_apply::apply_tune_to_cache(cache, def, &tune);
                    eprintln!(
                        "[INFO] load_tune: {} constants in the tune: {stats:?}",
                        tune.constants.len()
                    );

                    // Debug: Check page states after loading and show actual data sizes
                    eprintln!("[DEBUG] load_tune: Page states after loading:");
                    for page in 0..cache.page_count() {
                        let state = cache.page_state(page);
                        let def_size = cache.page_size(page);
                        let actual_size = cache.get_page(page).map(|p| p.len()).unwrap_or(0);
                        if state != PageState::NotLoaded || def_size.is_some() || actual_size > 0 {
                            eprintln!("[DEBUG] load_tune:   Page {}: state={:?}, def_size={:?}, actual_data_size={} bytes", 
                                page, state, def_size, actual_size);
                        }
                    }

                    if stats.applied + stats.pc_variables + stats.on_complete_page > 0 {
                        eprintln!("[INFO] ✓ Loaded the tune into the cache; open tables refresh.");
                        if stats.skipped > 100 {
                            eprintln!("[INFO] ℹ {} constants are not in the current INI definition. This is normal when INI versions differ.", stats.skipped);
                        }
                    } else {
                        eprintln!("[WARN] ⚠ No constants were applied! This usually means the MSQ file doesn't match the current INI definition.");
                        eprintln!("[WARN]   MSQ signature: '{}'", tune.signature);
                        eprintln!("[WARN]   Check the Signature Mismatch dialog (if shown) or switch to a matching INI file in Settings.");
                    }
                } else {
                    eprintln!(
                        "[DEBUG] load_tune: no definition loaded, skipping constant application"
                    );
                }
            }
        }

        // Nothing came out of the file (a format the parser can't read): fail the
        // load instead of auto-saving an empty tune over the project's
        // CurrentTune.msq below.
        let has_page_data = tune
            .pages
            .values()
            .any(|p| crate::tune_apply::page_has_content(p));
        if !has_page_data && tune.constants.is_empty() {
            return Err(format!(
                "No tune data could be read from {}; the project tune was left unchanged.",
                path
            )
            .into());
        }

        *self.current_tune.lock().await = Some(tune.clone());
        *self.current_tune_path.lock().await = Some(PathBuf::from(path));
        // The file holds what was named; the pages left behind are filled
        // from the cache by the next save.
        *self.tune_modified.lock().await = converted;

        // Tune values are now in place, so `{expression}` scales can be resolved.
        // Must run before any table is read: a load axis read beforehand would be
        // scaled by the 1.0 parse-time fallback.
        self.resolve_scales_from_tune().await;

        // If a project is open, save the tune to the project's CurrentTune.msq
        // This ensures it will be auto-loaded next time the project is opened
        //
        // Lock order (see the module comment on `save_tune.rs`): `current_tune_path`
        // comes before `current_project`, so the project path is resolved and the
        // guard released *before* the blocking save and the `current_tune_path`
        // write. Holding `current_project` across those two closed an AB-BA cycle
        // against `save_tune`, which held `current_tune_path` and then waited for
        // `current_project`.
        let project_tune_path = {
            let proj_guard = self.current_project.lock().await;
            proj_guard
                .as_ref()
                .map(|project| project.path.join("CurrentTune.msq"))
        };
        if let Some(project_tune_path) = project_tune_path {
            if let Err(e) = tune.save(&project_tune_path) {
                eprintln!("[WARN] Failed to save tune to project folder: {}", e);
                // The autosave tries again, and leaving the project says so.
                *self.tune_modified.lock().await = true;
            } else {
                eprintln!("[INFO] ✓ Saved tune to project: {:?}", project_tune_path);
                // Update the stored tune path to point to the project's tune file
                crate::save_tune::keep_project_copy(self, &project_tune_path, tune.clone()).await;
                *self.current_tune_path.lock().await = Some(project_tune_path);
            }
        }

        self.keep_loaded_file(other_firmware).await;

        // Emit event to notify UI that tune was loaded
        self.host.emit(Event::TuneLoaded(TuneSource::File));

        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache_read::read_constant_from_cache;
    use crate::test_fixtures::{parse, sample_tune, session_with_project, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;
    use libretune_core::tune::TuneValue;

    /// Save `tune` as an MSQ outside the project, and return its path.
    fn write_msq(dir: &std::path::Path, name: &str, tune: &TuneFile) -> String {
        let path = dir.join(name);
        tune.save(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    async fn req_fuel_in_cache(session: &Backend) -> f64 {
        let def = session.definition.lock().await;
        let def = def.as_ref().unwrap();
        let cache = session.tune_cache.lock().await;
        read_constant_from_cache(
            &def.constants["reqFuel"],
            def.endianness,
            cache.as_ref().unwrap(),
        )
    }

    /// The error of a load that must fail (`TuneInfo` has no `Debug`).
    fn refused<T>(result: BackendResult<T>) -> crate::BackendError {
        match result {
            Ok(_) => panic!("the load should have been refused"),
            Err(e) => e,
        }
    }

    fn scalar(tune: &TuneFile, name: &str) -> Option<f64> {
        match tune.constants.get(name) {
            Some(TuneValue::Scalar(v)) => Some(*v),
            _ => None,
        }
    }

    /// TEST_INI under another signature, for the INI repository.
    fn ini_signed(signature: &str) -> String {
        TEST_INI.replace("loader test 1", signature)
    }

    #[tokio::test]
    async fn a_tune_file_is_applied_and_becomes_the_projects_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let def = parse(TEST_INI);
        let msq = write_msq(dir.path(), "picked.msq", &sample_tune(&def, Some(8)));
        *session.tune_modified.lock().await = true;

        let info = session.load_tune(msq.clone()).await.unwrap();

        assert_eq!(info.path.as_deref(), Some(msq.as_str()));
        assert_eq!(info.signature, "loader test 1");
        assert!(info.has_tune && !info.modified);
        assert!((req_fuel_in_cache(&session).await - 12.0).abs() < 1e-9);
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().local_values.get("rpmwarn"),
            Some(&6500.0)
        );
        drop(cache);
        assert!(
            !*session.tune_modified.lock().await,
            "a fresh load is unmodified"
        );

        // Saved into the project, and that copy is now the tune's path, so the
        // project opens with it next time.
        let project_dir = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        let project_tune = project_dir.join("CurrentTune.msq");
        assert_eq!(
            *session.current_tune_path.lock().await,
            Some(project_tune.clone())
        );
        let saved = TuneFile::load(&project_tune).unwrap();
        assert_eq!(scalar(&saved, "reqFuel"), Some(12.0));
        let current = session.current_tune.lock().await;
        assert_eq!(scalar(current.as_ref().unwrap(), "reqFuel"), Some(12.0));

        // The signatures match: no dialog, just the load.
        let events = host.events();
        assert!(!events
            .iter()
            .any(|e| matches!(e, Event::SignatureMismatch(_))));
        assert_eq!(events.last(), Some(&Event::TuneLoaded(TuneSource::File)));
    }

    #[tokio::test]
    async fn without_a_project_the_tune_keeps_its_own_path() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(TEST_INI).await;
        *session.current_project.lock().await = None;
        let msq = write_msq(
            dir.path(),
            "loose.msq",
            &sample_tune(&parse(TEST_INI), Some(8)),
        );

        session.load_tune(msq.clone()).await.unwrap();

        assert_eq!(
            *session.current_tune_path.lock().await,
            Some(PathBuf::from(msq))
        );
    }

    #[tokio::test]
    async fn a_mismatched_signature_offers_the_repositorys_better_inis() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        session.init_ini_repository().await.unwrap();
        let other = dir.path().join("other.ini");
        std::fs::write(&other, ini_signed("other ecu 2")).unwrap();
        session
            .import_ini(other.to_string_lossy().into_owned())
            .await
            .unwrap();
        let mut tune = sample_tune(&parse(TEST_INI), Some(8));
        tune.signature = "other ecu 2".into();
        let msq = write_msq(dir.path(), "other.msq", &tune);

        session.load_tune(msq).await.unwrap();

        let events = host.events();
        let offer = events
            .iter()
            .find_map(|e| match e {
                Event::SignatureMismatch(info) => Some(info.clone()),
                _ => None,
            })
            .expect("a mismatch with a better INI on hand is offered");
        assert_eq!(offer.ecu_signature, "other ecu 2");
        assert_eq!(offer.ini_signature, "loader test 1");
        assert_eq!(offer.match_type, SignatureMatchType::Mismatch);
        assert_eq!(offer.matching_inis.len(), 1);
        assert_eq!(offer.matching_inis[0].signature, "other ecu 2");
        // The tune still loads, by constant name. Its page is the other
        // ECU's, so it is not taken over.
        {
            let tune = session.current_tune.lock().await;
            let tune = tune.as_ref().unwrap();
            assert_eq!(scalar(tune, "reqFuel"), Some(12.0));
            assert!(tune.pages.is_empty());
        }
        assert_eq!(events.last(), Some(&Event::TuneLoaded(TuneSource::File)));
    }

    /// A partial match is normal across firmware versions, and a mismatch
    /// with nothing better to switch to has nothing to offer: no dialog.
    #[tokio::test]
    async fn no_dialog_for_a_partial_match_or_with_nothing_better() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let def = parse(TEST_INI);

        let mut mismatched = sample_tune(&def, Some(8));
        mismatched.signature = "other ecu 2".into();
        let msq = write_msq(dir.path(), "mismatch.msq", &mismatched);
        session.load_tune(msq).await.unwrap(); // no repository at all

        session.init_ini_repository().await.unwrap();
        let newer = dir.path().join("newer.ini");
        std::fs::write(&newer, ini_signed("loader test 2")).unwrap();
        session
            .import_ini(newer.to_string_lossy().into_owned())
            .await
            .unwrap();
        let mut partial = sample_tune(&def, Some(8));
        partial.signature = "loader test 2".into();
        let msq = write_msq(dir.path(), "partial.msq", &partial);
        session.load_tune(msq).await.unwrap();

        let events = host.events();
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::SignatureMismatch(_))),
            "{events:?}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| **e == Event::TuneLoaded(TuneSource::File))
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn a_tune_saved_under_another_ini_layout_reports_the_migration() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let def = parse(TEST_INI);
        // Saved by an INI that had no veRow: the current INI added it.
        let mut tune = sample_tune(&def, Some(8));
        let mut manifest = def.generate_constant_manifest();
        manifest.retain(|e| e.name != "veRow");
        tune.constant_manifest = Some(manifest);
        let msq = write_msq(dir.path(), "older.msq", &tune);

        session.load_tune(msq).await.unwrap();

        let report = session
            .migration_report
            .lock()
            .await
            .clone()
            .expect("the report is kept for the frontend to fetch");
        assert_eq!(report.missing_in_tune, vec!["veRow".to_string()]);
        assert_ne!(report.severity, "none");
        let events = host.events();
        let at = events
            .iter()
            .position(|e| *e == Event::MigrationNeeded(report.clone()))
            .expect("the migration is announced");
        assert_eq!(events.last(), Some(&Event::TuneLoaded(TuneSource::File)));
        assert!(at < events.len() - 1, "before the load is announced");

        // A tune saved under this very layout has nothing to migrate, and
        // clears the earlier report.
        let mut same = sample_tune(&def, Some(8));
        same.constant_manifest = Some(def.generate_constant_manifest());
        let msq = write_msq(dir.path(), "same.msq", &same);
        session.load_tune(msq).await.unwrap();
        assert_eq!(*session.migration_report.lock().await, None);
        let migrations = host
            .events()
            .iter()
            .filter(|e| matches!(e, Event::MigrationNeeded(_)))
            .count();
        assert_eq!(migrations, 1);
    }

    /// A file that parses but holds nothing must not be auto-saved over the
    /// project's tune.
    #[tokio::test]
    async fn an_empty_tune_file_is_refused_and_the_project_tune_kept() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let def = parse(TEST_INI);
        let good = write_msq(dir.path(), "good.msq", &sample_tune(&def, Some(8)));
        session.load_tune(good).await.unwrap();
        let project_tune = session.current_tune_path.lock().await.clone().unwrap();
        let before = std::fs::read(&project_tune).unwrap();
        let events_before = host.events().len();

        let empty = write_msq(dir.path(), "empty.msq", &TuneFile::new("loader test 1"));
        let err = refused(session.load_tune(empty).await);

        assert!(err.to_string().contains("left unchanged"), "{err}");
        assert_eq!(std::fs::read(&project_tune).unwrap(), before);
        assert_eq!(*session.current_tune_path.lock().await, Some(project_tune));
        let current = session.current_tune.lock().await;
        assert_eq!(scalar(current.as_ref().unwrap(), "reqFuel"), Some(12.0));
        drop(current);
        assert_eq!(host.events().len(), events_before, "no tune:loaded");
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_tune_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(TEST_INI).await;
        let missing = dir.path().join("nope.msq");
        let err = refused(
            session
                .load_tune(missing.to_string_lossy().into_owned())
                .await,
        );
        assert!(err.to_string().starts_with("Failed to load tune"), "{err}");
        assert!(session.current_tune.lock().await.is_none());
    }

    #[tokio::test]
    async fn without_an_ini_there_is_nothing_to_load_into() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let dir = tempfile::tempdir().unwrap();
        let msq = write_msq(dir.path(), "t.msq", &sample_tune(&parse(TEST_INI), Some(8)));

        let err = refused(session.load_tune(msq).await);

        assert!(
            err.to_string().contains("No ECU definition loaded"),
            "{err}"
        );
        assert!(session.current_tune.lock().await.is_none());
        assert!(host.events().is_empty());
    }
}
