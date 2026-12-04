//! Tune info & new tune commands.

use crate::{Session, SessionResult};
use libretune_core::tune::TuneFile;
use serde::Serialize;

#[derive(Serialize)]
pub struct TuneInfo {
    pub path: Option<String>,
    pub signature: String,
    pub modified: bool,
    pub has_tune: bool,
}

impl Session {
    /// Gets information about the currently loaded tune.
    ///
    /// Returns: TuneInfo with path, signature, and modification status
    pub async fn get_tune_info(&self) -> SessionResult<TuneInfo> {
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

    pub async fn new_tune(&self) -> SessionResult<()> {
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
    use crate::test_fixtures::INI_SYMBOLS;
    use crate::Session;

    #[tokio::test]
    async fn with_no_tune_the_info_says_so() {
        let info = Session::for_test().get_tune_info().await.unwrap();
        assert!(!info.has_tune && !info.modified);
        assert_eq!((info.path, info.signature.as_str()), (None, ""));
    }

    #[tokio::test]
    async fn the_info_describes_the_loaded_tune() {
        let session = Session::for_test();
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

    #[tokio::test]
    async fn a_new_tune_without_an_ini_has_an_unknown_signature() {
        let session = Session::for_test();
        session.new_tune().await.unwrap();
        assert_eq!(session.get_tune_info().await.unwrap().signature, "Unknown");
    }
}
