//! Table z-values update command.

use crate::{Backend, BackendResult};

impl Backend {
    /// Write a table's X bins (`y` false) or Y bins: the axis constant the
    /// INI names for the table. Same count as now; the values are the
    /// axis's display units.
    pub async fn update_table_axis(
        &self,
        table_name: String,
        y: bool,
        bins: Vec<f64>,
    ) -> BackendResult<()> {
        let name = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            if y {
                table
                    .y_bins
                    .clone()
                    .ok_or_else(|| format!("Table {} has no Y axis", table_name))?
            } else {
                table.x_bins.clone()
            }
        };
        let now = crate::table_internals::get_table_data_internal(self, &table_name).await?;
        let count = if y {
            now.y_bins.len()
        } else {
            now.x_bins.len()
        };
        if bins.len() != count {
            return Err(format!("Invalid axis size: expected {count}, got {}", bins.len()).into());
        }
        Ok(crate::table_internals::update_constant_array_internal(self, &name, bins).await?)
    }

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

        // What the ECU holds, as far as the cache knows: the table before
        // this edit. Only what differs from it is sent.
        let before = cache_guard
            .as_ref()
            .and_then(|cache| {
                cache.read_bytes(constant.page, constant.offset, raw_data.len() as u16)
            })
            .map(<[u8]>::to_vec);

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
            // Only the bytes that changed: a whole table (2 KB for a 32×32
            // VE) and its read-back on every cell edit held the connection
            // long enough to starve live data while a key was held. The
            // whole table goes again after a failed write, since the ECU
            // may then hold something else than the cache.
            let mut unsent = self.ecu_unsent.lock().await;
            let unconfirmed = unsent.touches(constant.page, constant.offset, raw_data.len());
            let span = match before.as_deref().filter(|_| !unconfirmed) {
                Some(before) => match changed_span(before, &raw_data, element_size) {
                    Some(span) => span,
                    None => return Ok(()),
                },
                None => 0..raw_data.len(),
            };
            let params = libretune_core::protocol::commands::WriteMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: constant.offset + span.start as u16,
                data: raw_data[span].to_vec(),
            };

            // Read the table straight back. A legacy-protocol write is
            // fire-and-forget, so "the write returned Ok" only ever meant "the
            // bytes left the host" — which is how a corrupted ignition table
            // reached a running engine on 18 Aug 2026 with both writes reported
            // successful. Chunking stops that particular overrun; the read-back is
            // what turns the next silent divergence into a visible error.
            let result =
                crate::ecu_write::send_edit(conn, cache_guard.as_ref(), &mut unsent, params, true);
            if result.is_err() {
                unsent.add(constant.page, constant.offset, raw_data.len());
            }
            match result {
                Ok(()) => {}
                // The ECU is holding something other than what was sent. This is
                // not a connectivity problem and must not be swallowed: the tune
                // on screen no longer matches the tune the engine is running.
                Err(
                    e @ libretune_core::protocol::ProtocolError::WriteVerificationFailed { .. },
                ) => {
                    return Err(format!(
                        "ECU did not store table {table_name} as written — do not \
                         drive on this tune until it is re-sent and verified: {e}. {}",
                        crate::ecu_write::KEPT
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
                         be confirmed — don't trust this tune until it is: {e}. {}",
                        crate::ecu_write::KEPT
                    )
                    .into());
                }
                // A write that never went out (the port is gone, the link
                // timed out). Offline editing never gets here: with no
                // connection the edit only goes to the cache, above. Once
                // connected, the table on screen would show values the ECU
                // does not hold, and a burn would not burn them.
                Err(e) => {
                    return Err(
                        crate::ecu_write::not_sent(&format!("Table {table_name}"), &e).into(),
                    );
                }
            }
        }

        Ok(())
    }
}

/// The bytes of `new` that differ from `old`, widened to whole elements
/// of `element` bytes: from the first changed element to the last. `None`
/// when nothing changed.
fn changed_span(old: &[u8], new: &[u8], element: usize) -> Option<std::ops::Range<usize>> {
    if old.len() != new.len() {
        return Some(0..new.len());
    }
    let first = old.iter().zip(new).position(|(a, b)| a != b)?;
    let last = old.iter().zip(new).rposition(|(a, b)| a != b)?;
    let element = element.max(1);
    let start = first / element * element;
    let end = ((last / element + 1) * element).min(new.len());
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use crate::table_internals::get_table_data_internal;
    use crate::table_internals::table_tests::{connect_with_ecu_page, table_image, table_session};
    use crate::test_fixtures::{ecu_page, INI_SYMBOLS};

    use super::changed_span;

    #[test]
    fn only_the_changed_elements_are_sent() {
        let old = [0u8, 1, 2, 3, 4, 5, 6, 7];
        assert_eq!(changed_span(&old, &old, 2), None);
        let mut new = old;
        new[3] = 9;
        assert_eq!(changed_span(&old, &new, 2), Some(2..4), "the whole u16");
        new[6] = 9;
        assert_eq!(changed_span(&old, &new, 2), Some(2..8), "first to last");
        assert_eq!(changed_span(&old, &new, 1), Some(3..7));
        assert_eq!(changed_span(&old, &new[..4], 1), Some(0..4), "sizes differ");
    }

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

    #[tokio::test]
    async fn an_axis_edit_writes_the_bins_the_table_reads() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let before = get_table_data_internal(&session, "veTbl").await.unwrap();
        let mut x = before.x_bins.clone();
        x[1] += 100.0;

        session
            .update_table_axis("veTbl".into(), false, x.clone())
            .await
            .unwrap();

        let after = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(after.x_bins, x);
        assert_eq!(after.y_bins, before.y_bins);
        assert_eq!(after.z_values, before.z_values);
        let err = session
            .update_table_axis("veTbl".into(), true, vec![1.0])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("expected"), "{err}");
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

    /// One cell edited: only that cell goes to the ECU. A byte the ECU holds
    /// differently from the cache elsewhere in the table is left alone,
    /// which a whole-table write would have overwritten.
    #[tokio::test]
    async fn a_connected_cell_edit_sends_only_that_cell() {
        let _symbols = INI_SYMBOLS.lock().await;
        let mut ecu_image = table_image();
        ecu_image[19] = 7;
        let (session, _ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &ecu_image).await;
        let mut z = get_table_data_internal(&session, "veTbl")
            .await
            .unwrap()
            .z_values;
        z[0][0] = 60.0;

        session.update_table_data("veTbl".into(), z).await.unwrap();

        let ecu = ecu_page(&session, 0).await;
        assert_eq!(ecu[8], 120, "the edited cell (VE scale 0.5)");
        assert_eq!(ecu[19], 7, "an untouched cell was not re-sent");
    }

    /// After a write fails the ECU may hold anything, so the next edit sends
    /// the whole table: the earlier edit reaches the ECU with it.
    #[tokio::test]
    async fn after_a_failed_write_the_next_edit_sends_the_whole_table() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;
        ecu.set_link_dropped(true);
        session
            .update_table_data("veTbl".into(), edited_z())
            .await
            .expect_err("the ECU never got the table");
        ecu.set_link_dropped(false);

        let mut z = edited_z();
        z[2][3] = 66.0;
        session.update_table_data("veTbl".into(), z).await.unwrap();

        let mut expected = edited_image();
        expected[19] = 132;
        assert_eq!(ecu_page(&session, 0).await, expected);
    }
}
