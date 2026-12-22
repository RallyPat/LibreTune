//! The units values are shown in (Settings › Units), saved in `units.json`
//! beside the appearance. The conversions themselves are in core
//! (`libretune_core::display_units`); this only keeps the choice.

use std::path::{Path, PathBuf};

use gpui_kit::{App, Global};
use libretune_core::display_units::UnitPrefs;

use crate::look::AppData;

/// The user's units, app-wide.
#[derive(Debug, Clone, Copy, Default)]
pub struct Units(pub UnitPrefs);

impl Global for Units {}

impl Units {
    pub fn get(cx: &App) -> UnitPrefs {
        cx.try_global::<Units>().map(|u| u.0).unwrap_or_default()
    }
}

fn path(app_data: &Path) -> PathBuf {
    app_data.join("units.json")
}

/// The saved units. When there are none or they can't be read: the system
/// LibreTune 0.1 was set to (it kept each unit out of this app's reach), or
/// metric.
pub fn load(app_data: &Path) -> UnitPrefs {
    let read = |file: PathBuf| std::fs::read_to_string(file).ok();
    read(path(app_data))
        .and_then(|json| serde_json::from_str(&json).ok())
        .or_else(|| {
            let settings: serde_json::Value =
                serde_json::from_str(&read(app_data.join("settings.json"))?).ok()?;
            (settings["units_system"] == "imperial").then(UnitPrefs::imperial)
        })
        .unwrap_or_default()
}

pub fn save(prefs: &UnitPrefs, app_data: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(app_data)?;
    let json = serde_json::to_string_pretty(prefs).expect("units always serialize");
    std::fs::write(path(app_data), json)
}

/// Change the units, save them, and redraw. Saving is best-effort: units
/// that can't be written still apply for this session.
pub fn change(cx: &mut App, edit: impl FnOnce(&mut UnitPrefs)) {
    let mut prefs = Units::get(cx);
    edit(&mut prefs);
    if prefs == Units::get(cx) {
        return;
    }
    if let Some(AppData(dir)) = cx.try_global::<AppData>() {
        if let Err(e) = save(&prefs, dir) {
            eprintln!("could not save the units: {e}");
        }
    }
    cx.set_global(Units(prefs));
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    use libretune_core::display_units::{Mixture, Pressure};

    #[test]
    fn units_round_trip_and_default_to_metric() {
        let dir = std::env::temp_dir().join(format!("lt-units-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), UnitPrefs::metric());
        let prefs = UnitPrefs {
            pressure: Pressure::Bar,
            mixture: Mixture::Lambda,
            ..UnitPrefs::imperial()
        };
        save(&prefs, &dir).unwrap();
        assert_eq!(load(&dir), prefs);
        std::fs::write(path(&dir), "{not json").unwrap();
        assert_eq!(load(&dir), UnitPrefs::metric());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Someone updating from LibreTune 0.1 has only its settings.json.
    #[test]
    fn the_first_start_takes_the_system_libretune_0_1_was_set_to() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, r#"{"units_system": "metric"}"#).unwrap();
        assert_eq!(load(dir.path()), UnitPrefs::metric());
        std::fs::write(&settings, r#"{"units_system": "imperial"}"#).unwrap();
        assert_eq!(load(dir.path()), UnitPrefs::imperial());
        // The choice made here wins once there is one.
        save(&UnitPrefs::metric(), dir.path()).unwrap();
        assert_eq!(load(dir.path()), UnitPrefs::metric());
    }
}
