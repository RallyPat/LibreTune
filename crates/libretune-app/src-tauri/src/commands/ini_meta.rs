//! INI metadata commands (tables, curves, frontpage, gauges).
//!
//! The work is in `libretune_session::ini_meta`.

use crate::state::AppState;
use libretune_session::ini_meta::CurveInfo;
use libretune_session::ini_meta::FrontPageInfo;
use libretune_session::ini_meta::GaugeInfo;
use libretune_session::ini_meta::TableInfo;

/// Lists all available tables from the loaded INI definition.
///
/// Returns basic info (name and title) for all tables defined in the INI.
/// Used to populate menus and table selection UI.
///
/// Returns: Sorted vector of TableInfo with name and title
#[tauri::command]
pub async fn get_tables(state: tauri::State<'_, AppState>) -> Result<Vec<TableInfo>, String> {
    Ok(state.get_tables().await?)
}

/// Names of the tables a fuel tune may legitimately be applied to.
///
/// [`get_tables`] returns every table in the INI, which is right for a table
/// browser and wrong for a tuning picker: it put the ignition table two clicks
/// from being scaled by measured/target AFR. Pickers use this instead, and the
/// backend refuses the rest regardless of what the UI sends.
#[tauri::command]
pub async fn list_tunable_tables(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.list_tunable_tables().await?)
}

/// Names of the per-cylinder fuel trims among the tunable tables.
///
/// A trim is tuned differently from a VE table (added to, from its own
/// cylinder's sensor) and only as the primary, so the picker needs to know
/// which entries are trims: to label them, and to keep them out of the
/// secondary slot, which `start_autotune` refuses anyway. Uses the same
/// admissibility test as [`list_tunable_tables`], so the two never disagree.
#[tauri::command]
pub async fn list_trim_tables(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.list_trim_tables().await?)
}

/// Lists all available curves from the loaded INI definition.
///
/// Returns basic info (name and title) for all curves defined in the INI.
/// Used to populate sidebar curve list and search UI.
///
/// Returns: Sorted vector of CurveInfo with name and title
#[tauri::command]
pub async fn get_curves(state: tauri::State<'_, AppState>) -> Result<Vec<CurveInfo>, String> {
    Ok(state.get_curves().await?)
}

/// Get the FrontPage definition from the INI file.
///
/// FrontPage defines the default dashboard layout including which gauges
/// and status indicators to show when the app first loads.
///
/// Returns: Optional FrontPageInfo with gauge references and indicators
#[tauri::command]
pub async fn get_frontpage(
    state: tauri::State<'_, AppState>,
) -> Result<Option<FrontPageInfo>, String> {
    Ok(state.get_frontpage().await?)
}

#[tauri::command]
pub async fn get_gauge_configs(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<GaugeInfo>, String> {
    Ok(state.get_gauge_configs().await?)
}

/// Get a single gauge configuration by name
#[tauri::command]
pub async fn get_gauge_config(
    state: tauri::State<'_, AppState>,
    gauge_name: String,
) -> Result<GaugeInfo, String> {
    Ok(state.get_gauge_config(gauge_name).await?)
}
