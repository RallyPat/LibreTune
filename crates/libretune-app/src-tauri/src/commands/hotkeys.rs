//! Hotkey bindings and onboarding state; the work is in
//! `libretune_backend::hotkeys`.

use std::collections::HashMap;

use crate::state::AppState;

#[tauri::command]
pub async fn get_hotkey_bindings(
    state: tauri::State<'_, AppState>,
) -> Result<HashMap<String, String>, String> {
    Ok(state.hotkey_bindings())
}

#[tauri::command]
pub async fn save_hotkey_bindings(
    state: tauri::State<'_, AppState>,
    bindings: HashMap<String, String>,
) -> Result<(), String> {
    state.save_hotkey_bindings(bindings);
    Ok(())
}

#[tauri::command]
pub async fn mark_onboarding_completed(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.mark_onboarding_completed();
    Ok(())
}

#[tauri::command]
pub async fn is_onboarding_completed(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.is_onboarding_completed())
}
