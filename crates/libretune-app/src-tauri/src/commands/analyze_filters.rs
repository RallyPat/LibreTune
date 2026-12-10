//! The filters an INI declares for VE Analyze, and how the session compares.
//!
//! The work is in `libretune_session::analyze_filters`.

use crate::state::AppState;
use libretune_session::analyze_filters::DeclaredFilter;

/// List the INI's declared VE Analyze filters against the session's settings.
#[tauri::command]
pub async fn get_declared_analyze_filters(
    state: tauri::State<'_, AppState>,
    filters: Option<libretune_core::autotune::AutoTuneFilters>,
) -> Result<Vec<DeclaredFilter>, String> {
    Ok(state.get_declared_analyze_filters(filters).await?)
}
