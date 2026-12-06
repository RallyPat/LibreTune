//! get_table_data command (extracted from lib.rs).
//!
//! The work is in `libretune_session::get_table_data`.

use crate::state::AppState;
use libretune_session::table_internals::TableData;

#[tauri::command]
pub async fn get_table_data(
    state: tauri::State<'_, AppState>,
    table_name: String,
) -> Result<TableData, String> {
    Ok(state.get_table_data(table_name).await?)
}
