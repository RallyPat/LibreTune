//! Constant read commands (metadata + values).

use crate::types::ConstantInfo;
use crate::{Backend, BackendResult};
use libretune_core::ini::DataType;

pub async fn skip_live_ecu_read(state: &crate::Backend) -> bool {
    state.tune_mismatch_snapshot.lock().await.is_some()
}

impl Backend {
    /// Retrieves constant metadata from the INI definition.
    ///
    /// Gets information about a constant including its type, units, min/max,
    /// bit options (for dropdown fields), and visibility conditions.
    ///
    /// # Arguments
    /// * `name` - Constant name from INI definition
    ///
    /// Returns: ConstantInfo with metadata for UI rendering
    pub async fn get_constant(&self, name: String) -> BackendResult<ConstantInfo> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let constant = def
            .constants
            .get(&name)
            .ok_or_else(|| format!("Constant {} not found", name))?;

        // Determine value_type from DataType
        let value_type = match constant.data_type {
            DataType::String => "string".to_string(),
            DataType::Bits => "bits".to_string(),
            _ => {
                // Check if it's an array
                match &constant.shape {
                    libretune_core::ini::Shape::Scalar => "scalar".to_string(),
                    _ => "array".to_string(),
                }
            }
        };

        eprintln!(
            "[DEBUG] get_constant '{}': bit_options.len()={}, value_type={}",
            name,
            constant.bit_options.len(),
            value_type
        );
        if !constant.bit_options.is_empty() && constant.bit_options.len() <= 10 {
            eprintln!(
                "[DEBUG] get_constant '{}': bit_options={:?}",
                name, constant.bit_options
            );
        }

        Ok(ConstantInfo {
            name: constant.name.clone(),
            label: constant.label.clone(),
            units: constant.units.clone(),
            digits: constant.digits,
            min: constant.min,
            max: constant.max,
            value_type,
            bit_options: constant.bit_options.clone(),
            help: constant.help.clone(),
            visibility_condition: constant.visibility_condition.clone(),
            is_pc_variable: constant.is_pc_variable,
            requires_power_cycle: def.requires_power_cycle.contains(&name),
        })
    }

    /// Retrieves a string constant's current value.
    ///
    /// # Arguments
    /// * `name` - String constant name from INI definition
    ///
    /// Returns: The string value
    pub async fn get_constant_string_value(&self, name: String) -> BackendResult<String> {
        // Snapshot the constant and drop the definition lock before any ECU I/O
        // below — holding it across a blocking conn.read_memory() call starves
        // every other command that needs the definition (e.g. load_tune).
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let constant = def
            .constants
            .get(&name)
            .ok_or_else(|| format!("Constant {} not found", name))?
            .clone();
        drop(def_guard);

        let skip_live = skip_live_ecu_read(self).await || self.ecu_missed(&[&constant]).await;
        let mut conn_guard = self.connection.lock().await;
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let conn = if skip_live { None } else { conn_guard.as_mut() };

        // For string type, read the raw bytes and convert to UTF-8 string
        if constant.data_type != DataType::String {
            return Err(format!("Constant {} is not a string type", name).into());
        }

        // When offline, try reading directly from TuneFile first (simpler and more reliable).
        // During a mismatch the named XML can be stale — use page bytes below.
        if conn.is_none() && !skip_live {
            if let Some(tune) = tune_guard.as_ref() {
                if let Some(tune_value) = tune.constants.get(&name) {
                    use libretune_core::tune::TuneValue;
                    if let TuneValue::String(s) = tune_value {
                        return Ok(s.clone());
                    }
                }
            }
        }

        // Get string length from shape (e.g., Array1D(32) means 32 chars)
        let length = constant.shape.element_count() as u16;
        if length == 0 {
            return Ok(String::new());
        }

        // If connected to ECU, always read from ECU (live data)
        if let Some(conn) = conn {
            let params = libretune_core::protocol::commands::ReadMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: constant.offset,
                length,
            };

            let raw_data = conn.read_memory(params).map_err(|e| e.to_string())?;
            // Convert to string, stopping at first null byte
            let s = String::from_utf8_lossy(&raw_data);
            let s = s.trim_end_matches('\0').to_string();
            return Ok(s);
        }

        if let Some(cache) = cache_guard.as_ref() {
            if let Some(raw) = cache.read_bytes(constant.page, constant.offset, length) {
                let s = String::from_utf8_lossy(raw);
                return Ok(s.trim_end_matches('\0').to_string());
            }
        }
        if let Some(tune) = tune_guard.as_ref() {
            if let Some(page) = tune.pages.get(&constant.page) {
                let start = usize::from(constant.offset);
                let end = start + usize::from(length);
                if end <= page.len() {
                    let s = String::from_utf8_lossy(&page[start..end]);
                    return Ok(s.trim_end_matches('\0').to_string());
                }
            }
        }

        Ok(String::new())
    }

    /// Retrieves a numeric constant's current value.
    ///
    /// Reads from tune file (offline) or ECU memory (online). For PC variables,
    /// reads from local cache. Handles bit-field extraction automatically.
    ///
    /// # Arguments
    /// * `name` - Constant name from INI definition
    ///
    /// Returns: Current value in display units (scaled/translated)
    pub async fn get_constant_value(&self, name: String) -> BackendResult<f64> {
        // Snapshot the constant (and its INI default, for the PC-variable path)
        // and drop the definition lock before any ECU I/O below — holding it
        // across a blocking conn.read_memory() call starves every other command
        // that needs the definition (e.g. load_tune).
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let constant = def
            .constants
            .get(&name)
            .ok_or_else(|| format!("Constant {} not found", name))?
            .clone();
        let default_value = def.default_values.get(&name).copied();
        let endianness = def.endianness;
        drop(def_guard);

        let skip_live = skip_live_ecu_read(self).await || self.ecu_missed(&[&constant]).await;
        let mut conn_guard = self.connection.lock().await;
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let conn = if skip_live { None } else { conn_guard.as_mut() };

        // PC variables are stored locally, not on ECU
        if constant.is_pc_variable {
            // Check local cache first
            if let Some(cache) = cache_guard.as_ref() {
                if let Some(&val) = cache.local_values.get(&name) {
                    return Ok(val);
                }
            }
            // Fall back to default value from INI
            if let Some(default_val) = default_value {
                return Ok(default_val);
            }
            // Last resort: use min value or 0
            return Ok(constant.min);
        }

        // When offline, read the named constant from the TuneFile (MSQ) first —
        // MSQs that store values as `<constant>` tags carry them here.
        // During a mismatch those named tags can be stale; use cache page bytes.
        if conn.is_none() && !skip_live {
            if let Some(tune) = tune_guard.as_ref() {
                if let Some(tune_value) = tune.constants.get(&name) {
                    use libretune_core::tune::TuneValue;
                    match tune_value {
                        TuneValue::Scalar(v) => {
                            // For bits constants, the value might be a string - need to look it up
                            if constant.data_type == libretune_core::ini::DataType::Bits {
                                // If it's already a number, return it (even if it maps to "INVALID" - that's what's in the MSQ)
                                let index = *v as usize;
                                if index < constant.bit_options.len() {
                                    let option_str = &constant.bit_options[index];
                                    eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as Scalar({}), returning as bits index (maps to '{}')", 
                                        name, v, option_str);
                                } else {
                                    eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as Scalar({}), but out of range (bit_options len={}), returning anyway", 
                                        name, v, constant.bit_options.len());
                                }
                                return Ok(*v);
                            } else {
                                eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as Scalar({}), returning directly", name, v);
                                return Ok(*v);
                            }
                        }
                        TuneValue::String(s)
                            if constant.data_type == libretune_core::ini::DataType::Bits =>
                        {
                            if let Some(value) = constant.bit_value_for_label(s) {
                                eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as String('{}'), raw value {}", name, s, value);
                                return Ok(value as f64);
                            }
                            eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as String('{}'), but not found in bit_options, returning 0", 
                                name, s);
                            return Ok(0.0);
                        }
                        TuneValue::String(_s) => {
                            // Non-bits string constants - should use get_constant_string_value
                            eprintln!("[DEBUG] get_constant_value: Found '{}' in TuneFile as String, but constant is not Bits type, returning 0", name);
                            return Ok(0.0);
                        }
                        TuneValue::Array(arr) => {
                            // For arrays, return first element or 0
                            if !arr.is_empty() {
                                return Ok(arr[0]);
                            }
                            return Ok(0.0);
                        }
                        TuneValue::Bool(b) => {
                            return Ok(if *b { 1.0 } else { 0.0 });
                        }
                    }
                } else {
                    // Constant not in TuneFile by name. Many MSQs (and "Use
                    // LibreTune Settings" saves) store data as raw `<pageData>`
                    // blobs rather than named `<constant>` tags, so
                    // `tune.constants` is empty. Fall through to the cache below,
                    // which holds the decoded page bytes — do NOT return 0 here.
                    eprintln!(
                        "[DEBUG] get_constant_value: '{}' not in TuneFile by name; trying cache",
                        name
                    );
                }
            } else {
                // No tune file loaded — fall through to cache (offline reads of a
                // freshly-synced ECU keep data only in the cache).
            }
        }

        // When online, read from ECU
        // Handle bits constants specially (they're packed, size_bytes() == 0)
        if constant.data_type == libretune_core::ini::DataType::Bits {
            let bit_pos = constant.bit_position.unwrap_or(0);
            let bit_size = constant.bit_size.unwrap_or(1);

            // Calculate which byte contains the bits and the bit position within that byte
            let byte_offset = (bit_pos / 8) as u16;
            let bit_in_byte = bit_pos % 8;

            // Calculate how many bytes we need to read (may span multiple bytes)
            let bits_remaining_after_first_byte = bit_size.saturating_sub(8 - bit_in_byte);
            let bytes_needed = if bits_remaining_after_first_byte > 0 {
                // Need multiple bytes: first byte + additional bytes
                1 + bits_remaining_after_first_byte.div_ceil(8)
            } else {
                // All bits fit in one byte
                1
            };

            // Read the byte(s) containing the bits from ECU
            let read_offset = constant.offset + byte_offset;
            if let Some(conn) = conn {
                let params = libretune_core::protocol::commands::ReadMemoryParams {
                    can_id: 0,
                    page: constant.page,
                    offset: read_offset,
                    length: bytes_needed as u16,
                };
                if let Ok(bytes) = conn.read_memory(params) {
                    if bytes.is_empty() {
                        return Ok(0.0);
                    }

                    // Extract bits from the first byte
                    let first_byte = bytes[0];
                    let bits_in_first_byte = (8 - bit_in_byte).min(bit_size);
                    let mask_first = if bits_in_first_byte >= 8 {
                        0xFF
                    } else {
                        (1u8 << bits_in_first_byte) - 1
                    };
                    let mut bit_val = ((first_byte >> bit_in_byte) & mask_first) as u32;

                    // If bits span multiple bytes, extract from additional bytes
                    if bits_remaining_after_first_byte > 0 && bytes.len() > 1 {
                        let mut bits_collected = bits_in_first_byte;
                        for byte in bytes.iter().skip(1) {
                            let remaining_bits = bit_size - bits_collected;
                            if remaining_bits == 0 {
                                break;
                            }
                            let bits_from_this_byte = remaining_bits.min(8);
                            let mask = if bits_from_this_byte >= 8 {
                                0xFF
                            } else {
                                (1u8 << bits_from_this_byte) - 1
                            };
                            let val_from_byte = (*byte & mask) as u32;
                            bit_val |= val_from_byte << bits_collected;
                            bits_collected += bits_from_this_byte;
                        }
                    }

                    // Return the raw bit value (index into bit_options array)
                    eprintln!("[DEBUG] get_constant_value: Read bits constant '{}' from ECU: bit_val={}, bit_options len={}", 
                        name, bit_val, constant.bit_options.len());
                    return Ok(bit_val as f64);
                }
            }

            // Offline (or ECU read failed): read the packed bits from the cache,
            // which holds the decoded page bytes (from MSQ <pageData> or an ECU
            // sync). Without this, every bits constant displayed 0 offline when
            // the MSQ stored <pageData> instead of named <constant> tags.
            if let Some(cache) = cache_guard.as_ref() {
                if let Some(raw_data) =
                    cache.read_bytes(constant.page, read_offset, bytes_needed as u16)
                {
                    if raw_data.is_empty() {
                        return Ok(0.0);
                    }
                    let first_byte = raw_data[0];
                    let bits_in_first_byte = (8 - bit_in_byte).min(bit_size);
                    let mask_first = if bits_in_first_byte >= 8 {
                        0xFF
                    } else {
                        (1u8 << bits_in_first_byte) - 1
                    };
                    let mut bit_val = ((first_byte >> bit_in_byte) & mask_first) as u32;
                    if bits_remaining_after_first_byte > 0 && raw_data.len() > 1 {
                        let mut bits_collected = bits_in_first_byte;
                        for byte in raw_data.iter().skip(1) {
                            let remaining_bits = bit_size - bits_collected;
                            if remaining_bits == 0 {
                                break;
                            }
                            let bits_from_this_byte = remaining_bits.min(8);
                            let mask = if bits_from_this_byte >= 8 {
                                0xFF
                            } else {
                                (1u8 << bits_from_this_byte) - 1
                            };
                            let val_from_byte = (*byte & mask) as u32;
                            bit_val |= val_from_byte << bits_collected;
                            bits_collected += bits_from_this_byte;
                        }
                    }
                    return Ok(bit_val as f64);
                }
            }

            eprintln!(
                "[DEBUG] get_constant_value: Could not read bits constant '{}' from ECU or cache, returning 0",
                name
            );
            return Ok(0.0);
        }

        let length = constant.size_bytes() as u16;
        if length == 0 {
            return Ok(0.0);
        } // Zero-size constants (shouldn't happen for non-bits)

        // If connected to ECU, always read from ECU (live data)
        if let Some(conn) = conn {
            let params = libretune_core::protocol::commands::ReadMemoryParams {
                can_id: 0,
                page: constant.page,
                offset: constant.offset,
                length,
            };

            let raw_data = conn.read_memory(params).map_err(|e| e.to_string())?;
            if let Some(raw_val) = constant.data_type.read_from_bytes(&raw_data, 0, endianness) {
                return Ok(constant.raw_to_display(raw_val));
            }
            return Ok(0.0);
        }

        // If offline, read from cache (MSQ data)
        if let Some(cache) = cache_guard.as_ref() {
            if let Some(raw_data) = cache.read_bytes(constant.page, constant.offset, length) {
                if let Some(raw_val) = constant.data_type.read_from_bytes(raw_data, 0, endianness) {
                    return Ok(constant.raw_to_display(raw_val));
                }
            }
        }

        // No cache and not connected - return 0
        Ok(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini_meta::tests::{session_with, META_INI};
    use crate::state::TuneMismatchSnapshot;
    use crate::table_internals::table_tests::connect_with_ecu_page;
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    /// The page as the ECU would hold it: reqFuel raw 120 (12.0 ms),
    /// nCylinders bits 0011 under 0xA0 (index 3, "4"), and "MX5" as the
    /// NUL-padded tune name.
    fn page() -> Vec<u8> {
        let mut page = vec![0u8; 64];
        page[0] = 120;
        page[1] = 0xA3;
        page[40..43].copy_from_slice(b"MX5");
        page
    }

    async fn with_cache(session: &Backend, image: Vec<u8>) {
        let mut cache = {
            let def = session.definition.lock().await;
            TuneCache::from_definition(def.as_ref().unwrap())
        };
        cache.load_page(0, image);
        *session.tune_cache.lock().await = Some(cache);
    }

    async fn with_tune(session: &Backend, values: &[(&str, TuneValue)]) {
        let mut tune = TuneFile::new("meta test 1");
        for (name, value) in values {
            tune.constants.insert((*name).into(), value.clone());
        }
        *session.current_tune.lock().await = Some(tune);
    }

    async fn read(session: &Backend) -> String {
        session
            .get_constant_string_value("tuneName".into())
            .await
            .unwrap()
    }

    async fn value(session: &Backend, name: &str) -> f64 {
        session.get_constant_value(name.into()).await.unwrap()
    }

    #[tokio::test]
    async fn constant_metadata_names_its_kind() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let req_fuel = session.get_constant("reqFuel".into()).await.unwrap();
        assert_eq!(req_fuel.value_type, "scalar");
        assert_eq!(req_fuel.units, "ms");
        assert_eq!((req_fuel.min, req_fuel.max), (0.0, 25.5));
        assert!(!req_fuel.requires_power_cycle);

        let cylinders = session.get_constant("nCylinders".into()).await.unwrap();
        assert_eq!(cylinders.value_type, "bits");
        assert_eq!(cylinders.bit_options[3], "4");
        assert!(cylinders.requires_power_cycle);

        for (name, kind) in [
            ("veTable", "array"),
            ("tuneName", "string"),
            ("rpmhigh", "scalar"),
        ] {
            let info = session.get_constant(name.into()).await.unwrap();
            assert_eq!(info.value_type, kind, "{name}");
        }
        assert!(
            session
                .get_constant("rpmhigh".into())
                .await
                .unwrap()
                .is_pc_variable
        );
    }

    #[tokio::test]
    async fn unknown_constants_and_a_missing_definition_are_errors() {
        let session = Backend::for_test();
        assert!(session.get_constant("reqFuel".into()).await.is_err());
        assert!(session.get_constant_value("reqFuel".into()).await.is_err());
        assert!(session
            .get_constant_string_value("tuneName".into())
            .await
            .is_err());

        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        for err in [
            session.get_constant("nope".into()).await.err(),
            session.get_constant_value("nope".into()).await.err(),
            session.get_constant_string_value("nope".into()).await.err(),
        ] {
            assert!(err.unwrap().to_string().contains("nope"));
        }
    }

    /// A `<pageData>` MSQ has no named values; offline reads come from the
    /// decoded page bytes.
    #[tokio::test]
    async fn offline_reads_fall_back_to_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        with_cache(&session, page()).await;
        with_tune(&session, &[]).await;

        assert!((value(&session, "reqFuel").await - 12.0).abs() < 1e-9);
        assert_eq!(value(&session, "nCylinders").await, 3.0);
    }

    /// A constants-only MSQ: the named value is the answer, even over the
    /// cache bytes.
    #[tokio::test]
    async fn offline_reads_take_the_tunes_named_value_first() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        with_cache(&session, page()).await;
        with_tune(
            &session,
            &[
                ("reqFuel", TuneValue::Scalar(9.5)),
                ("nCylinders", TuneValue::String("6".into())),
                ("veTable", TuneValue::Array(vec![44.0, 45.0])),
                ("crankVals", TuneValue::Array(vec![])),
                ("mapBins", TuneValue::Bool(true)),
                ("tuneName", TuneValue::String("Street".into())),
            ],
        )
        .await;

        assert_eq!(value(&session, "reqFuel").await, 9.5);
        assert_eq!(value(&session, "nCylinders").await, 5.0); // "6" is index 5
        assert_eq!(value(&session, "veTable").await, 44.0);
        assert_eq!(value(&session, "crankVals").await, 0.0);
        assert_eq!(value(&session, "mapBins").await, 1.0);
        // A string on a non-bits constant is not a number.
        assert_eq!(value(&session, "tuneName").await, 0.0);
    }

    #[tokio::test]
    async fn a_bits_label_the_ini_does_not_have_reads_as_zero() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        with_tune(&session, &[("nCylinders", TuneValue::String("V12".into()))]).await;
        assert_eq!(value(&session, "nCylinders").await, 0.0);
        // A number the labels don't list is a raw value (see constant_values).
        with_tune(&session, &[("nCylinders", TuneValue::String("7".into()))]).await;
        assert_eq!(value(&session, "nCylinders").await, 6.0); // label "7"
        with_tune(&session, &[("nCylinders", TuneValue::String("12".into()))]).await;
        assert_eq!(value(&session, "nCylinders").await, 12.0);
    }

    /// During a signature mismatch the tune's named values may be stale, so
    /// the page bytes are read instead.
    #[tokio::test]
    async fn a_tune_mismatch_reads_the_page_bytes_not_the_named_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        with_cache(&session, page()).await;
        with_tune(
            &session,
            &[
                ("reqFuel", TuneValue::Scalar(9.5)),
                ("tuneName", TuneValue::String("Stale".into())),
            ],
        )
        .await;
        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: Default::default(),
            ecu_pages: Default::default(),
        });

        assert!(skip_live_ecu_read(&session).await);
        assert!((value(&session, "reqFuel").await - 12.0).abs() < 1e-9);
        assert_eq!(
            session
                .get_constant_string_value("tuneName".into())
                .await
                .unwrap(),
            "MX5"
        );
    }

    #[tokio::test]
    async fn pc_variables_read_the_cache_then_the_ini_default_then_the_minimum() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        assert_eq!(value(&session, "rpmhigh").await, 7000.0); // defaultValue

        with_cache(&session, page()).await;
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .local_values
            .insert("rpmhigh".into(), 6200.0);
        assert_eq!(value(&session, "rpmhigh").await, 6200.0);

        // TEST_INI's rpmwarn has no default: its minimum.
        let session = session_with(TEST_INI).await;
        assert_eq!(value(&session, "rpmwarn").await, 0.0);
    }

    #[tokio::test]
    async fn with_nothing_loaded_a_value_reads_as_zero() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        assert_eq!(value(&session, "reqFuel").await, 0.0);
        assert_eq!(value(&session, "nCylinders").await, 0.0);
        assert_eq!(
            session
                .get_constant_string_value("tuneName".into())
                .await
                .unwrap(),
            ""
        );
    }

    #[tokio::test]
    async fn string_constants_read_from_the_tune_then_the_cache_then_its_pages() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        // A page image in the tune, no cache.
        let mut tune = TuneFile::new("meta test 1");
        tune.pages.insert(0, page());
        *session.current_tune.lock().await = Some(tune);
        assert_eq!(read(&session).await, "MX5");

        // The cache, over the tune's page.
        let mut cached = page();
        cached[40..44].copy_from_slice(b"NA6C");
        with_cache(&session, cached).await;
        assert_eq!(read(&session).await, "NA6C");

        // A named value, over both.
        session
            .current_tune
            .lock()
            .await
            .as_mut()
            .unwrap()
            .constants
            .insert("tuneName".into(), TuneValue::String("Street".into()));
        assert_eq!(read(&session).await, "Street");

        let err = session
            .get_constant_string_value("reqFuel".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("not a string"), "{err}");
    }

    /// What the connected ECU holds, unlike [`page`]: reqFuel raw 50 (5.0
    /// ms), nCylinders index 6, tune name "NB8".
    fn ecu_image() -> Vec<u8> {
        let mut page = vec![0u8; 64];
        page[0] = 50;
        page[1] = 0xA6;
        page[40..43].copy_from_slice(b"NB8");
        page
    }

    /// [`META_INI`] with [`page`] in the cache and stale named values in the
    /// tune, connected to an ECU holding [`ecu_image`].
    async fn connected() -> (
        std::sync::Arc<Backend>,
        libretune_core::simulator::EcuSimulator,
    ) {
        let session = session_with(META_INI).await;
        with_cache(&session, page()).await;
        with_tune(
            &session,
            &[
                ("reqFuel", TuneValue::Scalar(9.9)),
                ("nCylinders", TuneValue::Scalar(1.0)),
                ("tuneName", TuneValue::String("old".into())),
            ],
        )
        .await;
        connect_with_ecu_page(session, &ecu_image()).await
    }

    #[tokio::test]
    async fn connected_reads_come_from_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) = connected().await;

        assert_eq!(value(&session, "reqFuel").await, 5.0);
        assert_eq!(value(&session, "nCylinders").await, 6.0);
        assert_eq!(read(&session).await, "NB8");
    }

    /// While the tune-mismatch dialog is open the ECU and the project
    /// disagree; reads show the project's pages (the cache), not the ECU's.
    #[tokio::test]
    async fn during_a_tune_mismatch_reads_skip_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) = connected().await;
        *session.tune_mismatch_snapshot.lock().await = Some(TuneMismatchSnapshot {
            project_pages: Default::default(),
            ecu_pages: Default::default(),
        });

        assert_eq!(value(&session, "reqFuel").await, 12.0);
        assert_eq!(value(&session, "nCylinders").await, 3.0);
        assert_eq!(read(&session).await, "MX5");
    }

    #[tokio::test]
    async fn a_failed_ecu_read_is_an_error_except_for_bits_which_fall_back_to_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) = connected().await;
        ecu.set_link_dropped(true);

        assert!(session.get_constant_value("reqFuel".into()).await.is_err());
        assert!(session
            .get_constant_string_value("tuneName".into())
            .await
            .is_err());
        assert_eq!(value(&session, "nCylinders").await, 3.0, "the cache's bits");
    }
}
