//! Tauri commands for the AI assistant agent loop.
//!
//! The work is in `libretune_backend::agent`.

use crate::state::AppState;
use libretune_backend::agent::{
    AgentStatus, AgentTurnRequest, ApplyProposalsRequest, ApplyProposalsResponse, ChatHistory,
    ChatSummary,
};
use libretune_core::agent::orchestrator::Proposal;

/// List all saved chats for the current project.
#[tauri::command]
pub async fn agent_list_chats(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ChatSummary>, String> {
    Ok(state.agent_list_chats().await?)
}

/// Load a full chat by id.
#[tauri::command]
pub async fn agent_load_chat(
    state: tauri::State<'_, AppState>,
    chat_id: String,
) -> Result<ChatHistory, String> {
    Ok(state.agent_load_chat(chat_id).await?)
}

/// Save (create or update) a chat. Returns the saved chat with timestamps set.
#[tauri::command]
pub async fn agent_save_chat(
    state: tauri::State<'_, AppState>,
    chat: ChatHistory,
) -> Result<ChatHistory, String> {
    Ok(state.agent_save_chat(chat).await?)
}

/// Delete a chat by id.
#[tauri::command]
pub async fn agent_delete_chat(
    state: tauri::State<'_, AppState>,
    chat_id: String,
) -> Result<(), String> {
    Ok(state.agent_delete_chat(chat_id).await?)
}

/// Check whether the assistant is configured and enabled. Cheap pre-flight.
#[tauri::command]
pub async fn agent_status(state: tauri::State<'_, AppState>) -> Result<AgentStatus, String> {
    Ok(state.agent_status().await?)
}

/// Run one assistant turn. Returns a [`Proposal`] for the review queue.
///
/// Does not apply anything. The frontend renders `proposal.proposed` as a
/// reviewable list; the user explicitly approves items before
/// `agent_apply_proposals` stages them to the working tune.
#[tauri::command]
pub async fn agent_send_message(
    state: tauri::State<'_, AppState>,
    request: AgentTurnRequest,
) -> Result<Proposal, String> {
    Ok(state.agent_send_message(request).await?)
}

/// Cancel an in-flight assistant turn (the "Stop" button).
/// Aborts the spawned task; the awaiting `agent_send_message` resolves to the
/// sentinel error `"__cancelled__"`.
#[tauri::command]
pub async fn agent_stop(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.agent_stop().await?)
}

/// Apply a list of approved actions to the working tune.
///
/// Two phases:
///
/// 1. Every action is re-validated against the loaded definition (per-action
///    `ActionSet`); invalid ones are skipped with an error in the result.
/// 2. Validated actions are *applied*: table edits and bulk operations are
///    coalesced per table into a single read-modify-write through the same
///    internal path the table editors use, and constants go through
///    `update_constant_internal` (which also runs the pin-conflict guard for
///    bits constants).
///
/// **Nothing is burned to the ECU** — writes go to the working tune (and
/// ECU RAM when connected, exactly like a manual table edit), and the tune
/// is flagged modified so the user is prompted to burn afterward.
#[tauri::command]
pub async fn agent_apply_proposals(
    state: tauri::State<'_, AppState>,
    request: ApplyProposalsRequest,
) -> Result<ApplyProposalsResponse, String> {
    Ok(state.agent_apply_proposals(request).await?)
}
