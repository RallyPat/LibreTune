//! The Tauri side of [`libretune_backend::Host`].

use std::path::PathBuf;

use libretune_backend::{Event, Host};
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

    /// The bundled `resources/demo.ini`, or in a development build the copy
    /// in this crate's source folder.
    fn demo_ini_path(&self) -> Result<PathBuf, String> {
        let resource_path = self
            .app
            .path()
            .resource_dir()
            .map_err(|e| format!("Failed to get resource dir: {}", e))?
            .join("resources")
            .join("demo.ini");
        if resource_path.exists() {
            return Ok(resource_path);
        }
        // Development fallback: look in src-tauri/resources
        let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("demo.ini");
        if dev_path.exists() {
            Ok(dev_path)
        } else {
            Err(format!(
                "Demo INI not found at {:?} or {:?}",
                resource_path, dev_path
            ))
        }
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt;
        self.app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())
    }

    fn emit(&self, event: Event) {
        if let Err(e) = self.app.emit(event.name(), event.payload()) {
            tracing::warn!("could not send {} to the UI: {e}", event.name());
        }
    }
}
