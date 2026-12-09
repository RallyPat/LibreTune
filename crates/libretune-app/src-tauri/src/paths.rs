//! Where the app's files live. The answers come from the session (see
//! `libretune_session::host`); these helpers serve commands that only hold an
//! `AppHandle`.

use std::path::PathBuf;
use tauri::Manager;

use crate::state::AppState;

fn session(app: &tauri::AppHandle) -> tauri::State<'_, AppState> {
    app.state::<AppState>()
}

pub fn get_app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).app_data_dir()
}

pub fn get_definitions_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).definitions_dir()
}
