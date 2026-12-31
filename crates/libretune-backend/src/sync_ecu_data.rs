//! Reading every page from the connected ECU, and comparing them with the
//! project's tune.

use crate::connection::set_conn_lock_holder;
use crate::events::{Event, TuneMismatchPages, TuneSource};
use crate::state::TuneMismatchSnapshot;
use crate::tune_apply::materialize_project_pages;
use crate::types::{SyncProgress, SyncResult};
use crate::{Backend, BackendResult};
use libretune_core::tune::TuneFile;
use std::collections::HashMap;

async fn snapshot_baseline_pages(state: &Backend) -> HashMap<u8, Vec<u8>> {
    let cache_guard = state.tune_cache.lock().await;
    if let Some(cache) = cache_guard.as_ref() {
        let mut snapshot = HashMap::new();
        for page in 0..cache.page_count() {
            if let Some(data) = cache.get_page(page) {
                snapshot.insert(page, data.to_vec());
            }
        }
        return snapshot;
    }
    HashMap::new()
}

/// Compare only non-empty pages that were successfully read from the ECU.
///
/// A page missing from the baseline counts as a difference only when
/// `missing_differs`. With a project open it does: a project without a tune
/// file yet gets the mismatch dialog, whose "use ECU settings" writes one.
/// Without a project the baseline is the cache, a page it never loaded has
/// no value to differ from, and the dialog's choices would both fail.
fn pages_with_differences(
    baseline: &HashMap<u8, Vec<u8>>,
    ecu: &HashMap<u8, Vec<u8>>,
    n_pages: u8,
    page_sizes: &[u32],
    missing_differs: bool,
) -> Vec<u8> {
    let mut diff_pages = Vec::new();
    for page_num in 0..n_pages {
        let page_size = page_sizes.get(page_num as usize).copied().unwrap_or(0);
        if page_size == 0 {
            continue;
        }
        match (baseline.get(&page_num), ecu.get(&page_num)) {
            (Some(b), Some(e)) if b != e => diff_pages.push(page_num),
            (None, Some(_)) if missing_differs => diff_pages.push(page_num),
            // Missing ECU page (read failure) is not treated as a diff.
            _ => {}
        }
    }
    diff_pages
}

async fn restore_baseline_pages(state: &Backend, baseline: &HashMap<u8, Vec<u8>>) {
    {
        let mut cache_guard = state.tune_cache.lock().await;
        if let Some(cache) = cache_guard.as_mut() {
            for (page_num, data) in baseline {
                cache.load_page(*page_num, data.clone());
            }
        }
    }

    let signature = {
        let def_guard = state.definition.lock().await;
        def_guard
            .as_ref()
            .map(|d| d.signature.clone())
            .unwrap_or_default()
    };

    if !signature.is_empty() {
        let mut tune = TuneFile::new(&signature);
        for (page_num, data) in baseline {
            tune.pages.insert(*page_num, data.clone());
        }
        let mut tune_guard = state.current_tune.lock().await;
        *tune_guard = Some(tune);
    }
}

impl Backend {
    /// Read the ECU's pages into the tune; in the change history, what
    /// that changed is the ECU's, and a connect marker follows it.
    pub async fn sync_ecu_data(&self) -> BackendResult<SyncResult> {
        use libretune_core::tune::history::{Mark, Source};
        self.record_history(Source::You).await;
        let synced = self.sync_ecu_data_inner().await;
        if synced.is_ok() {
            self.record_history_as(Source::Ecu, "Read from the ECU".into())
                .await;
            self.mark_history(Mark::Connected).await;
        }
        synced
    }

    async fn sync_ecu_data_inner(&self) -> BackendResult<SyncResult> {
        // Get definition to know page sizes
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let signature = def.signature.clone();
        let n_pages = def.n_pages;
        let page_sizes: Vec<u32> = def.protocol.page_sizes.clone();
        let total_bytes: usize = page_sizes.iter().map(|&s| s as usize).sum();
        drop(def_guard);

        let was_modified = *self.tune_modified.lock().await;

        // Compare against the in-memory tune cache (authoritative editing state),
        // not the raw TuneFile which may have empty pages for MSQ-based projects.
        let baseline_pages = snapshot_baseline_pages(self).await;

        // Create new tune file
        let mut tune = TuneFile::new(&signature);
        let mut bytes_read: usize = 0;
        let mut pages_synced: u8 = 0;
        let mut pages_failed: u8 = 0;
        let mut errors: Vec<String> = Vec::new();

        for page in 0..n_pages {
            let page_size = page_sizes.get(page as usize).copied().unwrap_or(0);

            // Emit progress
            let progress = SyncProgress {
                current_page: page,
                total_pages: n_pages,
                bytes_read,
                total_bytes,
                complete: false,
                failed_page: None,
            };
            self.host.emit(Event::SyncProgress(progress));

            if page_size == 0 {
                pages_synced += 1;
                tune.pages.insert(page, vec![]);
                {
                    let mut cache_guard = self.tune_cache.lock().await;
                    if let Some(cache) = cache_guard.as_mut() {
                        cache.load_page(page, vec![]);
                    }
                }
                continue;
            }

            // Read page data - wrapped in error handling for resilience
            let page_num = page;
            set_conn_lock_holder("sync_ecu_data");
            let mut conn_guard = self.connection.lock().await;
            let conn = match conn_guard.as_mut() {
                Some(c) => c,
                None => {
                    set_conn_lock_holder("(none)");
                    errors.push(format!("Page {}: Not connected", page_num));
                    pages_failed += 1;
                    continue;
                }
            };

            // Try to read page - continue on failure
            match conn.read_page(page_num) {
                Ok(page_data) => {
                    bytes_read += page_data.len();
                    pages_synced += 1;

                    // Store in TuneFile
                    tune.pages.insert(page_num, page_data.clone());

                    // Also populate TuneCache
                    {
                        let mut cache_guard = self.tune_cache.lock().await;
                        if let Some(cache) = cache_guard.as_mut() {
                            cache.load_page(page_num, page_data);
                        }
                    }
                }
                Err(e) => {
                    let error_msg = format!("Page {}: {}", page_num, e);
                    eprintln!("[WARN] sync_ecu_data: {}", error_msg);
                    errors.push(error_msg);
                    pages_failed += 1;

                    // Emit progress with failed page indicator
                    let progress = SyncProgress {
                        current_page: page,
                        total_pages: n_pages,
                        bytes_read,
                        total_bytes,
                        complete: false,
                        failed_page: Some(page_num),
                    };
                    self.host.emit(Event::SyncProgress(progress));
                }
            }

            drop(conn_guard);
            set_conn_lock_holder("(none)");
        }

        // Uninitialized resizable-table size scalars (0 / below INI min) → INI defaultValue.
        // Without this, connected VE opens as 1×1 while TunerStudio shows the full default square.
        let size_scalars_patched = {
            let def_guard = self.definition.lock().await;
            if let Some(def) = def_guard.as_ref() {
                libretune_core::dynamic_table::patch_invalid_size_scalars(def, &mut tune.pages)
            } else {
                0
            }
        };
        if size_scalars_patched > 0 {
            let mut cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_mut() {
                for (page_num, page_data) in &tune.pages {
                    cache.load_page(*page_num, page_data.clone());
                }
            }
            *self.tune_modified.lock().await = true;
        }

        // Store tune file in state (even if partial)
        let ecu_tune = tune.clone();
        {
            let mut tune_guard = self.current_tune.lock().await;
            *tune_guard = Some(tune);
        }

        // Emit complete
        let progress = SyncProgress {
            current_page: n_pages,
            total_pages: n_pages,
            bytes_read,
            total_bytes,
            complete: true,
            failed_page: None,
        };
        self.host.emit(Event::SyncProgress(progress));

        // Project side for compare/write must be ECU base + MSQ constants — never the
        // zero-padded cache from Load Tune (that would look like hundreds of fake diffs
        // and corrupt the ECU if written).
        let (has_project, project_msq) = {
            let project_guard = self.current_project.lock().await;
            (
                project_guard.is_some(),
                project_guard.as_ref().and_then(|project| {
                    let path = project.current_tune_path();
                    if path.exists() {
                        TuneFile::load(&path).ok()
                    } else {
                        None
                    }
                }),
            )
        };

        // The project's tune was made for other firmware: the ECU keeps what
        // changed, and the user decides (see `carry_over`).
        let carried = {
            let def_guard = self.definition.lock().await;
            match (def_guard.as_ref(), project_msq.as_ref()) {
                (Some(def), Some(msq)) => crate::carry_over::carried_over(def, msq),
                _ => None,
            }
        };

        let project_pages = {
            let mut def_guard = self.definition.lock().await;
            if let (Some(def), Some(msq)) = (def_guard.as_mut(), project_msq.as_ref()) {
                materialize_project_pages(def, msq, &ecu_tune.pages)
            } else {
                baseline_pages.clone()
            }
        };

        let diff_pages = pages_with_differences(
            &project_pages,
            &ecu_tune.pages,
            n_pages,
            &page_sizes,
            has_project,
        );
        // Settings that stay behind are news even when the rest is the same.
        let leaves_values = carried.as_ref().is_some_and(|c| {
            c.left
                .iter()
                .any(|l| l.why == crate::carry_over::WhyLeft::Changed)
        });
        let should_emit_mismatch = pages_failed == 0 && (!diff_pages.is_empty() || leaves_values);

        if should_emit_mismatch {
            let project_page_nums: Vec<u8> = project_pages.keys().copied().collect();
            let ecu_page_nums: Vec<u8> = ecu_tune.pages.keys().copied().collect();
            {
                let mut snapshot_guard = self.tune_mismatch_snapshot.lock().await;
                *snapshot_guard = Some(TuneMismatchSnapshot {
                    project_pages: project_pages.clone(),
                    ecu_pages: ecu_tune.pages.clone(),
                });
            }
            // Keep UI on the project tune until the user resolves the wizard.
            {
                let mut cache_guard = self.tune_cache.lock().await;
                if let Some(cache) = cache_guard.as_mut() {
                    for (page_num, page_data) in &project_pages {
                        cache.load_page(*page_num, page_data.clone());
                    }
                }
            }
            {
                // Until then it stays a tune for the firmware it was made for.
                let def_guard = self.definition.lock().await;
                let mut tune = match (def_guard.as_ref(), project_msq) {
                    (Some(def), Some(msq)) => crate::carry_over::fit_to(def, msq),
                    _ => TuneFile::new(&signature),
                };
                drop(def_guard);
                for (page_num, page_data) in &project_pages {
                    tune.pages.insert(*page_num, page_data.clone());
                }
                *self.current_tune.lock().await = Some(tune);
            }
            self.host.emit(Event::TuneMismatch(TuneMismatchPages {
                ecu_pages: ecu_page_nums,
                project_pages: project_page_nums,
                diff_pages,
                carried,
            }));
        } else if pages_failed > 0 && !was_modified {
            // Partial read with no local edits — restore pre-sync cache instead of leaving drift.
            restore_baseline_pages(self, &baseline_pages).await;
            *self.tune_mismatch_snapshot.lock().await = None;
        } else if pages_failed == 0 {
            // Keep dirty if we repaired size scalars — user should burn once to persist.
            if size_scalars_patched == 0 {
                *self.tune_modified.lock().await = false;
            }
            *self.tune_mismatch_snapshot.lock().await = None;
            // Keep cache as ECU pages (authoritative after a clean match).
            {
                let mut cache_guard = self.tune_cache.lock().await;
                if let Some(cache) = cache_guard.as_mut() {
                    for (page_num, page_data) in &ecu_tune.pages {
                        cache.load_page(*page_num, page_data.clone());
                    }
                }
            }
        }

        // Log detailed errors for debugging
        if !errors.is_empty() {
            eprintln!(
                "[WARN] sync_ecu_data completed with {} errors:",
                errors.len()
            );
            for err in &errors {
                eprintln!("  - {}", err);
            }
        }

        // Page data from the ECU is the other source of the constants that
        // `{expression}` scales depend on (e.g. `algorithm` feeding
        // `{fuelLoadRes}`), so resolve them here too — connecting to an ECU
        // without loading a tune file must not leave load axes on the 1.0
        // parse-time fallback.
        self.resolve_scales_from_tune().await;

        if pages_failed == 0 {
            self.host.emit(Event::TuneLoaded(TuneSource::EcuSync));
        }

        Ok(SyncResult {
            success: pages_failed == 0,
            pages_synced,
            pages_failed,
            total_pages: n_pages,
            errors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        connect_simulator, ecu_page, parse, session_with_project, INI_SYMBOLS, TEST_INI,
    };
    use crate::testing::RecordingHost;
    use libretune_core::protocol::commands::WriteMemoryParams;
    use libretune_core::tune::{TuneCache, TuneValue};
    use std::sync::Arc;

    /// A session with the test INI and an empty cache, but no project.
    async fn session_without_project() -> (Arc<Backend>, Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        let def = parse(TEST_INI);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        (session, host)
    }

    /// Put `data` into the connected ECU's page 0 at `offset`.
    async fn write_ecu(session: &Backend, offset: u16, data: Vec<u8>) {
        session
            .connection
            .lock()
            .await
            .as_mut()
            .expect("connected")
            .write_memory(WriteMemoryParams {
                can_id: 0,
                page: 0,
                offset,
                data,
            })
            .expect("write to the ECU");
    }

    /// Replace the project's CurrentTune.msq with one holding only
    /// `reqFuel = 12.0` (raw 120 at offset 0, no page image).
    async fn save_project_tune(session: &Backend) {
        let path = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path();
        let mut tune = TuneFile::new("loader test 1");
        tune.constants
            .insert("reqFuel".into(), TuneValue::Scalar(12.0));
        tune.save(&path).unwrap();
    }

    fn sync_progress(host: &RecordingHost) -> Vec<SyncProgress> {
        host.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::SyncProgress(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    fn tune_loaded_from_ecu(host: &RecordingHost) -> bool {
        host.events()
            .contains(&Event::TuneLoaded(TuneSource::EcuSync))
    }

    fn mismatch(host: &RecordingHost) -> Option<TuneMismatchPages> {
        host.events().into_iter().find_map(|e| match e {
            Event::TuneMismatch(m) => Some(m),
            _ => None,
        })
    }

    #[tokio::test]
    async fn a_clean_sync_without_a_project_takes_the_ecu_pages() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session_without_project().await;
        connect_simulator(&session).await;
        write_ecu(&session, 0, vec![42, 0x0A]).await;
        *session.tune_modified.lock().await = true;
        let ecu = ecu_page(&session, 0).await;

        let result = session.sync_ecu_data().await.unwrap();

        assert!(result.success, "{:?}", result.errors);
        assert_eq!(
            (result.pages_synced, result.pages_failed, result.total_pages),
            (1, 0, 1)
        );
        let tune = session.current_tune.lock().await.clone().unwrap();
        assert_eq!(tune.pages.get(&0), Some(&ecu));
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0),
            Some(ecu.as_slice())
        );
        assert!(
            !*session.tune_modified.lock().await,
            "the tune now is the ECU's"
        );
        let progress = sync_progress(&host);
        assert_eq!(
            progress.first().map(|p| (p.current_page, p.complete)),
            Some((0, false))
        );
        let last = progress.last().unwrap();
        assert!(last.complete);
        assert_eq!(
            (last.current_page, last.bytes_read, last.total_bytes),
            (1, 16, 16)
        );
        assert!(tune_loaded_from_ecu(&host));
        assert!(mismatch(&host).is_none());
        assert!(session.tune_mismatch_snapshot.lock().await.is_none());
    }

    /// A new project has no tune file until something writes one. Its first
    /// sync still offers the dialog, whose "use ECU settings" saves it.
    #[tokio::test]
    async fn a_project_without_a_tune_file_is_offered_the_ecus_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let tune_path = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path();
        assert!(!tune_path.exists());
        connect_simulator(&session).await;
        write_ecu(&session, 0, vec![7]).await;

        session.sync_ecu_data().await.unwrap();

        assert_eq!(
            mismatch(&host).map(|m| m.diff_pages),
            Some(vec![0]),
            "the user picks where the project's first tune comes from"
        );
    }

    #[tokio::test]
    async fn an_ecu_that_differs_from_the_project_raises_a_mismatch() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        save_project_tune(&session).await;
        connect_simulator(&session).await;
        write_ecu(&session, 0, vec![7]).await;
        let ecu = ecu_page(&session, 0).await;

        let result = session.sync_ecu_data().await.unwrap();

        assert!(result.success);
        assert_eq!(
            mismatch(&host),
            Some(TuneMismatchPages {
                ecu_pages: vec![0],
                project_pages: vec![0],
                diff_pages: vec![0],
                carried: None,
            })
        );
        let snapshot = session.tune_mismatch_snapshot.lock().await.clone().unwrap();
        assert_eq!(snapshot.ecu_pages.get(&0), Some(&ecu));
        let project = snapshot.project_pages.get(&0).unwrap().clone();
        assert_eq!(project[0], 120, "the project's reqFuel over the ECU base");
        assert_eq!(
            &project[1..],
            &ecu[1..],
            "the rest of the page is the ECU's"
        );
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0),
            Some(project.as_slice()),
            "the UI stays on the project tune until the user picks one"
        );
        let tune = session.current_tune.lock().await.clone().unwrap();
        assert_eq!(tune.pages.get(&0), Some(&project));
        assert!(
            matches!(tune.constants.get("reqFuel"), Some(TuneValue::Scalar(v)) if *v == 12.0),
            "the project's named values stay with the tune"
        );
        assert!(
            tune_loaded_from_ecu(&host),
            "the cache changed under the open views, which must re-read it"
        );
    }

    #[tokio::test]
    async fn an_ecu_that_matches_the_project_clears_an_old_mismatch() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        save_project_tune(&session).await;
        connect_simulator(&session).await;
        write_ecu(&session, 0, vec![120]).await;
        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: HashMap::new(),
            ecu_pages: HashMap::new(),
        });
        let ecu = ecu_page(&session, 0).await;

        let result = session.sync_ecu_data().await.unwrap();

        assert!(result.success);
        assert!(mismatch(&host).is_none());
        assert!(session.tune_mismatch_snapshot.lock().await.is_none());
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0),
            Some(ecu.as_slice())
        );
        assert!(tune_loaded_from_ecu(&host));
    }

    #[tokio::test]
    async fn without_a_connection_every_page_fails_and_the_tune_is_kept() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session_without_project().await;
        let baseline = vec![5u8; 16];
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, baseline.clone());

        let result = session.sync_ecu_data().await.unwrap();

        assert!(!result.success);
        assert_eq!((result.pages_synced, result.pages_failed), (0, 1));
        assert_eq!(result.errors, ["Page 0: Not connected"]);
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0),
            Some(baseline.as_slice())
        );
        let tune = session.current_tune.lock().await.clone().unwrap();
        assert_eq!(
            tune.pages.get(&0),
            Some(&baseline),
            "the partial read is replaced by the pre-sync pages"
        );
        assert!(!tune_loaded_from_ecu(&host));
        assert!(mismatch(&host).is_none());
        assert!(sync_progress(&host).last().unwrap().complete);
    }

    #[tokio::test]
    async fn without_a_definition_nothing_is_read() {
        let session = Backend::for_test();
        let Err(err) = session.sync_ecu_data().await else {
            panic!("a sync without a definition must fail");
        };
        assert!(err.to_string().contains("Definition not loaded"), "{err}");
    }

    #[test]
    fn pages_with_differences_detects_mismatch() {
        let mut baseline = HashMap::new();
        baseline.insert(0, vec![1, 2, 3]);
        let mut ecu = HashMap::new();
        ecu.insert(0, vec![1, 2, 4]);
        assert_eq!(
            pages_with_differences(&baseline, &ecu, 2, &[3, 0], true),
            vec![0]
        );
    }

    #[test]
    fn pages_with_differences_ignores_matching_pages() {
        let mut baseline = HashMap::new();
        baseline.insert(0, vec![1, 2, 3]);
        baseline.insert(1, vec![9, 9]);
        let mut ecu = HashMap::new();
        ecu.insert(0, vec![1, 2, 3]);
        ecu.insert(1, vec![9, 9]);
        assert!(pages_with_differences(&baseline, &ecu, 2, &[3, 2], true).is_empty());
    }

    #[test]
    fn pages_with_differences_ignores_failed_ecu_reads() {
        let mut baseline = HashMap::new();
        baseline.insert(0, vec![1, 2, 3]);
        baseline.insert(1, vec![9, 9]);
        let mut ecu = HashMap::new();
        ecu.insert(0, vec![1, 2, 3]);
        assert!(pages_with_differences(&baseline, &ecu, 2, &[3, 2], true).is_empty());
    }

    #[test]
    fn pages_with_differences_ignores_pages_the_baseline_never_loaded() {
        // Without a project the baseline is the cache, and a cache with no
        // page loaded has nothing for the ECU to differ from.
        let mut ecu = HashMap::new();
        ecu.insert(0, vec![1, 2, 3]);
        assert!(pages_with_differences(&HashMap::new(), &ecu, 1, &[3], false).is_empty());
        assert_eq!(
            pages_with_differences(&HashMap::new(), &ecu, 1, &[3], true),
            vec![0],
            "with a project, a page it lacks is one to offer from the ECU"
        );
    }

    #[test]
    fn pages_with_differences_skips_zero_size_pages() {
        let mut baseline = HashMap::new();
        baseline.insert(0, vec![]);
        baseline.insert(1, vec![1]);
        let mut ecu = HashMap::new();
        ecu.insert(1, vec![2]);
        assert_eq!(
            pages_with_differences(&baseline, &ecu, 2, &[0, 1], true),
            vec![1]
        );
    }
}
