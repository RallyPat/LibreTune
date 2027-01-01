//! Reviewing a session's proposals: starting a session with a table's
//! kept set-up (its locked cells too), taking the changes picked into the
//! table as one step of the change history, and letting the rest go.

use libretune_core::autotune::review::{self, Proposal};
use libretune_core::autotune::AutoTuneState;
use tokio::sync::Mutex;

use crate::error::BackendResult;
use crate::Backend;

impl Backend {
    /// The session state holding `table_name`'s proposals: the first
    /// table's or the second's. Kept past a stop.
    pub(crate) async fn autotune_state_of(
        &self,
        table_name: &str,
    ) -> Option<&Mutex<AutoTuneState>> {
        if self.autotune_state.lock().await.table_name.as_deref() == Some(table_name) {
            return Some(&self.autotune_state);
        }
        if self
            .autotune_secondary_state
            .lock()
            .await
            .table_name
            .as_deref()
            == Some(table_name)
        {
            return Some(&self.autotune_secondary_state);
        }
        None
    }

    /// Starts AutoTune on `table_name` (and `second`) with the set-up kept
    /// for each: the first's settings, and each one's locked cells.
    pub async fn start_autotune_setup(
        &self,
        table_name: String,
        second: Option<String>,
    ) -> BackendResult<()> {
        let setup = self.autotune_setup(table_name.clone()).await?;
        let second_locked = match &second {
            Some(s) => self.autotune_setup(s.clone()).await?.locked,
            None => Vec::new(),
        };
        let has_second = second.is_some();
        self.start_autotune(
            table_name,
            second,
            None,
            setup.settings,
            setup.filters,
            setup.authority,
            setup.target_table,
            None,
            None,
        )
        .await?;
        self.autotune_state.lock().await.locked_cells = setup.locked.into_iter().collect();
        let mut secondary = self.autotune_secondary_state.lock().await;
        secondary.locked_cells = if has_second {
            second_locked.into_iter().collect()
        } else {
            Default::default()
        };
        Ok(())
    }

    /// Takes the changes at `cells` into `table_name`: written to the ECU
    /// (or the tune, offline) as one step of the change history, and gone
    /// from the proposals. `smoothed` takes them as smoothed. Locked cells
    /// and cells with no proposal are skipped. Returns how many were taken.
    /// When the ECU missed them they are taken all the same, and the error
    /// is a [`kept`](crate::ecu_write::kept) one.
    pub async fn accept_autotune_changes(
        &self,
        table_name: String,
        cells: Vec<(usize, usize)>,
        smoothed: bool,
    ) -> BackendResult<usize> {
        use libretune_core::tune::history::Source;
        let state = self
            .autotune_state_of(&table_name)
            .await
            .ok_or_else(|| format!("{table_name} has no AutoTune proposals"))?;
        let picked: Vec<Proposal> = {
            let st = state.lock().await;
            if st.is_running {
                return Err("Stop AutoTune before taking its changes".to_string().into());
            }
            let all: Vec<Proposal> = st
                .recommendations
                .values()
                .map(Proposal::from_recommendation)
                .collect();
            let all = if smoothed { review::smooth(&all) } else { all };
            all.into_iter()
                .filter(|p| cells.contains(&p.cell()) && !st.locked_cells.contains(&p.cell()))
                .collect()
        };
        if picked.is_empty() {
            return Ok(0);
        }
        let mut values = crate::table_internals::get_table_data_internal(self, &table_name)
            .await?
            .z_values;
        let taken = review::apply(&mut values, &picked);
        self.record_history(Source::You).await;
        let written = self.update_table_data(table_name, values).await;
        self.record_history(Source::AutoTune).await;
        let missed = match written {
            Err(e) if !crate::ecu_write::kept(&e.to_string()) => return Err(e),
            written => written,
        };
        // The demo has no change history to see it in.
        let _ = self.guide_done(crate::guide::GuideStep::AutoTune).await;
        {
            let mut st = state.lock().await;
            for p in &picked {
                st.recommendations.remove(&p.cell());
            }
        }
        // The open views show the table: they read it again.
        self.host.emit(crate::events::Event::TuneLoaded(
            crate::events::TuneSource::AutoTune,
        ));
        missed.map(|()| taken)
    }

    /// Lets `table_name`'s proposals go: the review is over.
    pub async fn discard_autotune_proposals(&self, table_name: String) -> BackendResult<()> {
        if let Some(state) = self.autotune_state_of(&table_name).await {
            let mut st = state.lock().await;
            if st.is_running {
                return Err("AutoTune is still running".to_string().into());
            }
            st.recommendations.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{
        autotune_session, ecu_page, recommendation, seed_recommendation, start_autotune_on,
        INI_SYMBOLS,
    };
    use libretune_core::autotune::AutoTuneRecommendation;

    /// A change with enough samples to be offered.
    fn change(x: usize, y: usize, from: f64, to: f64) -> AutoTuneRecommendation {
        AutoTuneRecommendation {
            hit_count: 40,
            ..recommendation(x, y, from, to)
        }
    }

    #[tokio::test]
    async fn accepting_writes_the_picked_changes_and_drops_them() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;
        seed_recommendation(&session, false, change(1, 2, 50.0, 55.0)).await;
        seed_recommendation(&session, false, change(2, 1, 50.0, 45.0)).await;
        seed_recommendation(&session, true, change(0, 0, 60.0, 57.0)).await;

        let refused = session
            .accept_autotune_changes("veTable1Tbl".into(), vec![(1, 2)], false)
            .await;
        assert!(refused.is_err(), "not while it runs");

        session.stop_autotune().await.unwrap();
        let taken = session
            .accept_autotune_changes("veTable1Tbl".into(), vec![(1, 2)], false)
            .await
            .unwrap();
        assert_eq!(taken, 1);
        let page = ecu_page(&session, 0).await;
        assert_eq!(page[2 * 4 + 1], 55);
        assert_eq!(page[4 + 2], 50, "the one not picked waits");
        let left = session
            .get_autotune_heatmap(Some("veTable1Tbl".into()))
            .await
            .unwrap();
        assert_eq!(left.len(), 1, "the taken change is gone from the proposals");

        // The second table, after the stop: its own proposals.
        let heat = session
            .get_autotune_heatmap(Some("veTable2Tbl".into()))
            .await
            .unwrap();
        assert_eq!((heat[0].cell_x, heat[0].cell_y), (0, 0));
        session
            .accept_autotune_changes("veTable2Tbl".into(), vec![(0, 0)], false)
            .await
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await[50], 57);
    }

    /// They are in the tune: offering them again would add them twice.
    #[tokio::test]
    async fn changes_the_ecu_missed_are_taken_all_the_same() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", None).await;
        seed_recommendation(&session, false, change(1, 2, 50.0, 55.0)).await;
        session.stop_autotune().await.unwrap();
        simulator.set_link_dropped(true);

        let err = session
            .accept_autotune_changes("veTable1Tbl".into(), vec![(1, 2)], false)
            .await
            .unwrap_err()
            .to_string();

        assert!(crate::ecu_write::kept(&err), "{err}");
        assert!(session.get_autotune_heatmap(None).await.unwrap().is_empty());
        let told = crate::events::Event::TuneLoaded(crate::events::TuneSource::AutoTune);
        assert!(host.events().contains(&told));
        let table = crate::table_internals::get_table_data_internal(&session, "veTable1Tbl")
            .await
            .unwrap();
        assert_eq!(table.z_values[2][1], 55.0);
    }

    #[tokio::test]
    async fn locked_cells_are_left_alone_and_kept_with_the_set_up() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        session
            .set_autotune_locks("veTable1Tbl".into(), vec![(1, 2), (1, 2)])
            .await
            .unwrap();
        let setup = session.autotune_setup("veTable1Tbl".into()).await.unwrap();
        assert_eq!(setup.locked, vec![(1, 2)]);
        // Saving an edited set-up read before keeps them.
        let mut edited = setup.clone();
        edited.locked.clear();
        session
            .save_autotune_setup("veTable1Tbl".into(), edited)
            .await
            .unwrap();
        let setup = session.autotune_setup("veTable1Tbl".into()).await.unwrap();
        assert_eq!(setup.locked, vec![(1, 2)]);

        session
            .start_autotune_setup("veTable1Tbl".into(), None)
            .await
            .unwrap();
        assert!(session
            .autotune_state
            .lock()
            .await
            .locked_cells
            .contains(&(1, 2)));
        seed_recommendation(&session, false, change(1, 2, 50.0, 55.0)).await;
        session.stop_autotune().await.unwrap();
        let taken = session
            .accept_autotune_changes("veTable1Tbl".into(), vec![(1, 2)], false)
            .await
            .unwrap();
        assert_eq!(taken, 0);
        assert_eq!(ecu_page(&session, 0).await[2 * 4 + 1], 50);
    }

    #[tokio::test]
    async fn discarding_ends_the_review() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, "veTable1Tbl", None).await;
        seed_recommendation(&session, false, change(1, 2, 50.0, 55.0)).await;
        session.stop_autotune().await.unwrap();
        session
            .discard_autotune_proposals("veTable1Tbl".into())
            .await
            .unwrap();
        assert!(session.get_autotune_heatmap(None).await.unwrap().is_empty());
        assert_eq!(ecu_page(&session, 0).await[2 * 4 + 1], 50);
    }
}
