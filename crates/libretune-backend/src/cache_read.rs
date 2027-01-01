//! Reading a constant's value offline: from the tune file, else from the
//! tune cache's page bytes.

use libretune_core::ini::{DataType, Endianness};

fn bit_mask_u8(bits: u8) -> u8 {
    if bits >= 8 {
        0xFF
    } else {
        (1u8 << bits) - 1
    }
}

/// Read a single constant value from tune file or cache (no ECU connection needed).
/// Priority: TuneFile → TuneCache → default 0.0
pub fn read_constant_from_cache_or_tune(
    name: &str,
    constant: &libretune_core::ini::Constant,
    endianness: libretune_core::ini::Endianness,
    tune: Option<&libretune_core::tune::TuneFile>,
    cache: Option<&libretune_core::tune::TuneCache>,
) -> f64 {
    // Try tune file first
    if let Some(tune) = tune {
        if let Some(tune_value) = tune.get_value(name) {
            use libretune_core::tune::TuneValue;
            match tune_value {
                TuneValue::Scalar(v) => return *v,
                TuneValue::Bool(b) if constant.data_type == DataType::Bits => {
                    return if *b { 1.0 } else { 0.0 };
                }
                TuneValue::String(s) if constant.data_type == DataType::Bits => {
                    return constant.bit_value_for_label(s).map_or(0.0, f64::from);
                }
                _ => {} // fall through to cache
            }
        }
    }

    // Try cache
    if let Some(cache) = cache {
        // No page holds a PC variable.
        if constant.is_pc_variable {
            return cache.local_values.get(name).copied().unwrap_or(0.0);
        }
        return read_constant_from_cache(constant, endianness, cache);
    }

    0.0
}

/// Read a constant value from the tune cache bytes.
pub fn read_constant_from_cache(
    constant: &libretune_core::ini::Constant,
    endianness: libretune_core::ini::Endianness,
    cache: &libretune_core::tune::TuneCache,
) -> f64 {
    let length = constant.size_bytes() as u16;
    if length > 0 {
        if let Some(raw_data) = cache.read_bytes(constant.page, constant.offset, length) {
            if let Some(raw_val) = constant.data_type.read_from_bytes(raw_data, 0, endianness) {
                return constant.raw_to_display(raw_val);
            }
        }
    } else if constant.data_type == DataType::Bits {
        let byte_offset = (constant.bit_position.unwrap_or(0) / 8) as u16;
        let bit_in_byte = constant.bit_position.unwrap_or(0) % 8;
        let bytes_needed = (bit_in_byte + constant.bit_size.unwrap_or(0)).div_ceil(8) as u16;
        if let Some(raw_data) = cache.read_bytes(
            constant.page,
            constant.offset + byte_offset,
            bytes_needed.max(1),
        ) {
            let mut bit_value = 0u64;
            for (i, &byte) in raw_data.iter().enumerate() {
                let bit_start = if i == 0 { bit_in_byte } else { 0 };
                let bit_end = if i == bytes_needed.saturating_sub(1) as usize {
                    bit_in_byte + constant.bit_size.unwrap_or(0)
                } else {
                    8
                };
                let bits =
                    ((byte >> bit_start) & bit_mask_u8(bit_end.saturating_sub(bit_start))) as u64;
                bit_value |= bits << (i * 8);
            }
            return bit_value as f64;
        }
    }
    0.0
}

/// Read a raw numeric value from bytes based on data type.
///
/// `endianness` is the byte order the definition declares — rusEFI/FOME INIs
/// are little-endian, so this must never be assumed. Decoding goes through
/// [`DataType::read_from_bytes`] so multi-byte reads stay in one place.
pub fn read_raw_value(
    bytes: &[u8],
    data_type: &DataType,
    endianness: Endianness,
) -> Result<f64, String> {
    match data_type {
        // Strings carry no numeric value.
        DataType::String => Ok(0.0),
        _ => data_type
            .read_from_bytes(bytes, 0, endianness)
            .ok_or_else(|| format!("Insufficient data for {:?}", data_type)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use libretune_core::ini::EcuDefinition;
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};

    async fn definition() -> EcuDefinition {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ini");
        std::fs::write(&path, TEST_INI).unwrap();
        EcuDefinition::from_file(&path).unwrap()
    }

    #[tokio::test]
    async fn scalars_and_bits_are_decoded_from_the_page_bytes() {
        let def = definition().await;
        let req_fuel = &def.constants["reqFuel"];
        let cylinders = &def.constants["nCylinders"];
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(req_fuel.page, vec![0; 16]);
        assert!(cache.write_bytes(req_fuel.page, req_fuel.offset, &[120]));
        // Bits [0:3] hold index 5 ("6"); the high bits belong to something else.
        assert!(cache.write_bytes(cylinders.page, cylinders.offset, &[0b1111_0101]));

        assert!((read_constant_from_cache(req_fuel, def.endianness, &cache) - 12.0).abs() < 1e-9);
        assert_eq!(
            read_constant_from_cache(cylinders, def.endianness, &cache),
            5.0
        );
    }

    #[tokio::test]
    async fn the_tune_file_wins_over_the_cache_and_bit_labels_become_indexes() {
        let def = definition().await;
        let req_fuel = &def.constants["reqFuel"];
        let cylinders = &def.constants["nCylinders"];
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(req_fuel.page, vec![0; 16]);
        cache.write_bytes(req_fuel.page, req_fuel.offset, &[120]);
        let mut tune = TuneFile::new("loader test 1");
        tune.constants
            .insert("reqFuel".into(), TuneValue::Scalar(8.5));
        tune.constants
            .insert("nCylinders".into(), TuneValue::String("4".into()));

        let read = |name, constant| {
            read_constant_from_cache_or_tune(
                name,
                constant,
                def.endianness,
                Some(&tune),
                Some(&cache),
            )
        };
        assert_eq!(read("reqFuel", req_fuel), 8.5);
        assert_eq!(read("nCylinders", cylinders), 3.0);
    }

    /// A page with no real image reads as nothing rather than as zeros.
    #[tokio::test]
    async fn a_page_that_was_never_loaded_reads_as_zero() {
        let def = definition().await;
        let cache = TuneCache::from_definition(&def);
        assert_eq!(
            read_constant_from_cache(&def.constants["reqFuel"], def.endianness, &cache),
            0.0
        );
    }

    #[tokio::test]
    async fn with_neither_tune_nor_cache_the_value_is_zero() {
        let def = definition().await;
        let value = read_constant_from_cache_or_tune(
            "reqFuel",
            &def.constants["reqFuel"],
            def.endianness,
            None,
            None,
        );
        assert_eq!(value, 0.0);
    }
}

#[cfg(test)]
mod read_raw_value_tests {
    use super::read_raw_value;
    use libretune_core::ini::{DataType, Endianness};

    #[test]
    fn reads_u16_in_both_endiannesses() {
        let bytes = [0x12u8, 0x34];
        assert_eq!(
            read_raw_value(&bytes, &DataType::U16, Endianness::Big).unwrap(),
            0x1234_u16 as f64
        );
        assert_eq!(
            read_raw_value(&bytes, &DataType::U16, Endianness::Little).unwrap(),
            0x3412_u16 as f64
        );
    }

    #[test]
    fn reads_s16_in_both_endiannesses() {
        let bytes = [0xFFu8, 0xFE];
        assert_eq!(
            read_raw_value(&bytes, &DataType::S16, Endianness::Big).unwrap(),
            -2.0
        );
        assert_eq!(
            read_raw_value(&bytes, &DataType::S16, Endianness::Little).unwrap(),
            -257.0
        );
    }

    #[test]
    fn reads_u32_in_both_endiannesses() {
        let bytes = [0x00u8, 0x00, 0x01, 0x00];
        assert_eq!(
            read_raw_value(&bytes, &DataType::U32, Endianness::Big).unwrap(),
            256.0
        );
        assert_eq!(
            read_raw_value(&bytes, &DataType::U32, Endianness::Little).unwrap(),
            65_536.0
        );
    }

    #[test]
    fn reads_s32_in_both_endiannesses() {
        let bytes = [0xFFu8, 0xFF, 0xFF, 0xFE];
        assert_eq!(
            read_raw_value(&bytes, &DataType::S32, Endianness::Big).unwrap(),
            -2.0
        );
        assert_eq!(
            read_raw_value(&bytes, &DataType::S32, Endianness::Little).unwrap(),
            -16_777_217.0
        );
    }

    #[test]
    fn reads_f32_in_both_endiannesses() {
        // 1.0f32 is 0x3F800000 big-endian.
        let big = [0x3Fu8, 0x80, 0x00, 0x00];
        let little = [0x00u8, 0x00, 0x80, 0x3F];
        assert_eq!(
            read_raw_value(&big, &DataType::F32, Endianness::Big).unwrap(),
            1.0
        );
        assert_eq!(
            read_raw_value(&little, &DataType::F32, Endianness::Little).unwrap(),
            1.0
        );
    }

    #[test]
    fn single_byte_types_ignore_endianness() {
        let bytes = [0x80u8];
        assert_eq!(
            read_raw_value(&bytes, &DataType::U08, Endianness::Little).unwrap(),
            128.0
        );
        assert_eq!(
            read_raw_value(&bytes, &DataType::S08, Endianness::Big).unwrap(),
            -128.0
        );
    }

    #[test]
    fn errors_when_the_slice_is_too_short_for_the_type() {
        let err = read_raw_value(&[0x01u8], &DataType::U16, Endianness::Little)
            .expect_err("one byte cannot hold a U16");
        assert!(err.contains("U16"), "unexpected error: {err}");
    }
}
