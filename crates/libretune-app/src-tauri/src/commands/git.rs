//! Git version control commands; the work is in `libretune_backend::git`.

use libretune_backend::git::{BranchInfoResponse, CommitInfoResponse};
use libretune_core::project::CommitDiff;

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
pub async fn git_checkout(state: tauri::State<'_, AppState>, sha: String) -> Result<(), String> {
    Ok(state.git_checkout_and_reload(&sha).await?)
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
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    Ok(state.git_switch_branch_and_reload(&name).await?)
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
