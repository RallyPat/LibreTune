//! Offline log analysis: run a recorded drive through AutoTune.
//!
//! The backend for the Log Analyze view. Reference tables are resolved through
//! the same [`resolve_reference_tables`] the live session uses, so the target
//! table is discovered, axis-corrected and anchored identically — an offline
//! answer that disagreed with the live one would be worse than none.
//!
//! `.ltlog` is streamed from disk (named columns only). Other formats still
//! arrive pre-parsed from the frontend, where `.msl` preamble handling lives.

use crate::{Backend, BackendResult};
use libretune_core::autotune::replay::{replay, LogChannels, ReplayConfig, ReplayReport};
use serde::Deserialize;

use crate::start_autotune::resolve_reference_tables;

/// Channel names in the file that map onto AutoTune's required columns.
#[derive(Debug, Deserialize)]
pub struct LogColumnMap {
    pub rpm: String,
    pub load: String,
    pub afr: String,
    #[serde(default)]
    pub ve: Option<String>,
    #[serde(default)]
    pub clt: Option<String>,
    #[serde(default)]
    pub tps: Option<String>,
    #[serde(default)]
    pub tps_rate: Option<String>,
    #[serde(default)]
    pub fuel_cut: Option<String>,
    #[serde(default)]
    pub accel_enrich: Option<String>,
}

async fn analyse_channels(
    state: &Backend,
    table_name: String,
    log: LogChannels,
    config: ReplayConfig,
    target_afr_table_name: Option<String>,
    lambda_delay_table_name: Option<String>,
) -> Result<ReplayReport, String> {
    if log.is_empty() {
        return Err("The log has no samples with rpm, load and AFR.".into());
    }

    let def_guard = state.definition.lock().await;
    let def = def_guard
        .as_ref()
        .ok_or_else(|| "No ECU definition loaded".to_string())?;
    let cache_guard = state.tune_cache.lock().await;
    let cache = cache_guard.as_ref();

    let table = def
        .get_table_by_name_or_map(&table_name)
        .ok_or_else(|| format!("Table {table_name} not found in the definition"))?;

    let (x_bins, y_bins) = crate::start_autotune::read_table_axes(def, cache, table)
        .ok_or_else(|| format!("Could not read the axes of {table_name}"))?;

    let (tables, source) = resolve_reference_tables(
        def,
        cache,
        &table_name,
        target_afr_table_name.as_deref(),
        lambda_delay_table_name.as_deref(),
    );

    tracing::info!(
        table = %table_name,
        samples = log.len(),
        target_afr_source = ?source,
        min_steady_ms = config.filters.min_steady_ms,
        "analyse_log: replaying"
    );

    let report = replay(&log, &x_bins, &y_bins, &tables, &config);
    Ok(report)
}

impl Backend {
    pub async fn analyse_log(
        &self,
        table_name: String,
        log: LogChannels,
        config: ReplayConfig,
        target_afr_table_name: Option<String>,
        lambda_delay_table_name: Option<String>,
    ) -> BackendResult<ReplayReport> {
        analyse_channels(
            self,
            table_name,
            log,
            config,
            target_afr_table_name,
            lambda_delay_table_name,
        )
        .await
        .map_err(Into::into)
    }

    /// Stream a `.ltlog` and run AutoTune on it. Only the named columns are
    /// kept in RAM — not the whole 100-channel file.
    pub async fn analyse_log_file(
        &self,
        path: String,
        table_name: String,
        columns: LogColumnMap,
        config: ReplayConfig,
        target_afr_table_name: Option<String>,
        lambda_delay_table_name: Option<String>,
    ) -> BackendResult<ReplayReport> {
        let names = [
            columns.rpm.as_str(),
            columns.load.as_str(),
            columns.afr.as_str(),
            columns.ve.as_deref().unwrap_or(""),
            columns.clt.as_deref().unwrap_or(""),
            columns.tps.as_deref().unwrap_or(""),
            columns.tps_rate.as_deref().unwrap_or(""),
            columns.fuel_cut.as_deref().unwrap_or(""),
            columns.accel_enrich.as_deref().unwrap_or(""),
        ];
        let wanted: Vec<&str> = names.iter().copied().filter(|s| !s.is_empty()).collect();
        let (_, mut time_ms, cols) =
            libretune_core::datalog::ltlog::extract_ltlog_columns(&path, &wanted)
                .map_err(|e| format!("Failed to read log: {e}"))?;
        if time_ms.is_empty() {
            return Err("The log has no samples with rpm, load and AFR.".into());
        }
        let t0 = time_ms[0];
        for t in &mut time_ms {
            *t -= t0;
        }
        let mut by_name = std::collections::HashMap::new();
        for (name, col) in wanted.iter().zip(cols) {
            by_name.insert(*name, col);
        }
        let mut take = |n: &str| by_name.remove(n).unwrap_or_default();
        let log = LogChannels {
            time_ms,
            rpm: take(&columns.rpm),
            load: take(&columns.load),
            afr: take(&columns.afr),
            ve: take(columns.ve.as_deref().unwrap_or("")),
            clt: take(columns.clt.as_deref().unwrap_or("")),
            tps: take(columns.tps.as_deref().unwrap_or("")),
            tps_rate: take(columns.tps_rate.as_deref().unwrap_or("")),
            fuel_cut: take(columns.fuel_cut.as_deref().unwrap_or("")),
            accel_enrich: take(columns.accel_enrich.as_deref().unwrap_or("")),
            declared: Vec::new(),
        };
        analyse_channels(
            self,
            table_name,
            log,
            config,
            target_afr_table_name,
            lambda_delay_table_name,
        )
        .await
        .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::LogColumnMap;
    use crate::realtime_stream::feed_data_logger;
    use crate::test_fixtures::{autotune_session, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::autotune::replay::{LogChannels, ReplayConfig};
    use std::collections::HashMap;
    use std::time::Duration;

    /// A steady cruise at 3000 rpm / 60 kPa, 200 samples 50 ms apart, on
    /// warm coolant and running 5% lean of the 14.7 target.
    fn cruise() -> LogChannels {
        let n = 200;
        LogChannels {
            time_ms: (0..n).map(|i| i as f64 * 50.0).collect(),
            rpm: vec![3000.0; n],
            load: vec![60.0; n],
            afr: vec![15.4; n],
            clt: vec![90.0; n],
            ..Default::default()
        }
    }

    /// The default settings with a Celsius coolant threshold the cruise
    /// clears.
    fn config() -> ReplayConfig {
        let mut config = ReplayConfig::default();
        config.filters.min_clt = 70.0;
        config
    }

    async fn analyse(session: &Backend, table: &str, log: LogChannels) -> Result<usize, String> {
        session
            .analyse_log(table.into(), log, config(), None, None)
            .await
            .map(|report| report.total_samples as usize)
            .map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn a_recorded_drive_is_replayed_against_the_tables_axes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        let report = session
            .analyse_log("veTable1Tbl".into(), cruise(), config(), None, None)
            .await
            .unwrap();
        assert!(
            report.total_samples > 100,
            "{} accepted, {:?}",
            report.total_samples,
            report.rejections
        );
        assert_eq!(report.verdicts.len(), 200);
        // The coverage map has the table's own 4 x 4 shape.
        assert_eq!(report.coverage.len(), 4);
        assert!(report.coverage.iter().all(|row| row.len() == 4));
    }

    #[tokio::test]
    async fn a_replay_needs_samples_a_definition_and_a_table_with_axes() {
        assert_eq!(
            analyse(&Backend::for_test(), "veTable1Tbl", cruise())
                .await
                .unwrap_err(),
            "No ECU definition loaded"
        );

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        assert_eq!(
            analyse(&session, "veTable1Tbl", LogChannels::default())
                .await
                .unwrap_err(),
            "The log has no samples with rpm, load and AFR."
        );
        assert_eq!(
            analyse(&session, "noSuchTable", cruise())
                .await
                .unwrap_err(),
            "Table noSuchTable not found in the definition"
        );
        *session.tune_cache.lock().await = None;
        assert_eq!(
            analyse(&session, "veTable1Tbl", cruise())
                .await
                .unwrap_err(),
            "Could not read the axes of veTable1Tbl"
        );
    }

    fn columns() -> LogColumnMap {
        LogColumnMap {
            rpm: "rpm".into(),
            load: "map".into(),
            afr: "afr".into(),
            ve: None,
            clt: Some("noSuchColumn".into()),
            tps: None,
            tps_rate: None,
            fuel_cut: None,
            accel_enrich: None,
        }
    }

    /// Record `samples` (rpm, map, afr) as a `.ltlog` and return its path.
    async fn record(session: &Backend, samples: &[(f64, f64, f64)]) -> String {
        session.start_logging(Some(200.0)).await.unwrap();
        for (rpm, map, afr) in samples {
            let data: HashMap<String, f64> = [("rpm", *rpm), ("map", *map), ("afr", *afr)]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            feed_data_logger(session, &data).await;
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
        session.stop_logging().await.unwrap();
        session
            .get_logging_status()
            .await
            .unwrap()
            .stream_path
            .unwrap()
    }

    #[tokio::test]
    async fn a_saved_log_is_replayed_from_its_named_columns() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        let path = record(&session, &[(3000.0, 60.0, 15.4); 12]).await;

        let report = session
            .analyse_log_file(path, "veTable1Tbl".into(), columns(), config(), None, None)
            .await
            .unwrap();
        assert_eq!(report.verdicts.len(), 12, "every recorded sample is judged");
    }

    #[tokio::test]
    async fn an_empty_or_missing_log_file_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        let empty = record(&session, &[]).await;
        let replay = |path: String| {
            let session = session.clone();
            async move {
                session
                    .analyse_log_file(
                        path,
                        "veTable1Tbl".into(),
                        columns(),
                        ReplayConfig::default(),
                        None,
                        None,
                    )
                    .await
                    .unwrap_err()
                    .to_string()
            }
        };
        assert_eq!(
            replay(empty).await,
            "The log has no samples with rpm, load and AFR."
        );
        let missing = dir.path().join("missing.ltlog");
        let err = replay(missing.to_string_lossy().into_owned()).await;
        assert!(err.starts_with("Failed to read log"), "{err}");
    }
}
