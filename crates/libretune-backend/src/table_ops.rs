//! Table editing operations (rebin, interpolate, scale, smooth, set-equal, fill, offset).

use crate::table_internals::{
    get_table_data_internal, update_constant_array_internal, update_table_z_values_internal,
    TableData,
};
use crate::{Backend, BackendResult};
use libretune_core::dynamic_table;
use libretune_core::table_ops;

impl Backend {
    /// Re-bins a table with new X and Y axis values.
    ///
    /// Optionally interpolates Z values to fit the new axis bins.
    ///
    /// # Arguments
    /// * `table_name` - Table name from INI definition
    /// * `new_x_bins` - New X axis bin values
    /// * `new_y_bins` - New Y axis bin values
    /// * `interpolate_z` - If true, interpolates Z values to fit new bins
    ///
    /// Returns: Updated TableData with new bins and Z values
    pub async fn rebin_table(
        &self,
        table_name: String,
        new_x_bins: Vec<f64>,
        new_y_bins: Vec<f64>,
        interpolate_z: bool,
    ) -> BackendResult<TableData> {
        // Get current table data
        let table_data = get_table_data_internal(self, &table_name).await?;

        // Apply rebin operation
        let result = table_ops::rebin_table(
            &table_data.x_bins,
            &table_data.y_bins,
            &table_data.z_values,
            new_x_bins.clone(),
            new_y_bins.clone(),
            interpolate_z,
        );

        // Save the new Z values
        update_table_z_values_internal(self, &table_name, result.z_values).await?;

        // Save the new X/Y axis bins
        {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;

            let x_bins_name = table.x_bins.clone();
            let y_bins_name = table.y_bins.clone();
            drop(def_guard);

            update_constant_array_internal(self, &x_bins_name, result.x_bins).await?;
            if let Some(y_name) = y_bins_name {
                update_constant_array_internal(self, &y_name, result.y_bins).await?;
            }
        }

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    /// Resize a TunerStudio dynamically sized table (and all tables sharing its
    /// row/col count scalars). Works offline (tune RAM/file only); burns when connected.
    /// Blocked when a connected ECU signature fully mismatches the loaded INI.
    pub async fn resize_table_size(
        &self,
        table_name: String,
        new_cols: usize,
        new_rows: usize,
    ) -> BackendResult<TableData> {
        crate::signature::assert_resize_allowed(self).await?;

        let (cols_const, rows_const, shared_tables, x_first, y_first) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let table = def
                .get_table_by_name_or_map(&table_name)
                .ok_or_else(|| format!("Table {} not found", table_name))?;
            let info = dynamic_table::table_size_info(def, table, &|_| None)
                .ok_or("This table is not resizable in the INI")?;
            info.allows(new_cols, new_rows)?;
            let shared =
                dynamic_table::tables_sharing_size_consts(def, &info.cols_const, &info.rows_const);
            let x_bins = table.x_bins.clone();
            let y_bins = table.y_bins.clone();
            (info.cols_const, info.rows_const, shared, x_bins, y_bins)
        };

        // Primary table: build new linearly spaced axes from current endpoints, interpolate Z.
        let primary = get_table_data_internal(self, &table_name).await?;
        let x0 = *primary.x_bins.first().unwrap_or(&0.0);
        let x1 = *primary.x_bins.last().unwrap_or(&8000.0);
        let y0 = *primary.y_bins.first().unwrap_or(&0.0);
        let y1 = *primary.y_bins.last().unwrap_or(&100.0);
        let new_x = dynamic_table::linspace_bins(x0, x1, new_cols);
        let new_y = dynamic_table::linspace_bins(y0, y1, new_rows);

        let mut tables_to_resize = shared_tables;
        if tables_to_resize.is_empty() {
            tables_to_resize.push(primary.name.clone());
        }

        // Shared axes: write bins once from the primary table's endpoints.
        let mut wrote_bins = false;
        for name in &tables_to_resize {
            let current = get_table_data_internal(self, name).await?;
            let result = table_ops::rebin_table(
                &current.x_bins,
                &current.y_bins,
                &current.z_values,
                new_x.clone(),
                new_y.clone(),
                true,
            );
            update_table_z_values_internal(self, name, result.z_values).await?;

            if !wrote_bins {
                let (x_name, y_name) = {
                    let def_guard = self.definition.lock().await;
                    let def = def_guard.as_ref().ok_or("Definition not loaded")?;
                    let t = def
                        .get_table_by_name_or_map(name)
                        .ok_or_else(|| format!("Table {} not found", name))?;
                    (t.x_bins.clone(), t.y_bins.clone())
                };
                // Prefer primary axis names when available.
                let x_name = if x_first.is_empty() {
                    x_name
                } else {
                    x_first.clone()
                };
                let y_name = y_first.clone().or(y_name);
                update_constant_array_internal(self, &x_name, result.x_bins).await?;
                if let Some(y) = y_name {
                    update_constant_array_internal(self, &y, result.y_bins).await?;
                }
                wrote_bins = true;
            }
        }

        self.update_constant(cols_const, new_cols as f64).await?;
        self.update_constant(rows_const, new_rows as f64).await?;

        Ok(get_table_data_internal(self, &table_name).await?)
    }

    pub async fn interpolate_linear(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
        axis: String,
    ) -> BackendResult<TableData> {
        let axis_enum = match axis.to_lowercase().as_str() {
            "row" => table_ops::InterpolationAxis::Row,
            "col" => table_ops::InterpolationAxis::Col,
            _ => return Err("Invalid interpolation axis".into()),
        };

        let table_data = get_table_data_internal(self, &table_name).await?;
        let new_z_values =
            table_ops::interpolate_linear(&table_data.z_values, selected_cells, axis_enum);

        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    pub async fn add_offset(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
        offset: f64,
    ) -> BackendResult<TableData> {
        let table_data = get_table_data_internal(self, &table_name).await?;
        let new_z_values = table_ops::add_offset(&table_data.z_values, selected_cells, offset);

        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    pub async fn fill_region(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
        direction: String,
    ) -> BackendResult<TableData> {
        let dir_enum = match direction.to_lowercase().as_str() {
            "right" => table_ops::FillDirection::Right,
            "down" => table_ops::FillDirection::Down,
            _ => return Err("Invalid fill direction".into()),
        };

        let table_data = get_table_data_internal(self, &table_name).await?;
        let new_z_values = table_ops::fill_region(&table_data.z_values, selected_cells, dir_enum);

        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    /// Applies Gaussian smoothing to selected table cells.
    ///
    /// Uses weighted averaging from neighboring cells to smooth transitions.
    ///
    /// # Arguments
    /// * `table_name` - Table name from INI definition
    /// * `factor` - Smoothing factor (higher = more smoothing)
    /// * `selected_cells` - Vector of (row, col) coordinates to smooth
    ///
    /// Returns: Updated TableData with smoothed values
    pub async fn smooth_table(
        &self,
        table_name: String,
        factor: f64,
        selected_cells: Vec<(usize, usize)>,
    ) -> BackendResult<TableData> {
        // Get current table data
        let table_data = get_table_data_internal(self, &table_name).await?;

        // Apply smooth operation (cells are already in (row, col) format from frontend)
        let new_z_values = table_ops::smooth_table(&table_data.z_values, selected_cells, factor);

        // Save the modified values
        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    /// Interpolates values between corner cells of selected region.
    ///
    /// Uses bilinear interpolation to fill in values between the
    /// corner cells of the selection rectangle.
    ///
    /// # Arguments
    /// * `table_name` - Table name from INI definition
    /// * `selected_cells` - Vector of (row, col) coordinates to interpolate
    ///
    /// Returns: Updated TableData with interpolated values
    pub async fn interpolate_cells(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
    ) -> BackendResult<TableData> {
        // Get current table data
        let table_data = get_table_data_internal(self, &table_name).await?;

        // Apply interpolate operation
        let new_z_values = table_ops::interpolate_cells(&table_data.z_values, selected_cells);

        // Save the modified values
        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    /// Scales selected cells by a multiplication factor.
    ///
    /// # Arguments
    /// * `table_name` - Table name from INI definition
    /// * `selected_cells` - Vector of (row, col) coordinates to scale
    /// * `scale_factor` - Multiplication factor (e.g., 1.1 for +10%)
    ///
    /// Returns: Updated TableData with scaled values
    pub async fn scale_cells(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
        scale_factor: f64,
    ) -> BackendResult<TableData> {
        // Get current table data
        let table_data = get_table_data_internal(self, &table_name).await?;

        // Apply scale operation
        let new_z_values =
            table_ops::scale_cells(&table_data.z_values, selected_cells, scale_factor);

        // Save the modified values
        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }

    /// Sets all selected cells to the same value.
    ///
    /// # Arguments
    /// * `table_name` - Table name from INI definition
    /// * `selected_cells` - Vector of (row, col) coordinates to set
    /// * `value` - Value to assign to all selected cells
    ///
    /// Returns: Updated TableData with modified values
    pub async fn set_cells_equal(
        &self,
        table_name: String,
        selected_cells: Vec<(usize, usize)>,
        value: f64,
    ) -> BackendResult<TableData> {
        // Get current table data
        let table_data = get_table_data_internal(self, &table_name).await?;

        // Apply set equal operation (mutates in place)
        let mut new_z_values = table_data.z_values.clone();
        table_ops::set_cells_equal(&mut new_z_values, selected_cells, value);

        // Save the modified values
        update_table_z_values_internal(self, &table_name, new_z_values).await?;

        // What was stored, which encoding may have rounded, not what was asked for.
        Ok(get_table_data_internal(self, &table_name).await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::table_internals::get_table_data_internal;
    use crate::table_internals::table_tests::{table_image, table_session};
    use crate::test_fixtures::{connect_simulator, parse, session_with_project, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::protocol::ConnectionConfig;
    use libretune_core::simulator::EcuSimulator;
    use libretune_core::tune::history::Source;
    use libretune_core::tune::{TuneCache, TuneFile};
    use std::sync::Arc;
    use std::time::Duration;

    /// The table as [`table_image`] fills it: 50.0 rising by 0.5 per column
    /// and 2.0 per row.
    fn original() -> Vec<Vec<f64>> {
        vec![
            vec![50.0, 50.5, 51.0, 51.5],
            vec![52.0, 52.5, 53.0, 53.5],
            vec![54.0, 54.5, 55.0, 55.5],
        ]
    }

    /// Every cell equals [`original`] except those listed.
    fn original_with(changes: &[((usize, usize), f64)]) -> Vec<Vec<f64>> {
        let mut z = original();
        for &((r, c), v) in changes {
            z[r][c] = v;
        }
        z
    }

    /// What the op returned is what the session now holds.
    async fn stored(session: &Backend) -> Vec<Vec<f64>> {
        get_table_data_internal(session, "veTbl")
            .await
            .unwrap()
            .z_values
    }

    #[tokio::test]
    async fn set_equal_scale_and_offset_change_only_the_selected_cells() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let t = session
            .set_cells_equal("veTbl".into(), vec![(0, 0), (1, 1)], 60.0)
            .await
            .unwrap();
        let expected = original_with(&[((0, 0), 60.0), ((1, 1), 60.0)]);
        assert_eq!(t.z_values, expected);
        assert_eq!(stored(&session).await, expected);

        let t = session
            .scale_cells("veTbl".into(), vec![(2, 0)], 2.0)
            .await
            .unwrap();
        assert_eq!(t.z_values[2][0], 108.0);
        assert_eq!(t.z_values[2][1], 54.5);

        let t = session
            .add_offset("veTbl".into(), vec![(2, 3)], -5.5)
            .await
            .unwrap();
        assert_eq!(t.z_values[2][3], 50.0);
        assert_eq!(t.z_values[2][2], 55.0);
        assert_eq!(stored(&session).await, t.z_values);
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn linear_interpolation_runs_along_the_chosen_axis() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        session
            .set_cells_equal("veTbl".into(), vec![(0, 3)], 54.5)
            .await
            .unwrap();
        let row: Vec<_> = (0..4).map(|c| (0, c)).collect();

        let t = session
            .interpolate_linear("veTbl".into(), row, "row".into())
            .await
            .unwrap();

        assert_eq!(t.z_values[0], vec![50.0, 51.5, 53.0, 54.5]);
        assert_eq!(t.z_values[1], original()[1]);
        assert_eq!(stored(&session).await, t.z_values);

        let col: Vec<_> = (0..3).map(|r| (r, 1)).collect();
        session
            .set_cells_equal("veTbl".into(), vec![(1, 1)], 70.0)
            .await
            .unwrap();
        let t = session
            .interpolate_linear("veTbl".into(), col, "COL".into())
            .await
            .unwrap();
        // Column 1 runs 51.5 (row 0, from above) to 54.5.
        assert_eq!(t.z_values[1][1], 53.0);

        let err = session
            .interpolate_linear("veTbl".into(), vec![(0, 0)], "diagonal".into())
            .await
            .err()
            .expect("must fail");
        assert!(
            err.to_string().contains("Invalid interpolation axis"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn fill_copies_the_first_selected_cell_right_or_down() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let t = session
            .fill_region("veTbl".into(), vec![(1, 0), (1, 1), (1, 2)], "right".into())
            .await
            .unwrap();
        assert_eq!(t.z_values[1], vec![52.0, 52.0, 52.0, 53.5]);

        let t = session
            .fill_region("veTbl".into(), vec![(0, 3), (1, 3), (2, 3)], "Down".into())
            .await
            .unwrap();
        assert_eq!(
            t.z_values.iter().map(|r| r[3]).collect::<Vec<_>>(),
            vec![51.5, 51.5, 51.5]
        );
        assert_eq!(stored(&session).await, t.z_values);

        let err = session
            .fill_region("veTbl".into(), vec![(0, 0)], "up".into())
            .await
            .err()
            .expect("must fail");
        assert!(err.to_string().contains("Invalid fill direction"), "{err}");
    }

    #[tokio::test]
    async fn smoothing_pulls_a_spike_toward_its_neighbours() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        session
            .set_cells_equal("veTbl".into(), vec![(1, 1)], 100.0)
            .await
            .unwrap();

        let t = session
            .smooth_table("veTbl".into(), 1.0, vec![(1, 1)])
            .await
            .unwrap();

        let spike = t.z_values[1][1];
        assert!(spike < 100.0 && spike > 52.5, "{spike}");
        assert_eq!(t.z_values, original_with(&[((1, 1), spike)]));
        assert_eq!(stored(&session).await, t.z_values);
    }

    #[tokio::test]
    async fn cell_interpolation_rebuilds_the_inside_from_the_corners() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        session
            .set_cells_equal("veTbl".into(), vec![(1, 1), (1, 2)], 0.0)
            .await
            .unwrap();
        let all: Vec<_> = (0..3).flat_map(|r| (0..4).map(move |c| (r, c))).collect();

        // The original table is bilinear, so the corners give it back.
        session
            .interpolate_cells("veTbl".into(), all)
            .await
            .unwrap();

        let after = stored(&session).await;
        for (got, want) in after.iter().flatten().zip(original().iter().flatten()) {
            assert!((got - want).abs() < 1e-9, "{after:?}");
        }
    }

    #[tokio::test]
    async fn rebinning_moves_the_axis_and_resamples_the_cells() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let x = vec![1000.0, 2000.0, 3000.0, 4000.0];
        // 76 kPa sits 52% of the way from the 50 to the 100 kPa row.
        let y = vec![50.0, 76.0, 150.0];

        let t = session
            .rebin_table("veTbl".into(), x.clone(), y.clone(), true)
            .await
            .unwrap();

        assert_eq!(t.y_bins, y);
        let back = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(back.x_bins, x);
        assert_eq!(back.y_bins, y);
        // Resampled to 51.04 and so on, which the table's 0.5 resolution
        // stores as 51.0 (raw 102). The tune and the returned table hold what
        // the ECU holds, not the unrounded values (#413).
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 12, 4).unwrap(),
            &[102, 103, 104, 105]
        );
        drop(cache);
        assert_eq!(back.z_values[1], vec![51.0, 51.5, 52.0, 52.5]);
        assert_eq!(t.z_values, back.z_values);
        assert_eq!(back.z_values[0], original()[0]);
        assert_eq!(back.z_values[2], original()[2]);
    }

    #[tokio::test]
    async fn every_op_names_a_table_it_cannot_find() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let t = || "nope".to_string();
        let errors = [
            session.rebin_table(t(), vec![], vec![], true).await.err(),
            session.add_offset(t(), vec![], 1.0).await.err(),
            session.smooth_table(t(), 1.0, vec![]).await.err(),
            session.interpolate_cells(t(), vec![]).await.err(),
            session.scale_cells(t(), vec![], 1.0).await.err(),
            session.set_cells_equal(t(), vec![], 1.0).await.err(),
            session.resize_table_size(t(), 2, 2).await.err(),
        ];
        for err in errors {
            let err = err.expect("must fail").to_string();
            assert!(err.contains("nope"), "{err}");
        }
    }

    /// A 4x4 table whose active size lives in `veTableCols` / `veTableRows`
    /// (2 to 4 each), as rusEFI and epicEFI declare theirs.
    const RESIZE_INI: &str = r#"
[MegaTune]
signature = "resize test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 32

page = 1
veTableRows = scalar, U08, 0, "", 1, 0, 2, 4, 0
veTableCols = scalar, U08, 1, "", 1, 0, 2, 4, 0
veTable = array, U08, 2, [{veTableCols}x{veTableRows}], "%", 1, 0, 0, 255, 0
veLoadBins = array, U08, 18, [{veTableRows}], "kPa", 1, 0, 0, 255, 0
veRpmBins = array, U08, 22, [{veTableCols}], "RPM", 100, 0, 0, 25500, 0
reqFuel = scalar, U08, 26, "ms", 0.1, 0, 0, 25.5, 1

[ConstantsExtensions]
defaultValue = veTableRows, 4
defaultValue = veTableCols, 4
maximumElements = veTable, 16

[TableEditor]
table = veTable1, veTableMap, "VE Table", 1
  xBins = veRpmBins, rpm
  yBins = veLoadBins, map
  zBins = veTable
"#;

    /// 4x4: RPM 1000-4000, load 20-80, cell (r, c) = 20 + 10r + c.
    async fn resize_session() -> Backend {
        let def = parse(RESIZE_INI);
        let mut page = vec![0u8; 32];
        page[0] = 4;
        page[1] = 4;
        for r in 0..4 {
            for c in 0..4 {
                page[2 + r * 4 + c] = (20 + 10 * r + c) as u8;
            }
        }
        page[18..22].copy_from_slice(&[20, 40, 60, 80]);
        page[22..26].copy_from_slice(&[10, 20, 30, 40]);
        let session = Backend::for_test();
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, page.clone());
        let mut tune = TuneFile::new(def.signature.clone());
        tune.pages.insert(0, page);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    #[tokio::test]
    async fn resizing_writes_the_new_size_and_resamples_offline() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = resize_session().await;
        let before = get_table_data_internal(&session, "veTable1").await.unwrap();
        assert_eq!((before.x_bins.len(), before.y_bins.len()), (4, 4));

        let t = session
            .resize_table_size("veTable1".into(), 2, 3)
            .await
            .unwrap();

        assert_eq!(t.x_bins, vec![1000.0, 4000.0]);
        assert_eq!(t.y_bins, vec![20.0, 50.0, 80.0]);
        // Load 50 sits halfway between rows 1 and 2.
        assert_eq!(
            t.z_values,
            vec![vec![20.0, 23.0], vec![35.0, 38.0], vec![50.0, 53.0]]
        );
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 0, 2).unwrap(),
            &[3, 2],
            "rows, cols"
        );
        drop(cache);
        let again = get_table_data_internal(&session, "veTable1").await.unwrap();
        assert_eq!(again.z_values, t.z_values);
    }

    /// The sizes in the tune: rows, columns.
    async fn sizes(session: &Backend) -> Vec<u8> {
        let cache = session.tune_cache.lock().await;
        cache
            .as_ref()
            .unwrap()
            .read_bytes(0, 0, 2)
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn a_running_engine_keeps_its_table_sizes() {
        let _symbols = INI_SYMBOLS.lock().await;
        // The engine speed under the name rusEFI, FOME and epicEFI give it.
        let ini = format!(
            "{RESIZE_INI}\n[OutputChannels]\nochBlockSize = 16\n\
             RPMValue = scalar, U16, 4, \"RPM\", 1, 0\n"
        );
        let (session, _host, _dir) = session_with_project(&ini).await;
        let session = Arc::new(session);
        let simulator = connect_simulator(&session).await;
        let mut page = vec![0u8; 32];
        page[..2].copy_from_slice(&[4, 4]);
        page[18..22].copy_from_slice(&[20, 40, 60, 80]);
        page[22..26].copy_from_slice(&[10, 20, 30, 40]);
        let mut tune = TuneFile::new("resize test 1");
        tune.pages.insert(0, page.clone());
        *session.current_tune.lock().await = Some(tune);
        let mut cache = TuneCache::from_definition(&parse(&ini));
        cache.load_page(0, page);
        *session.tune_cache.lock().await = Some(cache);
        session.start_history().await;

        // Connected, ignition on, engine off.
        session
            .resize_table_size("veTable1".into(), 2, 3)
            .await
            .unwrap();
        assert!(session.record_history(Source::You).await);
        assert_eq!(sizes(&session).await, [3, 2]);

        simulator.tick_engine(Duration::from_secs(2));
        let refused = |e: crate::BackendError| {
            let e = e.to_string();
            assert!(e.starts_with("The engine is running ("), "{e}");
        };
        refused(
            session
                .resize_table_size("veTable1".into(), 4, 4)
                .await
                .err()
                .expect("must fail"),
        );
        // Undo would change the size too. It stays there for later.
        refused(session.undo_tune().await.unwrap_err());
        assert_eq!(sizes(&session).await, [3, 2]);
        assert!(session.tune_history().await.can_undo);
        // Other changes are taken back as ever.
        session
            .update_constant("reqFuel".into(), 5.0)
            .await
            .unwrap();
        assert!(session.undo_tune().await.unwrap());

        session.disconnect_ecu().await.unwrap();
        assert!(session.undo_tune().await.unwrap());
        assert_eq!(sizes(&session).await, [4, 4]);
    }

    #[tokio::test]
    async fn only_the_definition_of_the_ecus_own_firmware_may_resize() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(RESIZE_INI).await;
        let session = Arc::new(session);
        let mut page = vec![0u8; 32];
        page[..2].copy_from_slice(&[4, 4]);
        page[18..22].copy_from_slice(&[20, 40, 60, 80]);
        page[22..26].copy_from_slice(&[10, 20, 30, 40]);
        let mut tune = TuneFile::new("resize test 1");
        tune.pages.insert(0, page.clone());
        *session.current_tune.lock().await = Some(tune);
        let mut cache = TuneCache::from_definition(&parse(RESIZE_INI));
        cache.load_page(0, page);
        *session.tune_cache.lock().await = Some(cache);
        session.start_history().await;
        session
            .resize_table_size("veTable1".into(), 2, 3)
            .await
            .unwrap();
        assert!(session.record_history(Source::You).await);

        // An ECU with another version of the firmware: a partial match.
        let mut other = parse(RESIZE_INI);
        other.signature = "resize test 2".into();
        let simulator = EcuSimulator::from_definition(&other);
        let channel = simulator.channel();
        session
            .connect_with(ConnectionConfig::default(), move |conn| {
                conn.connect_with_channel(Box::new(channel))
            })
            .await
            .unwrap();
        let refused = |e: String| assert!(e.starts_with("The ECU's firmware is not"), "{e}");
        refused(
            session
                .resize_table_size("veTable1".into(), 4, 4)
                .await
                .err()
                .expect("must fail")
                .to_string(),
        );
        refused(session.undo_tune().await.unwrap_err().to_string());
        assert_eq!(sizes(&session).await, [3, 2]);

        // Without the ECU there is nothing to protect.
        session.disconnect_ecu().await.unwrap();
        assert!(session.undo_tune().await.unwrap());
        assert_eq!(sizes(&session).await, [4, 4]);
    }

    #[tokio::test]
    async fn resizing_refuses_sizes_out_of_range_and_fixed_tables() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = resize_session().await;
        let err = session
            .resize_table_size("veTable1".into(), 5, 2)
            .await
            .err()
            .expect("must fail");
        assert!(!err.to_string().is_empty());
        let size = session
            .tune_cache
            .lock()
            .await
            .as_ref()
            .unwrap()
            .read_bytes(0, 0, 2)
            .unwrap()
            .to_vec();
        assert_eq!(size, vec![4, 4], "a refused resize changes nothing");
        drop(_symbols);

        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let err = session
            .resize_table_size("veTbl".into(), 2, 2)
            .await
            .err()
            .expect("must fail");
        assert!(err.to_string().contains("not resizable"), "{err}");
    }
}
