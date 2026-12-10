//! Sign in with ChatGPT for open-source desktop clients.
//!
//! The work is in `libretune_session::chatgpt`.

use crate::state::AppState;
use libretune_session::chatgpt::{ChatGptStatus, PlanModel};

#[tauri::command]
pub async fn chatgpt_status(state: tauri::State<'_, AppState>) -> Result<ChatGptStatus, String> {
    Ok(state.chatgpt_status().await?)
}

#[tauri::command]
pub async fn chatgpt_select_account(
    state: tauri::State<'_, AppState>,
    account_id: String,
) -> Result<ChatGptStatus, String> {
    Ok(state.chatgpt_select_account(account_id).await?)
}

#[tauri::command]
pub async fn chatgpt_sign_in(
    state: tauri::State<'_, AppState>,
    account_id: Option<String>,
) -> Result<ChatGptStatus, String> {
    Ok(state.chatgpt_sign_in(account_id).await?)
}

#[tauri::command]
pub async fn chatgpt_sign_out(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.chatgpt_sign_out().await?)
}

#[tauri::command]
pub async fn chatgpt_models(state: tauri::State<'_, AppState>) -> Result<Vec<PlanModel>, String> {
    Ok(state.chatgpt_models().await?)
}
