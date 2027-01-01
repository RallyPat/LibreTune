//! The rest of the simulator's starting tune, beside the VE table
//! [`super::ve_model::seed_ve_table`] seeds: fuel and spark switched on and
//! a plausible ignition advance map and warm-up enrichment curve.
//!
//! Blank flash has injection and ignition off, which greys out every menu
//! entry an INI conditions on them (rusEFI-family INIs put "VE Table" and
//! "Ignition advance" behind `isInjectionEnabled` / `isIgnitionEnabled`),
//! and an all-zero spark map with all-zero bins: nothing a demo user can
//! look at.

use super::ve_model::{
    count_of, encode_constant, spread, SEED_LOAD_MAX, SEED_LOAD_MIN, SEED_RPM_MAX, SEED_RPM_MIN,
};
use crate::ecu::EcuMemory;
use crate::ini::{EcuDefinition, TableRole};

/// One-bit flags that switch a whole subsystem on. Set when the INI
/// declares them; INIs without them are left alone.
const ENABLE_FLAGS: [&str; 2] = ["isInjectionEnabled", "isIgnitionEnabled"];

/// Switch on every [`ENABLE_FLAGS`] bit the INI declares. True if any was
/// written.
pub(crate) fn enable_outputs(def: &EcuDefinition, memory: &mut EcuMemory) -> bool {
    let mut any = false;
    for name in ENABLE_FLAGS {
        any |= set_flag(def, memory, name);
    }
    any
}

fn set_flag(def: &EcuDefinition, memory: &mut EcuMemory, name: &str) -> bool {
    let Some(constant) = def.constants.get(name) else {
        return false;
    };
    let (Some(bit), Some(1)) = (constant.bit_position, constant.bit_size) else {
        return false;
    };
    let width = constant.data_type.size_bytes();
    if width == 0 || usize::from(bit) >= width * 8 {
        return false;
    }
    let endian = constant.endianness_override.unwrap_or(def.endianness);
    let Some(current) = memory.read_bytes(constant.page, constant.offset, width as u16) else {
        return false;
    };
    let mut bytes = current.to_vec();
    let Some(raw) = constant.data_type.read_from_bytes(&bytes, 0, endian) else {
        return false;
    };
    // Unsigned containers only hold the bit pattern as a whole number when
    // read as one; go through u64 so bit 31 of a U32 survives.
    let word = (raw as i64 as u64) | (1u64 << bit);
    constant
        .data_type
        .write_to_bytes(&mut bytes, 0, word as f64, endian);
    memory.write_bytes(constant.page, constant.offset, &bytes)
}

/// Fill the main ignition map: the biggest table the INI marks as
/// ignition. Its bins span the same RPM and load range as the seeded VE
/// table. True if it was written.
pub(crate) fn seed_ignition_table(def: &EcuDefinition, memory: &mut EcuMemory) -> bool {
    let Some(table) = def
        .tables
        .values()
        .filter(|t| t.role == TableRole::Ignition && t.y_bins.is_some())
        .max_by_key(|t| (count_of(def, &t.map), t.name.clone()))
    else {
        return false;
    };
    let Some(y_bins) = table.y_bins.as_ref() else {
        return false;
    };
    let rpm = spread(count_of(def, &table.x_bins), SEED_RPM_MIN, SEED_RPM_MAX);
    let load = spread(count_of(def, y_bins), SEED_LOAD_MIN, SEED_LOAD_MAX);
    if rpm.len() < 2 || load.len() < 2 {
        return false;
    }
    let cells: Vec<f64> = load
        .iter()
        .flat_map(|l| rpm.iter().map(move |r| advance(*r, *l)))
        .collect();
    encode_constant(def, memory, &table.x_bins, &rpm)
        && encode_constant(def, memory, y_bins, &load)
        && encode_constant(def, memory, &table.map, &cells)
}

/// A street-engine spark map, in degrees before TDC: about 10° at idle,
/// climbing with RPM to the high 30s at light load, and pulled back as
/// load rises (to about 6° at idle and 25° at the top under full load). Rounded to a tenth, as a tuner would type it.
fn advance(rpm: f64, load: f64) -> f64 {
    let rise = 30.0 * (1.0 - (-(rpm - SEED_RPM_MIN).max(0.0) / 1800.0).exp());
    let load_share = ((load - SEED_LOAD_MIN) / (SEED_LOAD_MAX - SEED_LOAD_MIN)).clamp(0.0, 1.0);
    // Load takes back a third of the RPM advance, and a few degrees more.
    let degrees = 10.0 + rise * (1.0 - 0.35 * load_share) - 4.0 * load_share;
    (degrees * 10.0).round() / 10.0
}

/// The coldest and hottest point of the seeded warm-up curve, in °C.
const SEED_COLDEST: f64 = -40.0;
const SEED_HOTTEST: f64 = 110.0;

/// Fill the warm-up enrichment curve the INI's `[WueAnalyze]` points at.
/// All zeroes, it is no curve at all: nothing to show or to tune. True if
/// it was written.
pub(crate) fn seed_warmup_curve(def: &EcuDefinition, memory: &mut EcuMemory) -> bool {
    let Some(curve) = def
        .wue_analyze
        .as_ref()
        .and_then(|w| def.get_curve_by_name_or_map(&w.wue_curve_name))
    else {
        return false;
    };
    let (Some(x), Some(y)) = (
        def.constants.get(&curve.x_bins),
        def.constants.get(&curve.y_bins),
    ) else {
        return false;
    };
    let temps = spread(x.shape.element_count(), SEED_COLDEST, SEED_HOTTEST);
    if temps.len() < 2 || y.shape.element_count() != temps.len() {
        return false;
    }
    let fahrenheit = x.units.to_ascii_uppercase().contains('F');
    let bins: Vec<f64> = temps
        .iter()
        .map(|t| if fahrenheit { t * 1.8 + 32.0 } else { *t })
        .collect();
    let whole = if y.units.contains('%') { 100.0 } else { 1.0 };
    let values: Vec<f64> = temps.iter().map(|t| warmup(*t) * whole).collect();
    encode_constant(def, memory, &curve.x_bins, &bins)
        && encode_constant(def, memory, &curve.y_bins, &values)
}

/// Fuel wanted at `celsius` against a warm engine: about half as much again
/// at freezing, twice at the coldest, none extra from 70 °C.
fn warmup(celsius: f64) -> f64 {
    let cold = ((70.0 - celsius) / 110.0).clamp(0.0, 1.0);
    ((1.0 + cold.powf(1.5)) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::super::ve_model::decode_constant;
    use super::*;
    use crate::ini::{
        Constant, CurveDefinition, DataType, Endianness, Shape, TableDefinition, WueAnalyzeConfig,
    };

    fn array(name: &str, data_type: DataType, offset: u16, shape: Shape, scale: f64) -> Constant {
        Constant {
            name: name.to_string(),
            data_type,
            offset,
            shape,
            scale,
            min: -1000.0,
            max: 32000.0,
            ..Default::default()
        }
    }

    fn bits(name: &str, offset: u16, bit: u8) -> Constant {
        Constant {
            name: name.to_string(),
            data_type: DataType::U32,
            offset,
            bit_position: Some(bit),
            bit_size: Some(1),
            ..Default::default()
        }
    }

    /// A 4x3 spark map in the shape of the demo INI's: S16 cells at 0.01°,
    /// U16 bins, plus a small ignition correction table to ignore.
    fn definition() -> EcuDefinition {
        let mut def = EcuDefinition::default();
        def.endianness = Endianness::Little;
        def.page_sizes = vec![256];
        def.n_pages = 1;
        for c in [
            array(
                "ignitionTable",
                DataType::S16,
                0,
                Shape::Array2D { rows: 3, cols: 4 },
                0.01,
            ),
            array("ignitionRpmBins", DataType::U16, 40, Shape::Array1D(4), 1.0),
            array(
                "ignitionLoadBins",
                DataType::U16,
                60,
                Shape::Array1D(3),
                1.0,
            ),
            array(
                "iatCorr",
                DataType::S16,
                80,
                Shape::Array2D { rows: 2, cols: 2 },
                0.01,
            ),
            array("iatRpm", DataType::U16, 100, Shape::Array1D(2), 1.0),
            array("iatTemp", DataType::U16, 110, Shape::Array1D(2), 1.0),
            bits("isInjectionEnabled", 120, 0),
            bits("isIgnitionEnabled", 120, 1),
            bits("somethingElse", 120, 2),
        ] {
            def.constants.insert(c.name.clone(), c);
        }
        for (name, map, x, y) in [
            (
                "ignitionTableTbl",
                "ignitionTable",
                "ignitionRpmBins",
                "ignitionLoadBins",
            ),
            ("ignitionIatCorrTbl", "iatCorr", "iatRpm", "iatTemp"),
        ] {
            def.tables.insert(
                name.to_string(),
                TableDefinition {
                    name: name.to_string(),
                    map: map.to_string(),
                    x_bins: x.to_string(),
                    y_bins: Some(y.to_string()),
                    role: TableRole::Ignition,
                    ..Default::default()
                },
            );
        }
        def
    }

    #[test]
    fn the_main_spark_map_gets_bins_and_a_believable_advance() {
        let def = definition();
        let mut memory = EcuMemory::from_definition(&def);
        assert!(seed_ignition_table(&def, &mut memory));

        let rpm = decode_constant(&def, &memory, "ignitionRpmBins").unwrap();
        assert_eq!(rpm.first(), Some(&SEED_RPM_MIN));
        assert_eq!(rpm.last(), Some(&SEED_RPM_MAX));
        let cells = decode_constant(&def, &memory, "ignitionTable").unwrap();
        // Row-major, row = load: idle at light load is about 10°, high
        // RPM at light load the most, and full load pulls timing.
        assert!((cells[0] - 10.0).abs() < 0.01, "idle: {}", cells[0]);
        let light_top = cells[3];
        let full_top = cells[2 * 4 + 3];
        assert!(light_top > 30.0 && light_top < 40.0, "{light_top}");
        assert!(
            full_top < light_top,
            "load retards: {full_top} vs {light_top}"
        );
        assert!(cells.iter().all(|c| (0.0..45.0).contains(c)), "{cells:?}");
        // The small correction table is not mistaken for the main map.
        let corr = decode_constant(&def, &memory, "iatCorr").unwrap();
        assert!(corr.iter().all(|c| *c == 0.0));
    }

    #[test]
    fn fuel_and_spark_are_switched_on_and_their_neighbour_bits_left_alone() {
        let def = definition();
        let mut memory = EcuMemory::from_definition(&def);
        assert!(enable_outputs(&def, &mut memory));
        assert_eq!(memory.read_bytes(0, 120, 4), Some(&[0b011, 0, 0, 0][..]));

        // Already-set bits stay set, and setting again changes nothing.
        memory.write_bytes(0, 120, &[0b100, 0, 0, 0x80]);
        assert!(enable_outputs(&def, &mut memory));
        assert_eq!(memory.read_bytes(0, 120, 4), Some(&[0b111, 0, 0, 0x80][..]));
    }

    #[test]
    fn an_ini_without_the_flags_or_a_spark_map_is_left_alone() {
        let mut def = EcuDefinition::default();
        def.page_sizes = vec![16];
        def.n_pages = 1;
        let mut memory = EcuMemory::from_definition(&def);
        assert!(!enable_outputs(&def, &mut memory));
        assert!(!seed_ignition_table(&def, &mut memory));
        assert_eq!(memory.read_bytes(0, 0, 16), Some(&[0u8; 16][..]));
    }

    #[test]
    fn the_warm_up_curve_falls_to_no_extra_fuel() {
        let mut def = definition();
        def.constants.clear();
        for (name, data_type, offset, scale, units) in [
            ("cltBins", DataType::S08, 0, 1.0, "C"),
            ("cltCorr", DataType::U08, 20, 0.02, "ratio"),
        ] {
            let mut c = array(name, data_type, offset, Shape::Array1D(8), scale);
            c.units = units.into();
            def.constants.insert(name.into(), c);
        }
        let mut memory = EcuMemory::from_definition(&def);
        assert!(!seed_warmup_curve(&def, &mut memory), "no [WueAnalyze]");

        def.wue_analyze = Some(WueAnalyzeConfig {
            wue_curve_name: "warmup".into(),
            ..Default::default()
        });
        def.curves.insert(
            "warmup".into(),
            CurveDefinition {
                name: "warmup".into(),
                x_bins: "cltBins".into(),
                y_bins: "cltCorr".into(),
                ..Default::default()
            },
        );
        assert!(seed_warmup_curve(&def, &mut memory));
        let bins = decode_constant(&def, &memory, "cltBins").unwrap();
        let values = decode_constant(&def, &memory, "cltCorr").unwrap();
        assert!(bins.windows(2).all(|w| w[1] > w[0]));
        assert!(values.windows(2).all(|w| w[1] <= w[0]));
        assert!((values[0] - 2.0).abs() < 0.03 && (values[7] - 1.0).abs() < 0.01);
    }
}
