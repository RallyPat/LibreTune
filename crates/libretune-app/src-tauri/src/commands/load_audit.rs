//! The project-load audit: what the INI parser and the tune load found worth
//! reviewing (registered TS's "There were N errors and M warnings during
//! Project load. Would you like to review them now?").

use crate::state::AppState;
use libretune_core::load_audit::{counts, tune_issues, LoadIssue};
use serde::Serialize;
use tauri::Emitter;

#[derive(Debug, Clone, Serialize)]
pub struct LoadAuditSummary {
    pub errors: usize,
    pub warnings: usize,
}

/// Collect the audit for the definition and tune now loaded, keep it for
/// [`get_load_audit`], and tell the UI how many issues there are.
pub(crate) async fn publish_load_audit(app: &tauri::AppHandle, state: &AppState) {
    let issues = {
        let def_guard = state.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return;
        };
        let mut issues = def.load_issues.clone();
        if let Some(tune) = state.current_tune.lock().await.as_ref() {
            issues.extend(tune_issues(def, tune));
        }
        issues
    };
    let (errors, warnings) = counts(&issues);
    *state.load_audit.lock().await = issues;
    let _ = app.emit("project:load_audit", LoadAuditSummary { errors, warnings });
}

/// The issues found when the current project was loaded.
#[tauri::command]
pub async fn get_load_audit(state: tauri::State<'_, AppState>) -> Result<Vec<LoadIssue>, String> {
    Ok(state.load_audit.lock().await.clone())
}
