//! User-defined math channel Tauri commands.
//!
//! The work is in `libretune_session::math_channels`.

use crate::state::AppState;
use libretune_core::project::UserMathChannel;
use libretune_session::math_channels::{MathExpressionCheck, MathExpressionPreview};

#[tauri::command]
pub async fn get_math_channels(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<UserMathChannel>, String> {
    Ok(state.get_math_channels().await?)
}

#[tauri::command]
pub async fn set_math_channel(
    state: tauri::State<'_, AppState>,
    channel: UserMathChannel,
) -> Result<(), String> {
    Ok(state.set_math_channel(channel).await?)
}

#[tauri::command]
pub async fn delete_math_channel(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    Ok(state.delete_math_channel(name).await?)
}

#[tauri::command]
pub async fn validate_math_expression(
    state: tauri::State<'_, AppState>,
    expr: String,
) -> Result<String, String> {
    Ok(state.validate_math_expression(expr).await?)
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
    Ok(state.check_math_expression(expr).await?)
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
    Ok(state.preview_math_expression(expr).await?)
}
