//! Table comparison Tauri command.

use crate::{Backend, BackendResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::tune::TuneCache;
use serde::Serialize;

use crate::cache_read::read_raw_value;

/// Single cell difference between two tables.
#[derive(Debug, Clone, Serialize)]
pub struct TableCellDiff {
    pub row: usize,
    pub col: usize,
    pub value_a: f64,
    pub value_b: f64,
    pub diff: f64,
    pub percent_diff: f64,
}

/// Table comparison result showing differences between two tables.
#[derive(Debug, Clone, Serialize)]
pub struct TableComparisonResult {
    pub table_a: String,
    pub table_b: String,
    pub rows: usize,
    pub cols: usize,
    pub differences: Vec<TableCellDiff>,
    pub diff_count: usize,
    pub max_diff: f64,
    pub avg_diff: f64,
}

/// A table that can be compared: its name, title and size.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComparableTable {
    pub name: String,
    pub title: String,
    pub rows: usize,
    pub cols: usize,
}

/// How far a cell moved, as main groups them: ≥ 10 % high, ≥ 5 % medium,
/// else low.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variance {
    High,
    Medium,
    Low,
}

impl Variance {
    pub fn of(percent: f64) -> Self {
        match percent.abs() {
            p if p >= 10.0 => Variance::High,
            p if p >= 5.0 => Variance::Medium,
            _ => Variance::Low,
        }
    }
}

/// The tables `all` holds of the same size as `like` (itself left out): the
/// only ones it can be compared with.
pub fn same_size<'a>(all: &'a [ComparableTable], like: &str) -> Vec<&'a ComparableTable> {
    let Some(a) = all.iter().find(|t| t.name == like) else {
        return Vec::new();
    };
    all.iter()
        .filter(|t| t.name != like && (t.rows, t.cols) == (a.rows, a.cols))
        .collect()
}

/// Helper to read all values from a table into a flat vector.
fn read_table_values(
    cache: &TuneCache,
    def: &EcuDefinition,
    table_def: &libretune_core::ini::TableDefinition,
    rows: usize,
    cols: usize,
) -> Result<Vec<f64>, String> {
    let mut values = Vec::with_capacity(rows * cols);

    let z_const = def
        .constants
        .get(&table_def.map)
        .ok_or_else(|| format!("Table map constant '{}' not found", table_def.map))?;

    let page_data = cache
        .get_page(z_const.page)
        .ok_or(format!("Page {} not loaded", z_const.page))?;

    let elem_size = z_const.data_type.size_bytes();
    let mut offset = z_const.offset as usize;

    for _row in 0..rows {
        for _col in 0..cols {
            if offset + elem_size > page_data.len() {
                return Err("Table data exceeds page bounds".to_string());
            }

            let raw_value =
                read_raw_value(&page_data[offset..], &z_const.data_type, def.endianness)?;
            let display_value = z_const.raw_to_display(raw_value);
            values.push(display_value);

            offset += elem_size;
        }
    }

    Ok(values)
}

impl Backend {
    /// Compares two tables cell-by-cell to show differences.
    /// Every table, with its size (for picking two to compare), by title.
    pub async fn comparable_tables(&self) -> BackendResult<Vec<ComparableTable>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let mut out: Vec<ComparableTable> = def
            .tables
            .values()
            .map(|t| ComparableTable {
                name: t.name.clone(),
                title: t.title.clone(),
                rows: t.y_size,
                cols: t.x_size,
            })
            .collect();
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
    }

    pub async fn compare_tables(
        &self,
        table_a: String,
        table_b: String,
    ) -> BackendResult<TableComparisonResult> {
        let def_guard = self.definition.lock().await;
        let cache_guard = self.tune_cache.lock().await;

        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cache = cache_guard.as_ref().ok_or("Tune cache not loaded")?;

        let table_def_a = def
            .get_table_by_name_or_map(&table_a)
            .ok_or_else(|| format!("Table '{}' not found", table_a))?;
        let table_def_b = def
            .get_table_by_name_or_map(&table_b)
            .ok_or_else(|| format!("Table '{}' not found", table_b))?;

        let (rows_a, cols_a) = (table_def_a.y_size, table_def_a.x_size);
        let (rows_b, cols_b) = (table_def_b.y_size, table_def_b.x_size);

        if rows_a != rows_b || cols_a != cols_b {
            return Err(format!(
                "Table dimensions don't match: {}x{} vs {}x{}",
                rows_a, cols_a, rows_b, cols_b
            )
            .into());
        }

        let rows = rows_a;
        let cols = cols_a;

        let values_a = read_table_values(cache, def, table_def_a, rows, cols)?;
        let values_b = read_table_values(cache, def, table_def_b, rows, cols)?;

        let mut differences = Vec::new();
        let mut max_diff: f64 = 0.0;
        let mut total_diff: f64 = 0.0;

        for row in 0..rows {
            for col in 0..cols {
                let idx = row * cols + col;
                let val_a = values_a[idx];
                let val_b = values_b[idx];
                let diff = val_b - val_a;

                if diff.abs() > 0.0001 {
                    let percent_diff = if val_a.abs() > 0.0001 {
                        (diff / val_a) * 100.0
                    } else if diff.abs() > 0.0001 {
                        100.0
                    } else {
                        0.0
                    };

                    differences.push(TableCellDiff {
                        row,
                        col,
                        value_a: val_a,
                        value_b: val_b,
                        diff,
                        percent_diff,
                    });

                    max_diff = max_diff.max(diff.abs());
                    total_diff += diff.abs();
                }
            }
        }

        let diff_count = differences.len();
        let avg_diff = if diff_count > 0 {
            total_diff / diff_count as f64
        } else {
            0.0
        };

        Ok(TableComparisonResult {
            table_a,
            table_b,
            rows,
            cols,
            differences,
            diff_count,
            max_diff,
            avg_diff,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{parse, INI_SYMBOLS};

    /// Two 3x3 tables over the same axes and a 2x2 one, VE scaled by 0.5.
    const COMPARE_INI: &str = r#"
[MegaTune]
signature = "compare test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 48

page = 1
rpmBins = array, U08, 0, [3], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 3, [3], "kPa", 1, 0, 0, 255, 0
veA = array, U08, 8, [3x3], "%", 0.5, 0, 0, 127.5, 1
veB = array, U08, 17, [3x3], "%", 0.5, 0, 0, 127.5, 1
smallX = array, U08, 26, [2], "rpm", 100, 0, 0, 25500, 0
smallY = array, U08, 28, [2], "kPa", 1, 0, 0, 255, 0
small = array, U08, 30, [2x2], "%", 1, 0, 0, 255, 0

[TableEditor]
table = aTbl, aMap, "A", 1
    xBins = rpmBins, rpm
    yBins = mapBins, map
    zBins = veA
table = bTbl, bMap, "B", 1
    xBins = rpmBins, rpm
    yBins = mapBins, map
    zBins = veB
table = cTbl, cMap, "C", 1
    xBins = smallX, rpm
    yBins = smallY, map
    zBins = small
"#;

    /// Table A is 0, 50.5, 51.0 ... (raw 0, 101 ... 108); B differs at the
    /// first cell (5.0, from A's 0) and at row 1, column 2 (60.0 against 52.5).
    fn image() -> Vec<u8> {
        let mut page = vec![0u8; 48];
        page[0..3].copy_from_slice(&[10, 30, 60]);
        page[3..6].copy_from_slice(&[40, 70, 100]);
        for i in 0..9 {
            page[8 + i] = 100 + i as u8;
            page[17 + i] = 100 + i as u8;
        }
        page[8] = 0;
        page[17] = 10;
        page[17 + 5] = 120;
        page
    }

    /// The caller holds [`INI_SYMBOLS`].
    async fn session(page: Option<Vec<u8>>) -> Backend {
        let session = Backend::for_test();
        let def = parse(COMPARE_INI);
        let mut cache = TuneCache::from_definition(&def);
        if let Some(page) = page {
            cache.load_page(0, page);
        }
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        session
    }

    #[tokio::test]
    async fn differing_cells_are_listed_with_their_change() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(image())).await;

        let result = session
            .compare_tables("aTbl".into(), "bTbl".into())
            .await
            .unwrap();

        assert_eq!((result.rows, result.cols, result.diff_count), (3, 3, 2));
        let cells: Vec<_> = result
            .differences
            .iter()
            .map(|d| (d.row, d.col, d.value_a, d.value_b, d.diff))
            .collect();
        assert_eq!(cells, [(0, 0, 0.0, 5.0, 5.0), (1, 2, 52.5, 60.0, 7.5)]);
        // From zero, any change counts as 100%.
        assert_eq!(result.differences[0].percent_diff, 100.0);
        assert!((result.differences[1].percent_diff - 7.5 / 52.5 * 100.0).abs() < 1e-9);
        assert_eq!(result.max_diff, 7.5);
        assert_eq!(result.avg_diff, 6.25);
    }

    #[tokio::test]
    async fn a_table_against_itself_has_no_differences() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(image())).await;

        // By map name, as the menus refer to tables.
        let result = session
            .compare_tables("aMap".into(), "aTbl".into())
            .await
            .unwrap();
        assert_eq!(
            (result.diff_count, result.max_diff, result.avg_diff),
            (0, 0.0, 0.0)
        );
    }

    #[tokio::test]
    async fn tables_of_different_sizes_or_unknown_tables_are_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session(Some(image())).await;

        let err = session
            .compare_tables("aTbl".into(), "cTbl".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("dimensions don't match"), "{err}");
        let err = session
            .compare_tables("aTbl".into(), "nope".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("'nope' not found"), "{err}");
    }

    #[tokio::test]
    async fn tables_are_compared_only_from_a_loaded_page() {
        let _symbols = INI_SYMBOLS.lock().await;
        let err = session(None)
            .await
            .compare_tables("aTbl".into(), "bTbl".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Page 0 not loaded"), "{err}");

        let err = Backend::for_test()
            .compare_tables("aTbl".into(), "bTbl".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Definition not loaded"), "{err}");
    }

    #[test]
    fn only_tables_of_the_same_size_can_be_compared() {
        use super::{same_size, ComparableTable, Variance};
        let t = |name: &str, rows, cols| ComparableTable {
            name: name.into(),
            title: name.into(),
            rows,
            cols,
        };
        let all = [
            t("ve1", 16, 16),
            t("ve2", 16, 16),
            t("ign", 16, 16),
            t("boost", 8, 8),
        ];
        let names: Vec<_> = same_size(&all, "ve1")
            .iter()
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(names, ["ve2", "ign"]);
        assert!(same_size(&all, "boost").is_empty());
        assert!(same_size(&all, "missing").is_empty());
        assert_eq!(Variance::of(-12.0), Variance::High);
        assert_eq!(Variance::of(5.0), Variance::Medium);
        assert_eq!(Variance::of(4.9), Variance::Low);
    }
}
