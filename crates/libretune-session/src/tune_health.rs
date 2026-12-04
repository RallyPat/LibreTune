//! Tune anomaly detection, health scoring, predicted-fill, and dyno overlay commands.

use crate::table_internals::get_table_data_internal;
use crate::{Session, SessionResult};

impl Session {
    /// Get predicted VE table fill values for low-coverage cells.
    pub async fn get_predicted_fills(
        &self,
        table_name: String,
        min_confidence: Option<f64>,
        min_hit_count: Option<u32>,
    ) -> SessionResult<Vec<libretune_core::autotune::predictor::PredictedCell>> {
        use libretune_core::autotune::predictor::{PredictorConfig, VePredictor};

        let table_data = get_table_data_internal(self, &table_name).await?;

        let table_values = &table_data.z_values;
        let rows = table_values.len();
        let cols = if rows > 0 { table_values[0].len() } else { 0 };

        let at_guard = self.autotune_state.lock().await;
        let recs = at_guard.get_recommendations();
        let mut hit_counts = vec![vec![0u32; cols]; rows];
        for rec in &recs {
            if rec.cell_y < rows && rec.cell_x < cols {
                hit_counts[rec.cell_y][rec.cell_x] = rec.hit_count;
            }
        }
        drop(at_guard);

        let config = PredictorConfig {
            min_confidence: min_confidence.unwrap_or(0.3),
            min_hit_count: min_hit_count.unwrap_or(3),
            ..Default::default()
        };

        let predictor = VePredictor::new(config);

        Ok(predictor.predict_cells(
            table_values,
            &hit_counts,
            &table_data.x_bins,
            &table_data.y_bins,
        ))
    }

    /// Detect anomalies in a VE/fuel table.
    pub async fn get_tune_anomalies(
        &self,
        table_name: String,
        outlier_sigma: Option<f64>,
    ) -> SessionResult<Vec<libretune_core::autotune::anomaly::TuneAnomaly>> {
        use libretune_core::autotune::anomaly::{AnomalyConfig, AnomalyDetector};

        let table_data = get_table_data_internal(self, &table_name).await?;

        let config = AnomalyConfig {
            outlier_sigma: outlier_sigma.unwrap_or(2.0),
            ..Default::default()
        };

        let detector = AnomalyDetector::new(config);

        Ok(detector.detect_anomalies(&table_data.z_values, &table_data.x_bins, &table_data.y_bins))
    }

    /// Get a tune health report scoring the VE table by region.
    pub async fn get_tune_health_report(
        &self,
        table_name: String,
    ) -> SessionResult<libretune_core::autotune::health::TuneHealthReport> {
        use libretune_core::autotune::health::{HealthConfig, HealthScorer};

        let table_data = get_table_data_internal(self, &table_name).await?;

        let table_values = &table_data.z_values;
        let rows = table_values.len();
        let cols = if rows > 0 { table_values[0].len() } else { 0 };

        let at_guard = self.autotune_state.lock().await;
        let recs = at_guard.get_recommendations();
        let mut hit_counts = vec![vec![0u32; cols]; rows];
        for rec in &recs {
            if rec.cell_y < rows && rec.cell_x < cols {
                hit_counts[rec.cell_y][rec.cell_x] = rec.hit_count;
            }
        }
        drop(at_guard);

        let scorer = HealthScorer::new(HealthConfig::default());

        Ok(scorer.score_table(
            table_values,
            &hit_counts,
            &table_data.x_bins,
            &table_data.y_bins,
        ))
    }

    /// Map dyno data onto a table for overlay visualization.
    pub async fn get_dyno_table_overlay(
        &self,
        table_name: String,
        dyno_run: libretune_core::datalog::dyno::DynoRun,
    ) -> SessionResult<libretune_core::datalog::dyno::DynoTableOverlay> {
        let table_data = get_table_data_internal(self, &table_name).await?;
        Ok(dyno_run.map_to_table(&table_data.x_bins, &table_data.y_bins, None))
    }
}

#[cfg(test)]
mod tests {
    use crate::table_internals::table_tests::{table_image, table_session};
    use crate::test_fixtures::INI_SYMBOLS;
    use libretune_core::datalog::dyno::{DynoDataPoint, DynoRun};

    /// [`table_image`] with one VE cell far above its neighbours.
    fn spiked() -> Vec<u8> {
        let mut page = table_image();
        page[8 + 4 + 1] = 250; // row 1, column 1: 125 %
        page
    }

    #[tokio::test]
    async fn a_spike_in_the_table_is_reported_where_it_is() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(spiked()).await;

        let anomalies = session
            .get_tune_anomalies("veTbl".into(), Some(1.5))
            .await
            .unwrap();

        assert!(
            anomalies
                .iter()
                .any(|a| a.row == 1 && a.col == 1 && a.value == 125.0),
            "{anomalies:?}"
        );
        // A smooth table has none at that cell.
        let session = table_session(table_image()).await;
        let anomalies = session
            .get_tune_anomalies("veTbl".into(), None)
            .await
            .unwrap();
        assert!(
            !anomalies.iter().any(|a| a.row == 1 && a.col == 1),
            "{anomalies:?}"
        );
    }

    #[tokio::test]
    async fn the_health_report_scores_every_cell_of_the_table() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let report = session
            .get_tune_health_report("veTbl".into())
            .await
            .unwrap();

        assert_eq!(report.total_cells, 12);
        assert_eq!(report.data_coverage_cells, 0); // no AutoTune data yet
        assert!(report.overall_score <= 100);
    }

    #[tokio::test]
    async fn predicted_fills_stay_inside_the_table() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let cells = session
            .get_predicted_fills("veTbl".into(), Some(0.0), Some(0))
            .await
            .unwrap();

        assert!(cells.iter().all(|c| c.row < 3 && c.col < 4), "{cells:?}");
    }

    #[tokio::test]
    async fn dyno_points_land_on_the_nearest_rpm_column_of_the_top_row() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let run = DynoRun {
            name: "Baseline".into(),
            data: vec![DynoDataPoint {
                rpm: 2900.0,
                hp: Some(150.0),
                torque: Some(270.0),
                afr: None,
                boost: None,
                time: None,
            }],
            peak_hp: None,
            peak_torque: None,
            color: "#fff".into(),
            source_file: None,
        };

        let overlay = session
            .get_dyno_table_overlay("veTbl".into(), run)
            .await
            .unwrap();

        assert_eq!(overlay.cell_data.len(), 1);
        let cell = &overlay.cell_data[0];
        assert_eq!((cell.row, cell.col), (2, 2));
        assert_eq!(cell.hp, Some(150.0));
    }

    #[tokio::test]
    async fn health_tools_report_an_unknown_table() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        assert!(session.get_tune_health_report("nope".into()).await.is_err());
        assert!(session
            .get_tune_anomalies("nope".into(), None)
            .await
            .is_err());
        assert!(session
            .get_predicted_fills("nope".into(), None, None)
            .await
            .is_err());
    }
}
