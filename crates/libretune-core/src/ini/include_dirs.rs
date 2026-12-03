//! Extra folders searched for files an INI refers to by name: `#include`d
//! INIs and `table(x, "file.inc")` lookup tables.
//!
//! Some INIs include files that ship with another tuning app rather than with
//! the INI (four MegaSquirt INIs `#include "lambdaSensors.ini"`, which TS keeps
//! in its `inc/` folder). LibreTune cannot ship those files; the user can
//! point it at a folder that has them, such as the `inc/` folder of their own
//! TS install. Files there are only read at load time, never copied.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

static INCLUDE_DIRS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Replace the folders searched after the INI's own folder.
pub fn set_include_dirs<I: IntoIterator<Item = PathBuf>>(dirs: I) {
    if let Ok(mut guard) = INCLUDE_DIRS.write() {
        *guard = dirs.into_iter().collect();
    }
}

/// The folders searched after the INI's own folder, in order.
pub fn include_dirs() -> Vec<PathBuf> {
    INCLUDE_DIRS.read().map(|g| g.clone()).unwrap_or_default()
}

/// Find `name` in `first` (the including file's folder), then in each folder of
/// [`include_dirs`].
pub(crate) fn find_in_include_dirs(name: &Path, first: Option<&Path>) -> Option<PathBuf> {
    first
        .map(|dir| dir.join(name))
        .into_iter()
        .chain(include_dirs().into_iter().map(|dir| dir.join(name)))
        .find(|candidate| candidate.is_file())
}

/// `inc` folders of TS installs in their usual places, for the user to pick
/// from. Nothing is searched unless the user adds it with [`set_include_dirs`].
pub fn detect_ts_include_dirs() -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/Applications") {
        let mut apps: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("TunerStudio") && n.ends_with(".app"))
            })
            .collect();
        apps.sort();
        found.extend(apps.into_iter().map(|app| app.join("Contents/Java/inc")));
    }
    for base in [
        r"C:\Program Files (x86)\EFIAnalytics\TunerStudioMS",
        r"C:\Program Files\EFIAnalytics\TunerStudioMS",
    ] {
        found.push(Path::new(base).join("inc"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        if let Ok(entries) = std::fs::read_dir(&home) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("TunerStudio"))
                })
                .map(|p| p.join("inc"))
                .collect();
            dirs.sort();
            found.extend(dirs);
        }
    }
    found.retain(|dir| dir.is_dir());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::EcuDefinition;
    use std::fs;

    /// Mirrors the MegaSquirt layout: the INI sits in one folder and the file
    /// it includes lives elsewhere (TS keeps `lambdaSensors.ini` in `inc/`).
    /// One test, because the folder list is process-wide.
    #[test]
    fn an_include_is_found_in_the_users_include_folder() {
        let root = std::env::temp_dir().join(format!("lt_include_dirs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (ecu_def, inc) = (root.join("ecuDef"), root.join("inc"));
        fs::create_dir_all(&ecu_def).unwrap();
        fs::create_dir_all(&inc).unwrap();
        let ini = ecu_def.join("msns-extra.ini");
        fs::write(
            &ini,
            "[Constants]\npage = 1\n  baseOnly = scalar, U08, 0, \"\", 1, 0, 0, 255, 0\n\
             #include \"lambdaSensors.ini\"\n",
        )
        .unwrap();
        fs::write(
            inc.join("lambdaSensors.ini"),
            "[Constants]\npage = 1\n  fromInclude = scalar, U08, 1, \"\", 1, 0, 0, 255, 0\n",
        )
        .unwrap();

        set_include_dirs([]);
        assert!(
            EcuDefinition::from_file(&ini).is_err(),
            "without the folder the include is missing"
        );

        set_include_dirs([inc.clone()]);
        let def = EcuDefinition::from_file(&ini).unwrap();
        assert!(def.constants.contains_key("fromInclude"));

        // The INI's own folder still comes first.
        fs::write(
            ecu_def.join("lambdaSensors.ini"),
            "[Constants]\npage = 1\n  besideTheIni = scalar, U08, 2, \"\", 1, 0, 0, 255, 0\n",
        )
        .unwrap();
        let def = EcuDefinition::from_file(&ini).unwrap();
        assert!(def.constants.contains_key("besideTheIni"));
        assert!(!def.constants.contains_key("fromInclude"));

        set_include_dirs([]);
        let _ = fs::remove_dir_all(&root);
    }
}
