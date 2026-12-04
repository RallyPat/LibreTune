//! The settings live in `libretune_session::settings`. These helpers serve
//! commands that only hold an `AppHandle`, until they move into the session.

use tauri::Manager;

use crate::state::AppState;

pub(crate) use libretune_session::settings::*;

pub(crate) fn load_settings(app: &tauri::AppHandle) -> Settings {
    app.state::<AppState>().load_settings()
}

pub(crate) fn with_settings<R>(app: &tauri::AppHandle, f: impl FnOnce(&mut Settings) -> R) -> R {
    app.state::<AppState>().with_settings(f)
}

pub(crate) fn get_commit_message_format(app: &tauri::AppHandle) -> String {
    load_settings(app).commit_message_format
}
