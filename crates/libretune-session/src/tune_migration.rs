//! Tune migration & metadata Tauri commands.

use crate::{Session, SessionResult};
use libretune_core::tune::{ConstantManifestEntry, IniMetadata, MigrationReport};

impl Session {
    /// Get the current migration report (if any) from loading a tune
    pub async fn get_migration_report(&self) -> SessionResult<Option<MigrationReport>> {
        let report = self.migration_report.lock().await;
        Ok(report.clone())
    }

    /// Clear the current migration report
    pub async fn clear_migration_report(&self) -> SessionResult<()> {
        *self.migration_report.lock().await = None;
        Ok(())
    }

    /// Get INI metadata for the currently loaded tune
    pub async fn get_tune_ini_metadata(&self) -> SessionResult<Option<IniMetadata>> {
        let tune = self.current_tune.lock().await;
        Ok(tune.as_ref().and_then(|t| t.ini_metadata.clone()))
    }

    /// Get constant manifest for the currently loaded tune
    pub async fn get_tune_constant_manifest(
        &self,
    ) -> SessionResult<Option<Vec<ConstantManifestEntry>>> {
        let tune = self.current_tune.lock().await;
        Ok(tune.as_ref().and_then(|t| t.constant_manifest.clone()))
    }
}
