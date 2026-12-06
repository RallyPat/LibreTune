//! INI-dialog view of a tune mismatch (TunerStudio Difference Report).
//!
//! The work is in `libretune_session::tune_mismatch_view`.

use crate::state::AppState;
use libretune_session::tune_mismatch_view::{TuneMismatchDialogIndexEntry, TuneMismatchDialogView};

#[tauri::command]
pub async fn get_tune_mismatch_dialog_index(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<TuneMismatchDialogIndexEntry>, String> {
    Ok(state.get_tune_mismatch_dialog_index().await?)
}

#[tauri::command]
pub async fn get_tune_mismatch_dialog_view(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<TuneMismatchDialogView, String> {
    Ok(state.get_tune_mismatch_dialog_view(name).await?)
}
