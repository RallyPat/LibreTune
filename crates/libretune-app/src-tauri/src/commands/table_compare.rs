//! Table comparison Tauri command.
//!
//! The work is in `libretune_session::table_compare`.

use crate::state::AppState;
use libretune_session::table_compare::TableComparisonResult;

/// Compares two tables cell-by-cell to show differences.
#[tauri::command]
pub async fn compare_tables(
    state: tauri::State<'_, AppState>,
    table_a: String,
    table_b: String,
) -> Result<TableComparisonResult, String> {
    Ok(state.compare_tables(table_a, table_b).await?)
}
