//! Cross-file tune comparison and merge Tauri commands.

use crate::{Session, SessionResult};
use libretune_core::tune::{TuneDiff, TuneFile};

impl Session {
    /// Compare two tune files (from disk) and return detailed diff
    pub async fn compare_tune_files(
        &self,
        path_a: String,
        path_b: String,
    ) -> SessionResult<TuneDiff> {
        let tune_a =
            TuneFile::load(&path_a).map_err(|e| format!("Failed to load tune A: {}", e))?;
        let tune_b =
            TuneFile::load(&path_b).map_err(|e| format!("Failed to load tune B: {}", e))?;

        Ok(TuneDiff::compare(&tune_a, &tune_b))
    }

    /// Merge selected constants from another tune file into the current tune
    pub async fn merge_from_tune(
        &self,
        source_path: String,
        constant_names: Vec<String>,
    ) -> SessionResult<usize> {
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
    use crate::Session;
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

        let diff = Session::for_test().compare_tune_files(a, b).await.unwrap();

        let mut names: Vec<_> = diff.differences.iter().map(|d| d.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["reqFuel", "veRow"]);
        assert!(diff.signature_match);
    }

    #[tokio::test]
    async fn comparing_a_missing_file_is_an_error() {
        let err = Session::for_test()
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
        let session = Session::for_test();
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
        let err = Session::for_test()
            .merge_from_tune(b, vec!["reqFuel".into()])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("No tune loaded"), "{err}");
    }
}
