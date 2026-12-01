//! The `FuelTrim` table role, resolved from real INIs.
//!
//! The unit tests in `ini/mod.rs` cover the name rule on its own. These parse
//! whole INIs to show the rule fires on the tables a real definition declares,
//! and, just as importantly, that it stays quiet on INIs from other platforms.
//!
//! The INIs come from a local reference corpus. A missing corpus makes these
//! tests FAIL rather than skip: a test that silently passes when it has no
//! data proves nothing, which is how a wrong table name survived last time.
//! Set `LIBRETUNE_TEST_INI_DIR` to use a corpus in another location.

use libretune_core::ini::{set_default_symbols, EcuDefinition, TableRole};
use std::path::PathBuf;

fn corpus_dir() -> PathBuf {
    std::env::var("LIBRETUNE_TEST_INI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("C:/Users/Mark/Downloads/ecuDef"))
}

fn load(file: &str) -> EcuDefinition {
    let path = corpus_dir().join(file);
    assert!(
        path.exists(),
        "reference corpus INI not found: {}. Set LIBRETUNE_TEST_INI_DIR.",
        path.display()
    );
    set_default_symbols(Vec::<String>::new());
    EcuDefinition::from_file(&path).unwrap_or_else(|e| panic!("{file} failed to parse: {e}"))
}

/// `(table name, cylinder)` for every table inferred to be a fuel trim.
fn fuel_trims(def: &EcuDefinition) -> Vec<(String, u8)> {
    let mut v: Vec<(String, u8)> = def
        .tables
        .values()
        .filter_map(|t| match t.role {
            TableRole::FuelTrim { cylinder } => Some((t.name.clone(), cylinder)),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

/// Speeduino 202501 declares eight per-cylinder trim tables. Parsing the real
/// file shows the role is inferred from what `[TableEditor]` actually says,
/// with each table carrying its own cylinder number.
#[test]
fn speeduino_trim_tables_get_the_cylinder_from_their_name() {
    let def = load("speeduino202501.ini");
    let trims = fuel_trims(&def);

    let expected: Vec<(String, u8)> = (1..=8)
        .map(|n| (format!("fuelTrimTable{n}Tbl"), n))
        .collect();
    assert_eq!(
        trims, expected,
        "every declared trim table should be labelled"
    );
}

/// Guard against the role leaking onto tables that merely look similar. On
/// the same Speeduino INI, the VE and AFR tables keep their own roles.
#[test]
fn speeduino_ve_and_afr_tables_are_not_trim_tables() {
    let def = load("speeduino202501.ini");
    for t in def.tables.values() {
        let lname = t.name.to_lowercase();
        if lname.starts_with("vetable") || lname.starts_with("afrtable") {
            assert!(
                !matches!(t.role, TableRole::FuelTrim { .. }),
                "{} must not be labelled a trim table (got {:?})",
                t.name,
                t.role
            );
        }
    }
}

/// rusEFI/FOME INIs contain the substring `fuelTrim` (the scalar
/// `noFuelTrimAfterDfcoTime`) but declare no per-cylinder trim tables, so
/// nothing there may be labelled one.
#[test]
fn rusefi_ini_labels_nothing_as_a_fuel_trim() {
    let def = load("rusEFImaster.2024.02.08.proteus_f7.2515080028.ini");
    assert!(
        !def.tables.is_empty(),
        "sanity: the corpus INI should declare tables"
    );
    assert_eq!(
        fuel_trims(&def),
        Vec::<(String, u8)>::new(),
        "a non-Speeduino INI must not gain fuel-trim roles"
    );
}
