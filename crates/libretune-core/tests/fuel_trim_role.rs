//! The `FuelTrim` table role, resolved from real INIs.
//!
//! The unit tests in `ini/mod.rs` cover the name rule on its own. These parse
//! whole INIs to show the rule fires on the tables a real definition declares,
//! and, just as importantly, that it stays quiet on INIs from other platforms.
//!
//! The INIs are tracked excerpts under `fixtures/fuel_trim_role/`, copied
//! verbatim from the reference corpus: the `[MegaTune]` identity, the
//! constants and symbols the tables are built from, the `[VeAnalyze]` that
//! gives VE/AFR tables their roles, and the `[TableEditor]` blocks under
//! test. They are parsed with the real parser over exactly the lines the full
//! file has for those parts, so the result is the same as parsing the whole
//! thing - which `fixture_matches_the_full_corpus_ini` checks whenever the
//! full corpus is available.
//!
//! A missing fixture makes these tests FAIL rather than skip: a test that
//! silently passes when it has no data proves nothing, which is how a wrong
//! table name survived last time. Being tracked, the fixtures are present in
//! every checkout and on every CI runner, so that rule costs nothing.
//! Set `LIBRETUNE_TEST_INI_DIR` to a corpus to also run the parity check.

use libretune_core::ini::{set_default_symbols, EcuDefinition, TableRole};
use std::path::{Path, PathBuf};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fuel_trim_role")
}

/// The full reference corpus, when one is configured or in its usual place.
fn corpus_dir() -> Option<PathBuf> {
    let dir = std::env::var("LIBRETUNE_TEST_INI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("C:/Users/Mark/Downloads/ecuDef"));
    dir.is_dir().then_some(dir)
}

/// Parse a tracked fixture. The path is built from `CARGO_MANIFEST_DIR`, so it
/// resolves on any OS and from any working directory.
fn load(fixture: &str) -> EcuDefinition {
    let path = fixtures_dir().join(fixture);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("tracked fixture INI not found: {} ({e})", path.display()));
    set_default_symbols(Vec::<String>::new());
    EcuDefinition::from_str(&text).unwrap_or_else(|e| panic!("{fixture} failed to parse: {e}"))
}

/// Parse a whole file from the corpus, for the parity check.
fn load_corpus(file: &str) -> Option<EcuDefinition> {
    let path = corpus_dir()?.join(file);
    set_default_symbols(Vec::<String>::new());
    Some(EcuDefinition::from_file(&path).unwrap_or_else(|e| panic!("{file} failed to parse: {e}")))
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

/// Speeduino 202501 declares eight per-cylinder trim tables. Parsing a real
/// file shows the role is inferred from what `[TableEditor]` actually says,
/// with each table carrying its own cylinder number.
#[test]
fn speeduino_trim_tables_get_the_cylinder_from_their_name() {
    let def = load("speeduino_202501_trims.ini");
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
    let def = load("speeduino_202501_trims.ini");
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

/// rusEFI/FOME *do* have per-cylinder trims - this INI declares twelve
/// (`fuelTrimTbl1`..`12`, "Fuel trim cyl N") plus the scalar
/// `noFuelTrimAfterDfcoTime` - but under a name shape `fuel_trim_cylinder`
/// does not match (it knows Speeduino's `fuelTrimTable{n}Tbl` and MS3's
/// `inj_trim{a..h}Tbl`). So nothing there is labelled a trim today. This
/// pins that the rule is strict about the name rather than firing on the
/// substring `fuelTrim`; supporting rusEFI's trims would be a deliberate
/// addition to the rule, with its own per-cylinder AFR story.
#[test]
fn rusefi_ini_labels_nothing_as_a_fuel_trim() {
    let def = load("rusefi_proteus_f7_trims.ini");
    assert!(
        !def.tables.is_empty(),
        "sanity: the INI should declare tables"
    );
    assert_eq!(
        fuel_trims(&def),
        Vec::<(String, u8)>::new(),
        "a non-Speeduino INI must not gain fuel-trim roles"
    );
}

/// `(name, role)` for a definition's tables, sorted, for comparison.
fn roles(def: &EcuDefinition) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = def
        .tables
        .values()
        .map(|t| (t.name.clone(), format!("{:?}", t.role)))
        .collect();
    v.sort();
    v
}

/// Every fixture must parse to the same thing the full corpus INI does, for
/// every table the fixture contains. That is what makes an excerpt a faithful
/// stand-in: without it a fixture could drop a section, lose a table's real
/// role, and still let the tests above pass for the wrong reason. Runs only
/// where the corpus is present (see `corpus_dir`); on CI the fixtures
/// themselves are the data.
fn assert_fixture_matches_corpus(fixture: &str, corpus_file: &str) {
    let Some(full) = load_corpus(corpus_file) else {
        eprintln!("corpus INI not available; skipping parity check for {fixture}");
        return;
    };
    let fx = load(fixture);
    let full_roles = roles(&full);
    let fixture_roles = roles(&fx);
    for (name, role) in &fixture_roles {
        let actual = full_roles
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("{name} is in the fixture but not in {corpus_file}"));
        assert_eq!(
            role, actual,
            "{name} has a different role in the fixture than in {corpus_file}; \
             the fixture has drifted from the real INI"
        );
    }
    assert_eq!(
        fuel_trims(&fx),
        fuel_trims(&full),
        "{fixture} and {corpus_file} disagree on which tables are trims"
    );
}

#[test]
fn fixture_matches_the_full_corpus_ini() {
    assert_fixture_matches_corpus("speeduino_202501_trims.ini", "speeduino202501.ini");
    assert_fixture_matches_corpus(
        "rusefi_proteus_f7_trims.ini",
        "rusEFImaster.2024.02.08.proteus_f7.2515080028.ini",
    );
}
