//! Asking which temperature units an INI should use, once, and remembering it.
//!
//! The work is in `libretune_session::temperature_units`.

use crate::state::AppState;
use libretune_session::temperature_units::{ReloadHint, UnitsStatus};

/// Report whether this project has decided its temperature units.
#[tauri::command]
pub async fn get_temperature_units_status(
    state: tauri::State<'_, AppState>,
) -> Result<UnitsStatus, String> {
    Ok(state.get_temperature_units_status().await?)
}

/// Record the choice in the project, where it will outlive this session.
///
/// Written to `projectCfg/project.properties` as `ecuSettings`, the same key
/// and format other popular tuning software uses, so the tools agree rather than
/// each keeping a private opinion. An existing `ecuSettings` has only its `CELSIUS` token
/// adjusted — the other tokens belong to whoever wrote them.
///
/// Symbols are resolved while the INI is parsed, so this cannot change the
/// definition already in memory. `reload_required` says so plainly rather than
/// letting the caller assume it took effect.
#[tauri::command]
pub async fn set_temperature_units(
    state: tauri::State<'_, AppState>,
    celsius: bool,
) -> Result<ReloadHint, String> {
    Ok(state.set_temperature_units(celsius).await?)
}
