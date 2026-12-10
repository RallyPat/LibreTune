//! sync_ecu_data command.
//!
//! The work is in `libretune_backend::sync_ecu_data`.

use crate::state::AppState;
use crate::SyncResult;

#[tauri::command]
pub async fn sync_ecu_data(state: tauri::State<'_, AppState>) -> Result<SyncResult, String> {
    Ok(state.sync_ecu_data().await?)
}
