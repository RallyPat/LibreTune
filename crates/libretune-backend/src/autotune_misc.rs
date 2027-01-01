//! Misc AutoTune commands (stop, recommendations, heatmap, send/burn, lock/unlock).

use crate::state::AutoTuneLoadSource;
use crate::{Backend, BackendResult};
use serde::Serialize;

/// Refuses to apply/burn recommendations computed against a different ECU
/// definition than the one currently loaded (e.g. reconnected to a
/// different ECU/INI without stopping AutoTune first). Without this check a
/// same-named table in the new definition would silently receive
/// corrections computed against the old one's layout/units.
///
/// `session_signature` is `None` if no AutoTune session was ever started
/// (already handled elsewhere by "no recommendations to send") or, in
/// practice, always `Some` once a session exists — `None` is treated as
/// "nothing to check against" rather than a failure.
fn check_definition_matches(
    session_signature: &Option<String>,
    current_signature: &str,
    action: &str,
) -> Result<(), String> {
    if let Some(started_against) = session_signature {
        if started_against != current_signature {
            return Err(format!(
                "AutoTune session was started against a different ECU definition ('{}' vs. current '{}') — stop and restart AutoTune before {}",
                started_against, current_signature, action
            ));
        }
    }
    Ok(())
}

/// Stops AutoTune data collection.
///
/// Clears the AutoTune config and stops processing realtime data.
/// Recommendations remain available until explicitly cleared.
///
/// Returns: Nothing on success
/// Whether an AutoTune session is live, and against which tables.
///
/// The session runs in the backend and survives the AutoTune view unmounting
/// (e.g. switching to the dashboard and back). The view calls this on mount to
/// re-attach instead of assuming no session exists.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutotuneStatus {
    pub running: bool,
    pub table_name: Option<String>,
    pub secondary_table_name: Option<String>,
    /// Samples that passed the filters this session. When this stays at 0
    /// while the stream runs, the session looks dead — pair it with
    /// `rejections` to say why (issue #132).
    pub accepted_samples: u64,
    /// Filter rejections this session, most frequent reason first.
    pub rejections: Vec<AutotuneRejectionCount>,
    /// The load source the running session actually uses, after backend-side
    /// auto-detection (Speeduino's `algorithm` constant decides when the
    /// channel name cannot). Lets the UI sync its dropdown to a session it
    /// did not configure — mid-session restarts and re-attach — instead of
    /// silently disagreeing with it. `None` when no session is running.
    pub resolved_load_source: Option<AutoTuneLoadSource>,
}

/// One row of the rejection tally exposed by [`AutotuneStatus`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutotuneRejectionCount {
    pub reason: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutoTuneHeatEntry {
    pub cell_x: usize,
    pub cell_y: usize,
    pub hit_weighting: f64,
    pub change_magnitude: f64,
    pub beginning_value: f64,
    pub recommended_value: f64,
    pub hit_count: u32,
}

impl Backend {
    /// Send AutoTune's recommendations; one entry in the change history.
    pub async fn send_autotune_recommendations(&self, table_name: String) -> BackendResult<()> {
        use libretune_core::tune::history::Source;
        self.record_history(Source::You).await;
        let sent = self.send_autotune_recommendations_inner(table_name).await;
        self.record_history(Source::AutoTune).await;
        sent
    }

    /// Send and burn AutoTune's recommendations; an entry and a burn marker
    /// in the change history.
    pub async fn burn_autotune_recommendations(&self, table_name: String) -> BackendResult<()> {
        use libretune_core::tune::history::{Mark, Source};
        self.record_history(Source::You).await;
        let burned = self.burn_autotune_recommendations_inner(table_name).await;
        self.record_history(Source::AutoTune).await;
        if burned.is_ok() {
            self.mark_history(Mark::Burned).await;
        }
        burned
    }

    pub async fn get_autotune_status(&self) -> BackendResult<AutotuneStatus> {
        let config_guard = self.autotune_config.lock().await;
        // Sample tallies come from the live state, not the config, so the
        // indicator keeps updating while the session runs.
        let state_guard = self.autotune_state.lock().await;
        let rejections = state_guard
            .rejection_counts()
            .into_iter()
            .map(|(reason, count)| AutotuneRejectionCount { reason, count })
            .collect();
        let accepted_samples = state_guard.total_samples();
        Ok(match config_guard.as_ref() {
            Some(config) => AutotuneStatus {
                running: true,
                table_name: Some(config.table_name.clone()),
                secondary_table_name: config.secondary_table_name.clone(),
                accepted_samples,
                rejections,
                resolved_load_source: Some(config.load_source),
            },
            None => AutotuneStatus {
                running: false,
                table_name: None,
                secondary_table_name: None,
                accepted_samples,
                rejections,
                resolved_load_source: None,
            },
        })
    }

    /// Stops AutoTune on both tables. Recommendations are kept until a new
    /// session starts.
    pub async fn stop_autotune(&self) -> BackendResult<()> {
        // Canonical AutoTune lock order: autotune_config -> autotune_state ->
        // autotune_secondary_state (see Backend in state.rs). Taking the config
        // last here deadlocked against get_autotune_status, which takes it first.
        let mut config_guard = self.autotune_config.lock().await;

        let mut guard = self.autotune_state.lock().await;
        tracing::info!(
            accepted_samples = guard.total_samples(),
            cells_with_recommendations = guard.recommendations.len(),
            "stop_autotune: stopping (recommendations retained until cleared)"
        );
        guard.stop();

        let mut secondary_guard = self.autotune_secondary_state.lock().await;
        secondary_guard.stop();

        // Clear the config
        *config_guard = None;
        Ok(())
    }

    /// Retrieves current AutoTune recommendations.
    ///
    /// Returns all accumulated VE correction recommendations with their
    /// confidence weights (hit counts).
    ///
    /// Returns: Vector of recommendations per cell
    pub async fn get_autotune_recommendations(
        &self,
        table_name: Option<String>,
    ) -> BackendResult<Vec<libretune_core::autotune::AutoTuneRecommendation>> {
        let secondary_name = self
            .autotune_config
            .lock()
            .await
            .as_ref()
            .and_then(|config| config.secondary_table_name.clone());

        let use_secondary = matches!(
            (table_name.as_deref(), secondary_name.as_deref()),
            (Some(table), Some(secondary)) if table == secondary
        );

        if use_secondary {
            let guard = self.autotune_secondary_state.lock().await;
            Ok(guard.get_recommendations())
        } else {
            let guard = self.autotune_state.lock().await;
            Ok(guard.get_recommendations())
        }
    }

    /// Retrieves AutoTune heatmap data for visualization.
    ///
    /// Returns per-cell data for rendering coverage and change heatmaps.
    ///
    /// Returns: Vector of heatmap entries with weighting and change magnitude
    pub async fn get_autotune_heatmap(
        &self,
        table_name: Option<String>,
    ) -> BackendResult<Vec<AutoTuneHeatEntry>> {
        let secondary_name = self
            .autotune_config
            .lock()
            .await
            .as_ref()
            .and_then(|config| config.secondary_table_name.clone());

        // By the table each state holds, which outlives a stop (the
        // config doesn't): after a stop the second table's review read the
        // first's proposals.
        let held = match table_name.as_deref() {
            Some(t) => self.autotune_state_of(t).await,
            None => None,
        };
        let recs = if let Some(state) = held {
            state.lock().await.get_recommendations()
        } else if matches!(
            (table_name.as_deref(), secondary_name.as_deref()),
            (Some(table), Some(secondary)) if table == secondary
        ) {
            let guard = self.autotune_secondary_state.lock().await;
            guard.get_recommendations()
        } else {
            let guard = self.autotune_state.lock().await;
            guard.get_recommendations()
        };

        let mut entries: Vec<AutoTuneHeatEntry> = Vec::new();
        for r in recs.iter() {
            let change = (r.recommended_value - r.beginning_value).abs();
            entries.push(AutoTuneHeatEntry {
                cell_x: r.cell_x,
                cell_y: r.cell_y,
                hit_weighting: r.hit_weighting,
                change_magnitude: change,
                beginning_value: r.beginning_value,
                recommended_value: r.recommended_value,
                hit_count: r.hit_count,
            });
        }

        Ok(entries)
    }

    /// The recommendations AutoTune collected for `table_name`, from whichever
    /// of the two tables it is.
    ///
    /// Recommendations are indexed by cell for the table they were accumulated
    /// on; applying them to any other table would corrupt it. Stop clears the
    /// config but not the recommendations, so this routes by the table name each
    /// state keeps, and refuses a table AutoTune was not run on.
    pub(crate) async fn recommendations_for_table(
        &self,
        table_name: &str,
    ) -> BackendResult<Vec<libretune_core::autotune::AutoTuneRecommendation>> {
        let primary = self.autotune_state.lock().await;
        if primary.table_name.as_deref() == Some(table_name) {
            return Ok(primary.get_recommendations());
        }
        drop(primary);
        let secondary = self.autotune_secondary_state.lock().await;
        if secondary.table_name.as_deref() == Some(table_name) {
            return Ok(secondary.get_recommendations());
        }
        Err(format!("Table {table_name} is not part of the AutoTune session").into())
    }

    /// Applies AutoTune recommendations to the VE table.
    ///
    /// Writes the recommended VE corrections to the target table,
    /// updating both tune cache and ECU memory.
    ///
    /// # Arguments
    /// * `table_name` - Target VE table name
    ///
    /// Returns: Nothing on success
    async fn send_autotune_recommendations_inner(&self, table_name: String) -> BackendResult<()> {
        let session_signature = {
            let config_guard = self.autotune_config.lock().await;
            config_guard
                .as_ref()
                .map(|c| c.definition_signature.clone())
        };

        let recs = self.recommendations_for_table(&table_name).await?;
        if recs.is_empty() {
            tracing::info!(table = %table_name, "send_autotune_recommendations: nothing to send (no recommendations accumulated)");
            return Err("No recommendations to send".to_string().into());
        }
        tracing::info!(
            table = %table_name,
            recommendations = recs.len(),
            "send_autotune_recommendations: applying to ECU RAM"
        );

        // Snapshot what we need from the definition, then drop the lock before
        // doing any ECU I/O below — holding it across the read/write round-trip
        // starves every other command that needs the definition (e.g. load_tune,
        // table views) for the duration of both serial transactions.
        let mut conn_guard = self.connection.lock().await;
        let (constant, endianness, x_size, y_size, current_signature, default_page_bytes) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            let constant = def
                .constants
                .get(&table.map)
                .ok_or_else(|| {
                    format!("Constant {} not found for table {}", table.map, table_name)
                })?
                .clone();
            let default_page_bytes = def
                .page_sizes
                .get(constant.page as usize)
                .copied()
                .unwrap_or(256) as usize;
            (
                constant,
                def.endianness,
                table.x_size,
                table.y_size,
                def.signature.clone(),
                default_page_bytes,
            )
        };
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        check_definition_matches(
            &session_signature,
            &current_signature,
            "applying recommendations",
        )?;

        let element_count = constant.shape.element_count();
        let element_size = constant.data_type.size_bytes();
        let length = constant.size_bytes() as u16;

        if length == 0 {
            return Err("Table has zero length".to_string().into());
        }

        // The corrections go on top of the table the ECU has. With an edit it
        // missed not in there, they would undo that edit for good.
        let resent = self.ecu_unsent.lock().await.resend(conn);
        if let Err(e) = resent {
            drop(conn_guard);
            let what = self.unsent_label().await;
            return Err(format!(
                "The change to {what} hasn't reached the ECU, so AutoTune's values weren't \
                 sent: {e}"
            )
            .into());
        }

        let params = libretune_core::protocol::commands::ReadMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            length,
        };

        let raw_data = conn.read_memory(params).map_err(|e| e.to_string())?;

        // Decode the table the ECU actually returned. A cell that will not decode
        // used to become 0.0, and since the whole array is written back below, that
        // put a zero-fuel cell into a live VE table - the engine leans out wherever
        // the tune passes through it. A short read is the realistic way to get
        // here, and it silently affects every cell after the truncation point.
        //
        // There is no safe value to substitute, so refuse the apply instead.
        let mut values: Vec<f64> = Vec::with_capacity(element_count);
        for i in 0..element_count {
            let offset = i * element_size;
            let raw_val = constant
                .data_type
                .read_from_bytes(&raw_data, offset, endianness)
                .ok_or_else(|| {
                    format!(
                        "Refusing to apply: cell {i} of {element_count} could not be read back from \
                         the ECU ({} bytes returned for a {length}-byte table). Applying would write \
                         a zero into a live fuel table. Re-sync the ECU and try again.",
                        raw_data.len()
                    )
                })?;
            values.push(constant.raw_to_display(raw_val));
        }

        // Apply recommendations
        for r in recs.iter() {
            if r.cell_x >= x_size || r.cell_y >= y_size {
                eprintln!(
                    "[WARN] send_autotune_recommendations: recommendation out of bounds: {}x{}",
                    r.cell_x, r.cell_y
                );
                continue;
            }
            let idx = r.cell_y * x_size + r.cell_x;
            values[idx] = r.recommended_value;
        }

        // Convert back to raw bytes
        let mut raw_out = vec![0u8; constant.size_bytes()];
        for (i, val) in values.iter().enumerate() {
            let raw_val = constant.display_to_raw(*val);
            let offset = i * element_size;
            constant
                .data_type
                .write_to_bytes(&mut raw_out, offset, raw_val, endianness);
        }

        // The ECU runs these values from here on, so the app has to be showing them.
        // This used to stop at the write: the engine took the new VE table while
        // every table view, the AFR-target resolver and the next AutoTune session
        // all kept serving the pre-apply numbers out of the cache until something
        // unrelated triggered a re-sync. A tuner comparing screen against engine
        // had no way to tell which was current - and the doc comment on this
        // function has always claimed it updated both.
        let mut cache_guard = self.tune_cache.lock().await;
        if let Some(cache) = cache_guard.as_mut() {
            crate::table_internals::mirror_write_into_tune(
                self,
                cache,
                &constant,
                &raw_out,
                endianness,
                default_page_bytes,
                &values,
            )
            .await;
        }

        // Write back to ECU. An answer that got lost doesn't say whether it has them:
        // they stay in the tune and go out again, like any other edit.
        let write_params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            data: raw_out,
        };
        let mut unsent = self.ecu_unsent.lock().await;
        crate::ecu_write::send_edit(conn, &mut unsent, write_params, false)
            .map_err(|e| crate::ecu_write::not_sent(&format!("Table {table_name}"), &e))?;

        tracing::info!(
            table = %table_name,
            cells_written = recs.len(),
            "send_autotune_recommendations: written to ECU RAM and mirrored into the tune (burn separately to persist)"
        );
        Ok(())
    }

    /// Burns the AutoTune recommendations to ECU flash memory.
    ///
    /// Permanently saves the current table values (including any AutoTune
    /// changes) to non-volatile ECU memory.
    ///
    /// # Arguments
    /// * `table_name` - Target table to burn
    ///
    /// Returns: Nothing on success
    async fn burn_autotune_recommendations_inner(&self, table_name: String) -> BackendResult<()> {
        let session_signature = self
            .autotune_config
            .lock()
            .await
            .as_ref()
            .map(|c| c.definition_signature.clone());

        // Snapshot the target page (and current signature) and drop the
        // definition lock before the blocking burn call below — a flash burn
        // (erase + program cycle) is typically slower than a plain read/write,
        // so holding the lock across it starves other commands for longer than
        // usual.
        let mut conn_guard = self.connection.lock().await;
        let (page, current_signature) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            let constant = def.constants.get(&table.map).ok_or_else(|| {
                format!("Constant {} not found for table {}", table.map, table_name)
            })?;
            (constant.page, def.signature.clone())
        };
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        // Refuse to burn against a different ECU definition than the AutoTune
        // session started against — see send_autotune_recommendations for why.
        check_definition_matches(&session_signature, &current_signature, "burning")?;

        let params = libretune_core::protocol::commands::BurnParams { can_id: 0, page };

        self.ecu_unsent
            .lock()
            .await
            .resend(conn)
            .map_err(|e| format!("A change hasn't reached the ECU, so nothing was burned: {e}"))?;

        tracing::info!(table = %table_name, page, "burn_autotune_recommendations: burning page to ECU flash");
        conn.burn(params).map_err(|e| e.to_string())?;

        tracing::info!(table = %table_name, page, "burn_autotune_recommendations: burn complete");
        Ok(())
    }

    /// Locks specific cells from AutoTune updates.
    ///
    /// Prevents AutoTune from modifying the specified cells during
    /// data collection and recommendation generation.
    ///
    /// # Arguments
    /// * `cells` - Vector of (x, y) cell coordinates to lock
    ///
    /// Returns: Nothing on success
    pub async fn lock_autotune_cells(
        &self,
        cells: Vec<(usize, usize)>,
        table_name: Option<String>,
    ) -> BackendResult<()> {
        let secondary_name = self
            .autotune_config
            .lock()
            .await
            .as_ref()
            .and_then(|config| config.secondary_table_name.clone());

        let use_secondary = matches!(
            (table_name.as_deref(), secondary_name.as_deref()),
            (Some(table), Some(secondary)) if table == secondary
        );

        if use_secondary {
            let mut guard = self.autotune_secondary_state.lock().await;
            guard.lock_cells(cells);
        } else {
            let mut guard = self.autotune_state.lock().await;
            guard.lock_cells(cells);
        }
        Ok(())
    }

    /// Unlocks previously locked AutoTune cells.
    ///
    /// # Arguments
    /// * `cells` - Vector of (x, y) cell coordinates to unlock
    ///
    /// Returns: Nothing on success
    pub async fn unlock_autotune_cells(
        &self,
        cells: Vec<(usize, usize)>,
        table_name: Option<String>,
    ) -> BackendResult<()> {
        let secondary_name = self
            .autotune_config
            .lock()
            .await
            .as_ref()
            .and_then(|config| config.secondary_table_name.clone());

        let use_secondary = matches!(
            (table_name.as_deref(), secondary_name.as_deref()),
            (Some(table), Some(secondary)) if table == secondary
        );

        if use_secondary {
            let mut guard = self.autotune_secondary_state.lock().await;
            guard.unlock_cells(cells);
        } else {
            let mut guard = self.autotune_state.lock().await;
            guard.unlock_cells(cells);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn matching_signature_passes() {
        assert!(check_definition_matches(
            &Some("speeduino 202501".to_string()),
            "speeduino 202501",
            "applying recommendations"
        )
        .is_ok());
    }

    #[test]
    fn mismatched_signature_fails_with_both_signatures_named() {
        let err = check_definition_matches(
            &Some("speeduino 202501".to_string()),
            "speeduino 202402",
            "applying recommendations",
        )
        .unwrap_err();
        assert!(err.contains("speeduino 202501"));
        assert!(err.contains("speeduino 202402"));
    }

    #[test]
    fn no_recorded_session_signature_passes() {
        // No session signature recorded (e.g. legacy/edge-case config) —
        // nothing to compare against, so don't block the action.
        assert!(check_definition_matches(&None, "speeduino 202501", "burning").is_ok());
    }

    /// Regression test for the AB-BA deadlock between `get_autotune_status`
    /// (config -> state) and `stop_autotune`, which used to take
    /// state -> secondary_state -> config.
    ///
    /// Running both sequences concurrently in a loop would only deadlock
    /// probabilistically — and a deadlock hangs a test rather than failing
    /// it. This asserts the ordering directly instead: with `autotune_state`
    /// held, a correctly ordered `stop_autotune` must already be holding
    /// `autotune_config` (the first lock in the canonical order). The buggy
    /// order blocks on `autotune_state` before touching the config, leaving
    /// it lockable.
    #[tokio::test]
    async fn stop_autotune_locks_config_before_state() {
        let state = std::sync::Arc::new(Backend::for_test());

        // Block the second lock in the canonical order.
        let held_state = state.autotune_state.lock().await;

        let s = state.clone();
        let stopper = tokio::spawn(async move { s.stop_autotune().await });

        // Let the spawned task run until it blocks.
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(
            state.autotune_config.try_lock().is_err(),
            "stop_autotune must take autotune_config before autotune_state \
             (canonical order: config -> state -> secondary_state)"
        );

        drop(held_state);
        tokio::time::timeout(Duration::from_secs(2), stopper)
            .await
            .expect("stop_autotune did not finish once autotune_state was released")
            .expect("stop task panicked")
            .expect("stop_autotune failed");

        assert!(
            state.autotune_config.lock().await.is_none(),
            "stop_autotune must clear the config"
        );
    }

    /// The commands against a real session: a simulated ECU holding VE 50 in
    /// `veTable1Tbl` and 60 in `veTable2Tbl`.
    mod session {
        use crate::test_fixtures::{
            autotune_session, ecu_page, recommendation, seed_recommendation, start_autotune_on,
            INI_SYMBOLS,
        };

        /// Byte offset of cell (`x`, `y`) in `veTable1Tbl` (4 wide, at 0).
        fn primary_cell(x: usize, y: usize) -> usize {
            y * 4 + x
        }

        #[tokio::test]
        async fn status_follows_the_session_and_stopping_keeps_its_work() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;

            let idle = session.get_autotune_status().await.unwrap();
            assert!(!idle.running);
            assert_eq!(idle.table_name, None);
            assert_eq!(idle.resolved_load_source, None);

            start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;
            let running = session.get_autotune_status().await.unwrap();
            assert!(running.running);
            assert_eq!(running.table_name.as_deref(), Some("veTable1Tbl"));
            assert_eq!(running.secondary_table_name.as_deref(), Some("veTable2Tbl"));
            assert!(running.resolved_load_source.is_some());
            assert_eq!(running.accepted_samples, 0);

            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
            session.stop_autotune().await.unwrap();
            let stopped = session.get_autotune_status().await.unwrap();
            assert!(!stopped.running);
            assert!(!session.autotune_state.lock().await.is_running);
            assert!(!session.autotune_secondary_state.lock().await.is_running);
            assert_eq!(
                session
                    .get_autotune_recommendations(None)
                    .await
                    .unwrap()
                    .len(),
                1,
                "stopping keeps the recommendations"
            );
        }

        #[tokio::test]
        async fn recommendations_and_heatmap_come_from_the_table_asked_for() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;
            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
            seed_recommendation(&session, true, recommendation(0, 0, 60.0, 57.0)).await;

            let cell = |recs: Vec<libretune_core::autotune::AutoTuneRecommendation>| {
                assert_eq!(recs.len(), 1);
                (recs[0].cell_x, recs[0].cell_y)
            };
            let recs = |name: Option<&str>| {
                let session = session.clone();
                let name = name.map(str::to_string);
                async move { session.get_autotune_recommendations(name).await.unwrap() }
            };
            assert_eq!(cell(recs(None).await), (1, 2));
            assert_eq!(cell(recs(Some("veTable1Tbl")).await), (1, 2));
            assert_eq!(cell(recs(Some("veTable2Tbl")).await), (0, 0));

            let heat = session
                .get_autotune_heatmap(Some("veTable2Tbl".into()))
                .await
                .unwrap();
            assert_eq!(heat.len(), 1);
            assert_eq!((heat[0].cell_x, heat[0].cell_y), (0, 0));
            assert_eq!(heat[0].change_magnitude, 3.0, "a cut is a change too");
            assert_eq!(heat[0].beginning_value, 60.0);
            assert_eq!(heat[0].recommended_value, 57.0);
            assert_eq!(heat[0].hit_count, 3);
            assert_eq!(heat[0].hit_weighting, 2.5);
            let primary = session.get_autotune_heatmap(None).await.unwrap();
            assert_eq!(primary[0].change_magnitude, 5.0);
        }

        #[tokio::test]
        async fn sending_writes_each_table_to_the_ecu_and_the_cache() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;
            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
            seed_recommendation(&session, true, recommendation(0, 0, 60.0, 57.0)).await;

            session
                .send_autotune_recommendations("veTable1Tbl".into())
                .await
                .unwrap();
            let page = ecu_page(&session, 0).await;
            assert_eq!(page[primary_cell(1, 2)], 55);
            assert_eq!(page[primary_cell(2, 1)], 50, "other cells are untouched");
            assert_eq!(page[50], 60, "the second table waits for its own send");

            session
                .send_autotune_recommendations("veTable2Tbl".into())
                .await
                .unwrap();
            let page = ecu_page(&session, 0).await;
            assert_eq!(page[50], 57);
            assert_eq!(page[primary_cell(1, 2)], 55);

            let cache = session.tune_cache.lock().await;
            let cache = cache.as_ref().unwrap();
            assert_eq!(
                cache.read_bytes(0, primary_cell(1, 2) as u16, 1).unwrap(),
                [55]
            );
            assert_eq!(cache.read_bytes(0, 50, 1).unwrap(), [57]);
        }

        #[tokio::test]
        async fn sending_keeps_an_edit_the_ecu_missed_and_its_own_values() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", None).await;
            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
            let table = crate::table_internals::get_table_data_internal(&session, "veTable1Tbl")
                .await
                .unwrap();
            let edited = |value: f64| {
                let mut z = table.z_values.clone();
                z[0][0] = value;
                session.update_table_data("veTable1Tbl".into(), z)
            };
            let send = || session.send_autotune_recommendations("veTable1Tbl".into());
            simulator.set_link_dropped(true);
            edited(70.0).await.unwrap_err();

            let err = send().await.unwrap_err().to_string();
            assert!(err.contains("weren't sent"), "{err}");
            simulator.set_link_dropped(false);
            send().await.unwrap();

            let page = ecu_page(&session, 0).await;
            assert_eq!(
                (page[primary_cell(0, 0)], page[primary_cell(1, 2)]),
                (70, 55)
            );
        }

        #[tokio::test]
        async fn sending_refuses_what_it_cannot_apply_safely() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", None).await;
            let send = |name: &str| {
                let session = session.clone();
                let name = name.to_string();
                async move {
                    session
                        .send_autotune_recommendations(name)
                        .await
                        .unwrap_err()
                        .to_string()
                }
            };

            assert_eq!(send("veTable1Tbl").await, "No recommendations to send");
            assert_eq!(
                send("afrTable1Tbl").await,
                "Table afrTable1Tbl is not part of the AutoTune session"
            );

            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
            session
                .autotune_config
                .lock()
                .await
                .as_mut()
                .unwrap()
                .definition_signature = "another ecu".into();
            let err = send("veTable1Tbl").await;
            assert!(err.contains("different ECU definition"), "{err}");
            assert_eq!(ecu_page(&session, 0).await[primary_cell(1, 2)], 50);

            session.disconnect_ecu().await.unwrap();
            assert_eq!(send("veTable1Tbl").await, "Not connected to ECU");
        }

        #[tokio::test]
        async fn burning_checks_the_table_the_link_and_the_definition() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", None).await;
            let burn = |name: &str| {
                let session = session.clone();
                let name = name.to_string();
                async move { session.burn_autotune_recommendations(name).await }
            };

            burn("veTable1Tbl").await.unwrap();
            assert_eq!(
                burn("noSuchTable").await.unwrap_err().to_string(),
                "Table noSuchTable not found"
            );

            session
                .autotune_config
                .lock()
                .await
                .as_mut()
                .unwrap()
                .definition_signature = "another ecu".into();
            let err = burn("veTable1Tbl").await.unwrap_err().to_string();
            assert!(err.contains("before burning"), "{err}");

            session.disconnect_ecu().await.unwrap();
            assert_eq!(
                burn("veTable1Tbl").await.unwrap_err().to_string(),
                "Not connected to ECU"
            );
        }

        #[tokio::test]
        async fn cell_locks_go_to_the_table_named() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, "veTable1Tbl", Some("veTable2Tbl")).await;

            session
                .lock_autotune_cells(vec![(1, 1), (2, 2)], Some("veTable2Tbl".into()))
                .await
                .unwrap();
            session
                .lock_autotune_cells(vec![(0, 0)], None)
                .await
                .unwrap();
            assert!(session
                .autotune_secondary_state
                .lock()
                .await
                .is_cell_locked(1, 1));
            assert!(!session.autotune_state.lock().await.is_cell_locked(1, 1));
            assert!(session.autotune_state.lock().await.is_cell_locked(0, 0));

            session
                .unlock_autotune_cells(vec![(1, 1)], Some("veTable2Tbl".into()))
                .await
                .unwrap();
            session
                .unlock_autotune_cells(vec![(0, 0)], Some("veTable1Tbl".into()))
                .await
                .unwrap();
            let secondary = session.autotune_secondary_state.lock().await;
            assert!(!secondary.is_cell_locked(1, 1));
            assert!(secondary.is_cell_locked(2, 2));
            assert!(!session.autotune_state.lock().await.is_cell_locked(0, 0));
        }
    }
}
