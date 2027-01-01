//! Tools › Warm-Up AutoTune: the warm-up enrichment curve, learnt while the
//! engine heats up. It runs on a recorded warm-up or watches the engine,
//! shows the curve in the tune and the one the engine asked for together,
//! with the time spent near each point, and writes the points picked. The
//! learning is core's (`autotune::warmup`) and the session the backend's;
//! this module shows them.
//!
//! Kept with the tab: its settings, and the log it was on (run again when
//! reopened: the same log and settings give the same changes).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::autotune_warmup::{WarmupInfo, WarmupRun};
use libretune_backend::curve_ops::CurveData;
use libretune_backend::data_logging::LogFile;
use libretune_core::autotune::warmup::{Outcome, Point as CurvePoint, Report, Settings};
use libretune_core::autotune::warmup::{ENOUGH_S, WARM_ERROR};
use libretune_core::display_units::UnitPrefs;
use libretune_core::{curve_plot, table_grid};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::log_picker::{log_popover, not_a_log};
use crate::look::Lt;
use crate::table_view::Shown;
use crate::theme::text;
use crate::ui::{
    button, dot_key, dots_plot, field_row, line_key, live_key, note, number_field, page_heading,
    primary_button, section_box, side_edge, side_toggle, stretch_strip, switch, warn_note,
    DotsPlot, LineLook, PlotLine, SideColumn, SideDrag, SideFold, Stretch,
};
use crate::units::Units;

/// How the tab was left (`ViewState.warmup`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWarmup {
    /// The settings, once changed; else the definition's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    /// The log it was on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<PathBuf>,
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

/// A typed setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    WarmFrom,
    Skip,
    MaxChange,
}

impl Field {
    const ALL: [Field; 3] = [Field::WarmFrom, Field::Skip, Field::MaxChange];

    /// As shown: the temperature in the user's unit.
    fn get(self, s: &Settings, temps: &Shown) -> f64 {
        match self {
            Field::WarmFrom => temps.value(s.warm_from),
            Field::Skip => s.skip_after_start_s,
            Field::MaxChange => s.max_change_pct,
        }
    }

    fn set(self, s: &mut Settings, v: f64, temps: &Shown) {
        match self {
            Field::WarmFrom => s.warm_from = temps.unvalue(v),
            Field::Skip => s.skip_after_start_s = v.clamp(0., 600.),
            Field::MaxChange => s.max_change_pct = v.clamp(1., 100.),
        }
    }
}

/// How often the engine's warm-up is read while watched.
const REFRESH: Duration = Duration::from_millis(500);
/// The side column's cards' gap from the main column.
const GAP: f32 = 24.0;
const PLOT_H: f32 = 300.0;

pub struct WarmupView {
    backend: BackendHandle,
    saved: SavedWarmup,
    info: Option<WarmupInfo>,
    run: Option<WarmupRun>,
    /// A log is being read, or watching is being started.
    working: bool,
    problem: Option<String>,
    /// What the last Apply did.
    done: Option<String>,
    /// Points not to be taken.
    left: HashSet<usize>,
    coolant: Option<f64>,
    logs: Rc<Vec<LogFile>>,
    inputs: Vec<(Field, Entity<InputState>)>,
    focused: HashSet<Field>,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    _subs: Vec<Subscription>,
}

impl WarmupView {
    pub fn new(backend: BackendHandle, saved: Option<SavedWarmup>, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            backend,
            saved: saved.unwrap_or_default(),
            info: None,
            run: None,
            working: false,
            problem: None,
            done: None,
            left: HashSet::new(),
            coolant: None,
            logs: Rc::new(Vec::new()),
            inputs: Vec::new(),
            focused: HashSet::new(),
            side_drag: None,
            side_fold: SideFold::default(),
            _subs: Vec::new(),
        };
        view.read_info(true, cx);
        view.read_logs(cx);
        // What the engine has taught it so far.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(REFRESH).await;
            if this
                .update(cx, |this, cx| {
                    if this.running() {
                        this.read_run(cx);
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        view
    }

    pub fn saved_state(&self) -> SavedWarmup {
        self.saved.clone()
    }

    /// Watching the engine.
    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.running)
    }

    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let channel = self
            .info
            .as_ref()
            .and_then(|i| i.curve.as_ref())
            .and_then(|c| c.x_output_channel.as_deref());
        let now = channel
            .and_then(|c| values.get(c))
            .or_else(|| values.get("coolant"))
            .copied()
            .filter(|v| v.is_finite());
        if now != self.coolant {
            self.coolant = now;
            cx.notify();
        }
    }

    /// The tune changed: the curve is read again.
    pub fn tune_changed(&mut self, cx: &mut Context<Self>) {
        self.read_info(false, cx);
    }

    /// Reads the curve; `reopen`: then runs the log it was left on.
    fn read_info(&mut self, reopen: bool, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { (b.warmup_info().await, b.warmup_run().await) });
        cx.spawn(async move |this, cx| {
            let Ok((info, run)) = read.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.info = Some(info);
                if reopen {
                    this.run = run;
                    if let (None, Some(log)) = (&this.run, this.saved.log.clone()) {
                        if log.exists() {
                            this.run_log(log, cx);
                        } else {
                            this.saved.log = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn read_run(&self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.warmup_run().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(run)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    if this.running() {
                        this.run = Some(run);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn read_logs(&self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.recent_logs().await });
        cx.spawn(async move |this, cx| {
            if let Ok(logs) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.logs = Rc::new(logs.into_iter().filter(|l| !l.recording).collect());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn settings(&self) -> Settings {
        self.saved
            .settings
            .clone()
            .or_else(|| self.info.as_ref().map(|i| i.defaults.clone()))
            .unwrap_or_default()
    }

    /// Runs the log at `path`.
    pub fn run_log(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.running() || self.working {
            return;
        }
        if let Some(problem) = not_a_log(&path) {
            self.problem = Some(problem);
            cx.notify();
            return;
        }
        // Run again with other settings, what was left out stays so.
        if self.saved.log.as_ref() != Some(&path) {
            self.left.clear();
        }
        self.begin();
        self.saved.log = Some(path.clone());
        let settings = self.settings();
        let p = path.to_string_lossy().into_owned();
        let ran = self
            .backend
            .run(move |b| async move { b.warmup_from_log(p, settings).await });
        self.take_run(ran, "The log couldn't be used", cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.running() || self.working {
            return;
        }
        self.begin();
        self.left.clear();
        self.saved.log = None;
        let settings = self.settings();
        let started = self
            .backend
            .run(move |b| async move { b.start_warmup(settings).await });
        self.take_run(started, "It didn't start", cx);
    }

    fn begin(&mut self) {
        self.working = true;
        self.problem = None;
        self.done = None;
    }

    fn take_run(
        &mut self,
        run: impl std::future::Future<
                Output = Result<Result<WarmupRun, libretune_backend::error::BackendError>, String>,
            > + 'static,
        failed: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = run.await.and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.working = false;
                match result {
                    Ok(run) => this.run = Some(run),
                    Err(e) => {
                        this.run = None;
                        this.saved.log = None;
                        this.problem = Some(format!("{failed}: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        let stopped = self.backend.run(|b| async move { b.stop_warmup().await });
        cx.spawn(async move |this, cx| {
            if let Ok(run) = stopped.await {
                let _ = this.update(cx, |this, cx| {
                    this.run = run;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Lets the run go.
    fn close(&mut self, cx: &mut Context<Self>) {
        self.run = None;
        self.saved.log = None;
        self.left.clear();
        drop(
            self.backend
                .run(|b| async move { b.discard_warmup().await }),
        );
        cx.notify();
    }

    /// The changes picked.
    fn picked(&self) -> Vec<usize> {
        self.run
            .iter()
            .flat_map(|r| changes(&r.report))
            .filter(|i| !self.left.contains(i))
            .collect()
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let points = self.picked();
        if points.is_empty() || self.running() || self.working {
            return;
        }
        self.begin();
        let taken = self
            .backend
            .run(move |b| async move { b.accept_warmup_changes(points).await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = taken.await.and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.working = false;
                match result {
                    Ok(n) => {
                        this.run = None;
                        this.saved.log = None;
                        this.left.clear();
                        this.done = Some(done_words(n));
                        this.read_info(false, cx);
                    }
                    Err(e) => this.problem = Some(format!("The curve wasn't changed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Learn from It".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.run_log(path, cx));
                }
            }
        })
        .detach();
    }

    /// The temperatures as shown.
    fn temps(&self, prefs: &UnitPrefs) -> Option<Shown> {
        let curve = self.info.as_ref()?.curve.as_ref()?;
        Some(degrees(Shown::new(&curve.x_format, prefs)))
    }

    /// Changes a setting, and runs the log again with it.
    fn change(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let mut s = self.settings();
        edit(&mut s);
        if s == self.settings() {
            return;
        }
        self.saved.settings = Some(s);
        if let Some(log) = self.saved.log.clone().filter(|_| self.run.is_some()) {
            self.run_log(log, cx);
        }
        cx.notify();
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(temps) = self.temps(&Units::get(cx)) else {
            return;
        };
        if !self.inputs.is_empty() {
            return;
        }
        for field in Field::ALL {
            let value = num(field.get(&self.settings(), &temps));
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            // Taken when left, not per key: a log runs again with it.
            self._subs.push(
                cx.subscribe(&input, move |this, input, e: &InputEvent, cx| {
                    if !matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        return;
                    }
                    let typed = parse(&input.read(cx).value());
                    if let Some((v, temps)) = typed.zip(this.temps(&Units::get(cx))) {
                        this.change(|s| field.set(s, v, &temps), cx);
                    }
                    this.focused.remove(&field);
                    cx.notify();
                }),
            );
            self.inputs.push((field, input));
        }
    }

    /// Fields not being typed in show the settings as kept.
    fn show_in_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(temps) = self.temps(&Units::get(cx)) else {
            return;
        };
        let settings = self.settings();
        for (field, input) in &self.inputs {
            let shown = num(field.get(&settings, &temps));
            if !self.focused.contains(field) && input.read(cx).value() != shown {
                input.update(cx, |i, cx| i.set_value(shown, window, cx));
            }
        }
    }

    /// Debug: a log by its path (a `!` after it takes the changes too), or
    /// "start", once the curve is read.
    #[cfg(debug_assertions)]
    pub fn debug_open(&mut self, what: String, cx: &mut Context<Self>) {
        let take = what.ends_with('!');
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                if what == "start" {
                    this.start(cx);
                } else {
                    this.run_log(PathBuf::from(what.trim_end_matches('!')), cx);
                }
            });
            if take {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |this, cx| this.apply(cx));
            }
        })
        .detach();
    }

    // Drawing

    fn heading(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.info.as_ref().is_some_and(|i| i.curve.is_some());
        let (running, idle) = (self.running(), ready && !self.working);
        let picked = self.picked().len();
        let me = cx.entity().downgrade();
        let file = me.clone();
        let from_log = (!running).then(|| {
            log_popover(
                "warmup-from-log",
                button("warmup-from-log-button", "From a Log…")
                    .icon(Icon::empty().path(icon::LOG))
                    .disabled(!idle)
                    .tooltip("Learn from a recorded cold start"),
                self.logs.clone(),
                "Learn from",
                lt,
                move |path, cx| {
                    let _ = me.update(cx, |this, cx| this.run_log(path, cx));
                },
                move |cx| {
                    let _ = file.update(cx, |this, cx| this.pick_file(cx));
                },
            )
        });
        let watch = if running {
            primary_button("warmup-stop", "Stop and Review")
                .icon(Icon::empty().path(icon::STOP))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else if self.run.is_some() {
            button("warmup-start", "Watch the Engine")
                .icon(Icon::empty().path(icon::PLAY))
                .disabled(!idle)
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        } else {
            primary_button("warmup-start", "Watch the Engine")
                .icon(Icon::empty().path(icon::PLAY))
                .disabled(!idle)
                .tooltip("From a cold start until it is warm")
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        };
        let apply = (!running && self.run.is_some()).then(|| {
            primary_button(
                "warmup-apply",
                match picked {
                    0 => "No Changes".to_string(),
                    1 => "Take 1 Change".to_string(),
                    n => format!("Take {n} Changes"),
                },
            )
            .icon(Icon::empty().path(icon::CHECK))
            .disabled(picked == 0 || !idle)
            .tooltip("Written to the tune, and to the ECU when connected. Nothing is burned.")
            .on_click(cx.listener(|this, _, _, cx| this.apply(cx)))
        });
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(page_heading(
                "Warm-up AutoTune",
                "Learns the fuel a cold engine needs.",
                lt,
            )))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.))
                    .children(from_log)
                    .child(watch)
                    .children(apply)
                    .child(
                        side_toggle("warmup-side-toggle", self.saved.side.open).on_click(
                            cx.listener(|this, _, _, cx| {
                                crate::ui::fold_side(
                                    &mut this.saved.side,
                                    &mut this.side_fold,
                                    |v: &mut Self| &mut v.side_fold,
                                    cx,
                                )
                            }),
                        ),
                    ),
            )
    }

    /// The curve as it is, the one asked for, and what was seen.
    fn plot(&self, curve: &CurveData, lt: &Lt, cx: &App) -> impl IntoElement {
        let prefs = Units::get(cx);
        let (xs, ys) = (
            degrees(Shown::new(&curve.x_format, &prefs)),
            Shown::new(&curve.y_format, &prefs),
        );
        let report = self.run.as_ref().map(|r| &r.report);
        let suggested: Vec<f64> = report
            .map(|r| {
                r.points
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        if self.left.contains(&i) {
                            p.current
                        } else {
                            p.suggested
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let seen = report.map(|r| r.seen.as_slice()).unwrap_or(&[]);
        let x_span = curve_plot::axis_span(None, &curve.x_bins);
        let all: Vec<f64> = curve
            .y_bins
            .iter()
            .chain(&suggested)
            .copied()
            .chain(seen.iter().map(|s| s.1))
            .collect();
        let y_span = curve_plot::axis_span(None, &all);
        let at = |x: f64, y: f64| {
            (
                curve_plot::fraction(x, x_span) as f32,
                curve_plot::fraction(y, y_span) as f32,
            )
        };
        let ticks = |span: (f64, f64), shown: &Shown, wanted, y: bool| {
            let (a, b) = (shown.value(span.0), shown.value(span.1));
            curve_plot::ticks(a.min(b), a.max(b), wanted)
                .into_iter()
                .map(|t| {
                    let v = shown.unvalue(t);
                    let f = if y { at(0., v).1 } else { at(v, 0.).0 };
                    let label = table_grid::bin_label(t, shown.digits.min(2));
                    (f, SharedString::from(label))
                })
                .collect::<Vec<_>>()
        };
        let line = |ys: &[f64], look| PlotLine {
            points: curve
                .x_bins
                .iter()
                .zip(ys)
                .map(|(x, y)| at(*x, *y))
                .collect(),
            look,
        };
        let mut lines = vec![line(&curve.y_bins, LineLook::Now)];
        let moved = report.is_some_and(|r| r.points.iter().any(CurvePoint::changes));
        if moved {
            lines.push(line(&suggested, LineLook::After));
        }
        let marks = report
            .map(|r| {
                changes(r)
                    .filter(|i| !self.left.contains(i))
                    .map(|i| at(curve.x_bins[i], suggested[i]))
                    .collect()
            })
            .unwrap_or_default();
        let data = DotsPlot {
            dots: seen.iter().map(|(x, y)| at(*x, *y)).collect(),
            lines,
            marks,
            live: self.coolant.map(|c| at(c, 0.).0),
            x_ticks: ticks(x_span, &xs, 8, false),
            y_ticks: ticks(y_span, &ys, 6, true),
        };
        let title = if curve.title.trim().is_empty() {
            "Warm-up enrichment".to_string()
        } else {
            curve.title.clone()
        };
        section_box(lt)
            .child(
                card_head(title, lt)
                    .child(div().flex_1())
                    .child(line_key("In the tune", LineLook::Now, lt))
                    .when(moved, |h| {
                        h.child(line_key("Suggested", LineLook::After, lt))
                    })
                    .when(self.coolant.is_some(), |h| {
                        h.child(live_key("Coolant now", lt))
                    })
                    .when(!seen.is_empty(), |h| {
                        h.child(dot_key("What the engine wanted", lt))
                    }),
            )
            .child(
                div()
                    .h(px(PLOT_H))
                    .px(px(12.))
                    .pt(px(14.))
                    .pb(px(6.))
                    .child(dots_plot(data, lt)),
            )
    }

    /// The points, one a row, with what was found near each.
    fn points(&self, curve: &CurveData, report: &Report, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let prefs = Units::get(cx);
        let (xs, ys) = (
            degrees(Shown::new(&curve.x_format, &prefs)),
            Shown::new(&curve.y_format, &prefs),
        );
        let cell = |w: f32| div().w(px(w)).flex_shrink_0().text_right();
        let head = h_flex()
            .w_full()
            .h(px(34.))
            .px(px(16.))
            .gap(px(12.))
            .border_b_1()
            .border_color(colors.border)
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(div().w(px(20.)).flex_shrink_0())
            .child(cell(76.).child(with_units("Coolant", &xs.units)))
            .child(cell(76.).child(with_units("Now", &ys.units)))
            .child(cell(86.).child("Suggested"))
            .child(cell(64.).child("Change"))
            .child(cell(120.).child("AFR / target"))
            .child(cell(64.).child("Seen"))
            .child(div().flex_1());
        let running = self.running();
        let near = report.points.iter().enumerate().filter(|(_, p)| seen(p));
        let others = report.points.len() - near.clone().count();
        let rows = near.enumerate().map(|(row, (i, p))| {
            let changes = p.changes();
            let on = changes && !self.left.contains(&i);
            let quiet = !changes;
            let shown = |v: f64, s: &Shown| table_grid::format_value(s.value(v), s.digits);
            h_flex()
                .id(("warmup-point", i))
                .w_full()
                .h(px(34.))
                .px(px(16.))
                .gap(px(12.))
                .when(row > 0, |r| r.border_t_1().border_color(colors.border))
                .text_size(lt.text(text::ROW))
                .child(
                    div()
                        .w(px(20.))
                        .flex_shrink_0()
                        .when(changes && !running, |d| {
                            d.child(Checkbox::new(("warmup-take", i)).checked(on).on_click(
                                cx.listener(move |this, on: &bool, _, cx| {
                                    if *on {
                                        this.left.remove(&i);
                                    } else {
                                        this.left.insert(i);
                                    }
                                    cx.notify();
                                }),
                            ))
                        }),
                )
                .child(
                    h_flex()
                        .gap(px(12.))
                        .font_family(text::NUM_FONT)
                        .when(quiet, |r| r.text_color(colors.muted))
                        .child(cell(76.).child(table_grid::bin_label(xs.value(p.temp), xs.digits)))
                        .child(cell(76.).child(shown(p.current, &ys)))
                        .map(|r| match unchanged_words(p) {
                            Some(why) => {
                                r.child(cell(86. + 12. + 64.).font_family(text::UI_FONT).child(why))
                            }
                            None => r
                                .child(
                                    cell(86.)
                                        .when(on, |c| {
                                            c.text_color(colors.accent)
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .child(shown(p.suggested, &ys)),
                                )
                                .child(cell(64.).child(change_words(p))),
                        })
                        .child(cell(120.).child(mixture_words(p, &prefs)))
                        .child(cell(64.).child(seconds_words(p.seconds))),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .children((p.outcome == Outcome::Limited).then(|| limited_mark(lt))),
                )
        });
        let limited = (report.points.iter().any(|p| p.outcome == Outcome::Limited)).then(|| {
            h_flex()
                .gap(px(6.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(limited_mark(lt))
                .child("Held to the largest change")
        });
        section_box(lt)
            .child(
                card_head("Points", lt)
                    .child(div().flex_1())
                    .children(limited)
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(format!(
                                "A point needs {} of steady running near it",
                                seconds_words(ENOUGH_S)
                            )),
                    ),
            )
            .child(head)
            .children(rows)
            .children((others > 0).then(|| {
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(colors.border)
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(others_words(others))
            }))
    }

    /// Where the time went: used, and left out by reason; a log's strip.
    fn time_card(&self, run: &WarmupRun, lt: &Lt) -> Div {
        let colors = lt.colors;
        let row = |label: String, seconds: f64, color: Hsla| {
            h_flex()
                .w_full()
                .min_h(px(28.))
                .gap(px(8.))
                .text_size(lt.text(text::CONTROL))
                .child(div().size(px(8.)).flex_shrink_0().rounded(px(2.)).bg(color))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.muted)
                        .child(seconds_words(seconds)),
                )
        };
        let left = run
            .report
            .left_out
            .iter()
            .filter(|(_, s)| *s >= 0.5)
            .map(|(why, s)| row(why.words().to_string(), *s, colors.faint));
        let strip = (!run.strip.is_empty()).then(|| {
            let n = run.strip.len() as f32;
            let stretches: Vec<Stretch> = run
                .strip
                .iter()
                .enumerate()
                .filter(|(_, s)| s.used)
                .map(|(i, _)| (i as f32 / n, (i + 1) as f32 / n, colors.accent))
                .collect();
            div()
                .pb(px(8.))
                .child(stretch_strip(stretches, Vec::new(), None, 10., lt))
        });
        section_box(lt)
            .child(card_head(
                if run.running { "So far" } else { "The warm-up" },
                lt,
            ))
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(8.))
                    .children(strip)
                    .child(row("Used".into(), run.report.used_s, colors.accent))
                    .children(left),
            )
    }

    fn settings_card(&self, info: &WarmupInfo, lt: &Lt, cx: &mut Context<Self>) -> Div {
        // What was learnt live can't be run again with others.
        let running = self.run.as_ref().is_some_and(|r| r.log.is_none());
        let temps = self.temps(&Units::get(cx));
        let field = |f: Field, units: String| {
            self.inputs
                .iter()
                .find(|(of, _)| *of == f)
                .map(|(_, input)| number_field(input, units, self.focused.contains(&f), lt))
        };
        let me = cx.entity().downgrade();
        let richer = info.has_offsets.then(|| {
            field_row(
                "Aim richer when cold",
                switch(
                    "warmup-richer",
                    self.settings().richer_when_cold,
                    running,
                    lt,
                    move |on, _, cx| {
                        let _ =
                            me.update(cx, |this, cx| this.change(|s| s.richer_when_cold = on, cx));
                    },
                ),
                true,
                running,
                lt,
            )
        });
        section_box(lt).child(card_head("Settings", lt)).child(
            v_flex()
                .py(px(8.))
                .gap(px(4.))
                .child(field_row(
                    "Warm from",
                    div().children(field(
                        Field::WarmFrom,
                        temps.map(|t| t.units.to_string()).unwrap_or_default(),
                    )),
                    false,
                    running,
                    lt,
                ))
                .child(field_row(
                    "Skip after a start",
                    div().children(field(Field::Skip, "s".into())),
                    false,
                    running,
                    lt,
                ))
                .child(field_row(
                    "Largest change",
                    div().children(field(Field::MaxChange, "%".into())),
                    false,
                    running,
                    lt,
                ))
                .children(richer),
        )
    }

    fn side(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let info = self.info.as_ref().filter(|i| i.curve.is_some());
        v_flex()
            .id("warmup-side")
            .size_full()
            .overflow_y_scroll()
            .gap(px(14.))
            .children(self.run.as_ref().map(|r| self.time_card(r, lt)))
            .children(info.map(|i| self.settings_card(i, lt, cx)))
            .child(note(
                "Nothing is written until you take the changes. Tune the fuel table with the \
                 engine warm first: an error there is in every \
                 reading taken cold too.",
                lt,
            ))
    }

    /// What to say above the plot.
    fn notes(&self, lt: &Lt, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(why) = self.info.as_ref().and_then(|i| i.problem.clone()) {
            out.push(note(why, lt).into_any_element());
        }
        if let Some(problem) = self.problem.clone() {
            out.push(warn_note(problem, lt).into_any_element());
        }
        if let Some(done) = self.done.clone() {
            out.push(note(done, lt).into_any_element());
        }
        if self.working {
            out.push(note("Working…", lt).into_any_element());
        }
        let Some(run) = &self.run else { return out };
        if let Some(error) = run.report.warm_error.filter(|e| e.abs() >= WARM_ERROR) {
            out.push(warn_note(warm_words(error), lt).into_any_element());
        }
        if run.report.used_s > 0. && !run.report.enrichment_seen {
            out.push(
                warn_note(
                    "The ECU's warm-up enrichment isn't in these readings, so the curve is \
                     taken to have been the one in the tune now. If it was another then, these \
                     changes are wrong.",
                    lt,
                )
                .into_any_element(),
            );
        }
        if !run.running && run.report.used_s < 1. {
            out.push(note(nothing_words(run, self.temps(&Units::get(cx))), lt).into_any_element());
        } else if run.running {
            out.push(
                note(
                    "Watching. Let it idle or drive it gently until it is warm, then stop and \
                     review.",
                    lt,
                )
                .into_any_element(),
            );
        }
        out
    }

    /// The log on show, by name, and closing it.
    fn log_row(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<Div> {
        let run = self.run.as_ref().filter(|r| !r.running)?;
        let name = match &run.log {
            Some(path) => std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone()),
            None => "The engine's warm-up".into(),
        };
        let range = run
            .report
            .coolant
            .zip(self.temps(&Units::get(cx)))
            .map(|((cold, hot), t)| {
                format!(
                    "{} to {} {}",
                    table_grid::bin_label(t.value(cold), 0),
                    table_grid::bin_label(t.value(hot), 0),
                    t.units
                )
            });
        Some(
            h_flex()
                .w_full()
                .gap(px(10.))
                .text_size(lt.text(text::CONTROL))
                .child(
                    Icon::empty()
                        .path(icon::LOG)
                        .size(px(14.))
                        .text_color(lt.colors.muted),
                )
                .child(div().min_w_0().truncate().child(name))
                .child(div().text_color(lt.colors.muted).child(match range {
                    Some(r) => format!("{}, {r}", length_words(run.seconds)),
                    None => length_words(run.seconds),
                }))
                .child(div().flex_1())
                .child(
                    button("warmup-close", "Discard")
                        .icon(Icon::empty().path(icon::DELETE))
                        .tooltip("Let these changes go")
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                ),
        )
    }
}

fn card_head(title: impl Into<SharedString>, lt: &Lt) -> Div {
    h_flex()
        .w_full()
        .min_h(px(44.))
        .px(px(16.))
        .gap(px(14.))
        .border_b_1()
        .border_color(lt.colors.border)
        .child(
            div()
                .text_size(lt.text(text::ROW))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
}

fn changes(report: &Report) -> impl Iterator<Item = usize> + '_ {
    (report.points.iter().enumerate())
        .filter(|(_, p)| p.changes())
        .map(|(i, _)| i)
}

fn with_units(name: &str, units: &str) -> String {
    if units.is_empty() {
        name.to_string()
    } else {
        format!("{name}, {units}")
    }
}

/// "°C" where the definition says "C".
fn degrees(mut temps: Shown) -> Shown {
    let bare = temps.units.trim();
    let bare = bare.strip_prefix("deg ").unwrap_or(bare);
    if matches!(bare, "C" | "F") {
        temps.units = format!("°{bare}").into();
    }
    temps
}

/// A point with something to say: the engine was near it, below warm.
fn seen(p: &CurvePoint) -> bool {
    match p.outcome {
        Outcome::Changed | Outcome::Limited | Outcome::Kept => true,
        Outcome::TooFew => p.seconds >= 0.5,
        Outcome::Warm => false,
    }
}

/// A number as typed: no trailing zeros.
fn num(v: f64) -> String {
    format!("{}", (v * 10.).round() / 10.)
}

fn parse(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// "12 s", "3 min 20 s"; nothing for no time at all.
fn seconds_words(s: f64) -> String {
    match s.round() as u64 {
        0 => "—".into(),
        s if s < 60 => format!("{s} s"),
        s => format!("{}:{:02} min", s / 60, s % 60),
    }
}

fn length_words(s: f64) -> String {
    if s < 90. {
        format!("{} s", s.round() as u64)
    } else {
        format!("{} min", (s / 60.).round() as u64)
    }
}

fn change_words(p: &CurvePoint) -> String {
    if !p.changes() || p.current == 0. {
        return "—".into();
    }
    format!("{:+.0} %", (p.suggested / p.current - 1.) * 100.)
}

fn mixture_words(p: &CurvePoint, prefs: &UnitPrefs) -> String {
    let Some((measured, target)) = p.measured.zip(p.target) else {
        return "—".into();
    };
    let shown = |v| crate::readouts::shown(Some(v), "AFR", Some(2), prefs).0;
    format!("{} / {}", shown(measured), shown(target))
}

/// Why a point stays as it is; `None` for one that changes.
fn unchanged_words(p: &CurvePoint) -> Option<&'static str> {
    match p.outcome {
        Outcome::Changed | Outcome::Limited if p.changes() => None,
        Outcome::TooFew => Some("Too little to go on"),
        Outcome::Warm => Some("Warm"),
        _ => Some("Right as it is"),
    }
}

/// The mark of a point held to the largest change, explained once at the
/// top of the card.
fn limited_mark(lt: &Lt) -> Icon {
    Icon::empty()
        .path(icon::WARNING)
        .size(px(14.))
        .text_color(lt.colors.warn)
}

fn warm_words(error: f64) -> String {
    format!(
        "With the engine warm the mixture is still {:.0} % {} than its target. That comes from \
         the fuel table and is in these changes too: tune the fuel table first, then record \
         another cold start.",
        error.abs() * 100.,
        if error > 0. { "leaner" } else { "richer" }
    )
}

fn nothing_words(run: &WarmupRun, temps: Option<Shown>) -> String {
    let cold = run
        .report
        .coolant
        .is_some_and(|(cold, _)| cold < run.settings.warm_from);
    match (cold, temps) {
        (false, Some(t)) if run.report.coolant.is_some() => format!(
            "The engine was warm all along: above {} {}. This needs a cold start.",
            num(t.value(run.settings.warm_from)),
            t.units
        ),
        _ => "There was no steady running to learn from. The list on the right says why each \
              part was left out."
            .into(),
    }
}

fn others_words(others: usize) -> String {
    let what = match others {
        1 => "The other point stays".to_string(),
        n => format!("The other {n} points stay"),
    };
    format!("{what} as in the tune: the engine wasn't seen running there, or was warm.")
}

fn done_words(n: usize) -> String {
    let what = match n {
        1 => "1 point changed".to_string(),
        n => format!("{n} points changed"),
    };
    format!(
        "{what}. Burn it to keep it in the ECU; Undo puts it back. Check it at the next cold start."
    )
}

impl Render for WarmupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        self.focused = self
            .inputs
            .iter()
            .filter(|(_, i)| i.read(cx).focus_handle(cx).is_focused(window))
            .map(|(f, _)| *f)
            .collect();
        self.show_in_fields(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let mut main = v_flex()
            .w_full()
            .gap(px(16.))
            .child(self.heading(&lt, cx))
            .children(self.notes(&lt, cx))
            .children(self.log_row(&lt, cx));
        if let Some(curve) = self.info.as_ref().and_then(|i| i.curve.as_ref()) {
            main = main.child(self.plot(curve, &lt, cx));
            // Read before the tune changed, a run may be on other points.
            let report = (self.run.as_ref().map(|r| &r.report))
                .filter(|r| r.points.len() == curve.x_bins.len())
                .filter(|r| r.points.iter().any(seen));
            if let Some(report) = report {
                main = main.child(self.points(curve, report, &lt, cx));
            }
        }
        let side = self.side_fold.drawn(&self.saved.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.saved.side.width + GAP))
                .when(!self.side_fold.moving(), |c| c.max_w(relative(0.5)))
                .h_full()
                .flex_shrink_0()
                .pl(px(GAP))
                .child(self.side(&lt, cx))
                .child(
                    side_edge(
                        "warmup-side-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.saved.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.saved.side.width = SideColumn::default().width;
                                cx.notify();
                            });
                        },
                    )
                    .left(px(10.)),
                );
            self.side_fold
                .wrap("warmup-side-reveal", self.saved.side.width + GAP, column)
        });
        div()
            .id("warmup-page")
            .relative()
            .size_full()
            .bg(colors.bg)
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.saved.side.width = drag.width_at(e.position.x);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.side_drag = None;
                            cx.notify();
                        }),
                    )
            })
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .items_start()
                    .px(px(24.))
                    .py(px(18.))
                    .child(
                        div()
                            .id("warmup-main")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .child(main),
                    )
                    .children(side),
            )
    }
}

impl Drop for WarmupView {
    /// The tab closed: it stops watching, and what it learnt goes.
    fn drop(&mut self) {
        if self.run.is_some() {
            drop(
                self.backend
                    .run(|b| async move { b.discard_warmup().await }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{change_words, others_words, seconds_words, seen, unchanged_words, warm_words};
    use super::{CurvePoint, Outcome};

    fn point(current: f64, suggested: f64, outcome: Outcome) -> CurvePoint {
        CurvePoint {
            temp: 20.,
            current,
            suggested,
            seconds: 12.,
            measured: Some(15.1),
            target: Some(14.7),
            outcome,
        }
    }

    #[test]
    fn a_change_is_said_in_percent_and_others_not_at_all() {
        assert_eq!(change_words(&point(150., 159., Outcome::Changed)), "+6 %");
        assert_eq!(change_words(&point(1.5, 1.35, Outcome::Limited)), "-10 %");
        assert_eq!(change_words(&point(150., 150., Outcome::Kept)), "—");
        assert_eq!(unchanged_words(&point(1., 1.1, Outcome::Changed)), None);
        assert_eq!(
            unchanged_words(&point(1., 1., Outcome::Kept)),
            Some("Right as it is")
        );
    }

    #[test]
    fn times_and_the_warm_check_read_as_said() {
        assert_eq!(seconds_words(0.2), "—");
        assert_eq!(seconds_words(41.6), "42 s");
        assert_eq!(seconds_words(125.), "2:05 min");
        assert!(warm_words(0.08).contains("8 % leaner"));
        assert!(warm_words(-0.05).contains("5 % richer"));
    }

    #[test]
    fn only_points_the_engine_was_near_are_listed() {
        let mut few = point(1., 1., Outcome::TooFew);
        assert!(seen(&few));
        few.seconds = 0.;
        assert!(!seen(&few));
        assert!(!seen(&point(1., 1., Outcome::Warm)));
        assert!(others_words(1).starts_with("The other point stays"));
    }
}
