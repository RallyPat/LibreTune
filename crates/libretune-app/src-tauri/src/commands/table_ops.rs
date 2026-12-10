//! Table editing operations (rebin, interpolate, scale, smooth, set-equal, fill, offset).
//!
//! The work is in `libretune_backend::table_ops`.

use crate::state::AppState;
use libretune_backend::table_internals::TableData;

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
#[tauri::command]
pub async fn rebin_table(
    state: tauri::State<'_, AppState>,
    table_name: String,
    new_x_bins: Vec<f64>,
    new_y_bins: Vec<f64>,
    interpolate_z: bool,
) -> Result<TableData, String> {
    Ok(state
        .rebin_table(table_name, new_x_bins, new_y_bins, interpolate_z)
        .await?)
}

/// Resize a TunerStudio dynamically sized table (and all tables sharing its
/// row/col count scalars). Works offline (tune RAM/file only); burns when connected.
/// Blocked when a connected ECU signature fully mismatches the loaded INI.
#[tauri::command]
pub async fn resize_table_size(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    table_name: String,
    new_cols: usize,
    new_rows: usize,
) -> Result<TableData, String> {
    let resized = state
        .resize_table_size(table_name, new_cols, new_rows)
        .await?;
    // Burning is ECU communication, which moves with the connection.
    if state.connection.lock().await.is_some() {
        crate::commands::tune_io::burn_to_ecu(app, state.clone(), None)
            .await
            .map_err(|e| format!("Resized in RAM but burn failed: {}", e))?;
    }
    Ok(resized)
}

#[tauri::command]
pub async fn interpolate_linear(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
    axis: String,
) -> Result<TableData, String> {
    Ok(state
        .interpolate_linear(table_name, selected_cells, axis)
        .await?)
}

#[tauri::command]
pub async fn add_offset(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
    offset: f64,
) -> Result<TableData, String> {
    Ok(state.add_offset(table_name, selected_cells, offset).await?)
}

#[tauri::command]
pub async fn fill_region(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
    direction: String,
) -> Result<TableData, String> {
    Ok(state
        .fill_region(table_name, selected_cells, direction)
        .await?)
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
#[tauri::command]
pub async fn smooth_table(
    state: tauri::State<'_, AppState>,
    table_name: String,
    factor: f64,
    selected_cells: Vec<(usize, usize)>,
) -> Result<TableData, String> {
    Ok(state
        .smooth_table(table_name, factor, selected_cells)
        .await?)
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
#[tauri::command]
pub async fn interpolate_cells(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
) -> Result<TableData, String> {
    Ok(state.interpolate_cells(table_name, selected_cells).await?)
}

/// Scales selected cells by a multiplication factor.
///
/// # Arguments
/// * `table_name` - Table name from INI definition
/// * `selected_cells` - Vector of (row, col) coordinates to scale
/// * `scale_factor` - Multiplication factor (e.g., 1.1 for +10%)
///
/// Returns: Updated TableData with scaled values
#[tauri::command]
pub async fn scale_cells(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
    scale_factor: f64,
) -> Result<TableData, String> {
    Ok(state
        .scale_cells(table_name, selected_cells, scale_factor)
        .await?)
}

/// Sets all selected cells to the same value.
///
/// # Arguments
/// * `table_name` - Table name from INI definition
/// * `selected_cells` - Vector of (row, col) coordinates to set
/// * `value` - Value to assign to all selected cells
///
/// Returns: Updated TableData with modified values
#[tauri::command]
pub async fn set_cells_equal(
    state: tauri::State<'_, AppState>,
    table_name: String,
    selected_cells: Vec<(usize, usize)>,
    value: f64,
) -> Result<TableData, String> {
    Ok(state
        .set_cells_equal(table_name, selected_cells, value)
        .await?)
}
