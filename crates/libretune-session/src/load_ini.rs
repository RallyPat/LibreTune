//! load_ini command (extracted from lib.rs).

use crate::{Session, SessionResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::events::{DefinitionSummary, Event, TuneSource};
use crate::string_context::refresh_inc_table_paths;
use libretune_core::ini::EcuDefinition;
use libretune_core::realtime::Evaluator;
use libretune_core::tune::TuneCache;

impl Session {
    pub async fn load_ini(&self, path: String) -> SessionResult<()> {
        // Resolve path: absolute paths stay as-is, relative paths are resolved from definitions dir
        let full_path = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            self.definitions_dir().join(&path)
        };

        println!("Loading INI from: {:?}", full_path);

        // Seed the INI's conditional symbols from the project's own declaration
        // before parsing, because `#if CELSIUS` blocks are resolved during the
        // parse. TunerStudio writes them next to the INI in project.properties as
        // `ecuSettings=AFR|CELSIUS|...`, so the project states which units its
        // tune was built in and nothing has to be inferred from a UI preference.
        crate::settings::seed_symbols_from_project(&full_path, &self.load_settings());

        match EcuDefinition::from_file(full_path.to_string_lossy().as_ref()) {
            Ok(def) => {
                println!(
                    "Successfully loaded INI: {} ({} tables, {} pages)",
                    def.signature,
                    def.tables.len(),
                    def.n_pages
                );

                // Get current tune before updating definition (if any)
                let current_tune = {
                    let tune_guard = self.current_tune.lock().await;
                    tune_guard.as_ref().cloned()
                };

                // Update definition
                let mut def_clone = def.clone();
                let mut guard = self.definition.lock().await;
                *guard = Some(def);
                drop(guard);

                {
                    let project_path = self
                        .current_project
                        .lock()
                        .await
                        .as_ref()
                        .map(|p| p.path.clone());
                    refresh_inc_table_paths(
                        &self.inc_table_cache,
                        project_path.as_ref(),
                        Some(self.definitions_dir()),
                    );
                }

                // An in-progress recording's channels were resolved against the
                // OLD definition — stop it rather than silently mixing
                // incompatible data into the same log. See
                // stop_recording_on_definition_change for details.
                self.stop_recording_on_definition_change().await;
                // Same problem for a running realtime stream: its cached
                // output-channel layout/endianness would go stale. See
                // stop_streaming_on_definition_change for details.
                self.stop_streaming_on_definition_change().await;

                // Cache output channels to avoid repeated cloning in realtime streaming loop
                let mut channels_cache_guard = self.cached_output_channels.lock().await;
                *channels_cache_guard = Some(Arc::new(def_clone.output_channels.clone()));
                drop(channels_cache_guard);

                // Initialize Math Channel Evaluator
                let evaluator = Evaluator::new(&def_clone);
                let mut evaluator_guard = self.evaluator.lock().await;
                *evaluator_guard = Some(evaluator);
                drop(evaluator_guard);

                // Initialize TuneCache from new definition
                let cache = TuneCache::from_definition(&def_clone);
                let mut cache_guard = self.tune_cache.lock().await;
                *cache_guard = Some(cache);

                // Re-apply current tune to new cache if we have one
                if let Some(tune) = current_tune {
                    eprintln!("[DEBUG] load_ini: Re-applying tune data to new INI definition");
                    crate::tune_apply::load_msq_pages_into_cache(
                        cache_guard.as_mut().unwrap(),
                        &tune,
                    );
                    crate::tune_apply::resolve_scales_for_tune(
                        &mut def_clone,
                        Some(&tune),
                        cache_guard.as_ref(),
                    );
                    use libretune_core::tune::TuneValue;

                    let mut applied_count = 0;
                    let mut skipped_count = 0;

                    for (name, tune_value) in &tune.constants {
                        if let Some(constant) = def_clone.constants.get(name) {
                            // PC variables
                            if constant.is_pc_variable {
                                match tune_value {
                                    TuneValue::Scalar(v) => {
                                        cache_guard
                                            .as_mut()
                                            .unwrap()
                                            .local_values
                                            .insert(name.clone(), *v);
                                        applied_count += 1;
                                    }
                                    TuneValue::Array(arr) if !arr.is_empty() => {
                                        cache_guard
                                            .as_mut()
                                            .unwrap()
                                            .local_values
                                            .insert(name.clone(), arr[0]);
                                        applied_count += 1;
                                    }
                                    _ => {
                                        skipped_count += 1;
                                    }
                                }
                                continue;
                            }

                            // Handle bits constants specially (they're packed, size_bytes() == 0)
                            if constant.data_type == libretune_core::ini::DataType::Bits {
                                let cache = cache_guard.as_mut().unwrap();
                                // Bits constants: read current byte(s), modify the bits, write back
                                let bit_pos = constant.bit_position.unwrap_or(0);
                                let bit_size = constant.bit_size.unwrap_or(1);

                                // Calculate which byte(s) contain the bits
                                let byte_offset = (bit_pos / 8) as u16;
                                let bit_in_byte = bit_pos % 8;

                                // Calculate how many bytes we need
                                let bits_remaining_after_first_byte =
                                    bit_size.saturating_sub(8 - bit_in_byte);
                                let bytes_needed = if bits_remaining_after_first_byte > 0 {
                                    1 + bits_remaining_after_first_byte.div_ceil(8)
                                } else {
                                    1
                                };
                                let bytes_needed_usize = bytes_needed as usize;

                                // Read current byte(s) value (or 0 if not present)
                                let read_offset = constant.offset + byte_offset;
                                let Some(mut current_bytes) = cache
                                    .read_bytes(constant.page, read_offset, bytes_needed as u16)
                                    .map(|s| s.to_vec())
                                else {
                                    skipped_count += 1;
                                    continue;
                                };
                                if current_bytes.len() < bytes_needed_usize {
                                    skipped_count += 1;
                                    continue;
                                }

                                // Get the bit value from MSQ (index into bit_options)
                                // MSQ can store bits constants as numeric indices, option strings, or booleans
                                let bit_value = match tune_value {
                                    TuneValue::Scalar(v) => *v as u32,
                                    TuneValue::Array(arr) if !arr.is_empty() => arr[0] as u32,
                                    TuneValue::Bool(b) => {
                                        // Boolean values: true = 1, false = 0
                                        // For bits constants with 2 options (like ["false", "true"]),
                                        // boolean true maps to index 1, false to index 0
                                        if *b {
                                            1
                                        } else {
                                            0
                                        }
                                    }
                                    TuneValue::String(s) => match constant.bit_value_for_label(s) {
                                        Some(value) => value,
                                        None => {
                                            skipped_count += 1;
                                            continue;
                                        }
                                    },
                                    _ => {
                                        skipped_count += 1;
                                        continue;
                                    }
                                };

                                // Modify the first byte
                                let bits_in_first_byte = (8 - bit_in_byte).min(bit_size);
                                let mask_first = if bits_in_first_byte >= 8 {
                                    0xFF
                                } else {
                                    (1u8 << bits_in_first_byte) - 1
                                };
                                let value_first = (bit_value & mask_first as u32) as u8;
                                current_bytes[0] = (current_bytes[0]
                                    & !(mask_first << bit_in_byte))
                                    | (value_first << bit_in_byte);

                                // If bits span multiple bytes, modify additional bytes
                                if bits_remaining_after_first_byte > 0 {
                                    let mut bits_collected = bits_in_first_byte;
                                    for i in 1..bytes_needed_usize.min(current_bytes.len()) {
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
                                        let value_from_bit =
                                            ((bit_value >> bits_collected) & mask as u32) as u8;
                                        current_bytes[i] =
                                            (current_bytes[i] & !mask) | value_from_bit;
                                        bits_collected += bits_from_this_byte;
                                    }
                                }

                                // Write the modified byte(s) back
                                if cache.write_bytes(constant.page, read_offset, &current_bytes) {
                                    applied_count += 1;
                                } else {
                                    skipped_count += 1;
                                }
                                continue;
                            }

                            // Skip zero-size constants (shouldn't happen for non-bits)
                            let length = constant.size_bytes() as u16;
                            if length == 0 {
                                skipped_count += 1;
                                continue;
                            }

                            // Convert and write to cache
                            let element_size = constant.data_type.size_bytes();
                            let element_count = constant.shape.element_count();
                            let mut raw_data = vec![0u8; length as usize];

                            match tune_value {
                                TuneValue::Scalar(v) => {
                                    let raw_val = constant.display_to_raw_unclamped(*v);
                                    constant.data_type.write_to_bytes(
                                        &mut raw_data,
                                        0,
                                        raw_val,
                                        def_clone.endianness,
                                    );
                                    if cache_guard.as_mut().unwrap().write_bytes(
                                        constant.page,
                                        constant.offset,
                                        &raw_data,
                                    ) {
                                        applied_count += 1;
                                    } else {
                                        skipped_count += 1;
                                    }
                                }
                                TuneValue::Array(arr) => {
                                    let last_value = arr.last().copied().unwrap_or(0.0);

                                    for i in 0..element_count {
                                        let val = if i < arr.len() { arr[i] } else { last_value };
                                        let raw_val = constant.display_to_raw_unclamped(val);
                                        let offset = i * element_size;
                                        constant.data_type.write_to_bytes(
                                            &mut raw_data,
                                            offset,
                                            raw_val,
                                            def_clone.endianness,
                                        );
                                    }

                                    if cache_guard.as_mut().unwrap().write_bytes(
                                        constant.page,
                                        constant.offset,
                                        &raw_data,
                                    ) {
                                        applied_count += 1;
                                    } else {
                                        skipped_count += 1;
                                    }
                                }
                                TuneValue::String(_) | TuneValue::Bool(_) => {
                                    skipped_count += 1;
                                }
                            }
                        } else {
                            skipped_count += 1;
                        }
                    }

                    eprintln!("[DEBUG] load_ini: Re-applied tune constants - applied: {}, skipped: {}, total: {}", 
                        applied_count, skipped_count, tune.constants.len());

                    // Emit event to notify UI that tune was re-applied
                    self.host.emit(Event::TuneLoaded(TuneSource::IniChanged));
                }
                drop(cache_guard);
                self.resolve_scales_from_tune().await;

                // Emit event to notify UI that definition is fully loaded with stats
                self.host.emit(Event::DefinitionLoaded(DefinitionSummary {
                    signature: def_clone.signature.clone(),
                    tables: def_clone.tables.len(),
                    curves: def_clone.curves.len(),
                    dialogs: def_clone.dialogs.len(),
                    constants: def_clone.constants.len(),
                }));
                eprintln!("[INFO] load_ini: Emitted definition:loaded event (tables={}, curves={}, dialogs={})",
                    def_clone.tables.len(), def_clone.curves.len(), def_clone.dialogs.len());

                // Save as last INI
                let ini_path = full_path.to_string_lossy().to_string();
                self.with_settings(|settings| settings.last_ini_path = Some(ini_path));

                Ok(())
            }
            Err(e) => {
                let err_msg = format!("Failed to parse INI {:?}: {}", full_path, e);
                eprintln!("{}", err_msg);
                Err(err_msg.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Event;
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;

    #[tokio::test]
    async fn loading_an_ini_sets_the_definition_and_tells_the_ui() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Session::new(host.clone());
        let ini = session.app_data_dir().join("test.ini");
        std::fs::write(&ini, TEST_INI).unwrap();

        session
            .load_ini(ini.to_string_lossy().into_owned())
            .await
            .unwrap();

        let def = session.definition.lock().await;
        let def = def.as_ref().expect("definition loaded");
        assert_eq!(def.signature, "loader test 1");
        assert_eq!(
            host.events(),
            vec![Event::DefinitionLoaded(DefinitionSummary {
                signature: "loader test 1".into(),
                tables: 0,
                curves: 0,
                dialogs: 0,
                constants: def.constants.len(),
            })]
        );
    }

    /// A bare file name is looked up in the app's definitions folder.
    #[tokio::test]
    async fn a_relative_ini_name_is_found_in_the_definitions_folder() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Session::for_test();
        std::fs::create_dir_all(session.definitions_dir()).unwrap();
        std::fs::write(session.definitions_dir().join("test.ini"), TEST_INI).unwrap();

        session.load_ini("test.ini".into()).await.unwrap();

        assert!(session.definition.lock().await.is_some());
    }

    #[tokio::test]
    async fn an_ini_that_does_not_exist_is_an_error_and_loads_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Session::new(host.clone());

        let err = session.load_ini("missing.ini".into()).await.unwrap_err();

        assert!(err.to_string().starts_with("Failed to parse INI"), "{err}");
        assert!(session.definition.lock().await.is_none());
        assert!(host.events().is_empty());
    }

    /// Loading another INI while a tune is open re-applies the tune under the
    /// new definition and tells the UI to re-read its views.
    ///
    /// Unlike `open_project`, this path writes the named values even over a
    /// full-size page image. The three copies of the tune apply are to be
    /// merged in the next part; this pins today's behaviour until then.
    #[tokio::test]
    async fn an_open_tune_is_reapplied_under_the_new_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Session::new(host.clone());
        let ini = session.app_data_dir().join("test.ini");
        std::fs::write(&ini, TEST_INI).unwrap();
        let def = crate::test_fixtures::parse(TEST_INI);
        *session.current_tune.lock().await =
            Some(crate::test_fixtures::sample_tune(&def, Some(16)));

        session
            .load_ini(ini.to_string_lossy().into_owned())
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        let value = crate::cache_read::read_constant_from_cache(
            &def.constants["reqFuel"],
            def.endianness,
            cache,
        );
        assert!((value - 12.0).abs() < 1e-9, "{value}");
        assert_eq!(cache.local_values.get("rpmwarn"), Some(&6500.0));
        let events = host.events();
        assert_eq!(
            events[0],
            Event::TuneLoaded(crate::events::TuneSource::IniChanged)
        );
        assert!(
            matches!(events[1], Event::DefinitionLoaded(_)),
            "{events:?}"
        );
    }
}
