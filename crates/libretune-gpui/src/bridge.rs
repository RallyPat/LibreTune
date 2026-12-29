//! The bridge between the backend (tokio, any thread) and the UI (GPUI's
//! main thread).
//!
//! The backend reaches the UI only through [`Host::emit`]. [`GpuiHost`] turns
//! those calls into a stream the UI reads with [`UiEvents::next`]. Realtime
//! updates are coalesced: however many arrive while the UI is busy, it reads
//! only the newest, so a fast ECU stream can never build a backlog.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use futures::StreamExt;
use libretune_backend::{Backend, Event, Host};
use libretune_core::project::{IniRepository, Project};

/// The demo ECU's definition, built in so every installed copy has it.
const DEMO_INI: &[u8] = include_bytes!("../../libretune-core/resources/demo.ini");

/// The app's folder in the system's data folder. LibreTune 0.1 was a Tauri
/// app, and Tauri names this folder after the app's identifier: with the
/// same name, people who update keep their settings, dashboards and logs.
const APP_DATA: &str = "com.libretune.app";

/// Where the app keeps its files: the places LibreTune 0.1 kept them.
#[derive(Debug, Clone)]
pub struct Paths {
    pub app_data: PathBuf,
    pub projects: PathBuf,
    /// The library of ECU definitions.
    pub library: PathBuf,
    /// Another INI for demo mode to load, instead of the built-in one.
    pub demo_ini: Option<PathBuf>,
}

impl Paths {
    pub fn for_this_app() -> Self {
        // Debug builds: LIBRETUNE_DEBUG_DATA=<folder> keeps a test run's
        // settings, projects and definitions out of the real ones.
        #[cfg(debug_assertions)]
        if let Some(dir) = std::env::var_os("LIBRETUNE_DEBUG_DATA") {
            return Self::all_in(PathBuf::from(dir));
        }
        let app_data = dirs::data_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(APP_DATA);
        Self {
            projects: Project::projects_dir().unwrap_or_else(|_| app_data.join("projects")),
            library: IniRepository::default_path().unwrap_or_else(|_| app_data.join("definitions")),
            app_data,
            demo_ini: debug_ini(),
        }
    }

    /// Everything in one folder, for a run on scratch data.
    #[cfg(debug_assertions)]
    fn all_in(dir: PathBuf) -> Self {
        Self {
            projects: dir.join("projects"),
            library: dir.join("definitions"),
            app_data: dir,
            demo_ini: debug_ini(),
        }
    }
}

/// Debug builds: LIBRETUNE_DEBUG_INI=<file> runs the demo on another ECU
/// definition (a Speeduino one, for its calibration presets).
fn debug_ini() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    return std::env::var_os("LIBRETUNE_DEBUG_INI").map(PathBuf::from);
    #[cfg(not(debug_assertions))]
    None
}

/// What the UI reads from the backend.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// The newest realtime values; any older ones not read yet are dropped.
    Realtime(HashMap<String, f64>),
    /// Any other backend event, in the order it was sent.
    Backend(Event),
    /// Open this page in the browser (ChatGPT's sign-in).
    OpenUrl(String),
}

enum Message {
    /// New realtime values are waiting in [`Shared::latest`].
    Realtime,
    Event(Event),
    OpenUrl(String),
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<HashMap<String, f64>>>,
    /// A [`Message::Realtime`] is queued and not read yet.
    pending: AtomicBool,
}

/// The backend's [`Host`]: app folders, and events into the UI.
pub struct GpuiHost {
    paths: Paths,
    tx: mpsc::UnboundedSender<Message>,
    shared: Arc<Shared>,
}

/// The UI's end of the bridge.
pub struct UiEvents {
    rx: mpsc::UnboundedReceiver<Message>,
    shared: Arc<Shared>,
}

impl GpuiHost {
    pub fn new(paths: Paths) -> (Arc<Self>, UiEvents) {
        let (tx, rx) = mpsc::unbounded();
        let shared = Arc::new(Shared::default());
        let host = Arc::new(Self {
            paths,
            tx,
            shared: shared.clone(),
        });
        (host, UiEvents { rx, shared })
    }
}

impl Host for GpuiHost {
    fn app_data_dir(&self) -> PathBuf {
        self.paths.app_data.clone()
    }

    fn projects_dir(&self) -> PathBuf {
        self.paths.projects.clone()
    }

    fn ini_repository_dir(&self) -> PathBuf {
        self.paths.library.clone()
    }

    /// The built-in definition, written to the app's folder: the backend
    /// reads definitions from files. Written again when this version's
    /// differs from the one there.
    fn demo_ini_path(&self) -> Result<PathBuf, String> {
        if let Some(path) = &self.paths.demo_ini {
            return match path.exists() {
                true => Ok(path.clone()),
                false => Err(format!("demo INI not found at {}", path.display())),
            };
        }
        let path = self.paths.app_data.join("demo.ini");
        if std::fs::read(&path).is_ok_and(|have| have == DEMO_INI) {
            return Ok(path);
        }
        std::fs::create_dir_all(&self.paths.app_data)
            .and_then(|()| std::fs::write(&path, DEMO_INI))
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        Ok(path)
    }

    /// The browser is the UI's to open: any thread may ask here.
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.tx
            .unbounded_send(Message::OpenUrl(url.to_string()))
            .map_err(|_| "The app is closing".to_string())
    }

    fn emit(&self, event: Event) {
        // A send fails only once the UI is gone, when there's no one to tell.
        match event {
            Event::RealtimeUpdate(values) => {
                *self.shared.latest.lock().unwrap() = Some(values);
                if !self.shared.pending.swap(true, Ordering::AcqRel) {
                    let _ = self.tx.unbounded_send(Message::Realtime);
                }
            }
            other => {
                let _ = self.tx.unbounded_send(Message::Event(other));
            }
        }
    }
}

impl UiEvents {
    /// The next event, or `None` once the backend's host is gone.
    pub async fn next(&mut self) -> Option<UiEvent> {
        loop {
            match self.rx.next().await? {
                Message::Event(event) => return Some(UiEvent::Backend(event)),
                Message::OpenUrl(url) => return Some(UiEvent::OpenUrl(url)),
                Message::Realtime => {
                    // Clear the flag before taking the values: an update that
                    // lands in between queues a new message rather than being
                    // lost. That message may then find nothing, so loop.
                    self.shared.pending.store(false, Ordering::Release);
                    if let Some(values) = self.shared.latest.lock().unwrap().take() {
                        return Some(UiEvent::Realtime(values));
                    }
                }
            }
        }
    }
}

/// The backend plus the tokio runtime its operations run on. GPUI has its
/// own executor; the backend needs tokio, so every call goes through
/// [`BackendHandle::run`].
#[derive(Clone)]
pub struct BackendHandle {
    backend: Arc<Backend>,
    runtime: tokio::runtime::Handle,
}

impl BackendHandle {
    pub fn new(backend: Arc<Backend>, runtime: tokio::runtime::Handle) -> Self {
        Self { backend, runtime }
    }

    /// Whether firmware is being written, whichever view started it.
    pub fn firmware_is_written(&self) -> bool {
        self.backend.firmware_is_written()
    }

    /// Run `op` on the backend's runtime. The returned future can be awaited
    /// from any executor, GPUI's included. A panic in `op` becomes an `Err`.
    pub fn run<T, Fut>(
        &self,
        op: impl FnOnce(Arc<Backend>) -> Fut,
    ) -> impl Future<Output = Result<T, String>> + 'static
    where
        Fut: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let task = self.runtime.spawn(op(self.backend.clone()));
        async move { task.await.map_err(|e| format!("backend task failed: {e}")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use std::path::Path;

    fn paths() -> Paths {
        let tmp = std::env::temp_dir().join("libretune-gpui-bridge-test");
        Paths {
            app_data: tmp.join("data"),
            projects: tmp.join("projects"),
            library: tmp.join("library"),
            demo_ini: Some(tmp.join("none.ini")),
        }
    }

    fn values(rpm: f64) -> HashMap<String, f64> {
        HashMap::from([("rpm".to_string(), rpm)])
    }

    #[test]
    fn realtime_updates_the_ui_has_not_read_collapse_into_the_newest() {
        let (host, mut ui) = GpuiHost::new(paths());
        for rpm in 0..1000 {
            host.emit(Event::RealtimeUpdate(values(rpm as f64)));
        }
        assert_eq!(block_on(ui.next()), Some(UiEvent::Realtime(values(999.0))));
        // Nothing older is left behind.
        drop(host);
        assert_eq!(block_on(ui.next()), None);
    }

    #[test]
    fn other_events_keep_their_order_around_realtime_updates() {
        let (host, mut ui) = GpuiHost::new(paths());
        host.emit(Event::DemoChanged(true));
        host.emit(Event::RealtimeUpdate(values(1.0)));
        host.emit(Event::DefinitionChanged);
        host.emit(Event::RealtimeUpdate(values(2.0)));
        drop(host);
        let mut got = Vec::new();
        while let Some(event) = block_on(ui.next()) {
            got.push(event);
        }
        assert_eq!(
            got,
            vec![
                UiEvent::Backend(Event::DemoChanged(true)),
                UiEvent::Realtime(values(2.0)),
                UiEvent::Backend(Event::DefinitionChanged),
            ]
        );
    }

    #[test]
    fn an_update_after_a_read_is_delivered_too() {
        let (host, mut ui) = GpuiHost::new(paths());
        host.emit(Event::RealtimeUpdate(values(1.0)));
        assert_eq!(block_on(ui.next()), Some(UiEvent::Realtime(values(1.0))));
        host.emit(Event::RealtimeUpdate(values(2.0)));
        assert_eq!(block_on(ui.next()), Some(UiEvent::Realtime(values(2.0))));
    }

    #[test]
    fn a_page_the_backend_opens_reaches_the_ui() {
        let (host, mut ui) = GpuiHost::new(paths());
        host.open_url("https://example.com/sign-in").unwrap();
        assert_eq!(
            block_on(ui.next()),
            Some(UiEvent::OpenUrl("https://example.com/sign-in".into()))
        );
    }

    /// Someone updating from LibreTune 0.1 finds everything where that
    /// version kept it. Only names are looked at: nothing is read there.
    #[test]
    fn the_folders_are_those_of_libretune_0_1() {
        let paths = Paths::for_this_app();
        assert_eq!(
            paths.app_data,
            dirs::data_dir().unwrap().join("com.libretune.app")
        );
        assert!(paths.projects.ends_with("LibreTuneProjects"));
        assert!(paths
            .library
            .ends_with(Path::new("LibreTune").join("definitions")));
    }

    #[test]
    fn host_paths_and_a_missing_demo_ini() {
        let (host, _ui) = GpuiHost::new(paths());
        assert!(host.app_data_dir().ends_with("data"));
        assert!(host.projects_dir().ends_with("projects"));
        assert!(host.ini_repository_dir().ends_with("library"));
        assert!(host.demo_ini_path().unwrap_err().contains("none.ini"));
    }

    #[test]
    fn the_built_in_demo_ini_is_written_where_the_backend_can_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let (host, _ui) = GpuiHost::new(Paths {
            app_data: dir.path().join("not made yet"),
            projects: dir.path().join("projects"),
            library: dir.path().join("library"),
            demo_ini: None,
        });
        let path = host.demo_ini_path().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), DEMO_INI);
        // An older version's copy is replaced.
        std::fs::write(&path, "old").unwrap();
        assert_eq!(host.demo_ini_path().unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), DEMO_INI);
    }

    #[test]
    fn backend_calls_run_on_the_tokio_runtime() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (host, _ui) = GpuiHost::new(paths());
        let handle = BackendHandle::new(Arc::new(Backend::new(host)), runtime.handle().clone());
        // `tokio::spawn` panics outside a runtime; it works inside `run`.
        let got = block_on(handle.run(|_| async { tokio::spawn(async { 7 }).await.unwrap() }));
        assert_eq!(got, Ok(7));
        let failed = block_on(handle.run(|_| async { panic!("boom") }));
        assert!(failed.unwrap_err().contains("backend task failed"));
    }
}
