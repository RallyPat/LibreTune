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
