//! Where the app's files live. The answers come from the session (see
//! `libretune_session::host`); these helpers serve commands that only hold an
//! `AppHandle`.

use libretune_core::project::Project;
use std::path::PathBuf;
use tauri::Manager;

use crate::state::AppState;

fn session(app: &tauri::AppHandle) -> tauri::State<'_, AppState> {
    app.state::<AppState>()
}

pub fn get_app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).app_data_dir()
}

pub fn get_projects_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).projects_dir()
}

pub fn get_definitions_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).definitions_dir()
}

pub fn get_settings_path(app: &tauri::AppHandle) -> PathBuf {
    session(app).settings_path()
}

pub fn get_dashboards_dir(app: &tauri::AppHandle) -> PathBuf {
    session(app).dashboards_dir()
}

/// Project-relative path to the port editor JSON store.
pub fn get_port_editor_store_path(project: &Project) -> PathBuf {
    project.path.join("projectCfg").join("port_editor.json")
}
