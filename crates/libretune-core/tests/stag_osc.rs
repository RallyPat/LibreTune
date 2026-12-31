//! Synthetic files shaped like the StagOscV2 output of Digitronic DGI 11.2.25.
//! No customer data, firmware or vendor fixtures.
use libretune_core::datalog::{format::read_log, stag_osc::convert_to_csv};
use std::io::Cursor;
use std::time::Duration;

fn recording(version: u16, width: usize) -> Vec<u8> {
    // Length-prefixed signature in a ten-byte slot, two words, two 256-byte maps.
    let mut bytes = vec![0_u8; 527 + 2 * width];
    bytes[..11].copy_from_slice(b"\x09StagOscV2\0");
    bytes[11..13].copy_from_slice(&version.to_le_bytes());
    bytes[15..527].fill(0xff);
    let r = &mut bytes[527..];
    r[1..3].copy_from_slice(&820_u16.to_le_bytes());
    r[3..5].copy_from_slice(&126_u16.to_le_bytes());
    r[5..7].copy_from_slice(&34_u16.to_le_bytes());
    r[7..9].copy_from_slice(&47_u16.to_le_bytes());
    r[9..11].copy_from_slice(&1395_u16.to_le_bytes());
    r[11..13].copy_from_slice(&32_u16.to_le_bytes());
    r[25..27].copy_from_slice(&45_u16.to_le_bytes());
    r[27..31].copy_from_slice(&51_u32.to_le_bytes());
    r[55..59].copy_from_slice(&62_u32.to_le_bytes());
    r[59] = (-7_i8) as u8;
    r[60] = 77;
    r[61..63].copy_from_slice(&81_u16.to_le_bytes());
    r[64] = 24;
    r[width + 1..width + 3].copy_from_slice(&3012_u16.to_le_bytes());
    bytes
}

#[test]
fn opens_a_stag_300_recording() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("3D Power.csv");
    for (version, width) in [
        (4, 65),
        (5, 113),
        (6, 146),
        (7, 147),
        (8, 163),
        (9, 173),
        (10, 181),
        (11, 182),
        (12, 183),
        (13, 184),
        (14, 185),
    ] {
        let bytes = recording(version, width);
        let mut csv = Vec::new();
        convert_to_csv(Cursor::new(bytes), &mut csv, 75).unwrap();
        std::fs::write(&path, csv).unwrap();
        let (channels, rows) = read_log(&path).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].timestamp, Duration::ZERO);
        assert_eq!(rows[1].timestamp, Duration::from_millis(75));
        let index = |name| channels.iter().position(|c| c == name).unwrap();
        let first = |name| rows[0].values[index(name)];
        assert_eq!(first("stag_rpm"), 820.0);
        assert_eq!(rows[1].values[index("stag_rpm")], 3012.0);
        assert_eq!(first("stag_gas_bar"), 1.26);
        assert_eq!(first("stag_map_bar"), 0.34);
        assert_eq!(first("stag_lambda1_v"), 0.47);
        assert_eq!(first("stag_lambda2_v"), 0.81);
        assert_eq!(first("stag_battery_v"), 13.95);
        assert_eq!(first("stag_petrol1_ms"), 3.2);
        assert_eq!(first("stag_petrol8_ms"), 4.5);
        assert_eq!(first("stag_gas1_ms"), 5.1);
        assert_eq!(first("stag_gas8_ms"), 6.2);
        assert_eq!(first("stag_gas_c"), -7.0);
        assert_eq!(first("stag_reducer_c"), 77.0);
        assert_eq!(first("stag_load_pct"), 24.0);
    }
}

#[test]
fn rejects_foreign_and_incomplete_recordings_and_missing_timing() {
    let bytes = recording(14, 185);
    for end in [0, 10, 14, 526, 527, 528, 711, bytes.len() - 1] {
        assert!(convert_to_csv(Cursor::new(&bytes[..end]), Vec::new(), 100).is_err());
    }
    for v in [0, 2, 3, 15, u16::MAX] {
        assert!(convert_to_csv(Cursor::new(recording(v, 185)), Vec::new(), 100).is_err());
    }
    assert!(convert_to_csv(Cursor::new(&bytes), Vec::new(), 0).is_err());
    let mut other = bytes;
    other[..8].copy_from_slice(b"Ugic_Osc");
    assert!(convert_to_csv(Cursor::new(other), Vec::new(), 100).is_err());
}
