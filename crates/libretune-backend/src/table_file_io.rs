//! Per-table import/export to TunerStudio's `.table` file format.
//!
//! Distinct from csv_io.rs, which dumps/restores the *entire* tune as a flat
//! CSV — this is the TunerStudio-compatible "Save Table to File" / "Load
//! Table from File" a user reaches from a single table's toolbar.

use crate::table_internals::{
    get_table_data_internal, update_constant_array_internal, update_table_z_values_internal,
};
use crate::{Backend, BackendResult};
use libretune_core::table_file::{parse_table_file, write_table_file};

impl Backend {
    /// Export one table's current X/Y bins and Z-value grid to a `.table` file.
    pub async fn export_table_to_file(
        &self,
        table_name: String,
        path: String,
    ) -> BackendResult<()> {
        let data = get_table_data_internal(self, &table_name).await?;

        let (x_bins_name, y_bins_name) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            (
                table.x_bins.clone(),
                table.y_bins.clone().unwrap_or_default(),
            )
        };

        let xml = write_table_file(
            &x_bins_name,
            &y_bins_name,
            &data.x_bins,
            &data.y_bins,
            &data.z_values,
        )
        .map_err(|e| e.to_string())?;

        Ok(std::fs::write(&path, xml).map_err(|e| format!("Failed to write {}: {}", path, e))?)
    }

    /// Import a `.table` file into the named table. The file's dimensions must
    /// match the table's *current* size exactly — unlike TunerStudio, this does
    /// not resample/interpolate a mismatched grid onto the table's axes, so a
    /// resized table's file won't silently apply at the wrong scale.
    pub async fn import_table_from_file(
        &self,
        table_name: String,
        path: String,
    ) -> BackendResult<crate::table_internals::TableData> {
        let xml = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read {}: {}", path, e))?;
        let parsed = parse_table_file(&xml).map_err(|e| e.to_string())?;

        let current = get_table_data_internal(self, &table_name).await?;
        if parsed.cols != current.x_bins.len() || parsed.rows != current.y_bins.len() {
            return Err(format!(
                "{} is {}x{} in this project, but the file is {}x{}. Resize the table to match before importing.",
                table_name,
                current.x_bins.len(),
                current.y_bins.len(),
                parsed.cols,
                parsed.rows,
            ).into());
        }

        let (x_bins_name, y_bins_name, is_3d) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            (table.x_bins.clone(), table.y_bins.clone(), table.is_3d())
        };

        let mut table = crate::ecu_write::Together::default();
        table.step(update_constant_array_internal(self, &x_bins_name, parsed.x_bins).await)?;
        if is_3d {
            if let Some(y_bins_name) = y_bins_name {
                table.step(
                    update_constant_array_internal(self, &y_bins_name, parsed.y_bins).await,
                )?;
            }
        }
        table.step(update_table_z_values_internal(self, &table_name, parsed.z_values).await)?;
        table.done(self).await?;

        Ok(get_table_data_internal(self, &table_name).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_internals::table_tests::{table_image, table_session};
    use crate::test_fixtures::INI_SYMBOLS;

    fn grid(data: &crate::table_internals::TableData) -> (Vec<f64>, Vec<f64>, Vec<Vec<f64>>) {
        (
            data.x_bins.clone(),
            data.y_bins.clone(),
            data.z_values.clone(),
        )
    }

    /// Another tune for the same table: other axes and cells.
    fn other_image() -> Vec<u8> {
        let mut page = table_image();
        page[0..4].copy_from_slice(&[8, 16, 24, 32]);
        page[4..7].copy_from_slice(&[20, 40, 60]);
        page[8..20].fill(80);
        page
    }

    #[tokio::test]
    async fn an_exported_table_imports_into_another_tune_unchanged() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ve.table").to_string_lossy().into_owned();
        let source = table_session(table_image()).await;
        source
            .export_table_to_file("veTbl".into(), path.clone())
            .await
            .unwrap();

        let target = table_session(other_image()).await;
        let imported = target
            .import_table_from_file("veTbl".into(), path)
            .await
            .unwrap();

        let expected = grid(&get_table_data_internal(&source, "veTbl").await.unwrap());
        assert_eq!(grid(&imported), expected);
        assert_eq!(
            grid(&get_table_data_internal(&target, "veTbl").await.unwrap()),
            expected
        );
        // Axes and cells reach the tune's page too, and the tune is modified.
        let tune = target.current_tune.lock().await;
        assert_eq!(
            &tune.as_ref().unwrap().pages[&0][..20],
            &table_image()[..20]
        );
        drop(tune);
        assert!(*target.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn a_file_of_another_size_is_refused_and_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.table");
        let xml = write_table_file(
            "rpmBins",
            "mapBins",
            &[1000.0, 2000.0],
            &[50.0, 100.0],
            &[vec![1.0, 2.0], vec![3.0, 4.0]],
        )
        .unwrap();
        std::fs::write(&path, xml).unwrap();
        let session = table_session(table_image()).await;
        let before = grid(&get_table_data_internal(&session, "veTbl").await.unwrap());

        let err = session
            .import_table_from_file("veTbl".into(), path.to_string_lossy().into_owned())
            .await
            .err()
            .unwrap();

        assert!(
            err.to_string()
                .contains("is 4x3 in this project, but the file is 2x2"),
            "{err}"
        );
        assert_eq!(
            grid(&get_table_data_internal(&session, "veTbl").await.unwrap()),
            before
        );
        assert!(!*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn unreadable_files_and_unknown_tables_are_errors() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let session = table_session(table_image()).await;

        let missing = dir
            .path()
            .join("missing.table")
            .to_string_lossy()
            .into_owned();
        let err = session
            .import_table_from_file("veTbl".into(), missing)
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Failed to read"), "{err}");

        let garbage = dir.path().join("garbage.table");
        std::fs::write(&garbage, "not a table").unwrap();
        assert!(session
            .import_table_from_file("veTbl".into(), garbage.to_string_lossy().into_owned())
            .await
            .is_err());

        let out = dir.path().join("out.table").to_string_lossy().into_owned();
        assert!(session
            .export_table_to_file("nope".into(), out.clone())
            .await
            .is_err());
        assert!(!std::path::Path::new(&out).exists());
    }

    /// New axes with the old cells would be a third table nobody made.
    #[tokio::test]
    async fn a_whole_table_is_kept_when_the_ecu_misses_part_of_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ve.table").to_string_lossy().into_owned();
        let source = table_session(other_image()).await;
        source
            .export_table_to_file("veTbl".into(), path.clone())
            .await
            .unwrap();
        let session = table_session(table_image()).await;
        let (session, ecu) =
            crate::table_internals::table_tests::connect_with_ecu_page(session, &table_image())
                .await;
        ecu.set_link_dropped(true);

        let err = session
            .import_table_from_file("veTbl".into(), path)
            .await
            .err()
            .expect("the ECU never got it")
            .to_string();
        assert!(crate::ecu_write::kept(&err), "{err}");
        let page = |cache: &Option<libretune_core::tune::TuneCache>| {
            cache.as_ref().unwrap().get_page(0).unwrap().to_vec()
        };
        assert_eq!(
            page(&*session.tune_cache.lock().await)[..20],
            other_image()[..20]
        );

        let bins = |step: f64, n: i32| (1..=n).map(|i| step * f64::from(i)).collect::<Vec<_>>();
        let err = session
            .rebin_table("veTbl".into(), bins(1000.0, 4), bins(30.0, 3), false)
            .await
            .err()
            .expect("the ECU never got it")
            .to_string();
        assert!(crate::ecu_write::kept(&err), "{err}");
        let table = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(table.x_bins, bins(1000.0, 4));
        assert_eq!(table.y_bins, bins(30.0, 3));
    }
}
