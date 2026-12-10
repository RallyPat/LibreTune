//! Saving a tuning session's result so it outlives the session.
//!
//! Recommendations live in memory and nowhere else. Closing the app, or
//! clearing them, throws away a whole drive's collection — which makes the
//! decision to apply them a decision to make *now*, in a car park, on a table
//! nobody has looked at properly. Writing them to a file turns that into a
//! decision that can be made later at a desk, or not at all.

use crate::{Session, SessionResult};
use libretune_core::autotune::{proposal_summary, proposed_ve_table, AutoTuneRecommendation};
use serde::Serialize;

/// A saved proposal: the table as it would be, alongside what it came from.
#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProposal {
    /// Which table this proposes to change.
    pub table_name: String,
    /// The VE table with every recommendation applied, `[row][col]`.
    pub proposed: Vec<Vec<f64>>,
    /// The table as it is now, so the file is a complete record rather than
    /// half of a comparison whose other half may have moved on.
    pub current: Vec<Vec<f64>>,
    /// Cells that would actually change. Not the same as the recommendation
    /// count: the confidence ramp and the change threshold both produce
    /// deliberate no-ops, so counting recommendations overstates the result.
    pub cells_changed: usize,
    /// Largest single change, signed — a fuel cut must not read as a gain.
    pub largest_delta: f64,
    /// Every recommendation, so the file can be re-examined rather than just
    /// applied on trust.
    pub recommendations: Vec<AutoTuneRecommendation>,
    /// ECU signature, so a proposal cannot be quietly applied to another car.
    pub definition_signature: String,
}

impl Session {
    /// Build the proposal for `table_name` from the recommendations AutoTune
    /// collected for that table: the primary's or the secondary's.
    pub async fn build_autotune_proposal(
        &self,
        table_name: String,
    ) -> SessionResult<SavedProposal> {
        let recommendations = self.recommendations_for_table(&table_name).await?;
        if recommendations.is_empty() {
            return Err("No recommendations to save — the session has collected nothing".into());
        }

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cache_guard = self.tune_cache.lock().await;
        let table = def
            .get_table_by_name_or_map(&table_name)
            .ok_or_else(|| format!("Table {table_name} not in the definition"))?;
        let current = crate::start_autotune::read_table_z_values(
            def,
            cache_guard.as_ref(),
            table.map.as_str(),
            table.x_size,
            table.y_size,
        )
        .ok_or("Could not read the current table — is the tune synced?")?;

        let proposed = proposed_ve_table(&current, &recommendations);
        let (cells_changed, largest_delta) = proposal_summary(&current, &recommendations);

        Ok(SavedProposal {
            table_name,
            proposed,
            current,
            cells_changed,
            largest_delta,
            recommendations,
            definition_signature: def.signature.clone(),
        })
    }

    /// Write the proposal to `path`.
    ///
    /// The caller supplies the path so this cannot quietly overwrite a tune; the
    /// UI puts a timestamp in the name. JSON rather than `.msq` deliberately: an
    /// `.msq` is a thing a tool will load and burn, and a proposal is not yet a
    /// tune. It carries the current values and the per-cell hit counts alongside,
    /// which an `.msq` has no room for and which are exactly what is needed to
    /// judge it later.
    pub async fn save_autotune_proposal(
        &self,
        table_name: String,
        path: String,
    ) -> SessionResult<String> {
        let proposal = self.build_autotune_proposal(table_name).await?;
        let text = serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("write {path}: {e}"))?;
        tracing::info!(
            path = %path,
            cells = proposal.cells_changed,
            largest = proposal.largest_delta,
            "autotune proposal saved"
        );
        Ok(format!(
            "Saved {} changed cell(s), largest {:+.1}, to {}",
            proposal.cells_changed, proposal.largest_delta, path
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::SavedProposal;
    use crate::test_fixtures::{
        autotune_session, recommendation, seed_recommendation, start_autotune_on, INI_SYMBOLS,
    };
    use crate::Session;

    #[tokio::test]
    async fn the_proposal_is_the_current_table_with_the_recommendations_applied() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        seed_recommendation(&session, false, recommendation(3, 0, 50.0, 42.0)).await;

        let proposal = session
            .build_autotune_proposal("veTable1Tbl".into())
            .await
            .unwrap();
        assert_eq!(proposal.table_name, "veTable1Tbl");
        assert_eq!(proposal.current, vec![vec![50.0; 4]; 4]);
        let mut expected = vec![vec![50.0; 4]; 4];
        expected[2][1] = 55.0;
        expected[0][3] = 42.0;
        assert_eq!(proposal.proposed, expected);
        assert_eq!(proposal.cells_changed, 2);
        assert_eq!(proposal.largest_delta, -8.0, "the cut is the larger change");
        assert_eq!(proposal.recommendations.len(), 2);
        assert_eq!(proposal.definition_signature, "autotune test 1");
    }

    #[tokio::test]
    async fn the_secondary_tables_proposal_uses_the_secondary_tables_recommendations() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        seed_recommendation(&session, true, recommendation(0, 3, 60.0, 66.0)).await;
        // Stop keeps the recommendations but clears the config, and a proposal
        // is usually saved after stopping.
        session.stop_autotune().await.unwrap();

        let proposal = session
            .build_autotune_proposal("veTable2Tbl".into())
            .await
            .unwrap();
        assert_eq!(proposal.table_name, "veTable2Tbl");
        assert_eq!(proposal.current, vec![vec![60.0; 4]; 4]);
        let mut expected = vec![vec![60.0; 4]; 4];
        expected[3][0] = 66.0;
        assert_eq!(proposal.proposed, expected);
        assert_eq!(proposal.cells_changed, 1);
        assert_eq!(proposal.largest_delta, 6.0);
        assert_eq!(proposal.recommendations.len(), 1);
        assert_eq!(proposal.recommendations[0].cell_x, 0);
        assert_eq!(proposal.recommendations[0].cell_y, 3);

        let primary = session
            .build_autotune_proposal("veTable1Tbl".into())
            .await
            .unwrap();
        assert_eq!(primary.proposed[2][1], 55.0);
        assert_eq!(primary.recommendations.len(), 1);
    }

    #[tokio::test]
    async fn a_proposal_needs_recommendations_a_known_table_and_a_synced_tune() {
        let session = Session::for_test();
        let err = session
            .build_autotune_proposal("veTable1Tbl".into())
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Table veTable1Tbl is not part of the AutoTune session"
        );

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", None).await;
        let err = session
            .build_autotune_proposal("veTable1Tbl".into())
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "No recommendations to save — the session has collected nothing"
        );

        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        // A table of the definition that AutoTune did not run on.
        let err = session
            .build_autotune_proposal("veTable2Tbl".into())
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Table veTable2Tbl is not part of the AutoTune session"
        );

        // The definition no longer has the table the recommendations are for.
        session.autotune_state.lock().await.table_name = Some("noSuchTable".into());
        let err = session
            .build_autotune_proposal("noSuchTable".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Table noSuchTable not in the definition");
        session.autotune_state.lock().await.table_name = Some("veTable1Tbl".into());

        *session.tune_cache.lock().await = None;
        let err = session
            .build_autotune_proposal("veTable1Tbl".into())
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Could not read the current table — is the tune synced?"
        );
    }

    #[tokio::test]
    async fn a_saved_proposal_reads_back_whole() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;

        let path = dir.path().join("proposal.json");
        let message = session
            .save_autotune_proposal("veTable1Tbl".into(), path.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert!(message.contains("proposal.json"), "{message}");

        let saved: SavedProposal =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.proposed[2][1], 55.0);
        assert_eq!(saved.cells_changed, 1);

        let unwritable = dir.path().join("missing").join("proposal.json");
        let err = session
            .save_autotune_proposal(
                "veTable1Tbl".into(),
                unwritable.to_string_lossy().into_owned(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("write "), "{err}");
    }
}
