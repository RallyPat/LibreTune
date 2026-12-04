//! Restore point management commands.
//!
//! The work is in `libretune_session::restore_points`.

use crate::state::AppState;
use libretune_session::restore_points::RestorePointResponse;

/// Create a restore point from the current tune
#[tauri::command]
pub async fn create_restore_point(
    state: tauri::State<'_, AppState>,
) -> Result<RestorePointResponse, String> {
    Ok(state.create_restore_point().await?)
}

/// List restore points for the current project
#[tauri::command]
pub async fn list_restore_points(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<RestorePointResponse>, String> {
    Ok(state.list_restore_points().await?)
}

/// Load a restore point as the current tune
///
/// Delegates to `load_tune`, the canonical tune-apply pipeline. This command
/// previously carried a stripped-down copy of that pipeline which (a) had no
/// `Bits` branch and discarded every enum/bits constant via `_ => {}` — after
/// a bad burn, "restore" reported success while every enum setting sat at INI
/// defaults — and (b) never updated `state.current_tune`, so every read path
/// kept serving the pre-restore tune and the next save wrote the old tune
/// back. Observed live against a bench ECU (ledger R8). Routing through
/// `load_tune` gives restore the same semantics as loading any tune: full
/// constant application including bits, state + cache + CurrentTune.msq all
/// updated, `tune:loaded` emitted.
#[tauri::command]
pub async fn load_restore_point(
    state: tauri::State<'_, AppState>,
    filename: String,
) -> Result<(), String> {
    Ok(state.load_restore_point(filename).await?)
}

/// Delete a restore point by filename.
#[tauri::command]
pub async fn delete_restore_point(
    state: tauri::State<'_, AppState>,
    filename: String,
) -> Result<(), String> {
    Ok(state.delete_restore_point(filename).await?)
}
