//! load_tune command (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::signature::find_matching_inis_internal;
use crate::tune_info::TuneInfo;
use crate::types::{SignatureMatchType, SignatureMismatchInfo};
use crate::{Session, SessionResult};
use libretune_core::tune::{PageState, TuneCache, TuneFile};
use std::path::PathBuf;

impl Session {
    pub async fn load_tune(&self, path: String) -> SessionResult<TuneInfo> {
        eprintln!("\n[INFO] ========================================");
        eprintln!("[INFO] LOADING TUNE FILE: {}", path);
        eprintln!("[INFO] ========================================");

        let tune = TuneFile::load(&path).map_err(|e| format!("Failed to load tune: {}", e))?;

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
            if let (Some(saved_manifest), Some(def)) = (&tune.constant_manifest, def_guard.as_ref())
            {
                let migration_report = compare_manifests(saved_manifest, def);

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
            } else if tune.constant_manifest.is_some() {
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
                    crate::tune_apply::load_msq_pages_into_cache(cache, &tune);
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
        *self.tune_modified.lock().await = false;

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
            } else {
                eprintln!("[INFO] ✓ Saved tune to project: {:?}", project_tune_path);
                // Update the stored tune path to point to the project's tune file
                *self.current_tune_path.lock().await = Some(project_tune_path);
            }
        }

        // Emit event to notify UI that tune was loaded
        self.host.emit(Event::TuneLoaded(TuneSource::File));

        Ok(info)
    }
}
