//! A curve in a tab: its plot above, its X and Y values below.
//!
//! Press on the plot to take the nearest point and drag it up or down
//! (within the Y range, to the digits shown); it is written on release. The
//! value strip under the plot selects points (click, Shift+click for a
//! range, ⌘/Ctrl+click to add one, arrows, ⌘/Ctrl+A) and edits them as the
//! table grid does: typing a number, Enter, F2 or a double-click on a Y
//! value; a double-click on an X value edits that bin, which has to stay in
//! order. Set Equal (`=`), Interpolate (`/`), Smooth (`s`) and Increase /
//! Decrease work on the selected points, ⌘Z / ⇧⌘Z undo and redo.
//!
//! The live X (the curve's INI channel) is a line across the plot with a
//! dot on the curve. What the plot shows is `libretune_core::curve_plot`'s;
//! the operations are `table_grid`'s, the curve's Y values being a table of
//! one row.

use std::cell::Cell as StdCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState, Redo, Undo};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Subscription, Window,
};
use libretune_backend::curve_ops::CurveData;
use libretune_backend::ecu_write;
use libretune_core::curve_plot;
use libretune_core::hotkeys::{self, SHORTCUTS};
use libretune_core::table_grid::{self, EntryError, History, Operation, Selection};

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::table_view::{axis_title, pressed, Shown};
use crate::theme::text;
use crate::ui::{
    button, curve_plot, grid_cell, grid_editor, grid_frame, grid_head, grid_row, menu_heading,
    menu_row_keyed, note, page_heading, tool_button, toolbar_divider, toolbar_row, CellLook,
    PlotData, CELL_MIN_W, HEAD_W,
};
use crate::units::Units;
use gpui_kit::component::Disableable as _;

/// The shortest time between two writes of the curve (as for tables).
const WRITE_GAP: Duration = Duration::from_millis(100);

/// Increase/Decrease repeats closer together than this are one change.
const STEP_GROUP: Duration = Duration::from_millis(600);

/// The plot's height.
const PLOT_H: f32 = 320.0;

/// Rows of [`CurveView::values`].
const X: usize = 0;
const Y: usize = 1;

pub struct CurveView {
    /// Its scroll offset, kept with the app's state.
    scroll: crate::view_state::KeptScroll,
    /// Drawn inside a dialog page: no heading of its own.
    in_dialog: bool,
    backend: BackendHandle,
    target: String,
    data: Option<CurveData>,
    error: Option<String>,
    /// The X bins and the Y values, as two rows: what undo walks over.
    values: Vec<Vec<f64>>,
    /// The selected points, as cells of the one-row table of Y values.
    selection: Selection,
    selected: bool,
    _focus_out: Option<Subscription>,
    history: History,
    confirmed: Option<(Vec<Vec<f64>>, History)>,
    writing: bool,
    generation: u64,
    last_step: Option<(f64, Instant)>,
    /// A point being dragged on the plot: which, the values before, and
    /// the Y span the drag measures against (held still while it moves).
    drag: Option<Drag>,
    /// The left button went down on a cell and is still held: moving over
    /// other cells stretches the selection to them.
    sweeping: bool,
    /// Where the plot was last painted.
    plot_at: Rc<StdCell<Option<Bounds<Pixels>>>>,
    /// The live X and the curve's value there.
    live: Option<(f64, f64)>,
    cursor_color: Option<gpui_kit::Hsla>,
    focus: FocusHandle,
    edit: Option<Edit>,
    problem: Option<String>,
    #[cfg(debug_assertions)]
    debug_op: Option<String>,
}

/// A point being dragged: which, the values before, the Y span.
type Drag = (usize, Vec<Vec<f64>>, (f64, f64));

struct Edit {
    input: Entity<InputState>,
    /// Y values (the selection when it opened) or one X bin.
    what: Editing,
    _events: Subscription,
}

#[derive(Clone)]
enum Editing {
    Y(Selection),
    X(usize),
}

pub enum CurveEvent {
    /// What undo and redo can do changed.
    History,
    /// ⌘Z (`true`) or ⇧⌘Z here: the tune's change history takes it.
    Walk(bool),
    /// New values reached the tune: other copies read again.
    Written,
}

impl EventEmitter<CurveEvent> for CurveView {}

impl CurveView {
    /// For a dialog page: without the heading (the page names it).
    pub fn in_dialog(mut self) -> Self {
        self.in_dialog = true;
        self
    }

    pub fn new(backend: BackendHandle, target: String, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            scroll: Default::default(),
            in_dialog: false,
            backend,
            target,
            data: None,
            error: None,
            values: Vec::new(),
            selection: Selection::cell((0, 0)),
            selected: true,
            _focus_out: None,
            history: History::default(),
            confirmed: None,
            writing: false,
            generation: 0,
            last_step: None,
            drag: None,
            sweeping: false,
            plot_at: Rc::new(StdCell::new(None)),
            live: None,
            cursor_color: None,
            focus: cx.focus_handle(),
            edit: None,
            problem: None,
            #[cfg(debug_assertions)]
            debug_op: std::env::var("LIBRETUNE_DEBUG_CURVE_OP").ok(),
        };
        view.cursor_color = crate::table_prefs::TablePrefs::get(cx).cursor_color();
        cx.observe_global::<crate::table_prefs::TablePrefs>(|this, cx| {
            this.cursor_color = crate::table_prefs::TablePrefs::get(cx).cursor_color();
            cx.notify();
        })
        .detach();
        view.load(cx);
        view
    }

    /// Read the curve from the backend.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        let read = self
            .backend
            .run(|b| async move { b.get_curve_data(target).await.map_err(|e| e.to_string()) });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.writing || this.generation != generation || this.drag.is_some() {
                    return;
                }
                match result {
                    Ok(data) => {
                        let n = data.y_bins.len().min(data.x_bins.len());
                        this.values = vec![data.x_bins[..n].to_vec(), data.y_bins[..n].to_vec()];
                        this.selection = this.selection.clone().clamped(n.max(1), 1);
                        this.confirmed = Some((this.values.clone(), this.history.clone()));
                        this.data = Some(data);
                        this.error = None;
                        #[cfg(debug_assertions)]
                        eprintln!("[curve] {} y={:?}", this.target, this.values[Y]);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// New live values: move the live marker when it moved enough to see.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let Some(channel) = &data.x_output_channel else {
            return;
        };
        let live = values.get(channel).and_then(|&x| {
            curve_plot::value_at_x(&self.values[X], &self.values[Y], x).map(|y| (x, y))
        });
        let span = self.spans().0;
        let far = |a: f64, b: f64| ((a - b) / (span.1 - span.0).max(1e-9)).abs() > 0.004;
        let moved = match (self.live, live) {
            (Some(a), Some(b)) => far(a.0, b.0) || far(a.1, b.1),
            (a, b) => a.is_some() != b.is_some(),
        };
        if moved {
            self.live = live;
            cx.notify();
        }
    }

    fn count(&self) -> usize {
        self.values.get(Y).map_or(0, Vec::len)
    }

    /// The X and Y spans the plot shows.
    fn spans(&self) -> ((f64, f64), (f64, f64)) {
        let Some(data) = &self.data else {
            return ((0.0, 1.0), (0.0, 1.0));
        };
        (
            curve_plot::axis_span(data.x_axis, &self.values[X]),
            self.drag
                .as_ref()
                .map(|d| d.2)
                .unwrap_or_else(|| curve_plot::axis_span(data.y_axis, &self.values[Y])),
        )
    }

    pub fn walk(&mut self, back: bool, cx: &mut Context<Self>) {
        cx.emit(CurveEvent::Walk(back));
    }

    /// No write of this curve's is under way.
    pub fn settled(&self) -> bool {
        !self.writing
    }

    /// Whether this editor's own steps can undo and redo: what the title
    /// bar's buttons offer when the tune's history has nothing.
    pub fn local_steps(&self) -> (bool, bool) {
        (self.history.can_undo(), self.history.can_redo())
    }

    /// Undo or redo with this curve's own steps (see
    /// [`crate::table_view::TableView::walk_local`]).
    pub fn walk_local(&mut self, back: bool, cx: &mut Context<Self>) {
        let values = if back {
            self.history.undo(&self.values)
        } else {
            self.history.redo(&self.values)
        };
        if let Some(values) = values {
            self.values = values;
            self.problem = None;
            self.last_step = None;
            self.write(cx);
        }
    }

    /// Change the Y values of `selection` with `edit` (which returns how
    /// many stopped at the limits), as one step to undo unless `record` is
    /// false and there is one already (a held key).
    fn change(
        &mut self,
        selection: Selection,
        record: bool,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut [Vec<f64>], &Selection, (f64, f64)) -> usize,
    ) {
        let Some(data) = &self.data else {
            return;
        };
        let before = self.values.clone();
        let limits = (data.y_format.min, data.y_format.max);
        let mut y = vec![self.values[Y].clone()];
        let stopped = edit(&mut y, &selection, limits);
        self.values[Y] = y.remove(0);
        if stopped > 0 {
            let s = Shown::new(&data.y_format, &Units::get(cx));
            self.problem = Some(format!(
                "{stopped} {} stopped at the curve's limit ({} to {}{})",
                if stopped == 1 { "point" } else { "points" },
                table_grid::bin_label(s.value(limits.0), s.digits),
                table_grid::bin_label(s.value(limits.1), s.digits),
                units_suffix(&s.units),
            ));
        }
        if self.values == before {
            cx.notify();
            return;
        }
        if record || !self.history.can_undo() {
            self.history.record(before);
        }
        self.last_step = None;
        self.write(cx);
    }

    /// Write the values shown, one write at a time (see the table view's).
    fn write(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.emit(CurveEvent::History);
        cx.notify();
        if self.writing {
            return;
        }
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let (x, y) = (self.values[X].clone(), self.values[Y].clone());
        let sent = (self.values.clone(), self.history.clone(), self.generation);
        self.writing = true;
        let written = self.backend.run(|b| async move {
            b.update_curve_data(name, Some(y), Some(x))
                .await
                .map_err(|e| e.to_string())
        });
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            let rest = WRITE_GAP.saturating_sub(started.elapsed());
            if !rest.is_zero() {
                cx.background_executor().timer(rest).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                let (values, history, generation) = sent;
                match result {
                    Ok(()) if generation != this.generation => {
                        this.confirmed = Some((values, history));
                        this.write(cx);
                    }
                    Ok(()) => {
                        this.confirmed = Some((values, history));
                        this.load(cx);
                        cx.emit(CurveEvent::Written);
                    }
                    // In the tune, but not on the ECU.
                    Err(e) if ecu_write::kept(&e) => {
                        this.confirmed = Some((values, history));
                        if generation == this.generation {
                            this.load(cx);
                        } else {
                            this.write(cx);
                        }
                        this.problem = Some(e);
                        cx.emit(CurveEvent::Written);
                    }
                    Err(e) => {
                        if let Some((values, history)) = this.confirmed.clone() {
                            this.values = values;
                            this.history = history;
                        }
                        this.generation += 1;
                        this.problem = Some(format!("Couldn't change the curve: {e}"));
                        cx.emit(CurveEvent::History);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    // Selection

    fn click_point(
        &mut self,
        i: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        window.focus(&self.focus, cx);
        let pick = Selection::cell((i, 0));
        self.selection = if e.modifiers.shift {
            self.selection.clone().extend_to((i, 0))
        } else if e.modifiers.secondary(cx) {
            self.selection.clone().add_block(pick)
        } else {
            pick
        };
        self.selected = true;
        self.sweeping = true;
        cx.notify();
    }

    /// A drag across the cells stretches the selection to the one under
    /// the mouse.
    fn sweep_over(&mut self, i: usize, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.sweeping || e.pressed_button != Some(MouseButton::Left) {
            self.sweeping = false;
            return;
        }
        let selection = self.selection.clone().extend_to((i, 0));
        if selection != self.selection {
            self.selection = selection;
            cx.notify();
        }
    }

    // Editing

    fn open_editor(
        &mut self,
        what: Editing,
        text: String,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let end = text.chars().count() as u32;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(text)
                .validate(|text, _| table_grid::is_entry_prefix(text))
        });
        input.update(cx, |input, cx| {
            if replace {
                input.select_all(window, cx);
                input.focus(window, cx);
            } else {
                input.set_cursor_position(
                    gpui_kit::component::input::Position::new(0, end),
                    window,
                    cx,
                );
            }
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.commit(true, window, cx),
                    InputEvent::Blur => {
                        this.commit(false, window, cx);
                        if !this.focus.contains_focused(window, cx) {
                            this.selected = false;
                        }
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
        self.problem = None;
        self.edit = Some(Edit {
            input,
            what,
            _events: events,
        });
        cx.notify();
    }

    /// Edit the selected Y values, from `first` typed or from the focus
    /// point's value.
    fn start_edit(&mut self, first: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let s = Shown::new(&data.y_format, &Units::get(cx));
        let Some(&value) = self.values[Y].get(self.selection.focus.0) else {
            return;
        };
        let replace = first.is_none();
        let text = first.unwrap_or_else(|| table_grid::format_value(s.value(value), s.digits));
        self.open_editor(
            Editing::Y(self.selection.clone()),
            text,
            replace,
            window,
            cx,
        );
    }

    fn start_x_edit(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let s = Shown::new(&data.x_format, &Units::get(cx));
        let Some(&value) = self.values[X].get(i) else {
            return;
        };
        let text = table_grid::format_value(s.value(value), s.digits);
        self.open_editor(Editing::X(i), text, true, window, cx);
    }

    fn set_equal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let Some(mean) = table_grid::mean(&[self.values[Y].clone()], &self.selection) else {
            return;
        };
        let s = Shown::new(&data.y_format, &Units::get(cx));
        let text = table_grid::format_value(s.value(mean), s.digits);
        self.open_editor(Editing::Y(self.selection.clone()), text, true, window, cx);
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn commit(&mut self, keep_on_problem: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), Some(data)) = (&self.edit, &self.data) else {
            return;
        };
        let typed = edit.input.read(cx).value().to_string();
        let what = edit.what.clone();
        let format = match what {
            Editing::Y(_) => &data.y_format,
            Editing::X(_) => &data.x_format,
        };
        let s = Shown::new(format, &Units::get(cx));
        let label = |v: f64| table_grid::bin_label(s.value(v), s.digits);
        let checked = table_grid::parse_entry(&typed)
            .map(|shown| s.unvalue(shown))
            .and_then(|v| table_grid::check_range(v, format.min, format.max))
            .map_err(|error| match error {
                EntryError::NotANumber => format!("“{}” is not a number", typed.trim()),
                EntryError::OutOfRange { lo, hi } => format!(
                    "Enter a value from {} to {}{}",
                    label(lo),
                    label(hi),
                    units_suffix(&s.units)
                ),
            })
            .and_then(|v| match what {
                Editing::X(i) => table_grid::check_bin(&self.values[X], i, v)
                    .map(|_| v)
                    .map_err(|(a, b)| match (a, b) {
                        (Some(a), Some(b)) => {
                            format!(
                                "Keep the X values in order: between {} and {}",
                                label(a),
                                label(b)
                            )
                        }
                        (Some(a), None) => format!("Keep the X values in order: past {}", label(a)),
                        (None, Some(b)) => {
                            format!("Keep the X values in order: before {}", label(b))
                        }
                        (None, None) => "Keep the X values in order".into(),
                    }),
                Editing::Y(_) => Ok(v),
            });
        let value = match checked {
            Ok(value) => value,
            Err(problem) => {
                self.problem = Some(problem);
                if !keep_on_problem {
                    self.edit = None;
                }
                cx.notify();
                return;
            }
        };
        self.edit = None;
        self.problem = None;
        window.focus(&self.focus, cx);
        match what {
            Editing::Y(cells) => self.change(cells, true, cx, |y, selection, _| {
                table_grid::set_cells(y, selection, value);
                0
            }),
            Editing::X(i) => {
                if self.values[X][i] != value {
                    self.history.record(self.values.clone());
                    self.values[X][i] = value;
                    self.write(cx);
                }
            }
        }
    }

    fn step(&mut self, sign: f64, shift: bool, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let s = Shown::new(&data.y_format, &Units::get(cx));
        let delta = sign * table_grid::step(s.digits) * if shift { 10.0 } else { 1.0 };
        let held = self
            .last_step
            .is_some_and(|(was, at)| was == sign && at.elapsed() < STEP_GROUP);
        self.problem = None;
        self.change(
            self.selection.clone(),
            !held,
            cx,
            move |y, selection, (lo, hi)| {
                table_grid::adjust_cells(y, selection, lo, hi, |v| {
                    let shown = s.value(v) + delta;
                    let scale = 10f64.powi(i32::from(s.digits));
                    s.unvalue((shown * scale).round() / scale)
                })
            },
        );
        self.last_step = Some((sign, Instant::now()));
    }

    fn operate(&mut self, op: Operation, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        if !self.selected {
            return;
        }
        self.problem = None;
        self.change(
            self.selection.clone(),
            true,
            cx,
            move |y, selection, (lo, hi)| table_grid::apply(y, selection, op, lo, hi),
        );
    }

    // Dragging on the plot

    /// Where a window position is on the plot, as fractions.
    fn plot_fraction(&self, at: gpui_kit::Point<Pixels>) -> Option<(f64, f64)> {
        let b = self.plot_at.get()?;
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some((
            f64::from(f32::from(at.x - b.origin.x) / w),
            1.0 - f64::from(f32::from(at.y - b.origin.y) / h),
        ))
    }

    fn press_plot(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((fx, _)) = self.plot_fraction(e.position) else {
            return;
        };
        let (x_span, y_span) = self.spans();
        let Some(i) = curve_plot::nearest(&self.values[X], x_span, fx) else {
            return;
        };
        self.click_point(i, e, window, cx);
        // A point dragged on the plot moves its value; it doesn't select.
        self.sweeping = false;
        if !e.modifiers.shift && !e.modifiers.secondary(cx) {
            self.drag = Some((i, self.values.clone(), y_span));
        }
    }

    fn drag_to(&mut self, fy: f64, cx: &mut Context<Self>) {
        let (Some((i, _, span)), Some(data)) = (&self.drag, &self.data) else {
            return;
        };
        let (i, span) = (*i, *span);
        let s = Shown::new(&data.y_format, &Units::get(cx));
        let raw = curve_plot::value_at(fy.clamp(0.0, 1.0), span);
        let scale = 10f64.powi(i32::from(s.digits));
        let value = s
            .unvalue((s.value(raw) * scale).round() / scale)
            .clamp(data.y_format.min, data.y_format.max);
        if self.values[Y].get(i) != Some(&value) {
            self.values[Y][i] = value;
            cx.notify();
        }
    }

    fn move_on_plot(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        if let Some((_, fy)) = self.plot_fraction(e.position) {
            self.drag_to(fy, cx);
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.sweeping = false;
        let Some((_, before, _)) = self.drag.take() else {
            return;
        };
        if before != self.values {
            self.history.record(before);
            self.write(cx);
        } else {
            cx.notify();
        }
    }

    // Keys

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &e.keystroke;
        let n = self.count();
        if n == 0 {
            return;
        }
        if self.edit.is_some() {
            if keys.key == "escape" {
                cx.stop_propagation();
                self.cancel_edit(window, cx);
            }
            return;
        }
        let custom = crate::keys::custom(cx);
        let bound = |id: &str| {
            SHORTCUTS
                .iter()
                .find(|s| s.id == id)
                .is_some_and(|s| hotkeys::keys(s, &custom).iter().any(|k| pressed(k, keys)))
        };
        if self.selected {
            if bound("table.set_equal") {
                cx.stop_propagation();
                self.set_equal(window, cx);
                return;
            }
            for (id, op) in [
                ("table.interpolate", Operation::Interpolate),
                ("table.smooth", Operation::Smooth),
            ] {
                if bound(id) {
                    cx.stop_propagation();
                    self.operate(op, window, cx);
                    return;
                }
            }
            for (id, sign) in [("table.increase", 1.0), ("table.decrease", -1.0)] {
                if bound(id) {
                    cx.stop_propagation();
                    self.step(sign, keys.modifiers.shift, cx);
                    return;
                }
            }
        }
        for (id, back) in [("table.undo", true), ("table.redo", false)] {
            if bound(id) {
                cx.stop_propagation();
                self.walk(back, cx);
                return;
            }
        }
        let plain = !keys.modifiers.secondary(cx) && !keys.modifiers.alt && self.selected;
        if plain && matches!(keys.key.as_str(), "enter" | "f2") {
            cx.stop_propagation();
            self.start_edit(None, window, cx);
            return;
        }
        if plain && matches!(keys.key.as_str(), "backspace" | "delete") {
            cx.stop_propagation();
            self.start_edit(Some(String::new()), window, cx);
            return;
        }
        if let Some(c) = keys.key_char.as_deref().filter(|_| plain) {
            if c.len() == 1 && c.chars().all(|c| c.is_ascii_digit() || c == '-') {
                cx.stop_propagation();
                self.start_edit(Some(c.to_string()), window, cx);
                return;
            }
        }
        if keys.key == "escape" {
            if self.selected {
                cx.stop_propagation();
                self.selected = false;
                cx.notify();
            }
            return;
        }
        let extend = keys.modifiers.shift;
        let next = match keys.key.as_str() {
            "left" | "right" if !self.selected => self.selection.clone(),
            "left" => self.selection.clone().moved(-1, 0, n, 1, extend),
            "right" => self.selection.clone().moved(1, 0, n, 1, extend),
            "a" if keys.modifiers.secondary(cx) => Selection::all(n, 1),
            _ => return,
        };
        cx.stop_propagation();
        self.selection = next;
        self.selected = true;
        cx.notify();
    }

    // Drawing

    fn plot(&self, data: &CurveData, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = Units::get(cx);
        let (xs, ys) = (
            Shown::new(&data.x_format, &prefs),
            Shown::new(&data.y_format, &prefs),
        );
        let (x_span, y_span) = self.spans();
        let f = |v: f64, span| curve_plot::fraction(v, span) as f32;
        let ticks = |span: (f64, f64), shown: &Shown, wanted| {
            // Round in the units shown, placed back in the INI's.
            let (a, b) = (shown.value(span.0), shown.value(span.1));
            curve_plot::ticks(a.min(b), a.max(b), wanted)
                .into_iter()
                .map(|t| {
                    (
                        f(shown.unvalue(t), span),
                        SharedString::from(table_grid::bin_label(t, shown.digits.min(2))),
                    )
                })
                .collect::<Vec<_>>()
        };
        let points = self.values[X]
            .iter()
            .zip(&self.values[Y])
            .map(|(&x, &y)| (f(x, x_span), f(y, y_span)))
            .collect();
        let selected = (0..self.count())
            .map(|i| self.selected && self.selection.contains((i, 0)))
            .collect();
        let live = self
            .live
            .map(|(x, y)| (f(x, x_span).clamp(0.0, 1.0), f(y, y_span).clamp(0.0, 1.0)));
        div()
            .id("curve-plot")
            .h(px(PLOT_H))
            .w_full()
            .cursor_crosshair()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press_plot))
            .child(curve_plot(
                PlotData {
                    points,
                    selected,
                    x_ticks: ticks(x_span, &xs, 8),
                    y_ticks: ticks(y_span, &ys, 6),
                    live,
                    live_color: self.cursor_color,
                },
                self.plot_at.clone(),
                lt,
            ))
    }

    /// The X values above the Y values, a column per point.
    fn strip(&self, data: &CurveData, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = Units::get(cx);
        let (xs, ys) = (
            Shown::new(&data.x_format, &prefs),
            Shown::new(&data.y_format, &prefs),
        );
        let (lo, hi) = table_grid::value_range(&[self.values[Y].clone()]);
        let live_i = self.live.and_then(|(x, _)| {
            libretune_core::table_surface::bin_position(&self.values[X], x)
                .map(|p| p.round() as usize)
        });
        let editing = |x: bool, i: usize| {
            self.edit.as_ref().and_then(|e| match &e.what {
                Editing::X(at) if x && *at == i => Some(grid_editor(&e.input, lt)),
                Editing::Y(cells) if !x && cells.focus.0 == i => Some(grid_editor(&e.input, lt)),
                _ => None,
            })
        };
        let typed = self.edit.as_ref().and_then(|e| match &e.what {
            Editing::Y(cells) => Some((cells.clone(), e.input.read(cx).value().to_string())),
            Editing::X(_) => None,
        });
        let head = |title: String| {
            grid_head(title, false, lt)
                .w(px(HEAD_W * 2.75))
                .flex_shrink_0()
                .justify_start()
        };
        let x_cells = (0..self.count()).map(|i| {
            let cell = match editing(true, i) {
                Some(editor) => editor,
                None => grid_head(
                    table_grid::bin_label(xs.value(self.values[X][i]), xs.digits),
                    false,
                    lt,
                )
                .cursor_pointer(),
            };
            cell.id(("curve-x", i))
                .flex_1()
                .min_w(px(CELL_MIN_W))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        if e.click_count == 2 {
                            this.start_x_edit(i, window, cx);
                        } else {
                            this.click_point(i, e, window, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e, _, cx| this.sweep_over(i, e, cx)))
                .into_any_element()
        });
        let y_cells = (0..self.count()).map(|i| {
            if let Some(editor) = editing(false, i) {
                return editor
                    .id(("curve-y", i))
                    .flex_1()
                    .min_w(px(CELL_MIN_W))
                    .into_any_element();
            }
            let value = self.values[Y][i];
            let label = match &typed {
                Some((cells, text)) if cells.contains((i, 0)) => text.clone(),
                _ => table_grid::format_value(ys.value(value), ys.digits),
            };
            let look = CellLook {
                heat: Some(table_grid::heat_place(value, lo, hi) as f32),
                selected: self.selected && self.selection.contains((i, 0)),
                live: live_i == Some(i),
                ..CellLook::default()
            };
            grid_cell(label, look, lt)
                .id(("curve-y", i))
                .flex_1()
                .min_w(px(CELL_MIN_W))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.click_point(i, e, window, cx);
                        if e.click_count == 2 {
                            this.start_edit(None, window, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e, _, cx| this.sweep_over(i, e, cx)))
                .into_any_element()
        });
        grid_frame(lt)
            .child(
                grid_row(lt)
                    .child(head(axis_title(&data.x_label, &xs.units)))
                    .children(x_cells),
            )
            .child(
                grid_row(lt)
                    .child(head(axis_title(&data.y_label, &ys.units)))
                    .children(y_cells),
            )
    }

    fn toolbar(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = crate::keys::Shown::now(cx);
        let tip = |label: &str, id: &str| shown.tip(label, id);
        let off = !self.selected;
        toolbar_row()
            .child(
                tool_button("curve-equal", "icons/equal.svg", "Set Equal")
                    .disabled(off)
                    .tooltip(tip(
                        "Set the selected points to one value",
                        "table.set_equal",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.set_equal(window, cx))),
            )
            .child(toolbar_divider(lt))
            .child(
                tool_button("curve-interpolate", "icons/scan.svg", "Interpolate")
                    .disabled(off)
                    .tooltip(tip(
                        "Fill the selected points on a line between the first and last",
                        "table.interpolate",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.operate(Operation::Interpolate, window, cx)
                    })),
            )
            .child(
                tool_button("curve-smooth", "icons/waves.svg", "Smooth")
                    .disabled(off)
                    .tooltip(tip("Even out the selected points", "table.smooth"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.operate(Operation::Smooth, window, cx)
                    })),
            )
    }

    fn status(&self, data: &CurveData, lt: &Lt, cx: &App) -> impl IntoElement {
        let prefs = Units::get(cx);
        let ys = Shown::new(&data.y_format, &prefs);
        let picked = self.selection.count();
        let line = match self.live {
            Some((x, y)) => {
                let xs = Shown::new(&data.x_format, &prefs);
                format!(
                    "Live: {} {} → {}{}",
                    table_grid::bin_label(xs.value(x), xs.digits),
                    xs.units,
                    table_grid::format_value(ys.value(y), ys.digits),
                    units_suffix(&ys.units),
                )
            }
            None if self.selected => format!(
                "{picked} {} selected · {} to {}{}",
                if picked == 1 { "point" } else { "points" },
                table_grid::bin_label(ys.value(data.y_format.min), ys.digits),
                table_grid::bin_label(ys.value(data.y_format.max), ys.digits),
                units_suffix(&ys.units),
            ),
            None => String::new(),
        };
        let small = |s: String, color| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(color)
                .child(s)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(small(line, lt.colors.muted))
            .children(self.problem.clone().map(|p| small(p, lt.colors.danger)))
    }

    /// The right-click menu: what the keys and toolbar do, by name.
    fn menu(
        this: &gpui_kit::WeakEntity<Self>,
        popup: gpui_kit::component::menu::PopupMenu,
        lt: &Lt,
        cx: &App,
    ) -> gpui_kit::component::menu::PopupMenu {
        let Some(view) = this.upgrade() else {
            return popup;
        };
        let picked = view.read(cx).selection.count();
        let shown = crate::keys::Shown::now(cx);
        let key = |id: &str| shown.first(id);
        let item =
            |label: &'static str,
             id: Option<&str>,
             run: fn(&mut CurveView, &mut Window, &mut Context<CurveView>)| {
                let this = this.clone();
                menu_row_keyed(label, id.and_then(key), lt).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |view, cx| run(view, window, cx));
                })
            };
        popup
            .min_w(px(220.))
            .item(menu_heading(
                format!("{picked} {}", if picked == 1 { "point" } else { "points" }),
                lt,
            ))
            .separator()
            .item(item("Set Equal", Some("table.set_equal"), |v, w, cx| {
                v.set_equal(w, cx)
            }))
            .item(item("Increase", Some("table.increase"), |v, _, cx| {
                v.step(1.0, false, cx)
            }))
            .item(item("Decrease", Some("table.decrease"), |v, _, cx| {
                v.step(-1.0, false, cx)
            }))
            .separator()
            .item(item(
                "Interpolate",
                Some("table.interpolate"),
                |v, w, cx| v.operate(Operation::Interpolate, w, cx),
            ))
            .item(item("Smooth", Some("table.smooth"), |v, w, cx| {
                v.operate(Operation::Smooth, w, cx)
            }))
            .separator()
            .item(item("Select All", None, |v, _, cx| {
                v.selection = Selection::all(v.count().max(1), 1);
                v.selected = true;
                cx.notify();
            }))
            .item(item("Clear Selection", None, |v, _, cx| {
                v.selected = false;
                cx.notify();
            }))
    }

    #[cfg(debug_assertions)]
    fn run_debug_ops(&mut self, ops: String, window: &mut Window, cx: &mut Context<Self>) {
        // LIBRETUNE_DEBUG_CURVE_OP=select:a,b|interpolate|smooth|set:<v>|
        // x:<i>,<v>|drag:<i>,<fy>|sweep:a,b|undo, `+` between them.
        for op in ops.split('+').filter(|op| !op.is_empty()) {
            let (name, arg) = op.split_once(':').unwrap_or((op, ""));
            let nums: Vec<f64> = arg
                .split(',')
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            match (name, &nums[..]) {
                ("select", [a, b]) => {
                    self.selection = Selection::cell((*a as usize, 0)).extend_to((*b as usize, 0));
                    self.selected = true;
                }
                ("sweep", [a, b]) => {
                    // A press on cell a, the mouse held down over a..=b.
                    let down = MouseDownEvent {
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    };
                    self.click_point(*a as usize, &down, window, cx);
                    let held = MouseMoveEvent {
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    };
                    let (a, b) = (*a as usize, *b as usize);
                    let path: Vec<usize> = if a <= b {
                        (a..=b).collect()
                    } else {
                        (b..=a).rev().collect()
                    };
                    for i in path {
                        self.sweep_over(i, &held, cx);
                    }
                    self.end_drag(cx);
                }
                ("interpolate", _) => self.operate(Operation::Interpolate, window, cx),
                ("smooth", _) => self.operate(Operation::Smooth, window, cx),
                ("set", _) => {
                    self.start_edit(Some(arg.to_string()), window, cx);
                    self.commit(true, window, cx);
                }
                ("x", [i, _]) => {
                    self.start_x_edit(*i as usize, window, cx);
                    if let Some(edit) = &self.edit {
                        let v = arg.split(',').nth(1).unwrap_or_default().to_string();
                        edit.input
                            .update(cx, |input, cx| input.set_value(v, window, cx));
                    }
                    self.commit(true, window, cx);
                }
                ("drag", [i, fy]) => {
                    let span = self.spans().1;
                    self.drag = Some((*i as usize, self.values.clone(), span));
                    self.drag_to(*fy, cx);
                    self.end_drag(cx);
                }
                ("undo", _) => self.walk(true, cx),
                _ => {}
            }
            eprintln!(
                "[curve] {op}: x={:?} y={:?} problem={:?}",
                self.values[X], self.values[Y], self.problem
            );
        }
        eprintln!(
            "[curve] ops done y={:?} problem={:?}",
            self.values[Y], self.problem
        );
    }
}

fn units_suffix(units: &str) -> String {
    if units.is_empty() {
        String::new()
    } else {
        format!(" {units}")
    }
}

impl Focusable for CurveView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CurveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The plot keeps its height, so a short pane scrolls to the values.
        self.scroll.apply(window);
        let page = self.page(window, cx);
        crate::view_state::scroll_y("curve-scroll", &self.scroll, page).size_full()
    }
}

impl CurveView {
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self._focus_out.is_none() {
            self._focus_out = Some(cx.on_focus_out(&self.focus, window, |this, _, _, cx| {
                if this.edit.is_none() && this.selected {
                    this.selected = false;
                    cx.notify();
                }
            }));
        }
        #[cfg(debug_assertions)]
        if self.data.is_some() {
            if let Some(ops) = self.debug_op.take() {
                cx.defer_in(window, move |this, window, cx| {
                    this.run_debug_ops(ops, window, cx)
                });
            }
        }
        let mut lt = Lt::get(cx).clone();
        if let Some(color) = self.cursor_color {
            lt.colors.live_ring = color;
        }
        let page = div()
            .key_context("CurveEditor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.walk(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.walk(false, cx)))
            .on_mouse_move(cx.listener(|this, e, _, cx| this.move_on_plot(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_drag(cx)),
            )
            .w_full()
            .min_h_full()
            .flex()
            .flex_col()
            .gap(px(12.));
        if let Some(error) = self.error.clone() {
            return page
                .child(page_heading(self.target.clone(), "Curve", &lt))
                .child(note(format!("Couldn't read this curve: {error}"), &lt))
                .child(
                    div().child(button("curve-retry", "Try again").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.error = None;
                            this.load(cx);
                            cx.notify();
                        },
                    ))),
                )
                .into_any_element();
        }
        let Some(data) = self.data.clone() else {
            return page
                .child(page_heading(self.target.clone(), "Curve", &lt))
                .into_any_element();
        };
        page.when(!self.in_dialog, |page| {
            page.child(page_heading(
                data.title.clone(),
                format!("Curve · {}", data.name),
                &lt,
            ))
        })
        .child(self.toolbar(&lt, cx))
        .child({
            let this = cx.entity().downgrade();
            let menu_lt = lt.clone();
            div()
                .id("curve-body")
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(self.plot(&data, &lt, cx))
                .child(self.strip(&data, &lt, cx))
                .context_menu(move |popup, _, cx| Self::menu(&this, popup, &menu_lt, cx))
        })
        .child(self.status(&data, &lt, cx))
        .into_any_element()
    }
}

impl CurveView {
    /// How it is now, to save (PLAN "The app reopens as it was left").
    pub fn view_state(&self) -> crate::view_state::ViewState {
        crate::view_state::ViewState {
            scroll: self.scroll.saved(),
            ..Default::default()
        }
    }

    /// Back to how it was left.
    pub fn restore_view(&mut self, state: crate::view_state::ViewState) {
        self.scroll.restore(state.scroll);
    }
}
