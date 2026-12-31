//! A tune made for other firmware than the definition describes: after a
//! firmware update, or when an older tune file is opened.
//!
//! A tune holds its settings by name, and can hold raw page images as well.
//! The images only make sense under the layout they were saved with, so they
//! are used for the same firmware only; other firmware takes the settings by
//! name. A setting whose type or shape changed isn't converted: the ECU keeps
//! its own value, and the user gets a list ([`CarriedOver::left`]).
//!
//! Such a tune stays a tune for the old firmware, its signature and list of
//! constants included, until the user settles it with the ECU (`use_project_tune`
//! or `use_ecu_tune`). That way it can be opened, edited and saved in between
//! without anything being taken for a value of the new firmware.

use crate::signature::normalize_signature;
use crate::Backend;
use libretune_core::ini::{Constant, DataType, DialogComponent, EcuDefinition, EcuType};
use libretune_core::tune::{TuneFile, TuneValue};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

/// A tune that comes from other firmware, for the user to decide about.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CarriedOver {
    /// Signature of the firmware the tune was made for.
    pub from: String,
    /// Signature of the firmware the definition describes.
    pub to: String,
    /// Another version of the same firmware, rather than another project's
    /// (rusEFI, FOME, epicEFI, Speeduino… are separate ones).
    pub same_firmware: bool,
    /// What isn't brought over, by label.
    pub left: Vec<LeftBehind>,
}

/// A setting of the old tune that isn't brought over.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct LeftBehind {
    pub why: WhyLeft,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WhyLeft {
    /// Its type, size or choices are different: the ECU's value stays.
    Changed,
    /// The new firmware doesn't have it.
    Gone,
}

fn same(a: &str, b: &str) -> bool {
    normalize_signature(a) == normalize_signature(b)
}

/// The tune says it's for the firmware `def` describes.
pub fn is_for(def: &EcuDefinition, tune: &TuneFile) -> bool {
    same(&tune.signature, &def.signature)
}

/// The tune's page images were saved under `def`'s layout. The signature and
/// the metadata must agree: a tune file where they don't was changed in one
/// of the two only, and its images may be either one's.
fn has_images_for(def: &EcuDefinition, tune: &TuneFile) -> bool {
    is_for(def, tune)
        && tune
            .ini_metadata
            .as_ref()
            .is_none_or(|m| same(&m.signature, &def.signature))
}

/// `tune` as it can be used under `def`: unchanged for the same firmware.
/// Else without its page images, and without the values of settings that
/// changed type or shape.
pub fn fit_to(def: &EcuDefinition, mut tune: TuneFile) -> TuneFile {
    if has_images_for(def, &tune) {
        return tune;
    }
    let changed = changed_names(def, &tune);
    tune.pages.clear();
    tune.constants.retain(|name, _| !changed.contains(name));
    tune
}

/// Settings both firmwares have, whose value in `tune` doesn't fit `def`'s:
/// another type, another size, or a choice that is no longer there.
fn changed_names(def: &EcuDefinition, tune: &TuneFile) -> BTreeSet<String> {
    let old_types: HashMap<&str, &str> = tune
        .constant_manifest
        .iter()
        .flatten()
        .map(|e| (e.name.as_str(), e.data_type.as_str()))
        .collect();
    def.constants
        .iter()
        .filter(|(_, c)| !c.is_pc_variable)
        .filter(|(name, c)| {
            let old_type = old_types.get(name.as_str());
            if old_type.is_some_and(|t| *t != format!("{:?}", c.data_type)) {
                return true;
            }
            match tune.constants.get(*name) {
                Some(value) => !fits(c, value),
                // Listed but without a value: it was left behind before.
                None => old_type.is_some(),
            }
        })
        .map(|(name, _)| name.clone())
        .collect()
}

fn fits(constant: &Constant, value: &TuneValue) -> bool {
    if constant.data_type == DataType::Bits {
        let choices = 1u64 << constant.bit_size.unwrap_or(1).min(32);
        let in_range = |v: f64| v >= 0.0 && v < choices as f64;
        return match value {
            // By name. A number is one LibreTune wrote for a value without a
            // name (`bit_label_for_value`), and fits while it still has none:
            // "4" that is no longer a choice must not be read as the number of
            // one, which is another choice.
            TuneValue::String(label) => {
                constant
                    .bit_options
                    .iter()
                    .any(|o| o != "INVALID" && o.eq_ignore_ascii_case(label))
                    || label.trim().parse::<u32>().is_ok_and(|number| {
                        in_range(number.into())
                            && constant.bit_label_for_value(number) == label.trim()
                    })
            }
            TuneValue::Scalar(v) => in_range(*v),
            TuneValue::Array(a) => a.first().copied().is_some_and(in_range),
            TuneValue::Bool(_) => true,
        };
    }
    let size = constant.shape.element_count();
    match value {
        TuneValue::String(text) => {
            constant.data_type == DataType::String && text.len() <= constant.size_bytes()
        }
        _ if constant.data_type == DataType::String => false,
        TuneValue::Array(values) => values.len() == size,
        TuneValue::Scalar(_) => size == 1,
        TuneValue::Bool(_) => false,
    }
}

/// What bringing `tune` over to `def` means. `None` when the tune is for this
/// firmware, or doesn't say which one it's for.
pub fn carried_over(def: &EcuDefinition, tune: &TuneFile) -> Option<CarriedOver> {
    if is_for(def, tune) || tune.signature.trim().is_empty() {
        return None;
    }
    let labels = labels(def);
    let mut left: BTreeSet<LeftBehind> = changed_names(def, tune)
        .into_iter()
        .map(|name| LeftBehind {
            why: WhyLeft::Changed,
            label: labels.get(&name).cloned().unwrap_or(name),
        })
        .collect();
    let had: Vec<&String> = match &tune.constant_manifest {
        Some(manifest) => manifest.iter().map(|e| &e.name).collect(),
        None => tune.constants.keys().collect(),
    };
    left.extend(
        had.into_iter()
            .filter(|name| {
                !def.constants.contains_key(*name) && !tune.pc_variables.contains_key(*name)
            })
            .map(|name| LeftBehind {
                why: WhyLeft::Gone,
                label: name.clone(),
            }),
    );
    Some(CarriedOver {
        from: tune.signature.trim().to_string(),
        to: def.signature.trim().to_string(),
        same_firmware: same_firmware(&tune.signature, &def.signature),
        left: left.into_iter().collect(),
    })
}

fn same_firmware(from: &str, to: &str) -> bool {
    match (EcuType::detect(from, None), EcuType::detect(to, None)) {
        // One we don't know: its signature still starts with its name.
        (EcuType::Unknown, EcuType::Unknown) => {
            let name = |s: &str| normalize_signature(s).split(' ').next().map(String::from);
            name(from) == name(to)
        }
        (a, b) => a == b,
    }
}

/// What the definition calls its constants: a table's or curve's values and
/// axes by its title, the rest by their label in a dialog.
fn labels(def: &EcuDefinition) -> HashMap<String, String> {
    let mut labels = HashMap::new();
    let mut add = |name: &str, label: &str| {
        let label = label.trim().trim_end_matches(':').trim();
        if !name.is_empty() && !label.is_empty() {
            labels
                .entry(name.to_string())
                .or_insert_with(|| label.to_string());
        }
    };
    let mut tables: Vec<_> = def.tables.values().collect();
    tables.sort_by(|a, b| a.name.cmp(&b.name));
    for t in tables {
        add(&t.map, &t.title);
        add(&t.x_bins, &t.title);
        add(t.y_bins.as_deref().unwrap_or_default(), &t.title);
    }
    let mut curves: Vec<_> = def.curves.values().collect();
    curves.sort_by(|a, b| a.name.cmp(&b.name));
    for c in curves {
        add(&c.x_bins, &c.title);
        add(&c.y_bins, &c.title);
    }
    let mut dialogs: Vec<_> = def.dialogs.values().collect();
    dialogs.sort_by(|a, b| a.name.cmp(&b.name));
    for component in dialogs.iter().flat_map(|d| &d.components) {
        match component {
            DialogComponent::Field { label, name, .. }
            | DialogComponent::Checkbox { label, name, .. }
            | DialogComponent::Slider { label, name, .. } => add(name, label),
            _ => {}
        }
    }
    labels
}

impl Backend {
    /// Before `new` replaces the loaded definition: when it is for other
    /// firmware, write the open tune down by name while the definition it
    /// belongs to is still loaded, and keep it as a restore point. A project
    /// without a tune has nothing to keep. True when `new` is for other
    /// firmware.
    pub(crate) async fn keep_tune_of_old_firmware(
        &self,
        new: &EcuDefinition,
    ) -> Result<bool, String> {
        {
            let def = self.definition.lock().await;
            match def.as_ref() {
                Some(old) if !same(&old.signature, &new.signature) => {}
                _ => return Ok(false),
            }
        }
        if !self.has_tune_values().await {
            return Ok(true);
        }
        let in_project = self.current_project.lock().await.is_some();
        if in_project {
            self.save_tune_to_project()
                .await
                .map_err(|e| format!("Couldn't save the tune before the change: {e}"))?;
        }
        {
            let def = self.definition.lock().await;
            let cache = self.tune_cache.lock().await;
            let mut tune = self.current_tune.lock().await;
            if let (Some(def), Some(tune)) = (def.as_ref(), tune.as_mut()) {
                if !in_project {
                    crate::save_tune::write_down(tune, cache.as_ref(), def, "unknown.ini");
                }
                if !is_for(def, tune) {
                    // Never brought over: the images are this definition's.
                    tune.pages.clear();
                }
            }
        }
        if in_project {
            crate::restore_points::create_restore_point_internal(self).await?;
        }
        Ok(true)
    }

    /// The open tune holds a value: by name, or as a page image.
    async fn has_tune_values(&self) -> bool {
        let cache = self.tune_cache.lock().await;
        let tune = self.current_tune.lock().await;
        let Some(tune) = tune.as_ref() else {
            return false;
        };
        !tune.constants.is_empty()
            || tune
                .pages
                .values()
                .any(|p| crate::tune_apply::page_has_content(p))
            || cache.as_ref().is_some_and(|c| {
                (0..c.page_count())
                    .filter_map(|p| c.get_page(p))
                    .any(crate::tune_apply::page_has_content)
            })
    }

    /// The project's tune, when it was made for other firmware than the
    /// definition describes and hasn't been brought over.
    pub async fn loaded_from_other_firmware(&self) -> Option<CarriedOver> {
        let def = self.definition.lock().await;
        let project = self.current_project.lock().await;
        carried_over(def.as_ref()?, project.as_ref()?.current_tune.as_ref()?)
    }

    /// Before the project's `tune` for other firmware is replaced: make sure
    /// a restore point holds it. The update to the new definition made one
    /// (see [`Self::keep_tune_of_old_firmware`]); a definition that was
    /// replaced outside LibreTune, or an older tune file, has none yet.
    pub(crate) async fn keep_carried_tune(&self, tune: &TuneFile) -> Result<(), String> {
        let mut project = self.current_project.lock().await;
        let Some(project) = project.as_mut() else {
            return Ok(());
        };
        let newest = project
            .list_restore_points()
            .map_err(|e| format!("Failed to list restore points: {e}"))?
            .into_iter()
            .next();
        let kept = newest
            .and_then(|p| TuneFile::load(&p.path).ok())
            .is_some_and(|kept| same(&kept.signature, &tune.signature));
        if kept {
            return Ok(());
        }
        let open = project.current_tune.replace(tune.clone());
        let made = project.create_restore_point();
        project.current_tune = open;
        made.map(|_| ())
            .map_err(|e| format!("Failed to create restore point: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{carried_over, fit_to, CarriedOver, LeftBehind, WhyLeft};
    use crate::events::{Event, TuneMismatchPages};
    use crate::test_fixtures::{
        connect_simulator, ecu_page, make_project, parse, sample_tune, session_with_project,
        INI_SYMBOLS, NEWER_INI, TEST_INI,
    };
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::ini::EcuDefinition;
    use libretune_core::simulator::EcuSimulator;
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::path::PathBuf;
    use std::sync::Arc;
    use tempfile::TempDir;

    /// The page of the old firmware's tune: reqFuel 12.0, 4 cylinders, VE
    /// 10 to 40, and bytes no setting has.
    const OLD_PAGE: [u8; 16] = [
        120, 3, 10, 20, 30, 40, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE,
    ];

    /// What the new firmware starts with: boost limit 200, reqFuel 5.0, 6
    /// cylinders, VE 50.
    const NEW_DEFAULTS: [u8; 16] = [200, 50, 5, 50, 50, 50, 50, 50, 50, 0, 0, 0, 0, 0, 0, 0];

    fn scalar(tune: &TuneFile, name: &str) -> Option<f64> {
        match tune.constants.get(name) {
            Some(TuneValue::Scalar(v)) => Some(*v),
            _ => None,
        }
    }

    fn left(why: WhyLeft, label: &str) -> LeftBehind {
        LeftBehind {
            why,
            label: label.into(),
        }
    }

    /// The tune a LibreTune project of the old firmware has: its page and,
    /// after a save, every value by name.
    fn old_tune(def: &EcuDefinition) -> TuneFile {
        let mut tune = sample_tune(def, None);
        tune.pages.insert(0, OLD_PAGE.to_vec());
        tune.ini_metadata = Some(def.generate_ini_metadata("old.ini"));
        tune.constant_manifest = Some(def.generate_constant_manifest());
        tune
    }

    #[test]
    fn a_tune_for_this_firmware_stays_as_it_is() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let def = parse(TEST_INI);
        let mut tune = old_tune(&def);
        // Registered TS and LibreTune don't always agree on spaces.
        tune.signature = "Loader  test 1 ".into();
        let fitted = fit_to(&def, tune.clone());
        assert_eq!(fitted.pages[&0], OLD_PAGE);
        assert_eq!(fitted.constants.len(), tune.constants.len());
        assert_eq!(carried_over(&def, &tune), None);
    }

    #[test]
    fn a_tune_for_other_firmware_leaves_what_changed_behind() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let tune = old_tune(&parse(TEST_INI));
        let def = parse(NEWER_INI);
        let fitted = fit_to(&def, tune.clone());
        assert!(fitted.pages.is_empty(), "the image is the old layout's");
        assert_eq!(scalar(&fitted, "reqFuel"), Some(12.0));
        assert!(!fitted.constants.contains_key("veRow"), "4 cells, now 6");
        assert_eq!(
            carried_over(&def, &tune),
            Some(CarriedOver {
                from: "loader test 1".into(),
                to: "loader test 2".into(),
                same_firmware: true,
                left: vec![left(WhyLeft::Changed, "VE by load")],
            })
        );
        // Left behind once, it's still on the list the next time.
        assert_eq!(carried_over(&def, &fitted), carried_over(&def, &tune));
    }

    #[test]
    fn a_new_type_or_a_choice_that_went_away_counts_as_changed() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let tune = old_tune(&parse(TEST_INI));
        let def = parse(
            &NEWER_INI
                .replace("reqFuel = scalar, U08, 1", "reqFuel = scalar, U16, 10")
                .replace(r#""3", "4", "5""#, r#""3", "V4", "5""#)
                .replace("veRow = array, U08, 3, [6]", "ve2 = array, U08, 3, [6]"),
        );
        let labels: Vec<_> = carried_over(&def, &tune).unwrap().left;
        assert_eq!(
            labels,
            [
                left(WhyLeft::Changed, "Required Fuel"),
                left(WhyLeft::Changed, "nCylinders"),
                left(WhyLeft::Gone, "veRow"),
            ]
        );
    }

    /// LibreTune saves the number of a choice the definition gives no name.
    #[test]
    fn a_number_for_an_unnamed_choice_is_not_a_missing_choice() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let tune = {
            let mut tune = old_tune(&parse(TEST_INI));
            tune.constants
                .insert("nCylinders".into(), TuneValue::String("5".into()));
            tune
        };
        let left_with = |options: &str| {
            let options = format!("[0:3], {options}\n");
            let def = parse(&NEWER_INI.replace(
                "[0:3], \"1\", \"2\", \"3\", \"4\", \"5\", \"6\", \"7\", \"8\"\n",
                &options,
            ));
            assert_eq!(def.constants["nCylinders"].bit_size, Some(4));
            let left = carried_over(&def, &tune).unwrap().left;
            left.iter().any(|l| l.label == "nCylinders")
        };
        assert!(!left_with(r#""a", "b""#), "past the end of the names");
        assert!(!left_with(r#""a", "b", "c", "d", "e", "INVALID""#));
        assert!(left_with(r#""a", "b", "c", "d", "e", "f""#), "now it's f");
    }

    #[test]
    fn another_projects_firmware_is_told_apart_from_a_newer_version() {
        let _symbols = INI_SYMBOLS.blocking_lock();
        let same = |from: &str, to: &str| {
            let def = parse(&TEST_INI.replace("loader test 1", to));
            let mut tune = sample_tune(&def, None);
            tune.signature = from.into();
            carried_over(&def, &tune).map(|c| c.same_firmware)
        };
        let fome = "rusEFI (FOME) main.2026.06.03.proteus_f7.1234567";
        let rusefi = "rusEFI master.2026.05.01.proteus_f7.7654321";
        assert_eq!(same(rusefi, fome), Some(false));
        assert_eq!(
            same("rusEFI (FOME) main.2026.05.02.proteus_f7.11", fome),
            Some(true)
        );
        assert_eq!(same("speeduino 202402", "speeduino 202501"), Some(true));
        assert_eq!(same("MyEcu 1", "MyEcu 2"), Some(true));
        assert_eq!(same("MyEcu 1", "OtherEcu 1"), Some(false));
        assert_eq!(same("", "speeduino 202501"), None, "it doesn't say");
    }

    /// A project on the old firmware with [`old_tune`], and the new
    /// firmware's definition next to it.
    async fn old_project() -> (Arc<Backend>, Arc<RecordingHost>, TempDir, String) {
        let (dir, mut project) = make_project(TEST_INI);
        project.current_tune = Some(old_tune(&parse(TEST_INI)));
        project.save_current_tune().unwrap();
        let newer = dir.path().join("newer.ini");
        std::fs::write(&newer, NEWER_INI).unwrap();
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        (session, host, dir, newer.to_string_lossy().into_owned())
    }

    /// The ECU after the update: the new firmware on its own defaults.
    async fn updated_ecu(session: &Arc<Backend>) -> EcuSimulator {
        let simulator = connect_simulator(session).await;
        {
            let mut conn = session.connection.lock().await;
            let conn = conn.as_mut().unwrap();
            conn.write_page(0, &NEW_DEFAULTS).unwrap();
            conn.send_burn_command().unwrap();
        }
        simulator
    }

    async fn tune_path(session: &Backend) -> PathBuf {
        let project = session.current_project.lock().await;
        project.as_ref().unwrap().current_tune_path()
    }

    fn mismatch(host: &RecordingHost) -> Option<TuneMismatchPages> {
        host.events().into_iter().rev().find_map(|e| match e {
            Event::TuneMismatch(m) => Some(m),
            _ => None,
        })
    }

    async fn req_fuel(session: &Backend) -> f64 {
        session.get_constant_value("reqFuel".into()).await.unwrap()
    }

    /// The way from a firmware update to the user's own tune on the new
    /// firmware.
    #[tokio::test]
    async fn an_update_keeps_the_old_tune_and_brings_it_over_without_burning() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir, newer) = old_project().await;
        // An edit nobody saved yet.
        session
            .update_constant("reqFuel".into(), 11.0)
            .await
            .unwrap();

        session.update_project_ini(newer, false).await.unwrap();

        let points = session.list_restore_points().await.unwrap();
        assert_eq!(points.len(), 1);
        let kept = TuneFile::load(&points[0].path).unwrap();
        assert_eq!(kept.signature, "loader test 1");
        assert_eq!(scalar(&kept, "reqFuel"), Some(11.0), "the edit is in it");
        assert_eq!(&kept.pages[&0][1..], &OLD_PAGE[1..]);
        assert_eq!(req_fuel(&session).await, 11.0, "shown without an ECU too");

        let simulator = updated_ecu(&session).await;
        session.sync_ecu_data().await.unwrap();

        let carried = mismatch(&host).unwrap().carried.unwrap();
        assert_eq!(carried.from, "loader test 1");
        assert_eq!(carried.left, [left(WhyLeft::Changed, "VE by load")]);
        assert_eq!(ecu_page(&session, 0).await, NEW_DEFAULTS, "not touched yet");

        let burned = session.use_project_tune().await.unwrap();
        assert!(!burned);
        session.stop_realtime_stream().await.unwrap();

        // Boost limit is new and VE changed size: the ECU's. The rest moved.
        let mut expected = NEW_DEFAULTS;
        expected[1] = 110;
        expected[2] = 3;
        assert_eq!(ecu_page(&session, 0).await, expected);
        let saved = TuneFile::load(tune_path(&session).await).unwrap();
        assert_eq!(saved.signature, "loader test 2");
        assert_eq!(saved.pages[&0], expected);
        assert_eq!(scalar(&saved, "boostLimit"), Some(200.0));
        assert!(!saved.constants.contains_key("notInThisIni"));
        assert_eq!(session.list_restore_points().await.unwrap().len(), 1);

        simulator.reboot();
        assert_eq!(
            ecu_page(&session, 0).await,
            NEW_DEFAULTS,
            "nothing was burned"
        );
    }

    /// The link burns a page by itself when a write moves on to another one.
    /// Not while a tune that was brought over waits for the user's Burn.
    #[tokio::test]
    async fn an_edit_after_bringing_a_tune_over_burns_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let ini = NEWER_INI
            .replace("nPages = 1\npageSize = 16", "nPages = 2\npageSize = 16, 4")
            .replace(
                "\n[PcVariables]",
                "\npage = 2\nidleRpm = scalar, U08, 0, \"rpm\", 10, 0, 0, 2550, 0\n\n[PcVariables]",
            );
        let (session, _host, _dir) = session_with_project(&ini).await;
        let session = Arc::new(session);
        let path = tune_path(&session).await;
        old_tune(&parse(TEST_INI)).save(&path).unwrap();
        let simulator = updated_ecu(&session).await;
        let before = (ecu_page(&session, 0).await, ecu_page(&session, 1).await);
        session.sync_ecu_data().await.unwrap();
        assert!(!session.use_project_tune().await.unwrap());
        session.stop_realtime_stream().await.unwrap();

        for (name, value) in [("reqFuel", 9.0), ("idleRpm", 900.0), ("reqFuel", 8.0)] {
            session.update_constant(name.into(), value).await.unwrap();
        }
        assert_eq!(ecu_page(&session, 0).await[1], 80);

        simulator.reboot();
        assert_eq!(ecu_page(&session, 0).await, before.0);
        assert_eq!(ecu_page(&session, 1).await, before.1);
    }

    /// Between the update and the choice the tune may be edited and saved,
    /// with the ECU or without it. It stays the old firmware's: what it has
    /// no value for must not be saved as a value.
    #[tokio::test]
    async fn an_undecided_tune_can_be_edited_saved_and_opened_again() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir, newer) = old_project().await;
        session.update_project_ini(newer, false).await.unwrap();
        session
            .update_constant("reqFuel".into(), 9.0)
            .await
            .unwrap();
        assert!(session.autosave_tune().await.unwrap());
        let path = tune_path(&session).await;
        let offline = TuneFile::load(&path).unwrap();
        assert_eq!(offline.signature, "loader test 1");
        assert_eq!(scalar(&offline, "reqFuel"), Some(9.0));
        assert!(!offline.constants.contains_key("boostLimit"));

        updated_ecu(&session).await;
        session.sync_ecu_data().await.unwrap();
        // Decide later, and go on editing.
        session
            .update_constant("reqFuel".into(), 8.0)
            .await
            .unwrap();
        assert!(session.autosave_tune().await.unwrap());
        let undecided = TuneFile::load(&path).unwrap();
        assert_eq!(undecided.signature, "loader test 1");
        assert!(undecided.pages.is_empty(), "the pages are the new layout's");
        assert_eq!(scalar(&undecided, "reqFuel"), Some(8.0));
        assert!(!undecided.constants.contains_key("boostLimit"));

        session.disconnect_ecu().await.unwrap();
        let project = path.parent().unwrap().to_string_lossy().into_owned();
        session.open_project(project).await.unwrap();
        assert_eq!(req_fuel(&session).await, 8.0);
        updated_ecu(&session).await;
        session.sync_ecu_data().await.unwrap();
        let carried = mismatch(&host).unwrap().carried.unwrap();
        assert_eq!(carried.left, [left(WhyLeft::Changed, "VE by load")]);
        session.use_ecu_tune().await.unwrap();
        let ecus = TuneFile::load(&path).unwrap();
        assert_eq!(ecus.signature, "loader test 2");
        assert_eq!(scalar(&ecus, "boostLimit"), Some(200.0));
    }

    /// Settings that stay behind are told even when all the others are the
    /// same on both sides.
    #[tokio::test]
    async fn values_left_behind_are_told_when_nothing_else_differs() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir, newer) = old_project().await;
        session.update_project_ini(newer, false).await.unwrap();
        connect_simulator(&session).await;
        let mut same = NEW_DEFAULTS;
        same[1] = 120;
        same[2] = 3;
        session
            .connection
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_page(0, &same)
            .unwrap();

        session.sync_ecu_data().await.unwrap();

        let told = mismatch(&host).unwrap();
        assert!(told.diff_pages.is_empty());
        assert_eq!(told.carried.unwrap().left.len(), 1);
    }

    /// The project's definition was replaced outside LibreTune, so nothing
    /// was kept when it changed.
    #[tokio::test]
    async fn a_tune_nobody_kept_becomes_a_restore_point_before_it_is_replaced() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(NEWER_INI).await;
        let session = Arc::new(session);
        let path = tune_path(&session).await;
        old_tune(&parse(TEST_INI)).save(&path).unwrap();
        updated_ecu(&session).await;
        session.sync_ecu_data().await.unwrap();
        assert!(mismatch(&host).unwrap().carried.is_some());
        assert!(session.list_restore_points().await.unwrap().is_empty());

        session.use_ecu_tune().await.unwrap();

        let points = session.list_restore_points().await.unwrap();
        assert_eq!(points.len(), 1);
        let kept = TuneFile::load(&points[0].path).unwrap();
        assert_eq!(kept.signature, "loader test 1");
        assert_eq!(kept.pages[&0], OLD_PAGE);
    }

    /// File › Load Tune… with an ECU connected: a tune by name only, as
    /// registered TS saves one, goes onto the ECU's own pages.
    #[tokio::test]
    async fn a_loaded_tune_goes_onto_the_connected_ecus_pages() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(NEWER_INI).await;
        let session = Arc::new(session);
        updated_ecu(&session).await;
        session.sync_ecu_data().await.unwrap();
        let mut expected = NEW_DEFAULTS;
        expected[1] = 120;
        expected[2] = 3;
        for (signature, burned) in [("loader test 2", true), ("loader test 1", false)] {
            let mut tune = sample_tune(&parse(TEST_INI), None);
            tune.signature = signature.into();
            tune.constants.remove("veRow");
            let msq = dir.path().join("theirs.msq");
            tune.save(&msq).unwrap();
            session
                .load_tune(msq.to_string_lossy().into_owned())
                .await
                .unwrap();
            assert_eq!(
                session.loaded_from_other_firmware().await.is_some(),
                !burned
            );

            assert_eq!(session.use_project_tune().await.unwrap(), burned);
            session.stop_realtime_stream().await.unwrap();

            assert_eq!(ecu_page(&session, 0).await, expected, "{signature}");
            assert!(session.loaded_from_other_firmware().await.is_none());
        }
    }

    /// Without values by name there is nothing to bring over.
    #[tokio::test]
    async fn a_page_image_alone_from_other_firmware_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(NEWER_INI).await;
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, OLD_PAGE.to_vec());
        let msq = dir.path().join("image.msq");
        tune.save(&msq).unwrap();
        let err = session
            .load_tune(msq.to_string_lossy().into_owned())
            .await
            .err()
            .expect("refused");
        assert!(err.to_string().contains("other firmware"), "{err}");
        assert!(
            !tune_path(&session).await.exists(),
            "the project is as it was"
        );
    }

    /// A new project has nothing to keep.
    #[tokio::test]
    async fn a_project_without_a_tune_changes_its_definition_quietly() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, dir) = session_with_project(TEST_INI).await;
        let newer = dir.path().join("newer.ini");
        std::fs::write(&newer, NEWER_INI).unwrap();
        session
            .update_project_ini(newer.to_string_lossy().into_owned(), false)
            .await
            .unwrap();
        assert!(session.list_restore_points().await.unwrap().is_empty());
        assert!(!tune_path(&session).await.exists());
    }
}
