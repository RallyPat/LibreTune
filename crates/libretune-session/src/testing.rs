//! A [`Host`] for tests: a temporary app data folder (which also holds the
//! projects and the INI repository), and a record of the events sent.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::events::Event;
use crate::host::Host;
use crate::Session;

pub struct RecordingHost {
    dir: tempfile::TempDir,
    events: Mutex<Vec<Event>>,
    demo_ini: Mutex<Option<PathBuf>>,
    browser: Mutex<Option<Browser>>,
}

/// What a test does when the session opens a web page.
pub type Browser = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// The demo INI the desktop app bundles.
pub fn bundled_demo_ini() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../libretune-app/src-tauri/resources/demo.ini")
}

impl RecordingHost {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            dir: tempfile::tempdir().expect("create a temporary app data folder"),
            events: Mutex::new(Vec::new()),
            demo_ini: Mutex::new(Some(bundled_demo_ini())),
            browser: Mutex::new(None),
        })
    }

    /// Point demo mode at another INI, or at none (`None`) so finding it
    /// fails. Defaults to [`bundled_demo_ini`].
    pub fn set_demo_ini(&self, path: Option<PathBuf>) {
        *self.demo_ini.lock().unwrap_or_else(|e| e.into_inner()) = path;
    }

    /// Handle the pages the session opens with `browser`. Without one,
    /// opening a page fails.
    pub fn set_browser(&self, browser: Browser) {
        *self.browser.lock().unwrap_or_else(|e| e.into_inner()) = Some(browser);
    }

    /// The events sent so far, oldest first.
    pub fn events(&self) -> Vec<Event> {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Host for RecordingHost {
    fn app_data_dir(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    fn emit(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event);
    }

    fn projects_dir(&self) -> PathBuf {
        self.dir.path().join("projects")
    }

    fn ini_repository_dir(&self) -> PathBuf {
        self.dir.path().join("ini-repository")
    }

    fn demo_ini_path(&self) -> Result<PathBuf, String> {
        self.demo_ini
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "This test host has no demo INI".to_string())
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        match self
            .browser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            Some(browser) => browser(url),
            None => Err("This test host has no browser".to_string()),
        }
    }
}

impl Session {
    /// A session with nothing open, on a fresh [`RecordingHost`]. Use
    /// [`Session::new`] with your own `RecordingHost` to look at the events.
    pub fn for_test() -> Self {
        Self::new(RecordingHost::new())
    }
}
