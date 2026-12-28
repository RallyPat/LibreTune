//! TableData struct and internal table helpers (extracted from lib.rs).

use crate::string_context::{build_string_context_filtered, numeric_context_from_tune_def};
use crate::Backend;
use libretune_core::dynamic_table::{self, TableSizeInfo};
use libretune_core::ini::expression::evaluate_display_string;
use libretune_core::ini::{Constant, DataType, Endianness};
use libretune_core::tune::{TuneFile, TuneValue};
use serde::Serialize;

/// Keep the three representations of one constant in step.
///
/// A written value lives in three places and they have to move together: the
/// `TuneCache` page bytes, the `TuneFile` page bytes, and `tune.constants`.
/// Offline reads prefer the parsed msq constants over page data
/// (`read_const_values` checks `tune.constants` first) and `save_msq`
/// serialises *only* constants - page bytes are never emitted - so leaving the
/// constants leg out means the value is absent from the file that was just
/// saved, while the cache and pages both hold it.
///
/// `tune.constants` gets what `raw_data` decodes to, not `value` as given:
/// encoding rounds to the constant's data type and scale, so a VE cell
/// scaled to 85.4 is stored as 85, and the saved tune has to say 85 too.
/// `value` still decides the shape: scalar or array, and how many elements.
/// Bits and string constants keep `value` as given.
///
/// `set_constant_with_page` rather than a bare `constants.insert`: `save_msq`
/// groups by `constant_pages`, so a constant the tune did not already carry
/// would otherwise be written out under page 0.
pub fn sync_constant_into_tune(
    cache: &mut libretune_core::tune::TuneCache,
    tune: &mut TuneFile,
    constant: &Constant,
    raw_data: &[u8],
    endianness: Endianness,
    _default_page_bytes: usize,
    value: TuneValue,
) {
    cache.write_bytes(constant.page, constant.offset, raw_data);
    tune.patch_page_bytes(constant.page, constant.offset, raw_data);
    let stored = stored_value(constant, raw_data, endianness, value);
    tune.set_constant_with_page(constant.name.clone(), stored, constant.page);
}

/// `value` as the ECU will read it back from `raw_data`. Falls back to `value`
/// when the bytes cannot be decoded: a bits or string constant, or `raw_data`
/// shorter than `value`.
pub(crate) fn stored_value(
    constant: &Constant,
    raw_data: &[u8],
    endianness: Endianness,
    value: TuneValue,
) -> TuneValue {
    let data_type = constant.data_type;
    if matches!(data_type, DataType::Bits | DataType::String) {
        return value;
    }
    let decode = |count: usize| -> Option<Vec<f64>> {
        (0..count)
            .map(|i| {
                data_type
                    .read_from_bytes(raw_data, i * data_type.size_bytes(), endianness)
                    .map(|raw| constant.raw_to_display(raw))
            })
            .collect()
    };
    match value {
        TuneValue::Array(given) => match decode(given.len()) {
            Some(stored) => TuneValue::Array(stored),
            None => TuneValue::Array(given),
        },
        TuneValue::Scalar(given) => match decode(1) {
            Some(stored) => TuneValue::Scalar(stored[0]),
            None => TuneValue::Scalar(given),
        },
        other => other,
    }
}

/// [`sync_constant_into_tune`] for callers that hold `crate::Backend` rather than the
/// tune itself, marking the tune modified afterwards.
pub async fn mirror_write_into_tune(
    state: &crate::Backend,
    cache: &mut libretune_core::tune::TuneCache,
    constant: &Constant,
    raw_data: &[u8],
    endianness: Endianness,
    default_page_bytes: usize,
    values: &[f64],
) {
    let mut tune_guard = state.current_tune.lock().await;
    if let Some(tune) = tune_guard.as_mut() {
        sync_constant_into_tune(
            cache,
            tune,
            constant,
            raw_data,
            endianness,
            default_page_bytes,
            TuneValue::Array(values.to_vec()),
        );
    } else {
        // No tune open: the cache is still the live view, so keep it current.
        cache.write_bytes(constant.page, constant.offset, raw_data);
    }
    drop(tune_guard);

    *state.tune_modified.lock().await = true;
}

#[derive(Serialize, Clone)]
pub struct TableData {
    pub name: String,
    pub title: String,
    pub x_bins: Vec<f64>,
    pub y_bins: Vec<f64>,
    pub z_values: Vec<Vec<f64>>,
    pub x_axis_name: String,
    pub y_axis_name: String,
    /// Output channel name for X-axis (used for live cell highlighting)
    pub x_output_channel: Option<String>,
    /// Output channel name for Y-axis (used for live cell highlighting)
    pub y_output_channel: Option<String>,
    /// Present when the INI declares TunerStudio dynamically sized arrays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_info: Option<TableSizeInfoDto>,
    /// Units, decimals and range of the X bins, Y bins (default for a 2D
    /// table) and values, from their INI constants.
    pub x_format: ValueFormat,
    pub y_format: ValueFormat,
    pub z_format: ValueFormat,
}

/// How a table's numbers are shown and the range they may take: from the
/// INI constant that holds them.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct ValueFormat {
    pub units: String,
    pub digits: u8,
    pub min: f64,
    pub max: f64,
}

impl ValueFormat {
    pub fn of(constant: &Constant) -> Self {
        Self {
            units: constant.units.clone(),
            digits: constant.digits,
            min: constant.min,
            max: constant.max,
        }
    }
}

#[derive(Serialize, Clone)]
pub struct TableSizeInfoDto {
    pub resizable: bool,
    pub cols_const: String,
    pub rows_const: String,
    pub min_cols: usize,
    pub max_cols: usize,
    pub min_rows: usize,
    pub max_rows: usize,
    pub max_elements: usize,
    pub active_cols: usize,
    pub active_rows: usize,
}

impl From<&TableSizeInfo> for TableSizeInfoDto {
    fn from(info: &TableSizeInfo) -> Self {
        Self {
            resizable: true,
            cols_const: info.cols_const.clone(),
            rows_const: info.rows_const.clone(),
            min_cols: info.min_cols,
            max_cols: info.max_cols,
            min_rows: info.min_rows,
            max_rows: info.max_rows,
            max_elements: info.max_elements,
            active_cols: info.active_cols,
            active_rows: info.active_rows,
        }
    }
}

// Tune health/anomaly/predicted_fills/dyno_overlay extracted to commands/tune_health.rs
/// Read one constant's values out of the loaded tune.
///
/// Every failure returns an error rather than a zero. This used to
/// substitute `0.0` for an element that would not decode and
/// `vec![0.0; element_count]` for a missing or short page, then hand the
/// result to the editor as though it had come from the tune. A table of
/// zeros is not a recognisable failure - it looks like a table someone
/// zeroed - and the first edit sends those zeros back down
/// `update_table_data`, so a display fault becomes a written one. A zero
/// VE or dwell table is also the shape most likely to hurt if it is
/// believed. `read_axis_bins` and `read_table_z_values` already refuse the
/// same conditions.
///
/// The `tune.constants` path below is left alone: it returns values that
/// really are in the tune, so nothing is fabricated there.
pub fn read_const_values(
    constant: &Constant,
    tune: Option<&TuneFile>,
    endianness: libretune_core::ini::Endianness,
) -> Result<Vec<f64>, String> {
    let element_count = constant.shape.element_count();
    let element_size = constant.data_type.size_bytes();
    let tune_file = tune.ok_or_else(|| {
        format!(
            "No tune is loaded, so '{}' has no values to show.",
            constant.name
        )
    })?;

    if let Some(tune_value) = tune_file.get_value(&constant.name) {
        match tune_value {
            TuneValue::Array(arr) => return Ok(arr.clone()),
            TuneValue::Scalar(v) => return Ok(vec![*v]),
            _ => {}
        }
    }

    let page_data = tune_file.pages.get(&constant.page).ok_or_else(|| {
        format!(
            "'{}' lives on page {}, which the loaded tune does not contain.",
            constant.name, constant.page
        )
    })?;

    let offset = constant.offset as usize;
    let total_bytes = element_count * element_size;
    if offset + total_bytes > page_data.len() {
        return Err(format!(
            "'{}' needs {total_bytes} bytes at offset {offset} of page {}, which holds                  only {}. Re-sync the tune and try again.",
            constant.name,
            constant.page,
            page_data.len()
        ));
    }

    let mut values = Vec::with_capacity(element_count);
    for i in 0..element_count {
        let elem_offset = offset + i * element_size;
        let raw_val = constant
            .data_type
            .read_from_bytes(page_data, elem_offset, endianness)
            .ok_or_else(|| {
                format!(
                    "Element {i} of {element_count} in '{}' could not be decoded from                          page {}. Re-sync the tune and try again.",
                    constant.name, constant.page
                )
            })?;
        values.push(constant.raw_to_display(raw_val));
    }
    Ok(values)
}

/// Helper function to get table data internally (avoids code duplication)
pub async fn get_table_data_internal(
    state: &crate::Backend,
    table_name: &str,
) -> Result<TableData, String> {
    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref().ok_or("Definition not loaded")?;
    let endianness = def.endianness;

    let table = def
        .get_table_by_name_or_map(table_name)
        .ok_or_else(|| format!("Table {} not found", table_name))?;

    let x_bins_name = table.x_bins.clone();
    let y_bins_name = table.y_bins.clone();
    let map_name = table.map.clone();
    let is_3d = table.is_3d();
    let table_name_out = table.name.clone();
    let table_title = table.title.clone();
    let x_label = table
        .x_label
        .clone()
        .unwrap_or_else(|| table.x_bins.clone());
    let y_label = table
        .y_label
        .clone()
        .unwrap_or_else(|| table.y_bins.clone().unwrap_or_default());
    let x_output_channel = table.x_output_channel.clone();
    let y_output_channel = table.y_output_channel.clone();

    let x_const = def
        .constants
        .get(&x_bins_name)
        .ok_or_else(|| format!("Constant {} not found", x_bins_name))?
        .clone();
    let y_const = y_bins_name
        .as_ref()
        .and_then(|name| def.constants.get(name).cloned());
    let z_const = def
        .constants
        .get(&map_name)
        .ok_or_else(|| format!("Constant {} not found", map_name))?
        .clone();

    // Snapshot enough to resolve active size without re-locking definition later.
    let size_snapshot = dynamic_table::table_size_info(def, table, &|_| None).map(|info| {
        let cols_c = def.constants.get(&info.cols_const).cloned();
        let rows_c = def.constants.get(&info.rows_const).cloned();
        let defaults = def.default_values.clone();
        let max_elements = info.max_elements;
        (info, cols_c, rows_c, defaults, max_elements)
    });

    drop(def_guard);

    // Read from tune file (offline mode)
    let tune_guard = state.current_tune.lock().await;

    let x_bins_full = read_const_values(&x_const, tune_guard.as_ref(), endianness)?;
    let y_bins_full = if let Some(ref y) = y_const {
        read_const_values(y, tune_guard.as_ref(), endianness)?
    } else {
        // A 2D table has no Y axis to read; this placeholder is not a value
        // standing in for one that could not be read.
        vec![0.0]
    };
    let z_flat = read_const_values(&z_const, tune_guard.as_ref(), endianness)?;

    let size_info = size_snapshot.map(|(mut info, cols_c, rows_c, defaults, max_elements)| {
        info.active_cols = dynamic_table::resolve_axis_count(
            cols_c
                .as_ref()
                .and_then(|c| read_scalar_from_tune(c, tune_guard.as_ref(), endianness)),
            info.min_cols,
            info.max_cols,
            defaults.get(&info.cols_const).copied(),
        );
        info.active_rows = dynamic_table::resolve_axis_count(
            rows_c
                .as_ref()
                .and_then(|c| read_scalar_from_tune(c, tune_guard.as_ref(), endianness)),
            info.min_rows,
            info.max_rows,
            defaults.get(&info.rows_const).copied(),
        );
        info.max_elements = max_elements;
        info.clamp_to_budget();
        info
    });

    drop(tune_guard);

    let (x_bins, y_bins, z_values, size_dto) = if let Some(ref info) = size_info {
        let x_bins = dynamic_table::slice_bins(&x_bins_full, info.active_cols);
        let y_bins = if is_3d {
            dynamic_table::slice_bins(&y_bins_full, info.active_rows)
        } else {
            y_bins_full
        };
        let z_values = dynamic_table::unpack_z(
            &z_flat,
            info.active_cols,
            if is_3d { info.active_rows } else { 1 },
        );
        (x_bins, y_bins, z_values, Some(TableSizeInfoDto::from(info)))
    } else {
        let x_size = x_bins_full.len();
        let y_size = if is_3d { y_bins_full.len() } else { 1 };
        let mut z_values = Vec::with_capacity(y_size);
        for y in 0..y_size {
            let mut row = Vec::with_capacity(x_size);
            for x in 0..x_size {
                let idx = y * x_size + x;
                row.push(*z_flat.get(idx).unwrap_or(&0.0));
            }
            z_values.push(row);
        }
        (x_bins_full, y_bins_full, z_values, None)
    };

    let size_info = if let Some(mut dto) = size_dto {
        // Hide Set Size when a connected ECU fully mismatches the INI.
        if crate::signature::connected_signature_is_mismatch(state).await {
            dto.resizable = false;
        }
        Some(dto)
    } else {
        None
    };

    // Only the two axis-label display strings are evaluated here. The
    // unfiltered context clone (~100 ms per call on a real Speeduino INI,
    // while holding the definition/tune/project locks) made merely opening a
    // table feel wedged with a live stream running (issue #132). Build only
    // the entries the labels can reference instead.
    // Units may be expressions too (`{ bitStringValue(fuelUnits,
    // fuelAlgorithm) }` for a load axis), so theirs are added.
    let mut formats = [
        ValueFormat::of(&x_const),
        y_const.as_ref().map(ValueFormat::of).unwrap_or_default(),
        ValueFormat::of(&z_const),
    ];
    let label_filter = {
        let mut names = crate::string_context::referenced_identifiers(&x_label);
        names.extend(crate::string_context::referenced_identifiers(&y_label));
        for format in &formats {
            names.extend(crate::string_context::referenced_identifiers(&format.units));
        }
        names
    };
    let string_ctx = build_string_context_filtered(state, Some(&label_filter)).await;
    let numeric = {
        let def = state.definition.lock().await;
        let tune = state.current_tune.lock().await;
        numeric_context_from_tune_def(tune.as_ref(), def.as_ref())
    };

    for format in &mut formats {
        format.units = evaluate_display_string(&format.units, &numeric, Some(&string_ctx));
    }
    let [x_format, y_format, z_format] = formats;

    Ok(TableData {
        name: table_name_out,
        title: table_title,
        x_bins,
        y_bins,
        z_values,
        x_axis_name: evaluate_display_string(&x_label, &numeric, Some(&string_ctx)),
        y_axis_name: evaluate_display_string(&y_label, &numeric, Some(&string_ctx)),
        x_output_channel,
        y_output_channel,
        size_info,
        x_format,
        y_format,
        z_format,
    })
}

fn read_scalar_from_tune(
    constant: &Constant,
    tune: Option<&TuneFile>,
    endianness: libretune_core::ini::Endianness,
) -> Option<f64> {
    let tune_file = tune?;
    if let Some(tune_value) = tune_file.get_value(&constant.name) {
        match tune_value {
            TuneValue::Scalar(v) => return Some(*v),
            TuneValue::Array(arr) if !arr.is_empty() => return Some(arr[0]),
            _ => {}
        }
    }
    let page_data = tune_file.pages.get(&constant.page)?;
    let offset = constant.offset as usize;
    let raw = constant
        .data_type
        .read_from_bytes(page_data, offset, endianness)?;
    Some(constant.raw_to_display(raw))
}

/// A table's cells as the constant stores them, row after row. A table with
/// a size of its own (`[{cols}x{rows}]`) can use fewer cells than it has room
/// for: the rows are packed at the front, and the room behind them keeps what
/// it holds.
pub(crate) fn flat_z(
    constant: &Constant,
    cache: Option<&libretune_core::tune::TuneCache>,
    endianness: Endianness,
    z_values: Vec<Vec<f64>>,
) -> Result<Vec<f64>, String> {
    let allocated = dynamic_table::allocated_elements(constant);
    let active_rows = z_values.len();
    let active_cols = z_values.first().map(|r| r.len()).unwrap_or(0);
    let active_len = active_rows.saturating_mul(active_cols);

    // Fixed tables: require full footprint. Dynamic tables: pack active region.
    if constant.dynamic_size.is_some() {
        if active_len == 0 || active_len > allocated {
            return Err(format!(
                "Invalid dynamic table size: {}x{} (budget {})",
                active_rows, active_cols, allocated
            ));
        }
        let mut allocated_flat = vec![0.0; allocated];
        if let Some(cache) = cache {
            if let Some(page) = cache.get_page(constant.page) {
                let element_size = constant.data_type.size_bytes();
                let start = constant.offset as usize;
                for (i, slot) in allocated_flat.iter_mut().enumerate() {
                    let off = start + i * element_size;
                    if let Some(raw) = constant.data_type.read_from_bytes(page, off, endianness) {
                        *slot = constant.raw_to_display(raw);
                    }
                }
            }
        }
        dynamic_table::pack_z_into(&mut allocated_flat, &z_values);
        Ok(allocated_flat)
    } else {
        let flat: Vec<f64> = z_values.into_iter().flatten().collect();
        if flat.len() != allocated {
            return Err(format!(
                "Invalid data size: expected {}, got {}",
                allocated,
                flat.len()
            ));
        }
        Ok(flat)
    }
}

/// Helper function to update table z_values internally
pub async fn update_table_z_values_internal(
    state: &crate::Backend,
    table_name: &str,
    z_values: Vec<Vec<f64>>,
) -> Result<(), String> {
    // Snapshot only what we need from the definition, then drop the lock
    // before doing any ECU I/O below — holding it across a blocking
    // conn.write_memory() call starves every other command that needs the
    // definition (e.g. load_tune, table/constant reads).
    let (constant, endianness, default_page_bytes) = {
        let def_guard = state.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let table = def
            .get_table_by_name_or_map(table_name)
            .ok_or_else(|| format!("Table {} not found", table_name))?;
        let constant = def
            .constants
            .get(&table.map)
            .ok_or_else(|| format!("Constant {} not found for table {}", table.map, table_name))?
            .clone();
        let default_page_bytes = def
            .page_sizes
            .get(constant.page as usize)
            .copied()
            .unwrap_or(256) as usize;
        (constant, def.endianness, default_page_bytes)
    };

    let mut conn_guard = state.connection.lock().await;
    let mut cache_guard = state.tune_cache.lock().await;

    let flat_values = flat_z(&constant, cache_guard.as_ref(), endianness, z_values)?;

    // Convert display values to raw bytes
    let element_size = constant.data_type.size_bytes();
    let mut raw_data = vec![0u8; constant.size_bytes()];

    for (i, val) in flat_values.iter().enumerate() {
        let raw_val = constant.display_to_raw(*val);
        let offset = i * element_size;
        constant
            .data_type
            .write_to_bytes(&mut raw_data, offset, raw_val, endianness);
    }

    // Write to TuneCache if available
    if let Some(cache) = cache_guard.as_mut() {
        mirror_write_into_tune(
            state,
            cache,
            &constant,
            &raw_data,
            endianness,
            default_page_bytes,
            &flat_values,
        )
        .await;
    }

    // Write to ECU if connected (optional)
    if let Some(conn) = conn_guard.as_mut() {
        let params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            data: raw_data,
        };
        conn.write_memory(params)
            .map_err(|e| format!("Failed to write to ECU: {e}"))?;
    }

    Ok(())
}

/// Keep the values of a PC variable array in `tune`, as the file will hold
/// them.
pub(crate) fn keep_pc_array(
    constant: &Constant,
    values: &[f64],
    tune: Option<&mut TuneFile>,
) -> Result<(), String> {
    let expected = constant.shape.element_count();
    if values.len() != expected {
        return Err(format!(
            "Invalid data size for {}: expected {expected}, got {}",
            constant.name,
            values.len()
        ));
    }
    let tune = tune.ok_or("No tune is loaded")?;
    tune.keep_pc_variable(&constant.name, TuneValue::Array(values.to_vec()));
    Ok(())
}

/// Helper function to update a constant array (used for table axis bins)
pub async fn update_constant_array_internal(
    state: &crate::Backend,
    constant_name: &str,
    values: Vec<f64>,
) -> Result<(), String> {
    // Snapshot only what we need from the definition, then drop the lock
    // before doing any ECU I/O below — holding it across a blocking
    // conn.write_memory() call starves every other command that needs the
    // definition (e.g. load_tune, table/constant reads).
    let (constant, endianness, default_page_bytes) = {
        let def_guard = state.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let constant = def
            .constants
            .get(constant_name)
            .ok_or_else(|| format!("Constant {} not found", constant_name))?
            .clone();
        let default_page_bytes = def
            .page_sizes
            .get(constant.page as usize)
            .copied()
            .unwrap_or(256) as usize;
        (constant, def.endianness, default_page_bytes)
    };

    // No ECU page holds a PC variable: the tune does.
    if constant.is_pc_variable {
        let mut tune = state.current_tune.lock().await;
        keep_pc_array(&constant, &values, tune.as_mut())?;
        *state.tune_modified.lock().await = true;
        return Ok(());
    }

    let mut conn_guard = state.connection.lock().await;
    let mut cache_guard = state.tune_cache.lock().await;

    let allocated = dynamic_table::allocated_elements(&constant);
    let values = if constant.dynamic_size.is_some() {
        if values.is_empty() || values.len() > allocated {
            return Err(format!(
                "Invalid dynamic axis size for {}: got {}, allocated {}",
                constant_name,
                values.len(),
                allocated
            ));
        }
        let mut full = vec![0.0; allocated];
        if let Some(cache) = cache_guard.as_ref() {
            if let Some(page) = cache.get_page(constant.page) {
                let element_size = constant.data_type.size_bytes();
                let start = constant.offset as usize;
                for (i, slot) in full.iter_mut().enumerate() {
                    let off = start + i * element_size;
                    if let Some(raw) = constant.data_type.read_from_bytes(page, off, endianness) {
                        *slot = constant.raw_to_display(raw);
                    }
                }
            }
        }
        full[..values.len()].copy_from_slice(&values);
        // Extend unused bins with the last active value (stable for firmware clamps).
        if let Some(&last) = values.last() {
            for slot in full.iter_mut().skip(values.len()) {
                *slot = last;
            }
        }
        full
    } else if values.len() != allocated {
        return Err(format!(
            "Invalid data size for {}: expected {}, got {}",
            constant_name,
            allocated,
            values.len()
        ));
    } else {
        values
    };

    let element_size = constant.data_type.size_bytes();
    let mut raw_data = vec![0u8; constant.size_bytes()];

    for (i, val) in values.iter().enumerate() {
        let raw_val = constant.display_to_raw(*val);
        let offset = i * element_size;
        constant
            .data_type
            .write_to_bytes(&mut raw_data, offset, raw_val, endianness);
    }

    if let Some(cache) = cache_guard.as_mut() {
        mirror_write_into_tune(
            state,
            cache,
            &constant,
            &raw_data,
            endianness,
            default_page_bytes,
            &values,
        )
        .await;
    }

    if let Some(conn) = conn_guard.as_mut() {
        let params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            data: raw_data.clone(),
        };
        conn.write_memory(params)
            .map_err(|e| format!("Failed to write axis bins '{constant_name}' to ECU: {e}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod sync_constant_into_tune_tests {
    use super::*;
    use libretune_core::ini::{EcuDefinition, Shape};
    use libretune_core::tune::{TuneCache, TuneFile};

    fn def_and_constant() -> (EcuDefinition, Constant) {
        let mut def = EcuDefinition {
            page_sizes: vec![0, 0, 0, 64],
            n_pages: 4,
            signature: "test".to_string(),
            ..Default::default()
        };
        let c = Constant {
            name: "veTable".to_string(),
            page: 3,
            offset: 2,
            data_type: DataType::U08,
            scale: 1.0,
            translate: 0.0,
            shape: Shape::Array1D(4),
            ..Default::default()
        };
        def.constants.insert(c.name.clone(), c.clone());
        (def, c)
    }

    /// Encode `values` the way the write paths do.
    fn encode(c: &Constant, values: &[f64], endianness: Endianness) -> Vec<u8> {
        let size = c.data_type.size_bytes();
        let mut raw = vec![0u8; c.size_bytes()];
        for (i, v) in values.iter().enumerate() {
            c.data_type
                .write_to_bytes(&mut raw, i * size, c.display_to_raw(*v), endianness);
        }
        raw
    }

    /// What the ECU reads back: the page bytes alone, decoded.
    fn ecu_reads(c: &Constant, tune: &TuneFile, endianness: Endianness) -> Vec<f64> {
        let pages_only = TuneFile {
            pages: tune.pages.clone(),
            ..Default::default()
        };
        read_const_values(c, Some(&pages_only), endianness).unwrap()
    }

    /// #413: a 1.5% scale turned an 84.1 cell into 85.4. The ECU and the page
    /// bytes got 85, but the tune kept 85.4, so the saved file had a value the
    /// ECU never held.
    #[test]
    fn a_value_that_has_to_round_is_saved_as_the_ecu_holds_it() {
        let (def, c) = def_and_constant();
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(3, vec![0; 64]);
        let mut tune = TuneFile {
            signature: "test".to_string(),
            ..Default::default()
        };
        tune.pages.insert(3, vec![0; 64]);
        let entered = vec![85.4, 20.0, 30.6, 40.5];
        let raw = encode(&c, &entered, Endianness::Big);

        sync_constant_into_tune(
            &mut cache,
            &mut tune,
            &c,
            &raw,
            Endianness::Big,
            64,
            TuneValue::Array(entered.clone()),
        );

        let ecu = ecu_reads(&c, &tune, Endianness::Big);
        assert_eq!(ecu[0], 85.0);
        assert_ne!(ecu, entered, "the test needs values that round");

        let dir = std::env::temp_dir().join(format!("libretune-round-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("CurrentTune.msq");
        tune.save(&path).expect("save");
        let reloaded = TuneFile::load(&path).expect("reload");
        let _ = std::fs::remove_dir_all(&dir);

        match reloaded.constants.get("veTable") {
            Some(TuneValue::Array(saved)) => assert_eq!(saved, &ecu),
            other => panic!("veTable did not survive the save: {other:?}"),
        }
        assert_eq!(
            read_const_values(&c, Some(&reloaded), Endianness::Big).unwrap(),
            ecu,
            "reopening the project shows what the ECU holds"
        );
    }

    /// Decoded with the constant's byte order, scale and translate: raw 2995
    /// is `B3 0B` little-endian, and `(2995 + 5) * 0.1` is 300. Read
    /// big-endian, the same bytes would give 4584.
    #[test]
    fn the_stored_value_uses_the_byte_order_scale_and_translate() {
        let c = Constant {
            name: "boostTarget".to_string(),
            page: 3,
            offset: 0,
            data_type: DataType::U16,
            scale: 0.1,
            translate: 5.0,
            min: 0.0,
            max: 1000.0,
            shape: Shape::Array1D(2),
            ..Default::default()
        };
        let mut cache = TuneCache::default();
        let mut tune = TuneFile::default();
        let raw = encode(&c, &[300.04, 0.53], Endianness::Little);
        assert_eq!(&raw[..2], &[0xB3, 0x0B]);

        sync_constant_into_tune(
            &mut cache,
            &mut tune,
            &c,
            &raw,
            Endianness::Little,
            64,
            TuneValue::Array(vec![300.04, 0.53]),
        );

        match tune.constants.get("boostTarget") {
            Some(TuneValue::Array(stored)) => {
                assert!((stored[0] - 300.0).abs() < 1e-9, "{stored:?}");
                assert!((stored[1] - 0.5).abs() < 1e-9, "{stored:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn scalars_are_decoded_but_bits_strings_and_short_writes_keep_the_value_given() {
        let half = Constant {
            name: "reqFuel".to_string(),
            data_type: DataType::U08,
            scale: 0.5,
            shape: Shape::Scalar,
            ..Default::default()
        };
        let stored = |c: &Constant, raw: &[u8], value| stored_value(c, raw, Endianness::Big, value);
        assert!(matches!(
            stored(&half, &[7], TuneValue::Scalar(3.6)),
            TuneValue::Scalar(v) if v == 3.5
        ));
        assert!(
            matches!(stored(&half, &[], TuneValue::Scalar(3.6)), TuneValue::Scalar(v) if v == 3.6),
            "nothing to decode"
        );
        assert!(matches!(
            stored(&half, &[7], TuneValue::Bool(true)),
            TuneValue::Bool(true)
        ));

        // A bits field shares its byte with others; the byte is not its value.
        let bits = Constant {
            name: "nCylinders".to_string(),
            data_type: DataType::Bits,
            bit_position: Some(4),
            ..Default::default()
        };
        assert!(matches!(
            stored(&bits, &[0x40], TuneValue::Scalar(4.0)),
            TuneValue::Scalar(v) if v == 4.0
        ));
        let text = Constant {
            name: "tuneName".to_string(),
            data_type: DataType::String,
            ..Default::default()
        };
        assert!(matches!(
            stored(&text, b"abc", TuneValue::String("abc".into())),
            TuneValue::String(t) if t == "abc"
        ));

        // Fewer bytes than values: keep what was given rather than guess.
        let (_, c) = def_and_constant();
        assert!(matches!(
            stored(&c, &[1, 2], TuneValue::Array(vec![1.4, 2.0, 3.0, 4.0])),
            TuneValue::Array(a) if a == vec![1.4, 2.0, 3.0, 4.0]
        ));
    }

    /// The bug this closes: apply_base_map wrote the cache and tune.pages, then
    /// saved the msq - and save_msq serialises only `constants`, which nothing
    /// had written. The generated map was absent from the file it just wrote.
    #[test]
    fn a_synced_constant_survives_a_save_and_reload() {
        let (def, c) = def_and_constant();
        let mut cache = TuneCache::from_definition(&def);
        let mut tune = TuneFile {
            signature: "test".to_string(),
            ..Default::default()
        };

        sync_constant_into_tune(
            &mut cache,
            &mut tune,
            &c,
            &[10, 20, 30, 40],
            Endianness::Big,
            64,
            TuneValue::Array(vec![10.0, 20.0, 30.0, 40.0]),
        );

        let dir = std::env::temp_dir().join("libretune-sync-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("CurrentTune.msq");
        tune.save(&path).expect("save");

        let reloaded = TuneFile::load(&path).expect("reload");
        match reloaded.constants.get("veTable") {
            Some(TuneValue::Array(a)) => assert_eq!(a, &vec![10.0, 20.0, 30.0, 40.0]),
            other => panic!("veTable did not survive the save: {other:?}"),
        }
        assert_eq!(
            reloaded.constant_pages.get("veTable"),
            Some(&3),
            "the page must survive too, or save_msq groups it under page 0"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn all_three_representations_move_together() {
        let (def, c) = def_and_constant();
        let mut cache = TuneCache::from_definition(&def);
        let mut tune = TuneFile::default();
        cache.load_page(3, vec![0xFF; 64]);
        tune.pages.insert(3, vec![0xFF; 64]);

        sync_constant_into_tune(
            &mut cache,
            &mut tune,
            &c,
            &[1, 2, 3, 4],
            Endianness::Big,
            64,
            TuneValue::Array(vec![1.0, 2.0, 3.0, 4.0]),
        );

        assert_eq!(
            cache.read_bytes(3, 2, 4),
            Some(&[1u8, 2, 3, 4][..]),
            "cache"
        );
        assert_eq!(&tune.pages[&3][2..6], &[1u8, 2, 3, 4], "tune pages");
        assert!(tune.constants.contains_key("veTable"), "tune constants");
    }

    #[test]
    fn does_not_invent_a_zero_page() {
        let (def, c) = def_and_constant();
        let mut cache = TuneCache::from_definition(&def);
        let mut tune = TuneFile::default();
        sync_constant_into_tune(
            &mut cache,
            &mut tune,
            &c,
            &[1, 2, 3, 4],
            Endianness::Big,
            64,
            TuneValue::Array(vec![1.0, 2.0, 3.0, 4.0]),
        );
        assert!(cache.get_page(3).is_none());
        assert!(!tune.pages.contains_key(&3));
        assert!(tune.constants.contains_key("veTable"));
    }
}

impl Backend {}

#[cfg(test)]
mod read_const_values_tests {
    use super::*;
    use libretune_core::ini::{DataType, Endianness};
    use libretune_core::tune::TuneFile;

    /// One 4-element U08 constant at offset 2 of page 3.
    fn constant() -> Constant {
        Constant {
            name: "veTable".to_string(),
            page: 3,
            offset: 2,
            data_type: DataType::U08,
            scale: 1.0,
            translate: 0.0,
            shape: libretune_core::ini::Shape::Array1D(4),
            ..Default::default()
        }
    }

    fn tune_with_page(bytes: Vec<u8>) -> TuneFile {
        let mut t = TuneFile::default();
        t.pages.insert(3, bytes);
        t
    }

    #[test]
    fn a_complete_page_reads_the_real_values() {
        let t = tune_with_page(vec![0, 0, 10, 20, 30, 40]);
        let v = read_const_values(&constant(), Some(&t), Endianness::Big).unwrap();
        assert_eq!(v, vec![10.0, 20.0, 30.0, 40.0]);
    }

    /// The bug: a page too short for the constant used to return
    /// `vec![0.0; element_count]`, which the editor showed as a real table of
    /// zeros and sent back down update_table_data on the first edit.
    #[test]
    fn a_short_page_refuses_rather_than_returning_zeros() {
        let t = tune_with_page(vec![0, 0, 10, 20]); // 2 of the 4 elements
        let err = read_const_values(&constant(), Some(&t), Endianness::Big)
            .expect_err("a page that cannot hold the constant must not answer");
        assert!(err.contains("veTable") && err.contains("page 3"), "{err}");
    }

    #[test]
    fn a_missing_page_refuses() {
        let mut t = TuneFile::default();
        t.pages.insert(9, vec![0; 64]); // some other page
        let err = read_const_values(&constant(), Some(&t), Endianness::Big)
            .expect_err("a tune without the page must not answer");
        assert!(err.contains("page 3"), "{err}");
    }

    #[test]
    fn no_tune_loaded_refuses() {
        let err = read_const_values(&constant(), None, Endianness::Big)
            .expect_err("no tune means no values");
        assert!(err.contains("veTable"), "{err}");
    }

    /// Values that really are in the tune are still served from there - that
    /// path never fabricated anything and is deliberately unchanged.
    #[test]
    fn a_stored_constant_is_served_from_the_tune() {
        let mut t = tune_with_page(vec![0, 0, 10, 20, 30, 40]);
        t.constants.insert(
            "veTable".to_string(),
            TuneValue::Array(vec![1.0, 2.0, 3.0, 4.0]),
        );
        let v = read_const_values(&constant(), Some(&t), Endianness::Big).unwrap();
        assert_eq!(v, vec![1.0, 2.0, 3.0, 4.0], "the stored array wins");
    }
}

/// A session with a small 3D table loaded, shared with the other modules'
/// tests that read tables.
#[cfg(test)]
pub(crate) mod table_tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS};
    use libretune_core::protocol::commands::WriteMemoryParams;
    use libretune_core::simulator::EcuSimulator;
    use libretune_core::tune::TuneCache;

    /// One page: a 4-column RPM axis (x100), a 3-row MAP axis (x2) and a
    /// 3x4 VE table (x0.5), behind a `[TableEditor]` entry.
    pub(crate) const TABLE_INI: &str = r#"
[MegaTune]
signature = "table test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 32

page = 1
rpmBins = array, U08, 0, [4], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 4, [3], "kPa", 2, 0, 0, 510, 0
veTable = array, U08, 8, [3x4], "%", 0.5, 0, 0, 127.5, 1
reqFuel = scalar, U08, 20, "ms", 0.1, 0, 0, 25.5, 1

[TableEditor]
table = veTbl, veMap, "VE Table", 1
    xBins = rpmBins, rpm
    yBins = mapBins, map
    zBins = veTable
"#;

    /// RPM 1000-4000, MAP 50-150 kPa, VE 50.0, 50.5, ... 55.5 row by row.
    pub(crate) fn table_image() -> Vec<u8> {
        let mut page = vec![0u8; 32];
        page[0..4].copy_from_slice(&[10, 20, 30, 40]);
        page[4..7].copy_from_slice(&[25, 50, 75]);
        for (i, cell) in page[8..20].iter_mut().enumerate() {
            *cell = 100 + i as u8;
        }
        page[20] = 105;
        page
    }

    /// Connect `session` to a simulated ECU whose page 0 holds `ecu_image`,
    /// which may differ from the session's own copy. The caller must hold
    /// [`INI_SYMBOLS`]. Keep the simulator to drop the link mid-test.
    pub(crate) async fn connect_with_ecu_page(
        session: Backend,
        ecu_image: &[u8],
    ) -> (std::sync::Arc<Backend>, EcuSimulator) {
        let session = std::sync::Arc::new(session);
        let simulator = connect_simulator(&session).await;
        session
            .connection
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_memory(WriteMemoryParams {
                can_id: 0,
                page: 0,
                offset: 0,
                data: ecu_image.to_vec(),
            })
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await, ecu_image, "the ECU is seeded");
        (session, simulator)
    }

    /// A session with [`TABLE_INI`] loaded and `image` as both the cache's and
    /// the tune's page. The caller must hold [`INI_SYMBOLS`].
    pub(crate) async fn table_session(image: Vec<u8>) -> Backend {
        table_session_with(TABLE_INI, image).await
    }

    /// [`table_session`] with another INI.
    async fn table_session_with(ini: &str, image: Vec<u8>) -> Backend {
        let session = Backend::for_test();
        let def = parse(ini);
        let mut cache = TuneCache::from_definition(&def);
        let mut tune = TuneFile::new(def.signature.clone());
        tune.pages.insert(0, image.clone());
        cache.load_page(0, image);
        *session.definition.lock().await = Some(def);
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    /// A load axis whose units depend on the fuel algorithm is shown with
    /// the units it works out to, not the expression.
    #[tokio::test]
    async fn units_written_as_an_expression_are_worked_out() {
        let _symbols = INI_SYMBOLS.lock().await;
        let ini = TABLE_INI
            .replace(
                r#"mapBins = array, U08, 4, [3], "kPa","#,
                r#"mapBins = array, U08, 4, [3], { bitStringValue(loadUnits, loadAlgo) },"#,
            )
            .replace(
                "reqFuel = ",
                "loadUnits = bits, U08, 21, [0:0], \"kPa\", \"%\"\nloadAlgo = bits, U08, 22, [0:0], \"MAP\", \"TPS\"\nreqFuel = ",
            );
        assert!(ini.contains("bitStringValue"), "the fixture changed");
        let session = table_session_with(&ini, table_image()).await;

        let table = get_table_data_internal(&session, "veTbl").await.unwrap();

        assert_eq!(table.y_format.units, "kPa");
        assert_eq!(table.x_format.units, "rpm");
    }

    #[tokio::test]
    async fn a_table_reads_its_axes_and_cells_in_display_units() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let table = get_table_data_internal(&session, "veTbl").await.unwrap();

        assert_eq!(table.name, "veTbl");
        assert_eq!(table.title, "VE Table");
        assert_eq!(table.x_bins, vec![1000.0, 2000.0, 3000.0, 4000.0]);
        assert_eq!(table.y_bins, vec![50.0, 100.0, 150.0]);
        assert_eq!(
            table.z_values,
            vec![
                vec![50.0, 50.5, 51.0, 51.5],
                vec![52.0, 52.5, 53.0, 53.5],
                vec![54.0, 54.5, 55.0, 55.5],
            ]
        );
        assert_eq!(table.x_output_channel.as_deref(), Some("rpm"));
        assert_eq!(table.y_output_channel.as_deref(), Some("map"));
        assert!(table.size_info.is_none());
        // The map name finds the same table.
        let by_map = get_table_data_internal(&session, "veMap").await.unwrap();
        assert_eq!(by_map.z_values, table.z_values);
    }

    #[tokio::test]
    async fn a_table_is_an_error_not_zeros_when_it_cannot_be_read() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let err = get_table_data_internal(&session, "nope")
            .await
            .err()
            .unwrap();
        assert!(err.contains("not found"), "{err}");

        // A tune without the table's page.
        *session.current_tune.lock().await = Some(TuneFile::new("table test 1"));
        let err = get_table_data_internal(&session, "veTbl")
            .await
            .err()
            .unwrap();
        assert!(err.contains("page"), "{err}");

        // No tune at all.
        *session.current_tune.lock().await = None;
        assert!(get_table_data_internal(&session, "veTbl").await.is_err());

        // No definition.
        *session.definition.lock().await = None;
        let err = get_table_data_internal(&session, "veTbl")
            .await
            .err()
            .unwrap();
        assert!(err.contains("Definition not loaded"), "{err}");
    }

    #[tokio::test]
    async fn a_table_edit_reaches_the_cache_the_tune_and_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        let z = vec![
            vec![10.0, 20.0, 30.0, 40.0],
            vec![50.0, 60.0, 70.0, 80.0],
            vec![90.0, 100.0, 110.0, 120.0],
        ];

        update_table_z_values_internal(&session, "veTbl", z.clone())
            .await
            .unwrap();

        let expected_raw: Vec<u8> = (1..=12).map(|i| (i * 20) as u8).collect();
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 8, 12).unwrap(),
            &expected_raw[..]
        );
        drop(cache);
        {
            let tune = session.current_tune.lock().await;
            let tune = tune.as_ref().unwrap();
            assert_eq!(&tune.pages[&0][8..20], &expected_raw[..]);
            assert!(matches!(
                tune.constants.get("veTable"),
                Some(TuneValue::Array(v)) if v == &z.concat()
            ));
        }
        assert!(*session.tune_modified.lock().await);
        // And it reads back as written.
        let table = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(table.z_values, z);
    }

    #[tokio::test]
    async fn a_table_edit_of_the_wrong_size_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let err = update_table_z_values_internal(&session, "veTbl", vec![vec![1.0; 4]; 2])
            .await
            .err()
            .unwrap();

        assert!(err.contains("expected 12, got 8"), "{err}");
        assert!(!*session.tune_modified.lock().await);
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().get_page(0).unwrap(),
            &table_image()[..]
        );
    }

    #[tokio::test]
    async fn an_axis_edit_reaches_the_cache_the_tune_and_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        update_constant_array_internal(&session, "rpmBins", vec![500.0, 1500.0, 2500.0, 3500.0])
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 0, 4).unwrap(),
            &[5, 15, 25, 35]
        );
        drop(cache);
        let tune = session.current_tune.lock().await;
        assert_eq!(&tune.as_ref().unwrap().pages[&0][0..4], &[5, 15, 25, 35]);
        drop(tune);
        assert!(*session.tune_modified.lock().await);
        let table = get_table_data_internal(&session, "veTbl").await.unwrap();
        assert_eq!(table.x_bins, vec![500.0, 1500.0, 2500.0, 3500.0]);
    }

    #[tokio::test]
    async fn an_axis_edit_of_the_wrong_length_or_name_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let err = update_constant_array_internal(&session, "rpmBins", vec![1.0; 3])
            .await
            .err()
            .unwrap();
        assert!(err.contains("expected 4, got 3"), "{err}");
        let err = update_constant_array_internal(&session, "noSuchBins", vec![1.0])
            .await
            .err()
            .unwrap();
        assert!(err.contains("not found"), "{err}");
        assert!(!*session.tune_modified.lock().await);
    }

    /// With no tune open the cache is still the live view, so a write keeps
    /// it current.
    #[tokio::test]
    async fn an_edit_with_no_tune_open_still_updates_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;
        *session.current_tune.lock().await = None;

        update_constant_array_internal(&session, "mapBins", vec![20.0, 40.0, 60.0])
            .await
            .unwrap();

        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 4, 3).unwrap(),
            &[10, 20, 30]
        );
        drop(cache);
        assert!(*session.tune_modified.lock().await);
    }

    /// The cache's copy of page 0.
    async fn cache_page(session: &Backend) -> Vec<u8> {
        let cache = session.tune_cache.lock().await;
        cache.as_ref().unwrap().get_page(0).unwrap().to_vec()
    }

    #[tokio::test]
    async fn a_connected_table_edit_reaches_the_ecu_byte_for_byte() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;
        let z = vec![
            vec![60.0, 60.5, 61.0, 61.5],
            vec![62.0, 62.5, 63.0, 63.5],
            vec![64.0, 64.5, 65.0, 65.5],
        ];

        update_table_z_values_internal(&session, "veTbl", z)
            .await
            .unwrap();

        let mut expected = table_image();
        for (i, cell) in expected[8..20].iter_mut().enumerate() {
            *cell = 120 + i as u8; // VE scale 0.5: 60.0 is raw 120
        }
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(cache_page(&session).await, expected, "cache and ECU agree");
        let tune = session.current_tune.lock().await;
        assert_eq!(tune.as_ref().unwrap().pages[&0], expected);
    }

    #[tokio::test]
    async fn a_connected_table_edit_that_cannot_reach_the_ecu_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;
        ecu.set_link_dropped(true);

        let err = update_table_z_values_internal(&session, "veTbl", vec![vec![60.0; 4]; 3])
            .await
            .unwrap_err();

        assert!(err.starts_with("Failed to write to ECU"), "{err}");
        // The cache and the tune already took the edit; the error is what
        // tells the user the ECU did not.
        assert_eq!(cache_page(&session).await[8..20], [120; 12]);
        assert!(*session.tune_modified.lock().await);
        ecu.set_link_dropped(false);
        assert_eq!(
            ecu_page(&session, 0).await,
            table_image(),
            "the ECU is untouched"
        );
    }

    #[tokio::test]
    async fn connected_axis_bins_reach_the_ecu_and_a_failed_write_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) =
            connect_with_ecu_page(table_session(table_image()).await, &table_image()).await;

        update_constant_array_internal(&session, "rpmBins", vec![800.0, 2500.0, 4000.0, 6500.0])
            .await
            .unwrap();

        let mut expected = table_image();
        expected[0..4].copy_from_slice(&[8, 25, 40, 65]);
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(cache_page(&session).await, expected);

        ecu.set_link_dropped(true);
        let err = update_constant_array_internal(&session, "mapBins", vec![20.0, 40.0, 60.0])
            .await
            .unwrap_err();
        assert!(
            err.starts_with("Failed to write axis bins 'mapBins' to ECU"),
            "{err}"
        );
        ecu.set_link_dropped(false);
        assert_eq!(
            ecu_page(&session, 0).await,
            expected,
            "the ECU kept the old bins"
        );
    }
}
