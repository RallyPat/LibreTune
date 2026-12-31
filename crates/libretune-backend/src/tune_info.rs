//! Tune info & new tune commands.

use crate::{Backend, BackendResult};
use libretune_core::tune::TuneFile;
use serde::Serialize;

#[derive(Serialize)]
pub struct TuneInfo {
    pub path: Option<String>,
    pub signature: String,
    pub modified: bool,
    pub has_tune: bool,
}

impl Backend {
    /// Gets information about the currently loaded tune.
    ///
    /// Returns: TuneInfo with path, signature, and modification status
    pub async fn get_tune_info(&self) -> BackendResult<TuneInfo> {
        let tune_guard = self.current_tune.lock().await;
        let path_guard = self.current_tune_path.lock().await;
        let modified = *self.tune_modified.lock().await;

        match &*tune_guard {
            Some(tune) => Ok(TuneInfo {
                path: path_guard.as_ref().map(|p| p.to_string_lossy().to_string()),
                signature: tune.signature.clone(),
                modified,
                has_tune: true,
            }),
            None => Ok(TuneInfo {
                path: None,
                signature: String::new(),
                modified: false,
                has_tune: false,
            }),
        }
    }

    /// Whether the open tune holds any of the ECU's values: pages read from
    /// the ECU or loaded from a tune file, or a saved tune's named values.
    ///
    /// A project made without a tune file has none until it is read from
    /// the ECU or a tune is loaded. The definition has nothing to stand in
    /// for them (no defaults for tables), so the editors say there is no
    /// tune instead of showing made-up zeros that could reach the ECU.
    /// PC variables (the app's own settings) don't count.
    pub async fn tune_has_values(&self) -> bool {
        let pages_read = self
            .tune_cache
            .lock()
            .await
            .as_ref()
            .is_some_and(|c| (0..c.page_count()).any(|p| c.get_page(p).is_some()));
        if pages_read {
            return true;
        }
        let def = self.definition.lock().await;
        let tune = self.current_tune.lock().await;
        tune.as_ref().is_some_and(|t| {
            !t.pages.is_empty()
                || t.constants.keys().any(|name| {
                    def.as_ref()
                        .and_then(|d| d.constants.get(name))
                        .is_none_or(|c| !c.is_pc_variable)
                })
        })
    }

    pub async fn new_tune(&self) -> BackendResult<()> {
        *self.mcp_draft.lock().await = None;
        let def_guard = self.definition.lock().await;
        let signature = def_guard
            .as_ref()
            .map(|d| d.signature.clone())
            .unwrap_or_else(|| "Unknown".to_string());

        let tune = TuneFile::new(&signature);

        *self.current_tune.lock().await = Some(tune);
        *self.current_tune_path.lock().await = None;
        *self.tune_modified.lock().await = false;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::ini_meta::tests::{session_with, META_INI};
    use crate::test_fixtures::{parse, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    #[tokio::test]
    async fn with_no_tune_the_info_says_so() {
        let info = Backend::for_test().get_tune_info().await.unwrap();
        assert!(!info.has_tune && !info.modified);
        assert_eq!((info.path, info.signature.as_str()), (None, ""));
    }

    #[tokio::test]
    async fn the_info_describes_the_loaded_tune() {
        let session = Backend::for_test();
        *session.current_tune.lock().await =
            Some(libretune_core::tune::TuneFile::new("speeduino 202501"));
        *session.current_tune_path.lock().await = Some("/tunes/base.msq".into());
        *session.tune_modified.lock().await = true;

        let info = session.get_tune_info().await.unwrap();
        assert!(info.has_tune && info.modified);
        assert_eq!(info.signature, "speeduino 202501");
        assert_eq!(info.path.as_deref(), Some("/tunes/base.msq"));
    }

    /// A new tune takes the INI's signature and starts unsaved and clean.
    #[tokio::test]
    async fn a_new_tune_replaces_the_loaded_one() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        *session.current_tune_path.lock().await = Some("/tunes/old.msq".into());
        *session.tune_modified.lock().await = true;

        session.new_tune().await.unwrap();

        let info = session.get_tune_info().await.unwrap();
        assert!(info.has_tune && !info.modified);
        assert_eq!((info.signature.as_str(), info.path), ("meta test 1", None));
        let tune = session.current_tune.lock().await;
        assert!(tune.as_ref().unwrap().constants.is_empty());
    }

    /// [`TEST_INI`] with an empty tune: a project made without a tune file.
    async fn blank_session() -> Backend {
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.current_tune.lock().await = Some(TuneFile::new(def.signature.clone()));
        *session.definition.lock().await = Some(def);
        session
    }

    async fn set_value(session: &Backend, name: &str, value: f64) {
        let mut tune = session.current_tune.lock().await;
        tune.as_mut()
            .unwrap()
            .constants
            .insert(name.into(), TuneValue::Scalar(value));
    }

    #[tokio::test]
    async fn a_project_made_without_a_tune_has_no_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        assert!(!blank_session().await.tune_has_values().await);
        assert!(!Backend::for_test().tune_has_values().await);
    }

    #[tokio::test]
    async fn the_app_s_own_settings_are_not_tune_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = blank_session().await;
        set_value(&session, "rpmwarn", 7000.0).await;
        assert!(!session.tune_has_values().await);
    }

    #[tokio::test]
    async fn pages_read_from_the_ecu_are_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = blank_session().await;
        {
            let mut cache = session.tune_cache.lock().await;
            cache.as_mut().unwrap().load_page(0, vec![0; 16]);
        }
        assert!(session.tune_has_values().await);
    }

    #[tokio::test]
    async fn a_loaded_tune_s_pages_or_named_values_are_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let paged = blank_session().await;
        {
            let mut tune = paged.current_tune.lock().await;
            tune.as_mut().unwrap().pages.insert(0, vec![0; 16]);
        }
        assert!(paged.tune_has_values().await);

        let named = blank_session().await;
        set_value(&named, "reqFuel", 10.0).await;
        assert!(named.tune_has_values().await);
    }

    #[tokio::test]
    async fn a_new_tune_without_an_ini_has_an_unknown_signature() {
        let session = Backend::for_test();
        session.new_tune().await.unwrap();
        assert_eq!(session.get_tune_info().await.unwrap().signature, "Unknown");
    }
}
