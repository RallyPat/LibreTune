//! The Log tab (M6, `LogStart.dc.html`): start or stop a recording, how
//! recordings start, and the project's logs. The timeline and the other
//! lenses come next (PLAN.md, "Logging: one Log tab, four lenses").

use std::time::{Duration, SystemTime};

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::data_logging::{LogFile, LoggingStatus, LOG_FOLDER_WARN_BYTES};
use libretune_backend::settings::RecordMode;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::log_prefs::{self, rate_label, LogPrefs};
use crate::log_tabs::LogTab;
use crate::log_timeline::{Timeline, TimelineEvent};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    choice_row, field_row, icon_path_button, note, page_heading, section_box, section_header, tile,
    tile_card,
};
use crate::workspace::Workspace;

pub struct LogView {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    status: Option<LoggingStatus>,
    logs: Vec<LogFile>,
    /// Where recordings go (`Backend::log_folder`).
    folder: Option<std::path::PathBuf>,
    /// Whether the engine counts as running (above the key-on rpm).
    engine_on: bool,
    error: Option<String>,
    // Never carry timing from one recording over to the next. An import
    // in progress, like a native file picker, isn't part of saved tab state.
    stag_import: Option<(std::path::PathBuf, Option<Entity<InputState>>)>,
    /// The log on the timeline, if one is open (else the list of logs).
    opened: Option<(Entity<Timeline>, Subscription)>,
    /// How the tab was last left, for the next log it opens: its lanes
    /// and side panel (the stretch on screen is a log's own).
    left: LogTab,
    /// The list's scroll offset, kept with the app's state.
    scroll: crate::view_state::KeptScroll,
    /// Opened while a recording runs, the tab shows it rather than the log
    /// it was left on (a copy of a tab keeps its source's log).
    show_live: bool,
}

/// Something about the tab worth saving changed.
pub struct LogViewChanged;

impl EventEmitter<LogViewChanged> for LogView {}

impl LogView {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Settings › Data logging changes the same settings.
        cx.observe_global::<LogPrefs>(|_, cx| cx.notify()).detach();
        Self::poll(backend.clone(), cx);
        Self {
            backend,
            workspace,
            status: None,
            logs: Vec::new(),
            folder: None,
            engine_on: false,
            error: None,
            stag_import: None,
            opened: None,
            left: LogTab::default(),
            scroll: Default::default(),
            show_live: true,
        }
    }

    /// A copy of a Log tab: as its source is, its log included.
    pub fn restore_copy(&mut self, tab: LogTab, cx: &mut Context<Self>) {
        self.show_live = false;
        self.restore(tab, cx);
    }

    /// The recording, when one runs and the tab was just opened: on the
    /// timeline, followed, unless it is there already.
    fn show_recording(&mut self, cx: &mut Context<Self>) {
        let live = self
            .status
            .as_ref()
            .filter(|s| s.is_recording)
            .and_then(|s| s.stream_path.clone())
            .map(std::path::PathBuf::from);
        let Some(live) = live else { return };
        self.show_live = false;
        let shown = self.opened.as_ref().map(|(t, _)| t.read(cx).path.clone());
        if shown.as_ref() != Some(&live) {
            self.open(live, cx);
        }
    }

    /// The list's scroll, to save (the open log is saved with the Log
    /// tabs).
    pub fn view_state(&self) -> crate::view_state::ViewState {
        crate::view_state::ViewState {
            scroll: self.scroll.saved(),
            ..Default::default()
        }
    }

    pub fn restore_view(&mut self, state: crate::view_state::ViewState) {
        self.scroll.restore(state.scroll);
    }

    /// Back to how the tab was left: its log (if the file is still there)
    /// with its lanes, stretch and panel; else the list.
    pub fn restore(&mut self, tab: LogTab, cx: &mut Context<Self>) {
        let path = tab.path.clone().filter(|p| p.is_file());
        self.left = LogTab {
            path: None,
            window: None,
            ..tab.clone()
        };
        match path {
            Some(path) => self.show(path, Some(tab), cx),
            None => cx.notify(),
        }
    }

    /// How the tab is now, to save.
    pub fn state(&self, cx: &App) -> LogTab {
        match &self.opened {
            Some((timeline, _)) => timeline.read(cx).state(cx),
            None => self.left.clone(),
        }
    }

    /// Shows a log on the timeline: one from the list, a file picked, or
    /// the recording (followed as it grows).
    /// Opens a log with the lanes and panel the tab was left with.
    /// A log left with lanes of its own opens with them.
    pub fn open(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.stag_import = None;
        // A log picked: the tab stays on it.
        self.show_live = false;
        let mut left = self.left.clone();
        if let Some(lanes) = cx
            .try_global::<crate::log_tabs::KeptLanes>()
            .and_then(|k| k.of(&path))
        {
            left.lanes = Some(lanes);
        }
        self.show(path, Some(left), cx);
    }

    /// The two newest finished logs: the newest, then the one before.
    fn last_two(&self) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let mut done = self.logs.iter().filter(|l| !l.recording);
        Some((done.next()?.path.clone(), done.next()?.path.clone()))
    }

    /// Opens the newest log compared with the one before it, lined up at
    /// their starts.
    fn compare_last_two(&mut self, cx: &mut Context<Self>) {
        let Some((newest, before)) = self.last_two() else {
            return;
        };
        let tab = LogTab {
            compare: Some(crate::log_timeline::SavedCompare {
                path: before,
                line_up: Default::default(),
            }),
            ..self.left.clone()
        };
        self.show(newest, Some(tab), cx);
    }

    fn show(&mut self, path: std::path::PathBuf, restore: Option<LogTab>, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let timeline = cx.new(|cx| Timeline::new(backend, path, restore, cx));
        let sub = cx.subscribe(&timeline, |this, timeline, event, cx| match event {
            TimelineEvent::Back => {
                this.keep_left(&timeline, cx);
                this.opened = None;
                this.refresh_logs(cx);
                cx.emit(LogViewChanged);
                cx.notify();
            }
            TimelineEvent::Changed => {
                this.keep_left(&timeline, cx);
                cx.emit(LogViewChanged);
            }
            TimelineEvent::AutoTune(path) => {
                let path = path.clone();
                if let Some(w) = this.workspace.upgrade() {
                    w.update(cx, |w, cx| w.autotune_log(path, cx));
                }
            }
        });
        self.opened = Some((timeline, sub));
        cx.emit(LogViewChanged);
        cx.notify();
    }

    /// The timeline's lanes and panel, the lens, its filter and sort,
    /// kept for the next log opened.
    fn keep_left(&mut self, timeline: &Entity<Timeline>, cx: &mut App) {
        let now = timeline.read(cx).state(cx);
        if let (Some(path), Some(lanes)) = (&now.path, &now.lanes) {
            cx.default_global::<crate::log_tabs::KeptLanes>()
                .keep(path.clone(), lanes.clone());
        }
        let left = std::mem::take(&mut self.left);
        self.left = LogTab {
            path: None,
            window: None,
            lanes: now.lanes.or(left.lanes),
            panel: now.panel.or(left.panel),
            lens: now.lens.or(left.lens),
            filter: now.filter.or(left.filter),
            stats_sort: now.stats_sort.or(left.stats_sort),
            stats_flat: now.stats_flat.or(left.stats_flat),
            scatter: now.scatter.or(left.scatter),
            table: now.table.or(left.table),
            visits: None,
            compare: None,
            speed: now.speed.or(left.speed),
        };
    }

    /// Debug builds: `LIBRETUNE_DEBUG_LOG=latest` opens the newest log on
    /// the timeline, `live` starts a recording and follows it.
    #[cfg(debug_assertions)]
    fn debug_open(&mut self, cx: &mut Context<Self>) {
        match std::env::var("LIBRETUNE_DEBUG_LOG").as_deref() {
            Ok("latest") => {
                if let Some(log) = self.logs.first() {
                    self.open(log.path.clone(), cx);
                }
            }
            Ok("live") => self.toggle(cx),
            Ok("compare") => self.compare_last_two(cx),
            _ => {}
        }
    }

    /// Reads the list of logs again (after one is deleted, say).
    fn refresh_logs(&self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { (b.recent_logs().await, b.log_folder().await) });
        cx.spawn(async move |this, cx| {
            if let Ok((logs, folder)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.logs = logs;
                    this.folder = Some(folder);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Open a log file…: any log LibreTune reads, from anywhere.
    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.stag_import = None;
                if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("osc")) {
                    this.error = None;
                    this.stag_import = Some((path, None));
                    cx.notify();
                } else if libretune_core::datalog::LogFormat::from_extension(&path).is_some() {
                    this.error = None;
                    this.open(path, cx);
                } else {
                    this.error = Some(format!(
                        "{} isn't a log LibreTune reads (.ltlog, .csv, .mlg, .msl, .log or STAG .osc).",
                        path.display()
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_stag_csv(&mut self, cx: &mut Context<Self>) {
        let Some((source, Some(field))) = &self.stag_import else {
            return;
        };
        let Ok(ms @ 1..) = field.read(cx).value().trim().parse::<u32>() else {
            self.error = Some(
                "Enter the time between samples in whole milliseconds, greater than zero.".into(),
            );
            cx.notify();
            return;
        };
        let source = source.clone();
        let Some(folder) = source.parent() else {
            return;
        };
        let name = source.with_extension("csv");
        let result = cx.prompt_for_new_path(folder, name.file_name().and_then(|n| n.to_str()));
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut csv))) = result.await else {
                return;
            };
            if csv.extension().is_none() {
                csv.set_extension("csv");
            }
            let dest = csv.clone();
            let input = source.clone();
            let done = backend
                .run(move |b| async move { b.import_stag_osc(input, dest, ms).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Don't replace a different log opened while conversion ran.
                if this.stag_import.as_ref().map(|(p, _)| p) != Some(&source) {
                    return;
                }
                match done {
                    Ok(Ok(())) => {
                        this.error = None;
                        this.open(csv, cx);
                    }
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn stag_panel(&mut self, window: &mut Window, lt: &Lt, cx: &mut Context<Self>) -> Option<Div> {
        let (source, field) = self.stag_import.as_mut()?;
        let field = field.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)));
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let label = source.file_name()?.to_string_lossy();
        let hint = format!(
            "Experimental STAG-300 import · {label}. Check channel values against Digitronic DGI. \
             Enter the recording's sample interval to set the CSV time scale."
        );
        let controls = h_flex()
            .flex_wrap()
            .gap(px(10.))
            .child("Sample interval")
            .child(
                div()
                    .w(px(130.))
                    .child(crate::ui::number_field(field, "ms", focused, lt)),
            )
            .child(
                crate::ui::tool_button("osc-save", icon::IMPORT, "Save CSV and open…")
                    .on_click(cx.listener(|this, _, _, cx| this.save_stag_csv(cx))),
            )
            .child(
                crate::ui::button("osc-cancel", "Cancel").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.stag_import = None;
                        this.error = None;
                        cx.notify();
                    },
                )),
            );
        Some(v_flex().gap(px(8.)).child(note(hint, lt)).child(controls))
    }

    /// Asks, then deletes a log for good.
    fn delete(&mut self, log: &LogFile, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete {}?", log.name),
            Some("The log is deleted for good: it doesn't go to the Trash."),
            &["Delete", "Cancel"],
            cx,
        );
        let (backend, path) = (self.backend.clone(), log.path.clone());
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let done = backend
                .run(move |b| async move { b.delete_log(path).await })
                .await;
            let error = match done {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.error = error;
                this.refresh_logs(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks once a second whether a recording runs (and for how long), and
    /// reads the log list again when one starts, runs or stops.
    fn poll(backend: BackendHandle, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                if !first {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                }
                let (status, engine_on) = backend
                    .run(|b| async move {
                        (b.get_logging_status().await.ok(), b.engine_running().await)
                    })
                    .await
                    .unwrap_or((None, false));
                let was = this
                    .read_with(cx, |this, _| this.status.as_ref().map(|s| s.is_recording))
                    .ok();
                let Some(was) = was else { break };
                let now = status.as_ref().map(|s| s.is_recording);
                let logs = if first || now == Some(true) || was != now {
                    backend
                        .run(|b| async move { (b.recent_logs().await, b.log_folder().await) })
                        .await
                        .ok()
                } else {
                    None
                };
                let opening = first;
                first = false;
                let alive = this.update(cx, |this, cx| {
                    this.status = status;
                    this.engine_on = engine_on;
                    if let Some((logs, folder)) = logs {
                        this.logs = logs;
                        this.folder = Some(folder);
                    }
                    // Until the tab has shown a recording (or a log was
                    // picked): one starting a moment later counts too.
                    if this.show_live {
                        this.show_recording(cx);
                    }
                    if opening {
                        #[cfg(debug_assertions)]
                        this.debug_open(cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn is_recording(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.is_recording)
    }

    /// The workspace stopped the recording: shown at once.
    pub fn recording_stopped(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.status {
            s.is_recording = false;
        }
        self.refresh_logs(cx);
        cx.notify();
    }

    /// A marker went into the recording: on the timeline showing it.
    pub fn marker_added(
        &mut self,
        marker: libretune_core::datalog::ltlog::LogMarker,
        cx: &mut Context<Self>,
    ) {
        if let Some((timeline, _)) = &self.opened {
            if timeline.read(cx).live() {
                timeline.update(cx, |t, cx| t.marker_added(marker, cx));
            }
        }
    }

    /// A log was renamed: the list, and the timeline if it shows it.
    pub fn log_renamed(
        &mut self,
        from: &std::path::Path,
        to: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        if let Some((timeline, _)) = &self.opened {
            if timeline.read(cx).path == from {
                timeline.update(cx, |t, cx| t.renamed(to.to_path_buf(), cx));
            }
        }
        self.refresh_logs(cx);
    }

    /// Start or stop, as the Start/Stop tile says (stopping goes through
    /// the workspace, which may ask for the log's name).
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.is_recording() {
            let workspace = self.workspace.clone();
            // Not from inside the workspace's own update (⌘L).
            cx.defer(move |cx| {
                let _ = workspace.update(cx, |w, cx| w.stop_logging(cx));
            });
            return;
        }
        let done = self
            .backend
            .run(|b| async move { b.start_recording().await });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let error = match done.await {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e),
            };
            // Started: the timeline follows the new recording.
            let live = if error.is_none() {
                backend
                    .run(|b| async move { b.get_logging_status().await })
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .and_then(|s| s.stream_path)
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.error = error;
                if let Some(path) = live {
                    this.open(path.into(), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn connected(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).connected())
    }

    fn start_tile(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = LogPrefs::get(cx);
        let rate = prefs.map_or(20.0, |r| r.rate_hz);
        let connected = self.connected(cx);
        let (path, title, hint, enabled) = match &self.status {
            Some(s) if s.is_recording => (
                icon::STOP,
                "Stop logging".to_string(),
                format!(
                    "Recording {} · {} Hz · {} channels",
                    length_label(Some(Duration::from_millis(s.duration_ms))),
                    rate_label(rate),
                    s.channels.len()
                ),
                true,
            ),
            _ => {
                let engine = prefs.filter(|r| r.mode == RecordMode::Engine);
                let hint = if let (true, Some(r)) = (connected, engine) {
                    format!(
                        "Starts on its own when the engine runs above {} rpm, or now if you press it.",
                        r.key_on_rpm.round()
                    )
                } else if connected {
                    format!(
                        "Records every logged channel at {} Hz until you press Stop.",
                        rate_label(rate)
                    )
                } else {
                    "Connect to the ECU to record what it sends.".to_string()
                };
                (icon::RECORD, "Start logging".to_string(), hint, connected)
            }
        };
        let tip = crate::keys::tip("Start or stop logging", "log.record", cx);
        let workspace = self.workspace.clone();
        tile_card("log-start", path, title, hint, enabled, false, lt)
            .when(!enabled, |t| {
                t.child(h_flex().child(
                    crate::ui::primary_button("log-connect", "Connect…").on_click(
                        move |_, _, cx| {
                            let _ = workspace.update(cx, |w, cx| w.open_connect(cx));
                        },
                    ),
                ))
            })
            .when(enabled, |t| {
                t.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
            })
    }

    fn recent(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let now = SystemTime::now();
        let head = |s: &'static str| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.faint)
                .child(s)
        };
        let cols = |when: AnyElement, len: AnyElement, size: AnyElement, end: AnyElement| {
            h_flex()
                .w_full()
                .gap(px(12.))
                .px(px(16.))
                .whitespace_nowrap()
                .child(div().flex_1().min_w_0().overflow_hidden().child(when))
                .child(
                    div()
                        .w(px(64.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(len),
                )
                .child(
                    div()
                        .w(px(64.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(size),
                )
                .child(
                    // Room for its three buttons, clear of Size.
                    div()
                        .w(px(112.))
                        .pl(px(12.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(end),
                )
        };
        let mut rows = vec![cols(
            head("When").into_any_element(),
            head("Length").into_any_element(),
            head("Size").into_any_element(),
            div().into_any_element(),
        )
        .h(px(32.))
        .border_b_1()
        .border_color(colors.border)
        .into_any_element()];
        for (i, log) in self.logs.iter().enumerate() {
            let num = |s: String| {
                div()
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::BODY))
                    .child(s)
            };
            let path = log.path.clone();
            let when = v_flex()
                .min_w_0()
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .child(when_label(log.modified, now)),
                        )
                        .when(log.recording, |r| {
                            r.child(crate::ui::tag("Recording", crate::ui::Tone::Danger, lt))
                        }),
                )
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .truncate()
                        .child(log.name.clone()),
                );
            let len = if log.recording {
                num("…".into())
            } else {
                num(length_label(log.length))
            };
            rows.push(
                cols(
                    when.into_any_element(),
                    len.into_any_element(),
                    num(size_label(log.size_bytes)).into_any_element(),
                    h_flex()
                        .gap(px(2.))
                        .child(
                            icon_path_button(("log-reveal", i), icon::FOLDER, "Show in Finder")
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.reveal_path(&path)
                                }),
                        )
                        .when(!log.recording, |r| {
                            let path = log.path.clone();
                            r.child(
                                icon_path_button(("log-rename", i), icon::EDIT, "Rename…")
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        window.dispatch_action(
                                            Box::new(crate::app_menus::RenameLog {
                                                path: path.clone(),
                                            }),
                                            cx,
                                        )
                                    }),
                            )
                        })
                        .when(!log.recording, |r| {
                            let log = log.clone();
                            r.child(
                                icon_path_button(("log-delete", i), icon::DELETE, "Delete…")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.delete(&log, window, cx)
                                    })),
                            )
                        })
                        .into_any_element(),
                )
                .id(("log-row", i))
                .h(px(52.))
                .cursor_pointer()
                .hover(|r| r.bg(colors.raised))
                .on_click({
                    let path = log.path.clone();
                    cx.listener(move |this, _, _, cx| this.open(path.clone(), cx))
                })
                .when(i + 1 < self.logs.len(), |r| {
                    r.border_b_1().border_color(colors.border)
                })
                .into_any_element(),
            );
        }
        let total: u64 = self.logs.iter().map(|l| l.size_bytes).sum();
        let folder = self.folder.clone();
        let warning = (total > LOG_FOLDER_WARN_BYTES).then(|| {
            // Show Folder is just above, in the header.
            crate::ui::warn_note(
                format!(
                    "Logs use {}. Delete old ones in the folder, or pick a lower sample rate.",
                    size_label(total)
                ),
                lt,
            )
            .mx(px(16.))
            .my(px(12.))
        });
        section_box(lt)
            .child(
                section_header(recent_title(self.logs.len(), total), lt)
                    .justify_between()
                    .when_some(folder, |h, folder| {
                        h.child(
                            crate::ui::button("log-folder", "Show Folder")
                                .tooltip(SharedString::from(folder.display().to_string()))
                                .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                        )
                    }),
            )
            .children(warning)
            .map(|b| {
                if self.logs.is_empty() {
                    b.child(
                        div()
                            .p(px(16.))
                            .text_size(lt.text(text::BODY))
                            .text_color(colors.muted)
                            .child("No logs yet. Each recording appears here."),
                    )
                } else {
                    b.children(rows)
                }
            })
    }

    fn recording_panel(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(rec) = LogPrefs::get(cx) else {
            return section_box(lt).child(section_header("Recording", lt));
        };
        let colors = lt.colors;
        let rates_menu = log_prefs::rate_picker("log-rate", rec, &self.backend, lt);
        section_box(lt)
            .child(section_header("Recording", lt))
            .child(
                div()
                    .px(px(16.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("Start recording"),
            )
            .children(rec.mode_choices().into_iter().map(|(mode, title, hint)| {
                let row = choice_row(
                    SharedString::from(format!("log-mode-{title}")),
                    rec.mode == mode,
                    title,
                    hint,
                    lt,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    log_prefs::change(&this.backend, cx, |p| p.mode = mode)
                }));
                v_flex()
                    .child(row)
                    .when(mode == RecordMode::Engine && rec.mode == mode, |b| {
                        b.child(self.engine_limits(rec, lt, cx))
                    })
            }))
            .child(
                div()
                    .border_t_1()
                    .border_color(colors.border)
                    .py(px(6.))
                    .child(field_row("Sample rate", rates_menu, true, false, lt)),
            )
    }
}

impl LogView {
    /// Under "When the engine runs": when the engine counts as running and
    /// as stopped, and whether it is running now.
    fn engine_limits(&self, rec: LogPrefs, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let (on, off) = log_prefs::engine_pickers("log", rec, &self.backend, lt);
        let (dot, state) = match (self.connected(cx), self.engine_on) {
            (false, _) => (colors.faint, "Not connected".to_string()),
            (true, true) => (colors.ok, "The engine is running".to_string()),
            (true, false) => (
                colors.faint,
                format!(
                    "The engine is stopped (under {} rpm)",
                    rec.key_on_rpm.round()
                ),
            ),
        };
        // In line with the choice's text, past its radio.
        v_flex()
            .pl(px(28.))
            .pb(px(6.))
            .child(field_row("Running above", on, true, false, lt))
            .child(field_row("Stopped after", off, true, false, lt))
            .child(
                h_flex()
                    .px(px(16.))
                    .pt(px(4.))
                    .gap(px(8.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(crate::ui::dot(dot))
                    .child(state),
            )
    }
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        if let Some((timeline, _)) = &self.opened {
            return timeline.clone().into_any_element();
        }
        let subtitle = match &self.status {
            Some(s) if s.is_recording => format!(
                "Recording to {}.",
                s.stream_path
                    .as_deref()
                    .and_then(|p| std::path::Path::new(p).file_name())
                    .map_or_else(|| "a new log".into(), |n| n.to_string_lossy().into_owned())
            ),
            _ => "Not logging. Each recording is saved as a log of its own.".to_string(),
        };
        // Scrolls when the columns stack in a narrow pane.
        self.scroll.apply(window);
        let page = v_flex()
            .w_full()
            .px(px(20.))
            .py(px(18.))
            .items_center()
            .child(
            v_flex()
                .w_full()
                .max_w(px(1160.))
                .gap(px(20.))
                .pb(px(24.))
                .child(page_heading("Log", subtitle, &lt))
                // The tiles line up with the columns below (two over the
                // logs, one over Recording); narrower, everything wraps.
                .child(
                    columns()
                        .items_stretch()
                        .child(
                            left_column()
                                .flex()
                                .flex_wrap()
                                .items_stretch()
                                .gap(px(20.))
                                .child(tile_slot().relative().child(self.start_tile(&lt, cx)).child(
 crate::workspace::hints::spot(crate::workspace::hints::Spot::Record)))
                                .child(tile_slot().child(
                                    tile(
                                        "log-open",
                                        icon::OPEN,
                                        "Open a log file…",
                                        "A LibreTune log, CSV, MLG, MSL or STAG-300 OSC recording.",
                                        true,
                                        &lt,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_file(cx))),
                                )),
                        )
                        .child(right_column().flex().child({
                            let pair = self.last_two().is_some();
                            tile(
                                "log-compare",
                                icon::COMPARE,
                                "Compare two logs…",
                                if pair {
                                    "The newest over the one before it. Compare… in its bar picks another."
                                } else {
                                    "Before and after a change, one over the other. Needs two logs."
                                },
                                pair,
                                &lt,
                            )
                            .when(pair, |t| {
                                t.on_click(cx.listener(|this, _, _, cx| this.compare_last_two(cx)))
                            })
                        })),
                )
                .children(self.stag_panel(window, &lt, cx))
                .when_some(self.error.clone(), |p, e| p.child(note(e, &lt)))
                .child(
                    columns()
                        .items_start()
                        .child(left_column().child(self.recent(&lt, cx)))
                        .child(right_column().child(self.recording_panel(&lt, cx))),
                ),
        );
        crate::view_state::scroll_y("log-page", &self.scroll, page)
            .size_full()
            .bg(lt.colors.bg)
            .into_any_element()
    }
}

/// "Recent logs · 12 · 340 MB": how many logs and the room they take.
fn recent_title(count: usize, bytes: u64) -> String {
    match count {
        0 => "Recent logs".to_string(),
        n => format!("Recent logs · {n} · {}", size_label(bytes)),
    }
}

/// The page's two columns, side by side when there's room for both and
/// one above the other when not. Both rows use the same ones, so the
/// tiles line up with the panels below.
fn columns() -> Div {
    h_flex().w_full().flex_wrap().gap(px(20.))
}

/// The logs' column: takes three quarters of the room to spare.
fn left_column() -> Div {
    div()
        .flex_grow(3.)
        .flex_shrink(1.)
        .flex_basis(px(460.))
        .min_w_0()
}

/// Recording's column. Alone on its line it takes the whole width (a grow
/// under 1 would only take that share of it).
fn right_column() -> Div {
    div()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(340.))
        .min_w_0()
}

/// A start tile's place in the left column: two side by side, or one
/// per line when narrow.
fn tile_slot() -> Div {
    div()
        .flex()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(220.))
        .min_w_0()
}

/// When a log was last written: "Today 14.02", "Yesterday 18.15",
/// "12 Dec 16.20", or with the year when it isn't this one.
fn when_label(modified: SystemTime, now: SystemTime) -> String {
    use chrono::{DateTime, Datelike, Local};
    let at: DateTime<Local> = modified.into();
    let today: DateTime<Local> = now.into();
    let time = at.format("%H.%M");
    let days = today
        .date_naive()
        .signed_duration_since(at.date_naive())
        .num_days();
    match days {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        _ if at.year() == today.year() => format!("{} {time}", at.format("%-d %b")),
        _ => format!("{} {time}", at.format("%-d %b %Y")),
    }
}

/// A log's length: "04:00", "1:02:03"; "—" when the file doesn't say.
fn length_label(length: Option<Duration>) -> String {
    let Some(length) = length else {
        return "—".into();
    };
    let secs = length.as_secs();
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// A file's size: "820 KB", "6.3 MB", "41 MB".
fn size_label(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    let b = bytes as f64;
    if b < KB * KB {
        format!("{:.0} KB", (b / KB).max(1.0))
    } else if b < 10.0 * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else if b < KB * KB * KB {
        format!("{:.0} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::{length_label, recent_title, size_label, when_label};
    use chrono::{Local, TimeZone};
    use std::time::{Duration, SystemTime};

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> SystemTime {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().into()
    }

    #[test]
    fn a_log_says_when_how_long_and_how_big_in_few_characters() {
        let now = at(2026, 12, 16, 20, 0);
        assert_eq!(when_label(at(2026, 12, 16, 14, 2), now), "Today 14.02");
        assert_eq!(when_label(at(2026, 12, 15, 18, 15), now), "Yesterday 18.15");
        assert_eq!(when_label(at(2026, 12, 12, 16, 20), now), "12 Dec 16.20");
        assert_eq!(when_label(at(2025, 3, 2, 9, 5), now), "2 Mar 2025 09.05");

        assert_eq!(length_label(Some(Duration::from_secs(240))), "04:00");
        assert_eq!(length_label(Some(Duration::from_secs(3723))), "1:02:03");
        assert_eq!(length_label(None), "—");

        assert_eq!(size_label(200), "1 KB");
        assert_eq!(size_label(820_000), "820 KB");
        assert_eq!(size_label(6_300_000), "6.3 MB");
        assert_eq!(size_label(41_000_000), "41 MB");
        assert_eq!(size_label(2_500_000_000), "2.5 GB");
    }

    #[test]
    fn the_logs_header_says_how_many_and_how_much_room() {
        assert_eq!(recent_title(0, 0), "Recent logs");
        assert_eq!(recent_title(12, 340_000_000), "Recent logs · 12 · 340 MB");
    }
}
