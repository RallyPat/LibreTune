//! Git version control commands; the work is in `libretune_session::git`.

use libretune_core::project::CommitDiff;
use libretune_session::git::{BranchInfoResponse, CommitInfoResponse};

use crate::state::AppState;

#[tauri::command]
pub async fn git_init_project(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.git_init_project().await?)
}

#[tauri::command]
pub async fn git_has_repo(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.git_has_repo().await?)
}

#[tauri::command]
pub async fn git_commit(
    state: tauri::State<'_, AppState>,
    message: Option<String>,
    annotation: Option<String>,
) -> Result<String, String> {
    Ok(state.git_commit(message, annotation).await?)
}

#[tauri::command]
pub async fn git_history(
    state: tauri::State<'_, AppState>,
    max_count: Option<usize>,
) -> Result<Vec<CommitInfoResponse>, String> {
    Ok(state.git_history(max_count).await?)
}

#[tauri::command]
pub async fn git_diff(
    state: tauri::State<'_, AppState>,
    from_sha: String,
    to_sha: String,
) -> Result<CommitDiff, String> {
    Ok(state.git_diff(&from_sha, &to_sha).await?)
}

/// Check out a commit and reload the tune it restored. The restored tune is
/// not what the ECU runs until it is written or burned, so it is marked
/// modified.
#[tauri::command]
pub async fn git_checkout(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    sha: String,
) -> Result<(), String> {
    let tune_path = state.git_checkout(&sha).await?;
    reload_restored_tune(app, state, tune_path).await
}

#[tauri::command]
pub async fn git_list_branches(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BranchInfoResponse>, String> {
    Ok(state.git_list_branches().await?)
}

#[tauri::command]
pub async fn git_create_branch(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    Ok(state.git_create_branch(&name).await?)
}

/// Switch branch and reload the tune it restored, as [`git_checkout`] does.
#[tauri::command]
pub async fn git_switch_branch(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    let tune_path = state.git_switch_branch(&name).await?;
    reload_restored_tune(app, state, tune_path).await
}

#[tauri::command]
pub async fn git_current_branch(
    state: tauri::State<'_, AppState>,
) -> Result<Option<String>, String> {
    Ok(state.git_current_branch().await?)
}

#[tauri::command]
pub async fn git_has_changes(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.git_has_changes().await?)
}

/// Reload the tune a checkout or branch switch wrote. Without it the cache,
/// `current_tune` and the UI kept serving the previous tune, and the next
/// save wrote it back over the restored file (ledger R9). Moves into the
/// session together with `load_tune`.
async fn reload_restored_tune(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    tune_path: std::path::PathBuf,
) -> Result<(), String> {
    crate::commands::load_tune::load_tune(
        state.clone(),
        app,
        tune_path.to_string_lossy().to_string(),
    )
    .await?;
    *state.tune_modified.lock().await = true;
    Ok(())
}
