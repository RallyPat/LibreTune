//! Tools › Tooth Logger, Composite Logger and Trigger Scope: the Trigger
//! tab. One switch picks among the loggers the ECU's definition declares;
//! Capture records the trigger for a set time and saves it as CSV beside
//! the logs. Each logger keeps its last capture, which comes back when the
//! tab does.
//!
//! What is drawn depends on the logger's kind ([`Kind`]): a tooth logger
//! as a bar per tooth with the engine speed each one gives, a composite
//! logger as its levels over time, a scope as its voltages. The side panel
//! reads the capture: [`tooth::summarise`] finds the missing-tooth gaps,
//! the revolutions and the odd teeth.
//!
//! Over the legacy protocol (no CRC) a capture is refused above 1 500 rpm:
//! the backend's blocking transmit stalls the loop that times the spark.
//! The page says so before Capture is pressed, from the live rpm.

#[cfg(debug_assertions)]
mod debug;
mod panel;
mod plot;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::tooth_logger::LoggerRecord;
use libretune_core::diagnostics::capture::{
    composite_summary, Capture, CompositeSummary, Kind, Record,
};
use libretune_core::diagnostics::tooth::{self, ToothSummary, Wheel};
use libretune_core::ini::diagnostic_logger::DiagnosticLogger;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, fold_side, number_field, page_heading, pill, segmented, side_toggle, tag, text_field,
    tool_button, toolbar_divider, warn_note, SideColumn, SideDrag, SideFold, Tone,
};

/// How the tab was left (`ViewState.trigger`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTrigger {
    /// The logger shown, by its INI name.
    pub logger: Option<String>,
    pub seconds: Option<u32>,
    /// The wheel as typed (`36-1`), when it isn't the tune's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheel: Option<String>,
    /// Each logger's last capture.
    pub captures: BTreeMap<String, SavedShot>,
    /// Lanes switched off, by field name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// The side panel.
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedShot {
    pub path: PathBuf,
    /// The part on screen (x from, to).
    pub window: (f64, f64),
}

const DEFAULT_SECONDS: u32 = 10;
const LONGEST_SECONDS: u32 = 600;

/// One logger's capture: what came in, and how it is being looked at.
pub(crate) struct Shot {
    records: Vec<Record>,
    capture: Capture,
    tooth: Option<ToothSummary>,
    composite: Option<CompositeSummary>,
    /// Where it was saved (none while it is being taken).
    path: Option<PathBuf>,
    /// What the backend said when it ended ("stopped at the 10s limit").
    note: Option<String>,
    window: (f64, f64),
    cursor: Option<f64>,
    /// Records came in since the capture was last laid out.
    dirty: bool,
    /// While capturing: the window keeps the newest in view.
    follow: bool,
    /// The odd tooth gone to with ‹ ›, by its place in the odd list.
    odd_at: Option<usize>,
}

impl Shot {
    fn new(records: Vec<Record>) -> Self {
        Self {
            records,
            capture: Capture::default(),
            tooth: None,
            composite: None,
            path: None,
            note: None,
            window: (0.0, 1.0),
            cursor: None,
            dirty: true,
            follow: false,
            odd_at: None,
        }
    }

    /// Lay the records out again, and read them, for `logger`.
    fn lay_out(&mut self, logger: &DiagnosticLogger, wheel: Option<Wheel>) {
        self.capture = Capture::of(logger, &self.records);
        let kind = Kind::of(logger);
        self.tooth = (kind == Kind::Tooth).then(|| tooth::summarise(&self.capture.tooth_us, wheel));
        self.composite = (kind == Kind::Composite).then(|| composite_summary(&self.capture));
        self.dirty = false;
        let whole = self.capture.extent();
        if self.follow {
            let span = (self.window.1 - self.window.0).max(1e-9);
            let span = span.min(whole.1 - whole.0).max(follow_span(&self.capture));
            self.window = (whole.1 - span, whole.1);
        } else {
            self.window = libretune_core::datalog::view::keep_inside(self.window, whole);
        }
    }
}

/// While a capture runs, the newest this much of it shows: a few
/// revolutions at idle (ms), or samples.
fn follow_span(capture: &Capture) -> f64 {
    if capture.timed {
        250.0
    } else {
        2000.0
    }
}

/// A capture being taken.
struct Running {
    logger: String,
    started: Instant,
    seconds: u32,
    stopping: bool,
}

/// What a press in the lanes or the strip above them is dragging.
#[derive(Clone, Copy)]
enum Press {
    /// The window in the strip, held `grab` from its start.
    Overview { grab: f64 },
    /// One end of the window (its start when `start`), by its grip.
    Grip { start: bool },
    /// The lanes, dragged sideways from `x` with the window as it was.
    Lanes { x: Pixels, window: (f64, f64) },
    /// The side panel's edge.
    Side(SideDrag),
}

pub struct TriggerView {
    backend: BackendHandle,
    /// `None` until the definition's loggers are known.
    loggers: Option<Vec<DiagnosticLogger>>,
    /// The logger shown, by name.
    chosen: Option<String>,
    /// A kind asked for (Tools › Composite Logger) before the list came.
    want_kind: Option<Kind>,
    shots: HashMap<String, Shot>,
    seconds: Option<Entity<InputState>>,
    wheel: Option<Entity<InputState>>,
    /// The wheel the tune sets, if it does.
    tune_wheel: Option<Wheel>,
    /// What a restored tab had: typed in when the fields are made.
    saved: Option<SavedTrigger>,
    /// The highest rpm a capture may start at on this link (legacy only).
    limit: Option<f64>,
    rpm: Option<f64>,
    running: Option<Running>,
    /// Redraws the progress while a capture runs.
    ticker: Option<Task<()>>,
    problem: Option<String>,
    hidden: HashSet<String>,
    plot: Rc<Cell<Option<Bounds<Pixels>>>>,
    overview: Rc<Cell<Option<Bounds<Pixels>>>>,
    press: Option<Press>,
    /// The panel beside the capture: shown or hidden, its width (saved).
    side: SideColumn,
    /// It sliding in or out (the overview strip's end with it).
    side_fold: SideFold,
    /// Debug builds: the rpm the page is told, in place of the live one.
    debug_rpm: Option<f64>,
    _subs: Vec<Subscription>,
}

impl TriggerView {
    pub fn new(
        backend: BackendHandle,
        saved: Option<SavedTrigger>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            backend,
            loggers: None,
            chosen: saved.as_ref().and_then(|s| s.logger.clone()),
            want_kind: None,
            shots: HashMap::new(),
            seconds: None,
            wheel: None,
            tune_wheel: None,
            hidden: saved
                .as_ref()
                .map(|s| s.hidden.iter().cloned().collect())
                .unwrap_or_default(),
            side: saved
                .as_ref()
                .map(|s| s.side.restored())
                .unwrap_or_default(),
            side_fold: SideFold::default(),
            saved,
            limit: None,
            rpm: None,
            running: None,
            ticker: None,
            problem: None,
            plot: Rc::default(),
            overview: Rc::default(),
            press: None,
            debug_rpm: None,
            _subs: Vec::new(),
        };
        view.load(cx);
        view
    }

    /// The definition's loggers, the tune's wheel and the link's limit;
    /// then the captures the tab had.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let loggers = b.list_diagnostic_loggers().await.unwrap_or_default();
            let wheel = b.crank_wheel().await;
            let limit = b.capture_rpm_limit().await;
            (loggers, wheel, limit)
        });
        cx.spawn(async move |this, cx| {
            let Ok((loggers, wheel, limit)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.tune_wheel = wheel.map(|(teeth, missing)| Wheel { teeth, missing });
                this.limit = limit;
                this.loggers = Some(loggers);
                if let Some(kind) = this.want_kind.take() {
                    this.show_kind(kind, cx);
                }
                if this.logger().is_none() {
                    this.chosen = this
                        .loggers
                        .as_ref()
                        .and_then(|l| l.first())
                        .map(|l| l.name.clone());
                }
                this.restore_captures(cx);
                #[cfg(debug_assertions)]
                this.debug_capture(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The link or the tune changed: ask again what limits a capture,
    /// and which wheel the tune sets.
    pub fn link_changed(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { (b.crank_wheel().await, b.capture_rpm_limit().await) });
        cx.spawn(async move |this, cx| {
            if let Ok((wheel, limit)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.limit = limit;
                    let wheel = wheel.map(|(teeth, missing)| Wheel { teeth, missing });
                    if wheel != this.tune_wheel {
                        this.tune_wheel = wheel;
                        this.relayout(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let rpm = self.debug_rpm.or(values.get("rpm").copied());
        let refused = |rpm: Option<f64>| self.refused_with(rpm).is_some();
        if refused(rpm) != refused(self.rpm) {
            cx.notify();
        }
        self.rpm = rpm;
    }

    /// Tools › Tooth Logger, Composite Logger, Trigger Scope: the first
    /// logger of that kind.
    pub fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(loggers) = &self.loggers else {
            self.want_kind = Some(kind);
            return;
        };
        if let Some(l) = loggers.iter().find(|l| Kind::of(l) == kind) {
            self.chosen = Some(l.name.clone());
            cx.notify();
        }
    }

    fn logger(&self) -> Option<&DiagnosticLogger> {
        let name = self.chosen.as_ref()?;
        self.loggers.as_ref()?.iter().find(|l| &l.name == name)
    }

    fn shot(&self) -> Option<&Shot> {
        self.shots.get(self.chosen.as_ref()?)
    }

    fn shot_mut(&mut self) -> Option<&mut Shot> {
        self.shots.get_mut(self.chosen.as_ref()?)
    }

    fn pick(&mut self, name: String, cx: &mut Context<Self>) {
        self.chosen = Some(name);
        self.problem = None;
        cx.notify();
    }

    /// The wheel to read the teeth by: as typed, else the tune's.
    fn wheel_now(&self, cx: &App) -> Option<Wheel> {
        let typed = self.wheel.as_ref().map(|w| w.read(cx).value().to_string());
        match typed.as_deref().map(str::trim) {
            Some(t) if !t.is_empty() => parse_wheel(t),
            _ => self.tune_wheel,
        }
    }

    fn seconds_now(&self, cx: &App) -> u32 {
        self.seconds
            .as_ref()
            .and_then(|s| s.read(cx).value().trim().parse::<u32>().ok())
            .unwrap_or(DEFAULT_SECONDS)
            .clamp(1, LONGEST_SECONDS)
    }

    /// The live rpm a capture would be refused at, on this link.
    fn refused_with(&self, rpm: Option<f64>) -> Option<f64> {
        let (limit, rpm) = (self.limit?, rpm?);
        (rpm > limit).then_some(rpm)
    }

    // ---- capturing ------------------------------------------------------

    fn capture(&mut self, cx: &mut Context<Self>) {
        let Some(logger) = self.logger().cloned() else {
            return;
        };
        if self.running.is_some() {
            return;
        }
        let seconds = self.seconds_now(cx);
        self.problem = None;
        let mut shot = Shot::new(Vec::new());
        shot.follow = true;
        self.shots.insert(logger.name.clone(), shot);
        self.running = Some(Running {
            logger: logger.name.clone(),
            started: Instant::now(),
            seconds,
            stopping: false,
        });
        let name = logger.name.clone();
        let run = self.backend.run(move |b| async move {
            b.start_tooth_capture(Some(name), Some(u64::from(seconds)))
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = run.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| this.captured(result, cx));
        })
        .detach();
        // Redraw the progress and lay out what came in, 4 times a second.
        self.ticker = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let Ok(()) = this.update(cx, |this, cx| this.tick(cx)) else {
                return;
            };
        }));
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let wheel = self.wheel_now(cx);
        if let Some(r) = &self.running {
            let name = r.logger.clone();
            let logger = self
                .loggers
                .as_ref()
                .and_then(|l| l.iter().find(|l| l.name == name))
                .cloned();
            if let (Some(logger), Some(shot)) = (logger, self.shots.get_mut(&name)) {
                if shot.dirty {
                    shot.lay_out(&logger, wheel);
                }
            }
        }
        cx.notify();
    }

    /// Records from the capture running: kept, laid out at the next tick.
    pub fn add_records(&mut self, records: Vec<LoggerRecord>) {
        let Some(name) = self.running.as_ref().map(|r| r.logger.clone()) else {
            return;
        };
        if let Some(shot) = self.shots.get_mut(&name) {
            shot.records.extend(records.into_iter().map(|r| r.fields));
            shot.dirty = true;
        }
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.running {
            r.stopping = true;
        }
        // Runs at once; the capture's own task reports the end.
        drop(self.backend.run(|b| async move { b.stop_tooth_capture() }));
        cx.notify();
    }

    /// The capture ended: lay it out, then save it.
    fn captured(
        &mut self,
        result: Result<libretune_backend::tooth_logger::CaptureStatus, String>,
        cx: &mut Context<Self>,
    ) {
        self.ticker = None;
        #[cfg(debug_assertions)]
        eprintln!("[trigger] capture ended: {result:?}");
        let Some(running) = self.running.take() else {
            return;
        };
        let name = running.logger;
        let wheel = self.wheel_now(cx);
        let logger = self
            .loggers
            .as_ref()
            .and_then(|l| l.iter().find(|l| l.name == name))
            .cloned();
        // The records come as events; give the last batch a moment.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(shot) = this.shots.get_mut(&name) else {
                    return;
                };
                shot.follow = false;
                match &result {
                    Ok(status) => shot.note = status.note.clone(),
                    Err(e) => this.problem = Some(friendly(e)),
                }
                let Some(shot) = this.shots.get_mut(&name) else {
                    return;
                };
                if let Some(logger) = &logger {
                    shot.lay_out(logger, wheel);
                    shot.window = first_window(&shot.capture);
                }
                if shot.records.is_empty() {
                    this.shots.remove(&name);
                    if let Ok(status) = &result {
                        this.problem = Some(nothing_captured(status));
                    }
                    cx.notify();
                    return;
                }
                let records: Vec<LoggerRecord> = shot
                    .records
                    .iter()
                    .enumerate()
                    .map(|(i, fields)| LoggerRecord {
                        index: i as u64,
                        fields: fields.clone(),
                    })
                    .collect();
                let save_name = name.clone();
                let save = this.backend.run(move |b| async move {
                    b.save_diagnostic_capture(save_name, records)
                        .await
                        .map_err(|e| e.to_string())
                });
                let name = name.clone();
                cx.spawn(async move |this, cx| {
                    let saved = save.await.and_then(|r| r);
                    let _ = this.update(cx, |this, cx| {
                        match saved {
                            Ok(path) => {
                                if let Some(shot) = this.shots.get_mut(&name) {
                                    shot.path = Some(path);
                                }
                            }
                            Err(e) => this.problem = Some(e),
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Read back the captures a restored tab had.
    fn restore_captures(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = self.saved.clone() else {
            return;
        };
        for (name, s) in saved.captures {
            if !s.path.exists() {
                continue;
            }
            self.open_capture(name, s.path, Some(s.window), cx);
        }
    }

    /// Show a capture file as `logger`'s.
    pub fn open_capture(
        &mut self,
        logger: String,
        path: PathBuf,
        window: Option<(f64, f64)>,
        cx: &mut Context<Self>,
    ) {
        let (name, file) = (logger.clone(), path.clone());
        let read = self.backend.run(move |b| async move {
            b.read_diagnostic_capture(name, file)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let records = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let records = match records {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("[trigger] {e}");
                        return;
                    }
                };
                let Some(def) = this
                    .loggers
                    .as_ref()
                    .and_then(|l| l.iter().find(|l| l.name == logger))
                    .cloned()
                else {
                    return;
                };
                let wheel = this.wheel_now(cx);
                let mut shot = Shot::new(records.into_iter().map(|r| r.fields).collect());
                shot.lay_out(&def, wheel);
                shot.window = window
                    .map(|w| libretune_core::datalog::view::keep_inside(w, shot.capture.extent()))
                    .unwrap_or_else(|| first_window(&shot.capture));
                shot.path = Some(path);
                this.shots.insert(logger, shot);
                cx.notify();
            });
        })
        .detach();
    }

    /// The wheel was typed: read the tooth logs by it.
    fn relayout(&mut self, cx: &mut Context<Self>) {
        let wheel = self.wheel_now(cx);
        let loggers = self.loggers.clone().unwrap_or_default();
        for (name, shot) in &mut self.shots {
            if let Some(l) = loggers.iter().find(|l| &l.name == name) {
                let window = shot.window;
                shot.lay_out(l, wheel);
                shot.window = window;
            }
        }
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.shot().and_then(|s| s.path.clone()) else {
            return;
        };
        let name = from
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "capture.csv".into());
        let dir = dirs::document_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = picked.await else {
                return;
            };
            let copied = std::fs::copy(&from, &to).map(|_| ());
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = copied {
                    this.problem = Some(format!("Couldn't save {}: {e}", to.display()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// How the tab is, to save.
    /// Whether a capture is running (the tab's busy badge).
    pub fn capturing(&self) -> bool {
        self.running.is_some()
    }

    pub fn saved_state(&self, cx: &App) -> SavedTrigger {
        let typed = self
            .wheel
            .as_ref()
            .map(|w| w.read(cx).value().trim().to_string())
            .filter(|t| !t.is_empty() && parse_wheel(t) != self.tune_wheel);
        SavedTrigger {
            logger: self.chosen.clone(),
            seconds: Some(self.seconds_now(cx)),
            wheel: typed.or_else(|| {
                self.saved
                    .as_ref()
                    .and_then(|s| s.wheel.clone())
                    .filter(|_| self.wheel.is_none())
            }),
            captures: self
                .shots
                .iter()
                .filter_map(|(name, s)| {
                    Some((
                        name.clone(),
                        SavedShot {
                            path: s.path.clone()?,
                            window: s.window,
                        },
                    ))
                })
                .chain(
                    // Captures not read back yet stay as they were.
                    self.saved
                        .iter()
                        .flat_map(|s| s.captures.clone())
                        .filter(|(name, _)| !self.shots.contains_key(name)),
                )
                .collect(),
            hidden: {
                let mut h: Vec<_> = self.hidden.iter().cloned().collect();
                h.sort();
                h
            },
            side: self.side,
        }
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.seconds.is_none() {
            let secs = self
                .saved
                .as_ref()
                .and_then(|s| s.seconds)
                .unwrap_or(DEFAULT_SECONDS);
            let input = cx.new(|cx| InputState::new(window, cx).default_value(secs.to_string()));
            self.seconds = Some(input);
        }
        if self.wheel.is_none() && self.loggers.is_some() {
            let typed = self.saved.as_ref().and_then(|s| s.wheel.clone());
            let text = typed
                .or_else(|| self.tune_wheel.map(wheel_text))
                .unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("36-1")
                    .default_value(text)
            });
            self._subs
                .push(cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        this.relayout(cx);
                    }
                }));
            self.wheel = Some(input);
        }
    }

    /// Debug builds: `LIBRETUNE_DEBUG_TRIGGER=tooth|composite|scope` shows a
    /// made-up capture of that kind, for screenshots; `,refuse=3210` has
    /// the link refuse a capture at that rpm, `,running` shows one running,
    /// `,jumbled` a short one read out of order, `,capture` presses Capture.
    #[cfg(debug_assertions)]
    fn debug_capture(&mut self, cx: &mut Context<Self>) {
        let Ok(spec) = std::env::var("LIBRETUNE_DEBUG_TRIGGER") else {
            return;
        };
        let mut parts = spec.split(',');
        let kind = match parts.next() {
            Some("composite") => Kind::Composite,
            Some("scope") => Kind::Scope,
            _ => Kind::Tooth,
        };
        let mut running = false;
        let mut press = false;
        let mut jumbled = false;
        for p in parts {
            jumbled |= p == "jumbled";
            press |= p == "capture";
            if let Some(rpm) = p.strip_prefix("refuse=") {
                self.limit = Some(1500.0);
                self.debug_rpm = rpm.parse().ok();
            }
            running |= p == "running";
        }
        self.show_kind(kind, cx);
        let Some(logger) = self.logger().cloned() else {
            eprintln!("[trigger] this definition has no {kind:?} logger");
            return;
        };
        if press {
            // As if Capture were pressed, 3 s in (the link is up by then).
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |this, cx| this.capture(cx));
            })
            .detach();
            return;
        }
        if self.debug_rpm.is_some() {
            return;
        }
        let mut records = debug::records(&logger, kind);
        if jumbled {
            // A short capture whose second buffer came back first.
            records.truncate(36);
            records.rotate_left(18);
        }
        let wheel = self.wheel_now(cx).or(Some(Wheel {
            teeth: 36,
            missing: 1,
        }));
        let mut shot = Shot::new(records);
        shot.lay_out(&logger, wheel);
        let whole = shot.capture.extent();
        shot.window = match kind {
            Kind::Tooth => (whole.0, whole.0 + (whole.1 - whole.0) * 0.06),
            Kind::Composite => (whole.0, whole.0 + 160.0),
            Kind::Scope => (whole.0, whole.0 + 600.0),
        };
        if jumbled {
            shot.window = whole;
        }
        if running {
            shot.follow = true;
            self.running = Some(Running {
                logger: logger.name.clone(),
                started: Instant::now() - Duration::from_millis(3200),
                seconds: 5,
                stopping: false,
            });
        } else {
            shot.path = Some(PathBuf::from(format!(
                "{} 2026-12-17 14.02.11.csv",
                logger.label
            )));
        }
        let (a, b) = shot.window;
        shot.cursor = Some(a + (b - a) * 0.62);
        self.shots.insert(logger.name.clone(), shot);
        if kind == Kind::Tooth && !running {
            self.step_odd(1, cx);
        }
    }

    // ---- the page ---------------------------------------------------------

    fn toolbar(&self, window: &Window, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let loggers = self.loggers.clone().unwrap_or_default();
        let kind = self.logger().map(Kind::of);
        let refused = self.refused_with(self.rpm);
        let choices: Vec<(SharedString, usize)> = loggers
            .iter()
            .enumerate()
            .map(|(i, l)| (SharedString::from(l.label.clone()), i))
            .collect();
        let icons: Vec<&'static str> = loggers.iter().map(|l| kind_icon(Kind::of(l))).collect();
        let current = self
            .chosen
            .as_ref()
            .and_then(|c| loggers.iter().position(|l| &l.name == c))
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let names: Vec<String> = loggers.iter().map(|l| l.name.clone()).collect();
        let field_label = |s: &'static str| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .whitespace_nowrap()
                .child(s)
        };
        let focused = |i: &Option<Entity<InputState>>| {
            i.as_ref()
                .is_some_and(|i| i.read(cx).focus_handle(cx).is_focused(window))
        };
        let wheel_from_tune = self.tune_wheel.is_some() && self.wheel_now(cx) == self.tune_wheel;
        let running = self.running.as_ref();
        h_flex()
            .min_h(px(52.))
            .flex_shrink_0()
            .flex_wrap()
            .px(px(12.))
            .py(px(8.))
            .gap(px(10.))
            .bg(colors.panel)
            .border_b_1()
            .border_color(colors.border)
            .when(loggers.len() > 1, |t| {
                t.child(
                    segmented("trigger-logger", choices, current, lt, move |i, cx| {
                        if let Some(name) = names.get(i).cloned() {
                            let _ = this.update(cx, |t, cx| t.pick(name, cx));
                        }
                    })
                    .icons(&icons),
                )
                .child(toolbar_divider(lt))
            })
            .when(loggers.len() == 1, |t| {
                t.child(
                    div()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::MEDIUM)
                        .child(loggers[0].label.clone()),
                )
                .child(toolbar_divider(lt))
            })
            .map(|t| match running {
                Some(r) => {
                    let done = r.started.elapsed().as_secs_f64().min(f64::from(r.seconds));
                    t.child(
                        Button::new("trigger-stop")
                            .danger()
                            .icon(gpui_kit::component::Icon::empty().path(icon::STOP))
                            .label(if r.stopping { "Stopping…" } else { "Stop" })
                            .disabled(r.stopping)
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                    )
                    .child(
                        pill(
                            colors.danger,
                            format!("Capturing {done:.1} of {} s", r.seconds),
                            false,
                            lt,
                        )
                        .font_family(text::NUM_FONT),
                    )
                }
                None => t.child(
                    Button::new("trigger-capture")
                        .primary()
                        .icon(gpui_kit::component::Icon::empty().path(icon::RECORD))
                        .label("Capture")
                        .disabled(refused.is_some() || self.logger().is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.capture(cx))),
                ),
            })
            .child(field_label("for"))
            .children(self.seconds.as_ref().map(|s| {
                div()
                    .w(px(84.))
                    .child(number_field(s, "s", focused(&self.seconds), lt))
            }))
            .when(kind == Some(Kind::Tooth), |t| {
                t.child(field_label("Teeth per rev"))
                    .children(self.wheel.as_ref().map(|w| {
                        div()
                            .w(px(96.))
                            .child(text_field(w, focused(&self.wheel), lt))
                    }))
                    .when(wheel_from_tune, |t| {
                        t.child(tag("from the tune", Tone::Neutral, lt))
                    })
            })
            .child(div().flex_1())
            .children(self.shot().and_then(|s| s.path.as_ref()).map(|p| {
                h_flex()
                    .gap(px(8.))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(colors.border)
                    .text_size(lt.text(text::SMALL))
                    .whitespace_nowrap()
                    .child(
                        div().font_family(text::NUM_FONT).child(
                            p.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default(),
                        ),
                    )
                    .child(div().text_color(colors.faint).child("saved"))
            }))
            .child(
                tool_button("trigger-export", icon::DOWNLOAD, "Export…")
                    .disabled(self.shot().and_then(|s| s.path.as_ref()).is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
            )
            .child(toolbar_divider(lt))
            .child(
                side_toggle("trigger-side-toggle", self.side.open).on_click(cx.listener(
                    |this, _, _, cx| {
                        fold_side(
                            &mut this.side,
                            &mut this.side_fold,
                            |v: &mut Self| &mut v.side_fold,
                            cx,
                        )
                    },
                )),
            )
    }

    /// Above the capture: why Capture can't start, or what went wrong.
    fn notes(&self, lt: &Lt) -> Option<AnyElement> {
        if let Some(rpm) = self.refused_with(self.rpm) {
            return Some(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .flex_shrink_0()
                    .child(warn_note(
                        format!(
                            "Capture waits until the engine is below {} rpm. It's at {} now. \
                             This connection doesn't use the CRC protocol: on it, each read holds \
                             up the ECU for about 45 ms, and the ECU times the spark in that same \
                             loop, so a running engine misfires. Reconnect with the CRC protocol \
                             to capture at any speed, or capture while cranking or at idle.",
                            group(self.limit.unwrap_or(1500.0)),
                            group(rpm)
                        ),
                        lt,
                    ))
                    .into_any_element(),
            );
        }
        let text = self.problem.clone().or_else(|| {
            self.shot()
                .filter(|_| self.running.is_none())
                .and_then(|s| s.note.clone())
                .filter(|n| !n.starts_with("stopped at the"))
                .map(|n| format!("The capture ended early: {n}."))
        })?;
        Some(
            div()
                .px(px(12.))
                .py(px(10.))
                .flex_shrink_0()
                .child(warn_note(text, lt))
                .into_any_element(),
        )
    }

    fn empty_page(&self, lt: &Lt) -> AnyElement {
        let (title, body) = match (&self.loggers, self.logger()) {
            (None, _) => ("Trigger", "Reading the ECU's loggers…".to_string()),
            (Some(l), _) if l.is_empty() => (
                "Trigger",
                "This ECU's definition declares no trigger loggers.".to_string(),
            ),
            (Some(_), Some(logger)) => (
                "No capture yet",
                match Kind::of(logger) {
                    Kind::Tooth => "Capture records each tooth's time for as long as you set. Crank the engine or let it idle: the logger works the ECU hard, so a capture is best taken at low speed.",
                    Kind::Composite => "Capture records the crank and cam inputs and sync, edge by edge. Crank the engine or let it idle.",
                    Kind::Scope => "Capture samples the trigger inputs' voltages. Crank the engine or let it idle.",
                }
                .to_string(),
            ),
            (Some(_), None) => ("Trigger", String::new()),
        };
        v_flex()
            .flex_1()
            .px(px(20.))
            .py(px(18.))
            .gap(px(12.))
            .max_w(px(640.))
            .child(page_heading(title, body, lt))
            .into_any_element()
    }
}

impl Render for TriggerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        let lt = Lt::get(cx).clone();
        let body = match (self.logger().cloned(), self.shot().is_some()) {
            (Some(logger), true) => self.capture_page(&logger, &lt, cx),
            _ => self.empty_page(&lt),
        };
        v_flex()
            .size_full()
            .bg(lt.colors.bg)
            .child(self.toolbar(window, &lt, cx))
            .children(self.notes(&lt))
            .child(body)
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| this.drag(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.press = None;
                    cx.notify();
                }),
            )
    }
}

/// `36-1` (or `36 − 1`, or `24`) as a wheel.
pub(crate) fn parse_wheel(text: &str) -> Option<Wheel> {
    let text = text.replace('−', "-");
    let mut parts = text.split('-').map(str::trim);
    let teeth: u32 = parts.next()?.parse().ok()?;
    let missing: u32 = match parts.next() {
        Some(m) => m.parse().ok()?,
        None => 0,
    };
    (teeth > 0 && missing < teeth && parts.next().is_none()).then_some(Wheel { teeth, missing })
}

fn wheel_text(w: Wheel) -> String {
    if w.missing == 0 {
        w.teeth.to_string()
    } else {
        format!("{}-{}", w.teeth, w.missing)
    }
}

fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Tooth => icon::TOOTH_LOG,
        Kind::Composite => icon::COMPOSITE_LOG,
        Kind::Scope => icon::SCOPE_LOG,
    }
}

/// A whole number with thin groups: 3 210.
pub(crate) fn group(v: f64) -> String {
    let s = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    if v < -0.5 {
        format!("−{out}")
    } else {
        out
    }
}

/// What a capture first shows: a few revolutions, not seconds of them
/// drawn into a solid block. About three revolutions of teeth, two of
/// composite edges (160), or 600 scope samples.
fn first_window(c: &Capture) -> (f64, f64) {
    let whole = c.extent();
    let records = if !c.tooth_us.is_empty() {
        110
    } else if c.timed {
        160
    } else {
        600
    };
    match c.x.get(records) {
        Some(&end) if c.x.len() > records * 2 => (whole.0, end),
        _ => whole,
    }
}

/// A capture that came back empty, said for the page.
fn nothing_captured(status: &libretune_backend::tooth_logger::CaptureStatus) -> String {
    let reads = match status.reads {
        0 => "The ECU was never read".to_string(),
        1 => "The one read came back empty".to_string(),
        n => format!("All {n} reads came back empty"),
    };
    let why = status
        .note
        .as_deref()
        .filter(|n| !n.starts_with("stopped at the"))
        .map(|n| format!(" ({n})"))
        .unwrap_or_default();
    format!(
        "Nothing was captured. {reads}{why}. The logger records only while the \
         crank turns: crank the engine or let it idle, then capture again."
    )
}

/// The backend's refusal, said for the page.
fn friendly(e: &str) -> String {
    if e.starts_with("Refusing to start the tooth logger") {
        "The engine went over the speed limit for this connection as the capture started. \
         Capture while cranking or at idle, or reconnect with the CRC protocol."
            .into()
    } else if e == "Not connected to ECU" {
        "Connect to the ECU to capture.".into()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{group, nothing_captured, parse_wheel, wheel_text, SavedShot, SavedTrigger, Wheel};
    use libretune_backend::tooth_logger::CaptureStatus;

    #[test]
    fn an_empty_capture_says_why() {
        let status = |reads, note: &str| CaptureStatus {
            logger: "tooth".into(),
            records: 0,
            reads,
            empty_reads: reads,
            running: false,
            note: Some(note.into()),
        };
        let said = nothing_captured(&status(41, "stopped at the 10s limit"));
        assert!(said.starts_with("Nothing was captured. All 41 reads came back empty. The logger"));
        let said = nothing_captured(&status(3, "read failed after 3 reads: timeout"));
        assert!(
            said.contains("empty (read failed after 3 reads: timeout). "),
            "{said}"
        );
    }

    #[test]
    fn a_wheel_is_typed_as_teeth_minus_missing() {
        let w = |t, m| {
            Some(Wheel {
                teeth: t,
                missing: m,
            })
        };
        assert_eq!(parse_wheel("36-1"), w(36, 1));
        assert_eq!(parse_wheel(" 60 − 2 "), w(60, 2));
        assert_eq!(parse_wheel("24"), w(24, 0));
        assert_eq!(parse_wheel("4-4"), None);
        assert_eq!(parse_wheel("36-1-1"), None);
        assert_eq!(parse_wheel("x"), None);
        assert_eq!(
            wheel_text(Wheel {
                teeth: 36,
                missing: 1
            }),
            "36-1"
        );
        assert_eq!(
            wheel_text(Wheel {
                teeth: 24,
                missing: 0
            }),
            "24"
        );
    }

    #[test]
    fn rpm_reads_in_thin_groups() {
        assert_eq!(group(3210.4), "3\u{2009}210");
        assert_eq!(group(852.0), "852");
        assert_eq!(group(1_234_567.0), "1\u{2009}234\u{2009}567");
    }

    #[test]
    fn a_saved_tab_round_trips() {
        let saved = SavedTrigger {
            logger: Some("tooth".into()),
            seconds: Some(20),
            wheel: Some("60-2".into()),
            captures: [(
                "tooth".to_string(),
                SavedShot {
                    path: "/logs/diagnostics/Tooth Logger 1.csv".into(),
                    window: (10.0, 250.0),
                },
            )]
            .into(),
            hidden: vec!["channel2".into()],
            side: crate::ui::SideColumn {
                open: false,
                width: 400.,
            },
        };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedTrigger>(&json).unwrap(), saved);
        assert_eq!(
            serde_json::from_str::<SavedTrigger>("{}").unwrap(),
            SavedTrigger::default()
        );
    }
}
