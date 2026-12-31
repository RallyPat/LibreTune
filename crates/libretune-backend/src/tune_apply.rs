//! Apply MSQ constants onto page buffers safely.
//!
//! TunerStudio-style `.msq` files usually store named constants, not full page
//! images. Painting those onto zeroed pages and writing the result to the ECU
//! zeros/corrupts every field the MSQ did not define. Always start from a real
//! ECU page base (or complete `<pageData>`), then overlay constants.
//!
//! When the MSQ already has a complete `<pageData>` for a page, that image is
//! authoritative — do **not** re-apply named constants on top. After
//! "Use LibreTune Settings" we save full pages but may keep stale constant XML;
//! re-applying those on the next connect corrupts critical bits and can brick.

use libretune_core::ini::{DataType, EcuDefinition, Shape};
use libretune_core::tune::{TuneCache, TuneFile, TuneValue};
use std::collections::{HashMap, HashSet};

/// True when a stored page image has at least one non-zero byte.
pub fn page_has_content(data: &[u8]) -> bool {
    data.iter().any(|&b| b != 0)
}

/// Pages in `tune` that already have a full raw image matching the INI page size.
/// All-zero blobs are not treated as complete — they are how a missing ECU
/// base used to get burned.
pub fn pages_with_complete_page_data(def: &EcuDefinition, tune: &TuneFile) -> HashSet<u8> {
    let mut complete = HashSet::new();
    for (page_num, page_data) in &tune.pages {
        let expected = def.page_sizes.get(*page_num as usize).copied().unwrap_or(0) as usize;
        if expected > 0 && page_data.len() == expected && page_has_content(page_data) {
            complete.insert(*page_num);
        }
    }
    complete
}

/// Open `tune` under `def`: made to fit it ([`carry_over::fit_to`]), its page
/// images and named values put into the cache, and the scales that depend on
/// its values resolved. Opening a project, loading a tune file, changing or
/// updating the INI, and importing a tune into a new project all go through
/// it. Returns the tune as it fits, and what happened to each value.
///
/// [`carry_over::fit_to`]: crate::carry_over::fit_to
pub fn open_tune(
    cache: &mut TuneCache,
    def: &mut EcuDefinition,
    tune: TuneFile,
) -> (TuneFile, ApplyStats) {
    let tune = crate::carry_over::fit_to(def, tune);
    load_msq_pages_into_cache(cache, &tune);
    resolve_scales_for_tune(def, Some(&tune), Some(cache));
    let stats = apply_tune_to_cache(cache, def, &tune);
    (tune, stats)
}

/// Load MSQ `<pageData>` that is actually a real image (not a zero fill).
pub fn load_msq_pages_into_cache(cache: &mut TuneCache, tune: &TuneFile) {
    for (page_num, page_data) in &tune.pages {
        if page_has_content(page_data) {
            cache.load_page(*page_num, page_data.clone());
        }
    }
}

/// Resolve the INI's `{expression}` scale/translate fields from `tune`'s own
/// values, falling back to `cache` bytes for anything the tune lacks.
///
/// Must run before any MSQ display value is encoded with `display_to_raw`:
/// Speeduino load axes scale by `{fuelLoadRes}` (2.0 for MAP), so encoding at
/// the 1.0 parse-time fallback stores raw 16 for 16 kPa, which the ECU then
/// reads as 32 kPa. Returns the number of fields updated.
pub fn resolve_scales_for_tune(
    def: &mut EcuDefinition,
    tune: Option<&TuneFile>,
    cache: Option<&TuneCache>,
) -> usize {
    if !def
        .constants
        .values()
        .any(|c| c.scale_expr.is_some() || c.translate_expr.is_some())
    {
        return 0; // nothing deferred in this INI
    }
    let values: HashMap<String, f64> = def
        .constants
        .iter()
        .filter(|(_, c)| c.shape == Shape::Scalar)
        .map(|(name, c)| {
            let v = crate::cache_read::read_constant_from_cache_or_tune(
                name,
                c,
                def.endianness,
                tune,
                cache,
            );
            (name.clone(), v)
        })
        .collect();
    let n = def.resolve_dynamic_scales(&values);
    if n > 0 {
        eprintln!(
            "[INFO] Resolved {} expression-valued INI scale/translate field(s)",
            n
        );
    }
    n
}

/// Build full page images = `ecu_base` + optional complete MSQ page blobs + MSQ constants.
/// A tune made for other firmware gives what fits (see `carry_over`).
pub fn materialize_project_pages(
    def: &mut EcuDefinition,
    project_tune: &TuneFile,
    ecu_base: &HashMap<u8, Vec<u8>>,
) -> HashMap<u8, Vec<u8>> {
    let project_tune = &crate::carry_over::fit_to(def, project_tune.clone());
    let mut cache = TuneCache::from_definition(def);

    for page in 0..def.n_pages {
        if let Some(data) = ecu_base.get(&page) {
            cache.load_page(page, data.clone());
        }
    }

    // Complete raw page blobs from the MSQ replace the ECU base for that page.
    let complete_pages = pages_with_complete_page_data(def, project_tune);
    for page_num in &complete_pages {
        if let Some(page_data) = project_tune.pages.get(page_num) {
            cache.load_page(*page_num, page_data.clone());
        }
    }

    resolve_scales_for_tune(def, Some(project_tune), Some(&cache));

    // Only overlay named constants onto pages that still need them.
    let _ = apply_tune_constants_to_cache(&mut cache, def, project_tune, &complete_pages);

    let mut pages = HashMap::new();
    for page in 0..cache.page_count() {
        if let Some(data) = cache.get_page(page) {
            pages.insert(page, data.to_vec());
        }
    }
    // Old MSQ / pre-dynamic page images leave veTableRows/Cols at 0 — repair like TS defaults.
    let _ = libretune_core::dynamic_table::patch_invalid_size_scalars(def, &mut pages);
    pages
}

/// What [`apply_tune_constants_to_cache`] did with each of a tune's constants.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ApplyStats {
    /// Written into the page bytes.
    pub applied: usize,
    /// PC variables, stored in the cache's `local_values`.
    pub pc_variables: usize,
    /// Left alone because the tune carries that page's full image, which wins.
    pub on_complete_page: usize,
    /// Not in the definition, zero-sized, or a value the constant cannot take.
    pub skipped: usize,
    /// The cache refused the write: the page has no image loaded, or the
    /// constant runs past its end.
    pub failed: usize,
}

/// Apply `tune` onto a cache whose page images are already loaded: every
/// named constant, except those on pages the tune carries a complete image
/// for (see the module doc). [`open_tune`] is the way in for a whole tune.
pub fn apply_tune_to_cache(
    cache: &mut TuneCache,
    def: &EcuDefinition,
    tune: &TuneFile,
) -> ApplyStats {
    let complete_pages = pages_with_complete_page_data(def, tune);
    apply_tune_constants_to_cache(cache, def, tune, &complete_pages)
}

/// Overlay `tune.constants` onto an existing cache (bits use read-modify-write).
///
/// Constants whose page is in `skip_pages` are ignored (complete pageData wins).
/// Arrays shorter than the constant repeat their last value.
pub fn apply_tune_constants_to_cache(
    cache: &mut TuneCache,
    def: &EcuDefinition,
    tune: &TuneFile,
    skip_pages: &HashSet<u8>,
) -> ApplyStats {
    let mut stats = ApplyStats::default();
    for (name, tune_value) in &tune.constants {
        let Some(constant) = def.constants.get(name) else {
            stats.skipped += 1;
            continue;
        };
        if constant.is_pc_variable {
            match tune_value {
                TuneValue::Scalar(v) => {
                    cache.local_values.insert(name.clone(), *v);
                    stats.pc_variables += 1;
                }
                TuneValue::Array(arr) if !arr.is_empty() => {
                    cache.local_values.insert(name.clone(), arr[0]);
                    stats.pc_variables += 1;
                }
                _ => stats.skipped += 1,
            }
            continue;
        }
        if skip_pages.contains(&constant.page) {
            stats.on_complete_page += 1;
            continue;
        }
        let written = if constant.data_type == DataType::Bits {
            apply_bits_constant(cache, constant, tune_value)
        } else {
            write_constant(cache, def, constant, tune_value)
        };
        match written {
            Some(true) => stats.applied += 1,
            Some(false) => stats.failed += 1,
            None => stats.skipped += 1,
        }
    }
    stats
}

/// Encode a non-bits value at the constant's offset. `None` when there is
/// nothing to write (zero size, or a value type the constant cannot hold);
/// otherwise whether the cache took the bytes.
fn write_constant(
    cache: &mut TuneCache,
    def: &EcuDefinition,
    constant: &libretune_core::ini::Constant,
    tune_value: &TuneValue,
) -> Option<bool> {
    let length = constant.size_bytes();
    if length == 0 {
        return None;
    }
    let element_size = constant.data_type.size_bytes();
    let mut raw_data = vec![0u8; length];
    match tune_value {
        TuneValue::Scalar(v) => {
            let raw_val = constant.display_to_raw_unclamped(*v);
            constant
                .data_type
                .write_to_bytes(&mut raw_data, 0, raw_val, def.endianness);
        }
        TuneValue::Array(arr) => {
            let last_value = arr.last().copied().unwrap_or(0.0);
            for i in 0..constant.shape.element_count() {
                let val = arr.get(i).copied().unwrap_or(last_value);
                let raw_val = constant.display_to_raw_unclamped(val);
                constant.data_type.write_to_bytes(
                    &mut raw_data,
                    i * element_size,
                    raw_val,
                    def.endianness,
                );
            }
        }
        TuneValue::String(s) if constant.data_type == DataType::String => {
            let copy_len = s.len().min(length);
            raw_data[..copy_len].copy_from_slice(&s.as_bytes()[..copy_len]);
        }
        TuneValue::Bool(_) | TuneValue::String(_) => return None,
    }
    Some(cache.write_bytes(constant.page, constant.offset, &raw_data))
}

fn apply_bits_constant(
    cache: &mut TuneCache,
    constant: &libretune_core::ini::Constant,
    tune_value: &TuneValue,
) -> Option<bool> {
    let bit_pos = constant.bit_position.unwrap_or(0);
    let bit_size = constant.bit_size.unwrap_or(1);
    let byte_offset = (bit_pos / 8) as u16;
    let bit_in_byte = bit_pos % 8;
    let bits_remaining_after_first_byte = bit_size.saturating_sub(8 - bit_in_byte);
    let bytes_needed = if bits_remaining_after_first_byte > 0 {
        1 + bits_remaining_after_first_byte.div_ceil(8)
    } else {
        1
    };
    let bytes_needed_usize = bytes_needed as usize;
    let read_offset = constant.offset + byte_offset;

    let mut current_bytes: Vec<u8> =
        match cache.read_bytes(constant.page, read_offset, bytes_needed as u16) {
            Some(s) => s.to_vec(),
            None => return Some(false),
        };
    if current_bytes.len() < bytes_needed_usize {
        return Some(false);
    }

    let bit_value = match tune_value {
        TuneValue::Scalar(v) => *v as u32,
        TuneValue::Array(arr) if !arr.is_empty() => arr[0] as u32,
        TuneValue::Bool(b) => u32::from(*b),
        TuneValue::String(s) => constant.bit_value_for_label(s)?,
        _ => return None,
    };

    let bits_in_first_byte = (8 - bit_in_byte).min(bit_size);
    let mask_first = if bits_in_first_byte >= 8 {
        0xFF
    } else {
        (1u8 << bits_in_first_byte) - 1
    };
    let value_first = (bit_value & mask_first as u32) as u8;
    current_bytes[0] =
        (current_bytes[0] & !(mask_first << bit_in_byte)) | (value_first << bit_in_byte);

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
            let value_from_bit = ((bit_value >> bits_collected) & mask as u32) as u8;
            current_bytes[i] = (current_bytes[i] & !mask) | value_from_bit;
            bits_collected += bits_from_this_byte;
        }
    }

    Some(cache.write_bytes(constant.page, read_offset, &current_bytes))
}

impl crate::Backend {
    /// Resolve INI scale/translate fields that are `{expression}` rather than a
    /// literal, now that tune values are known.
    ///
    /// Speeduino's load axes scale by `{fuelLoadRes}`, which depends on the
    /// `algorithm` constant — unknowable while parsing the INI, so the field falls
    /// back to 1.0 and every load axis renders in raw storage units (8-50 instead
    /// of 16-100 kPa), which also mis-bins anything that looks a cell up by load.
    /// Run after the cache has been populated from the tune. Returns the number
    /// of scale/translate fields updated, so callers can refresh open tables only
    /// when something actually changed.
    pub async fn resolve_scales_from_tune(&self) -> usize {
        let mut def_guard = self.definition.lock().await;
        let Some(def) = def_guard.as_mut() else {
            return 0;
        };
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        resolve_scales_for_tune(def, tune_guard.as_ref(), cache_guard.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{parse, sample_tune, INI_SYMBOLS, NEWER_INI, TEST_INI};
    use libretune_core::ini::{Constant, DataType, EcuDefinition};
    use std::collections::HashMap;

    /// Apply `tune` the way every loader does: page images first, then the
    /// named constants.
    fn load(def: &EcuDefinition, tune: &TuneFile) -> (TuneCache, ApplyStats) {
        let mut cache = TuneCache::from_definition(def);
        load_msq_pages_into_cache(&mut cache, tune);
        let stats = apply_tune_to_cache(&mut cache, def, tune);
        (cache, stats)
    }

    #[test]
    fn apply_counts_what_happened_to_each_constant() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        // A short image: loaded, but not complete, so the named values apply.
        let (cache, stats) = load(&def, &sample_tune(&def, Some(8)));
        assert_eq!(
            stats,
            ApplyStats {
                applied: 3,      // reqFuel, nCylinders, veRow
                pc_variables: 1, // rpmwarn
                skipped: 1,      // notInThisIni
                ..ApplyStats::default()
            }
        );
        assert_eq!(cache.local_values.get("rpmwarn"), Some(&6500.0));
        // reqFuel 12.0 at scale 0.1; nCylinders "4" is bit value 3 over 0xAA;
        // veRow as is.
        assert_eq!(
            cache.read_bytes(0, 0, 6).unwrap(),
            &[120, 0xA3, 10, 20, 30, 40]
        );
    }

    #[test]
    fn a_complete_image_wins_for_every_loader() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        let (cache, stats) = load(&def, &sample_tune(&def, Some(16)));
        assert_eq!(
            stats,
            ApplyStats {
                on_complete_page: 3,
                pc_variables: 1,
                skipped: 1,
                ..ApplyStats::default()
            }
        );
        assert_eq!(cache.get_page(0).unwrap(), &[0xAA; 16][..]);
    }

    #[test]
    fn constants_for_a_page_with_no_image_fail_and_are_counted() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        let (_, stats) = load(&def, &sample_tune(&def, None));
        assert_eq!(
            stats,
            ApplyStats {
                failed: 3,
                pc_variables: 1,
                skipped: 1,
                ..ApplyStats::default()
            }
        );
    }

    #[test]
    fn an_image_from_other_firmware_is_not_put_over_this_ones() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let old = parse(TEST_INI);
        let mut def = parse(NEWER_INI);
        let ecu = HashMap::from([(0, vec![0x77; 16])]);
        let pages = materialize_project_pages(&mut def, &sample_tune(&old, Some(16)), &ecu);
        // boostLimit is new: the ECU's. reqFuel and nCylinders by name.
        assert_eq!(&pages[&0][..3], &[0x77, 120, 0x73]);
    }

    #[test]
    fn a_table_that_changed_size_keeps_the_ecus_values() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let old = parse(TEST_INI);
        let mut def = parse(NEWER_INI);
        let ecu = HashMap::from([(0, vec![0x77; 16])]);
        let pages = materialize_project_pages(&mut def, &sample_tune(&old, None), &ecu);
        assert_eq!(&pages[&0][3..9], &[0x77; 6]);
    }

    /// `update_project_ini` and the tune import in `create_project` used to
    /// skip bits constants (their byte size is 0), so an INI update or an
    /// imported tune lost every bits setting. They are written now, into
    /// their own bits only.
    #[test]
    fn a_bits_value_is_applied_into_its_own_bits() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0xAA; 8]);
        tune.constants
            .insert("nCylinders".into(), TuneValue::Scalar(3.0));
        let (cache, stats) = load(&def, &tune);
        assert_eq!(stats.applied, 1);
        assert_eq!(cache.read_bytes(0, 1, 1).unwrap(), &[0xA3]);
    }

    /// The tune import in `create_project` used to drop an array whose
    /// length differed from the INI's; the other loaders repeated its last
    /// value, which all of them do now.
    #[test]
    fn a_short_array_repeats_its_last_value() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0; 8]);
        tune.pages.get_mut(&0).unwrap()[7] = 1; // not an all-zero page
        tune.constants
            .insert("veRow".into(), TuneValue::Array(vec![10.0, 20.0]));
        let (cache, _) = load(&def, &tune);
        assert_eq!(cache.read_bytes(0, 2, 4).unwrap(), &[10, 20, 20, 20]);
    }

    fn tiny_def() -> EcuDefinition {
        let mut def = EcuDefinition {
            signature: "test".into(),
            n_pages: 1,
            page_sizes: vec![4],
            ..EcuDefinition::default()
        };
        let mut flag = Constant::new("flagBits", 0, 0, DataType::Bits);
        flag.bit_position = Some(0);
        flag.bit_size = Some(1);
        flag.bit_options = vec!["false".into(), "true".into()];
        def.constants.insert("flagBits".into(), flag);
        def
    }

    #[test]
    fn complete_page_data_not_overwritten_by_stale_constants() {
        let mut def = tiny_def();
        // ECU / previously-written page: flag bit set (true)
        let mut ecu_base = HashMap::new();
        ecu_base.insert(0u8, vec![0x01, 0x00, 0x00, 0x00]);

        let mut msq = TuneFile::new("test");
        // Complete pageData matches ECU (good image after first apply)
        msq.pages.insert(0, vec![0x01, 0x00, 0x00, 0x00]);
        // Stale constant XML still says false — must NOT clear the bit
        msq.constants
            .insert("flagBits".into(), TuneValue::String("false".into()));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        assert_eq!(pages.get(&0).unwrap()[0], 0x01);
    }

    /// A stored value outside the INI's limits goes to the ECU as saved, as
    /// registered TS sends it (Speeduino 202103 `knock_threshold` is declared
    /// 0..5 V, and a TS-saved tune holds 7.5). Edits are still clamped.
    #[test]
    fn stored_values_outside_the_ini_limits_are_kept() {
        let mut def = tiny_def();
        let mut knock = Constant::new("knock_threshold", 0, 1, DataType::U08);
        knock.scale = 0.1;
        knock.min = 0.0;
        knock.max = 5.0;
        def.constants.insert("knock_threshold".into(), knock);
        let mut ecu_base = HashMap::new();
        ecu_base.insert(0u8, vec![0x00; 4]);

        let mut msq = TuneFile::new("test");
        msq.constants
            .insert("knock_threshold".into(), TuneValue::Scalar(7.5));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        assert_eq!(pages.get(&0).unwrap()[1], 75, "not clamped to 50");
        assert_eq!(def.constants["knock_threshold"].display_to_raw(7.5), 50.0);
    }

    #[test]
    fn constants_still_apply_when_page_data_missing() {
        let mut def = tiny_def();
        let mut ecu_base = HashMap::new();
        ecu_base.insert(0u8, vec![0x01, 0x00, 0x00, 0x00]);

        let mut msq = TuneFile::new("test");
        msq.constants
            .insert("flagBits".into(), TuneValue::String("false".into()));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        assert_eq!(pages.get(&0).unwrap()[0], 0x00);
    }

    #[test]
    fn wrong_length_page_data_is_not_authoritative() {
        let mut def = tiny_def();
        let mut ecu_base = HashMap::new();
        ecu_base.insert(0u8, vec![0x01, 0x00, 0x00, 0x00]);

        let mut msq = TuneFile::new("test");
        msq.pages.insert(0, vec![0x01, 0x00]);
        msq.constants
            .insert("flagBits".into(), TuneValue::String("false".into()));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        assert_eq!(pages.get(&0).unwrap()[0], 0x00);
    }

    #[test]
    fn all_zero_page_data_is_not_authoritative() {
        let mut def = tiny_def();
        let mut ecu_base = HashMap::new();
        ecu_base.insert(0u8, vec![0x01, 0x00, 0x00, 0x00]);

        let mut msq = TuneFile::new("test");
        msq.pages.insert(0, vec![0, 0, 0, 0]);
        msq.constants
            .insert("flagBits".into(), TuneValue::String("false".into()));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        assert_eq!(pages.get(&0).unwrap()[0], 0x00);
        assert!(
            !pages_with_complete_page_data(&def, &msq).contains(&0),
            "zero-filled pageData must not mask the ECU image"
        );
    }

    #[test]
    fn selected_constants_encode_with_real_width_and_bit_rmw() {
        let mut def = tiny_def();
        def.page_sizes = vec![8];
        def.endianness = libretune_core::ini::Endianness::Little;
        let mut rpm = Constant::new("rpm", 0, 2, DataType::U16);
        rpm.max = 65535.0;
        def.constants.insert("rpm".into(), rpm);
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, vec![0xFF, 0, 0, 0, 0, 0, 0, 0]);

        let mut sel = TuneFile::new("test");
        sel.constants
            .insert("rpm".into(), TuneValue::Scalar(5000.0));
        sel.constants
            .insert("flagBits".into(), TuneValue::String("false".into()));
        apply_tune_constants_to_cache(&mut cache, &def, &sel, &HashSet::new());

        let page = cache.get_page(0).unwrap();
        assert_eq!(&page[2..4], &5000u16.to_le_bytes());
        assert_eq!(page[0], 0xFE, "bit 0 cleared, neighbours untouched");
    }

    /// A TunerStudio MSQ stores Speeduino load bins in display kPa, and the
    /// bins scale by `{fuelLoadRes}` (2.0 for MAP). Encoding at the 1.0
    /// parse-time fallback stored raw 16 where 8 belongs (read back as 32 kPa).
    #[test]
    fn expression_scale_resolved_from_msq_before_encoding() {
        let mut def = EcuDefinition {
            n_pages: 1,
            page_sizes: vec![17],
            ..EcuDefinition::default()
        };
        let mut bins = Constant::new("fuelLoadBins", 0, 0, DataType::U08);
        bins.shape = Shape::Array1D(16);
        bins.scale_expr = Some("fuelLoadRes".into());
        bins.scale = 1.0; // parse-time fallback
        def.constants.insert(bins.name.clone(), bins);
        let mut algorithm = Constant::new("algorithm", 0, 16, DataType::Bits);
        algorithm.bit_position = Some(0);
        algorithm.bit_size = Some(2);
        algorithm.bit_options = vec!["MAP".into(), "TPS".into()];
        def.constants.insert("algorithm".into(), algorithm);
        def.output_channels.insert(
            "fuelLoadRes".into(),
            libretune_core::ini::OutputChannel {
                name: "fuelLoadRes".into(),
                expression: Some("((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500".into()),
                ..Default::default()
            },
        );

        // The ECU base still says TPS (0.5); the MSQ's own MAP setting must win.
        let mut base = vec![0u8; 17];
        base[16] = 1;
        let ecu_base = HashMap::from([(0u8, base)]);

        let display: Vec<f64> = (0..16).map(|i| 16.0 + 6.0 * i as f64).collect();
        let mut msq = TuneFile::new("test");
        msq.constants
            .insert("fuelLoadBins".into(), TuneValue::Array(display.clone()));
        msq.constants
            .insert("algorithm".into(), TuneValue::String("MAP".into()));

        let pages = materialize_project_pages(&mut def, &msq, &ecu_base);
        let expected: Vec<u8> = display.iter().map(|v| (v / 2.0) as u8).collect();
        assert_eq!(&pages[&0][..16], &expected[..]);
        assert_eq!(pages[&0][16] & 0x03, 0, "algorithm written as MAP");
    }
}
