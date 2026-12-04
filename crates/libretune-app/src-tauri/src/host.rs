//! The Tauri side of [`libretune_session::Host`].

use std::path::PathBuf;

use libretune_session::{Event, Host};
use tauri::{AppHandle, Emitter, Manager};

pub struct TauriHost {
    app: AppHandle,
}

impl TauriHost {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Host for TauriHost {
    /// Tauri's per-platform app data folder, or `<local data>/LibreTune` if
    /// Tauri cannot resolve one.
    fn app_data_dir(&self) -> PathBuf {
        self.app.path().app_data_dir().unwrap_or_else(|_| {
            dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("LibreTune")
        })
    }

    fn emit(&self, event: Event) {
        if let Err(e) = self.app.emit(event.name(), event.payload()) {
            tracing::warn!("could not send {} to the UI: {e}", event.name());
        }
    }
}
