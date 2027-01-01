//! Apply base map command (extracted from lib.rs).

use crate::events::{Event, TuneSource};
use crate::history::final_writes;
use crate::{Backend, BackendResult};
use libretune_core::tune::{TuneCache, TuneFile};
use std::collections::HashMap;

impl Backend {
    /// Write a generated base map over the tune; one entry in the change
    /// history.
    pub async fn apply_base_map(
        &self,
        base_map: serde_json::Value,
    ) -> BackendResult<serde_json::Value> {
        use libretune_core::tune::history::Source;
        self.check_in_step().await?;
        self.record_history(Source::You).await;
        let before = self.pages_now().await;
        let mut applied = self.apply_base_map_inner(base_map).await;
        let wrote = applied
            .as_ref()
            .is_ok_and(|a| a["applied"].as_array().is_some_and(|a| !a.is_empty()));
        if wrote {
            if let Err(e) = self.send_base_map(before).await {
                applied = Err(format!(
                    "The base map is in the project, but the ECU didn't take it: {e}"
                )
                .into());
            }
            // The UI reads the open tables and curves again.
            self.host.emit(Event::TuneLoaded(TuneSource::BaseMap));
        }
        self.record_history_as(Source::Reset, "Base map".into())
            .await;
        applied
    }

    /// With an ECU connected, write there what the base map changed since
    /// `before`, as any edit does.
    async fn send_base_map(&self, before: HashMap<u8, Vec<u8>>) -> BackendResult<()> {
        use libretune_core::tune::history::{diff, Write};
        if self.connection.lock().await.is_none() {
            return Ok(());
        }
        let (old, new) = (
            before.clone().into_iter().collect(),
            self.pages_now().await.into_iter().collect(),
        );
        let writes: Vec<Write> = diff(&old, &new)
            .into_iter()
            .map(|c| Write {
                page: c.page,
                offset: c.offset,
                bytes: c.after,
            })
            .collect();
        let sent = self.put_bytes(&final_writes(&writes)).await;
        if sent.is_err() {
            self.tune_replaced(before).await;
        }
        sent
    }

    async fn apply_base_map_inner(
        &self,
        base_map: serde_json::Value,
    ) -> BackendResult<serde_json::Value> {
        use libretune_core::basemap::generator::{
            generate_afr_table, generate_ignition_table, generate_load_bins, generate_rpm_bins,
            generate_ve_table,
        };
        use libretune_core::basemap::EngineSpec;

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No ECU definition loaded")?;
        let endianness = def.endianness;

        // Deserialize engine_spec from the base map so we can re-generate at correct dimensions
        let engine_spec: EngineSpec = serde_json::from_value(
            base_map
                .get("engine_spec")
                .cloned()
                .ok_or("Missing engine_spec in base map")?,
        )
        .map_err(|e| format!("Invalid engine_spec: {}", e))?;

        let req_fuel: Option<f64> = base_map.get("req_fuel").and_then(|v| v.as_f64());
        let scalars: Option<serde_json::Map<String, serde_json::Value>> =
            base_map.get("scalars").and_then(|v| v.as_object()).cloned();

        // Find tables by searching common naming patterns across ECU platforms
        // Speeduino names: veTable1Tbl, sparkTbl, afrTable1Tbl
        // rusEFI/FOME names: veTableTbl, ignitionTableTbl, lambdaTableTbl/afrTableTbl
        let ve_table_names = ["veTable1Tbl", "veTableTbl", "fuelTable1Tbl", "fuelTableTbl"];
        let ign_table_names = [
            "sparkTbl",
            "ignitionTableTbl",
            "advTable1Tbl",
            "ignitionTbl",
            "spark1Tbl",
        ];
        let afr_table_names = [
            "afrTable1Tbl",
            "lambdaTableTbl",
            "afrTableTbl",
            "lambdaTable1Tbl",
        ];

        let mut applied = Vec::<String>::new();
        let mut errors = Vec::<String>::new();

        // Helper: write a 2D table's Z values into cache
        fn write_table_z(
            def: &libretune_core::ini::EcuDefinition,
            cache: &mut TuneCache,
            tune: &mut TuneFile,
            table_name: &str,
            values_2d: &[Vec<f64>],
            endianness: libretune_core::ini::Endianness,
        ) -> Result<String, String> {
            let table = def
                .get_table_by_name_or_map(table_name)
                .ok_or_else(|| format!("Table '{}' not found", table_name))?;
            let constant = def.constants.get(&table.map).ok_or_else(|| {
                format!(
                    "Constant '{}' not found for table '{}'",
                    table.map, table_name
                )
            })?;

            let flat: Vec<f64> = values_2d.iter().flatten().cloned().collect();
            let expected = constant.shape.element_count();

            if flat.len() != expected {
                return Err(format!(
                    "Table '{}' dimension mismatch: generated {} cells but INI expects {}",
                    table_name,
                    flat.len(),
                    expected
                ));
            }

            let element_size = constant.data_type.size_bytes();
            let mut raw_data = vec![0u8; constant.size_bytes()];
            for (i, val) in flat.iter().enumerate() {
                let raw_val = constant.display_to_raw(*val);
                let offset = i * element_size;
                constant
                    .data_type
                    .write_to_bytes(&mut raw_data, offset, raw_val, endianness);
            }

            crate::table_internals::sync_constant_into_tune(
                cache,
                tune,
                constant,
                &raw_data,
                endianness,
                def.page_sizes
                    .get(constant.page as usize)
                    .copied()
                    .unwrap_or(256) as usize,
                libretune_core::tune::TuneValue::Array(flat.clone()),
            );

            Ok(table.title.clone())
        }

        // Helper: write axis bin values to a constant
        fn write_axis_bins(
            def: &libretune_core::ini::EcuDefinition,
            cache: &mut TuneCache,
            tune: &mut TuneFile,
            const_name: &str,
            values: &[f64],
            endianness: libretune_core::ini::Endianness,
        ) -> Result<(), String> {
            let constant = match def.constants.get(const_name) {
                Some(c) => c,
                None => return Ok(()), // Axis constant not found, skip silently
            };
            let expected = constant.shape.element_count();
            let mut final_values = values.to_vec();
            final_values.resize(expected, *values.last().unwrap_or(&0.0));
            final_values.truncate(expected);

            let element_size = constant.data_type.size_bytes();
            let mut raw_data = vec![0u8; constant.size_bytes()];
            for (i, val) in final_values.iter().enumerate() {
                let raw_val = constant.display_to_raw(*val);
                let offset = i * element_size;
                constant
                    .data_type
                    .write_to_bytes(&mut raw_data, offset, raw_val, endianness);
            }

            crate::table_internals::sync_constant_into_tune(
                cache,
                tune,
                constant,
                &raw_data,
                endianness,
                def.page_sizes
                    .get(constant.page as usize)
                    .copied()
                    .unwrap_or(256) as usize,
                libretune_core::tune::TuneValue::Array(final_values.clone()),
            );
            Ok(())
        }

        /// Look up a table definition by trying a list of candidate names.
        /// Returns the matched table definition and the actual cols and rows.
        /// Dimensions are resolved from the map constant's Shape (authoritative source),
        /// falling back to TableDefinition x_size/y_size, then x_bins/y_bins constants.
        fn find_table_with_dims<'a>(
            def: &'a libretune_core::ini::EcuDefinition,
            candidates: &[&str],
        ) -> Option<(&'a libretune_core::ini::TableDefinition, usize, usize)> {
            for name in candidates {
                if let Some(table) = def.get_table_by_name_or_map(name) {
                    // Primary: get dimensions from the map constant's Shape
                    if let Some(map_const) = def.constants.get(&table.map) {
                        match &map_const.shape {
                            libretune_core::ini::Shape::Array2D { rows, cols } => {
                                if *cols > 0 && *rows > 0 {
                                    eprintln!("[DEBUG] find_table_with_dims: '{}' map '{}' shape Array2D {}x{}", name, table.map, cols, rows);
                                    return Some((table, *cols, *rows));
                                }
                            }
                            libretune_core::ini::Shape::Array1D(size) => {
                                eprintln!(
                                    "[DEBUG] find_table_with_dims: '{}' map '{}' shape Array1D({})",
                                    name, table.map, size
                                );
                                return Some((table, *size, 1));
                            }
                            _ => {}
                        }
                    }
                    // Fallback: use x_bins/y_bins constant shapes
                    let cols = if let Some(xc) = def.constants.get(&table.x_bins) {
                        xc.shape.x_size()
                    } else {
                        table.x_size
                    };
                    let rows = if let Some(ref yb) = table.y_bins {
                        if let Some(yc) = def.constants.get(yb) {
                            yc.shape.x_size()
                        } else {
                            table.y_size
                        }
                    } else {
                        table.y_size
                    };
                    // Last resort: TableDefinition x_size/y_size
                    let cols = if cols > 0 { cols } else { table.x_size };
                    let rows = if rows > 0 { rows } else { table.y_size.max(1) };
                    eprintln!(
                        "[DEBUG] find_table_with_dims: '{}' fallback dims {}x{}",
                        name, cols, rows
                    );
                    if cols > 0 && rows > 0 {
                        return Some((table, cols, rows));
                    }
                }
            }
            None
        }

        // Acquire cache and tune locks
        let mut cache_guard = self.tune_cache.lock().await;
        let cache = cache_guard.as_mut().ok_or("Tune cache not initialized")?;
        let mut tune_guard = self.current_tune.lock().await;
        // Create an empty TuneFile if none exists (e.g. new project with no imported tune)
        if tune_guard.is_none() {
            let sig = def.signature.clone();
            *tune_guard = Some(TuneFile::new(&sig));
        }
        let tune = tune_guard.as_mut().unwrap();

        // Apply VE table — generate at the INI's actual table dimensions
        if let Some((table_def, cols, rows)) = find_table_with_dims(def, &ve_table_names) {
            let table_name = table_def.name.clone();
            let title = table_def.title.clone();
            let x_bins_name = table_def.x_bins.clone();
            let y_bins_name = table_def.y_bins.clone();
            eprintln!(
                "[INFO] apply_base_map: VE table '{}' has {}x{} (cols x rows)",
                table_name, cols, rows
            );

            let rpm_bins = generate_rpm_bins(engine_spec.idle_rpm, engine_spec.redline_rpm, cols);
            let load_bins = generate_load_bins(engine_spec.max_load_kpa(), rows);
            let ve_data = generate_ve_table(&engine_spec, &rpm_bins, &load_bins);

            match write_table_z(def, cache, tune, &table_name, &ve_data, endianness) {
                Ok(_) => {
                    let _ = write_axis_bins(def, cache, tune, &x_bins_name, &rpm_bins, endianness);
                    if let Some(ref y_name) = y_bins_name {
                        let _ = write_axis_bins(def, cache, tune, y_name, &load_bins, endianness);
                    }
                    applied.push(format!("{} (VE {}x{})", title, cols, rows));
                }
                Err(e) => errors.push(format!("VE: {}", e)),
            }
        }

        // Apply ignition table — generate at the INI's actual table dimensions
        if let Some((table_def, cols, rows)) = find_table_with_dims(def, &ign_table_names) {
            let table_name = table_def.name.clone();
            let title = table_def.title.clone();
            let x_bins_name = table_def.x_bins.clone();
            let y_bins_name = table_def.y_bins.clone();
            eprintln!(
                "[INFO] apply_base_map: Ignition table '{}' has {}x{} (cols x rows)",
                table_name, cols, rows
            );

            let rpm_bins = generate_rpm_bins(engine_spec.idle_rpm, engine_spec.redline_rpm, cols);
            let load_bins = generate_load_bins(engine_spec.max_load_kpa(), rows);
            let ign_data = generate_ignition_table(&engine_spec, &rpm_bins, &load_bins);

            match write_table_z(def, cache, tune, &table_name, &ign_data, endianness) {
                Ok(_) => {
                    let _ = write_axis_bins(def, cache, tune, &x_bins_name, &rpm_bins, endianness);
                    if let Some(ref y_name) = y_bins_name {
                        let _ = write_axis_bins(def, cache, tune, y_name, &load_bins, endianness);
                    }
                    applied.push(format!("{} (Ignition {}x{})", title, cols, rows));
                }
                Err(e) => errors.push(format!("Ignition: {}", e)),
            }
        }

        // Apply AFR table — generate at the INI's actual table dimensions
        if let Some((table_def, cols, rows)) = find_table_with_dims(def, &afr_table_names) {
            let table_name = table_def.name.clone();
            let title = table_def.title.clone();
            let x_bins_name = table_def.x_bins.clone();
            let y_bins_name = table_def.y_bins.clone();
            eprintln!(
                "[INFO] apply_base_map: AFR table '{}' has {}x{} (cols x rows)",
                table_name, cols, rows
            );

            let rpm_bins = generate_rpm_bins(engine_spec.idle_rpm, engine_spec.redline_rpm, cols);
            let load_bins = generate_load_bins(engine_spec.max_load_kpa(), rows);
            let afr_data = generate_afr_table(&engine_spec, &rpm_bins, &load_bins);

            match write_table_z(def, cache, tune, &table_name, &afr_data, endianness) {
                Ok(_) => {
                    let _ = write_axis_bins(def, cache, tune, &x_bins_name, &rpm_bins, endianness);
                    if let Some(ref y_name) = y_bins_name {
                        let _ = write_axis_bins(def, cache, tune, y_name, &load_bins, endianness);
                    }
                    applied.push(format!("{} (AFR {}x{})", title, cols, rows));
                }
                Err(e) => errors.push(format!("AFR: {}", e)),
            }
        }

        // Apply scalar constants (reqFuel, etc.)
        if let Some(rf) = req_fuel {
            // Try common reqFuel constant names
            for name in &["reqFuel", "req_fuel", "required_fuel"] {
                if let Some(constant) = def.constants.get(*name) {
                    let raw_val = constant.display_to_raw(rf);
                    let element_size = constant.data_type.size_bytes();
                    let mut raw_data = vec![0u8; element_size];
                    constant
                        .data_type
                        .write_to_bytes(&mut raw_data, 0, raw_val, endianness);
                    crate::table_internals::sync_constant_into_tune(
                        cache,
                        tune,
                        constant,
                        &raw_data,
                        endianness,
                        def.page_sizes
                            .get(constant.page as usize)
                            .copied()
                            .unwrap_or(256) as usize,
                        libretune_core::tune::TuneValue::Scalar(rf),
                    );
                    applied.push(format!("reqFuel = {:.1} ms", rf));
                    break;
                }
            }
        }

        // Apply other scalars from the map
        if let Some(map) = scalars {
            for (name, val) in &map {
                if let Some(v) = val.as_f64() {
                    if let Some(constant) = def.constants.get(name.as_str()) {
                        // `nCylinders`, `injType` and `sparkMode` are bits
                        // fields in real INIs, sharing a byte with other
                        // settings. Writing the value as the whole byte at the
                        // constant's offset cleared those and put it in the
                        // wrong bits; the shared apply path writes only its
                        // own bits.
                        if constant.data_type == libretune_core::ini::DataType::Bits {
                            let mut one = TuneFile::new("");
                            one.constants
                                .insert(name.clone(), libretune_core::tune::TuneValue::Scalar(v));
                            crate::tune_apply::apply_tune_constants_to_cache(
                                cache,
                                def,
                                &one,
                                &Default::default(),
                            );
                            let bit_end = u16::from(constant.bit_position.unwrap_or(0))
                                + u16::from(constant.bit_size.unwrap_or(1));
                            if let Some(bytes) = cache.read_bytes(
                                constant.page,
                                constant.offset,
                                bit_end.div_ceil(8),
                            ) {
                                let bytes = bytes.to_vec();
                                tune.patch_page_bytes(constant.page, constant.offset, &bytes);
                            }
                            tune.set_constant_with_page(
                                name.clone(),
                                libretune_core::tune::TuneValue::Scalar(v),
                                constant.page,
                            );
                            continue;
                        }
                        let raw_val = constant.display_to_raw(v);
                        let element_size = constant.data_type.size_bytes();
                        let mut raw_data = vec![0u8; element_size];
                        constant
                            .data_type
                            .write_to_bytes(&mut raw_data, 0, raw_val, endianness);
                        crate::table_internals::sync_constant_into_tune(
                            cache,
                            tune,
                            constant,
                            &raw_data,
                            endianness,
                            def.page_sizes
                                .get(constant.page as usize)
                                .copied()
                                .unwrap_or(256) as usize,
                            libretune_core::tune::TuneValue::Scalar(v),
                        );
                    }
                }
            }
        }

        // Mark tune as modified
        *self.tune_modified.lock().await = true;

        // Auto-save the tune to the project directory so it exists on disk.
        // This is critical for new projects that had no tune file — without this,
        // "Use Project Tune" would fail with "Project tune file not found".
        {
            let project_guard = self.current_project.lock().await;
            if let Some(project) = project_guard.as_ref() {
                let tune_path = project.current_tune_path();
                // Sync cache data into tune pages before saving
                for page_num in 0..def.n_pages {
                    if let Some(page_data) = cache.get_page(page_num) {
                        tune.pages.insert(page_num, page_data.to_vec());
                    }
                }
                if let Err(e) = tune.save(&tune_path) {
                    eprintln!("[WARN] apply_base_map: failed to auto-save tune: {}", e);
                    errors.push(format!("Failed to save tune to disk: {}", e));
                } else {
                    eprintln!("[INFO] apply_base_map: auto-saved tune to {:?}", tune_path);
                    // Update the current tune path so future operations find it
                    drop(project_guard);
                    crate::save_tune::keep_project_copy(self, &tune_path, tune.clone()).await;
                    *self.current_tune_path.lock().await = Some(tune_path);
                    *self.tune_modified.lock().await = false;
                }
            }
        }

        if applied.is_empty() {
            errors.push("No matching tables found in the loaded INI definition".to_string());
        }

        let mut result = serde_json::Map::new();
        result.insert("applied".to_string(), serde_json::json!(applied));
        result.insert("errors".to_string(), serde_json::json!(errors));
        eprintln!(
            "[INFO] apply_base_map: applied={:?}, errors={:?}",
            applied, errors
        );
        Ok(serde_json::Value::Object(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini_meta::tests::META_INI;
    use crate::test_fixtures::{parse, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use libretune_core::tune::TuneValue;

    /// A generated map for a 2.0 L four-cylinder petrol engine, 800-7000 rpm.
    async fn base_map() -> serde_json::Value {
        Backend::for_test()
            .generate_base_map(
                4,
                2000.0,
                440.0,
                "gasoline".into(),
                "na".into(),
                "four_stroke".into(),
                "sequential".into(),
                "cop".into(),
                800,
                7000,
                None,
                None,
            )
            .await
            .unwrap()
    }

    /// [`META_INI`] loaded with `page` in the cache, no tune and no project.
    /// The caller holds [`INI_SYMBOLS`].
    async fn session(page: Vec<u8>) -> (Backend, std::sync::Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let def = parse(META_INI);
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, page);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        (session, host)
    }

    /// `nCylinders` is a bits field ([0:3] of byte 1 in [`META_INI`]), as it
    /// is in real INIs, where other settings share its byte. Applying the
    /// map's `nCylinders = 4` used to write 4 as the whole byte.
    #[tokio::test]
    async fn a_bits_scalar_is_written_into_its_own_bits() {
        let _symbols = INI_SYMBOLS.lock().await;
        let mut page = vec![0u8; 64];
        page[1] = 0xA0;
        let (session, _) = session(page).await;

        session.apply_base_map(base_map().await).await.unwrap();

        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 1, 1).unwrap(),
            &[0xA4]
        );
        let tune = session.current_tune.lock().await;
        assert!(matches!(
            tune.as_ref().unwrap().constants.get("nCylinders"),
            Some(TuneValue::Scalar(v)) if *v == 4.0
        ));
    }

    fn read(cache: &TuneCache, offset: u16, len: u16) -> Vec<u8> {
        cache.read_bytes(0, offset, len).unwrap().to_vec()
    }

    #[tokio::test]
    async fn a_base_map_fills_the_tables_axes_and_req_fuel() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session(vec![0u8; 64]).await;
        let map = base_map().await;
        let req_fuel = map["req_fuel"].as_f64().unwrap();

        let result = session.apply_base_map(map).await.unwrap();

        let applied: Vec<String> = serde_json::from_value(result["applied"].clone()).unwrap();
        assert!(
            applied.contains(&"VE Table (VE 4x4)".to_string()),
            "{applied:?}"
        );
        assert!(
            applied.contains(&format!("reqFuel = {:.1} ms", req_fuel)),
            "{applied:?}"
        );
        assert_eq!(result["errors"], serde_json::json!([]));

        {
            let cache = session.tune_cache.lock().await;
            let cache = cache.as_ref().unwrap();
            // VE cells: 16 sane values. RPM axis (x100): idle to redline.
            let ve = read(cache, 8, 16);
            assert!(ve.iter().all(|v| (10..=150).contains(v)), "{ve:?}");
            let rpm = read(cache, 24, 4);
            assert_eq!((rpm[0], rpm[3]), (8, 70), "{rpm:?}");
            assert!(rpm.windows(2).all(|w| w[0] < w[1]), "{rpm:?}");
            assert_eq!(read(cache, 0, 1), [(req_fuel * 10.0).round() as u8]);
        }

        // A tune is created for the values, matching the cache.
        let tune = session.current_tune.lock().await;
        let tune = tune.as_ref().unwrap();
        assert_eq!(tune.signature, "meta test 1");
        assert!(matches!(
            tune.constants.get("veTable"),
            Some(TuneValue::Array(v)) if v.len() == 16
        ));
        assert!(*session.tune_modified.lock().await);
        assert_eq!(
            host.events().last(),
            Some(&Event::TuneLoaded(TuneSource::BaseMap))
        );
    }

    /// With a project open the tune is saved to it at once, so "Use Project
    /// Tune" finds a file even for a project that started without one.
    #[tokio::test]
    async fn with_a_project_open_the_tune_is_saved_to_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = crate::test_fixtures::session_with_project(META_INI).await;

        let result = session.apply_base_map(base_map().await).await.unwrap();

        assert_eq!(result["errors"], serde_json::json!([]));
        let path = session.current_tune_path.lock().await.clone().unwrap();
        let project_tune = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path();
        assert_eq!(path, project_tune);
        let saved = TuneFile::load(&path).unwrap();
        assert!(matches!(
            saved.constants.get("veTable"),
            Some(TuneValue::Array(v)) if v.len() == 16
        ));
        assert!(!*session.tune_modified.lock().await);
    }

    /// [`META_INI`]-less sessions: `ini` loaded with an empty cache.
    async fn bare_session(ini: &str) -> (Backend, std::sync::Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let def = parse(ini);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        (session, host)
    }

    #[tokio::test]
    async fn an_ini_with_none_of_the_known_tables_gets_only_req_fuel() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = bare_session(crate::table_internals::table_tests::TABLE_INI).await;
        let map = base_map().await;
        let req_fuel = map["req_fuel"].as_f64().unwrap();

        let result = session.apply_base_map(map).await.unwrap();

        assert_eq!(
            result["applied"],
            serde_json::json!([format!("reqFuel = {:.1} ms", req_fuel)])
        );
        assert_eq!(result["errors"], serde_json::json!([]));
        assert_eq!(host.events(), [Event::TuneLoaded(TuneSource::BaseMap)]);
    }

    #[tokio::test]
    async fn an_ini_with_nothing_to_apply_says_so_and_sends_no_event() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = bare_session(crate::test_fixtures::CELSIUS_INI).await;

        let result = session.apply_base_map(base_map().await).await.unwrap();

        assert_eq!(result["applied"], serde_json::json!([]));
        assert_eq!(
            result["errors"],
            serde_json::json!(["No matching tables found in the loaded INI definition"])
        );
        assert!(host.events().is_empty());
    }

    #[tokio::test]
    async fn a_map_without_an_engine_spec_or_a_session_without_an_ini_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _) = session(vec![0u8; 64]).await;
        let err = session
            .apply_base_map(serde_json::json!({ "req_fuel": 10.0 }))
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Missing engine_spec"), "{err}");
        assert!(session.current_tune.lock().await.is_none());

        let err = Backend::for_test()
            .apply_base_map(base_map().await)
            .await
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("No ECU definition loaded"),
            "{err}"
        );
    }
}
