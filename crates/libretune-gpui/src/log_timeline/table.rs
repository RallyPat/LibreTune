//! The Table lens (PLAN "Logging: one Log tab, four lenses"): the samples
//! that pass the filter binned on a tune table's axes, a value per cell
//! (AFR − target by default) as a heat grid; cells with too few samples
//! hatched, cells never driven left blank. Picking a cell shows how its
//! samples spread, what the table holds there and, for a fuel table and a
//! mixture error, what the log says it should hold; its visits can be
//! marked on the timeline.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::log_lens::{log_channel_for, mixture_pairs, LensTable, MixturePair};
use libretune_backend::table_internals::TableData;
use libretune_core::datalog::lens::{bin_counts, corrected_ve, Binning, CellGrid, CellStat};
use libretune_core::datalog::view::{LogChannel, LogColumns};
use libretune_core::table_grid::{bin_label, data_row, heat_step};

use super::filter::thousands;
use super::pick::{channel_picker, moving_channels, varies, OnPick, Picked};
use crate::bridge::BackendHandle;
use crate::log_tabs::TableLensState;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    grid_cell, grid_corner, grid_frame, grid_head, grid_row, number_field, segmented, spread_bars,
    CellLook, HEAD_W,
};
use crate::view_state::KeptScroll;

/// Fewer samples than this and a cell is hatched (and not trusted).
const FEW: usize = 5;
/// The cell panel's width.
const PANEL_W: f32 = 340.0;
/// A value cell's width: room for "+0.178" and "−12.40".
const CELL_W: f32 = 64.0;
/// Steps in the spread of a cell's samples.
const SPREAD_BINS: usize = 14;

/// What a cell shows of its samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Mean,
    Min,
    Max,
    Samples,
}

impl Stat {
    const ALL: [Stat; 4] = [Stat::Mean, Stat::Min, Stat::Max, Stat::Samples];

    fn name(self) -> &'static str {
        match self {
            Stat::Mean => "Mean",
            Stat::Min => "Min",
            Stat::Max => "Max",
            Stat::Samples => "Samples",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    fn of(self, c: &CellStat) -> f64 {
        match self {
            Stat::Mean => c.mean,
            Stat::Min => c.min,
            Stat::Max => c.max,
            Stat::Samples => c.count as f64,
        }
    }
}

/// The value binned: a mixture against its target, or a channel.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Mixture(MixturePair),
    Channel(String),
}

impl Value {
    fn label(&self) -> String {
        match self {
            Value::Mixture(m) => m.label.to_string(),
            Value::Channel(n) => n.clone(),
        }
    }

    /// A lambda error reads in thousandths, an AFR error in hundredths.
    fn digits(&self, span: f64) -> usize {
        match self {
            Value::Mixture(m) if m.label.starts_with("Lambda") => 3,
            Value::Mixture(_) => 2,
            Value::Channel(_) if span < 1.0 => 3,
            Value::Channel(_) if span < 10.0 => 2,
            Value::Channel(_) if span < 100.0 => 1,
            Value::Channel(_) => 0,
        }
    }
}

/// What the lens computed for the choices: the grid, the target's (for
/// a mixture), and the picked cell's samples and visits.
#[derive(Default)]
struct Binned {
    grid: Option<CellGrid>,
    targets: Option<CellGrid>,
    values: Vec<f64>,
    visits: Vec<(f64, f64)>,
    /// What's wrong with an axis channel that never changes, if one
    /// doesn't (every sample lands in one row or column).
    flat: Option<String>,
}

/// What a binning job reads, owned, to run away from the UI thread.
struct Job {
    x: String,
    y: String,
    value: String,
    minus: Option<String>,
    x_bins: Vec<f64>,
    y_bins: Vec<f64>,
    delay_s: f64,
    pick: Option<(usize, usize)>,
}

impl Job {
    fn run(&self, log: &LogColumns, pass: &[bool], whole: bool) -> Result<Binned, String> {
        let column = |n: &str| {
            log.column(n)
                .ok_or_else(|| format!("This log has no channel {n}."))
        };
        let minus = match &self.minus {
            Some(n) => Some(column(n)?),
            None => None,
        };
        let b = Binning {
            time: &log.time_s,
            x: column(&self.x)?,
            y: column(&self.y)?,
            value: column(&self.value)?,
            x_bins: &self.x_bins,
            y_bins: &self.y_bins,
            delay_s: self.delay_s,
            minus,
        };
        let mut out = Binned::default();
        if whole {
            out.flat = [(&self.x, b.x, "column"), (&self.y, b.y, "row")]
                .into_iter()
                .find(|(_, v, _)| !varies(v))
                .map(|(name, _, line)| {
                    format!(
                        "This axis reads {name}, which never changes in this log: every sample lands in one {line}."
                    )
                });
            out.grid = Some(b.grid(pass));
            out.targets = minus.map(|t| {
                Binning {
                    value: t,
                    minus: None,
                    delay_s: 0.0,
                    ..b
                }
                .grid(pass)
            });
        }
        if let Some(p) = self.pick {
            out.values = b.values_in(pass, p);
            out.visits = b.visits_to(pass, p);
        }
        Ok(out)
    }
}

pub enum TableLensEvent {
    /// A choice changed: worth saving.
    Changed,
    /// Mark these visits to a cell (named) on the timeline.
    ShowVisits(String, Vec<(f64, f64)>),
}
impl EventEmitter<TableLensEvent> for TableLens {}

pub struct TableLens {
    backend: BackendHandle,
    tables: Vec<LensTable>,
    table: Option<String>,
    data: Option<TableData>,
    value: Option<Value>,
    /// The saved value's label, until the log is there to find it in.
    value_name: Option<String>,
    stat: Stat,
    few: usize,
    delay_ms: u32,
    pick: Option<(usize, usize)>,
    log: Option<Arc<LogColumns>>,
    pass: Option<Arc<Vec<bool>>>,
    channels: Vec<LogChannel>,
    moving: Rc<Vec<LogChannel>>,
    mixtures: Vec<MixturePair>,
    binned: Binned,
    problem: Option<String>,
    generation: u64,
    detail_generation: u64,
    value_search: Entity<InputState>,
    table_search: Entity<InputState>,
    few_input: Entity<InputState>,
    delay_input: Entity<InputState>,
    scroll: KeptScroll,
}

impl TableLens {
    pub fn new(
        state: Option<TableLensState>,
        backend: BackendHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = state.unwrap_or_default();
        let few = state.few.unwrap_or(FEW).max(1);
        let delay_ms = state.delay_ms.unwrap_or(0);
        let search = |cx: &mut Context<Self>, window: &mut Window, hint: &str| {
            let hint = hint.to_string();
            let s = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            cx.subscribe(&s, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            s
        };
        let value_search = search(cx, window, "Find a channel");
        let table_search = search(cx, window, "Find a table");
        let number = |cx: &mut Context<Self>, window: &mut Window, v: String, delay: bool| {
            let s = cx.new(|cx| InputState::new(window, cx).default_value(v));
            cx.subscribe(&s, move |this: &mut Self, s, e: &InputEvent, cx| {
                if !matches!(e, InputEvent::Change) {
                    return;
                }
                let Ok(n) = s.read(cx).value().trim().parse::<u32>() else {
                    return;
                };
                if delay {
                    this.delay_ms = n.min(5_000);
                    this.rebin(cx);
                } else {
                    this.few = (n as usize).max(1);
                }
                cx.emit(TableLensEvent::Changed);
                cx.notify();
            })
            .detach();
            s
        };
        let few_input = number(cx, window, few.to_string(), false);
        let delay_input = number(cx, window, delay_ms.to_string(), true);
        let lens = Self {
            backend,
            tables: Vec::new(),
            table: state.table,
            data: None,
            value: None,
            value_name: state.value,
            stat: state
                .stat
                .as_deref()
                .and_then(Stat::from_name)
                .unwrap_or(Stat::Mean),
            few,
            delay_ms,
            pick: state.pick,
            log: None,
            pass: None,
            channels: Vec::new(),
            moving: Rc::default(),
            mixtures: Vec::new(),
            binned: Binned::default(),
            problem: None,
            generation: 0,
            detail_generation: 0,
            value_search,
            table_search,
            few_input,
            delay_input,
            scroll: KeptScroll::default(),
        };
        lens.load_tables(cx);
        lens
    }

    pub fn state(&self) -> TableLensState {
        TableLensState {
            table: self.table.clone(),
            value: self
                .value
                .as_ref()
                .map(Value::label)
                .or(self.value_name.clone()),
            stat: Some(self.stat.name().to_string()),
            few: Some(self.few),
            delay_ms: Some(self.delay_ms),
            pick: self.pick,
        }
    }

    /// The tables to bin on; the kept one (or the first: AutoTune's VE
    /// table) is read.
    fn load_tables(&self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let read = backend
                .run(|b| async move { b.log_lens_tables().await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(Ok(tables)) => {
                        let kept = this
                            .table
                            .as_ref()
                            .filter(|t| tables.iter().any(|x| &x.name == *t))
                            .cloned();
                        if kept.is_none() && this.table.is_some() {
                            // A table this tune hasn't: its cell is gone.
                            this.pick = None;
                        }
                        this.table = kept.or_else(|| tables.first().map(|t| t.name.clone()));
                        this.tables = tables;
                        if this.table.is_none() {
                            this.problem = Some("This tune has no table with two axes.".into());
                        }
                        this.load_table(cx);
                    }
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_table(&self, cx: &mut Context<Self>) {
        let Some(name) = self.table.clone() else {
            return;
        };
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let read = backend
                .run(move |b| async move { b.get_table_data(name).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(Ok(data)) => {
                        this.data = Some(data);
                        this.rebin(cx);
                    }
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The log and the samples that pass. The first time, it finds the
    /// value to start with and the channels that change.
    pub fn set(
        &mut self,
        log: Arc<LogColumns>,
        pass: Arc<Vec<bool>>,
        channels: Vec<LogChannel>,
        cx: &mut Context<Self>,
    ) {
        let first = self.log.is_none();
        self.log = Some(log.clone());
        self.pass = Some(pass);
        if first {
            self.mixtures = mixture_pairs(&channels);
            let moves = |n: &str| log.column(n).is_some_and(varies);
            let kept = self.value_name.take().and_then(|name| {
                match self.mixtures.iter().find(|m| m.label == name) {
                    Some(m) => Some(Value::Mixture(m.clone())),
                    None => channels
                        .iter()
                        .any(|c| c.name == name)
                        .then_some(Value::Channel(name)),
                }
            });
            // A mixture whose sensor reads something, else any.
            self.value = kept.or_else(|| {
                self.mixtures
                    .iter()
                    .find(|m| moves(&m.measured))
                    .or(self.mixtures.first())
                    .cloned()
                    .map(Value::Mixture)
            });
            self.channels = channels.clone();
            let task = cx
                .background_executor()
                .spawn(async move { moving_channels(&log, channels) });
            cx.spawn(async move |this, cx| {
                let moving = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.moving = Rc::new(moving);
                    cx.notify();
                });
            })
            .detach();
        }
        self.rebin(cx);
    }

    /// What a binning job reads, or why it can't run.
    fn job(&self) -> Result<Option<Job>, String> {
        let (Some(data), Some(value)) = (&self.data, &self.value) else {
            return Ok(None);
        };
        let axis = |out: &Option<String>, which: &str| {
            let name = out
                .as_deref()
                .ok_or_else(|| format!("{} has no channel for its {which} axis.", data.title))?;
            log_channel_for(&self.channels, name)
                .map(|c| c.name.clone())
                .ok_or_else(|| {
                    format!(
                        "This log has no channel for {}'s {which} axis ({name}).",
                        data.title
                    )
                })
        };
        let (value, minus, delay_s) = match value {
            Value::Mixture(m) => (
                m.measured.clone(),
                Some(m.target.clone()),
                self.delay_ms as f64 / 1000.0,
            ),
            Value::Channel(n) => (n.clone(), None, 0.0),
        };
        Ok(Some(Job {
            x: axis(&data.x_output_channel, "X")?,
            y: axis(&data.y_output_channel, "Y")?,
            value,
            minus,
            x_bins: data.x_bins.clone(),
            y_bins: data.y_bins.clone(),
            delay_s,
            pick: self.pick,
        }))
    }

    /// Bins the log again (away from the UI thread).
    fn rebin(&mut self, cx: &mut Context<Self>) {
        self.run(true, cx);
    }

    fn run(&mut self, whole: bool, cx: &mut Context<Self>) {
        let (Some(log), Some(pass)) = (self.log.clone(), self.pass.clone()) else {
            return;
        };
        let job = match self.job() {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(e) => {
                self.problem = Some(e);
                self.binned = Binned::default();
                cx.notify();
                return;
            }
        };
        self.problem = None;
        let generation = if whole {
            self.generation += 1;
            self.generation
        } else {
            self.detail_generation += 1;
            self.detail_generation
        };
        let task = cx
            .background_executor()
            .spawn(async move { job.run(&log, &pass, whole) });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                let current = if whole {
                    this.generation
                } else {
                    this.detail_generation
                };
                if current != generation {
                    return;
                }
                match done {
                    Ok(b) if whole => this.binned = b,
                    Ok(b) => {
                        this.binned.values = b.values;
                        this.binned.visits = b.visits;
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_table(&mut self, name: String, cx: &mut Context<Self>) {
        if self.table.as_ref() == Some(&name) {
            return;
        }
        self.table = Some(name);
        self.pick = None;
        self.data = None;
        self.binned = Binned::default();
        self.load_table(cx);
        cx.emit(TableLensEvent::Changed);
        cx.notify();
    }

    fn pick_value(&mut self, picked: Picked, cx: &mut Context<Self>) {
        self.value = match picked {
            Picked::First(i) => self.mixtures.get(i).cloned().map(Value::Mixture),
            Picked::Channel(c) => Some(Value::Channel(c.name)),
        };
        self.rebin(cx);
        cx.emit(TableLensEvent::Changed);
        cx.notify();
    }

    fn pick_cell(&mut self, cell: (usize, usize), cx: &mut Context<Self>) {
        self.pick = (self.pick != Some(cell)).then_some(cell);
        self.binned.values.clear();
        self.binned.visits.clear();
        self.run(false, cx);
        cx.emit(TableLensEvent::Changed);
        cx.notify();
    }

    /// "4 700 rpm × 175 kPa".
    fn cell_name(&self, (col, row): (usize, usize)) -> String {
        let Some(d) = &self.data else {
            return String::new();
        };
        let bin = |bins: &[f64], i: usize, digits: u8, unit: &str| {
            let v = bins.get(i).copied().unwrap_or(f64::NAN);
            let text = if v.fract() == 0.0 && v.abs() >= 1000.0 {
                let n = thousands(v.abs() as usize);
                if v < 0.0 {
                    format!("−{n}")
                } else {
                    n
                }
            } else {
                bin_label(v, digits)
            };
            if unit.is_empty() {
                text
            } else {
                format!("{text} {unit}")
            }
        };
        format!(
            "{} × {}",
            bin(&d.x_bins, col, d.x_format.digits, &d.x_format.units),
            bin(&d.y_bins, row, d.y_format.digits, &d.y_format.units)
        )
    }

    fn controls(&self, window: &Window, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let label = |s: &'static str| {
            div()
                .text_size(lt.text(text::LABEL))
                .text_color(colors.muted)
                .child(s)
        };
        // Tables listed as channels are: a title, and its size where the
        // unit goes.
        let tables: Vec<LogChannel> = self
            .tables
            .iter()
            .map(|t| LogChannel {
                name: t.title.clone(),
                unit: format!("{} × {}", t.cols, t.rows),
            })
            .collect();
        let current = self
            .tables
            .iter()
            .find(|t| Some(&t.name) == self.table.as_ref());
        let on_table: OnPick = {
            let (this, all) = (this.clone(), self.tables.clone());
            Rc::new(move |picked, _, cx| {
                if let Picked::Channel(c) = picked {
                    if let Some(t) = all
                        .iter()
                        .find(|t| t.title == c.name && format!("{} × {}", t.cols, t.rows) == c.unit)
                    {
                        let name = t.name.clone();
                        let _ = this.update(cx, |s, cx| s.pick_table(name, cx));
                    }
                }
            })
        };
        let table_picker = channel_picker(
            "lens-table",
            current.map_or("Pick a table".into(), |t| t.title.clone()),
            current.map(|t| t.title.as_str()),
            Rc::new(tables),
            &self.table_search,
            Vec::new(),
            on_table,
            lt,
        );
        let on_value: OnPick = {
            let this = this.clone();
            Rc::new(move |picked, _, cx| {
                let _ = this.update(cx, |s, cx| s.pick_value(picked, cx));
            })
        };
        let firsts = self
            .mixtures
            .iter()
            .map(|m| {
                (
                    m.label.to_string(),
                    matches!(&self.value, Some(Value::Mixture(v)) if v == m),
                )
            })
            .collect();
        let value_picker = channel_picker(
            "lens-value",
            self.value
                .as_ref()
                .map_or("Pick a value".into(), Value::label),
            match &self.value {
                Some(Value::Channel(n)) => Some(n.as_str()),
                _ => None,
            },
            self.moving.clone(),
            &self.value_search,
            firsts,
            on_value,
            lt,
        );
        let stat = segmented(
            "lens-stat",
            Stat::ALL.iter().map(|s| (s.name(), *s)).collect(),
            self.stat,
            lt,
            {
                let this = this.clone();
                move |s, cx| {
                    let _ = this.update(cx, |t, cx| {
                        t.stat = s;
                        cx.emit(TableLensEvent::Changed);
                        cx.notify();
                    });
                }
            },
        );
        let focused = |s: &Entity<InputState>| s.read(cx).focus_handle(cx).is_focused(window);
        let mixture = matches!(self.value, Some(Value::Mixture(_)));
        h_flex()
            .flex_wrap()
            .gap(px(10.))
            .child(label("Axes"))
            .child(table_picker)
            .child(div().w(px(8.)))
            .child(label("Value"))
            .child(value_picker)
            .child(stat)
            .child(div().flex_1())
            .when(mixture, |r| {
                r.child(label("Lambda delay"))
                    .child(div().w(px(96.)).child(number_field(
                        &self.delay_input,
                        "ms",
                        focused(&self.delay_input),
                        lt,
                    )))
            })
            .child(label("Hatch below"))
            .child(div().w(px(120.)).child(number_field(
                &self.few_input,
                "samples",
                focused(&self.few_input),
                lt,
            )))
    }

    /// What each shown cell holds, and the colours' range: a mixture's
    /// error around zero, anything else from its lowest to its highest.
    fn shown(&self, grid: &CellGrid) -> (Vec<Option<f64>>, (f64, f64)) {
        let values: Vec<Option<f64>> = grid
            .cells
            .iter()
            .map(|c| c.as_ref().map(|c| self.stat.of(c)))
            .collect();
        let trusted = grid
            .cells
            .iter()
            .zip(&values)
            .filter(|(c, _)| c.as_ref().is_some_and(|c| c.count >= self.few))
            .filter_map(|(_, v)| *v);
        let range = if self.diverging() {
            let span = trusted.fold(0.0f64, |m, v| m.max(v.abs()));
            let least = match &self.value {
                Some(Value::Mixture(m)) if m.label.starts_with("Lambda") => 0.02,
                _ => 0.2,
            };
            let span = span.max(least);
            (-span, span)
        } else {
            let (lo, hi) = trusted.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
            if lo.is_finite() {
                (lo, hi)
            } else {
                (0.0, 1.0)
            }
        };
        (values, range)
    }

    /// A mixture error is coloured rich-to-lean around zero.
    fn diverging(&self) -> bool {
        self.stat != Stat::Samples && matches!(self.value, Some(Value::Mixture(_)))
    }

    fn format(&self, v: f64, range: (f64, f64)) -> String {
        if self.stat == Stat::Samples {
            return thousands(v as usize);
        }
        let digits = self
            .value
            .as_ref()
            .map_or(2, |val| val.digits((range.1 - range.0).abs()));
        let text = format!("{:.*}", digits, v.abs());
        if self.diverging() {
            let sign = if v < 0.0 { "−" } else { "+" };
            format!("{sign}{text}")
        } else if v < 0.0 {
            format!("−{text}")
        } else {
            text
        }
    }

    fn grid(&self, grid: &CellGrid, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let Some(data) = &self.data else {
            return div().into_any_element();
        };
        let zero_at_bottom = crate::table_prefs::TablePrefs::get(cx).zero_at_bottom;
        let (values, range) = self.shown(grid);
        let (cols, rows) = (grid.cols, grid.rows);
        let picked = self.pick;
        let row_h = lt.metrics.row;
        let offset = self.scroll.handle().offset();
        let corner = grid_corner(&data.x_axis_name, &data.y_axis_name, lt)
            .w(px(HEAD_W))
            .h(px(row_h))
            .flex_shrink_0();
        let x_heads = (0..cols).map(|c| {
            grid_head(
                bin_label(
                    data.x_bins.get(c).copied().unwrap_or(0.0),
                    data.x_format.digits,
                ),
                false,
                lt,
            )
            .w(px(CELL_W))
            .flex_shrink_0()
            .when(picked.is_some_and(|p| p.0 == c), |h| {
                h.text_color(colors.accent)
            })
        });
        // The X bins follow the values sideways, clipped beside the corner.
        let top = h_flex().flex_shrink_0().child(corner).child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(row_h))
                .overflow_hidden()
                .child(grid_row(lt).relative().left(offset.x).children(x_heads)),
        );
        let shown_rows: Vec<usize> = (0..rows)
            .map(|shown| data_row(shown, rows, zero_at_bottom))
            .collect();
        let y_heads = shown_rows.iter().map(|&r| {
            grid_head(
                bin_label(
                    data.y_bins.get(r).copied().unwrap_or(0.0),
                    data.y_format.digits,
                ),
                false,
                lt,
            )
            .h(px(row_h))
            .when(picked.is_some_and(|p| p.1 == r), |h| {
                h.text_color(colors.accent)
            })
        });
        // And the Y bins up and down.
        let left = div()
            .w(px(HEAD_W))
            .flex_shrink_0()
            .overflow_hidden()
            .child(v_flex().relative().top(offset.y).children(y_heads));
        let diverging = self.diverging();
        let body_rows = shown_rows.iter().map(|&r| {
            grid_row(lt).children((0..cols).map(|c| {
                let i = r * cols + c;
                let cell = grid.cells.get(i).and_then(|c| c.as_ref());
                let v = values.get(i).copied().flatten();
                let heat = v.map(|v| {
                    let steps = if diverging {
                        colors.div.len()
                    } else {
                        colors.heat.len()
                    };
                    heat_step(v, range.0, range.1, steps)
                });
                let look = CellLook {
                    heat: if diverging { None } else { heat },
                    selected: picked == Some((c, r)),
                    few: cell.is_some_and(|c| c.count < self.few),
                    ..CellLook::default()
                };
                let label = v.map(|v| self.format(v, range)).unwrap_or_default();
                grid_cell(label, look, lt)
                    .when_some(heat.filter(|_| diverging), |d, step| {
                        d.bg(colors.div[step.min(colors.div.len() - 1)])
                    })
                    .when(cell.is_none(), |d| d.bg(colors.bg))
                    .id(("lens-cell", i))
                    .w(px(CELL_W))
                    .flex_shrink_0()
                    .when(cell.is_some(), |d| d.cursor_pointer())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this
                            .binned
                            .grid
                            .as_ref()
                            .is_some_and(|g| g.cell(c, r).is_some())
                        {
                            this.pick_cell((c, r), cx);
                        }
                    }))
            }))
        });
        let body = div()
            .id("lens-table-values")
            .flex_1()
            .min_w_0()
            .overflow_scroll()
            .track_scroll(self.scroll.handle())
            // The headers follow the offset: draw again as it moves.
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .child(v_flex().w(px(CELL_W * cols as f32)).children(body_rows));
        // As big as the table, no bigger than the page: then it scrolls.
        grid_frame(lt)
            .w(px(HEAD_W + CELL_W * cols as f32 + 2.))
            .max_w_full()
            .min_h_0()
            .flex_shrink(1.)
            .bg(colors.panel)
            .child(top)
            .child(
                h_flex()
                    .items_start()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    .child(body),
            )
            .into_any_element()
    }

    fn legend(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let grid = self.binned.grid.as_ref();
        let range = grid.map(|g| self.shown(g).1).unwrap_or((0.0, 1.0));
        let swatches = |ramp: &[Hsla]| {
            h_flex()
                .rounded(px(3.))
                .overflow_hidden()
                .children(ramp.iter().map(|c| div().w(px(22.)).h(px(10.)).bg(*c)))
        };
        let num = |s: String| {
            div()
                .font_family(text::NUM_FONT)
                .text_color(colors.faint)
                .child(s)
        };
        let scale = if self.diverging() {
            let unit = match &self.value {
                Some(Value::Mixture(m)) if m.label.starts_with("Lambda") => "λ",
                _ => "AFR",
            };
            h_flex()
                .gap(px(8.))
                .child("Rich")
                .child(swatches(&colors.div))
                .child("Lean")
                .child(num(format!(
                    "±{} {unit}",
                    self.format(range.1, range).trim_start_matches('+')
                )))
        } else {
            h_flex()
                .gap(px(8.))
                .child(num(self.format(range.0, range)))
                .child(swatches(&colors.heat))
                .child(num(self.format(range.1, range)))
        };
        let key = |swatch: Div, label: String| h_flex().gap(px(6.)).child(swatch).child(label);
        h_flex()
            .flex_shrink_0()
            .gap(px(18.))
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(scale)
            .child(key(
                div()
                    .relative()
                    .w(px(18.))
                    .h(px(12.))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .child(
                        grid_cell(
                            "",
                            CellLook {
                                few: true,
                                ..CellLook::default()
                            },
                            lt,
                        )
                        .size_full(),
                    ),
                format!("Fewer than {} samples", self.few),
            ))
            .child(key(
                div()
                    .w(px(18.))
                    .h(px(12.))
                    .rounded(px(3.))
                    .bg(colors.bg)
                    .border_1()
                    .border_color(colors.border),
                "Not driven".into(),
            ))
            .when_some(grid, |r, g| {
                r.child(div().flex_1()).child(
                    div()
                        .font_family(text::NUM_FONT)
                        .child(format!("{} samples placed", thousands(g.placed))),
                )
            })
    }

    fn panel(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let aside = v_flex()
            .w(px(PANEL_W))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.panel)
            .text_size(lt.text(text::CONTROL));
        let picked = self
            .pick
            .and_then(|p| Some((p, *self.binned.grid.as_ref()?.cell(p.0, p.1)?)));
        let Some(((col, row), cell)) = picked else {
            return aside
                .p(px(16.))
                .text_color(colors.muted)
                .child("Pick a cell to see its samples.")
                .into_any_element();
        };
        let range = self
            .binned
            .grid
            .as_ref()
            .map(|g| self.shown(g).1)
            .unwrap_or((0.0, 1.0));
        let signed = |v: f64| {
            let digits = self
                .value
                .as_ref()
                .map_or(2, |val| val.digits((range.1 - range.0).abs()));
            let text = format!("{:.*}", digits, v.abs());
            match (&self.value, v < 0.0) {
                (Some(Value::Mixture(_)), false) => format!("+{text}"),
                (_, true) => format!("−{text}"),
                _ => text,
            }
        };
        let kv = |k: String, v: AnyElement| {
            h_flex()
                .h(px(26.))
                .justify_between()
                .child(div().text_color(colors.muted).child(k))
                .child(v)
        };
        let num = |s: String| {
            div()
                .font_family(text::NUM_FONT)
                .child(s)
                .into_any_element()
        };
        let value_label = self.value.as_ref().map(Value::label).unwrap_or_default();
        let spread = (cell.max > cell.min).then(|| {
            bin_counts(
                &self
                    .binned
                    .values
                    .iter()
                    .map(|v| *v as f32)
                    .collect::<Vec<_>>(),
                &vec![true; self.binned.values.len()],
                cell.min,
                cell.max,
                SPREAD_BINS,
            )
        });
        let visits = self.binned.visits.clone();
        let name = self.cell_name((col, row));
        let fuel = self
            .tables
            .iter()
            .find(|t| Some(&t.name) == self.table.as_ref())
            .is_some_and(|t| t.fuel);
        let here = self
            .data
            .as_ref()
            .and_then(|d| Some((d, *d.z_values.get(row)?.get(col)?)));
        let target = self
            .binned
            .targets
            .as_ref()
            .and_then(|g| g.cell(col, row))
            .map(|c| c.mean);
        let correction = match (&self.value, here, target) {
            (Some(Value::Mixture(_)), Some((d, z)), Some(t)) if fuel => {
                corrected_ve(z, cell.mean, t).map(|new| (d, z, new, t))
            }
            _ => None,
        };
        let table_title = self
            .data
            .as_ref()
            .map(|d| d.title.clone())
            .unwrap_or_default();
        aside
            .child(
                v_flex()
                    .px(px(16.))
                    .pt(px(16.))
                    .pb(px(4.))
                    .child(
                        div()
                            .text_size(lt.text(text::TINY))
                            .text_color(colors.faint)
                            .child("CELL"),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(lt.text(text::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_family(text::NUM_FONT)
                            .child(name.clone()),
                    ),
            )
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(6.))
                    .child(kv(
                        "Samples".into(),
                        h_flex()
                            .gap(px(4.))
                            .child(num(thousands(cell.count)))
                            .child(
                                div()
                                    .text_color(colors.faint)
                                    .child(format!(
                                        "in {} visit{}",
                                        cell.visits,
                                        if cell.visits == 1 { "" } else { "s" }
                                    )),
                            )
                            .into_any_element(),
                    ))
                    .child(kv(format!("{value_label}, mean"), num(signed(cell.mean))))
                    .child(kv(
                        "Min / max".into(),
                        num(format!("{} / {}", signed(cell.min), signed(cell.max))),
                    ))
                    .child(kv("Spread (σ)".into(), num(format!("{:.3}", cell.sd)))),
            )
            .when_some(spread, |a, counts| {
                a.child(
                    v_flex()
                        .px(px(16.))
                        .pb(px(12.))
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(lt.text(text::LABEL))
                                .text_color(colors.muted)
                                .child("How the samples spread"),
                        )
                        .child(spread_bars(counts, colors.accent, 56.))
                        .child(
                            h_flex()
                                .justify_between()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::TINY))
                                .text_color(colors.faint)
                                .child(signed(cell.min))
                                .child(signed(cell.max)),
                        ),
                )
            })
            .child(div().mx(px(16.)).border_t_1().border_color(colors.border))
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(12.))
                    .gap(px(8.))
                    .when_some(here, |p, (d, z)| {
                        let digits = d.z_format.digits as usize;
                        p.child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{table_title} here")),
                        )
                        .child(
                            h_flex()
                                .gap(px(10.))
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{z:.digits$}"))
                                .when_some(correction, |r, (_, _, new, _)| {
                                    r.child(div().text_color(colors.faint).child("→"))
                                        .child(
                                            div()
                                                .text_color(colors.accent)
                                                .child(format!("{new:.digits$}")),
                                        )
                                }),
                        )
                    })
                    .when_some(correction, |p, (_, z, new, t)| {
                        let pct = (new / z - 1.0) * 100.0;
                        let more = if pct >= 0.0 { "more" } else { "less" };
                        let d = self.value.as_ref().map_or(2, |v| v.digits(1.0));
                        p.child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(format!(
                                    "Measured {:.d$} against a target of {t:.d$}, so the cell needs {:.1} % {more} fuel.",
                                    t + cell.mean,
                                    pct.abs()
                                )),
                        )
                    })
                    .when(!visits.is_empty(), |p| {
                        let n = visits.len();
                        p.child(
                            div()
                                .id("lens-show-visits")
                                .mt(px(4.))
                                .text_color(colors.accent)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .child(if n == 1 {
                                    "Show the visit in the timeline →".to_string()
                                } else {
                                    format!("Show the {n} visits in the timeline →")
                                })
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(TableLensEvent::ShowVisits(name.clone(), visits.clone()));
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for TableLens {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        self.scroll.apply(window);
        let controls = self.controls(window, &lt, cx);
        let body = match (&self.problem, self.binned.grid.as_ref()) {
            (Some(p), _) => div()
                .text_color(colors.muted)
                .child(p.clone())
                .into_any_element(),
            (None, Some(grid)) => {
                let grid = grid.clone();
                self.grid(&grid, &lt, cx).into_any_element()
            }
            (None, None) if self.value.is_none() && self.log.is_some() => div()
                .text_color(colors.muted)
                .child("This log has no AFR or lambda with a target: pick a value to bin.")
                .into_any_element(),
            (None, None) => div()
                .text_color(colors.muted)
                .child("Binning the log…")
                .into_any_element(),
        };
        h_flex()
            .size_full()
            .items_start()
            .text_size(lt.text(text::ROW))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(12.))
                    .px(px(20.))
                    .py(px(14.))
                    .child(controls)
                    .children(
                        self.binned
                            .flat
                            .clone()
                            .filter(|_| self.problem.is_none())
                            .map(|w| crate::ui::warn_note(w, &lt)),
                    )
                    .child(body)
                    .when(self.binned.grid.is_some() && self.problem.is_none(), |c| {
                        c.child(self.legend(&lt))
                    }),
            )
            .child(self.panel(&lt, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::Stat;

    #[test]
    fn statistics_round_trip_by_name() {
        for s in Stat::ALL {
            assert_eq!(Stat::from_name(s.name()), Some(s));
        }
        assert_eq!(Stat::from_name("Median"), None);
    }
}
