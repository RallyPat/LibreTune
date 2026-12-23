//! Tools › AFR Delay Test: how long the wideband takes to see a change in
//! fuel. The backend steps the fuel (a little richer, for a moment, through
//! the warm-up curve's last cell in the ECU's memory) and times the AFR's
//! answer; this tab sets the steps up, draws each one as it is measured,
//! and keeps the delays by where the engine was. "Use in AutoTune" fits a
//! delay that falls with flow to every test and gives it to AutoTune.
//!
//! The tests are kept with the project (the backend saves each one), so
//! the table is there the next time; the set-up is kept with the tab.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::afr_delay_test::{
    test_length_ms, DelaySummary, DelayTestProgress, TracePoint, MAX_HOLD_MS, MAX_REPEATS,
    MAX_SETTLE_MS, MAX_STEP_PERCENT, MIN_HOLD_MS, MIN_STEP_PERCENT,
};
use libretune_core::autotune::delay_measure::{DelayTable, FlowDelayFit};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::motion::spinner;
use crate::ui::{
    band_key, button, field_row, line_key, note, number_field, page_heading, primary_button,
    section_box, side_edge, side_toggle, step_plot, switch, tag, warn_note, LineLook, PlotLine,
    SideColumn, SideDrag, SideFold, StepPlot, Tone,
};

/// How the tab was left (`ViewState.delay`): the test's set-up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedDelay {
    /// Fuel added for a step, %.
    pub step_pct: f64,
    /// How long the step lasts, ms.
    pub hold_ms: f64,
    /// The wait after it, ms.
    pub settle_ms: f64,
    /// Tests in a run.
    pub tests: u32,
    /// A run goes on until stopped.
    pub until_stopped: bool,
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

impl Default for SavedDelay {
    fn default() -> Self {
        Self {
            step_pct: 12.0,
            hold_ms: 1000.0,
            settle_ms: 3000.0,
            tests: 5,
            until_stopped: false,
            side: SideColumn::default(),
        }
    }
}

/// A typed field of the set-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Fuel,
    Hold,
    Settle,
    Tests,
}

impl Field {
    const ALL: [Field; 4] = [Field::Fuel, Field::Hold, Field::Settle, Field::Tests];

    fn get(self, s: &SavedDelay) -> f64 {
        match self {
            Field::Fuel => s.step_pct,
            Field::Hold => s.hold_ms,
            Field::Settle => s.settle_ms,
            Field::Tests => s.tests as f64,
        }
    }

    /// Keep `v`, within what the test takes (the backend clamps the same).
    fn set(self, s: &mut SavedDelay, v: f64) {
        match self {
            Field::Fuel => s.step_pct = v.abs().clamp(MIN_STEP_PERCENT, MAX_STEP_PERCENT),
            Field::Hold => s.hold_ms = v.clamp(MIN_HOLD_MS as f64, MAX_HOLD_MS as f64),
            Field::Settle => s.settle_ms = v.clamp(MIN_HOLD_MS as f64, MAX_SETTLE_MS as f64),
            Field::Tests => s.tests = (v.round() as u32).clamp(1, MAX_REPEATS),
        }
    }

    fn units(self) -> &'static str {
        match self {
            Field::Fuel => "%",
            Field::Hold | Field::Settle => "ms",
            Field::Tests => "",
        }
    }
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Measuring,
    Settling,
    Done,
    Stopped,
}

/// The run on show: its step now, and the ones before it.
#[derive(Debug, Clone)]
struct Run {
    phase: Phase,
    step: u32,
    /// 0: until stopped.
    total: u32,
    /// Steps that measured a delay.
    measured: u32,
    trace: Vec<TracePoint>,
    earlier: Vec<Vec<TracePoint>>,
    delay: Option<f64>,
    /// rpm and load where the step was measured.
    at: Option<(f64, f64)>,
    rejection: Option<String>,
    unusable: bool,
    hold_ms: f64,
}

impl Run {
    fn new(total: u32, hold_ms: f64) -> Self {
        Self {
            phase: Phase::Starting,
            step: 0,
            total,
            measured: 0,
            trace: Vec::new(),
            earlier: Vec::new(),
            delay: None,
            at: None,
            rejection: None,
            unusable: false,
            hold_ms,
        }
    }

    fn going(&self) -> bool {
        matches!(
            self.phase,
            Phase::Starting | Phase::Measuring | Phase::Settling
        )
    }

    /// Take one of the backend's progress reports.
    fn take(&mut self, p: &DelayTestProgress) {
        match p.phase.as_str() {
            "enriching" => {
                if !self.trace.is_empty() {
                    self.earlier.push(std::mem::take(&mut self.trace));
                    let over = self.earlier.len().saturating_sub(EARLIER_SHOWN);
                    self.earlier.drain(..over);
                }
                self.phase = Phase::Measuring;
                self.step = p.step;
                self.delay = None;
                self.at = None;
                self.rejection = None;
                self.unusable = false;
            }
            "settling" => {
                self.phase = Phase::Settling;
                if p.measured_delay_ms.is_some() || p.rejection.is_some() {
                    // The step's own report: its trace from before the step.
                    self.trace = p.trace.clone();
                    self.delay = p.measured_delay_ms;
                    self.at = p.measured_rpm.zip(p.measured_load);
                    self.rejection = p.rejection.clone();
                    self.unusable = p.unusable;
                    if self.delay.is_some() && !p.unusable {
                        self.measured += 1;
                    }
                } else {
                    // The settle after it, sampled on.
                    self.trace.extend(p.trace.iter().cloned());
                }
            }
            "complete" => {
                self.phase = Phase::Done;
                self.step = p.step;
            }
            "aborted" => {
                self.phase = Phase::Stopped;
                self.step = p.step;
            }
            _ => {}
        }
    }
}

/// Earlier steps drawn faint under the one now.
const EARLIER_SHOWN: usize = 6;
/// The plot's time before the step, ms.
const PLOT_BEFORE_MS: f64 = 400.0;
/// The checks on how the test may run, repeated while the tab is open.
const RECHECK: Duration = Duration::from_secs(2);
/// The side column's cards' gap from the main column.
const GAP: f32 = 24.0;

pub struct AfrDelayView {
    backend: BackendHandle,
    set: SavedDelay,
    inputs: Vec<(Field, Entity<InputState>)>,
    focused: HashSet<Field>,
    summary: Option<DelaySummary>,
    /// Why the test can't run now, if it can't.
    blocker: Option<String>,
    run: Option<Run>,
    starting: bool,
    problem: Option<String>,
    /// How the last run ended.
    ended: Option<String>,
    /// Clear asked once: the next click clears.
    clearing: bool,
    using: bool,
    values: HashMap<String, f64>,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    _subs: Vec<Subscription>,
}

impl AfrDelayView {
    pub fn new(backend: BackendHandle, saved: Option<SavedDelay>, cx: &mut Context<Self>) -> Self {
        let view = Self {
            backend,
            set: saved.unwrap_or_default(),
            inputs: Vec::new(),
            focused: HashSet::new(),
            summary: None,
            blocker: None,
            run: None,
            starting: false,
            problem: None,
            ended: None,
            clearing: false,
            using: false,
            values: HashMap::new(),
            side_drag: None,
            side_fold: SideFold::default(),
            _subs: Vec::new(),
        };
        // Whether it can run changes with the link: checked while open.
        cx.spawn(async move |this, cx| loop {
            if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                break;
            }
            cx.background_executor().timer(RECHECK).await;
        })
        .detach();
        view
    }

    pub fn saved_state(&self) -> SavedDelay {
        self.set.clone()
    }

    /// A test is running (or starting).
    pub fn running(&self) -> bool {
        self.starting || self.run.as_ref().is_some_and(Run::going)
    }

    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let before = (self.engine_cell(), self.warm());
        self.values = values.clone();
        if (self.engine_cell(), self.warm()) != before {
            cx.notify();
        }
    }

    /// One of the backend's progress reports.
    pub fn on_progress(&mut self, p: DelayTestProgress, cx: &mut Context<Self>) {
        if p.phase == "starting" {
            let total = if self.set.until_stopped {
                0
            } else {
                p.total_steps
            };
            self.run = Some(Run::new(total, self.set.hold_ms));
        }
        let run = self
            .run
            .get_or_insert_with(|| Run::new(p.total_steps, self.set.hold_ms));
        run.take(&p);
        match run.phase {
            Phase::Done | Phase::Stopped => {
                self.ended = Some(ended_words(run));
                self.refresh(cx);
            }
            Phase::Settling if p.measured_delay_ms.is_some() => self.refresh(cx),
            _ => {}
        }
        cx.notify();
    }

    /// Read the tests and whether the test can run.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let summary = b.afr_delay_summary().await;
            let blocker = b.afr_delay_blocker().await;
            (summary, blocker)
        });
        cx.spawn(async move |this, cx| {
            let Ok((summary, blocker)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let summary = summary.ok();
                let blocker = blocker.ok().flatten();
                if summary != this.summary || blocker != this.blocker {
                    this.summary = summary;
                    this.blocker = blocker;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.running() || self.blocker.is_some() {
            return;
        }
        self.starting = true;
        self.problem = None;
        self.ended = None;
        self.clearing = false;
        let s = self.set.clone();
        let repeats = if s.until_stopped { 0 } else { s.tests };
        let run = self.backend.run(move |b| async move {
            b.run_afr_delay_test(s.step_pct, s.hold_ms as u64, s.settle_ms as u64, repeats)
                .await
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = run.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                if let Err(e) = result {
                    this.problem = Some(format!("The test stopped: {e}"));
                    if let Some(run) = this.run.as_mut().filter(|r| r.going()) {
                        run.phase = Phase::Stopped;
                    }
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, _cx: &mut Context<Self>) {
        drop(
            self.backend
                .run(|b| async move { b.abort_afr_delay_test().await }),
        );
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.clearing {
            self.clearing = true;
            cx.notify();
            return;
        }
        self.clearing = false;
        let cleared = self
            .backend
            .run(|b| async move { b.clear_afr_delay_samples().await });
        cx.spawn(async move |this, cx| {
            let result = cleared.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.problem = Some(format!("The tests weren't cleared: {e}"));
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn use_in_autotune(&mut self, cx: &mut Context<Self>) {
        self.using = true;
        self.problem = None;
        let used = self
            .backend
            .run(|b| async move { b.use_delay_in_autotune().await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = used.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.using = false;
                if let Err(e) = result {
                    this.problem = Some(format!("AutoTune didn't take the delay: {e}"));
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.inputs.is_empty() {
            return;
        }
        for field in Field::ALL {
            let value = num(field.get(&self.set));
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            self._subs.push(
                cx.subscribe(&input, move |this, input, e: &InputEvent, cx| {
                    match e {
                        InputEvent::Change => {
                            if let Some(v) = parse(&input.read(cx).value()) {
                                field.set(&mut this.set, v);
                                cx.notify();
                            }
                        }
                        // Left: it shows what is kept (clamped).
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            let shown = num(field.get(&this.set));
                            if input.read(cx).value() != shown {
                                this.focused.remove(&field);
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                }),
            );
            self.inputs.push((field, input));
        }
    }

    /// Fields not being typed in show the set-up as kept.
    fn show_in_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (field, input) in &self.inputs {
            if self.focused.contains(field) {
                continue;
            }
            let shown = num(field.get(&self.set));
            if input.read(cx).value() != shown {
                input.update(cx, |i, cx| i.set_value(shown, window, cx));
            }
        }
    }

    fn input(&self, field: Field) -> Option<&Entity<InputState>> {
        self.inputs
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, i)| i)
    }

    fn channel(&self, names: &[&str]) -> Option<f64> {
        names.iter().find_map(|want| {
            self.values
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(want))
                .map(|(_, v)| *v)
        })
    }

    /// Where the engine is now, on the delay table.
    fn engine_cell(&self) -> Option<(usize, usize)> {
        let table = &self.summary.as_ref()?.table;
        let rpm = self.channel(&["rpm"])?;
        let load = self.channel(&["map", "tps"])?;
        Some(table.cell_index(rpm, load))
    }

    /// Past warm-up enrichment (the ECU's own word, else the coolant);
    /// `None` while neither is read.
    fn warm(&self) -> Option<bool> {
        if let Some(wue) = self.channel(&["warmupEnrich"]) {
            return Some(wue <= 100.5);
        }
        self.channel(&["coolant", "clt"]).map(|c| c >= 70.0)
    }
}

/// A number as typed: no trailing zeros.
fn num(v: f64) -> String {
    let v = (v * 10.0).round() / 10.0;
    format!("{v}")
}

/// A typed number, `None` while it isn't one.
fn parse(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// `n` with its thousands spaced ("1 200").
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// A bin's label from its edges: "under 40", "40–60", "100 +".
fn bin_label(edges: &[f64], i: usize) -> String {
    let at = |i: usize| grouped(edges[i].round() as u64);
    match i {
        0 => format!("under {}", at(0)),
        i if i >= edges.len() => format!("{} +", at(edges.len() - 1)),
        i => format!("{}–{}", at(i - 1), at(i)),
    }
}

/// A length of time, said: "6 s", "1 min 40 s".
fn seconds_words(ms: u64) -> String {
    let s = (ms as f64 / 1000.0).round() as u64;
    if s < 90 {
        format!("{s} s")
    } else if s.is_multiple_of(60) {
        format!("{} min", s / 60)
    } else {
        format!("{} min {} s", s / 60, s % 60)
    }
}

/// The set-up's time, said.
fn length_words(s: &SavedDelay) -> String {
    let one = test_length_ms(s.hold_ms as u64, s.settle_ms as u64);
    if s.until_stopped {
        format!("About {} a test, until you stop it", seconds_words(one))
    } else {
        format!(
            "About {} a test, {} for {}",
            seconds_words(one),
            seconds_words(one * s.tests as u64),
            s.tests
        )
    }
}

/// How a run ended.
fn ended_words(run: &Run) -> String {
    let how = if run.phase == Phase::Done {
        "Done"
    } else {
        "Stopped"
    };
    let steps = match run.step {
        1 => "1 step".to_string(),
        n => format!("{n} steps"),
    };
    let measured = match run.measured {
        0 => "none measured a delay".to_string(),
        1 => "1 measured a delay".to_string(),
        n => format!("{n} measured a delay"),
    };
    format!("{how} after {steps}; {measured}. The fuel is back as it was, and nothing was burned.")
}

/// A filled cell's tooltip: its tests and how far apart they are.
fn cell_tip(n: u32, mean_ms: f64, range_ms: f64) -> Option<SharedString> {
    match n {
        0 => None,
        1 => Some(format!("1 test: {mean_ms:.0} ms").into()),
        n => Some(
            format!("{n} tests, {mean_ms:.0} ms on average, {range_ms:.0} ms between the shortest and longest")
                .into(),
        ),
    }
}

/// The fit, said: "236 ms at idle, falling to 74 ms with flow".
fn fit_words(fit: &FlowDelayFit) -> String {
    format!(
        "{:.0} ms at idle, falling to {:.0} ms with flow",
        fit.anchor_ms, fit.floor_ms
    )
}

/// Whether AutoTune has this fit already (the one kept with the project).
fn same_fit(a: &FlowDelayFit, b: &FlowDelayFit) -> bool {
    a.samples == b.samples
        && (a.anchor_ms - b.anchor_ms).abs() < 0.5
        && (a.floor_ms - b.floor_ms).abs() < 0.5
}

/// A step of "What happens".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Done,
    Now,
    Waiting,
}

impl AfrDelayView {
    fn heading(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let action = if self.running() {
            button("delay-stop", "Stop the Test")
                .icon(Icon::empty().path(icon::STOP))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .into_any_element()
        } else {
            primary_button("delay-start", "Start the Test")
                .icon(Icon::empty().path(icon::PLAY))
                .disabled(self.blocker.is_some())
                .when_some(self.blocker.clone(), |b, why| b.tooltip(why))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                .into_any_element()
        };
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(page_heading(
                "AFR delay test",
                "How long the wideband takes to see a change in fuel. AutoTune uses it to put \
                 each AFR reading in the cell the engine was in when that fuel burned.",
                lt,
            )))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(12.))
                    .child(action)
                    .child(
                        side_toggle("delay-side-toggle", self.set.side.open).on_click(cx.listener(
                            |this, _, _, cx| {
                                crate::ui::fold_side(
                                    &mut this.set.side,
                                    &mut this.side_fold,
                                    |v: &mut Self| &mut v.side_fold,
                                    cx,
                                )
                            },
                        )),
                    ),
            )
    }

    /// "Each test": the step, the wait, how many.
    fn each_test(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let label = |title: &'static str, hint: Option<&'static str>| {
            h_flex()
                .gap(px(6.))
                .child(title)
                .when_some(hint, |row, hint| {
                    row.child(div().text_color(colors.muted).child(format!("· {hint}")))
                })
        };
        let field = |f: Field| {
            self.input(f).map(|input| {
                number_field(input, f.units(), self.focused.contains(&f), lt).into_any_element()
            })
        };
        let until = self.set.until_stopped;
        let tests = h_flex()
            .gap(px(12.))
            .items_center()
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(switch("delay-until-stopped", until, false, lt, {
                        let me = cx.entity().downgrade();
                        move |on, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.set.until_stopped = on;
                                cx.notify();
                            });
                        }
                    }))
                    .child(div().whitespace_nowrap().child("Until I stop it")),
            )
            .child(
                div()
                    .w(px(96.))
                    .when(until, |d| d.opacity(0.4))
                    .children(field(Field::Tests)),
            );
        section_box(lt)
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .px(px(16.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex_1()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Each test"),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(length_words(&self.set)),
                    ),
            )
            .child(field_row(
                label(
                    "Add fuel",
                    Some("enough to see, small enough to drive through"),
                ),
                div().children(field(Field::Fuel)),
                false,
                false,
                lt,
            ))
            .child(field_row(
                label("For", None),
                div().children(field(Field::Hold)),
                false,
                false,
                lt,
            ))
            .child(field_row(
                label("Then wait", Some("for the mixture to settle back")),
                div().children(field(Field::Settle)),
                false,
                false,
                lt,
            ))
            .child(field_row(label("Tests", None), tests, true, false, lt))
    }

    /// The step being measured, drawn over the ones before it.
    fn step_card(&self, run: &Run, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let total = if run.total == 0 || run.total == u32::MAX {
            String::new()
        } else {
            format!(" of {}", run.total)
        };
        let mut title = format!("Step {}{total}", run.step.max(1));
        if let Some((rpm, load)) = run.at.or_else(|| {
            self.channel(&["rpm"])
                .zip(self.channel(&["map", "tps"]))
                .filter(|_| run.going())
        }) {
            title.push_str(&format!(
                " · {} rpm, {:.0} kPa",
                grouped(rpm.round() as u64),
                load
            ));
        }
        let (word, tone) = match (&run.rejection, run.unusable, run.phase) {
            (_, true, _) => (
                "Left out: throttle moved or fuel cut".to_string(),
                Tone::Warn,
            ),
            (Some(why), _, _) => (format!("No delay: {why}"), Tone::Warn),
            (None, _, Phase::Starting) => ("Getting ready".into(), Tone::Neutral),
            (None, _, Phase::Measuring) => ("Measuring".into(), Tone::Accent),
            (None, _, Phase::Settling) => ("Settling".into(), Tone::Neutral),
            (None, _, Phase::Done) => ("Done".into(), Tone::Neutral),
            (None, _, Phase::Stopped) => ("Stopped".into(), Tone::Neutral),
        };
        let key = h_flex()
            .gap(px(14.))
            .child(line_key("Measured AFR", LineLook::Live, lt))
            .child(band_key("Fuel step", lt))
            .child(line_key("Earlier steps", LineLook::Faint, lt));
        let body = match step_plot_data(run) {
            Some(plot) => div()
                .h(px(280.))
                .px(px(16.))
                .pt(px(14.))
                .pb(px(6.))
                .child(step_plot(plot, lt))
                .into_any_element(),
            None => div()
                .h(px(280.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child("Hold the engine steady: the first step shows here.")
                .into_any_element(),
        };
        section_box(lt)
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .px(px(16.))
                    .gap(px(10.))
                    .flex_wrap()
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(tag(word, tone, lt))
                    .child(div().flex_1())
                    .child(key),
            )
            .child(body)
    }

    /// "Measured so far": the delays by where the engine was, and the fit.
    fn measured(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let summary = self.summary.as_ref();
        let tests = summary.map_or(0, |s| s.tests);
        let clear = (tests > 0 && !self.running()).then(|| {
            let label = if self.clearing {
                match tests {
                    1 => "Clear 1 Test?".to_string(),
                    n => format!("Clear {n} Tests?"),
                }
            } else {
                "Clear".to_string()
            };
            h_flex()
                .gap(px(8.))
                .when(self.clearing, |row| {
                    row.child(button("delay-clear-not", "Keep Them").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.clearing = false;
                            cx.notify();
                        },
                    )))
                })
                .child(
                    button("delay-clear", label)
                        .icon(Icon::empty().path(icon::DELETE))
                        .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                )
        });
        let header = h_flex()
            .w_full()
            .min_h(px(44.))
            .px(px(16.))
            .gap(px(10.))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .text_size(lt.text(text::ROW))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Measured so far"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("Half-way delay in ms · tests, by where the engine was"),
            )
            .children(clear);
        let table = summary.map(|s| self.delay_grid(&s.table, lt));
        section_box(lt)
            .child(header)
            .children(table)
            .child(self.fit_row(lt, cx))
    }

    fn delay_grid(&self, table: &DelayTable, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let engine = self.engine_cell();
        let cols = table.rpm_edges.len() + 1;
        let rows = table.load_edges.len() + 1;
        let head_cell = |s: String| div().flex_1().min_w_0().text_center().truncate().child(s);
        let head = h_flex()
            .w_full()
            .h(px(36.))
            .px(px(12.))
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(
                div()
                    .w(px(84.))
                    .flex_shrink_0()
                    .text_right()
                    .pr(px(12.))
                    .font_family(text::NUM_FONT)
                    .child("kPa \\ rpm"),
            )
            .children((0..cols).map(|c| head_cell(bin_label(&table.rpm_edges, c))));
        let body = (0..rows).rev().map(|r| {
            h_flex()
                .w_full()
                .h(px(36.))
                .px(px(12.))
                .border_t_1()
                .border_color(colors.border)
                .text_size(lt.text(text::ROW))
                .font_family(text::NUM_FONT)
                .child(
                    div()
                        .w(px(84.))
                        .flex_shrink_0()
                        .text_right()
                        .pr(px(12.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(bin_label(&table.load_edges, r)),
                )
                .children((0..cols).map(|c| {
                    let cell = table.cells[r][c];
                    let here = engine == Some((r, c));
                    let inner = if cell.n == 0 {
                        div().text_color(colors.faint).child("—")
                    } else {
                        h_flex()
                            .gap(px(6.))
                            .child(format!("{:.0}", cell.mean_ms))
                            .child(
                                div()
                                    .text_color(colors.faint)
                                    .child(format!("· {}", cell.n)),
                            )
                    };
                    div()
                        .id(("delay-cell", r * cols + c))
                        .flex_1()
                        .min_w_0()
                        .h(px(30.))
                        .mx(px(2.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .when(here, |d| d.border_2().border_color(colors.text))
                        .child(inner)
                        .when_some(cell_tip(cell.n, cell.mean_ms, cell.range_ms), |d, tip| {
                            d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        })
                        .into_any_element()
                }))
        });
        v_flex().w_full().py(px(4.)).child(head).children(body)
    }

    /// The fit to every test, and handing it to AutoTune.
    fn fit_row(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let summary = self.summary.as_ref();
        let tests = summary.map_or(0, |s| s.tests);
        let fit = summary.and_then(|s| s.fit.as_ref());
        let saved = summary.and_then(|s| s.saved.as_ref());
        let words: AnyElement = match (fit, saved) {
            (Some(fit), _) => h_flex()
                .flex_wrap()
                .gap(px(6.))
                .child(format!("Fitted to all {tests} tests:"))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(fit_words(fit)),
                )
                .child(
                    div()
                        .text_color(colors.faint)
                        .font_family(text::NUM_FONT)
                        .child(format!("· ±{:.0} ms", fit.rms_ms)),
                )
                .into_any_element(),
            (None, Some(saved)) => div()
                .child(format!(
                    "AutoTune uses the delay kept with the project: {}. Four tests or more \
                     fit a new one.",
                    fit_words(saved)
                ))
                .into_any_element(),
            (None, None) => div()
                .text_color(colors.muted)
                .child(match tests {
                    0 => "No tests yet. Four or more, in different places, fit a delay that \
                          falls with flow."
                        .to_string(),
                    n => format!(
                        "{n} test{} so far. Four or more, in different places, fit a delay \
                         that falls with flow.",
                        if n == 1 { "" } else { "s" }
                    ),
                })
                .into_any_element(),
        };
        let used = matches!((fit, saved), (Some(f), Some(s)) if same_fit(f, s));
        let action = fit.map(|_| {
            if used {
                button("delay-used", "Used in AutoTune")
                    .icon(Icon::empty().path(icon::CHECK))
                    .disabled(true)
                    .into_any_element()
            } else {
                button(
                    "delay-use",
                    if self.using {
                        "Using…"
                    } else {
                        "Use in AutoTune"
                    },
                )
                .icon(Icon::empty().path(icon::AUTOTUNE))
                .disabled(self.using || self.running())
                .tooltip("Every AutoTune set-up takes this delay, and new ones start with it")
                .on_click(cx.listener(|this, _, _, cx| this.use_in_autotune(cx)))
                .into_any_element()
            }
        });
        h_flex()
            .w_full()
            .min_h(px(52.))
            .px(px(16.))
            .py(px(8.))
            .gap(px(12.))
            .border_t_1()
            .border_color(colors.border)
            .text_size(lt.text(text::CONTROL))
            .child(div().flex_1().min_w_0().child(words))
            .children(action)
    }

    /// "What happens": the test's steps, ticked as they go.
    fn what_happens(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let run = self.run.as_ref();
        let going = self.running();
        let summary = self.summary.as_ref();
        let filled = summary.map_or(0, |s| {
            s.table.cells.iter().flatten().filter(|c| c.n > 0).count()
        });
        let used = summary.is_some_and(|s| match (&s.fit, &s.saved) {
            (Some(f), Some(saved)) => same_fit(f, saved),
            (None, Some(_)) => true,
            _ => false,
        });
        let warm = self.warm();
        let fuel = format!(
            "Adds {} % fuel for {}, {}, and times the wideband each time.",
            num(self.set.step_pct),
            seconds_words(self.set.hold_ms as u64).replace(" s", "\u{a0}s"),
            if self.set.until_stopped {
                "again and again until you stop it".to_string()
            } else {
                match self.set.tests {
                    1 => "once".to_string(),
                    n => format!("{n} times"),
                }
            }
        );
        let held = run.is_some_and(|r| r.measured > 0);
        let steps: [(&str, String, Mark); 5] = [
            (
                "Engine warm",
                "Past its warm-up enrichment: the ECU's own fuel for a cold engine would \
                 blur the step."
                    .into(),
                match warm {
                    Some(true) => Mark::Done,
                    _ if going => Mark::Now,
                    _ => Mark::Waiting,
                },
            ),
            (
                "Hold a steady speed",
                "Anywhere you can hold it. A step taken while the throttle moves or the \
                 fuel is cut is left out."
                    .into(),
                if held {
                    Mark::Done
                } else if going {
                    Mark::Now
                } else {
                    Mark::Waiting
                },
            ),
            (
                "Fuel steps",
                fuel,
                match run.map(|r| r.phase) {
                    Some(Phase::Done) => Mark::Done,
                    _ if going => Mark::Now,
                    _ => Mark::Waiting,
                },
            ),
            (
                "Somewhere else",
                "Drive to another speed and load to fill more of the table: more flow, a \
                 shorter delay."
                    .into(),
                match filled {
                    0 => Mark::Waiting,
                    1 | 2 => Mark::Now,
                    _ => Mark::Done,
                },
            ),
            (
                "Use in AutoTune",
                "As a delay that falls with flow, fitted to every test.".into(),
                if used { Mark::Done } else { Mark::Waiting },
            ),
        ];
        let rows = steps.into_iter().map(|(title, detail, mark)| {
            let still = |path: &'static str, color: Hsla| {
                Icon::empty()
                    .path(path)
                    .size(px(16.))
                    .text_color(color)
                    .into_any_element()
            };
            let sign = match mark {
                Mark::Done => still(icon::CHECK, colors.ok),
                // It turns while a test runs, not while it waits for the
                // next drive.
                Mark::Now if going => spinner(title, 16., colors.accent).into_any_element(),
                Mark::Now => still(icon::STEP_WAITING, colors.accent),
                Mark::Waiting => still(icon::STEP_WAITING, colors.faint),
            };
            h_flex()
                .items_start()
                .gap(px(10.))
                .px(px(16.))
                .py(px(9.))
                .child(div().pt(px(2.)).child(sign))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .text_color(if mark == Mark::Waiting {
                                    colors.muted
                                } else {
                                    colors.text
                                })
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .line_height(relative(1.45))
                                .child(detail),
                        ),
                )
        });
        section_box(lt)
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .px(px(16.))
                    .border_b_1()
                    .border_color(colors.border)
                    .text_size(lt.text(text::ROW))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("What happens"),
            )
            .child(v_flex().py(px(6.)).children(rows))
    }

    fn side(&self, lt: &Lt) -> impl IntoElement {
        v_flex()
            .id("delay-side")
            .size_full()
            .overflow_y_scroll()
            .gap(px(14.))
            .child(self.what_happens(lt))
            .child(note(
                "The test only adds fuel, never takes it away. It borrows the last cell of the \
                 warm-up curve in the ECU's memory and puts it back after each step; nothing \
                 is burned.",
                lt,
            ))
            .child(warn_note(
                "Drive on a closed road or a dyno. The fuel steps are small, but the car must \
                 be held at a steady speed.",
                lt,
            ))
    }
}

/// The plot of `run`'s step now over its earlier ones, `None` before the
/// first trace.
fn step_plot_data(run: &Run) -> Option<StepPlot> {
    if run.trace.is_empty() && run.earlier.is_empty() {
        return None;
    }
    let x0 = -PLOT_BEFORE_MS;
    let x1 = (run.hold_ms + 900.0).max(1600.0);
    let shown = |t: &TracePoint| (t.t_ms as f64) >= x0 && (t.t_ms as f64) <= x1;
    let all = run
        .earlier
        .iter()
        .flatten()
        .chain(run.trace.iter())
        .filter(|t| shown(t));
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for t in all {
        lo = lo.min(t.afr);
        hi = hi.max(t.afr);
    }
    if lo > hi {
        return None;
    }
    let pad = ((hi - lo) * 0.15).max(0.2);
    let step = if hi - lo > 4.0 { 1.0 } else { 0.5 };
    let (lo, hi) = (
        ((lo - pad) / step).floor() * step,
        ((hi + pad) / step).ceil() * step,
    );
    let fx = |t: f64| ((t - x0) / (x1 - x0)) as f32;
    let fy = |v: f64| ((v - lo) / (hi - lo)) as f32;
    let line = |trace: &[TracePoint], look: LineLook| PlotLine {
        points: trace
            .iter()
            .filter(|t| shown(t))
            .map(|t| (fx(t.t_ms as f64), fy(t.afr)))
            .collect(),
        look,
    };
    let mut lines: Vec<PlotLine> = run
        .earlier
        .iter()
        .map(|t| line(t, LineLook::Faint))
        .collect();
    lines.push(line(&run.trace, LineLook::Live));
    let mut y_ticks = Vec::new();
    let mut v = lo;
    while v <= hi + 1e-9 {
        y_ticks.push((fy(v), SharedString::from(format!("{v:.1}"))));
        v += step;
    }
    let tick = if x1 - x0 > 2500.0 { 500.0 } else { 200.0 };
    let mut x_ticks = Vec::new();
    let mut t = (x0 / tick).ceil() * tick;
    while t <= x1 {
        let label = if t == 0.0 {
            "0 s".to_string()
        } else {
            format!("{:+.1} s", t / 1000.0)
        };
        x_ticks.push((fx(t), SharedString::from(label)));
        t += tick;
    }
    Some(StepPlot {
        lines,
        band: Some((fx(0.0), fx(run.hold_ms))),
        mark: run
            .delay
            .filter(|_| !run.unusable)
            .map(|d| (fx(d), SharedString::from(format!("Half-way: {d:.0} ms")))),
        x_ticks,
        y_ticks,
    })
}

impl Render for AfrDelayView {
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
        let mut main = v_flex().w_full().gap(px(16.)).child(self.heading(&lt, cx));
        if let Some(why) = self.blocker.clone().filter(|_| !self.running()) {
            main = main.child(note(why, &lt));
        }
        if let Some(problem) = self.problem.clone() {
            main = main.child(warn_note(problem, &lt));
        }
        match self.run.as_ref().filter(|r| r.going()) {
            Some(run) => main = main.child(self.step_card(run, &lt)),
            None => {
                if let Some(ended) = self.ended.clone() {
                    main = main.child(note(ended, &lt));
                }
                main = main.child(self.each_test(&lt, cx));
            }
        }
        main = main.child(self.measured(&lt, cx));
        let side = self.side_fold.drawn(&self.set.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.set.side.width + GAP))
                .when(!self.side_fold.moving(), |c| c.max_w(relative(0.5)))
                .h_full()
                .flex_shrink_0()
                .pl(px(GAP))
                .child(self.side(&lt))
                .child(
                    side_edge(
                        "delay-side-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.set.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.set.side.width = SideColumn::default().width;
                                cx.notify();
                            });
                        },
                    )
                    .left(px(10.)),
                );
            self.side_fold
                .wrap("delay-side-reveal", self.set.side.width + GAP, column)
        });
        div()
            .id("delay-page")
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
                            this.set.side.width = drag.width_at(e.position.x);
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
                // Over the page, not sizing it (the pane scrolls what is
                // taller than it): the main column scrolls on its own.
                h_flex()
                    .absolute()
                    .inset_0()
                    .items_start()
                    .px(px(24.))
                    .py(px(18.))
                    .child(
                        div()
                            .id("delay-main")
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

impl Drop for AfrDelayView {
    /// The tab closed: a test running stops (its step is put back).
    fn drop(&mut self) {
        if self.running() {
            drop(
                self.backend
                    .run(|b| async move { b.abort_afr_delay_test().await }),
            );
        }
    }
}

/// A made-up run for the screenshots (`LIBRETUNE_DEBUG_DELAY`): the
/// progress a test on a warm engine reports.
#[cfg(debug_assertions)]
pub fn debug_run(steps: u32) -> Vec<DelayTestProgress> {
    let plain = |phase: &str, step: u32| DelayTestProgress {
        phase: phase.into(),
        step,
        total_steps: 5,
        applied_value: 112.0,
        baseline_value: 100.0,
        message: String::new(),
        measured_delay_ms: None,
        measured_rpm: None,
        measured_load: None,
        rejection: None,
        trace: Vec::new(),
        unusable: false,
    };
    // AFR 14.7 falling to 13.1, half-way at `delay`, with a little ripple.
    let trace = |delay: f64, seed: f64| -> Vec<TracePoint> {
        (-30..=70)
            .map(|i| {
                let t = i as f64 * 30.0;
                let ripple = 0.04 * ((t / 90.0) + seed).sin();
                let fall = 1.0 / (1.0 + (-(t - delay) / 45.0).exp());
                let back = 1.0 / (1.0 + (-(t - 1000.0 - delay) / 60.0).exp());
                TracePoint {
                    t_ms: t as i64,
                    afr: 14.7 - 1.6 * fall + 1.6 * back + ripple,
                    pw: None,
                }
            })
            .collect()
    };
    let mut out = vec![plain("starting", 0)];
    for step in 1..=steps {
        out.push(plain("enriching", step));
        let mut p = plain("settling", step);
        let delay = 250.0 - step as f64 * 6.0;
        p.trace = trace(delay, step as f64);
        p.measured_delay_ms = Some(delay);
        p.measured_rpm = Some(2940.0);
        p.measured_load = Some(52.0);
        out.push(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        bin_label, debug_run, ended_words, length_words, num, parse, seconds_words, step_plot_data,
        Field, Run, SavedDelay,
    };
    use libretune_backend::afr_delay_test::{DelayTestProgress, MAX_STEP_PERCENT, MIN_HOLD_MS};

    #[test]
    fn the_set_up_keeps_to_what_the_test_takes() {
        let mut s = SavedDelay::default();
        Field::Fuel.set(&mut s, -40.0);
        assert_eq!(s.step_pct, MAX_STEP_PERCENT, "never leaner, never more");
        Field::Hold.set(&mut s, 50.0);
        assert_eq!(s.hold_ms, MIN_HOLD_MS as f64);
        Field::Tests.set(&mut s, 0.0);
        assert_eq!(s.tests, 1);
        assert_eq!(num(12.0), "12");
        assert_eq!(parse(" 1,5 "), Some(1.5));
        assert_eq!(parse("x"), None);
    }

    #[test]
    fn the_words_read_well() {
        assert_eq!(bin_label(&[40.0, 60.0, 80.0, 100.0], 0), "under 40");
        assert_eq!(bin_label(&[1200.0, 2000.0], 1), "1 200–2 000");
        assert_eq!(bin_label(&[40.0, 60.0, 80.0, 100.0], 4), "100 +");
        assert_eq!(seconds_words(5_500), "6 s");
        assert_eq!(seconds_words(100_000), "1 min 40 s");
        assert_eq!(seconds_words(120_000), "2 min");
        let s = SavedDelay::default();
        assert_eq!(length_words(&s), "About 6 s a test, 28 s for 5");
        let s = SavedDelay {
            until_stopped: true,
            ..s
        };
        assert_eq!(length_words(&s), "About 6 s a test, until you stop it");
    }

    #[test]
    fn a_run_follows_the_progress() {
        let mut run = Run::new(5, 1000.0);
        for p in debug_run(2) {
            run.take(&p);
        }
        assert_eq!(run.step, 2);
        assert_eq!(run.measured, 2);
        assert_eq!(run.earlier.len(), 1, "the first step drawn faint");
        assert_eq!(run.at, Some((2940.0, 52.0)));
        let plot = step_plot_data(&run).expect("a trace to draw");
        assert_eq!(plot.lines.len(), 2);
        let (from, to) = plot.band.unwrap();
        assert!(from > 0.0 && to > from);
        assert!(plot.mark.unwrap().1.starts_with("Half-way: 238 ms"));

        let mut end = DelayTestProgress {
            phase: "aborted".into(),
            ..debug_run(1)[0].clone()
        };
        end.step = 2;
        run.take(&end);
        assert!(!run.going());
        assert_eq!(
            ended_words(&run),
            "Stopped after 2 steps; 2 measured a delay. The fuel is back as it was, and \
             nothing was burned."
        );
    }

    #[test]
    fn saved_set_up_reads_back() {
        let s = SavedDelay {
            step_pct: 8.0,
            until_stopped: true,
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SavedDelay>(&json).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<SavedDelay>("{}").unwrap(),
            SavedDelay::default()
        );
    }
}
