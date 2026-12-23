//! Locked table cells, per project (`locks/<project>.json`): every
//! operation, typed value and paste leaves them as they are. Kept by
//! table name, as `(col, row)`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::layout::project_file;
use libretune_core::table_grid::Cell;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Locks {
    pub tables: BTreeMap<String, BTreeSet<Cell>>,
}

impl Locks {
    pub fn load(app_data: &Path, project_key: &str) -> Self {
        std::fs::read_to_string(project_file(app_data, "locks", project_key))
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app_data: &Path, project_key: &str) -> std::io::Result<()> {
        let path = project_file(app_data, "locks", project_key);
        std::fs::create_dir_all(path.parent().expect("in a folder"))?;
        let json = serde_json::to_string_pretty(self).expect("locks always serialize");
        std::fs::write(path, json)
    }

    /// One table's locked cells.
    pub fn of(app_data: &Path, project_key: &str, table: &str) -> BTreeSet<Cell> {
        Self::load(app_data, project_key)
            .tables
            .remove(table)
            .unwrap_or_default()
    }

    /// Save one table's locked cells, keeping the other tables'.
    pub fn set(
        app_data: &Path,
        project_key: &str,
        table: &str,
        cells: &BTreeSet<Cell>,
    ) -> std::io::Result<()> {
        let mut locks = Self::load(app_data, project_key);
        if cells.is_empty() {
            locks.tables.remove(table);
        } else {
            locks.tables.insert(table.to_string(), cells.clone());
        }
        locks.save(app_data, project_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_are_kept_per_table_and_an_empty_one_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let cells: BTreeSet<Cell> = [(1, 2), (3, 4)].into();
        Locks::set(dir.path(), "demo", "veTable", &cells).unwrap();
        Locks::set(dir.path(), "demo", "ignTable", &[(0, 0)].into()).unwrap();
        assert_eq!(Locks::of(dir.path(), "demo", "veTable"), cells);
        Locks::set(dir.path(), "demo", "ignTable", &BTreeSet::new()).unwrap();
        let saved = Locks::load(dir.path(), "demo");
        assert_eq!(saved.tables.keys().collect::<Vec<_>>(), vec!["veTable"]);
        assert!(Locks::of(dir.path(), "other", "veTable").is_empty());
    }
}
