//! Table z-values update command.
//!
//! The work is in `libretune_backend::table_update`.

use crate::state::AppState;

#[tauri::command]
pub async fn update_table_data(
    state: tauri::State<'_, AppState>,
    table_name: String,
    z_values: Vec<Vec<f64>>,
) -> Result<(), String> {
    Ok(state.update_table_data(table_name, z_values).await?)
}
