//! Whether a tune's raw pages can be read with a definition.
//!
//! A tune file holds its values twice: by name, and as the ECU's pages. The
//! pages are only bytes, and another firmware version can keep other
//! settings at the same places of a page of the same size. Read with the
//! wrong definition they give wrong values without any sign of it, so they
//! are used only where the definition the tune was saved with
//! ([`TuneFile::constant_manifest`]) puts everything where the current one
//! does. Elsewhere the named values are used.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::migration::ConstantChange;
use super::{ConstantManifestEntry, TuneFile, TuneValue};
use crate::ini::signature::is_same_firmware;
use crate::ini::{Constant, DataType, EcuDefinition, Shape};

/// Two scales this close are the same number, written differently.
const SAME: f64 = 1e-9;

/// The part of its page `constant` takes, where its type and offset don't
/// say: an array's shape or a bit field's bits.
pub(crate) fn extent(constant: &Constant) -> Option<String> {
    match (&constant.data_type, &constant.shape) {
        (DataType::Bits, _) => Some(format!(
            "bit {}, {} long",
            constant.bit_position.unwrap_or(0),
            constant.bit_size.unwrap_or(1)
        )),
        (_, Shape::Array1D(n)) => Some(n.to_string()),
        (_, Shape::Array2D { rows, cols }) => Some(format!("{rows}x{cols}")),
        (_, Shape::Scalar) => None,
    }
}

/// The first bit and the length [`extent`] gives for a bit field.
fn bits_of(extent: &str) -> Option<(usize, usize)> {
    let (first, length) = extent
        .strip_prefix("bit ")?
        .strip_suffix(" long")?
        .split_once(", ")?;
    Some((first.parse().ok()?, length.parse().ok()?))
}

/// The number a bit field holds on its page.
fn option_number(entry: &ConstantManifestEntry, page: &[u8]) -> Option<u32> {
    let (first, length) = bits_of(entry.extent.as_deref()?)?;
    (first..first + length.min(32))
        .enumerate()
        .try_fold(0, |number, (i, bit)| {
            let byte = page.get(usize::from(entry.offset) + bit / 8)?;
            Some(number | u32::from(byte >> (bit % 8) & 1) << i)
        })
}

/// Before [`fit_to`]: the options on pages it will drop are carried over by
/// name, and firmware renames them. One `def` has no such name for keeps its
/// number, which nearly always means what it did. Returns those, and the
/// ones that couldn't be kept, for the user to check.
pub fn rename_options(def: &EcuDefinition, tune: &mut TuneFile) -> Vec<ConstantChange> {
    let fit = pages_that_fit(def, tune);
    let mut renamed = Vec::new();
    for old in tune.constant_manifest.iter().flatten() {
        let (Some(page), Some(new)) = (tune.pages.get(&old.page), def.constants.get(&old.name))
        else {
            continue;
        };
        let Some(TuneValue::String(name)) = tune.constants.get(&old.name) else {
            continue;
        };
        if fit.contains(&old.page)
            || new.data_type != DataType::Bits
            || new.is_pc_variable
            || new.bit_options.iter().any(|o| o.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let number = option_number(old, page);
        // A slot without a name is saved as its number.
        if number.is_some_and(|n| name.trim() == n.to_string()) {
            continue;
        }
        let kept = number.filter(|n| new.bit_size.is_none_or(|bits| bits >= 32 || n >> bits == 0));
        let what = match kept {
            Some(n) => {
                let now = new.bit_label_for_value(n);
                // Kept all the same: anything else would be another option,
                // and look like one that was picked.
                let gone = !new.bit_options.is_empty() && now == n.to_string();
                let what = match gone {
                    true => {
                        format!("\"{name}\" (option {n}) isn't an option any more: set it again")
                    }
                    false => format!("\"{name}\" is option {n}, now \"{now}\""),
                };
                let value = match new.bit_value_for_label(&now) {
                    Some(same) if same == n => TuneValue::String(now),
                    _ => TuneValue::Scalar(f64::from(n)),
                };
                tune.constants.insert(old.name.clone(), value);
                what
            }
            None => {
                let what = format!("\"{name}\" isn't an option any more: set it again");
                tune.constants.remove(&old.name);
                what
            }
        };
        renamed.push(ConstantChange::new(old, new, what));
    }
    renamed
}

fn by_page(
    manifest: &[ConstantManifestEntry],
) -> HashMap<u8, BTreeMap<&str, &ConstantManifestEntry>> {
    let mut pages: HashMap<u8, BTreeMap<&str, &ConstantManifestEntry>> = HashMap::new();
    for entry in manifest {
        pages
            .entry(entry.page)
            .or_default()
            .insert(&entry.name, entry);
    }
    pages
}

/// The pages of `tune` whose bytes mean in `def` what they meant when the
/// tune was saved. A tune that doesn't say how it was laid out fits only
/// the very firmware it names.
pub fn pages_that_fit(def: &EcuDefinition, tune: &TuneFile) -> HashSet<u8> {
    let known = |page: &u8| (*page as usize) < def.page_sizes.len();
    let Some(saved) = &tune.constant_manifest else {
        let same = is_same_firmware(
            &tune.signature,
            &def.signature,
            def.signature_prefix.as_deref(),
        );
        return tune.pages.keys().copied().filter(|_| same).collect();
    };
    // The same firmware read in other units (`#if CELSIUS`) scales the same
    // bytes differently; other firmware with another scale stores others.
    let same_firmware = tune
        .ini_metadata
        .as_ref()
        .is_some_and(|m| m.signature.trim() == def.signature.trim());
    let same = |old: &ConstantManifestEntry, new: &ConstantManifestEntry| {
        let place = old.data_type == new.data_type
            && old.offset == new.offset
            // Not written by versions before this check.
            && (old.extent.is_none() || old.extent == new.extent);
        // A scale worked out from the tune's own values isn't the layout's.
        let worked_out = def
            .constants
            .get(&new.name)
            .is_some_and(|c| c.scale_expr.is_some() || c.translate_expr.is_some());
        place
            && (same_firmware
                || worked_out
                || ((old.scale - new.scale).abs() <= SAME
                    && (old.translate - new.translate).abs() <= SAME))
    };
    let current = def.generate_constant_manifest();
    let (saved, current) = (by_page(saved), by_page(&current));
    let none = BTreeMap::new();
    tune.pages
        .keys()
        .copied()
        .filter(known)
        .filter(|page| {
            let old = saved.get(page).unwrap_or(&none);
            let new = current.get(page).unwrap_or(&none);
            old.len() == new.len()
                && old
                    .iter()
                    .all(|(name, o)| new.get(name).is_some_and(|n| same(o, n)))
        })
        .collect()
}

/// Note in `tune` that its pages are laid out as `def` says.
pub fn mark_layout(tune: &mut TuneFile, def: &EcuDefinition, ini_name: &str) {
    tune.ini_metadata = Some(def.generate_ini_metadata(ini_name));
    tune.constant_manifest = Some(def.generate_constant_manifest());
}

/// Make `tune` one of `def`'s: pages laid out another way are dropped, and
/// their values stay by name. Returns whether there were any, or why the
/// tune can't be read with `def` (it is unchanged then).
pub fn fit_to(def: &EcuDefinition, tune: &mut TuneFile) -> Result<bool, String> {
    let fit = pages_that_fit(def, tune);
    let moved = tune
        .pages
        .iter()
        .any(|(page, bytes)| !fit.contains(page) && bytes.iter().any(|b| *b != 0));
    if moved
        && !tune
            .constants
            .keys()
            .any(|name| def.constants.get(name).is_some_and(|c| !c.is_pc_variable))
    {
        return Err(format!(
            "It was saved for other firmware ({}) and holds only a copy of that ECU's memory, not the settings by name, so it can't be read with the definition for {}.",
            tune.signature, def.signature
        ));
    }
    tune.pages.retain(|page, _| fit.contains(page));
    if moved {
        for name in tune.constants.keys() {
            if let Some(constant) = def.constants.get(name) {
                tune.constant_pages.insert(name.clone(), constant.page);
            }
        }
    }
    let ini_name = match &tune.ini_metadata {
        Some(m) if !m.name.is_empty() => m.name.clone(),
        _ => "definition.ini".to_string(),
    };
    mark_layout(tune, def, &ini_name);
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::{fit_to, mark_layout, pages_that_fit, rename_options};
    use crate::ini::EcuDefinition;
    use crate::tune::{TuneFile, TuneValue};

    const INI: &str = r#"
[MegaTune]
signature = "layout 1"

[Constants]
endianness = little
nPages = 2
pageSize = 16, 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
flag = bits, U08, 1, [0:1], "a", "b", "c", "d"
row = array, U08, 2, [4], "%", 1, 0, 0, 255, 0
page = 2
other = scalar, U08, 0, "", 1, 0, 0, 255, 0
"#;

    fn ini(changes: &[(&str, &str)]) -> EcuDefinition {
        let mut text = INI.to_string();
        for (from, to) in changes {
            assert!(text.contains(from), "{from}");
            text = text.replace(from, to);
        }
        EcuDefinition::from_str(&text).unwrap()
    }

    /// A tune with both pages, saved with [`INI`].
    fn saved() -> TuneFile {
        let def = ini(&[]);
        let mut tune = TuneFile::new("layout 1");
        tune.set_page(0, vec![1; 16]);
        tune.set_page(1, vec![2; 16]);
        tune.set_constant("reqFuel", TuneValue::Scalar(0.1));
        mark_layout(&mut tune, &def, "definition.ini");
        tune
    }

    fn fits(changes: &[(&str, &str)]) -> Vec<u8> {
        // As it comes back from a file.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.msq");
        saved().save(&path).unwrap();
        let tune = TuneFile::load(&path).unwrap();
        let mut pages: Vec<u8> = pages_that_fit(&ini(changes), &tune).into_iter().collect();
        pages.sort();
        pages
    }

    const NEWER: (&str, &str) = ("layout 1", "layout 2");

    #[test]
    fn a_new_version_that_moved_nothing_keeps_every_page() {
        assert_eq!(fits(&[]), [0, 1]);
        assert_eq!(fits(&[NEWER]), [0, 1]);
        assert_eq!(fits(&[NEWER, ("\"ms\"", "\"msec\"")]), [0, 1]);
    }

    #[test]
    fn any_change_of_place_or_meaning_drops_only_its_page() {
        for change in [
            ("reqFuel = scalar, U08, 0", "reqFuel = scalar, U08, 9"),
            ("reqFuel = scalar, U08, 0", "reqFuel = scalar, S08, 0"),
            ("reqFuel = scalar", "reqFuelNew = scalar"),
            ("\"ms\", 0.1", "\"ms\", 0.01"),
            ("[0:1]", "[2:3]"),
            ("[4]", "[2]"),
            (
                "page = 2\n",
                "added = scalar, U08, 12, \"\", 1, 0, 0, 255, 0\npage = 2\n",
            ),
        ] {
            assert_eq!(fits(&[NEWER, change]), [1], "{change:?}");
            // Whatever the signature says.
            if !change.1.contains("0.01") {
                assert_eq!(fits(&[change]), [1], "{change:?}");
            }
        }
    }

    #[test]
    fn the_same_firmware_in_other_units_keeps_its_bytes() {
        assert_eq!(fits(&[("\"ms\", 0.1", "\"s\", 0.0001")]), [0, 1]);
    }

    #[test]
    fn without_a_layout_only_the_same_firmware_fits() {
        let mut tune = saved();
        tune.constant_manifest = None;
        tune.ini_metadata = None;
        assert_eq!(pages_that_fit(&ini(&[]), &tune).len(), 2);
        assert!(pages_that_fit(&ini(&[NEWER]), &tune).is_empty());
        // As connecting tells it.
        tune.signature = "Layout-1".into();
        assert_eq!(pages_that_fit(&ini(&[]), &tune).len(), 2);
    }

    #[test]
    fn a_renamed_option_is_found_by_its_number() {
        let moved = ("reqFuel = scalar, U08, 0", "reqFuel = scalar, U08, 9");
        let from = |stored: u8, name: &str, change: (&str, &str)| {
            let mut tune = saved();
            tune.pages.get_mut(&0).unwrap()[1] = stored;
            tune.set_constant("flag", TuneValue::String(name.into()));
            let renamed = rename_options(&ini(&[NEWER, moved, change]), &mut tune);
            let said = renamed.first().map(|c| c.change_description.clone());
            (tune.constants.remove("flag"), said)
        };
        let is = |text: &str| Some(TuneValue::String(text.into()));

        let (value, said) = from(2, "c", ("\"c\"", "\"see\""));
        assert_eq!(value, is("see"));
        assert_eq!(said.unwrap(), "\"c\" is option 2, now \"see\"");
        // Two options that share a name are told apart by the number only.
        let (value, _) = from(2, "c", ("\"c\", \"d\"", "\"a\", \"d\""));
        assert_eq!(value, Some(TuneValue::Scalar(2.0)));
        // The new definition has nothing there.
        let (value, said) = from(2, "c", ("\"c\"", "\"INVALID\""));
        assert_eq!(value, is("2"));
        assert!(said.unwrap().contains("set it again"));
        // Found by name, wherever it went.
        let (value, said) = from(2, "c", ("\"b\", \"c\"", "\"c\", \"b\""));
        assert_eq!((value, said), (is("c"), None));
        // A slot with no name, saved as its number.
        let (value, said) = from(3, "3", ("\"d\"", "\"INVALID\""));
        assert_eq!((value, said), (is("3"), None));
        // No room for the number any more.
        let (value, said) = from(
            2,
            "c",
            ("[0:1], \"a\", \"b\", \"c\", \"d\"", "[0:0], \"a\", \"b\""),
        );
        assert_eq!(value, None);
        assert!(said.unwrap().contains("set it again"));
    }

    #[test]
    fn pages_that_dont_fit_give_way_to_the_names() {
        let newer = ini(&[
            NEWER,
            ("reqFuel = scalar, U08, 0", "reqFuel = scalar, U08, 9"),
        ]);
        let mut tune = saved();
        assert_eq!(fit_to(&newer, &mut tune), Ok(true));
        assert_eq!(tune.pages.keys().collect::<Vec<_>>(), [&1]);
        assert!(tune.constants.contains_key("reqFuel"));
        // Now it is the newer definition's.
        assert_eq!(fit_to(&newer, &mut tune), Ok(false));

        // Without names there is nothing to read it by.
        let mut raw = saved();
        raw.constants.clear();
        let e = fit_to(&newer, &mut raw).unwrap_err();
        assert!(e.contains("layout 1") && e.contains("layout 2"), "{e}");
        assert_eq!(raw.pages.len(), 2);
    }
}
