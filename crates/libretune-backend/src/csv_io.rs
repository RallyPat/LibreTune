//! Reset to defaults & CSV import/export.

use crate::{Backend, BackendResult};
use libretune_core::ini::DataType;
use libretune_core::tune::TuneValue;

use crate::cache_read::read_constant_from_cache_or_tune;

/// Simple CSV line parser that handles quoted fields
pub fn parse_csv_line(line: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;

    // Use char_indices() so `i` is a byte offset into `line` (matching what
    // `line[start..i]` needs) instead of a char-count index — indexing by
    // char position and then slicing the str by byte range panics as soon as
    // any multi-byte UTF-8 character (e.g. the "°" used in some INI units)
    // appears before a delimiter.
    for (i, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == ',' && !in_quotes {
            let field = &line[start..i];
            // Strip surrounding quotes if present
            let trimmed = field.trim();
            if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
                fields.push(&trimmed[1..trimmed.len() - 1]);
            } else {
                fields.push(trimmed);
            }
            start = i + ch.len_utf8();
        }
    }

    // Add last field
    let field = &line[start..];
    let trimmed = field.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        fields.push(&trimmed[1..trimmed.len() - 1]);
    } else {
        fields.push(trimmed);
    }

    fields
}

/// Truncate an imported array-constant's values to `elem_count` so
/// `tune.constants` stays consistent with what actually gets written to
/// cache — a CSV containing more values than the constant's defined size
/// should not leave an oversized array in memory.
pub fn truncate_imported_array(mut values: Vec<f64>, elem_count: usize) -> Vec<f64> {
    values.truncate(values.len().min(elem_count));
    values
}

/// Write one scalar constant into the cache.
///
/// A bits constant goes into its own bits through the shared tune-apply path;
/// writing it as a plain byte wiped the other settings packed into that byte
/// (a CSV import or a reset of `nCylinders` cleared its neighbours).
///
/// Anything else is encoded with the INI's declared endianness.
/// `encode_constant_value` hardcoded big-endian, byte-swapping every
/// multi-byte scalar on little-endian ECUs (Speeduino/rusEFI) — observed
/// live: mapMax 260 written as 1025, boostSens 2000 as 53255.
fn write_scalar(
    cache: &mut libretune_core::tune::TuneCache,
    def: &libretune_core::ini::EcuDefinition,
    constant: &libretune_core::ini::Constant,
    raw_value: f64,
    display_value: f64,
) {
    if constant.data_type == DataType::Bits {
        let mut one = libretune_core::tune::TuneFile::new("");
        one.constants
            .insert(constant.name.clone(), TuneValue::Scalar(display_value));
        crate::tune_apply::apply_tune_constants_to_cache(cache, def, &one, &Default::default());
        return;
    }
    let mut bytes = vec![0u8; constant.data_type.size_bytes()];
    constant
        .data_type
        .write_to_bytes(&mut bytes, 0, raw_value, def.endianness);
    cache.write_bytes(constant.page, constant.offset, &bytes);
}

impl Backend {
    /// Reset every constant to its default; one entry in the change history.
    pub async fn reset_tune_to_defaults(&self) -> BackendResult<u32> {
        use libretune_core::tune::history::Source;
        self.record_history(Source::You).await;
        let reset = self.reset_tune_to_defaults_inner().await;
        self.record_history_as(Source::Reset, "Defaults".into())
            .await;
        reset
    }

    /// Reset all tune values to their INI-defined defaults
    async fn reset_tune_to_defaults_inner(&self) -> BackendResult<u32> {
        let def_guard = self.definition.lock().await;
        let mut cache_guard = self.tune_cache.lock().await;
        let mut tune_guard = self.current_tune.lock().await;

        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cache = cache_guard.as_mut().ok_or("Tune cache not loaded")?;
        let tune = tune_guard.as_mut().ok_or("No tune loaded")?;

        let mut reset_count = 0u32;
        let mut skipped_no_default = 0usize;

        // Reset each constant to its default value
        for (name, constant) in &def.constants {
            // Skip arrays - they don't have simple defaults
            if !matches!(constant.shape, libretune_core::ini::Shape::Scalar) {
                continue;
            }

            // Only reset constants the INI actually declares a default for.
            // Falling back to `constant.min` turned "reset to defaults" into
            // "reset to minimum" for the ~68% of constants with no [Defaults]
            // entry — observed live: reqFuel 12.5 -> 0, nCylinders -> "INVALID",
            // reported as a successful reset of 730 constants.
            let Some(&default_value) = def.default_values.get(name) else {
                skipped_no_default += 1;
                continue;
            };

            // Update PC variable locally
            if constant.is_pc_variable {
                cache.local_values.insert(name.clone(), default_value);
                tune.keep_pc_variable(
                    name,
                    crate::tune_apply::named_value(constant, default_value),
                );
                reset_count += 1;
                continue;
            }

            // Update ECU constant in cache and tune file
            // Convert display value to raw value for storage
            let raw_value = constant.display_to_raw(default_value);

            // Update tune file
            tune.constants.insert(
                name.to_string(),
                crate::tune_apply::named_value(constant, default_value),
            );

            write_scalar(cache, def, constant, raw_value, default_value);
            reset_count += 1;
        }

        if skipped_no_default > 0 {
            tracing::info!(
                "reset_tune_to_defaults: {} constants reset; {} skipped (no [Defaults] entry)",
                reset_count,
                skipped_no_default
            );
        }
        if reset_count > 0 {
            *self.tune_modified.lock().await = true;
        }
        Ok(reset_count)
    }

    /// Export tune data to CSV file
    pub async fn export_tune_as_csv(&self, path: String) -> BackendResult<u32> {
        let def_guard = self.definition.lock().await;
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;

        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let mut csv_lines = Vec::new();
        csv_lines.push(
            "Name,Page,Offset,Shape,Value,Units,Min,Max,Scale,Translate,DataType,IsPcVariable"
                .to_string(),
        );

        let mut export_count = 0u32;

        // Export all constants
        for (name, constant) in &def.constants {
            // Get the current value(s)
            let value_str = if constant.data_type == DataType::String {
                // String constant — read raw bytes from cache/tune
                let str_len = constant.size_bytes();
                let raw = if let Some(cache) = cache_guard.as_ref() {
                    cache
                        .read_bytes(constant.page, constant.offset, str_len as u16)
                        .map(|b| b.to_vec())
                } else {
                    None
                };
                let raw = raw.or_else(|| {
                    tune_guard.as_ref().and_then(|tune| {
                        tune.pages.get(&constant.page).and_then(|page_data| {
                            let start = constant.offset as usize;
                            let end = start + str_len;
                            if end <= page_data.len() {
                                Some(page_data[start..end].to_vec())
                            } else {
                                None
                            }
                        })
                    })
                });
                if let Some(bytes) = raw {
                    // Trim null padding
                    let s = String::from_utf8_lossy(&bytes);
                    let trimmed = s.trim_end_matches('\0');
                    format!("\"{}\"", trimmed.replace('"', "\"\""))
                } else {
                    "\"\"".to_string()
                }
            } else if matches!(constant.shape, libretune_core::ini::Shape::Scalar) {
                // Scalar constant
                let value = read_constant_from_cache_or_tune(
                    name,
                    constant,
                    def.endianness,
                    tune_guard.as_ref(),
                    cache_guard.as_ref(),
                );
                format!("{}", value)
            } else {
                // Array constant — read all elements
                let elem_size = constant.data_type.size_bytes();
                let elem_count = constant.shape.element_count();
                let mut values = Vec::with_capacity(elem_count);

                for idx in 0..elem_count {
                    let offset = constant.offset + (idx * elem_size) as u16;
                    let raw_bytes = if let Some(cache) = cache_guard.as_ref() {
                        cache
                            .read_bytes(constant.page, offset, elem_size as u16)
                            .map(|b| b.to_vec())
                    } else {
                        None
                    };
                    let raw_bytes = raw_bytes.or_else(|| {
                        tune_guard.as_ref().and_then(|tune| {
                            tune.pages.get(&constant.page).and_then(|page_data| {
                                let start = offset as usize;
                                let end = start + elem_size;
                                if end <= page_data.len() {
                                    Some(page_data[start..end].to_vec())
                                } else {
                                    None
                                }
                            })
                        })
                    });
                    let raw_val = if let Some(bytes) = raw_bytes {
                        constant
                            .data_type
                            .read_from_bytes(&bytes, 0, def.endianness)
                            .unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let display_val = constant.raw_to_display(raw_val);
                    values.push(format!("{}", display_val));
                }
                format!("\"[{}]\"", values.join(","))
            };

            let shape_str = match &constant.shape {
                libretune_core::ini::Shape::Scalar => "scalar".to_string(),
                libretune_core::ini::Shape::Array1D(n) => format!("[{}]", n),
                libretune_core::ini::Shape::Array2D { rows, cols } => {
                    format!("[{}x{}]", rows, cols)
                }
            };

            // Escape name and units for CSV (in case they contain commas)
            let escaped_name = if name.contains(',') || name.contains('"') {
                format!("\"{}\"", name.replace('"', "\"\""))
            } else {
                name.clone()
            };
            let escaped_units = if constant.units.contains(',') || constant.units.contains('"') {
                format!("\"{}\"", constant.units.replace('"', "\"\""))
            } else {
                constant.units.clone()
            };

            let data_type_str = format!("{:?}", constant.data_type);

            csv_lines.push(format!(
                "{},{},{},{},{},{},{},{},{},{},{},{}",
                escaped_name,
                constant.page,
                constant.offset,
                shape_str,
                value_str,
                escaped_units,
                constant.min,
                constant.max,
                constant.scale,
                constant.translate,
                data_type_str,
                constant.is_pc_variable
            ));
            export_count += 1;
        }

        // Write to file
        let csv_content = csv_lines.join("\n");
        std::fs::write(&path, csv_content)
            .map_err(|e| format!("Failed to write CSV file: {}", e))?;

        Ok(export_count)
    }

    /// Import tune data from CSV file
    pub async fn import_tune_from_csv(&self, path: String) -> BackendResult<u32> {
        let def_guard = self.definition.lock().await;
        let mut cache_guard = self.tune_cache.lock().await;
        let mut tune_guard = self.current_tune.lock().await;

        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cache = cache_guard.as_mut().ok_or("Tune cache not loaded")?;
        let tune = tune_guard.as_mut().ok_or("No tune loaded")?;

        // Read CSV file
        let csv_content = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read CSV file: {}", e))?;

        let mut import_count = 0u32;
        let mut errors = Vec::new();

        for (line_num, line) in csv_content.lines().enumerate() {
            // Skip header
            if line_num == 0 && (line.starts_with("Name,") || line.starts_with("\"Name\"")) {
                continue;
            }

            // Skip empty lines
            if line.trim().is_empty() {
                continue;
            }

            // Parse CSV line (simple parser - handles basic quoting)
            let fields: Vec<&str> = parse_csv_line(line);

            // Support both old format (11 cols: Name,Page,Offset,Value,...)
            // and new format (12 cols: Name,Page,Offset,Shape,Value,...)
            let (name, value_field) = if fields.len() >= 12 {
                // New format with Shape column
                (fields[0].trim(), fields[4].trim())
            } else if fields.len() >= 4 {
                // Legacy format without Shape column
                (fields[0].trim(), fields[3].trim())
            } else {
                errors.push(format!("Line {}: too few fields", line_num + 1));
                continue;
            };

            // Find constant in definition
            let constant = match def.constants.get(name) {
                Some(c) => c,
                None => {
                    // Constant not found - skip silently (might be from different INI)
                    continue;
                }
            };

            // Handle string constants
            if constant.data_type == DataType::String {
                let str_val = value_field
                    .trim_start_matches('"')
                    .trim_end_matches('"')
                    .replace("\"\"", "\"");
                let max_len = constant.size_bytes();
                let mut raw_data = vec![0u8; max_len];
                let copy_len = str_val.len().min(max_len);
                raw_data[..copy_len].copy_from_slice(&str_val.as_bytes()[..copy_len]);
                cache.write_bytes(constant.page, constant.offset, &raw_data);
                tune.constants
                    .insert(name.to_string(), TuneValue::String(str_val));
                import_count += 1;
                continue;
            }

            // Handle array constants (value looks like "[1.0,2.0,3.0]")
            if !matches!(constant.shape, libretune_core::ini::Shape::Scalar) {
                let array_str = value_field
                    .trim_start_matches('"')
                    .trim_end_matches('"')
                    .trim_start_matches('[')
                    .trim_end_matches(']');

                let elem_size = constant.data_type.size_bytes();
                let elem_count = constant.shape.element_count();
                let values: Vec<f64> = array_str
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f64>().ok())
                    .collect();

                let parse_count = values.len().min(elem_count);
                for (idx, &display_val) in values.iter().take(parse_count).enumerate() {
                    let clamped = display_val.clamp(constant.min, constant.max);
                    let raw_val = constant.display_to_raw(clamped);
                    let offset = constant.offset + (idx * elem_size) as u16;
                    let mut bytes = vec![0u8; elem_size];
                    constant
                        .data_type
                        .write_to_bytes(&mut bytes, 0, raw_val, def.endianness);
                    cache.write_bytes(constant.page, offset, &bytes);
                }

                tune.constants.insert(
                    name.to_string(),
                    TuneValue::Array(truncate_imported_array(values, elem_count)),
                );
                import_count += 1;
                continue;
            }

            // Scalar constant
            let value: f64 = match value_field.parse() {
                Ok(v) => v,
                Err(_) => {
                    errors.push(format!(
                        "Line {}: invalid value '{}'",
                        line_num + 1,
                        value_field
                    ));
                    continue;
                }
            };

            // Find constant in definition
            let constant = match def.constants.get(name) {
                Some(c) => c,
                None => {
                    // Constant not found - skip silently (might be from different INI)
                    continue;
                }
            };

            // Validate value is within bounds
            let clamped_value = value.clamp(constant.min, constant.max);
            if (clamped_value - value).abs() > 0.0001 {
                errors.push(format!(
                    "Line {}: value {} clamped to {} (range {}-{})",
                    line_num + 1,
                    value,
                    clamped_value,
                    constant.min,
                    constant.max
                ));
            }

            // Update PC variable locally
            if constant.is_pc_variable {
                cache.local_values.insert(name.to_string(), clamped_value);
                tune.keep_pc_variable(
                    name,
                    crate::tune_apply::named_value(constant, clamped_value),
                );
                import_count += 1;
                continue;
            }

            // Update ECU constant
            let raw_value = constant.display_to_raw(clamped_value);
            tune.constants.insert(
                name.to_string(),
                crate::tune_apply::named_value(constant, clamped_value),
            );

            write_scalar(cache, def, constant, raw_value, clamped_value);
            import_count += 1;
        }

        // Log errors if any
        if !errors.is_empty() {
            eprintln!("[CSV Import] {} warnings/errors:", errors.len());
            for err in errors.iter().take(10) {
                eprintln!("  {}", err);
            }
            if errors.len() > 10 {
                eprintln!("  ... and {} more", errors.len() - 10);
            }
        }

        if import_count > 0 {
            *self.tune_modified.lock().await = true;
        }
        Ok(import_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_csv_line_splits_ascii_fields() {
        let fields = parse_csv_line("foo,1,2,bar");
        assert_eq!(fields, vec!["foo", "1", "2", "bar"]);
    }

    #[test]
    fn parse_csv_line_handles_quoted_fields_with_commas() {
        let fields = parse_csv_line(r#"name,"[1,2,3]",units"#);
        assert_eq!(fields, vec!["name", "[1,2,3]", "units"]);
    }

    #[test]
    fn parse_csv_line_does_not_panic_on_multibyte_utf8_before_delimiter() {
        // Regression test: demo.ini ships constants with units like "gear N°"
        // (e.g. torqueReductionCutGearBins). Exporting a tune with such a
        // constant, then re-importing that CSV, used to panic because the
        // old parser mixed a char-index loop counter with byte-index string
        // slicing — any multi-byte UTF-8 char before a comma corrupted the
        // byte offset used to slice the &str.
        let fields = parse_csv_line(
            "torqueReductionCutGearBins,21,58,[2],\"[1,2]\",gear N°,0,20,1,0,S08,false",
        );
        assert_eq!(fields[0], "torqueReductionCutGearBins");
        assert_eq!(fields[5], "gear N°");
        assert_eq!(fields[11], "false");
    }

    #[test]
    fn parse_csv_line_handles_multibyte_utf8_immediately_before_delimiter() {
        // Delimiter directly follows the multi-byte char (no ASCII buffer),
        // which is the tightest case for a char/byte index mismatch to panic.
        let fields = parse_csv_line("N°,next");
        assert_eq!(fields, vec!["N°", "next"]);
    }

    #[test]
    fn truncate_imported_array_leaves_undersized_arrays_untouched() {
        assert_eq!(truncate_imported_array(vec![1.0, 2.0], 4), vec![1.0, 2.0]);
    }

    #[test]
    fn truncate_imported_array_truncates_oversized_arrays_to_elem_count() {
        // A CSV hand-edited (or from a mismatched INI) to have more values
        // than the constant's defined shape must not leave tune.constants
        // holding an array longer than what was actually written to cache.
        assert_eq!(
            truncate_imported_array(vec![1.0, 2.0, 3.0, 4.0, 5.0], 3),
            vec![1.0, 2.0, 3.0]
        );
    }

    use crate::test_fixtures::{parse, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    /// A scalar, a bits field sharing its byte with other settings, an array,
    /// a 16-bit scalar and a PC variable, with defaults for some of them.
    const CSV_INI: &str = r#"
[MegaTune]
signature = "csv test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
veRow = array, U08, 2, [4], "%", 1, 0, 0, 255, 0
mapMax = scalar, U16, 6, "kPa", 1, 0, 0, 1000, 0

[PcVariables]
rpmwarn = scalar, U16, "rpm", 1, 0, 0, 30000, 0

[Defaults]
defaultValue = reqFuel, 10.5
defaultValue = mapMax, 260
defaultValue = rpmwarn, 7000
defaultValue = nCylinders, 5
"#;

    /// reqFuel 12.0, nCylinders "4" with 0xA0 in the byte's other bits,
    /// veRow 10-40, mapMax 300.
    fn image() -> Vec<u8> {
        let mut page = vec![0u8; 16];
        page[0] = 120;
        page[1] = 0xA3;
        page[2..6].copy_from_slice(&[10, 20, 30, 40]);
        page[6..8].copy_from_slice(&300u16.to_le_bytes());
        page
    }

    async fn csv_session() -> Backend {
        let session = Backend::for_test();
        let def = parse(CSV_INI);
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, image());
        cache.local_values.insert("rpmwarn".into(), 6500.0);
        let mut tune = TuneFile::new(def.signature.clone());
        tune.pages.insert(0, image());
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    async fn page(session: &Backend) -> Vec<u8> {
        let cache = session.tune_cache.lock().await;
        cache.as_ref().unwrap().get_page(0).unwrap().to_vec()
    }

    #[tokio::test]
    async fn an_exported_tune_imports_back_to_the_same_bytes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = csv_session().await;
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("tune.csv").to_string_lossy().into_owned();

        assert_eq!(session.export_tune_as_csv(csv.clone()).await.unwrap(), 5);
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.starts_with("Name,Page,Offset,Shape,Value,"), "{text}");
        assert!(text.contains("veRow,0,2,[4],\"[10,20,30,40]\""), "{text}");

        // Scramble the page, then import.
        {
            let mut cache = session.tune_cache.lock().await;
            cache.as_mut().unwrap().load_page(0, vec![0x55; 16]);
        }
        assert!(!*session.tune_modified.lock().await);
        assert_eq!(session.import_tune_from_csv(csv).await.unwrap(), 5);
        assert!(*session.tune_modified.lock().await, "an import is unsaved");

        let bytes = page(&session).await;
        assert_eq!(bytes[0], 120);
        assert_eq!(bytes[1], 0x53); // nCylinders back in its own bits; 0x50 is the scramble
        assert_eq!(&bytes[2..8], &image()[2..8]);
        assert_eq!(&bytes[8..], &[0x55; 8]); // no constant there: untouched
        let tune = session.current_tune.lock().await;
        let tune = tune.as_ref().unwrap();
        assert!(
            matches!(tune.constants.get("reqFuel"), Some(TuneValue::Scalar(v)) if (v - 12.0).abs() < 1e-9)
        );
        assert!(
            matches!(tune.constants.get("veRow"), Some(TuneValue::Array(v)) if v == &[10.0, 20.0, 30.0, 40.0])
        );
    }

    #[tokio::test]
    async fn an_import_clamps_out_of_range_values_and_skips_unknown_names() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = csv_session().await;
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("in.csv");
        // Legacy 4-column rows: Name,Page,Offset,Value.
        std::fs::write(
            &csv,
            "Name,Page,Offset,Value\nreqFuel,0,0,99\nmapMax,0,6,abc\nnotHere,0,0,1\n\nrpmwarn,0,0,8000\n",
        )
        .unwrap();

        let imported = session
            .import_tune_from_csv(csv.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(imported, 2); // reqFuel (clamped) and rpmwarn
        let bytes = page(&session).await;
        assert_eq!(bytes[0], 255); // 25.5 ms, the INI's max
        assert_eq!(&bytes[6..8], &300u16.to_le_bytes()); // the bad value left it alone
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().local_values.get("rpmwarn"),
            Some(&8000.0)
        );
    }

    #[tokio::test]
    async fn reset_uses_only_the_declared_defaults() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = csv_session().await;

        assert!(!*session.tune_modified.lock().await);
        assert_eq!(session.reset_tune_to_defaults().await.unwrap(), 4);
        assert!(*session.tune_modified.lock().await, "a reset is unsaved");

        let bytes = page(&session).await;
        assert_eq!(bytes[0], 105); // 10.5 ms
        assert_eq!(&bytes[6..8], &260u16.to_le_bytes()); // little-endian, as declared
        assert_eq!(bytes[2..6], [10, 20, 30, 40]); // arrays have no default
                                                   // nCylinders "6" (bit value 5) in its own bits; 0xA0 is other settings.
        assert_eq!(bytes[1], 0xA5);
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().local_values.get("rpmwarn"),
            Some(&7000.0)
        );
    }

    /// The import used to write a bits value as the whole byte, wiping the
    /// other settings packed into it.
    #[tokio::test]
    async fn an_import_writes_a_bits_field_into_its_own_bits() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = csv_session().await;
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("in.csv");
        std::fs::write(&csv, "Name,Page,Offset,Value\nnCylinders,0,1,5\n").unwrap();

        session
            .import_tune_from_csv(csv.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(page(&session).await[1], 0xA5);
    }

    #[tokio::test]
    async fn csv_commands_need_a_loaded_tune() {
        let session = Backend::for_test();
        assert!(session.reset_tune_to_defaults().await.is_err());
        assert!(session.export_tune_as_csv("x.csv".into()).await.is_err());
        assert!(session.import_tune_from_csv("x.csv".into()).await.is_err());
    }
}
