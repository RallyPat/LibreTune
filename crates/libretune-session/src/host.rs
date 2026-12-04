//! What a [`Session`](crate::Session) needs from the UI shell it runs in.

use std::path::PathBuf;

use libretune_core::project::Project;

use crate::events::Event;

/// The UI shell around a session: today the Tauri app, later the GPUI one.
///
/// Everything else a session needs is plain Rust. Keep this trait small: a
/// method belongs here only if the session cannot do it without the UI.
pub trait Host: Send + Sync + 'static {
    /// The folder where LibreTune keeps its own files (settings, INI
    /// definitions, dashboards). The shell decides it because each toolkit
    /// has its own per-platform convention.
    fn app_data_dir(&self) -> PathBuf;

    /// Tell the UI that something happened. Must not block: it is called
    /// from background tasks and with locks held.
    fn emit(&self, event: Event);
}

/// Where a session's files live, all derived from [`Host::app_data_dir`].
impl crate::Session {
    pub fn app_data_dir(&self) -> PathBuf {
        self.host.app_data_dir()
    }

    /// Projects live where `libretune-core` creates and imports them
    /// ([`Project::projects_dir`], `~/Documents/LibreTuneProjects`), so the
    /// app and core cannot disagree. Falls back to the app data folder only
    /// when that lookup fails (no home directory).
    pub fn projects_dir(&self) -> PathBuf {
        Project::projects_dir().unwrap_or_else(|_| self.app_data_dir().join("projects"))
    }

    pub fn definitions_dir(&self) -> PathBuf {
        self.app_data_dir().join("definitions")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.app_data_dir().join("settings.json")
    }

    pub fn dashboards_dir(&self) -> PathBuf {
        self.app_data_dir().join("dashboards")
    }
}
