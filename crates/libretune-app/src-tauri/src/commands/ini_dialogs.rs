//! INI dialog/indicator/port-editor/help/expression query commands.
//!
//! The work is in `libretune_session::ini_dialogs`.

use crate::state::AppState;
use libretune_core::ini::{DialogDefinition, HelpTopic};
use libretune_session::port_editor::PortEditorAssignment;
use std::collections::HashMap;

/// Evaluates an INI expression (visibility condition) with given context values.
///
/// Used to determine if menu items, dialogs, or fields should be shown
/// based on current constant values.
///
/// # Arguments
/// * `expression` - INI expression string (e.g., "{ nCylinders > 4 }")
/// * `context` - HashMap of variable names to current values
///
/// Returns: Boolean result of expression evaluation
#[tauri::command]
pub async fn evaluate_expression(
    state: tauri::State<'_, AppState>,
    expression: String,
    context: HashMap<String, f64>,
) -> Result<bool, String> {
    Ok(state.evaluate_expression(expression, context).await?)
}

/// Evaluate a display string that may be a braced INI expression (e.g. gauge titles).
#[tauri::command]
pub async fn evaluate_string_expression(
    state: tauri::State<'_, AppState>,
    expression: String,
    context: HashMap<String, f64>,
) -> Result<String, String> {
    Ok(state
        .evaluate_string_expression(expression, context)
        .await?)
}

/// Retrieves a dialog definition from the INI file.
///
/// Gets the complete dialog structure including panels, fields, and layout
/// for rendering settings dialogs.
///
/// # Arguments
/// * `name` - Dialog name from INI definition
///
/// Returns: Complete DialogDefinition structure
#[tauri::command]
pub async fn get_dialog_definition(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<DialogDefinition, String> {
    Ok(state.get_dialog_definition(name).await?)
}

/// Retrieves an indicator panel definition from the INI file.
///
/// # Arguments
/// * `name` - Indicator panel name from INI definition
///
/// Returns: IndicatorPanel structure with LED/indicator configurations
#[tauri::command]
pub async fn get_indicator_panel(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<libretune_core::ini::IndicatorPanel, String> {
    Ok(state.get_indicator_panel(name).await?)
}

/// Retrieves a readout panel definition from the INI file.
#[tauri::command]
pub async fn get_readout_panel(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<libretune_core::ini::ReadoutPanel, String> {
    Ok(state.get_readout_panel(name).await?)
}

/// Retrieves a port editor configuration from the INI file.
///
/// # Arguments
/// * `name` - Port editor name from INI definition
///
/// Returns: PortEditorConfig for I/O pin assignment UI
#[tauri::command]
pub async fn get_port_editor(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<libretune_core::ini::PortEditorConfig, String> {
    Ok(state.get_port_editor(name).await?)
}

/// Retrieves saved port editor assignments for the current project.
#[tauri::command]
pub async fn get_port_editor_assignments(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<Vec<PortEditorAssignment>, String> {
    Ok(state.get_port_editor_assignments(name).await?)
}

/// Saves port editor assignments for the current project.
#[tauri::command]
pub async fn save_port_editor_assignments(
    state: tauri::State<'_, AppState>,
    name: String,
    assignments: Vec<PortEditorAssignment>,
) -> Result<(), String> {
    Ok(state
        .save_port_editor_assignments(name, assignments)
        .await?)
}

/// Retrieves a help topic from the INI file.
///
/// # Arguments
/// * `name` - Help topic name from INI definition
///
/// Returns: HelpTopic with title and content
#[tauri::command]
pub async fn get_help_topic(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<HelpTopic, String> {
    Ok(state.get_help_topic(name).await?)
}
