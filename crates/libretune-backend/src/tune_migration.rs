//! Tune migration & metadata Tauri commands.

use crate::{Backend, BackendResult};
use libretune_core::tune::{ConstantManifestEntry, IniMetadata, MigrationReport};

impl Backend {
    /// Get the current migration report (if any) from loading a tune
    pub async fn get_migration_report(&self) -> BackendResult<Option<MigrationReport>> {
        let report = self.migration_report.lock().await;
        Ok(report.clone())
    }

    /// Clear the current migration report
    pub async fn clear_migration_report(&self) -> BackendResult<()> {
        *self.migration_report.lock().await = None;
        Ok(())
    }

    /// Get INI metadata for the currently loaded tune
    pub async fn get_tune_ini_metadata(&self) -> BackendResult<Option<IniMetadata>> {
        let tune = self.current_tune.lock().await;
        Ok(tune.as_ref().and_then(|t| t.ini_metadata.clone()))
    }

    /// Get constant manifest for the currently loaded tune
    pub async fn get_tune_constant_manifest(
        &self,
    ) -> BackendResult<Option<Vec<ConstantManifestEntry>>> {
        let tune = self.current_tune.lock().await;
        Ok(tune.as_ref().and_then(|t| t.constant_manifest.clone()))
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;
    use libretune_core::tune::{IniMetadata, MigrationReport, TuneFile};

    #[tokio::test]
    async fn the_migration_report_is_kept_until_cleared() {
        let session = Backend::for_test();
        assert_eq!(session.get_migration_report().await.unwrap(), None);
        let report = MigrationReport {
            missing_in_tune: vec!["newThing".into()],
            severity: "low".into(),
            ..Default::default()
        };
        *session.migration_report.lock().await = Some(report.clone());

        assert_eq!(session.get_migration_report().await.unwrap(), Some(report));
        session.clear_migration_report().await.unwrap();
        assert_eq!(session.get_migration_report().await.unwrap(), None);
    }

    #[tokio::test]
    async fn ini_metadata_and_manifest_come_from_the_loaded_tune() {
        let session = Backend::for_test();
        assert!(session.get_tune_ini_metadata().await.unwrap().is_none());
        assert!(session
            .get_tune_constant_manifest()
            .await
            .unwrap()
            .is_none());

        let mut tune = TuneFile::new("sig");
        tune.ini_metadata = Some(IniMetadata {
            signature: "sig".into(),
            name: "speeduino.ini".into(),
            ..Default::default()
        });
        tune.constant_manifest = Some(Vec::new());
        *session.current_tune.lock().await = Some(tune);

        let metadata = session.get_tune_ini_metadata().await.unwrap().unwrap();
        assert_eq!(metadata.name, "speeduino.ini");
        assert_eq!(
            session.get_tune_constant_manifest().await.unwrap(),
            Some(Vec::new())
        );
    }
}
