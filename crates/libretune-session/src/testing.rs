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
}

impl RecordingHost {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            dir: tempfile::tempdir().expect("create a temporary app data folder"),
            events: Mutex::new(Vec::new()),
        })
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
}

impl Session {
    /// A session with nothing open, on a fresh [`RecordingHost`]. Use
    /// [`Session::new`] with your own `RecordingHost` to look at the events.
    pub fn for_test() -> Self {
        Self::new(RecordingHost::new())
    }
}
