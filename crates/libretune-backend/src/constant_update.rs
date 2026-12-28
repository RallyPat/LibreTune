//! Update constant value command.

use crate::events::{Event, TuneSource};
use crate::{Backend, BackendResult};

/// Re-resolve `{expression}`-valued scale/translate fields if the just-edited
/// constant feeds one, and tell the frontend when scales actually changed.
///
/// Speeduino's load axes scale by `{fuelLoadRes}`, which is
/// `((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500`: switching the
/// fuel algorithm (MAP → TPS for Alpha-N / ITB setups) must re-scale the VE
/// table's load axis immediately, or tables keep rendering with the old
/// factor until the next full sync (issue #132).
///
/// Must run with no guards held: `resolve_scales_from_tune` locks the
/// definition and tune state itself.
async fn resolve_scales_if_needed(state: &crate::Backend, name: &str) {
    let feeds_dynamic_scale = {
        let def_guard = state.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return;
        };
        def.constant_feeds_dynamic_scale(name)
    };
    if !feeds_dynamic_scale {
        return;
    }

    let resolved = state.resolve_scales_from_tune().await;
    if resolved > 0 {
        // Axis scales changed: open tables and dialogs must re-read their
        // bins. `tune:loaded` is the established refresh signal (consumed by
        // refreshOpenTabs in App.tsx and PanelComponents' reload tick).
        state
            .host
            .emit(Event::TuneLoaded(TuneSource::ScalesResolved));
    }
}

pub async fn update_constant_internal(
    state: &crate::Backend,
    name: String,
    value: f64,
) -> Result<(), String> {
    // Snapshot only what we need from the definition, then drop the lock before
    // doing any ECU I/O below. Holding `state.definition` across a blocking
    // conn.read_memory()/write_memory() call starves every other command that
    // needs the definition (e.g. load_tune) if the ECU I/O stalls.
    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref().ok_or("Definition not loaded")?;
    let constant = def
        .constants
        .get(&name)
        .ok_or_else(|| format!("Constant {} not found", name))?
        .clone();
    let endianness = def.endianness;
    drop(def_guard);

    // Block assigning a pin that another output already uses (rusEFI Settings Error).
    if constant.data_type == libretune_core::ini::DataType::Bits {
        crate::pin_conflicts::deny_if_pin_conflict(state, &name, value).await?;
    }

    let mut conn_guard = state.connection.lock().await;
    let mut cache_guard = state.tune_cache.lock().await;

    // PC variables are stored locally, not on ECU
    if constant.is_pc_variable {
        if let Some(cache) = cache_guard.as_mut() {
            cache.local_values.insert(name.clone(), value);
        }
        // Also update tune.constants for consistency
        let mut tune_guard = state.current_tune.lock().await;
        if let Some(tune) = tune_guard.as_mut() {
            tune.constants
                .insert(name, libretune_core::tune::TuneValue::Scalar(value));
        }
        // A PC variable is saved with the tune, so editing it is an unsaved
        // change like any other.
        *state.tune_modified.lock().await = true;
        return Ok(());
    }

    // Handle bits constants specially (they're packed, size_bytes() == 0)
    if constant.data_type == libretune_core::ini::DataType::Bits {
        let bit_pos = constant.bit_position.unwrap_or(0);
        let bit_size = constant.bit_size.unwrap_or(1);

        // Calculate which byte contains the bits and the bit position within that byte
        let byte_offset = (bit_pos / 8) as u16;
        let bit_in_byte = bit_pos % 8;

        // Calculate how many bytes we need to read/write (may span multiple bytes)
        let bits_remaining_after_first_byte = bit_size.saturating_sub(8 - bit_in_byte);
        let bytes_needed: usize = if bits_remaining_after_first_byte > 0 {
            (1 + bits_remaining_after_first_byte.div_ceil(8)) as usize
        } else {
            1
        };

        let read_offset = constant.offset + byte_offset;
        let new_bit_val = value as u32;

        let mut existing_bytes = if let Some(cache) = cache_guard.as_ref() {
            cache
                .read_bytes(constant.page, read_offset, bytes_needed as u16)
                .map(|b| b.to_vec())
        } else {
            None
        };
        if existing_bytes.is_none() {
            if let Some(conn) = conn_guard.as_mut() {
                let params = libretune_core::protocol::commands::ReadMemoryParams {
                    can_id: 0,
                    page: constant.page,
                    offset: read_offset,
                    length: bytes_needed as u16,
                };
                if let Ok(bytes) = conn.read_memory(params) {
                    if bytes.len() >= bytes_needed {
                        existing_bytes = Some(bytes[..bytes_needed].to_vec());
                    }
                }
            }
        }
        let Some(mut existing_bytes) = existing_bytes else {
            if conn_guard.is_none() && keep_in_tune_only(state, &constant, value).await {
                return Ok(());
            }
            return Err(format!(
                "Cannot update bits constant '{name}': page not loaded"
            ));
        };

        // Apply the new bit value using masks
        // For single-byte case (most common for flags like [1:1])
        if bytes_needed == 1 {
            let mask = if bit_size >= 8 {
                0xFF
            } else {
                ((1u8 << bit_size) - 1) << bit_in_byte
            };
            existing_bytes[0] =
                (existing_bytes[0] & !mask) | (((new_bit_val as u8) << bit_in_byte) & mask);
        } else {
            // Multi-byte case: apply bits across multiple bytes
            let bits_in_first_byte = (8 - bit_in_byte).min(bit_size);
            let mask_first = if bits_in_first_byte >= 8 {
                0xFF
            } else {
                ((1u8 << bits_in_first_byte) - 1) << bit_in_byte
            };
            let val_first = ((new_bit_val as u8) << bit_in_byte) & mask_first;
            existing_bytes[0] = (existing_bytes[0] & !mask_first) | val_first;

            let mut bits_written = bits_in_first_byte;
            for byte in existing_bytes.iter_mut().skip(1) {
                let remaining_bits = bit_size - bits_written;
                if remaining_bits == 0 {
                    break;
                }
                let bits_for_this_byte = remaining_bits.min(8);
                let mask = if bits_for_this_byte >= 8 {
                    0xFF
                } else {
                    (1u8 << bits_for_this_byte) - 1
                };
                let val_for_byte = ((new_bit_val >> bits_written) as u8) & mask;
                *byte = (*byte & !mask) | val_for_byte;
                bits_written += bits_for_this_byte;
            }
        }

        // Write modified bytes to cache
        if let Some(cache) = cache_guard.as_mut() {
            cache.write_bytes(constant.page, read_offset, &existing_bytes);
        }

        // Update TuneFile in memory (both pages and constants)
        let mut tune_guard = state.current_tune.lock().await;
        if let Some(tune) = tune_guard.as_mut() {
            // Update page data
            tune.patch_page_bytes(constant.page, read_offset, &existing_bytes);

            // Update constants HashMap for offline reads
            tune.constants
                .insert(name.clone(), libretune_core::tune::TuneValue::Scalar(value));
        }

        // Mark tune as modified
        *state.tune_modified.lock().await = true;

        // Write to ECU if connected
        if let Some(conn) = conn_guard.as_mut() {
            let params = libretune_core::protocol::commands::WriteMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: read_offset,
                data: existing_bytes,
            };
            // A failed ECU write must not report success: the cache,
            // `current_tune` and `tune_modified` are already committed here, so
            // swallowing the error leaves the app's copy silently diverged from
            // the ECU. Offline editing is the `conn_guard == None` case, not this.
            let mut unsent = state.ecu_unsent.lock().await;
            crate::ecu_write::send_edit(conn, cache_guard.as_ref(), &mut unsent, params, false)
                .map_err(|e| crate::ecu_write::not_sent(&format!("'{name}'"), &e))?;
        }

        eprintln!(
            "[DEBUG] update_constant: Updated bits constant '{}' to value {}",
            name, value
        );
        return Ok(());
    }

    // Convert display value to raw bytes (for non-bits constants)
    let raw_val = constant.display_to_raw(value);
    let mut raw_data = vec![0u8; constant.size_bytes()];
    constant
        .data_type
        .write_to_bytes(&mut raw_data, 0, raw_val, endianness);

    // Always write to TuneCache if available (enables offline editing)
    let mut stored = false;
    if let Some(cache) = cache_guard.as_mut() {
        if cache.write_bytes(constant.page, constant.offset, &raw_data) {
            stored = true;
            // Also update TuneFile in memory
            let mut tune_guard = state.current_tune.lock().await;
            if let Some(tune) = tune_guard.as_mut() {
                // Get or create page data
                tune.patch_page_bytes(constant.page, constant.offset, &raw_data);

                // Update constants HashMap for offline reads
                tune.constants
                    .insert(name.clone(), libretune_core::tune::TuneValue::Scalar(value));
            }

            // Mark tune as modified
            *state.tune_modified.lock().await = true;
        }
    }

    // Neither the cache (no page image, e.g. a constants-only MSQ) nor an ECU
    // took the value: reporting success would drop the edit silently.
    if !stored && conn_guard.is_none() {
        if keep_in_tune_only(state, &constant, value).await {
            return Ok(());
        }
        return Err(format!("Cannot update constant '{name}': page not loaded"));
    }

    // Write to ECU if connected (optional - offline mode works without this)
    if let Some(conn) = conn_guard.as_mut() {
        let params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            data: raw_data.clone(),
        };

        // Offline mode is the `conn_guard == None` case above. Once a
        // connection exists, a failed write is a real failure: the cache and
        // `current_tune` already hold the new value, so returning Ok here would
        // leave the app showing a value the ECU never took.
        let mut unsent = state.ecu_unsent.lock().await;
        crate::ecu_write::send_edit(conn, cache_guard.as_ref(), &mut unsent, params, false)
            .map_err(|e| crate::ecu_write::not_sent(&format!("'{name}'"), &e))?;
    }

    Ok(())
}

/// Offline, with no page image to write into: a tune saved by registered TS
/// holds named values, not page images, so its pages never load until an
/// ECU is connected. The tune's named value takes the edit then; reads
/// check it first and the saved tune is made from it. False when no tune
/// is open, so the caller still refuses an edit nothing would keep.
async fn keep_in_tune_only(
    state: &Backend,
    constant: &libretune_core::ini::Constant,
    value: f64,
) -> bool {
    let mut tune_guard = state.current_tune.lock().await;
    let Some(tune) = tune_guard.as_mut() else {
        return false;
    };
    tune.set_constant_with_page(
        constant.name.clone(),
        libretune_core::tune::TuneValue::Scalar(value),
        constant.page,
    );
    drop(tune_guard);
    *state.tune_modified.lock().await = true;
    true
}

impl Backend {
    pub async fn update_constant(&self, name: String, value: f64) -> BackendResult<()> {
        update_constant_internal(self, name.clone(), value).await?;

        // Re-resolve `{expression}`-valued scale/translate fields when the edited
        // constant feeds one (Speeduino: `algorithm` → `fuelLoadRes` → the VE
        // load-axis scale). Runs after the internal write has returned, so none
        // of its guards are held here.
        resolve_scales_if_needed(self, &name).await;

        Ok(())
    }

    /// Write an array-valued constant, e.g. `taeBins` or `taeRates`.
    ///
    /// Curves go through `update_curve_data`, but not every array is a curve: the
    /// accel-enrichment bins and rates are plain array constants, so there was no
    /// exposed way to write them at all and they could only be edited by hand in
    /// another tool.
    pub async fn update_constant_array(&self, name: String, values: Vec<f64>) -> BackendResult<()> {
        if values.is_empty() {
            return Err("No values provided".to_string().into());
        }
        Ok(crate::table_internals::update_constant_array_internal(self, &name, values).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_internals::table_tests::connect_with_ecu_page;
    use crate::test_fixtures::{ecu_page, parse, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;
    use libretune_core::ini::{Constant, DataType, EcuDefinition, OutputChannel, Shape};
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    /// [`TEST_INI`] loaded, with `image` as both the cache's and the tune's
    /// page (or no page at all). The caller must hold [`INI_SYMBOLS`].
    async fn session(image: Option<Vec<u8>>) -> Backend {
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        let mut cache = TuneCache::from_definition(&def);
        let mut tune = TuneFile::new(def.signature.clone());
        if let Some(image) = image {
            tune.pages.insert(0, image.clone());
            cache.load_page(0, image);
        }
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    async fn page(session: &Backend) -> (Vec<u8>, Vec<u8>) {
        let cache = session.tune_cache.lock().await;
        let tune = session.current_tune.lock().await;
        (
            cache.as_ref().unwrap().get_page(0).unwrap().to_vec(),
            tune.as_ref().unwrap().pages[&0].clone(),
        )
    }

    async fn tune_value(session: &Backend, name: &str) -> Option<TuneValue> {
        let tune = session.current_tune.lock().await;
        tune.as_ref().unwrap().constants.get(name).cloned()
    }

    #[tokio::test]
    async fn an_offline_edit_reaches_the_cache_the_tune_and_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(vec![0xAA; 16])).await;

        session
            .update_constant("reqFuel".into(), 12.0)
            .await
            .unwrap();

        let (cache, tune) = page(&session).await;
        assert_eq!(cache[0], 120, "12.0 ms at scale 0.1");
        assert_eq!(tune[0], 120);
        assert_eq!(&cache[1..], &[0xAA; 15][..], "nothing else moves");
        assert!(matches!(
            tune_value(&session, "reqFuel").await,
            Some(TuneValue::Scalar(v)) if v == 12.0
        ));
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn a_bits_edit_keeps_the_other_bits_of_its_byte() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(vec![0xAA; 16])).await;

        session
            .update_constant("nCylinders".into(), 3.0)
            .await
            .unwrap();

        let (cache, tune) = page(&session).await;
        assert_eq!(cache[1], 0xA3, "bits [0:3] = 3 over 0xAA");
        assert_eq!(tune[1], 0xA3);
        assert!(matches!(
            tune_value(&session, "nCylinders").await,
            Some(TuneValue::Scalar(v)) if v == 3.0
        ));
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn a_bits_edit_with_no_page_and_no_ecu_is_kept_in_the_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(None).await;

        session
            .update_constant("nCylinders".into(), 3.0)
            .await
            .unwrap();

        assert!(matches!(
            tune_value(&session, "nCylinders").await,
            Some(TuneValue::Scalar(v)) if v == 3.0
        ));
        assert_eq!(
            session
                .get_constant_value("nCylinders".into())
                .await
                .unwrap(),
            3.0
        );
        assert!(*session.tune_modified.lock().await);
    }

    /// With no tune open and no ECU, nothing would keep the edit.
    #[tokio::test]
    async fn an_edit_with_no_page_no_tune_and_no_ecu_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(None).await;
        *session.current_tune.lock().await = None;

        for name in ["nCylinders", "reqFuel"] {
            let err = session
                .update_constant(name.into(), 3.0)
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains("page not loaded"), "{name}: {err}");
        }
        assert!(!*session.tune_modified.lock().await);
    }

    /// A tune opened from a constants-only MSQ has no page images. An offline
    /// scalar edit there once returned Ok while storing nothing, then was
    /// refused; it is kept in the tune's named value now, which reads check
    /// first and the saved tune is made from.
    #[tokio::test]
    async fn a_scalar_edit_with_no_page_and_no_ecu_is_kept_in_the_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(None).await;

        session
            .update_constant("reqFuel".into(), 12.0)
            .await
            .unwrap();

        assert!(matches!(
            tune_value(&session, "reqFuel").await,
            Some(TuneValue::Scalar(v)) if v == 12.0
        ));
        assert_eq!(
            session.get_constant_value("reqFuel".into()).await.unwrap(),
            12.0
        );
        assert!(*session.tune_modified.lock().await);
        let tune = session.current_tune.lock().await;
        assert_eq!(
            tune.as_ref().unwrap().constant_pages.get("reqFuel"),
            Some(&0)
        );
    }

    #[tokio::test]
    async fn a_pc_variable_goes_to_the_local_values_and_the_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(vec![0xAA; 16])).await;

        session
            .update_constant("rpmwarn".into(), 7000.0)
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().local_values.get("rpmwarn"),
            Some(&7000.0)
        );
        assert_eq!(
            cache.as_ref().unwrap().get_page(0).unwrap(),
            &[0xAA; 16][..],
            "a PC variable is not in the ECU pages"
        );
        drop(cache);
        assert!(matches!(
            tune_value(&session, "rpmwarn").await,
            Some(TuneValue::Scalar(v)) if v == 7000.0
        ));
        assert!(
            *session.tune_modified.lock().await,
            "a PC variable is saved with the tune"
        );
    }

    #[tokio::test]
    async fn an_edit_needs_a_definition_and_a_known_constant() {
        let session = Backend::for_test();
        let err = session
            .update_constant("reqFuel".into(), 1.0)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Definition not loaded"), "{err}");

        let _symbols = INI_SYMBOLS.lock().await;
        let session = self::session(Some(vec![0; 16])).await;
        let err = session
            .update_constant("noSuchThing".into(), 1.0)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("noSuchThing"), "{err}");
    }

    #[tokio::test]
    async fn assigning_a_pin_another_output_holds_is_refused_and_changes_nothing() {
        let session = crate::pin_conflicts::tests::session_with_pins(0.0).await;

        let err = session
            .update_constant("fanPin".into(), 2.0)
            .await
            .unwrap_err()
            .to_string();

        assert!(err.contains("fuelPumpPin"), "{err}");
        assert!(!*session.tune_modified.lock().await);
    }

    /// `fuelLoadBins` scales by `{fuelLoadRes}`, an output channel computed
    /// from `algorithm`: the Speeduino shape of issue #132.
    fn scale_def() -> EcuDefinition {
        let mut def = EcuDefinition {
            n_pages: 1,
            page_sizes: vec![18],
            ..EcuDefinition::default()
        };
        let mut bins = Constant::new("fuelLoadBins", 0, 0, DataType::U08);
        bins.shape = Shape::Array1D(16);
        bins.scale_expr = Some("fuelLoadRes".into());
        bins.scale = 1.0; // parse-time fallback
        bins.max = 255.0;
        def.constants.insert(bins.name.clone(), bins);
        let mut algorithm = Constant::new("algorithm", 0, 16, DataType::Bits);
        algorithm.bit_position = Some(0);
        algorithm.bit_size = Some(2);
        algorithm.bit_options = vec!["MAP".into(), "TPS".into(), "IMAP/EMAP".into()];
        def.constants.insert("algorithm".into(), algorithm);
        let mut other = Constant::new("other", 0, 17, DataType::U08);
        other.max = 255.0;
        def.constants.insert("other".into(), other);
        def.output_channels.insert(
            "fuelLoadRes".into(),
            OutputChannel {
                name: "fuelLoadRes".into(),
                expression: Some("((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500".into()),
                ..Default::default()
            },
        );
        def
    }

    #[tokio::test]
    async fn an_edit_that_changes_a_dynamic_scale_asks_open_tables_to_reload() {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let def = scale_def();
        let mut cache = TuneCache::from_definition(&def);
        let mut image = vec![0u8; 18];
        image[16] = 1; // TPS
        cache.load_page(0, image.clone());
        let mut tune = TuneFile::new("scales");
        tune.pages.insert(0, image);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);

        // Not a feeder: no event.
        session.update_constant("other".into(), 5.0).await.unwrap();
        assert!(host.events().is_empty(), "{:?}", host.events());

        // MAP: the load axis now scales by 2.0.
        session
            .update_constant("algorithm".into(), 0.0)
            .await
            .unwrap();
        assert_eq!(
            host.events(),
            vec![Event::TuneLoaded(TuneSource::ScalesResolved)]
        );
        let def = session.definition.lock().await;
        assert_eq!(def.as_ref().unwrap().constants["fuelLoadBins"].scale, 2.0);
        drop(def);

        // IMAP/EMAP: same scale, nothing to reload.
        session
            .update_constant("algorithm".into(), 2.0)
            .await
            .unwrap();
        assert_eq!(host.events().len(), 1, "{:?}", host.events());
    }

    #[tokio::test]
    async fn an_array_edit_writes_every_element_and_refuses_an_empty_one() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(vec![0xAA; 16])).await;

        session
            .update_constant_array("veRow".into(), vec![1.0, 2.0, 3.0, 4.0])
            .await
            .unwrap();
        let (cache, tune) = page(&session).await;
        assert_eq!(&cache[2..6], &[1, 2, 3, 4]);
        assert_eq!(&tune[2..6], &[1, 2, 3, 4]);
        assert!(*session.tune_modified.lock().await);

        let err = session
            .update_constant_array("veRow".into(), vec![])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("No values"), "{err}");
    }

    /// The ECU's page: reqFuel raw 80 (8.0 ms), nCylinders bits 0011 under
    /// 0xA0, veRow 10..13.
    fn ecu_image() -> Vec<u8> {
        let mut page = vec![0u8; 16];
        page[0] = 80;
        page[1] = 0xA3;
        page[2..6].copy_from_slice(&[10, 11, 12, 13]);
        page
    }

    #[tokio::test]
    async fn a_connected_scalar_edit_reaches_the_ecu_and_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(session(Some(ecu_image())).await, &ecu_image()).await;

        session
            .update_constant("reqFuel".into(), 12.3)
            .await
            .unwrap();

        let mut expected = ecu_image();
        expected[0] = 123;
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(page(&session).await, (expected.clone(), expected));
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn a_connected_bits_edit_keeps_the_ecus_other_bits() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(session(Some(ecu_image())).await, &ecu_image()).await;

        session
            .update_constant("nCylinders".into(), 5.0)
            .await
            .unwrap();

        let mut expected = ecu_image();
        expected[1] = 0xA5;
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(page(&session).await, (expected.clone(), expected));
    }

    /// With no page in the cache, a bits edit takes the byte it lands in
    /// from the ECU, so the neighbouring bits survive there too.
    #[tokio::test]
    async fn a_bits_edit_with_no_cached_page_reads_its_byte_from_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) = connect_with_ecu_page(session(None).await, &ecu_image()).await;

        session
            .update_constant("nCylinders".into(), 7.0)
            .await
            .unwrap();

        assert_eq!(ecu_page(&session, 0).await[1], 0xA7);
        assert!(matches!(
            tune_value(&session, "nCylinders").await,
            Some(TuneValue::Scalar(v)) if v == 7.0
        ));
    }

    /// With no page to store it in, a scalar edit still counts while
    /// connected: the ECU takes it.
    #[tokio::test]
    async fn a_scalar_edit_with_no_cached_page_goes_to_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) = connect_with_ecu_page(session(None).await, &ecu_image()).await;

        session
            .update_constant("reqFuel".into(), 4.2)
            .await
            .unwrap();

        assert_eq!(ecu_page(&session, 0).await[0], 42);
    }

    #[tokio::test]
    async fn a_connected_edit_that_cannot_reach_the_ecu_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) =
            connect_with_ecu_page(session(Some(ecu_image())).await, &ecu_image()).await;
        ecu.set_link_dropped(true);

        let err = session
            .update_constant("reqFuel".into(), 12.3)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("'reqFuel' didn't reach the ECU"), "{err}");
        let err = session
            .update_constant("nCylinders".into(), 5.0)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("'nCylinders' didn't reach the ECU"),
            "{err}"
        );

        // The local copy took both edits; the errors are what say the ECU
        // did not.
        let mut local = ecu_image();
        local[0] = 123;
        local[1] = 0xA5;
        assert_eq!(page(&session).await.0, local);
        ecu.set_link_dropped(false);
        assert_eq!(
            ecu_page(&session, 0).await,
            ecu_image(),
            "the ECU is untouched"
        );
    }

    #[tokio::test]
    async fn a_connected_array_edit_reaches_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(session(Some(ecu_image())).await, &ecu_image()).await;

        session
            .update_constant_array("veRow".into(), vec![50.0, 60.0, 70.0, 80.0])
            .await
            .unwrap();

        let mut expected = ecu_image();
        expected[2..6].copy_from_slice(&[50, 60, 70, 80]);
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(page(&session).await.0, expected);
    }
}
