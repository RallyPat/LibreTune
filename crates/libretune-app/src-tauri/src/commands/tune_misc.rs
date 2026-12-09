//! Miscellaneous tune commands: string constant updates, tune source switching.
//!
//! The work is in `libretune_session::tune_misc`.

use crate::state::AppState;

/// Update a string-type constant
#[tauri::command]
pub async fn update_constant_string(
    state: tauri::State<'_, AppState>,
    name: String,
    value: String,
) -> Result<(), String> {
    Ok(state.update_constant_string(name, value).await?)
}

/// Use LibreTune / project settings: merge MSQ constants onto the ECU base, save, write, burn.
///
/// Never bulk-writes zero-padded "project pages" from Load Tune — that corrupts the ECU.
#[tauri::command]
pub async fn use_project_tune(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.use_project_tune().await?)
}

/// Use ECU settings: overwrite CurrentTune.msq on disk with the ECU tune.
///
/// Must use the mismatch snapshot's ECU pages. Saving via `save_tune_to_project`
/// alone is wrong after a mismatch: cache/`current_tune` hold *project* pages,
/// and stale MSQ constants are left in place. On the next connect those stale
/// constants get re-applied whenever `<pageData>` is not exact-length-complete,
/// so the mismatch dialog returns forever.
#[tauri::command]
pub async fn use_ecu_tune(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.use_ecu_tune().await?)
}
