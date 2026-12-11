//! Table z-values update command.

use crate::{Backend, BackendResult};

impl Backend {
    pub async fn update_table_data(
        &self,
        table_name: String,
        z_values: Vec<Vec<f64>>,
    ) -> BackendResult<()> {
        // Snapshot only what we need from the definition, then drop the lock
        // before doing any ECU I/O below — holding it across a blocking
        // conn.write_memory() call starves every other command that needs the
        // definition. This is the primary table-cell-edit command (the main
        // table editor calls it on every cell edit), so it's likely the single
        // most frequently invoked path that had this bug.
        let (constant, endianness, default_page_bytes) = {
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

            (constant, def.endianness, default_page_bytes)
        };

        // Flatten z_values
        let flat_values: Vec<f64> = z_values.into_iter().flatten().collect();

        if flat_values.len() != constant.shape.element_count() {
            return Err(format!(
                "Invalid data size: expected {}, got {}",
                constant.shape.element_count(),
                flat_values.len()
            )
            .into());
        }

        // Convert display values to raw bytes
        let element_size = constant.data_type.size_bytes();
        let mut raw_data = vec![0u8; constant.size_bytes()];

        for (i, val) in flat_values.iter().enumerate() {
            let raw_val = constant.display_to_raw(*val);
            let offset = i * element_size;
            constant
                .data_type
                .write_to_bytes(&mut raw_data, offset, raw_val, endianness);
        }

        let mut conn_guard = self.connection.lock().await;
        let mut cache_guard = self.tune_cache.lock().await;

        // Always write to TuneCache if available (enables offline editing)
        if let Some(cache) = cache_guard.as_mut() {
            crate::table_internals::mirror_write_into_tune(
                self,
                cache,
                &constant,
                &raw_data,
                endianness,
                default_page_bytes,
                &flat_values,
            )
            .await;
        }

        // Write to ECU if connected (optional - offline mode works without this)
        if let Some(conn) = conn_guard.as_mut() {
            let params = libretune_core::protocol::commands::WriteMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: constant.offset,
                data: raw_data.clone(),
            };

            // Read the table straight back. A legacy-protocol write is
            // fire-and-forget, so "the write returned Ok" only ever meant "the
            // bytes left the host" — which is how a corrupted ignition table
            // reached a running engine on 18 Aug 2026 with both writes reported
            // successful. Chunking stops that particular overrun; the read-back is
            // what turns the next silent divergence into a visible error.
            match conn.write_memory_verified(params) {
                Ok(()) => {}
                // The ECU is holding something other than what was sent. This is
                // not a connectivity problem and must not be swallowed: the tune
                // on screen no longer matches the tune the engine is running.
                Err(
                    e @ libretune_core::protocol::ProtocolError::WriteVerificationFailed { .. },
                ) => {
                    return Err(format!(
                        "ECU did not store table {table_name} as written — do not \
                         drive on this tune until it is re-sent and verified: {e}"
                    )
                    .into());
                }
                // The write went out but could not be read back. On a legacy ECU
                // this is the buffer-overrun signature itself (the read command
                // was eaten as table data), so it must fail as loudly as a
                // mismatch — this exact case was once a WARN line while a
                // corrupted ignition table sat in a running engine.
                Err(
                    e @ libretune_core::protocol::ProtocolError::WriteVerificationUnavailable {
                        ..
                    },
                ) => {
                    return Err(format!(
                        "Table {table_name} was sent but the ECU's copy could not \
                         be confirmed — re-send it before trusting or burning \
                         this tune: {e}"
                    )
                    .into());
                }
                // A write that never went out (the port is gone, the link
                // timed out). Offline editing never gets here: with no
                // connection the edit only goes to the cache, above. Once
                // connected, the table on screen would show values the ECU
                // does not hold, and a burn would not burn them.
                Err(e) => {
                    return Err(format!("Failed to write table {table_name} to ECU: {e}").into());
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::table_internals::get_table_data_internal;
    use crate::table_internals::table_tests::{connect_with_ecu_page, table_image, table_session};
    use crate::test_fixtures::{ecu_page, INI_SYMBOLS};

    #[tokio::test]
    async fn a_table_edit_reaches_the_cache_the_tune_and_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let z = vec![
            vec![60.0, 60.5, 61.0, 61.5],
            vec![62.0, 62.5, 63.0, 63.5],
            vec![64.0, 64.5, 65.0, 65.5],
        ];

        session
            .update_table_data("veTbl".into(), z.clone())
            .await
            .unwrap();

        let table = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(table.z_values, z);
        let tune = session.current_tune.lock().await;
        // VE scale 0.5: 60.0 is raw 120, the table's first cell at offset 8.
        assert_eq!(tune.as_ref().unwrap().pages[&0][8], 120);
        assert_eq!(tune.as_ref().unwrap().pages[&0][19], 131);
        drop(tune);
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn a_table_edit_of_the_wrong_size_or_table_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let err = session
            .update_table_data("veTbl".into(), vec![vec![1.0, 2.0]])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("expected 12, got 2"), "{err}");
        let err = session
            .update_table_data("noSuchTable".into(), vec![vec![1.0]])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("noSuchTable"), "{err}");

        let table = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(table.z_values[0], vec![50.0, 50.5, 51.0, 51.5]);
        assert!(!*session.tune_modified.lock().await);
    }

    fn edited_z() -> Vec<Vec<f64>> {
        vec![
            vec![60.0, 60.5, 61.0, 61.5],
            vec![62.0, 62.5, 63.0, 63.5],
            vec![64.0, 64.5, 65.0, 65.5],
        ]
    }

    /// [`table_image`] with [`edited_z`] in it: VE scale 0.5, so 60.0 is raw
    /// 120 at offset 8.
    fn edited_image() -> Vec<u8> {
        let mut image = table_image();
        for (i, cell) in image[8..20].iter_mut().enumerate() {
            *cell = 120 + i as u8;
        }
        image
    }

    #[tokio::test]
    async fn a_connected_table_edit_is_written_and_verified_on_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;

        session
            .update_table_data("veTbl".into(), edited_z())
            .await
            .unwrap();

        assert_eq!(ecu_page(&session, 0).await, edited_image());
        let cache = session.tune_cache.lock().await;
        assert_eq!(cache.as_ref().unwrap().get_page(0).unwrap(), edited_image());
    }

    /// While connected, a write that never reaches the ECU is a failure: the
    /// table on screen would otherwise show values the engine is not
    /// running, and a later burn would not burn them. Offline editing never
    /// gets here; with no connection the edit only goes to the cache.
    #[tokio::test]
    async fn a_connected_table_edit_that_cannot_reach_the_ecu_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;
        ecu.set_link_dropped(true);

        let err = session
            .update_table_data("veTbl".into(), edited_z())
            .await
            .expect_err("the ECU never got the table");

        assert!(err.to_string().contains("veTbl"), "{err}");
        // The cache keeps the edit, so re-sending it is one more edit away.
        let cache = session.tune_cache.lock().await;
        assert_eq!(cache.as_ref().unwrap().get_page(0).unwrap(), edited_image());
        drop(cache);
        ecu.set_link_dropped(false);
        assert_eq!(ecu_page(&session, 0).await, table_image());
    }
}
