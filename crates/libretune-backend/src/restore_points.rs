//! Restore point management commands.

use crate::{Backend, BackendResult};

/// Info about a restore point
#[derive(Debug, Clone, serde::Serialize)]
pub struct RestorePointResponse {
    pub filename: String,
    pub path: String,
    pub created: String,
    pub size_bytes: u64,
}

/// Internal (non-command) restore-point creation, shared with the AI
/// assistant apply path so approved proposals get a pre-apply snapshot.
pub async fn create_restore_point_internal(
    state: &Backend,
) -> Result<RestorePointResponse, String> {
    // `Project::create_restore_point` serializes `project.current_tune`, but
    // that field is only refreshed on load/save — every edit command
    // (update_constant, update_table_data and the table-op helpers) writes
    // `state.current_tune`, so the two diverge. Snapshotting the project copy
    // captured the tune as it was when the project was opened, silently losing
    // every edit made since. Observed on a bench ECU: a saved table edit
    // (veTable[0][0]=42) was captured by the restore point as the original 37.
    //
    // Sync the project's tune from the authoritative in-memory tune before
    // snapshotting so the restore point reflects what the user actually has —
    // the same source `save_tune` writes to CurrentTune.msq. Right after
    // connecting that is only the ECU's pages, which other firmware can't
    // read: with the names, and how it is laid out.
    let current = state.tune_as_it_is().await;

    let mut proj_guard = state.current_project.lock().await;
    let project = proj_guard
        .as_mut()
        .ok_or_else(|| "No project open".to_string())?;

    if let Some(tune) = current {
        project.current_tune = Some(tune);
    }

    let restore_path = project
        .create_restore_point()
        .map_err(|e| format!("Failed to create restore point: {}", e))?;

    // Auto-prune if max_restore_points is set
    let max_points = project.config.settings.max_restore_points;
    if max_points > 0 {
        let _ = project.prune_restore_points(max_points as usize);
    }

    let metadata = std::fs::metadata(&restore_path)
        .map_err(|e| format!("Failed to read restore point metadata: {}", e))?;

    Ok(RestorePointResponse {
        filename: restore_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        path: restore_path.to_string_lossy().to_string(),
        created: chrono::Utc::now().to_rfc3339(),
        size_bytes: metadata.len(),
    })
}

impl Backend {
    /// Create a restore point from the current tune
    pub async fn create_restore_point(&self) -> BackendResult<RestorePointResponse> {
        Ok(create_restore_point_internal(self).await?)
    }

    /// List restore points for the current project
    pub async fn list_restore_points(&self) -> BackendResult<Vec<RestorePointResponse>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_ref()
            .ok_or_else(|| "No project open".to_string())?;

        let points = project
            .list_restore_points()
            .map_err(|e| format!("Failed to list restore points: {}", e))?;

        Ok(points
            .into_iter()
            .map(|p| RestorePointResponse {
                filename: p.filename,
                path: p.path.to_string_lossy().to_string(),
                created: p.created,
                size_bytes: p.size_bytes,
            })
            .collect())
    }

    /// Load a restore point as the current tune
    ///
    /// Delegates to `load_tune`, the canonical tune-apply pipeline. This command
    /// previously carried a stripped-down copy of that pipeline which (a) had no
    /// `Bits` branch and discarded every enum/bits constant via `_ => {}` — after
    /// a bad burn, "restore" reported success while every enum setting sat at INI
    /// defaults — and (b) never updated `state.current_tune`, so every read path
    /// kept serving the pre-restore tune and the next save wrote the old tune
    /// back. Observed live against a bench ECU (ledger R8). Routing through
    /// `load_tune` gives restore the same semantics as loading any tune: full
    /// constant application including bits, state + cache + CurrentTune.msq all
    /// updated, `tune:loaded` emitted.
    pub async fn load_restore_point(&self, filename: String) -> BackendResult<()> {
        // Resolve the restore point path, then release the project lock before
        // delegating — load_tune takes the same lock to persist CurrentTune.msq.
        let restore_path = {
            let proj_guard = self.current_project.lock().await;
            let project = proj_guard
                .as_ref()
                .ok_or_else(|| "No project open".to_string())?;
            project
                .restore_point_path(&filename)
                .map_err(|e| e.to_string())?
        };

        self.load_tune(restore_path.to_string_lossy().to_string())
            .await?;

        // Keep the in-memory project's tune in sync with what was just loaded, so
        // project-level flows (save_tune_to_project, use_project_tune) see the
        // restored tune rather than the pre-restore one.
        let restored = self.current_tune.lock().await.clone();
        if let Some(tune) = restored {
            let mut proj_guard = self.current_project.lock().await;
            if let Some(project) = proj_guard.as_mut() {
                project.current_tune = Some(tune);
            }
        }

        // A restored tune differs from what the ECU is running until the user
        // writes/burns it; load_tune resets tune_modified to false, which would
        // hide that.
        *self.tune_modified.lock().await = true;

        Ok(())
    }

    /// Delete a restore point by filename.
    pub async fn delete_restore_point(&self, filename: String) -> BackendResult<()> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_ref()
            .ok_or_else(|| "No project open".to_string())?;

        Ok(project
            .delete_restore_point(&filename)
            .map_err(|e| format!("Failed to delete restore point: {}", e))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache_read::read_constant_from_cache;
    use crate::events::{Event, TuneSource};
    use crate::test_fixtures::{parse, sample_tune, session_with_project, INI_SYMBOLS, TEST_INI};
    use crate::BackendError;
    use libretune_core::tune::{TuneFile, TuneValue};

    fn req_fuel(tune: &TuneFile) -> Option<f64> {
        match tune.constants.get("reqFuel") {
            Some(TuneValue::Scalar(v)) => Some(*v),
            _ => None,
        }
    }

    #[tokio::test]
    async fn without_a_project_there_are_no_restore_points() {
        let session = Backend::for_test();
        let no_project = BackendError::from("No project open");
        assert_eq!(
            session.create_restore_point().await.unwrap_err(),
            no_project
        );
        assert_eq!(session.list_restore_points().await.unwrap_err(), no_project);
        assert_eq!(
            session
                .load_restore_point("x.msq".into())
                .await
                .unwrap_err(),
            no_project
        );
        assert_eq!(
            session
                .delete_restore_point("x.msq".into())
                .await
                .unwrap_err(),
            no_project
        );
    }

    async fn edit_req_fuel(session: &Backend, value: f64) {
        crate::constant_update::update_constant_internal(session, "reqFuel".into(), value)
            .await
            .unwrap();
    }

    /// Create, list, load and delete. The point holds the tune as edited
    /// (the in-memory tune, not the project's copy from when it opened), and
    /// loading it puts that tune back everywhere it is read from.
    #[tokio::test]
    async fn a_restore_point_round_trips_the_edited_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, dir) = session_with_project(TEST_INI).await;
        let msq = dir.path().join("start.msq");
        sample_tune(&parse(TEST_INI), Some(8)).save(&msq).unwrap();
        session
            .load_tune(msq.to_string_lossy().into_owned())
            .await
            .unwrap();
        edit_req_fuel(&session, 15.0).await;

        let point = session.create_restore_point().await.unwrap();

        assert!(point.size_bytes > 0);
        assert!(std::path::Path::new(&point.path).exists());
        let listed = session.list_restore_points().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].filename, point.filename);
        assert_eq!(req_fuel(&TuneFile::load(&point.path).unwrap()), Some(15.0));

        // Move on, then restore.
        edit_req_fuel(&session, 20.0).await;
        session
            .load_restore_point(point.filename.clone())
            .await
            .unwrap();

        assert_eq!(
            req_fuel(session.current_tune.lock().await.as_ref().unwrap()),
            Some(15.0)
        );
        let project_tune = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune
            .clone()
            .unwrap();
        assert_eq!(req_fuel(&project_tune), Some(15.0), "the project copy too");
        {
            let def = session.definition.lock().await;
            let def = def.as_ref().unwrap();
            let cache = session.tune_cache.lock().await;
            let value = read_constant_from_cache(
                &def.constants["reqFuel"],
                def.endianness,
                cache.as_ref().unwrap(),
            );
            assert!((value - 15.0).abs() < 1e-9, "{value}");
        }
        assert!(
            *session.tune_modified.lock().await,
            "a restored tune is not what the ECU runs until written"
        );
        assert_eq!(
            host.events().last(),
            Some(&Event::TuneLoaded(TuneSource::File))
        );

        session
            .delete_restore_point(point.filename.clone())
            .await
            .unwrap();
        assert!(session.list_restore_points().await.unwrap().is_empty());
        assert!(session.delete_restore_point(point.filename).await.is_err());
    }

    #[tokio::test]
    async fn loading_an_unknown_restore_point_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(TEST_INI).await;
        let events = host.events().len();

        assert!(session
            .load_restore_point("never-made.msq".into())
            .await
            .is_err());
        assert!(!*session.tune_modified.lock().await);
        assert_eq!(host.events().len(), events);
    }
}
