//! Whether the connected ECU runs the tune on screen.
//!
//! An edit writes only its own bytes to the ECU, so it is only right while
//! both hold the same tune. They don't when a connect found a difference
//! nobody has settled ("Decide Later"), or another tune was loaded and not
//! sent. An edit then would mix the two, and a burn would keep the mix: both
//! are refused until the user picks one. `tune_mismatch_snapshot` holds the
//! two tunes meanwhile.

use std::collections::HashMap;

use crate::state::TuneMismatchSnapshot;
use crate::Backend;

/// What an edit or a burn says while the tunes differ.
pub const NOT_IN_STEP: &str = "The ECU runs a different tune than this project. Pick which one \
                               to keep first: click “Different tune” in the status bar.";

impl Backend {
    /// Whether the connected ECU's tune differs from the one on screen, with
    /// nothing picked yet.
    pub async fn ecu_tune_differs(&self) -> bool {
        self.connection.lock().await.is_some() && self.tune_mismatch_snapshot.lock().await.is_some()
    }

    /// Before anything that changes or burns the ECU's tune.
    pub(crate) async fn check_in_step(&self) -> Result<(), String> {
        if self.ecu_tune_differs().await {
            return Err(NOT_IN_STEP.into());
        }
        Ok(())
    }

    /// The tune's pages as they are now, to give to [`Self::tune_replaced`].
    pub(crate) async fn pages_now(&self) -> HashMap<u8, Vec<u8>> {
        crate::sync_ecu_data::snapshot_baseline_pages(self).await
    }

    /// Another tune took the place of the one with pages `before`, without
    /// going to the ECU. A connected ECU still runs `before`.
    pub(crate) async fn tune_replaced(&self, before: HashMap<u8, Vec<u8>>) {
        if *self.demo_mode.lock().await || self.connection.lock().await.is_none() {
            return;
        }
        let now = self.pages_now().await;
        let mut snapshot = self.tune_mismatch_snapshot.lock().await;
        // Not settled before either: the ECU's tune is still that one.
        let ecu_pages = snapshot.take().map_or(before, |s| s.ecu_pages);
        if ecu_pages.is_empty() {
            return;
        }
        if ecu_pages.iter().any(|(page, b)| now.get(page) != Some(b)) {
            *snapshot = Some(TuneMismatchSnapshot {
                project_pages: now,
                ecu_pages,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NOT_IN_STEP;
    use crate::test_fixtures::{
        autotune_session, connect_simulator, ecu_page, make_project, parse, sample_tune,
        INI_SYMBOLS, TEST_INI,
    };
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::sync::Arc;

    /// A project whose tune isn't what the simulated ECU runs, connected and
    /// synced, with nothing picked.
    async fn undecided() -> (
        Arc<Backend>,
        libretune_core::simulator::EcuSimulator,
        tempfile::TempDir,
    ) {
        let (dir, project) = make_project(TEST_INI);
        sample_tune(&parse(TEST_INI), Some(16))
            .save(project.path.join("CurrentTune.msq"))
            .unwrap();
        let session = Arc::new(Backend::new(RecordingHost::new()));
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        let simulator = connect_simulator(&session).await;
        session.sync_ecu_data().await.unwrap();
        assert!(session.ecu_tune_differs().await, "the tunes must differ");
        (session, simulator, dir)
    }

    #[tokio::test]
    async fn edits_and_burns_wait_until_a_tune_is_picked() {
        let _guard = INI_SYMBOLS.lock().await;
        let (s, _simulator, _dir) = undecided().await;
        let ecu = ecu_page(&s, 0).await;
        let screen = s.pages_now().await;

        let row = vec![99.0, 1.0, 2.0, 3.0];
        for refused in [
            s.update_constant("reqFuel".into(), 5.0).await,
            s.update_constant_array("veRow".into(), row.clone()).await,
            s.burn_to_ecu(Some(true)).await,
            s.undo_tune().await.map(|_| ()),
        ] {
            assert_eq!(refused.unwrap_err().to_string(), NOT_IN_STEP);
        }
        assert_eq!(ecu_page(&s, 0).await, ecu, "the ECU is as it was");
        assert_eq!(s.pages_now().await, screen, "and so is the screen");

        s.use_ecu_tune().await.unwrap();
        s.update_constant_array("veRow".into(), row).await.unwrap();
        assert_eq!(s.pages_now().await[&0], ecu_page(&s, 0).await);
    }

    #[tokio::test]
    async fn offline_edits_need_no_pick() {
        let _guard = INI_SYMBOLS.lock().await;
        let (s, _simulator, _dir) = undecided().await;
        s.disconnect_ecu().await.unwrap();
        assert!(!s.ecu_tune_differs().await);
        s.update_constant("reqFuel".into(), 5.0).await.unwrap();
    }

    #[tokio::test]
    async fn a_loaded_tune_is_settled_before_the_next_edit() {
        let _guard = INI_SYMBOLS.lock().await;
        let (s, _simulator, dir) = undecided().await;
        s.use_ecu_tune().await.unwrap();
        let ecu = ecu_page(&s, 0).await;

        let mut other = TuneFile::new("loader test 1");
        other
            .constants
            .insert("reqFuel".into(), TuneValue::Scalar(ecu_other(&ecu)));
        let file = dir.path().join("other.msq");
        other.save(&file).unwrap();
        s.load_tune(file.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert!(s.ecu_tune_differs().await);
        assert!(s.update_constant("reqFuel".into(), 5.0).await.is_err());
        assert_eq!(ecu_page(&s, 0).await, ecu, "not sent yet");

        s.use_project_tune().await.unwrap();
        assert!(!s.ecu_tune_differs().await);
        assert_eq!(s.pages_now().await[&0], ecu_page(&s, 0).await);
        s.update_constant("reqFuel".into(), 5.0).await.unwrap();
    }

    /// A reqFuel (0.1 ms a step, first byte) that isn't the ECU's.
    fn ecu_other(page: &[u8]) -> f64 {
        if page[0] == 90 {
            8.0
        } else {
            9.0
        }
    }

    #[tokio::test]
    async fn a_base_map_goes_to_the_connected_ecu() {
        let _guard = INI_SYMBOLS.lock().await;
        let (s, host, _simulator, _dir) = autotune_session().await;
        let before = ecu_page(&s, 0).await;
        let map = s
            .generate_base_map(
                4,
                1800.0,
                240.0,
                "Gasoline".into(),
                "NA".into(),
                "four_stroke".into(),
                "sequential".into(),
                "wasted_spark".into(),
                850,
                7000,
                None,
                None,
            )
            .await
            .unwrap();
        s.apply_base_map(serde_json::to_value(map).unwrap())
            .await
            .unwrap();
        let after = ecu_page(&s, 0).await;
        assert_ne!(before, after);
        assert_eq!(s.pages_now().await[&0], after);
        assert!(!s.ecu_tune_differs().await);
        assert!(host.events().iter().any(|e| matches!(
            e,
            crate::events::Event::TuneLoaded(crate::events::TuneSource::BaseMap)
        )));
    }

    #[tokio::test]
    async fn a_base_map_the_ecu_did_not_take_leaves_the_tunes_to_settle() {
        let _guard = INI_SYMBOLS.lock().await;
        let (s, _host, simulator, _dir) = autotune_session().await;
        let map = s
            .generate_base_map(
                4,
                1800.0,
                240.0,
                "Gasoline".into(),
                "NA".into(),
                "four_stroke".into(),
                "sequential".into(),
                "wasted_spark".into(),
                850,
                7000,
                None,
                None,
            )
            .await
            .unwrap();
        simulator.set_link_dropped(true);
        let e = s
            .apply_base_map(serde_json::to_value(map).unwrap())
            .await
            .unwrap_err();
        assert!(e.to_string().contains("ECU"), "{e}");
        assert!(s.ecu_tune_differs().await);
    }
}
