//! Per-table generator command.
//!
//! The work is in `libretune_backend::generate_table`.

use crate::state::AppState;

/// Generate a fresh Z grid for a single table from engine specs.
///
/// Returns `{ "table_type": "ve"|"ignition"|"afr", "z_values": [[f64; cols]; rows] }`.
/// `rows == load_bins.len()`, `cols == rpm_bins.len()` (matching the core
/// generators and the table editor's row/column orientation).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn generate_table_values(
    state: tauri::State<'_, AppState>,
    table_name: String,
    rpm_bins: Vec<f64>,
    load_bins: Vec<f64>,
    cylinder_count: u8,
    displacement_cc: f64,
    injector_size_cc: f64,
    fuel_type: String,
    aspiration: String,
    stroke_type: String,
    injection_mode: String,
    ignition_mode: String,
    idle_rpm: u16,
    redline_rpm: u16,
    boost_target_kpa: Option<f64>,
    target_wot_afr: Option<f64>,
    octane: Option<f64>,
    compression_ratio: Option<f64>,
    combustion_chamber: Option<String>,
    rebuild_axes: Option<bool>,
) -> Result<serde_json::Value, String> {
    Ok(state
        .generate_table_values(
            table_name,
            rpm_bins,
            load_bins,
            cylinder_count,
            displacement_cc,
            injector_size_cc,
            fuel_type,
            aspiration,
            stroke_type,
            injection_mode,
            ignition_mode,
            idle_rpm,
            redline_rpm,
            boost_target_kpa,
            target_wot_afr,
            octane,
            compression_ratio,
            combustion_chamber,
            rebuild_axes,
        )
        .await?)
}
