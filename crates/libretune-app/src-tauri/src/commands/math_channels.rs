//! User-defined math channel Tauri commands.
//!
//! Math channels evaluate runtime expressions over output channels and
//! constants, exposing the result as a virtual channel for gauges and logs.

use crate::state::AppState;
use libretune_core::project::{save_math_channels, UserMathChannel};

#[tauri::command]
pub async fn get_math_channels(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<UserMathChannel>, String> {
    Ok(state.math_channels.lock().await.clone())
}

#[tauri::command]
pub async fn set_math_channel(
    state: tauri::State<'_, AppState>,
    mut channel: UserMathChannel,
) -> Result<(), String> {
    channel
        .compile()
        .map_err(|e| format!("Invalid expression: {}", e))?;

    let mut channels = state.math_channels.lock().await;

    if let Some(existing) = channels.iter_mut().find(|c| c.name == channel.name) {
        *existing = channel;
    } else {
        channels.push(channel);
    }

    let project = state.current_project.lock().await;
    if let Some(ref proj) = *project {
        let path = proj.path.join("math_channels.json");
        save_math_channels(&path, &channels)?;
    }

    Ok(())
}

#[tauri::command]
pub async fn delete_math_channel(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    let mut channels = state.math_channels.lock().await;
    let initial_len = channels.len();
    channels.retain(|c| c.name != name);

    if channels.len() == initial_len {
        return Err(format!("Channel '{}' not found", name));
    }

    let project = state.current_project.lock().await;
    if let Some(ref proj) = *project {
        let path = proj.path.join("math_channels.json");
        save_math_channels(&path, &channels)?;
    }

    Ok(())
}

#[tauri::command]
pub async fn validate_math_expression(expr: String) -> Result<String, String> {
    let mut parser = libretune_core::ini::expression::Parser::new(&expr);
    match parser.parse() {
        Ok(_) => Ok("Valid expression".to_string()),
        Err(e) => Err(e),
    }
}

/// Result of checking an expression against the loaded INI and the existing
/// math channels.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MathExpressionCheck {
    /// True when the expression parsed. `unknown_variables` is only
    /// meaningful when this is true.
    pub syntax_ok: bool,
    /// The parser error when `syntax_ok` is false; otherwise a short
    /// "valid" message for display.
    pub message: String,
    /// Variables that resolve to no INI output channel, constant, or defined
    /// math channel. Reported as a warning, not an error: a misspelled
    /// channel parses fine and then silently reads 0 at runtime, which is the
    /// most common authoring mistake and the hardest to notice.
    pub unknown_variables: Vec<String>,
}

/// Validate an expression AND resolve its variables against the loaded INI's
/// output channels, constants, and the already-defined math channels.
///
/// Pure syntax validation ([`validate_math_expression`]) cannot catch a
/// misspelled channel name; this can.
#[tauri::command]
pub async fn check_math_expression(
    state: tauri::State<'_, AppState>,
    expr: String,
) -> Result<MathExpressionCheck, String> {
    let ast = {
        let mut parser = libretune_core::ini::expression::Parser::new(&expr);
        match parser.parse() {
            Ok(ast) => ast,
            Err(e) => {
                return Ok(MathExpressionCheck {
                    syntax_ok: false,
                    message: e,
                    // Explicitly empty AND flagged via syntax_ok: a caller
                    // must not read this as "all variables are known".
                    unknown_variables: Vec::new(),
                });
            }
        }
    };

    let mut vars = std::collections::HashSet::new();
    libretune_core::project::collect_expression_variables(&ast, &mut vars);

    // No built-in variable names: the evaluator's time source is the
    // function timeNow(), and a function name is not a variable.
    let mut known: std::collections::HashSet<String> = std::collections::HashSet::new();
    {
        let def_guard = state.definition.lock().await;
        let math_guard = state.math_channels.lock().await;
        if let Some(def) = def_guard.as_ref() {
            known.extend(def.output_channels.keys().cloned());
            known.extend(def.constants.keys().cloned());
        }
        known.extend(math_guard.iter().map(|c| c.name.clone()));
    }

    let mut unknown: Vec<String> = vars.difference(&known).cloned().collect();
    unknown.sort();

    Ok(MathExpressionCheck {
        syntax_ok: true,
        message: "Valid expression".to_string(),
        unknown_variables: unknown,
    })
}

/// A live evaluation of an expression against the current realtime snapshot.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MathExpressionPreview {
    /// The evaluated value. `None` when there is no snapshot to evaluate
    /// against (no ECU connected).
    pub value: Option<f64>,
    /// The inputs the expression used, each `None` when that channel had no
    /// value in the snapshot (and so read as 0).
    pub inputs: Vec<(String, Option<f64>)>,
    /// Why no value could be produced, when `value` is `None`.
    pub note: Option<String>,
}

/// Evaluate an expression against the current realtime snapshot, for live
/// preview in the editor.
///
/// Missing channels read as 0, the same rule the realtime evaluator applies,
/// so the preview shows what a gauge would. They are reported in `inputs` as
/// `None` so the UI can flag that the number is built on absent data.
#[tauri::command]
pub async fn preview_math_expression(
    state: tauri::State<'_, AppState>,
    expr: String,
) -> Result<MathExpressionPreview, String> {
    let ast = libretune_core::ini::expression::Parser::new(&expr)
        .parse()
        .map_err(|e| e)?;

    let mut vars = std::collections::HashSet::new();
    libretune_core::project::collect_expression_variables(&ast, &mut vars);

    let snapshot = match crate::commands::realtime_get::realtime_snapshot_internal(&state).await {
        Ok(s) => s,
        // Not connected is a normal state for the editor, not a failure.
        Err(e) => {
            return Ok(MathExpressionPreview {
                value: None,
                inputs: vars.into_iter().map(|v| (v, None)).collect(),
                note: Some(e),
            })
        }
    };

    let context: std::collections::HashMap<String, f64> =
        snapshot.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let value = libretune_core::ini::expression::evaluate_simple(&ast, &context)
        .map_err(|e| e)?
        .as_f64();

    let mut inputs: Vec<(String, Option<f64>)> = vars
        .into_iter()
        .map(|v| {
            let val = context.get(&v).copied();
            (v, val)
        })
        .collect();
    inputs.sort_by(|a, b| a.0.cmp(&b.0));

    Ok(MathExpressionPreview {
        value: Some(value),
        inputs,
        note: None,
    })
}
