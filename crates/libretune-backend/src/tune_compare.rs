//! Cross-file tune comparison and merge.

use crate::{Backend, BackendResult};
use libretune_core::tune::{TuneDiff, TuneFile};

impl Backend {
    /// Compare two tune files (from disk) and return detailed diff
    pub async fn compare_tune_files(
        &self,
        path_a: String,
        path_b: String,
    ) -> BackendResult<TuneDiff> {
        let tune_a =
            TuneFile::load(&path_a).map_err(|e| format!("Failed to load tune A: {}", e))?;
        let tune_b =
            TuneFile::load(&path_b).map_err(|e| format!("Failed to load tune B: {}", e))?;

        Ok(TuneDiff::compare(&tune_a, &tune_b))
    }

    /// Compare the open tune, as it is now (every edit included), with a
    /// tune file: A is the open tune, B the file.
    pub async fn compare_open_tune_with(&self, path_b: String) -> BackendResult<TuneDiff> {
        let tune_b =
            TuneFile::load(&path_b).map_err(|e| format!("Failed to load the tune: {}", e))?;
        // Lock order: definition, tune_cache, current_tune.
        let def_guard = self.definition.lock().await;
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let mut open = tune_guard.as_ref().ok_or("No tune loaded")?.clone();
        if let (Some(cache), Some(def)) = (cache_guard.as_ref(), def_guard.as_ref()) {
            crate::save_tune::copy_cache_into_tune(&mut open, cache, def);
        }
        Ok(TuneDiff::compare(&open, &tune_b))
    }

    /// Merge the chosen settings from a tune file into the open tune, as one
    /// entry in the change history ("Merged N from <file>"), so it can be
    /// undone. Returns how many were merged.
    pub async fn merge_from_tune(
        &self,
        source_path: String,
        constant_names: Vec<String>,
    ) -> BackendResult<usize> {
        use libretune_core::tune::history::Source;
        self.record_history(Source::You).await;
        let before = self.pages_now().await;
        let merged = self
            .merge_from_tune_inner(source_path.clone(), constant_names)
            .await?;
        self.tune_replaced(before).await;
        if merged > 0 {
            let file = std::path::Path::new(&source_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(source_path);
            let what = if merged == 1 { "setting" } else { "settings" };
            self.record_history_as(
                Source::Loaded,
                format!("Merged {merged} {what} from {file}"),
            )
            .await;
        }
        Ok(merged)
    }

    /// Merge selected constants from another tune file into the current tune
    async fn merge_from_tune_inner(
        &self,
        source_path: String,
        constant_names: Vec<String>,
    ) -> BackendResult<usize> {
        let source = TuneFile::load(&source_path)
            .map_err(|e| format!("Failed to load source tune: {}", e))?;

        // Lock order: definition, then tune_cache, then current_tune — matching the
        // convention used everywhere else these are held together (avoids an AB-BA
        // deadlock against e.g. get_table_data/get_all_constant_values). Acquired
        // upfront even though cache/def are only used conditionally below.
        let def_guard = self.definition.lock().await;
        let mut cache_guard = self.tune_cache.lock().await;
        let mut tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_mut().ok_or("No tune loaded")?;

        let merged = TuneDiff::merge_selected(tune, &source, &constant_names);

        if merged > 0 {
            if let (Some(cache), Some(def)) = (cache_guard.as_mut(), def_guard.as_ref()) {
                // Encode via the shared helper (width, endianness, bits, arrays, strings).
                let mut selected = TuneFile::new("");
                selected.constants = constant_names
                    .iter()
                    .filter_map(|n| Some((n.clone(), source.constants.get(n)?.clone())))
                    .collect();
                crate::tune_apply::apply_tune_constants_to_cache(
                    cache,
                    def,
                    &selected,
                    &Default::default(),
                );
            }
        }

        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{parse, sample_tune, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    /// Two tunes on disk for [`TEST_INI`]: the sample one, and one with a
    /// different reqFuel and veRow.
    fn two_tunes(dir: &std::path::Path) -> (String, String) {
        let def = parse(TEST_INI);
        let a = sample_tune(&def, None);
        let mut b = sample_tune(&def, None);
        b.constants.insert("reqFuel".into(), TuneValue::Scalar(9.5));
        b.constants
            .insert("veRow".into(), TuneValue::Array(vec![1.0, 2.0, 3.0, 4.0]));
        let (pa, pb) = (dir.join("a.msq"), dir.join("b.msq"));
        a.save(&pa).unwrap();
        b.save(&pb).unwrap();
        (
            pa.to_string_lossy().into_owned(),
            pb.to_string_lossy().into_owned(),
        )
    }

    #[tokio::test]
    async fn comparing_two_tune_files_lists_the_constants_that_differ() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_tunes(dir.path());

        let diff = Backend::for_test().compare_tune_files(a, b).await.unwrap();

        let mut names: Vec<_> = diff.differences.iter().map(|d| d.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["reqFuel", "veRow"]);
        assert!(diff.signature_match);
    }

    #[tokio::test]
    async fn comparing_a_missing_file_is_an_error() {
        let err = Backend::for_test()
            .compare_tune_files("/no/such/a.msq".into(), "/no/such/b.msq".into())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("tune A"), "{err}");
    }

    #[tokio::test]
    async fn merging_writes_only_the_chosen_constants() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_tunes(dir.path());
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, vec![0xAA; 16]);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(TuneFile::load(&a).unwrap());

        let merged = session
            .merge_from_tune(b, vec!["reqFuel".into(), "notInEither".into()])
            .await
            .unwrap();

        assert_eq!(merged, 1);
        let cache = session.tune_cache.lock().await;
        let page = cache.as_ref().unwrap().get_page(0).unwrap();
        assert_eq!(page[0], 95); // reqFuel 9.5 ms
        assert_eq!(&page[2..6], &[0xAA; 4]); // veRow was not chosen
        let tune = session.current_tune.lock().await;
        let tune = tune.as_ref().unwrap();
        assert!(matches!(tune.constants.get("reqFuel"), Some(TuneValue::Scalar(v)) if *v == 9.5));
        assert!(matches!(tune.constants.get("veRow"), Some(TuneValue::Array(v)) if v[0] == 10.0));
    }

    #[tokio::test]
    async fn merging_needs_a_loaded_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (_, b) = two_tunes(dir.path());
        let err = Backend::for_test()
            .merge_from_tune(b, vec!["reqFuel".into()])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("No tune loaded"), "{err}");
    }

    #[tokio::test]
    async fn the_open_tune_is_compared_as_it_is_now_and_a_merge_drops_out() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_tunes(dir.path());
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        let mut cache = TuneCache::from_definition(&def);
        let mut page = vec![0u8; 16];
        page[0] = 80; // reqFuel 8.0 ms, as in tune A
        page[1] = 3; // nCylinders "4"
        page[2..6].copy_from_slice(&[10, 20, 30, 40]);
        cache.load_page(0, page);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(TuneFile::load(&a).unwrap());

        // An edit not saved yet (only in the cache) counts.
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_bytes(0, 0, &[50]);
        let diff = session.compare_open_tune_with(a.clone()).await.unwrap();
        let names: Vec<_> = diff.differences.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["reqFuel"]);

        // What was merged in no longer differs from the file it came from.
        let before = session.compare_open_tune_with(b.clone()).await.unwrap();
        assert!(before.differences.iter().any(|d| d.name == "reqFuel"));
        session
            .merge_from_tune(b.clone(), vec!["reqFuel".into()])
            .await
            .unwrap();
        let after = session.compare_open_tune_with(b).await.unwrap();
        assert!(!after.differences.iter().any(|d| d.name == "reqFuel"));
        assert!(after.differences.iter().any(|d| d.name == "veRow"));
    }
}
