//! Lua scripting Tauri commands. The work is in `libretune_backend::system`.

use crate::state::AppState;
use libretune_core::lua::LuaExecutionResult;

/// Execute a Lua script in the sandboxed runtime.
#[tauri::command]
pub async fn run_lua_script(
    state: tauri::State<'_, AppState>,
    script: String,
) -> Result<LuaExecutionResult, String> {
    Ok(state.run_lua_script(script).await?)
}
