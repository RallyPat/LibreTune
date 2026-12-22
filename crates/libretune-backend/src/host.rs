//! What a [`Backend`](crate::Backend) needs from the UI shell it runs in.

use std::path::PathBuf;

use libretune_core::project::{IniRepository, Project};

use crate::events::Event;

/// The app around a session: `libretune-gpui`, or a stand-in for the tests.
///
/// Everything else a session needs is plain Rust. Keep this trait small: a
/// method belongs here only if the backend cannot do it without the UI.
pub trait Host: Send + Sync + 'static {
    /// The folder where LibreTune keeps its own files (settings, INI
    /// definitions, dashboards). The shell decides it because each toolkit
    /// has its own per-platform convention.
    fn app_data_dir(&self) -> PathBuf;

    /// Tell the UI that something happened. Must not block: it is called
    /// from background tasks and with locks held.
    fn emit(&self, event: Event);

    /// The folder holding the user's projects. Defaults to where
    /// `libretune-core` puts them ([`Project::projects_dir`],
    /// `~/Documents/LibreTuneProjects`), falling back to the app data folder
    /// only when there is no home directory. Tests point it at a temporary
    /// folder, so nothing they create or delete touches the user's projects.
    fn projects_dir(&self) -> PathBuf {
        Project::projects_dir().unwrap_or_else(|_| self.app_data_dir().join("projects"))
    }

    /// The folder of the local INI repository. Defaults to core's
    /// [`IniRepository::default_path`]; tests point it at a temporary folder.
    fn ini_repository_dir(&self) -> PathBuf {
        IniRepository::default_path().unwrap_or_else(|_| self.app_data_dir().join("definitions"))
    }

    /// The INI demo mode loads. The shell bundles it, so the shell finds it;
    /// the error says where it looked.
    fn demo_ini_path(&self) -> Result<PathBuf, String> {
        Err("This app bundles no demo INI".to_string())
    }

    /// Open `url` in the user's web browser, as for signing in to an
    /// account. The error says why it could not.
    fn open_url(&self, url: &str) -> Result<(), String> {
        let _ = url;
        Err("This app cannot open a web browser".to_string())
    }
}

/// Where a session's files live, all derived from [`Host::app_data_dir`].
impl crate::Backend {
    pub fn app_data_dir(&self) -> PathBuf {
        self.host.app_data_dir()
    }

    /// See [`Host::projects_dir`]. Every project path the backend resolves
    /// (create, list, import, delete) goes through this.
    pub fn projects_dir(&self) -> PathBuf {
        self.host.projects_dir()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A shell that keeps every default.
    struct Bare;

    impl Host for Bare {
        fn app_data_dir(&self) -> PathBuf {
            PathBuf::from("/nonexistent/libretune")
        }

        fn emit(&self, _event: Event) {}
    }

    #[test]
    fn by_default_a_shell_has_no_demo_ini_and_no_browser() {
        assert_eq!(
            Bare.demo_ini_path(),
            Err("This app bundles no demo INI".to_string())
        );
        assert_eq!(
            Bare.open_url("https://example.com"),
            Err("This app cannot open a web browser".to_string())
        );
    }
}
