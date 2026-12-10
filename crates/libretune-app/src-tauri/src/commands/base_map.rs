//! Base map generator command (engine-spec → starter VE/ignition/AFR maps).
//!
//! The work is in `libretune_backend::base_map`.

use crate::state::AppState;

/// Generate a base map from engine specifications
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn generate_base_map(
    state: tauri::State<'_, AppState>,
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
) -> Result<serde_json::Value, String> {
    Ok(state
        .generate_base_map(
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
        )
        .await?)
}
