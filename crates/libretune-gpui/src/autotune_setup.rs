//! AutoTune before starting (M7, step 2): the tab's Start opens this page
//! in place of the grid. At the top, what is wrong with the set-up, each
//! with the change that settles it; under that, what AutoTune will do, a
//! row each (the target, which samples are kept, weighting, how far a cell
//! may move, the delay) that opens to edit.
//!
//! The checks are the backend's preflight, asked again a moment after each
//! change; a fix is applied by the backend's `AutoTuneSetup::apply`. The
//! set-up is kept per table by the backend, saved a moment after each
//! change and when the page closes.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::autotune_preflight::PreflightReport;
use libretune_backend::autotune_setup::AutoTuneSetup;
use libretune_core::autotune::preflight::{Finding, Fix, Severity, Topic};
use libretune_core::autotune::HitWeighting;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, field_row, menu_row, note, number_field, page_heading, primary_button, section_box,
    section_header, segmented, select_button, switch, tag, text_field, warn_note, Tone,
};
use crate::workspace::Workspace;

/// How long after a change the set-up is checked again.
const CHECK_AFTER: Duration = Duration::from_millis(250);
/// How long after a change it is saved.
const SAVE_AFTER: Duration = Duration::from_millis(600);
/// The page's column.
const PAGE_W: f32 = 900.0;
/// A delay picked when a mode needs one and none is set, ms.
const DELAY_GUESS: f64 = 250.0;

/// A row of "What AutoTune will do".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Row {
    Target,
    Samples,
    Weighting,
    Limits,
    Delay,
}

impl Row {
    const ALL: [Row; 5] = [
        Row::Target,
        Row::Samples,
        Row::Weighting,
        Row::Limits,
        Row::Delay,
    ];

    fn of(topic: Topic) -> Option<Row> {
        match topic {
            Topic::Target => Some(Row::Target),
            Topic::Samples => Some(Row::Samples),
            Topic::Limits => Some(Row::Limits),
            Topic::Delay => Some(Row::Delay),
            Topic::Table | Topic::Session => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Row::Target => "Aim for",
            Row::Samples => "Samples kept",
            Row::Weighting => "Weighting",
            Row::Limits => "At most",
            Row::Delay => "Delay",
        }
    }
}

/// A number in the set-up that has a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    TargetAfr,
    MinClt,
    MinRpm,
    MaxRpm,
    TpsRate,
    SteadyMs,
    BaseWeight,
    MinChange,
    MaxPct,
    MaxAbs,
    MinCell,
    MaxCell,
    /// The fixed delay, or the flow-scaled one's at idle.
    DelayMs,
    FloorMs,
}

impl Field {
    const ALL: [Field; 14] = [
        Field::TargetAfr,
        Field::MinClt,
        Field::MinRpm,
        Field::MaxRpm,
        Field::TpsRate,
        Field::SteadyMs,
        Field::BaseWeight,
        Field::MinChange,
        Field::MaxPct,
        Field::MaxAbs,
        Field::MinCell,
        Field::MaxCell,
        Field::DelayMs,
        Field::FloorMs,
    ];

    fn get(self, s: &AutoTuneSetup) -> f64 {
        match self {
            Field::TargetAfr => s.settings.target_afr,
            Field::MinClt => s.filters.min_clt,
            Field::MinRpm => s.filters.min_rpm,
            Field::MaxRpm => s.filters.max_rpm,
            Field::TpsRate => s.filters.max_tps_rate,
            Field::SteadyMs => s.filters.min_steady_ms as f64,
            Field::BaseWeight => s.settings.base_weight,
            Field::MinChange => s.settings.min_change,
            Field::MaxPct => s.authority.max_cell_percentage_change,
            Field::MaxAbs => s.authority.max_cell_value_change,
            Field::MinCell => s.authority.min_cell_value,
            Field::MaxCell => s.authority.max_cell_value,
            Field::DelayMs => s.settings.lambda_delay_ms,
            Field::FloorMs => s.settings.lambda_delay_floor_ms,
        }
    }

    fn set(self, s: &mut AutoTuneSetup, v: f64) {
        match self {
            Field::TargetAfr => s.settings.target_afr = v,
            Field::MinClt => s.filters.min_clt = v,
            Field::MinRpm => s.filters.min_rpm = v,
            Field::MaxRpm => s.filters.max_rpm = v,
            Field::TpsRate => s.filters.max_tps_rate = v,
            Field::SteadyMs => s.filters.min_steady_ms = v.max(0.0).round() as u64,
            Field::BaseWeight => s.settings.base_weight = v.max(0.0),
            Field::MinChange => s.settings.min_change = v.max(0.0),
            Field::MaxPct => s.authority.max_cell_percentage_change = v,
            Field::MaxAbs => s.authority.max_cell_value_change = v,
            Field::MinCell => s.authority.min_cell_value = v,
            Field::MaxCell => s.authority.max_cell_value = v,
            Field::DelayMs => s.settings.lambda_delay_ms = v.max(0.0),
            Field::FloorMs => s.settings.lambda_delay_floor_ms = v.max(0.0),
        }
    }
}

/// How the delay is worked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelayMode {
    /// The built-in curve by RPM.
    BuiltIn,
    Fixed,
    /// Falls as exhaust flow rises.
    Flow,
}

impl DelayMode {
    fn of(s: &AutoTuneSetup) -> Self {
        if s.settings.lambda_delay_flow_scaled {
            DelayMode::Flow
        } else if s.settings.lambda_delay_ms > 0.0 {
            DelayMode::Fixed
        } else {
            DelayMode::BuiltIn
        }
    }

    /// Switch `s` to this mode, keeping the delay it had where it can.
    fn apply(self, s: &mut AutoTuneSetup) {
        let st = &mut s.settings;
        match self {
            DelayMode::BuiltIn => {
                st.lambda_delay_flow_scaled = false;
                st.lambda_delay_ms = 0.0;
            }
            DelayMode::Fixed | DelayMode::Flow => {
                st.lambda_delay_flow_scaled = self == DelayMode::Flow;
                if st.lambda_delay_ms <= 0.0 {
                    st.lambda_delay_ms = DELAY_GUESS;
                }
            }
        }
    }
}

/// A number as typed: no trailing zeros, at most three decimals.
fn num(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

/// A typed number, `None` while it isn't one.
fn parse(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// The primary button: fix what can be fixed first, or start, "anyway"
/// when something that can't be fixed here stops it working.
fn start_label(fixable: usize, blocked: bool) -> String {
    match fixable {
        0 if blocked => "Start Anyway".into(),
        0 => "Start".into(),
        1 => "Fix It and Start".into(),
        2 => "Fix Both and Start".into(),
        n => format!("Fix {n} and Start"),
    }
}

/// The primary button for a log: fix first, or run on it.
fn run_label(fixable: usize, blocked: bool) -> String {
    match fixable {
        0 if blocked => "Run Anyway".into(),
        0 => "Run on the Log".into(),
        1 => "Fix It and Run".into(),
        2 => "Fix Both and Run".into(),
        n => format!("Fix {n} and Run"),
    }
}

fn weighting_name(w: HitWeighting) -> &'static str {
    match w {
        HitWeighting::Uniform => "Every sample alike",
        HitWeighting::CellProximity => "Nearer the centre counts more",
        HitWeighting::CellProximitySquared => "Much more near the centre",
        HitWeighting::CellCentreOnly => "Only near the centre",
    }
}

/// What a finding's fix button says.
fn fix_label(fix: &Fix, temp: &str, titles: &HashMap<String, String>) -> String {
    match fix {
        Fix::MinClt { value } => format!("Use {} {temp}", num(*value)),
        Fix::RpmWindow { min, max } => format!("Use {}–{} rpm", num(*min), num(*max)),
        Fix::TpsRate { value } => format!("Use {} %/s", num(*value)),
        Fix::Authority { abs, pct } => format!("Use {} and {} %", num(*abs), num(*pct)),
        Fix::SwapRails => "Swap Them".into(),
        Fix::TargetTable { name } => {
            format!("Use {}", titles.get(name).map_or(name.as_str(), |t| t))
        }
        Fix::FlowDelay { .. } => "Use the Measured Delay".into(),
    }
}

/// What the page tells the tab.
pub enum SetupEvent {
    /// Closed without starting.
    Cancel,
    /// A session started.
    Started,
    /// A row was opened or closed (kept with the tab).
    Opened(Option<Row>),
    /// The set-up kept, to run the log on again.
    RunLog,
}

pub struct SetupPage {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    table: String,
    title: String,
    second: Option<(String, String)>,
    /// The table's units, for its values.
    units: String,
    setup: Option<AutoTuneSetup>,
    report: Option<PreflightReport>,
    open: Option<Row>,
    inputs: HashMap<Field, Entity<InputState>>,
    custom: Option<Entity<InputState>>,
    /// The fields focused, as of the last drawing.
    focused: std::collections::HashSet<Field>,
    custom_focused: bool,
    /// A change not saved yet.
    unsaved: bool,
    starting: bool,
    problem: Option<String>,
    /// The set-up for running a log (its name), not for a drive.
    for_log: Option<String>,
    _check: Task<()>,
    _save: Task<()>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SetupEvent> for SetupPage {}

impl SetupPage {
    /// The page for `table` (`title`, values in `units`), with `second`
    /// (name, title) tuned in the same drive; `open` the row left open.
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        table: (String, String),
        units: String,
        second: Option<(String, String)>,
        open: Option<Row>,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = table.0.clone();
        let read = backend.run(move |b| async move { b.autotune_setup(name).await });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match read.and_then(|r| r.map_err(|e| e.to_string())) {
                    Ok(setup) => this.setup = Some(setup),
                    Err(e) => this.problem = Some(format!("The set-up couldn't be read: {e}")),
                }
                this.check_soon(Duration::ZERO, cx);
                cx.notify();
            });
        })
        .detach();
        Self {
            backend,
            workspace,
            table: table.0,
            title: table.1,
            second,
            units,
            setup: None,
            report: None,
            open,
            inputs: HashMap::new(),
            custom: None,
            focused: Default::default(),
            custom_focused: false,
            unsaved: false,
            starting: false,
            problem: None,
            for_log: None,
            _check: Task::ready(()),
            _save: Task::ready(()),
            _subs: Vec::new(),
        }
    }

    /// The set-up for running the log `name` again: kept as it's edited,
    /// and its button runs the log, connected or not.
    pub fn for_log(mut self, name: String) -> Self {
        self.for_log = Some(name);
        self
    }

    fn connected(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).connected())
    }

    /// The findings worth showing (not the notes), worst first.
    fn findings(&self) -> Vec<&Finding> {
        self.report.as_ref().map_or_else(Vec::new, |r| {
            r.findings
                .iter()
                .filter(|f| f.severity != Severity::Info)
                .collect()
        })
    }

    fn fixes(&self) -> Vec<Fix> {
        self.findings()
            .into_iter()
            .filter_map(|f| f.fix.clone())
            .collect()
    }

    fn temp(&self) -> &'static str {
        match self.report.as_ref().map(|r| r.celsius) {
            Some(true) => "°C",
            Some(false) => "°F",
            None => "°",
        }
    }

    /// Check the set-up again after `after`.
    fn check_soon(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        let (backend, table) = (self.backend.clone(), self.table.clone());
        self._check = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let report = backend
                .run(move |b| async move { b.preflight_setup(table, setup).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match report.and_then(|r| r.map_err(|e| e.to_string())) {
                    Ok(r) => this.report = Some(r),
                    Err(e) => this.problem = Some(format!("The set-up couldn't be checked: {e}")),
                }
                cx.notify();
            });
        });
    }

    fn save_soon(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        self.unsaved = true;
        let (backend, table) = (self.backend.clone(), self.table.clone());
        self._save = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let saved = backend
                .run(move |b| async move { b.save_autotune_setup(table, setup).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.unsaved = false;
                if let Err(e) = saved.and_then(|r| r.map_err(|e| e.to_string())) {
                    this.problem = Some(e);
                    cx.notify();
                }
            });
        });
    }

    /// Save a change not saved yet, now (the page is closing).
    fn save_now(&mut self) {
        if !self.unsaved {
            return;
        }
        let Some(setup) = self.setup.clone() else {
            return;
        };
        self.unsaved = false;
        self._save = Task::ready(());
        let table = self.table.clone();
        let saved = self
            .backend
            .run(move |b| async move { b.save_autotune_setup(table, setup).await });
        std::mem::drop(saved);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.check_soon(CHECK_AFTER, cx);
        self.save_soon(SAVE_AFTER, cx);
        cx.notify();
    }

    /// Change the set-up from outside its fields, and show it in them.
    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut AutoTuneSetup),
    ) {
        let Some(setup) = self.setup.as_mut() else {
            return;
        };
        change(setup);
        self.show_in_fields(window, cx);
        self.changed(cx);
    }

    /// The fields say what the set-up holds (after a fix or a mode),
    /// except the one being typed in.
    fn show_in_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        for (field, input) in &self.inputs {
            // Not the one being typed in: "-" or "1." is on its way.
            if input.read(cx).focus_handle(cx).is_focused(window) {
                continue;
            }
            let v = field.get(&setup);
            let shows = parse(&input.read(cx).value());
            if shows.is_none_or(|s| (s - v).abs() > 1e-9) {
                input.update(cx, |i, cx| i.set_value(num(v), window, cx));
            }
        }
    }

    fn typed(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(input) = self.inputs.get(&field) else {
            return;
        };
        let Some(v) = parse(&input.read(cx).value()) else {
            return;
        };
        let Some(setup) = self.setup.as_mut() else {
            return;
        };
        if (field.get(setup) - v).abs() > 1e-9 {
            field.set(setup, v);
            self.changed(cx);
        }
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        if !self.inputs.is_empty() {
            return;
        }
        for field in Field::ALL {
            let input =
                cx.new(|cx| InputState::new(window, cx).default_value(num(field.get(&setup))));
            self._subs
                .push(cx.subscribe(&input, move |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        this.typed(field, cx);
                    }
                }));
            self.inputs.insert(field, input);
        }
        let custom = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. gear > 2")
                .default_value(setup.filters.custom_filter.clone().unwrap_or_default())
        });
        self._subs
            .push(cx.subscribe(&custom, |this, input, e: &InputEvent, cx| {
                if !matches!(e, InputEvent::Change) {
                    return;
                }
                let text = input.read(cx).value().trim().to_string();
                let rule = (!text.is_empty()).then_some(text);
                if let Some(setup) = this.setup.as_mut() {
                    if setup.filters.custom_filter != rule {
                        setup.filters.custom_filter = rule;
                        this.changed(cx);
                    }
                }
            }));
        self.custom = Some(custom);
    }

    fn toggle(&mut self, row: Row, cx: &mut Context<Self>) {
        self.open = if self.open == Some(row) {
            None
        } else {
            Some(row)
        };
        cx.emit(SetupEvent::Opened(self.open));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.save_now();
        cx.emit(SetupEvent::Cancel);
    }

    /// Start, after making every fix offered when `fix_first`.
    fn start(&mut self, fix_first: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        if fix_first {
            let fixes = self.fixes();
            self.edit(window, cx, |s| fixes.iter().for_each(|f| s.apply(f)));
        }
        let Some(setup) = self.setup.clone() else {
            return;
        };
        if self.for_log.is_some() {
            let table = self.table.clone();
            let saved = self
                .backend
                .run(move |b| async move { b.save_autotune_setup(table, setup).await });
            self.unsaved = false;
            self.starting = true;
            cx.spawn(async move |this, cx| {
                let result = saved.await;
                let _ = this.update(cx, |this, cx| {
                    this.starting = false;
                    match result.and_then(|r| r.map_err(|e| e.to_string())) {
                        Ok(()) => cx.emit(SetupEvent::RunLog),
                        Err(e) => this.problem = Some(format!("The set-up wasn't kept: {e}")),
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.unsaved = true;
        self.save_now();
        self.starting = true;
        self.problem = None;
        cx.notify();
        let table = self.table.clone();
        let second = self.second.as_ref().map(|s| s.0.clone());
        // Kept first: a session starts with the table's kept set-up (its
        // locked cells too).
        let started = self.backend.run(move |b| async move {
            b.save_autotune_setup(table.clone(), setup).await?;
            b.start_autotune_setup(table, second).await
        });
        cx.spawn(async move |this, cx| {
            let result = started.await;
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                match result.and_then(|r| r.map_err(|e| e.to_string())) {
                    Ok(()) => cx.emit(SetupEvent::Started),
                    Err(e) => this.problem = Some(format!("AutoTune didn't start: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// The words.
impl SetupPage {
    fn table_title<'a>(&'a self, name: &'a str) -> &'a str {
        self.report
            .as_ref()
            .and_then(|r| r.target_titles.get(name))
            .map_or(name, |t| t.as_str())
    }

    /// The target, in a line.
    fn target_line(&self, s: &AutoTuneSetup) -> String {
        let resolved = self
            .report
            .as_ref()
            .and_then(|r| r.resolved_target_table.as_deref());
        match (resolved, self.report.as_ref().and_then(|r| r.target_range)) {
            (Some(t), Some((lo, hi))) => {
                let (lo, hi, u) = if hi <= 1.6 {
                    (format!("{lo:.2}"), format!("{hi:.2}"), "λ")
                } else {
                    (format!("{lo:.1}"), format!("{hi:.1}"), "AFR")
                };
                format!("{}: {lo}–{hi} {u}, cell by cell.", self.table_title(t))
            }
            (Some(t), None) => format!("{}, cell by cell.", self.table_title(t)),
            (None, _) => format!(
                "{} AFR in every cell: no AFR target table.",
                num(s.settings.target_afr)
            ),
        }
    }

    fn samples_line(&self, s: &AutoTuneSetup) -> String {
        let f = &s.filters;
        let mut parts = vec![
            format!("Coolant above {} {}", num(f.min_clt), self.temp()),
            format!("{}–{} rpm", num(f.min_rpm), num(f.max_rpm)),
            format!("throttle under {} %/s", num(f.max_tps_rate)),
        ];
        if f.min_steady_ms > 0 {
            parts.push(format!("steady for {} ms", f.min_steady_ms));
        }
        parts.push(if f.exclude_accel_enrich {
            "no fuel cut or enrichment".into()
        } else {
            "no fuel cut".into()
        });
        let on = f.declared.iter().filter(|d| d.enabled).count();
        if on > 0 {
            parts.push(if on == 1 {
                "the definition's rule".into()
            } else {
                format!("the definition's {on} rules")
            });
        }
        if f.custom_filter.is_some() {
            parts.push("your own rule".into());
        }
        parts.join(" · ")
    }

    fn weighting_line(&self, s: &AutoTuneSetup) -> String {
        let st = &s.settings;
        let say = if st.base_weight > 0.0 {
            format!(
                "a cell has its full say after {} samples",
                num(st.base_weight)
            )
        } else {
            "a cell has its full say from the first sample".into()
        };
        let still = if st.min_change > 0.0 {
            format!("; changes under {} are left alone", num(st.min_change))
        } else {
            String::new()
        };
        format!("{}: {say}{still}.", weighting_name(st.hit_weighting))
    }

    fn limits_line(&self, s: &AutoTuneSetup) -> String {
        let a = &s.authority;
        format!(
            "±{} % or {} a pass; cells stay between {} and {}.",
            num(a.max_cell_percentage_change),
            num(a.max_cell_value_change),
            num(a.min_cell_value.min(a.max_cell_value)),
            num(a.min_cell_value.max(a.max_cell_value)),
        )
    }

    fn delay_line(&self, s: &AutoTuneSetup) -> String {
        let st = &s.settings;
        match DelayMode::of(s) {
            DelayMode::BuiltIn => "The built-in curve by RPM: 200 ms, falling to 50 ms.".into(),
            DelayMode::Fixed => format!("{} ms everywhere.", num(st.lambda_delay_ms)),
            DelayMode::Flow => format!(
                "Falls with exhaust flow: {} ms at idle, toward {} ms.",
                num(st.lambda_delay_ms),
                num(st.lambda_delay_floor_ms)
            ),
        }
    }

    /// A finding in the user's words: a title, a line, and what changes.
    fn words(&self, f: &Finding, s: &AutoTuneSetup) -> (String, String, Option<String>) {
        let temp = self.temp();
        let target = self
            .report
            .as_ref()
            .and_then(|r| r.resolved_target_table.as_deref())
            .map(|t| self.table_title(t).to_string());
        let to = |from: String, fix: &Option<Fix>, to: String| {
            fix.as_ref().map(|_| format!("{from} → {to}"))
        };
        match f.code.as_str() {
            "min_clt_units" => {
                let clt = num(s.filters.min_clt);
                let (title, line) = if f.severity == Severity::Blocker {
                    (
                        "The coolant filter is above boiling".to_string(),
                        format!(
                            "Samples are kept only above {clt} {temp}, so none can pass. \
                             This definition reads {temp}."
                        ),
                    )
                } else {
                    (
                        "The coolant filter lets in a cold engine".to_string(),
                        format!(
                            "Samples are kept from {clt} {temp}, while the engine is still \
                             warming up; those read rich."
                        ),
                    )
                };
                let fixed = match &f.fix {
                    Some(Fix::MinClt { value }) => format!("{} {temp}", num(*value)),
                    _ => String::new(),
                };
                (title, line, to(format!("{clt} {temp}"), &f.fix, fixed))
            }
            "rpm_window_empty" => (
                "The RPM range is empty".into(),
                format!(
                    "Samples are kept between {} and {} rpm, so none can pass.",
                    num(s.filters.min_rpm),
                    num(s.filters.max_rpm)
                ),
                None,
            ),
            "tps_rate_inert" => (
                "Throttle changes aren't left out".into(),
                "Tip-ins and lift-offs would count as steady driving, though they carry \
                 enrichment, not the fuel a cell needs."
                    .into(),
                None,
            ),
            "authority_zero" => (
                "AutoTune can't move any cell".into(),
                format!(
                    "A cell may move by at most {} or {} % a pass.",
                    num(s.authority.max_cell_value_change),
                    num(s.authority.max_cell_percentage_change)
                ),
                None,
            ),
            "rails_reversed" => (
                "The cell limits are the wrong way round".into(),
                format!(
                    "The lowest is {}, the highest {}.",
                    num(s.authority.min_cell_value),
                    num(s.authority.max_cell_value)
                ),
                None,
            ),
            "target_table_missing" => (
                "There's no AFR target table".into(),
                format!(
                    "Every cell would aim for {} AFR, full load too, where the engine \
                     should run richer.",
                    num(s.settings.target_afr)
                ),
                None,
            ),
            "target_table_shape" => (
                "The AFR target table doesn't match".into(),
                format!(
                    "{} isn't the shape of {}, so the cells past its end would aim for {} \
                     AFR.",
                    target.unwrap_or_default(),
                    self.title,
                    num(s.settings.target_afr)
                ),
                None,
            ),
            "target_table_empty" => (
                "The AFR target table reads all zeros".into(),
                format!(
                    "{} hasn't been read from the ECU yet.",
                    target.unwrap_or_default()
                ),
                None,
            ),
            "target_table_range" => (
                "The AFR target values look wrong".into(),
                format!(
                    "{} reads neither as AFR nor as lambda: check its scaling.",
                    target.unwrap_or_default()
                ),
                None,
            ),
            "ve_table_unreadable" => (
                format!("{} couldn't be read", self.title),
                "There's nothing to correct from.".into(),
                None,
            ),
            "ve_table_zero" => (
                format!("{} is all zeros", self.title),
                "The tune hasn't been read from the ECU, or this is the wrong table.".into(),
                None,
            ),
            "ve_table_scale" => (
                format!("{}'s values look too large", self.title),
                "Check the table's scaling.".into(),
                None,
            ),
            "delay_default_curve" => match &f.fix {
                Some(Fix::FlowDelay {
                    anchor_ms,
                    floor_ms,
                }) => (
                    "Using the built-in delay".into(),
                    "A curve by RPM alone. The delay tests on this car fit one that falls \
                     with exhaust flow."
                        .into(),
                    Some(format!(
                        "200 → 50 ms by RPM → {} ms at idle, falling to {} ms",
                        num(anchor_ms.round()),
                        num(floor_ms.round())
                    )),
                ),
                _ => (
                    "Using the built-in delay".into(),
                    "A curve by RPM alone, 200 ms falling to 50 ms; a real exhaust is often \
                     slower, which credits readings to cells the engine has left. Tools › \
                     AFR Delay Test measures this car's."
                        .into(),
                    None,
                ),
            },
            _ => (f.title.clone(), f.detail.clone(), None),
        }
    }
}

// Drawing.
impl SetupPage {
    fn heading(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.connected(cx);
        let fixable = self.fixes().len();
        let blocked = self
            .findings()
            .iter()
            .any(|f| f.severity == Severity::Blocker);
        let ready = self.setup.is_some() && self.report.is_some() && !self.starting;
        let for_log = self.for_log.is_some();
        let title = match (&self.for_log, &self.second) {
            (Some(log), _) => format!("Settings for AutoTune on {log}"),
            (None, Some((_, second))) => format!("Start AutoTune on {} and {second}", self.title),
            (None, None) => format!("Start AutoTune on {}", self.title),
        };
        let subtitle = if for_log {
            format!(
                "Kept with {}, for driving too. The log is run again with them.",
                self.title
            )
        } else {
            "Checked against this tune before you drive. Nothing is sent to the ECU \
             until you review the changes."
                .to_string()
        };
        let primary = if for_log {
            primary_button(
                "autotune-setup-run-log",
                if self.starting {
                    "Running…".to_string()
                } else {
                    run_label(fixable, blocked)
                },
            )
            .icon(Icon::empty().path(icon::PLAY))
            .disabled(!ready)
            .on_click(cx.listener(move |this, _, window, cx| this.start(fixable > 0, window, cx)))
        } else if !connected {
            primary_button("autotune-setup-connect", "Connect…")
                .icon(Icon::empty().path(icon::CONNECTION))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(w) = this.workspace.upgrade() {
                        w.update(cx, |w, cx| w.open_connect(cx));
                    }
                }))
        } else {
            primary_button(
                "autotune-setup-start",
                if self.starting {
                    "Starting…".to_string()
                } else {
                    start_label(fixable, blocked)
                },
            )
            .icon(Icon::empty().path(icon::PLAY))
            .disabled(!ready)
            .on_click(cx.listener(move |this, _, window, cx| this.start(fixable > 0, window, cx)))
        };
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(page_heading(title, subtitle, lt)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(8.))
                    .child(
                        button("autotune-setup-cancel", "Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    // Only beside "Fix … and Start": starting without the fixes.
                    .when((connected || for_log) && fixable > 0, |row| {
                        row.child(
                            button(
                                "autotune-setup-anyway",
                                if for_log {
                                    "Run Anyway"
                                } else {
                                    "Start Anyway"
                                },
                            )
                            .disabled(!ready)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start(false, window, cx)),
                            ),
                        )
                    })
                    .child(primary),
            )
    }

    fn mark(severity: Option<Severity>, lt: &Lt) -> AnyElement {
        let c = lt.colors;
        let (name, color) = match severity {
            Some(Severity::Blocker) => (IconName::CircleX, c.danger),
            Some(Severity::Warning) => (IconName::TriangleAlert, c.warn),
            _ => (IconName::Check, c.ok),
        };
        div()
            .w(px(18.))
            .flex_shrink_0()
            .pt(px(1.))
            .text_color(color)
            .child(Icon::new(name).size_4())
            .into_any_element()
    }

    fn caption(text: impl Into<SharedString>, lt: &Lt) -> Div {
        div()
            .mt(px(2.))
            .text_size(lt.text(text::SMALL))
            .line_height(relative(1.45))
            .text_color(lt.colors.muted)
            .child(text.into())
    }

    fn findings_box(&self, s: &AutoTuneSetup, lt: &Lt, cx: &mut Context<Self>) -> Option<Div> {
        let findings = self.findings();
        if findings.is_empty() {
            return None;
        }
        let colors = lt.colors;
        let blockers = findings
            .iter()
            .filter(|f| f.severity == Severity::Blocker)
            .count();
        let warnings = findings.len() - blockers;
        let titles = self
            .report
            .as_ref()
            .map(|r| r.target_titles.clone())
            .unwrap_or_default();
        let mut header = section_header(
            if blockers > 0 {
                "Won't work yet"
            } else {
                "Worth checking"
            },
            lt,
        )
        .gap(px(8.));
        if blockers > 0 {
            header = header.child(tag(format!("{blockers} to fix"), Tone::Danger, lt));
        }
        if warnings > 0 && blockers > 0 {
            header = header.child(tag(format!("{warnings} worth checking"), Tone::Warn, lt));
        }
        let rows = findings.into_iter().enumerate().map(|(i, f)| {
            let (title, line, change) = self.words(f, s);
            let action: Option<AnyElement> = match (&f.fix, Row::of(f.topic)) {
                (Some(fix), _) => {
                    let fix = fix.clone();
                    Some(
                        button(("autotune-fix", i), fix_label(&fix, self.temp(), &titles))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let fix = fix.clone();
                                this.edit(window, cx, move |s| s.apply(&fix));
                            }))
                            .into_any_element(),
                    )
                }
                (None, Some(row)) => Some(
                    Button::new(("autotune-finding-edit", i))
                        .ghost()
                        .label(if self.open == Some(row) {
                            "Done"
                        } else {
                            "Edit"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(row, cx)))
                        .into_any_element(),
                ),
                (None, None) => None,
            };
            h_flex()
                .w_full()
                .items_start()
                .gap(px(12.))
                .px(px(16.))
                .py(px(11.))
                .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                .child(Self::mark(Some(f.severity), lt))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .child(Self::caption(line, lt))
                        .children(change.map(|c| {
                            div()
                                .mt(px(6.))
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(c)
                        })),
                )
                .children(action.map(|a| div().flex_shrink_0().child(a)))
        });
        Some(section_box(lt).child(header).children(rows))
    }

    fn worst(&self, row: Row) -> Option<Severity> {
        self.findings()
            .into_iter()
            .filter(|f| Row::of(f.topic) == Some(row))
            .map(|f| f.severity)
            .min_by_key(|s| match s {
                Severity::Blocker => 0,
                Severity::Warning => 1,
                Severity::Info => 2,
            })
    }

    fn rows_box(&self, s: &AutoTuneSetup, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let mut b = section_box(lt).child(section_header("What AutoTune will do", lt));
        for (i, row) in Row::ALL.into_iter().enumerate() {
            let open = self.open == Some(row);
            let line = match row {
                Row::Target => self.target_line(s),
                Row::Samples => self.samples_line(s),
                Row::Weighting => self.weighting_line(s),
                Row::Limits => self.limits_line(s),
                Row::Delay => self.delay_line(s),
            };
            b = b.child(
                h_flex()
                    .id(("autotune-row", i))
                    .w_full()
                    .items_start()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(10.))
                    .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                    .when(open, |r| r.bg(colors.raised))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(row, cx)))
                    .child(Self::mark(self.worst(row), lt))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(lt.text(text::ROW))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(row.title()),
                            )
                            .child(Self::caption(line, lt)),
                    )
                    .child(
                        Button::new(("autotune-row-edit", i))
                            .ghost()
                            .label(if open { "Done" } else { "Edit" })
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(row, cx))),
                    ),
            );
            if open {
                b = b.child(
                    v_flex()
                        .w_full()
                        .pl(px(30.))
                        .pb(px(8.))
                        .bg(colors.raised)
                        .children(self.editor(row, s, lt, cx)),
                );
            }
        }
        b
    }

    fn field(&self, f: Field, units: impl Into<SharedString>, lt: &Lt) -> AnyElement {
        match self.inputs.get(&f) {
            Some(input) => {
                let focused = self.focused.contains(&f);
                number_field(input, units, focused, lt).into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn pair(&self, a: Field, b: Field, units: &str, lt: &Lt) -> AnyElement {
        h_flex()
            .gap(px(6.))
            .items_center()
            .child(div().flex_1().child(self.field(a, units.to_string(), lt)))
            .child(
                div()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(lt.colors.muted)
                    .child("and"),
            )
            .child(div().flex_1().child(self.field(b, units.to_string(), lt)))
            .into_any_element()
    }

    fn label(title: &str, hint: Option<String>, lt: &Lt) -> AnyElement {
        v_flex()
            .py(px(6.))
            .child(title.to_string())
            .children(hint.map(|h| Self::caption(h, lt)))
            .into_any_element()
    }

    fn editor(&self, row: Row, s: &AutoTuneSetup, lt: &Lt, cx: &mut Context<Self>) -> Vec<Div> {
        let units = self.units.clone();
        match row {
            Row::Target => {
                let mut rows = Vec::new();
                let report = self.report.as_ref();
                let candidates: Vec<String> = report
                    .map(|r| r.candidate_target_tables.clone())
                    .unwrap_or_default();
                if !candidates.is_empty() {
                    let resolved = report.and_then(|r| r.resolved_target_table.clone());
                    let label = resolved
                        .as_deref()
                        .map_or("None".to_string(), |t| self.table_title(t).to_string());
                    let me = cx.entity().downgrade();
                    let lt2 = lt.clone();
                    let options: Vec<(String, String)> = candidates
                        .iter()
                        .map(|n| (n.clone(), self.table_title(n).to_string()))
                        .collect();
                    rows.push(field_row(
                        Self::label(
                            "AFR target table",
                            Some("Each cell aims for its own target.".into()),
                            lt,
                        ),
                        select_button("autotune-target", label).dropdown_menu(
                            move |popup, _, _| {
                                options.iter().fold(popup, |popup, (name, title)| {
                                    let (me, name) = (me.clone(), name.clone());
                                    popup.item(menu_row(title.clone(), &lt2).on_click(
                                        move |_, window, cx| {
                                            let name = name.clone();
                                            let _ = me.update(cx, |this, cx| {
                                                this.edit(window, cx, |s| {
                                                    s.target_table = Some(name)
                                                })
                                            });
                                        },
                                    ))
                                })
                            },
                        ),
                        false,
                        false,
                        lt,
                    ));
                }
                if report.is_some_and(|r| r.resolved_target_table.is_none()) {
                    rows.push(field_row(
                        Self::label("One target everywhere", None, lt),
                        self.field(Field::TargetAfr, "AFR", lt),
                        false,
                        false,
                        lt,
                    ));
                }
                rows
            }
            Row::Samples => {
                let f = &s.filters;
                let me = cx.entity().downgrade();
                let mut rows = vec![
                    field_row(
                        Self::label("Coolant above", None, lt),
                        self.field(Field::MinClt, self.temp(), lt),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label("RPM between", None, lt),
                        self.pair(Field::MinRpm, Field::MaxRpm, "", lt),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label(
                            "Throttle changing under",
                            Some("Faster than this is a tip-in or a lift-off.".into()),
                            lt,
                        ),
                        self.field(Field::TpsRate, "%/s", lt),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label(
                            "RPM and load steady for",
                            Some(
                                "0 is off. Longer than the delay keeps only settled readings."
                                    .into(),
                            ),
                            lt,
                        ),
                        self.field(Field::SteadyMs, "ms", lt),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label("Leave out acceleration enrichment", None, lt),
                        {
                            let me = me.clone();
                            switch(
                                "autotune-accel",
                                f.exclude_accel_enrich,
                                false,
                                lt,
                                move |on, window, cx| {
                                    let _ = me.update(cx, |this, cx| {
                                        this.edit(window, cx, |s| {
                                            s.filters.exclude_accel_enrich = on
                                        })
                                    });
                                },
                            )
                        },
                        true,
                        false,
                        lt,
                    ),
                ];
                for (i, d) in f.declared.iter().enumerate() {
                    let me = me.clone();
                    let op = match d.operator {
                        libretune_core::autotune::declared_filters::DeclaredOp::LessThan => "<",
                        libretune_core::autotune::declared_filters::DeclaredOp::GreaterThan => ">",
                        libretune_core::autotune::declared_filters::DeclaredOp::Equal => "=",
                        libretune_core::autotune::declared_filters::DeclaredOp::NotEqual => "≠",
                        libretune_core::autotune::declared_filters::DeclaredOp::BitwiseAnd => "&",
                    };
                    rows.push(field_row(
                        Self::label(
                            d.reason(),
                            Some(format!(
                                "The definition's rule: leave out {} {op} {}.",
                                d.channel,
                                num(d.value)
                            )),
                            lt,
                        ),
                        switch(
                            ("autotune-declared", i),
                            d.enabled,
                            false,
                            lt,
                            move |on, window, cx| {
                                let _ = me.update(cx, |this, cx| {
                                    this.edit(window, cx, |s| {
                                        if let Some(d) = s.filters.declared.get_mut(i) {
                                            d.enabled = on;
                                        }
                                    })
                                });
                            },
                        ),
                        true,
                        false,
                        lt,
                    ));
                }
                if let Some(custom) = &self.custom {
                    let focused = self.custom_focused;
                    rows.push(field_row(
                        Self::label(
                            "Only when this is true",
                            Some("Optional, an expression on the ECU's channels.".into()),
                            lt,
                        ),
                        text_field(custom, focused, lt),
                        false,
                        false,
                        lt,
                    ));
                }
                rows.push(div().px(px(16.)).py(px(8.)).child(Self::caption(
                    "Fuel cut and a wideband at its limit are always left out.",
                    lt,
                )));
                rows
            }
            Row::Weighting => {
                let me = cx.entity().downgrade();
                let lt2 = lt.clone();
                let current = s.settings.hit_weighting;
                vec![
                    field_row(
                        Self::label("Samples count", None, lt),
                        select_button("autotune-weighting", weighting_name(current)).dropdown_menu(
                            move |popup, _, _| {
                                [
                                    HitWeighting::Uniform,
                                    HitWeighting::CellProximity,
                                    HitWeighting::CellProximitySquared,
                                    HitWeighting::CellCentreOnly,
                                ]
                                .into_iter()
                                .fold(popup, |popup, w| {
                                    let me = me.clone();
                                    popup.item(menu_row(weighting_name(w), &lt2).on_click(
                                        move |_, window, cx| {
                                            let _ = me.update(cx, |this, cx| {
                                                this.edit(window, cx, |s| {
                                                    s.settings.hit_weighting = w
                                                })
                                            });
                                        },
                                    ))
                                })
                            },
                        ),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label(
                            "Full say after",
                            Some("Fewer samples move a cell part of the way. 0 is off.".into()),
                            lt,
                        ),
                        self.field(Field::BaseWeight, "samples", lt),
                        false,
                        false,
                        lt,
                    ),
                    field_row(
                        Self::label("Leave changes under", None, lt),
                        self.field(Field::MinChange, units.clone(), lt),
                        false,
                        false,
                        lt,
                    ),
                ]
            }
            Row::Limits => vec![
                field_row(
                    Self::label("A pass moves a cell at most", None, lt),
                    self.field(Field::MaxPct, "%", lt),
                    false,
                    false,
                    lt,
                ),
                field_row(
                    Self::label("and at most", None, lt),
                    self.field(Field::MaxAbs, units.clone(), lt),
                    false,
                    false,
                    lt,
                ),
                field_row(
                    Self::label("Cells stay between", None, lt),
                    self.pair(Field::MinCell, Field::MaxCell, &units, lt),
                    false,
                    false,
                    lt,
                ),
            ],
            Row::Delay => {
                let mode = DelayMode::of(s);
                let me = cx.entity().downgrade();
                let mut rows = vec![field_row(
                    Self::label(
                        "The delay",
                        Some("From a change of fuel to the wideband seeing it.".into()),
                        lt,
                    ),
                    segmented(
                        "autotune-delay-mode",
                        vec![
                            ("Built in", DelayMode::BuiltIn),
                            ("Fixed", DelayMode::Fixed),
                            ("By flow", DelayMode::Flow),
                        ],
                        mode,
                        lt,
                        move |mode, cx| {
                            let _ = me.update(cx, |this, cx| {
                                if let Some(s) = this.setup.as_mut() {
                                    mode.apply(s);
                                }
                                this.changed(cx);
                            });
                        },
                    ),
                    false,
                    false,
                    lt,
                )];
                match mode {
                    DelayMode::BuiltIn => {}
                    DelayMode::Fixed => rows.push(field_row(
                        Self::label("Everywhere", None, lt),
                        self.field(Field::DelayMs, "ms", lt),
                        false,
                        false,
                        lt,
                    )),
                    DelayMode::Flow => {
                        rows.push(field_row(
                            Self::label("At idle", None, lt),
                            self.field(Field::DelayMs, "ms", lt),
                            false,
                            false,
                            lt,
                        ));
                        rows.push(field_row(
                            Self::label("Falling toward", Some("At full flow.".into()), lt),
                            self.field(Field::FloorMs, "ms", lt),
                            false,
                            false,
                            lt,
                        ));
                    }
                }
                rows
            }
        }
    }
}

impl Render for SetupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        self.focused = self
            .inputs
            .iter()
            .filter(|(_, i)| i.read(cx).focus_handle(cx).is_focused(window))
            .map(|(f, _)| *f)
            .collect();
        self.custom_focused = self
            .custom
            .as_ref()
            .is_some_and(|i| i.read(cx).focus_handle(cx).is_focused(window));
        // A mode switch changes the set-up without a window: the fields
        // catch up here.
        if let Some(setup) = &self.setup {
            let stale = self.inputs.iter().any(|(f, i)| {
                let shows = parse(&i.read(cx).value());
                !self.focused.contains(f) && shows.is_none_or(|v| (v - f.get(setup)).abs() > 1e-9)
            });
            if stale {
                self.show_in_fields(window, cx);
            }
        }
        let lt = Lt::get(cx).clone();
        let mut column = v_flex()
            .w(px(PAGE_W))
            .max_w_full()
            .gap(px(16.))
            .child(self.heading(&lt, cx));
        if !self.connected(cx) {
            column = column.child(note(
                "Not connected. The set-up can be made now; starting needs the ECU.",
                &lt,
            ));
        }
        if let Some(problem) = self.problem.clone() {
            column = column.child(warn_note(problem, &lt));
        }
        match self.setup.clone() {
            Some(setup) => {
                column = column
                    .children(self.findings_box(&setup, &lt, cx))
                    .child(self.rows_box(&setup, &lt, cx));
            }
            None if self.problem.is_none() => {
                column = column.child(note("Reading the set-up…", &lt));
            }
            None => {}
        }
        div()
            .id("autotune-setup")
            .size_full()
            .overflow_y_scroll()
            .bg(lt.colors.bg)
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .px(px(28.))
                    .py(px(18.))
                    .child(column),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{num, parse, run_label, start_label, DelayMode, Field};
    use libretune_backend::autotune_setup::defaults_for;

    #[test]
    fn numbers_are_shown_as_typed() {
        assert_eq!(num(71.0), "71");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(14.700000001), "14.7");
        assert_eq!(num(-0.0), "0");
        assert_eq!(parse(" 12,5 "), Some(12.5));
        assert_eq!(parse("12."), Some(12.0));
        assert_eq!(parse("abc"), None);
        assert_eq!(parse("inf"), None);
    }

    #[test]
    fn the_start_button_says_how_many_it_fixes() {
        assert_eq!(start_label(0, false), "Start");
        assert_eq!(start_label(0, true), "Start Anyway");
        assert_eq!(run_label(0, false), "Run on the Log");
        assert_eq!(run_label(3, false), "Fix 3 and Run");
        assert_eq!(start_label(1, true), "Fix It and Start");
        assert_eq!(start_label(2, false), "Fix Both and Start");
        assert_eq!(start_label(3, false), "Fix 3 and Start");
    }

    /// Every field reads back what it writes.
    #[test]
    fn each_field_writes_its_own_value() {
        let mut s = defaults_for(true, 0.0, 255.0, &[]);
        for (i, f) in Field::ALL.into_iter().enumerate() {
            let v = 100.0 + i as f64;
            f.set(&mut s, v);
            assert_eq!(f.get(&s), v, "{f:?}");
        }
    }

    /// The delay's mode: switching keeps a delay, or picks one to start
    /// from; the built-in curve clears it.
    #[test]
    fn the_delay_mode_follows_the_setting() {
        let mut s = defaults_for(true, 0.0, 255.0, &[]);
        assert_eq!(DelayMode::of(&s), DelayMode::BuiltIn);
        DelayMode::Flow.apply(&mut s);
        assert_eq!(DelayMode::of(&s), DelayMode::Flow);
        assert!(s.settings.lambda_delay_ms > 0.0);
        s.settings.lambda_delay_ms = 400.0;
        DelayMode::Fixed.apply(&mut s);
        assert_eq!(
            (DelayMode::of(&s), s.settings.lambda_delay_ms),
            (DelayMode::Fixed, 400.0)
        );
        DelayMode::BuiltIn.apply(&mut s);
        assert_eq!(DelayMode::of(&s), DelayMode::BuiltIn);
    }
}
