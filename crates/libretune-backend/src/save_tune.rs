//! save_tune and save_tune_as commands (extracted from lib.rs).
//!
//! # crate::Backend lock order
//!
//! `definition` -> `tune_cache` -> `current_tune` -> `current_tune_path` ->
//! `current_project`
//!
//! This is the canonical order for the tune-save/tune-load pair. It extends the
//! `definition` -> `current_project` rule `project_mgmt.rs` documents, and it is
//! what `use_project_tune` (`tune_misc.rs`) and `load_tune` must respect too:
//! `save_tune` used to hold `current_tune_path` while waiting for
//! `current_project` while `load_tune` held `current_project` and then waited on
//! `current_tune_path`, closing an AB-BA cycle across a blocking disk write.
//! `tokio::Mutex` is FIFO-fair, so neither side would have yielded.
//!
//! Belt and braces on this side: `save_tune` now clones out of
//! `current_tune_path` and releases it immediately, so it never holds that lock
//! while waiting for anything, and it drops every guard before the blocking
//! `TuneFile::save` runs on a `spawn_blocking` worker.

use crate::{Backend, BackendResult};
use std::path::PathBuf;

/// Copy the cache (the tune as it is now, every edit included) into `tune`:
/// its pages, and each constant decoded by name. Saving does this first; so
/// does comparing the open tune with a file. Returns how many constants it
/// wrote.
pub(crate) fn copy_cache_into_tune(
    tune: &mut libretune_core::tune::TuneFile,
    cache: &libretune_core::tune::TuneCache,
    def: &libretune_core::ini::EcuDefinition,
) -> usize {
    // Copy all pages from cache to tune file
    for page_num in 0..def.n_pages {
        if let Some(page_data) = cache.get_page(page_num) {
            tune.pages.insert(page_num, page_data.to_vec());
        }
    }

    // Read constants from cache and add to tune file
    use libretune_core::tune::TuneValue;
    let mut constants_saved = 0;

    for (name, constant) in &def.constants {
        // Skip PC variables - they're stored separately
        if constant.is_pc_variable {
            // Get PC variable from local_values
            if let Some(value) = cache.local_values.get(name) {
                tune.set_constant_with_page(name.clone(), TuneValue::Scalar(*value), constant.page);
                constants_saved += 1;
            }
            continue;
        }

        // Handle bits constants specially - they have zero size_bytes() but we need to read them
        if constant.data_type == libretune_core::ini::DataType::Bits {
            // Read the byte(s) containing the bits
            let byte_offset = (constant.bit_position.unwrap_or(0) / 8) as u16;
            let bit_in_byte = constant.bit_position.unwrap_or(0) % 8;
            let bit_size = constant.bit_size.unwrap_or(0);
            let bytes_needed = (bit_in_byte + bit_size).div_ceil(8).max(1) as u16;

            if let Some(bytes) =
                cache.read_bytes(constant.page, constant.offset + byte_offset, bytes_needed)
            {
                // Extract the bit value
                let mut bit_val: u32 = 0;
                let mut bits_remaining = bit_size;
                let mut current_bit = bit_in_byte;

                for byte in bytes.iter().take(bytes_needed as usize) {
                    let bits_in_this_byte = bits_remaining.min(8 - current_bit);
                    // Safe shift: ensure we don't shift by 8 or more
                    let mask = if bits_in_this_byte == 0 {
                        0
                    } else if bits_in_this_byte == 8 && current_bit == 0 {
                        // All bits in this byte
                        0xFFu8
                    } else {
                        // bits_in_this_byte is guaranteed to be < 8 here
                        let base_mask = (1u8 << bits_in_this_byte.min(7)) - 1;
                        base_mask << current_bit
                    };
                    let extracted = ((*byte & mask) >> current_bit) as u32;
                    bit_val |= extracted << (bit_size - bits_remaining);

                    bits_remaining = bits_remaining.saturating_sub(bits_in_this_byte);
                    if bits_remaining == 0 {
                        break;
                    }
                    current_bit = 0;
                }

                // Label, or the number itself where the slot has no usable
                // label, so it reads back as the same value (as registered TS writes it).
                tune.set_constant_with_page(
                    name.clone(),
                    TuneValue::String(constant.bit_label_for_value(bit_val)),
                    constant.page,
                );
                constants_saved += 1;
            }
            continue;
        }

        // Skip constants with zero size
        let length = constant.size_bytes() as u16;
        if length == 0 {
            continue;
        }

        // Read constant from cache
        let page_state = cache.page_state(constant.page);
        let page_size = cache.page_size(constant.page);
        let page_data_opt = cache.get_page(constant.page);
        let page_data_len = page_data_opt.map(|p| p.len()).unwrap_or(0);

        if name == "veTable" || name == "veRpmBins" || name == "veLoadBins" {
            eprintln!("[DEBUG] save_tune: Attempting to save '{}' - page={}, offset={}, len={}, page_state={:?}, page_size={:?}, page_data_len={}", 
                name, constant.page, constant.offset, length, page_state, page_size, page_data_len);
        }

        if let Some(raw_data) = cache.read_bytes(constant.page, constant.offset, length) {
            let element_count = constant.shape.element_count();
            let element_size = constant.data_type.size_bytes();

            // Strings are bytes, not numbers, and must not go through the
            // numeric loop below: DataType::String reports a size of 0 and
            // read_from_bytes returns None for it, so every element read
            // failed and was padded to 0.0 - overwriting the string in the
            // tune with an array of zeros, on every save. The Speeduino
            // 202501 INI declares 24 of these (the CAN AUX input aliases).
            // Decoded the same way constants_read and csv_io already do.
            if constant.data_type == libretune_core::ini::DataType::String {
                let text = String::from_utf8_lossy(raw_data)
                    .trim_end_matches('\0')
                    .to_string();
                tune.set_constant_with_page(name.clone(), TuneValue::String(text), constant.page);
                constants_saved += 1;
                continue;
            }

            // A numeric element cannot fail to decode here - `length` is
            // `size_bytes()`, which is `element_size * element_count` for
            // every numeric type - so this refuses rather than padding to
            // 0.0. Padding was how the string case above went unnoticed.
            let mut values = Vec::with_capacity(element_count);
            let mut undecodable = None;
            for i in 0..element_count {
                let offset = i * element_size;
                match constant
                    .data_type
                    .read_from_bytes(raw_data, offset, def.endianness)
                {
                    Some(raw_val) => values.push(constant.raw_to_display(raw_val)),
                    None => {
                        undecodable = Some(i);
                        break;
                    }
                }
            }
            if let Some(i) = undecodable {
                eprintln!(
                    "[WARN] save_tune: element {i} of {element_count} in '{name}' would                          not decode; leaving the tune's existing value rather than writing                          zeros over it"
                );
                continue;
            }

            // Convert to TuneValue format
            let tune_value = if element_count == 1 {
                TuneValue::Scalar(values[0])
            } else {
                TuneValue::Array(values)
            };

            tune.set_constant_with_page(name.clone(), tune_value, constant.page);
            constants_saved += 1;

            if name == "veTable" || name == "veRpmBins" || name == "veLoadBins" {
                eprintln!(
                    "[DEBUG] save_tune: ✓ Saved '{}' - {} elements",
                    name, element_count
                );
            }
        } else if name == "veTable" || name == "veRpmBins" || name == "veLoadBins" {
            eprintln!("[DEBUG] save_tune: ✗ Failed to read '{}' from cache - page_state={:?}, page_size={:?}, page_data_len={}, required_offset={}", 
                name, page_state, page_size, page_data_len, constant.offset as usize + length as usize);
        }
    }

    eprintln!(
        "[DEBUG] save_tune: Saved {} constants from cache to tune file",
        constants_saved
    );
    constants_saved
}

/// Bring `tune` up to date with the cache, and with the definition it is now
/// a tune for: its metadata and list of constants.
///
/// A tune still waiting to be brought over from other firmware (see
/// [`crate::carry_over`]) stays that firmware's. Its values are updated, but
/// a setting it has no value for gets none: that one is the ECU's to say.
pub(crate) fn write_down(
    tune: &mut libretune_core::tune::TuneFile,
    cache: Option<&libretune_core::tune::TuneCache>,
    def: &libretune_core::ini::EcuDefinition,
    ini_name: &str,
) {
    let had: std::collections::HashSet<String> = tune.constants.keys().cloned().collect();
    if let Some(cache) = cache {
        copy_cache_into_tune(tune, cache, def);
    }
    if tune.signature.trim().is_empty() {
        tune.signature = def.signature.clone();
    }
    if crate::carry_over::is_for(def, tune) {
        tune.ini_metadata = Some(def.generate_ini_metadata(ini_name));
        tune.constant_manifest = Some(def.generate_constant_manifest());
        return;
    }
    tune.constants.retain(|name, _| had.contains(name));
    // The values it does have are this definition's now, edits included.
    for entry in tune.constant_manifest.iter_mut().flatten() {
        if let (true, Some(c)) = (had.contains(&entry.name), def.constants.get(&entry.name)) {
            entry.data_type = format!("{:?}", c.data_type);
        }
    }
}

/// The body of [`save_tune`], apart so the lock order above is
/// unit-testable.
pub async fn save_tune_inner(
    state: &crate::Backend,
    path: Option<String>,
) -> Result<String, String> {
    // Lock order: see the module comment.
    let def_guard = state.definition.lock().await;
    let cache_guard = state.tune_cache.lock().await;
    let mut tune_guard = state.current_tune.lock().await;
    // Cloned and released rather than held: nothing below reads it again, and
    // holding it across the `current_project` acquire is half of the AB-BA
    // cycle against `load_tune`.
    let existing_path = state.current_tune_path.lock().await.as_ref().cloned();

    let tune = tune_guard.as_mut().ok_or("No tune loaded")?;
    let def = def_guard.as_ref().ok_or("Definition not loaded")?;

    // Write TuneCache data to TuneFile before saving (ensures offline changes
    // are saved), with the INI metadata that later tells which firmware
    // version the tune was made for.
    let ini_name = state
        .current_project
        .lock()
        .await
        .as_ref()
        .map(|p| p.config.ecu_definition.clone())
        .unwrap_or_else(|| "unknown.ini".to_string());
    write_down(tune, cache_guard.as_ref(), def, &ini_name);

    // Update modified timestamp
    tune.touch();

    // Use provided path, or current path, or generate default
    let save_path = if let Some(p) = path {
        PathBuf::from(p)
    } else if let Some(p) = existing_path {
        p
    } else {
        // Generate default path in projects directory
        let filename = format!("{}.msq", tune.signature.replace(' ', "_"));
        state.projects_dir().join(filename)
    };

    // Everything the write needs is now decided. Hand the finished tune to a
    // blocking worker and release every crate::Backend guard first: `create_dir_all`
    // plus `TuneFile::save` is real disk I/O, and the realtime stream takes
    // `current_tune` (and the whole string context takes `definition`,
    // `current_tune` and `current_project`) on a 50 ms deadline.
    let mut tune_to_write = tune.clone();
    if !crate::carry_over::is_for(def, tune) {
        // The images are of this firmware's pages, the tune is another's.
        tune_to_write.pages.clear();
    }
    let saved = tune_to_write.clone();
    drop(tune_guard);
    drop(cache_guard);
    drop(def_guard);

    let write_path = save_path.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        if let Some(parent) = write_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory: {}", e))?;
        }
        tune_to_write
            .save(&write_path)
            .map_err(|e| format!("Failed to save tune: {}", e))
    })
    .await
    .map_err(|e| format!("Tune save task failed: {}", e))??;

    *state.current_tune_path.lock().await = Some(save_path.clone());
    *state.tune_modified.lock().await = false;
    keep_project_copy(state, &save_path, saved).await;

    Ok(save_path.to_string_lossy().to_string())
}

/// A tune saved to the open project's tune file becomes the project's copy
/// too. Closing the project writes that copy (`Project::close`), so a stale
/// one would put back the tune as it was when the project opened.
pub(crate) async fn keep_project_copy(
    state: &crate::Backend,
    saved_to: &std::path::Path,
    tune: libretune_core::tune::TuneFile,
) {
    let mut project = state.current_project.lock().await;
    if let Some(project) = project.as_mut() {
        if project.current_tune_path() == saved_to {
            project.current_tune = Some(tune);
        }
    }
}

impl Backend {
    pub async fn save_tune(&self, path: Option<String>) -> BackendResult<String> {
        Ok(save_tune_inner(self, path).await?)
    }

    /// Saves the current tune to a specified path.
    ///
    /// Wrapper around save_tune with a required path argument.
    ///
    /// # Arguments
    /// * `path` - File path for saving the tune
    ///
    /// Returns: The path where the tune was saved
    pub async fn save_tune_as(&self, path: String) -> BackendResult<String> {
        self.save_tune(Some(path)).await
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{parse, sample_tune, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    /// With no path given and none known, the tune goes to the host's
    /// projects folder, as every other project path the backend makes does.
    #[tokio::test]
    async fn an_unnamed_tune_is_saved_in_the_hosts_projects_folder() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let def = parse(TEST_INI);
        *session.current_tune.lock().await = Some(sample_tune(&def, None));
        *session.definition.lock().await = Some(def);

        let saved = session.save_tune(None).await.unwrap();

        let expected = session.projects_dir().join("loader_test_1.msq");
        assert_eq!(saved, expected.to_string_lossy());
        assert!(expected.exists());
        assert_eq!(*session.current_tune_path.lock().await, Some(expected));
    }

    /// `load_tune` takes `current_project`, then `current_tune_path`; saving
    /// must not hold the path while it waits for the project, or the two
    /// deadlock.
    #[tokio::test]
    async fn saving_lets_go_of_the_tunes_path_before_taking_the_project() {
        use std::time::Duration;
        let _symbols = INI_SYMBOLS.lock().await;
        let session = std::sync::Arc::new(Backend::for_test());
        let def = parse(TEST_INI);
        *session.current_tune.lock().await = Some(sample_tune(&def, None));
        *session.definition.lock().await = Some(def);
        let target = session.app_data_dir().join("saved.msq");

        let project = session.current_project.lock().await;
        let s = session.clone();
        let path = target.to_string_lossy().into_owned();
        let saver = tokio::spawn(async move { s.save_tune(Some(path)).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!saver.is_finished(), "it waits for the project");
        assert!(session.current_tune_path.try_lock().is_ok());

        drop(project);
        tokio::time::timeout(Duration::from_secs(5), saver)
            .await
            .expect("saving did not finish")
            .unwrap()
            .unwrap();
        assert!(target.is_file());
    }

    /// TEST_INI with a string constant after veRow.
    fn ini_with_string() -> String {
        TEST_INI.replace(
            "veRow = array, U08, 2, [4], \"%\", 1, 0, 0, 255, 0\n",
            "veRow = array, U08, 2, [4], \"%\", 1, 0, 0, 255, 0\nboardName = string, ASCII, 6, 8\n",
        )
    }

    /// A session with `ini` loaded and `tune` applied, as after a load.
    async fn loaded(ini: &str, tune: TuneFile) -> Backend {
        let session = Backend::for_test();
        let def = parse(ini);
        let mut cache = TuneCache::from_definition(&def);
        crate::tune_apply::load_msq_pages_into_cache(&mut cache, &tune);
        crate::tune_apply::apply_tune_to_cache(&mut cache, &def, &tune);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        *session.definition.lock().await = Some(def);
        session
    }

    /// What is in the cache is what gets saved: values edited offline, bits
    /// as their labels, PC variables, strings as text, and the page image.
    #[tokio::test]
    async fn saving_writes_the_cache_into_a_readable_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let ini = ini_with_string();
        let mut tune = sample_tune(&parse(&ini), Some(16));
        tune.pages.get_mut(&0).unwrap()[6..14].copy_from_slice(b"Proteus\0");
        let session = loaded(&ini, tune).await;
        // An offline edit: reqFuel 15.0 (raw 150), and a PC variable.
        {
            let mut cache = session.tune_cache.lock().await;
            let cache = cache.as_mut().unwrap();
            assert!(cache.write_bytes(0, 0, &[150]));
            cache.local_values.insert("rpmwarn".into(), 7000.0);
        }
        *session.tune_modified.lock().await = true;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("sub").join("saved.msq");

        let saved = session
            .save_tune_as(out.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(saved, out.to_string_lossy());
        let back = TuneFile::load(&out).unwrap();
        let get = |n: &str| back.constants.get(n).cloned();
        assert!(matches!(get("reqFuel"), Some(TuneValue::Scalar(v)) if (v - 15.0).abs() < 1e-9));
        assert!(matches!(get("rpmwarn"), Some(TuneValue::Scalar(v)) if v == 7000.0));
        // 0xAA's low four bits are 10: the eleventh slot, past the labels.
        assert!(
            matches!(get("nCylinders"), Some(TuneValue::String(s)) if s == "10"),
            "{:?}",
            get("nCylinders")
        );
        assert!(matches!(get("veRow"), Some(TuneValue::Array(a)) if a == vec![170.0; 4]));
        assert!(
            matches!(get("boardName"), Some(TuneValue::String(s)) if s == "Proteus"),
            "{:?}",
            get("boardName")
        );
        assert_eq!(back.pages.get(&0).map(|p| p.len()), Some(16));
        assert!(
            back.constant_manifest.is_some(),
            "saved with the INI's manifest"
        );
        assert!(back.ini_metadata.is_some());
        assert_eq!(*session.current_tune_path.lock().await, Some(out));
        assert!(!*session.tune_modified.lock().await);
    }

    /// Without a path, the tune goes back where it came from.
    #[tokio::test]
    async fn saving_without_a_path_rewrites_the_current_file() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = loaded(TEST_INI, sample_tune(&parse(TEST_INI), Some(8))).await;
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("current.msq");
        *session.current_tune_path.lock().await = Some(current.clone());

        let saved = session.save_tune(None).await.unwrap();

        assert_eq!(saved, current.to_string_lossy());
        let back = TuneFile::load(&current).unwrap();
        assert!(
            matches!(back.constants.get("reqFuel"), Some(TuneValue::Scalar(v)) if (v - 12.0).abs() < 1e-9)
        );
    }

    #[tokio::test]
    async fn saving_needs_a_tune_and_an_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let err = session.save_tune(None).await.unwrap_err();
        assert_eq!(err.to_string(), "No tune loaded");

        *session.current_tune.lock().await = Some(TuneFile::new("loader test 1"));
        let err = session.save_tune(None).await.unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");
    }
}

#[cfg(test)]
mod string_constant_tests {
    use libretune_core::ini::{Constant, DataType, EcuDefinition, Endianness, Shape};
    use libretune_core::tune::{TuneCache, TuneValue};

    /// The decode save_tune performs for a string constant, isolated. The
    /// command itself needs crate::Backend, so this pins the behaviour that was
    /// wrong: DataType::String reports size 0 and read_from_bytes returns None
    /// for it, so the numeric loop padded every element to 0.0 and overwrote
    /// the string with an array of zeros on every save.
    fn decode(raw: &[u8]) -> String {
        String::from_utf8_lossy(raw)
            .trim_end_matches('\0')
            .to_string()
    }

    #[test]
    fn a_string_constant_decodes_to_its_text_not_zeros() {
        let mut def = EcuDefinition {
            page_sizes: vec![64],
            n_pages: 1,
            ..Default::default()
        };
        let c = Constant {
            name: "AUXin00Alias".to_string(),
            page: 0,
            offset: 0,
            data_type: DataType::String,
            shape: Shape::Array1D(20),
            ..Default::default()
        };
        def.constants.insert(c.name.clone(), c.clone());

        // "Boost" null-padded to the declared 20 bytes, as the ECU stores it.
        let mut page = b"Boost".to_vec();
        page.resize(64, 0);
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, page);

        let length = c.size_bytes() as u16;
        assert_eq!(length, 20, "a string's footprint is one byte per character");
        assert_eq!(
            c.data_type.size_bytes(),
            0,
            "while its element size is 0 - which is what broke the numeric loop"
        );

        let raw = cache.read_bytes(0, 0, length).expect("read");
        assert_eq!(decode(raw), "Boost");

        // What the old code produced instead.
        let old: Vec<f64> = (0..c.shape.element_count())
            .map(|i| {
                c.data_type
                    .read_from_bytes(raw, i * c.data_type.size_bytes(), Endianness::Big)
                    .map(|v| c.raw_to_display(v))
                    .unwrap_or(0.0)
            })
            .collect();
        assert_eq!(
            old,
            vec![0.0; 20],
            "the old path really did turn every string into zeros"
        );
        assert!(matches!(TuneValue::String(decode(raw)), TuneValue::String(s) if s == "Boost"));
    }
}
