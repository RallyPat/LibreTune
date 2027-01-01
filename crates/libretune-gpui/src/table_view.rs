//! A table in a tab: the grid of its values over its X and Y bins, in
//! heat colours, with a selection you make with the mouse or the keys.
//!
//! Typing a number (or minus, or Backspace to start blank), Enter, F2 or a
//! double-click edits the selected cells, the value showing in all of them
//! as it is typed: Enter (or clicking away) sets them, Escape leaves them.
//! Increase / Decrease (`>` `.` / `<` `,` by default, Shift for ten) step
//! them by a unit of the last digit shown. Shift+click or Shift+drag adds
//! a block to the selection. ⌘Z / ⇧⌘Z (or the title bar's buttons) undo
//! and redo, per table.
//!
//! The toolbar above the grid: Set Equal (`=`, the editor on the
//! selection's average), Multiply… (`*`) and Add… (an amount in its place),
//! Interpolate (`/`), Across (`h`), Down (`v`) and Smooth (`s`). Every
//! change stops at the table's limits and says how many cells did.
//!
//! The view only draws and routes input; what the grid shows (heat steps,
//! labels, which way Y runs), how the selection moves and what a typed value
//! means are `libretune_core::table_grid`'s.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Copy, InputEvent, InputState, Paste, Position, Redo, Undo};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu};
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollHandle,
    SharedString, Subscription, Window,
};
use libretune_backend::ecu_write;
use libretune_backend::table_internals::{TableData, ValueFormat};
use libretune_core::display_units::{Conversion, UnitPrefs};
use libretune_core::hotkeys::{self, SHORTCUTS};
use libretune_core::table_grid::{self, Cell, EntryError, History, Operation, Selection, Trail};

use crate::bridge::BackendHandle;
use crate::locks::Locks;
use crate::look::{AppData, Lt};
use crate::theme::text;
use crate::ui::{
    button, cell_w_for, fit_cells, grid_cell, grid_corner, grid_editor, grid_frame, grid_head,
    grid_row, grid_trail, held_button, keep_cell_in_view, menu_heading, menu_row_keyed, note,
    number_field, page_heading, primary_button, segmented, surface_info, surface_marks,
    table_surface, tool_button, toolbar_divider, toolbar_row, CellLook, Picked, SurfaceLook,
    CELL_MAX_W, CELL_MIN_H, CELL_MIN_W, HAND_SCROLL_HOLD, HEAD_W,
};
use crate::units::Units;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Disableable as _;
use libretune_core::table_surface::{self, Camera, Surface};

/// Increase/Decrease repeats closer together than this are one change to
/// undo (a held key).
const STEP_GROUP: Duration = Duration::from_millis(600);

/// The shortest time between two writes of a table to the ECU. The first
/// change goes at once; changes within this wait and go together, so a
/// held key sends ten writes a second rather than one per repeat.
const WRITE_GAP: Duration = Duration::from_millis(100);

/// The widest and tallest a value cell gets in a dialog, where the grid
/// grows to fill its place beside the settings.
const CELL_MAX_IN_DIALOG: (f32, f32) = (132., 52.);

mod log_follow;

pub struct TableView {
    /// Drawn inside a dialog page: no heading of its own.
    in_dialog: bool,
    backend: BackendHandle,
    /// The table's INI name (or map name) as the sidebar gave it.
    target: String,
    /// The project, for where its locked cells are saved.
    project_key: Option<String>,
    /// Cells every change leaves as they are.
    locked: BTreeSet<Cell>,
    /// The cells the assistant proposes changing, every table's: (table,
    /// x, y, accepted or rejected so far). Outlined while undecided or
    /// accepted, struck through once rejected.
    proposed: Vec<(String, usize, usize, Option<bool>)>,
    data: Option<TableData>,
    error: Option<String>,
    /// Where the first Y bin is drawn (Settings: "Table Y axis zero at
    /// bottom").
    zero_at_bottom: bool,
    selection: Selection,
    /// Whether the selection shows: Escape or the focus leaving the table
    /// hides it (nothing is selected), a click or an arrow key brings it
    /// back. The keys that change values need it.
    selected: bool,
    /// A cell was picked (clicked, moved to, restored), not just the
    /// first one a table opens on: the slice follows it, else the engine.
    picked: bool,
    _focus_out: Option<Subscription>,
    /// The values before each change, for undo and redo.
    history: History,
    /// Shown as numbers or as a surface.
    mode: Mode,
    /// The slice under the grid shown: the cell's row and column as lines.
    slice: bool,
    /// Where the surface is seen from.
    camera: Camera,
    /// A drag turning the surface: where the pointer was last.
    turning: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    /// Where the engine is in the table, as fractional (column, row), from
    /// its axis channels; `None` without live data.
    live: Option<(f64, f64)>,
    /// Show the live position and its trail (F).
    follow: bool,
    /// Where the engine has been, on the grid.
    trail: Trail,
    /// The log followed instead of the ECU (`log_link`), its axis
    /// channels read; one being read; the trail at its cursor; what
    /// finding a cell in it said.
    log: Option<log_follow::FollowLog>,
    log_reading: Option<std::path::PathBuf>,
    log_trail: Vec<((f64, f64), f64)>,
    log_note: Option<String>,
    /// The trail's clock.
    started: Instant,
    /// Settings: how long trail points last (0 = always), the trail's and
    /// the live cell's colours (`None` = the theme's).
    trail_fade: f64,
    trail_color: Option<gpui_kit::Hsla>,
    cursor_color: Option<gpui_kit::Hsla>,
    /// The values when the table was first read, for "When opened".
    opened: Option<Vec<Vec<f64>>>,
    /// What the surface was last worked out from, its shapes and look:
    /// worked out again only when one of those changes.
    plot_drawn: Option<(PlotKey, Rc<Surface>, SurfaceLook)>,
    /// When the live point last redrew the surface, to keep that to
    /// [`SURFACE_LIVE`].
    live_drawn: Instant,
    /// The values (and history) the ECU last took: what a refused write
    /// goes back to.
    confirmed: Option<(Vec<Vec<f64>>, History)>,
    /// A write is out; changes meanwhile wait for the next.
    writing: bool,
    /// Counts changes to the values shown, so a write or read that
    /// finishes after a newer change does not undo it.
    generation: u64,
    /// The last Increase/Decrease and when, to make a held key's repeats
    /// one change.
    last_step: Option<(f64, Instant)>,
    /// A drag is extending the selection.
    dragging: bool,
    /// The values' scroll position, which the headers follow.
    scroll: ScrollHandle,
    /// The same, kept with the app's state.
    kept_scroll: crate::view_state::KeptScroll,
    /// When the user last scrolled the values: following leaves the
    /// scrolling to them for a while.
    scrolled_by_hand: Option<Instant>,
    /// How wide the page was last drawn, to share out over the columns.
    page_w: f32,
    /// The height the grid can have, when last drawn, and the whole
    /// editor's.
    grid_h: f32,
    page_h: f32,
    focus: FocusHandle,
    /// The value being typed, in the selection's focus cell.
    edit: Option<Edit>,
    /// Multiply or Add open in the toolbar, with the amount being typed.
    adjust: Option<Adjust>,
    /// An axis bin being typed in its header.
    bin_edit: Option<BinEdit>,
    /// The amounts last used to Multiply and Add by, offered again.
    last_amounts: (String, String),
    /// Why the last value typed was not taken, or a write failed.
    problem: Option<String>,
    /// What the last file action did (saved, loaded), under the grid.
    notice: Option<String>,
    /// The last change moved cells a lot (Settings › Tables).
    warning: Option<String>,
    /// The generator the table can be seeded with (⋯ › Generate…).
    generator: Option<crate::table_dialogs::Generator>,
    /// Debug: LIBRETUNE_DEBUG_TABLE_EDIT=<text> types <text> into the
    /// first cell once the table loads; a trailing `!` presses Enter.
    #[cfg(debug_assertions)]
    debug_edit: Option<String>,
}

/// What a surface's shapes are worked out from.
#[derive(PartialEq)]
struct PlotKey {
    camera: Camera,
    selection: Option<Selection>,
    x_bins: Vec<f64>,
    y_bins: Vec<f64>,
    z: Vec<Vec<f64>>,
    /// Stands for the theme.
    ground: gpui_kit::Hsla,
}

/// The operations that work cells out from others, by their shortcuts.
const OPERATIONS: [(&str, Operation); 4] = [
    ("table.interpolate", Operation::Interpolate),
    ("table.interpolate_h", Operation::InterpolateAcross),
    ("table.interpolate_v", Operation::InterpolateDown),
    ("table.smooth", Operation::Smooth),
];

/// How a table is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Grid,
    Surface,
}

/// How often at most the live point moves on a surface: every move
/// repaints the whole surface.
const SURFACE_LIVE: Duration = Duration::from_millis(100);

/// The surface turns this far for a drag across this many pixels.
const TURN_SPAN: f32 = 500.0;

/// What a table tells the window around it.
pub enum TableEvent {
    /// What undo and redo can do changed (the title bar's buttons).
    History,
    /// ⌘Z (`true`) or ⇧⌘Z here: the tune's change history takes it.
    Walk(bool),
    /// New values reached the tune: other copies of the table read again.
    Written,
    /// Ask the AI assistant about this table (its title).
    Ask(String),
}

impl EventEmitter<TableEvent> for TableView {}

/// What the toolbar's amount does to the selected cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdjustKind {
    Multiply,
    Add,
}

struct Adjust {
    kind: AdjustKind,
    input: Entity<InputState>,
    _events: Subscription,
}

/// An axis bin being typed: the Y axis (`y`) or the X, and which.
struct BinEdit {
    y: bool,
    index: usize,
    input: Entity<InputState>,
    _events: Subscription,
}

struct Edit {
    input: Entity<InputState>,
    /// The cells it was opened for: they get the value, even when the
    /// click that ends the edit has already moved the selection.
    cells: Selection,
    _events: Subscription,
}

impl TableView {
    /// For a dialog page: without the heading (the page names it).
    pub fn in_dialog(mut self) -> Self {
        self.in_dialog = true;
        self
    }

    pub fn new(
        backend: BackendHandle,
        target: String,
        project_key: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scroll = ScrollHandle::new();
        let mut view = Self {
            in_dialog: false,
            backend,
            target,
            project_key,
            locked: BTreeSet::new(),
            proposed: Vec::new(),
            data: None,
            error: None,
            zero_at_bottom: false,
            selection: Selection::cell((0, 0)),
            selected: true,
            picked: false,
            _focus_out: None,
            history: History::default(),
            mode: Mode::Grid,
            // LIBRETUNE_DEBUG_TABLE_SLICE: tables open with the slice shown.
            slice: cfg!(debug_assertions)
                && std::env::var_os("LIBRETUNE_DEBUG_TABLE_SLICE").is_some(),
            camera: Camera::default(),
            turning: None,
            live: None,
            follow: true,
            trail: Trail::default(),
            log: None,
            log_reading: None,
            log_trail: Vec::new(),
            log_note: None,
            started: Instant::now(),
            trail_fade: 8.0,
            trail_color: None,
            cursor_color: None,
            opened: None,
            plot_drawn: None,
            live_drawn: Instant::now(),
            confirmed: None,
            writing: false,
            generation: 0,
            last_step: None,
            dragging: false,
            scroll: scroll.clone(),
            kept_scroll: crate::view_state::KeptScroll::on(scroll),
            scrolled_by_hand: None,
            page_w: 0.0,
            grid_h: 0.0,
            page_h: 0.0,
            focus: cx.focus_handle(),
            edit: None,
            adjust: None,
            bin_edit: None,
            last_amounts: ("1".into(), "0".into()),
            problem: None,
            notice: None,
            warning: None,
            generator: None,
            #[cfg(debug_assertions)]
            debug_edit: std::env::var("LIBRETUNE_DEBUG_TABLE_EDIT").ok(),
        };
        // Debug: LIBRETUNE_DEBUG_TABLE_MODE=3d opens tables as surfaces,
        // `3d:<yaw>,<pitch>` also turns them.
        #[cfg(debug_assertions)]
        if let Ok(mode) = std::env::var("LIBRETUNE_DEBUG_TABLE_MODE") {
            if let Some(rest) = mode.strip_prefix("3d") {
                view.mode = Mode::Surface;
                let angles: Vec<f64> = rest
                    .trim_start_matches(':')
                    .split(',')
                    .filter_map(|a| a.trim().parse().ok())
                    .collect();
                if let [yaw, pitch] = angles[..] {
                    view.camera = Camera {
                        yaw,
                        pitch,
                        ..Camera::default()
                    };
                }
            }
        }
        view.apply_prefs(&crate::table_prefs::TablePrefs::get(cx));
        cx.observe_global::<crate::table_prefs::TablePrefs>(|this, cx| {
            this.apply_prefs(&crate::table_prefs::TablePrefs::get(cx));
            cx.notify();
        })
        .detach();
        cx.observe_global::<crate::log_link::LogLink>(|this, cx| this.follow_log(cx))
            .detach();
        view.load(cx);
        view
    }

    /// Settings › Tables: which way Y runs, the colours, the trail's fade.
    fn apply_prefs(&mut self, prefs: &crate::table_prefs::TablePrefs) {
        self.zero_at_bottom = prefs.zero_at_bottom;
        self.trail_fade = prefs.fade;
        self.trail_color = prefs.trail_color();
        self.cursor_color = prefs.cursor_color();
    }

    /// Read the table from the backend.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        let read = self.backend.run(|b| async move {
            let data = b
                .get_table_data(target.clone())
                .await
                .map_err(|e| e.to_string())?;
            let generator = b.table_generator(target).await.ok().flatten();
            Ok::<_, String>((data, generator))
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                // Values changed since the read began: they win, and their
                // write reads back again.
                if this.writing || this.generation != generation {
                    return;
                }
                match result {
                    Ok((data, generator)) => {
                        this.generator =
                            generator.and_then(crate::table_dialogs::Generator::from_backend);
                        let (cols, rows) = size(&data);
                        this.selection = this.selection.clone().clamped(cols, rows);
                        this.confirmed = Some((data.z_values.clone(), this.history.clone()));
                        if this.opened.is_none() {
                            this.opened = Some(data.z_values.clone());
                        }
                        this.locked = this.saved_locks(&data.name, cx);
                        this.data = Some(data);
                        this.error = None;
                        this.follow_log(cx);
                        // Debug: LIBRETUNE_DEBUG_TABLE_SCROLL=x,y starts
                        // scrolled, to see the headers follow.
                        #[cfg(debug_assertions)]
                        if let Some((x, y)) = std::env::var("LIBRETUNE_DEBUG_TABLE_SCROLL")
                            .ok()
                            .and_then(|v| {
                                let (x, y) = v.split_once(',')?;
                                Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
                            })
                        {
                            this.scroll.set_offset(gpui_kit::point(px(-x), px(-y)));
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// New live values: move the live position, redrawing only when it
    /// moved enough to show (another cell in the grid; a little on the
    /// surface). The axis channels are the table's own, or RPM and MAP
    /// when its INI names none.
    /// The assistant's review changed: its proposed cells, for all tables.
    pub fn set_proposed(
        &mut self,
        marks: Vec<(String, usize, usize, Option<bool>)>,
        cx: &mut Context<Self>,
    ) {
        if marks != self.proposed {
            self.proposed = marks;
            cx.notify();
        }
    }

    /// This table's proposed cell at (col, row), if any: its decision.
    fn proposed_at(&self, col: usize, row: usize) -> Option<Option<bool>> {
        let name = self.data.as_ref().map(|d| d.name.as_str());
        self.proposed
            .iter()
            .find(|(t, x, y, _)| {
                *x == col && *y == row && (t == &self.target || Some(t.as_str()) == name)
            })
            .map(|m| m.3)
    }

    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        // Following a log, the ECU's position waits.
        if self.log.is_some() {
            return;
        }
        let channel = |named: &Option<String>, fallback: &str| match named {
            Some(name) => values.get(name).copied(),
            None => values.get(fallback).copied(),
        };
        let live = channel(&data.x_output_channel, "rpm")
            .zip(channel(&data.y_output_channel, "map"))
            .and_then(|(x, y)| {
                table_surface::bin_position(&data.x_bins, x)
                    .zip(table_surface::bin_position(&data.y_bins, y))
            });
        if !self.follow {
            self.live = live;
            return;
        }
        let now = self.started.elapsed().as_secs_f64();
        // A trail sample is due four times a second while it shows.
        let trail_moved = self.mode == Mode::Grid
            && self.trail.sample(live, now)
            && !self.trail.visible(now, self.trail_fade).is_empty();
        let cell = |p: Option<(f64, f64)>| p.map(|(c, r)| (c.round() as i64, r.round() as i64));
        let moved = trail_moved
            || match (self.live, live) {
                (Some(a), Some(b)) => match self.mode {
                    Mode::Grid => cell(Some(a)) != cell(Some(b)),
                    // Each redraw paints the whole surface: at most
                    // SURFACE_LIVE apart.
                    Mode::Surface => {
                        ((a.0 - b.0).abs() > 0.01 || (a.1 - b.1).abs() > 0.01)
                            && self.live_drawn.elapsed() >= SURFACE_LIVE
                    }
                },
                (a, b) => a.is_some() != b.is_some(),
            };
        if !moved {
            return;
        }
        self.live = live;
        self.live_drawn = Instant::now();
        self.keep_live_in_view(cx);
        cx.notify();
    }

    /// Following, the live cell is kept in view as the engine moves (a
    /// table may not fit), unless a cell is being typed in or the user
    /// scrolled the values in the last few seconds.
    fn keep_live_in_view(&self, cx: &App) {
        let Some((c, r)) = self.live else {
            return;
        };
        let by_hand = self
            .scrolled_by_hand
            .is_some_and(|t| t.elapsed() < HAND_SCROLL_HOLD);
        if self.mode != Mode::Grid || self.edit.is_some() || by_hand {
            return;
        }
        let (cols, rows) = self.cols_rows();
        if cols == 0 || rows == 0 {
            return;
        }
        let col = (c.round().max(0.0) as usize).min(cols - 1);
        let row = (r.round().max(0.0) as usize).min(rows - 1);
        let shown = if self.zero_at_bottom {
            rows - 1 - row
        } else {
            row
        };
        keep_cell_in_view(
            &self.scroll,
            (col, shown),
            (cols, rows),
            self.cell_w(cols, &Units::get(cx), Lt::get(cx)),
            self.row_h(rows, Lt::get(cx)),
        );
    }

    /// Turn the grid the other way up: every table's, as in Settings.
    fn flip_y(&mut self, cx: &mut Context<Self>) {
        let bottom = !self.zero_at_bottom;
        crate::table_prefs::change(
            &self.backend,
            "table_y_axis_bottom",
            bottom.to_string(),
            cx,
            |p| p.zero_at_bottom = bottom,
        );
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            self.turning = None;
            cx.notify();
        }
    }

    /// The surface, with its selection and live point, and the drag,
    /// scroll and double-click that turn, zoom and reset it.
    fn surface_view(
        &mut self,
        data: &TableData,
        prefs: &UnitPrefs,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = PlotKey {
            camera: self.camera,
            selection: self.selected.then(|| self.selection.clone()),
            x_bins: data.x_bins.clone(),
            y_bins: data.y_bins.clone(),
            z: data.z_values.clone(),
            ground: lt.colors.bg,
        };
        let (surface, look) = match &self.plot_drawn {
            Some((drawn, surface, look)) if *drawn == key => (surface.clone(), look.clone()),
            _ => {
                let surface = Rc::new(table_surface::surface(
                    &data.x_bins,
                    &data.y_bins,
                    &data.z_values,
                    self.camera,
                ));
                let (lo, hi) = table_grid::value_range(&data.z_values);
                let selected = key
                    .selection
                    .iter()
                    .flat_map(Selection::cells)
                    .filter_map(|(c, r)| surface.points.get(r).and_then(|row| row.get(c)).copied())
                    .collect();
                let look = SurfaceLook { lo, hi, selected };
                self.plot_drawn = Some((key, surface.clone(), look.clone()));
                (surface, look)
            }
        };
        let live = self.live.filter(|_| self.follow).and_then(|(c, r)| {
            table_surface::value_at(&data.z_values, c, r).map(|v| surface.point(c, r, v))
        });
        // The value being edited (the selection's focus), as TS-style
        // tuning tools mark it: on the surface with its value, and its
        // bins, value and starting value in the corner.
        let (x, y, z) = (
            Shown::new(&data.x_format, prefs),
            Shown::new(&data.y_format, prefs),
            Shown::new(&data.z_format, prefs),
        );
        let (col, row) = self.selection.focus;
        let value = data
            .z_values
            .get(row)
            .and_then(|r| r.get(col))
            .copied()
            .filter(|_| self.selected);
        let shown = |s: &Shown, v: f64| {
            let n = table_grid::format_value(s.value(v), s.digits);
            if s.units.is_empty() {
                n
            } else {
                format!("{n} {}", s.units)
            }
        };
        let picked = value.map(|v| {
            let (top, floor) = surface.point(col as f64, row as f64, v);
            Picked {
                top,
                floor,
                label: table_grid::format_value(z.value(v), z.digits).into(),
            }
        });
        let mut info: Vec<(SharedString, SharedString)> = Vec::new();
        if let Some(b) = data.x_bins.get(col).filter(|_| self.selected) {
            info.push((data.x_axis_name.clone().into(), shown(&x, *b).into()));
        }
        if let Some(b) = data.y_bins.get(row).filter(|_| self.selected) {
            info.push((data.y_axis_name.clone().into(), shown(&y, *b).into()));
        }
        if let Some(v) = value {
            info.push(("Value".into(), shown(&z, v).into()));
        }
        if let Some(v) = self
            .opened
            .as_ref()
            .and_then(|o| o.get(row).and_then(|r| r.get(col)))
            .filter(|_| self.selected)
        {
            info.push(("When opened".into(), shown(&z, *v).into()));
        }
        div()
            .id("table-surface")
            .flex_1()
            .min_h(px(240.))
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(lt.colors.border)
            .bg(lt.colors.panel)
            .overflow_hidden()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if e.click_count == 2 {
                        this.camera = Camera::default();
                        this.turning = None;
                    } else {
                        this.turning = Some(e.position);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let Some(from) = this.turning else {
                    return;
                };
                if e.pressed_button != Some(MouseButton::Left) {
                    this.turning = None;
                    return;
                }
                let d = e.position - from;
                this.camera = this.camera.turned(
                    f64::from(f32::from(d.x) / TURN_SPAN),
                    f64::from(f32::from(d.y) / TURN_SPAN),
                );
                this.turning = Some(e.position);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.turning = None),
            )
            .on_scroll(cx.listener(|this, e: &gpui_kit::ScrollEvent, _, cx| {
                // In a dialog the wheel scrolls the page; with Cmd or Ctrl
                // held it zooms here.
                if this.in_dialog {
                    if !e.modifiers.secondary(cx) {
                        return;
                    }
                    cx.stop_propagation();
                }
                let dy = f32::from(e.delta.pixel_delta(px(16.)).y);
                if dy != 0.0 {
                    this.camera = this.camera.zoomed(f64::from((dy / 300.0).exp()));
                    cx.notify();
                }
            }))
            .relative()
            .child(table_surface(surface, look, lt))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(surface_marks(picked, live, lt)),
            )
            .child(surface_info(info, lt))
    }

    /// A value cell's width: the page shared out over the columns, between
    /// the narrowest a value fits in and the widest that still reads as a
    /// grid.
    fn cell_w(&self, cols: usize, prefs: &UnitPrefs, lt: &Lt) -> f32 {
        let most = if self.in_dialog {
            CELL_MAX_IN_DIALOG.0
        } else {
            CELL_MAX_W
        };
        let chars = self.data.as_ref().map_or(0, |d| longest_label(d, prefs));
        let least = cell_w_for(chars, lt).min(CELL_MIN_W);
        fit_cells(cols, self.page_w - HEAD_W - 2., least, CELL_MIN_W, most)
    }

    /// A row's height: the usual one; less when the whole table then fits;
    /// in a dialog also more, to fill the place it has beside the settings.
    fn row_h(&self, rows: usize, lt: &Lt) -> f32 {
        let usual = lt.metrics.row;
        let most = if self.in_dialog {
            CELL_MAX_IN_DIALOG.1
        } else {
            usual
        };
        let least = Self::least_row_h(lt);
        fit_cells(rows, self.grid_h - usual - 2., least, usual, most).floor()
    }

    fn least_row_h(lt: &Lt) -> f32 {
        f32::from(lt.text(CELL_MIN_H)).min(lt.metrics.row)
    }

    /// The height its tab or dialog gave it.
    pub fn set_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if (self.page_h - height).abs() > 0.5 {
            self.page_h = height;
            cx.notify();
        }
    }

    /// The height a dialog should give it, when there is room: its rows at
    /// their tallest, the toolbar and the status line. The 3D view takes
    /// all there is.
    pub fn wanted_height(&self, lt: &Lt) -> f32 {
        let (_, rows) = self.cols_rows();
        match self.mode {
            Mode::Surface => f32::INFINITY,
            Mode::Grid => rows as f32 * CELL_MAX_IN_DIALOG.1 + lt.metrics.row + 90.,
        }
    }

    /// The height a dialog shows all its rows in, at their shortest.
    pub fn whole_height(&self, lt: &Lt) -> f32 {
        let (_, rows) = self.cols_rows();
        match self.mode {
            Mode::Surface => 0.,
            Mode::Grid => rows as f32 * Self::least_row_h(lt) + lt.metrics.row + 90.,
        }
    }

    fn cols_rows(&self) -> (usize, usize) {
        self.data.as_ref().map(size).unwrap_or((0, 0))
    }

    fn press_cell(
        &mut self,
        cell: Cell,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.click_cell(cell, e.modifiers.shift, e.click_count, window, cx);
    }

    fn click_cell(
        &mut self,
        cell: Cell,
        shift: bool,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A click elsewhere ends typing first, for the cells it was for.
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        if clicks == 2 && !shift {
            self.selection = Selection::cell(cell);
            self.selected = true;
            self.picked = true;
            self.start_edit(None, window, cx);
            return;
        }
        window.focus(&self.focus, cx);
        // Shift adds a block to what is selected; a drag stretches it.
        let shift = shift && self.selected;
        self.selected = true;
        self.picked = true;
        self.selection = if shift {
            self.selection.clone().add_block(Selection::cell(cell))
        } else {
            Selection::cell(cell)
        };
        self.dragging = true;
        cx.notify();
    }

    /// Start typing a value: `first` is the key that started it, or `None`
    /// to begin from the cell's value, selected.
    fn start_edit(&mut self, first: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let (col, row) = self.selection.focus;
        let Some(value) = data.z_values.get(row).and_then(|r| r.get(col)) else {
            return;
        };
        let replace = first.is_none();
        let text = first.unwrap_or_else(|| table_grid::format_value(z.value(*value), z.digits));
        self.open_editor(text, replace, window, cx);
    }

    /// Set Equal: type a value for the selected cells, starting from their
    /// average (Enter takes it as it is).
    fn set_equal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let Some(mean) = table_grid::mean(&data.z_values, &self.selection) else {
            return;
        };
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let text = table_grid::format_value(z.value(mean), z.digits);
        self.open_editor(text, true, window, cx);
    }

    /// Open the editor in the focus cell with `text`, all of it selected
    /// (`replace`, so typing replaces it) or the cursor after it.
    fn open_editor(
        &mut self,
        text: String,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adjust = None;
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
                // After the key that started it, so the next one follows.
                input.set_cursor_position(Position::new(0, end), window, cx);
            }
        });
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => this.commit(true, window, cx),
                // Clicking away keeps what was typed, as a spreadsheet does.
                InputEvent::Blur => {
                    this.commit(false, window, cx);
                    // Clicked outside the table: nothing selected after.
                    if !this.focus.contains_focused(window, cx) {
                        this.selected = false;
                    }
                }
                // Every selected cell shows what is being typed.
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        });
        self.problem = None;
        self.edit = Some(Edit {
            input,
            cells: self.selection.clone(),
            _events: events,
        });
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Set the selected cells to the value typed. Enter keeps a value that
    /// can't be taken open to fix (`keep_on_problem`); clicking away drops
    /// it. Either way the reason shows under the grid.
    fn commit(&mut self, keep_on_problem: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), Some(data)) = (&self.edit, &self.data) else {
            return;
        };
        let typed = edit.input.read(cx).value().to_string();
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let checked = table_grid::parse_entry(&typed)
            .map(|shown| z.unvalue(shown))
            .and_then(|v| table_grid::check_range(v, data.z_format.min, data.z_format.max));
        let value = match checked {
            Ok(value) => value,
            Err(error) => {
                self.problem = Some(match error {
                    EntryError::NotANumber => format!("“{}” is not a number", typed.trim()),
                    EntryError::OutOfRange { lo, hi } => format!(
                        "Enter a value from {} to {}{}",
                        table_grid::bin_label(z.value(lo), z.digits),
                        table_grid::bin_label(z.value(hi), z.digits),
                        if z.units.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", z.units)
                        },
                    ),
                });
                if !keep_on_problem {
                    self.edit = None;
                }
                cx.notify();
                return;
            }
        };
        let cells = edit.cells.clone();
        self.edit = None;
        self.problem = None;
        window.focus(&self.focus, cx);
        self.change(cells, true, cx, |z, selection, _| {
            table_grid::set_cells(z, selection, value);
            0
        });
    }

    /// Increase (`sign` 1) or Decrease (-1) the selected cells by one step
    /// of the last digit shown, ten with Shift, within the table's limits.
    /// A held key's repeats are one change to undo.
    fn step(&mut self, sign: f64, shift: bool, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let delta = sign * table_grid::step(z.digits) * if shift { 10.0 } else { 1.0 };
        let held = self
            .last_step
            .is_some_and(|(s, at)| s == sign && at.elapsed() < STEP_GROUP);
        self.problem = None;
        self.change(
            self.selection.clone(),
            !held,
            cx,
            move |values, selection, (lo, hi)| {
                table_grid::adjust_cells(values, selection, lo, hi, |v| {
                    // Rounded to the shown digits, so steps land on them.
                    let shown = z.value(v) + delta;
                    let scale = 10f64.powi(i32::from(z.digits));
                    z.unvalue((shown * scale).round() / scale)
                })
            },
        );
        self.last_step = Some((sign, Instant::now()));
    }

    /// The table's locked cells as saved for this project.
    fn saved_locks(&self, table: &str, cx: &App) -> BTreeSet<Cell> {
        match (&self.project_key, cx.try_global::<AppData>()) {
            (Some(key), Some(AppData(dir))) => Locks::of(dir, key, table),
            _ => BTreeSet::new(),
        }
    }

    /// Whether every selected cell is locked (then Lock means Unlock).
    fn selection_locked(&self) -> bool {
        self.selected
            && self
                .selection
                .cells()
                .iter()
                .all(|cell| self.locked.contains(cell))
    }

    /// Lock the selected cells, or unlock them when all are locked; saved
    /// for the project at once.
    fn toggle_lock(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        let cells = self.selection.cells();
        if self.selection_locked() {
            for cell in &cells {
                self.locked.remove(cell);
            }
        } else {
            self.locked.extend(cells);
        }
        if let (Some(key), Some(AppData(dir))) = (&self.project_key, cx.try_global::<AppData>()) {
            if let Err(e) = Locks::set(dir, key, &data.name, &self.locked) {
                self.problem = Some(format!("Couldn't save the locked cells: {e}"));
            }
        }
        cx.notify();
    }

    /// Copy the selected block as tab-separated text, rows as the grid
    /// shows them, values in the preferred units at full precision.
    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref().filter(|_| self.selected) else {
            return;
        };
        if !self.selection.kept.is_empty() {
            self.problem = Some("Copy takes one block of cells; select one".into());
            cx.notify();
            return;
        }
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let text = table_grid::copy_text(
            &data.z_values,
            self.selection.bounds(),
            self.zero_at_bottom,
            |v| z.value(v),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// Paste numbers from the clipboard (a spreadsheet's cells, or a list)
    /// at the selection's top left, then select what was pasted over; one
    /// number fills the selection. Locked cells are skipped.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.is_none() || !self.selected {
            return;
        }
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let Some(values) = table_grid::parse_pasted(&text) else {
            self.problem = Some("The clipboard holds no numbers to paste".into());
            cx.notify();
            return;
        };
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        let Some(data) = &self.data else {
            return;
        };
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let zero_at_bottom = self.zero_at_bottom;
        let locked = self.locked.clone();
        let pasted = std::rc::Rc::new(RefCell::new(None));
        let out = pasted.clone();
        self.problem = None;
        self.change(
            self.selection.clone(),
            true,
            cx,
            move |values_now, selection, (lo, hi)| {
                let (area, stopped) = table_grid::paste(
                    values_now,
                    selection,
                    &values,
                    zero_at_bottom,
                    lo,
                    hi,
                    |v| z.unvalue(v),
                    |cell| locked.contains(&cell),
                );
                *out.borrow_mut() = Some(area);
                stopped
            },
        );
        if let Some(area) = pasted.borrow_mut().take() {
            self.selection = area;
        }
        cx.notify();
    }

    /// Right-click on a cell: a cell outside the selection becomes the
    /// selection, so the menu acts on what was clicked.
    fn right_press(&mut self, cell: Cell, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        window.focus(&self.focus, cx);
        if !(self.selected && self.selection.contains(cell)) {
            self.selection = Selection::cell(cell);
        }
        self.selected = true;
        self.picked = true;
        cx.notify();
    }

    /// The menu on a right-clicked cell: where it is and its value, then
    /// every operation with its key, copy and paste, and lock.
    fn cell_menu(
        this: &gpui_kit::WeakEntity<Self>,
        popup: PopupMenu,
        lt: &Lt,
        cx: &App,
    ) -> PopupMenu {
        let Some(view) = this.upgrade() else {
            return popup;
        };
        let view = view.read(cx);
        let Some(data) = &view.data else {
            return popup;
        };
        let shown = crate::keys::Shown::now(cx);
        let key = |id: &str| shown.first(id);
        let z = Shown::new(&data.z_format, &Units::get(cx));
        let (col, row) = view.selection.focus;
        let heading = match data.z_values.get(row).and_then(|r| r.get(col)) {
            Some(&value) if view.selection.count() == 1 => format!(
                "Cell [{col}, {row}]  {}",
                table_grid::format_value(z.value(value), z.digits)
            ),
            _ => format!("{} cells", view.selection.count()),
        };
        let locked = view.selection_locked();
        let item =
            |label: &'static str,
             id: Option<&str>,
             run: fn(&mut TableView, &mut Window, &mut Context<TableView>)| {
                let this = this.clone();
                menu_row_keyed(label, id.and_then(key), lt).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |view, cx| run(view, window, cx));
                })
            };
        popup
            .min_w(px(240.))
            .item(menu_heading(heading, lt))
            .separator()
            .item(item("Set Equal", Some("table.set_equal"), |v, w, cx| {
                v.set_equal(w, cx)
            }))
            .item(item("Multiply…", Some("table.scale"), |v, w, cx| {
                v.open_adjust(AdjustKind::Multiply, w, cx)
            }))
            .item(item("Add…", None, |v, w, cx| {
                v.open_adjust(AdjustKind::Add, w, cx)
            }))
            .separator()
            .item(item(
                "Interpolate",
                Some("table.interpolate"),
                |v, w, cx| v.operate(Operation::Interpolate, w, cx),
            ))
            .item(item(
                "Interpolate Across",
                Some("table.interpolate_h"),
                |v, w, cx| v.operate(Operation::InterpolateAcross, w, cx),
            ))
            .item(item(
                "Interpolate Down",
                Some("table.interpolate_v"),
                |v, w, cx| v.operate(Operation::InterpolateDown, w, cx),
            ))
            .item(item("Smooth", Some("table.smooth"), |v, w, cx| {
                v.operate(Operation::Smooth, w, cx)
            }))
            .item(item("Fill Right", None, |v, _, cx| v.fill(false, cx)))
            .item(item("Fill Down", None, |v, _, cx| v.fill(true, cx)))
            .item(item("Back to When Opened", None, |v, _, cx| {
                v.reset_to_opened(cx)
            }))
            .separator()
            .item(item(
                "Jump to Live",
                Some("table.jump_to_live"),
                |v, w, cx| v.jump_to_live(w, cx),
            ))
            .separator()
            .item(item("Copy", Some("table.copy"), |v, _, cx| v.copy(cx)))
            .item(item("Paste", Some("table.paste"), |v, w, cx| {
                v.paste(w, cx)
            }))
            .separator()
            .item(if locked {
                item("Unlock", None, |v, _, cx| v.toggle_lock(cx))
            } else {
                item("Lock", None, |v, _, cx| v.toggle_lock(cx))
            })
    }

    /// Fill Right / Fill Down over the selected cells (one step to undo).
    fn fill(&mut self, down: bool, cx: &mut Context<Self>) {
        self.problem = None;
        let zero_at_bottom = self.zero_at_bottom;
        self.change(self.selection.clone(), true, cx, move |z, selection, _| {
            table_grid::fill(z, selection, down, zero_at_bottom);
            0
        });
    }

    /// The selected cells back to their values when the table was first
    /// read this session (one step to undo).
    fn reset_to_opened(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.opened.clone() else {
            return;
        };
        self.problem = None;
        self.change(self.selection.clone(), true, cx, move |z, selection, _| {
            for (col, row) in selection.cells() {
                if let (Some(cell), Some(was)) = (
                    z.get_mut(row).and_then(|r| r.get_mut(col)),
                    opened.get(row).and_then(|r| r.get(col)),
                ) {
                    *cell = *was;
                }
            }
            0
        });
    }

    /// Follow mode on or off: the live cell, point and trail show only
    /// while it is on.
    fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        self.trail.clear();
        cx.notify();
    }

    /// Select the cell the engine is in and bring it into view.
    fn jump_to_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((c, r)) = self.live else {
            self.problem = Some("No live position: connect or start the demo".into());
            cx.notify();
            return;
        };
        let (cols, rows) = self.cols_rows();
        if cols == 0 || rows == 0 {
            return;
        }
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        let cell = (
            (c.round().max(0.0) as usize).min(cols - 1),
            (r.round().max(0.0) as usize).min(rows - 1),
        );
        self.selection = Selection::cell(cell);
        self.selected = true;
        self.picked = true;
        self.problem = None;
        window.focus(&self.focus, cx);
        // Centre it in the values' view, as far as they scroll.
        let view = self.scroll.bounds().size;
        let cell_w = self.cell_w(cols, &Units::get(cx), crate::look::Lt::get(cx));
        let row_h = gpui_kit::px(self.row_h(rows, crate::look::Lt::get(cx)));
        let shown = if self.zero_at_bottom {
            rows - 1 - cell.1
        } else {
            cell.1
        };
        let content = gpui_kit::size(px(cell_w * cols as f32), row_h * rows as f32);
        let x = (px((cell.0 as f32 + 0.5) * cell_w) - view.width / 2.)
            .clamp(px(0.), (content.width - view.width).max(px(0.)));
        let y = (row_h * (shown as f32 + 0.5) - view.height / 2.)
            .clamp(px(0.), (content.height - view.height).max(px(0.)));
        self.scroll.set_offset(gpui_kit::point(-x, -y));
        cx.notify();
    }

    /// Save the table (its bins and values) to a `.table` file the user
    /// picks, in the format other tuning tools read.
    fn save_to_file(&mut self, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let folder = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&folder, Some(&format!("{}.table", data.name)));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = picked.await {
                let _ = this.update(cx, |this, cx| this.save_to(path, cx));
            }
        })
        .detach();
    }

    fn save_to(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let shown = path.display().to_string();
        let saved = self.backend.run(move |b| async move {
            b.export_table_to_file(name, path.display().to_string())
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = saved.await.and_then(|r| r);
            #[cfg(debug_assertions)]
            eprintln!("[table-file] save {result:?}");
            let _ = this.update(cx, |this, cx| {
                this.problem = result
                    .err()
                    .map(|e| format!("Couldn't save the table: {e}"));
                this.notice = this.problem.is_none().then(|| format!("Saved to {shown}"));
                cx.notify();
            });
        })
        .detach();
    }

    /// Load a `.table` file the user picks into the table: its bins and
    /// values, when it is the same size. One step to undo (the values).
    fn load_from_file(&mut self, cx: &mut Context<Self>) {
        if self.data.is_none() {
            return;
        }
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.load_from(path, cx));
                }
            }
        })
        .detach();
    }

    fn load_from(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let before = data.z_values.clone();
        let loaded = self.backend.run(move |b| async move {
            b.import_table_from_file(name, path.display().to_string())
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = loaded.await.and_then(|r| r);
            #[cfg(debug_assertions)]
            eprintln!(
                "[table-file] load {:?}",
                result.as_ref().map(|d| d.z_values.first().cloned())
            );
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(data) => {
                        if data.z_values != before {
                            this.history.record(before);
                        }
                        this.confirmed = Some((data.z_values.clone(), this.history.clone()));
                        this.data = Some(data);
                        this.generation += 1;
                        this.problem = None;
                        this.notice = Some("Loaded from the file".into());
                        cx.emit(TableEvent::History);
                        cx.emit(TableEvent::Written);
                    }
                    Err(e) if ecu_write::kept(&e) => {
                        this.history.record(before);
                        this.changed_here_only(e, cx);
                    }
                    Err(e) => {
                        this.problem = Some(format!("Couldn't load the file: {e}"));
                        this.notice = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The bins, size or values changed in the tune, but the ECU missed it:
    /// show the table as it is now, with `message` saying so.
    fn changed_here_only(&mut self, message: String, cx: &mut Context<Self>) {
        self.generation += 1;
        self.load(cx);
        self.problem = Some(message);
        self.notice = None;
        cx.emit(TableEvent::History);
        cx.emit(TableEvent::Written);
    }

    /// Double-click on an axis header: type its bin (in the axis's
    /// preferred units), Enter or clicking away writes it, Escape leaves it.
    fn start_bin_edit(
        &mut self,
        y: bool,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        self.adjust = None;
        let Some(data) = &self.data else {
            return;
        };
        let (bins, format) = if y {
            (&data.y_bins, &data.y_format)
        } else {
            (&data.x_bins, &data.x_format)
        };
        let Some(&value) = bins.get(index) else {
            return;
        };
        let shown = Shown::new(format, &Units::get(cx));
        let text = table_grid::format_value(shown.value(value), shown.digits);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(text)
                .validate(|text, _| table_grid::is_entry_prefix(text))
        });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.commit_bin(true, window, cx),
                    InputEvent::Blur => this.commit_bin(false, window, cx),
                    _ => {}
                },
            );
        self.problem = None;
        self.bin_edit = Some(BinEdit {
            y,
            index,
            input,
            _events: events,
        });
        cx.notify();
    }

    fn cancel_bin_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bin_edit.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Write the bin typed, if it is a number within the axis's range that
    /// keeps the bins in order; otherwise say why (Enter keeps it open).
    fn commit_bin(&mut self, keep_on_problem: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), Some(data)) = (&self.bin_edit, &self.data) else {
            return;
        };
        let (y, index) = (edit.y, edit.index);
        let name = data.name.clone();
        let typed = edit.input.read(cx).value().to_string();
        let (bins, format) = if y {
            (data.y_bins.clone(), &data.y_format)
        } else {
            (data.x_bins.clone(), &data.x_format)
        };
        let shown = Shown::new(format, &Units::get(cx));
        let label = |v: f64| table_grid::bin_label(shown.value(v), shown.digits);
        let checked = table_grid::parse_entry(&typed)
            .map(|v| shown.unvalue(v))
            .map_err(|_| format!("“{}” is not a number", typed.trim()))
            .and_then(|v| {
                table_grid::check_range(v, format.min, format.max).map_err(|_| {
                    format!(
                        "Enter a bin from {} to {}",
                        label(format.min),
                        label(format.max)
                    )
                })
            })
            .and_then(|v| {
                table_grid::check_bin(&bins, index, v)
                    .map(|_| v)
                    .map_err(|(a, b)| match (a, b) {
                        (Some(a), Some(b)) => format!(
                            "Keep the bins in order: between {} and {}",
                            label(a),
                            label(b)
                        ),
                        (Some(a), None) => format!("Keep the bins in order: past {}", label(a)),
                        (None, Some(b)) => format!("Keep the bins in order: before {}", label(b)),
                        (None, None) => "Keep the bins in order".into(),
                    })
            });
        let value = match checked {
            Ok(value) => value,
            Err(problem) => {
                self.problem = Some(problem);
                if !keep_on_problem {
                    self.bin_edit = None;
                }
                cx.notify();
                return;
            }
        };
        self.bin_edit = None;
        self.problem = None;
        window.focus(&self.focus, cx);
        if bins.get(index) == Some(&value) {
            cx.notify();
            return;
        }
        let mut bins = bins;
        bins[index] = value;
        // Shown at once; the ECU's answer reads the table again.
        if let Some(data) = &mut self.data {
            if y {
                data.y_bins = bins.clone();
            } else {
                data.x_bins = bins.clone();
            }
        }
        let written = self.backend.run(move |b| async move {
            b.update_table_axis(name, y, bins)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.problem = Some(match ecu_write::kept(&e) {
                        true => e,
                        false => format!("Couldn't change the axis: {e}"),
                    });
                }
                this.load(cx);
                cx.emit(TableEvent::Written);
            });
        })
        .detach();
        cx.notify();
    }

    /// Re-bin…: new X and Y bins in a dialog.
    fn open_rebin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        let Some(data) = &self.data else {
            return;
        };
        let data = data.clone();
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        let prefs = Units::get(cx);
        let form = cx.new(|cx| crate::table_dialogs::RebinForm::new(&data, &prefs, window, cx));
        let this = cx.entity().downgrade();
        let title = format!("Re-bin {}", data.title);
        window.open_dialog(cx, move |dialog, _, _| {
            let (form, this) = (form.clone(), this.clone());
            dialog
                .w(px(720.))
                .title(title.clone())
                .child(form.clone())
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            button("rebin-cancel", "Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(primary_button("rebin-apply", "Apply").on_click(
                            move |_, window, cx| {
                                let Some(rebin) = form.update(cx, |f, cx| f.checked(cx)) else {
                                    return;
                                };
                                let _ = this.update(cx, |this, cx| this.rebin(rebin, cx));
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }

    /// Generate…: seed the table from a few things about the engine.
    fn open_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        let (Some(data), Some(kind)) = (&self.data, self.generator) else {
            return;
        };
        let title = format!("Generate {}", data.title);
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        let prefs = Units::get(cx);
        let form = cx.new(|cx| crate::table_dialogs::GenerateForm::new(kind, &prefs, window, cx));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let (form, this) = (form.clone(), this.clone());
            dialog
                .w(px(680.))
                .title(title.clone())
                .child(form.clone())
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            button("gen-cancel", "Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(primary_button("gen-apply", "Generate").on_click(
                            move |_, window, cx| {
                                let Some(g) = form.update(cx, |f, cx| f.checked(cx)) else {
                                    return;
                                };
                                let _ = this.update(cx, |this, cx| this.generate(g, cx));
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }

    /// Seed the values from the generator (and the bins, if asked): one
    /// entry in the tune's change history.
    fn generate(&mut self, g: crate::table_dialogs::Generate, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let (x, y) = (data.x_bins.clone(), data.y_bins.clone());
        let rebuild = g.rebuild_axes;
        let made = self.backend.run(move |b| async move {
            // The generators don't use cylinders, displacement, injectors
            // or the injection and ignition modes: placeholders, as the
            // other app sends.
            let out = b
                .generate_table_values(
                    name.clone(),
                    x,
                    y,
                    4,
                    2000.0,
                    440.0,
                    g.fuel.into(),
                    g.aspiration.into(),
                    g.stroke.into(),
                    "sequential".into(),
                    "wasted_spark".into(),
                    g.idle_rpm,
                    g.redline_rpm,
                    g.boost_kpa,
                    g.wot_afr,
                    g.octane,
                    g.compression,
                    g.chamber.map(str::to_string),
                    Some(g.rebuild_axes),
                )
                .await
                .map_err(|e| e.to_string())?;
            let bins = |key: &str| serde_json::from_value::<Vec<f64>>(out[key].clone()).ok();
            let z: Vec<Vec<f64>> = serde_json::from_value(out["z_values"].clone())
                .map_err(|_| "the generator returned no values".to_string())?;
            if g.rebuild_axes {
                let x = bins("x_bins").map(|x| (false, x));
                let y = bins("y_bins").filter(|y| y.len() > 1).map(|y| (true, y));
                for (y, bins) in x.into_iter().chain(y) {
                    match b.update_table_axis(name.clone(), y, bins).await {
                        Ok(()) => {}
                        // In the tune: the values go with it, and their write
                        // sends it again or says that the ECU missed it.
                        Err(e) if ecu_write::kept(&e.to_string()) => {}
                        Err(e) => return Err(e.to_string()),
                    }
                }
            }
            Ok::<_, String>(z)
        });
        cx.spawn(async move |this, cx| {
            let result = made.await.and_then(|r| r);
            #[cfg(debug_assertions)]
            eprintln!(
                "[generate] {:?}",
                result.as_ref().map(|z| z.first().cloned())
            );
            let _ = this.update(cx, |this, cx| match result {
                Ok(z) => {
                    if rebuild {
                        this.history = History::default();
                    }
                    let all = Selection::all(z.first().map_or(0, Vec::len), z.len());
                    this.change(all, true, cx, |values, _, (lo, hi)| {
                        let mut stopped = 0;
                        for (row, new) in values.iter_mut().zip(&z) {
                            for (cell, v) in row.iter_mut().zip(new) {
                                let clamped = v.clamp(lo, hi);
                                stopped += usize::from(clamped != *v);
                                *cell = clamped;
                            }
                        }
                        stopped
                    });
                    // A full reseed: meant to move everything.
                    this.warning = None;
                    this.notice = Some("Generated".into());
                    cx.notify();
                }
                Err(e) => {
                    this.problem = Some(format!("Couldn't generate the table: {e}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Set table size…: new columns and rows, for a table the INI lets
    /// resize.
    fn open_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        let Some(data) = &self.data else {
            return;
        };
        let Some(info) = data.size_info.clone().filter(|i| i.resizable) else {
            return;
        };
        let title = format!("Size of {}", data.title);
        let form = cx.new(|cx| crate::table_dialogs::SizeForm::new(&info, window, cx));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let (form, this) = (form.clone(), this.clone());
            dialog
                .w(px(480.))
                .title(title.clone())
                .child(form.clone())
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            button("size-cancel", "Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(primary_button("size-apply", "Apply").on_click(
                            move |_, window, cx| {
                                let Some((cols, rows)) = form.update(cx, |f, cx| f.checked(cx))
                                else {
                                    return;
                                };
                                let _ = this.update(cx, |this, cx| this.resize(cols, rows, cx));
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }

    /// Resize the table (and those sharing its size); undone through the
    /// tune's change history.
    fn resize(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let done = self.backend.run(move |b| async move {
            b.resize_table_size(name, cols, rows)
                .await
                .map_err(|e| e.to_string())
        });
        self.generation += 1;
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(data) => {
                        this.history = History::default();
                        this.confirmed = Some((data.z_values.clone(), this.history.clone()));
                        let (c, r) = size(&data);
                        this.selection = this.selection.clone().clamped(c, r);
                        this.data = Some(data);
                        this.generation += 1;
                        this.problem = None;
                        this.notice = Some(format!("Now {cols} × {rows}"));
                        cx.emit(TableEvent::History);
                        cx.emit(TableEvent::Written);
                    }
                    Err(e) if ecu_write::kept(&e) => {
                        this.history = History::default();
                        this.changed_here_only(e, cx);
                    }
                    Err(e) => this.problem = Some(format!("Couldn't resize the table: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Give the table new bins (and its values moved onto them, or kept);
    /// undone through the tune's change history.
    fn rebin(&mut self, rebin: crate::table_dialogs::Rebin, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let done = self.backend.run(move |b| async move {
            b.rebin_table(name, rebin.x, rebin.y, rebin.interpolate)
                .await
                .map_err(|e| e.to_string())
        });
        self.generation += 1;
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            #[cfg(debug_assertions)]
            eprintln!(
                "[rebin] {:?}",
                result
                    .as_ref()
                    .map(|d| (d.x_bins.clone(), d.z_values.first().cloned()))
            );
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(data) => {
                        this.history = History::default();
                        this.confirmed = Some((data.z_values.clone(), this.history.clone()));
                        this.data = Some(data);
                        this.generation += 1;
                        this.problem = None;
                        this.notice = Some("Re-binned".into());
                        cx.emit(TableEvent::History);
                        cx.emit(TableEvent::Written);
                    }
                    Err(e) if ecu_write::kept(&e) => {
                        this.history = History::default();
                        this.changed_here_only(e, cx);
                    }
                    Err(e) => this.problem = Some(format!("Couldn't re-bin the table: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Interpolate or smooth the selected cells.
    fn operate(&mut self, op: Operation, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected || self.data.is_none() {
            return;
        }
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        self.adjust = None;
        self.problem = None;
        window.focus(&self.focus, cx);
        self.change(
            self.selection.clone(),
            true,
            cx,
            move |values, selection, (lo, hi)| table_grid::apply(values, selection, op, lo, hi),
        );
    }

    /// Open Multiply or Add in the toolbar, its amount ready to type over;
    /// already open, switch to `kind`.
    fn open_adjust(&mut self, kind: AdjustKind, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected || self.data.is_none() {
            return;
        }
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        let amount = match kind {
            AdjustKind::Multiply => self.last_amounts.0.clone(),
            AdjustKind::Add => self.last_amounts.1.clone(),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(amount)
                .validate(|text, _| table_grid::is_entry_prefix(text))
        });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.apply_adjust(window, cx);
            }
        });
        self.problem = None;
        self.adjust = Some(Adjust {
            kind,
            input,
            _events: events,
        });
        cx.notify();
    }

    fn close_adjust(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adjust.take().is_some() {
            self.problem = None;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Multiply the selected cells by the amount typed, or add it, as the
    /// values are shown (in the preferred units), within the table's limits.
    fn apply_adjust(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(adjust), Some(data)) = (&self.adjust, &self.data) else {
            return;
        };
        if !self.selected {
            return;
        }
        let kind = adjust.kind;
        let typed = adjust.input.read(cx).value().trim().to_string();
        let amount = match table_grid::parse_entry(&typed) {
            Ok(amount) if kind == AdjustKind::Multiply && amount <= 0.0 => {
                self.problem = Some("Multiply by a number above 0".into());
                cx.notify();
                return;
            }
            Ok(amount) => amount,
            Err(_) => {
                self.problem = Some(format!("“{typed}” is not a number"));
                cx.notify();
                return;
            }
        };
        match kind {
            AdjustKind::Multiply => self.last_amounts.0 = typed,
            AdjustKind::Add => self.last_amounts.1 = typed,
        }
        let z = Shown::new(&data.z_format, &Units::get(cx));
        self.adjust = None;
        self.problem = None;
        window.focus(&self.focus, cx);
        self.change(
            self.selection.clone(),
            true,
            cx,
            move |values, selection, (lo, hi)| {
                table_grid::adjust_cells(values, selection, lo, hi, |v| match kind {
                    AdjustKind::Multiply => z.unvalue(z.value(v) * amount),
                    AdjustKind::Add => z.unvalue(z.value(v) + amount),
                })
            },
        );
    }

    /// Change the `selection`'s cells with `edit` (given the values, the
    /// selection and the table's limits; it returns how many cells stopped
    /// at a limit) and show it at once; `record` makes it a step of its own
    /// to undo. Then write the table.
    fn change(
        &mut self,
        selection: Selection,
        record: bool,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut [Vec<f64>], &Selection, (f64, f64)) -> usize,
    ) {
        let prefs = Units::get(cx);
        self.notice = None;
        let Some(data) = &mut self.data else {
            return;
        };
        let before = data.z_values.clone();
        let limits = (data.z_format.min, data.z_format.max);
        let stopped = edit(&mut data.z_values, &selection, limits);
        // Locked cells stay as they were.
        for &(col, row) in &self.locked {
            if let (Some(cell), Some(was)) = (
                data.z_values.get_mut(row).and_then(|r| r.get_mut(col)),
                before.get(row).and_then(|r| r.get(col)),
            ) {
                *cell = *was;
            }
        }
        if stopped > 0 {
            let z = Shown::new(&data.z_format, &prefs);
            self.problem = Some(format!(
                "{stopped} {} stopped at the table's limit ({} to {}{})",
                if stopped == 1 { "cell" } else { "cells" },
                table_grid::bin_label(z.value(limits.0), z.digits),
                table_grid::bin_label(z.value(limits.1), z.digits),
                if z.units.is_empty() {
                    String::new()
                } else {
                    format!(" {}", z.units)
                },
            ));
        }
        if data.z_values == before {
            cx.notify();
            return;
        }
        let prefs = crate::table_prefs::TablePrefs::get(cx);
        self.warning =
            prefs
                .alert
                .then(|| {
                    table_grid::large_change(
                        &before,
                        &data.z_values,
                        prefs.alert_abs,
                        prefs.alert_percent,
                    )
                })
                .flatten()
                .map(|l| {
                    let z = Shown::new(&data.z_format, &Units::get(cx));
                    format!(
                    "Large change in {} {}: up to {}{} ({:.0} % of the value). Undo takes it back.",
                    l.cells,
                    if l.cells == 1 { "cell" } else { "cells" },
                    table_grid::bin_label(z.value(l.max_abs) - z.value(0.0), z.digits),
                    if z.units.is_empty() { String::new() } else { format!(" {}", z.units) },
                    l.max_percent.min(9999.0),
                )
                });
        if record || !self.history.can_undo() {
            self.history.record(before);
        }
        self.last_step = None;
        self.write(cx);
    }

    /// Undo (`back`) or redo: the tune's change history does it, once the
    /// writes this table has under way are in ([`Self::settled`]).
    pub fn walk(&mut self, back: bool, cx: &mut Context<Self>) {
        cx.emit(TableEvent::Walk(back));
    }

    /// No write of this table's is under way.
    pub fn settled(&self) -> bool {
        !self.writing
    }

    /// Whether this table's own steps can undo and redo: what the title
    /// bar's buttons offer when the tune's history has nothing.
    pub fn local_steps(&self) -> (bool, bool) {
        (self.history.can_undo(), self.history.can_redo())
    }

    /// Undo or redo with this table's own steps: for a tune the change
    /// history can't see (no page images, as before it was ever read from
    /// an ECU).
    pub fn walk_local(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(data) = &mut self.data else {
            return;
        };
        let now = data.z_values.clone();
        let values = if back {
            self.history.undo(&now)
        } else {
            self.history.redo(&now)
        };
        let Some(values) = values else {
            return;
        };
        data.z_values = values;
        self.problem = None;
        self.warning = None;
        self.last_step = None;
        self.write(cx);
    }

    /// Write the values shown to the ECU, one write at a time and at most
    /// one per [`WRITE_GAP`]: changes made meanwhile go together in the
    /// next. Once all are in, the
    /// table is read back (the ECU's steps may round). If the ECU refuses,
    /// the values and the history go back to what it last took.
    fn write(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.emit(TableEvent::History);
        cx.notify();
        if self.writing {
            return;
        }
        let Some(data) = &self.data else {
            return;
        };
        let name = data.name.clone();
        let values = data.z_values.clone();
        let sent = (values.clone(), self.history.clone(), self.generation);
        self.writing = true;
        let written = self.backend.run(|b| async move {
            b.update_table_data(name, values)
                .await
                .map_err(|e| e.to_string())
        });
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            // At most one write per WRITE_GAP: a held key's changes wait
            // and go together.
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
                        cx.emit(TableEvent::Written);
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
                        cx.emit(TableEvent::Written);
                    }
                    Err(e) => {
                        if let (Some(data), Some((values, history))) =
                            (&mut this.data, this.confirmed.clone())
                        {
                            data.z_values = values;
                            this.history = history;
                        }
                        this.generation += 1;
                        this.problem = Some(format!("Couldn't change the table: {e}"));
                        cx.emit(TableEvent::History);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn drag_over(&mut self, cell: Cell, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.dragging || e.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        let selection = self.selection.clone().extend_to(cell);
        if selection != self.selection {
            self.selection = selection;
            cx.notify();
        }
    }

    /// A header picks its whole row or column; Shift adds it to what is
    /// selected.
    fn press_header(
        &mut self,
        pick: Selection,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit.is_some() {
            self.commit(false, window, cx);
        }
        window.focus(&self.focus, cx);
        self.selection = if e.modifiers.shift && self.selected {
            self.selection.clone().add_block(pick)
        } else {
            pick
        };
        self.selected = true;
        self.picked = true;
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (cols, rows) = self.cols_rows();
        if cols == 0 {
            return;
        }
        let keys = &e.keystroke;
        if self.bin_edit.is_some() {
            if keys.key == "escape" {
                cx.stop_propagation();
                self.cancel_bin_edit(window, cx);
            }
            return;
        }
        // While typing, the input has the keys; only Escape is ours.
        if self.edit.is_some() {
            if keys.key == "escape" {
                cx.stop_propagation();
                self.cancel_edit(window, cx);
            }
            return;
        }
        // Typing an amount: the input has the keys; Escape closes it.
        if let Some(adjust) = &self.adjust {
            if adjust.input.read(cx).focus_handle(cx).is_focused(window) {
                if keys.key == "escape" {
                    cx.stop_propagation();
                    self.close_adjust(window, cx);
                }
                return;
            }
            if keys.key == "escape" {
                cx.stop_propagation();
                self.close_adjust(window, cx);
                return;
            }
        }
        let custom = crate::keys::custom(cx);
        let bound = |id: &str| {
            SHORTCUTS
                .iter()
                .find(|s| s.id == id)
                .is_some_and(|s| hotkeys::keys(s, &custom).iter().any(|k| pressed(k, keys)))
        };
        if bound("table.follow") {
            cx.stop_propagation();
            self.toggle_follow(cx);
            return;
        }
        if bound("table.jump_to_live") {
            cx.stop_propagation();
            self.jump_to_live(window, cx);
            return;
        }
        if self.selected {
            if bound("table.set_equal") {
                cx.stop_propagation();
                self.set_equal(window, cx);
                return;
            }
            if bound("table.scale") {
                cx.stop_propagation();
                self.open_adjust(AdjustKind::Multiply, window, cx);
                return;
            }
            for (id, op) in OPERATIONS {
                if bound(id) {
                    cx.stop_propagation();
                    self.operate(op, window, cx);
                    return;
                }
            }
            if bound("table.copy") {
                cx.stop_propagation();
                self.copy(cx);
                return;
            }
            if bound("table.paste") {
                cx.stop_propagation();
                self.paste(window, cx);
                return;
            }
        }
        for (id, back) in [("table.undo", true), ("table.redo", false)] {
            if bound(id) {
                cx.stop_propagation();
                self.walk(back, cx);
                return;
            }
        }
        for (id, sign) in [("table.increase", 1.0), ("table.decrease", -1.0)] {
            if bound(id) && self.selected {
                cx.stop_propagation();
                self.step(sign, keys.modifiers.shift, cx);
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
        let extend = keys.modifiers.shift;
        // "Up" is towards the top of the screen, whichever way Y runs; on a
        // surface, away from the viewer.
        let first_at_bottom = match self.mode {
            Mode::Grid => self.zero_at_bottom,
            Mode::Surface => self
                .data
                .as_ref()
                .is_none_or(|data| table_surface::first_row_near(&data.y_bins)),
        };
        let up = if first_at_bottom { 1 } else { -1 };
        let arrow = matches!(keys.key.as_str(), "left" | "right" | "up" | "down");
        if keys.key == "escape" {
            // Nothing selected; the next arrow brings the selection back.
            if self.selected {
                cx.stop_propagation();
                self.selected = false;
                cx.notify();
            }
            return;
        }
        if arrow && !self.selected {
            // Back where it was, before moving on.
            cx.stop_propagation();
            self.selected = true;
            self.picked = true;
            cx.notify();
            return;
        }
        let next = match keys.key.as_str() {
            "left" => self.selection.clone().moved(-1, 0, cols, rows, extend),
            "right" => self.selection.clone().moved(1, 0, cols, rows, extend),
            "up" => self.selection.clone().moved(0, up, cols, rows, extend),
            "down" => self.selection.clone().moved(0, -up, cols, rows, extend),
            "a" if keys.modifiers.secondary(cx) => Selection::all(cols, rows),
            _ => return,
        };
        cx.stop_propagation();
        if next != self.selection || !self.selected {
            self.selection = next;
            self.selected = true;
            self.picked = true;
            cx.notify();
        }
    }

    /// The grid: the X bins on top and the Y bins on the left stay put
    /// while the values scroll under them. Cells share the width when there
    /// is room, down to [`CELL_MIN_W`]; past that the grid scrolls.
    fn grid(
        &self,
        data: &TableData,
        prefs: &UnitPrefs,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (cols, rows) = size(data);
        let x = Shown::new(&data.x_format, prefs);
        let y = Shown::new(&data.y_format, prefs);
        let z = Shown::new(&data.z_format, prefs);
        let (lo, hi) = table_grid::value_range(&data.z_values);
        let colors = lt.colors;
        // The X bins' row keeps the usual height.
        let head_h = lt.metrics.row;
        let row_h = self.row_h(rows, lt);
        let cell_w = self.cell_w(cols, prefs, lt);
        let offset = self.scroll.offset();

        // The corner has room for short names only: the whole of both
        // on hover.
        let axes = SharedString::from(format!(
            "{} across · {} down",
            axis_title(&data.x_axis_name, &x.units),
            axis_title(&data.y_axis_name, &y.units),
        ));
        let corner = grid_corner(&data.x_axis_name, &data.y_axis_name, lt)
            .id("table-axes")
            .tooltip(move |window, cx| Tooltip::new(axes.clone()).build(window, cx))
            .w(px(HEAD_W))
            .h(px(head_h))
            .flex_shrink_0();
        let bin_editor = |y: bool, index: usize| {
            self.bin_edit
                .as_ref()
                .filter(|e| e.y == y && e.index == index)
                .map(|e| grid_editor(&e.input, lt))
        };
        let x_heads = (0..cols).map(|col| {
            if let Some(editor) = bin_editor(false, col) {
                return editor
                    .id(("x-head", col))
                    .w(px(cell_w))
                    .flex_shrink_0()
                    .into_any_element();
            }
            let label = table_grid::bin_label(x.value(data.x_bins[col]), x.digits);
            grid_head(label, false, lt)
                .id(("x-head", col))
                .w(px(cell_w))
                .flex_shrink_0()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        if e.click_count == 2 {
                            this.start_bin_edit(false, col, window, cx);
                        } else {
                            this.press_header(Selection::column(col, rows), e, window, cx)
                        }
                    }),
                )
                .into_any_element()
        });
        // The X bins follow the values sideways, clipped beside the corner.
        let top = div().flex().flex_row().flex_shrink_0().child(corner).child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(head_h))
                .overflow_hidden()
                .child(grid_row(lt).relative().left(offset.x).children(x_heads)),
        );

        let shown_rows: Vec<usize> = (0..rows)
            .map(|shown| table_grid::data_row(shown, rows, self.zero_at_bottom))
            .collect();
        let y_heads = shown_rows.iter().map(|&row| {
            let label = data
                .y_bins
                .get(row)
                .map(|v| table_grid::bin_label(y.value(*v), y.digits))
                .unwrap_or_default();
            if let Some(editor) = bin_editor(true, row) {
                return editor.id(("y-head", row)).h(px(row_h)).into_any_element();
            }
            grid_head(label, false, lt)
                .id(("y-head", row))
                .h(px(row_h))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        if e.click_count == 2 {
                            this.start_bin_edit(true, row, window, cx);
                        } else {
                            this.press_header(Selection::row(row, cols), e, window, cx)
                        }
                    }),
                )
                .into_any_element()
        });
        // The Y bins follow the values up and down.
        let left = div().w(px(HEAD_W)).flex_shrink_0().overflow_hidden().child(
            div()
                .relative()
                .top(offset.y)
                .flex()
                .flex_col()
                .children(y_heads),
        );

        let live_cell = self
            .live
            .filter(|_| self.follow)
            .map(|(c, r)| (c.round() as usize, r.round() as usize));
        // Where the engine has been, in pixels over the values.
        let trail: Vec<((f32, f32), f64)> = if self.follow {
            let now = self.started.elapsed().as_secs_f64();
            let points = if self.log.is_some() {
                self.log_trail.clone()
            } else {
                self.trail.visible(now, self.trail_fade)
            };
            points
                .into_iter()
                .map(|((c, r), strength)| {
                    let shown = if self.zero_at_bottom {
                        rows as f64 - 1.0 - r
                    } else {
                        r
                    };
                    let x = (c as f32 + 0.5) * cell_w;
                    let y = (shown as f32 + 0.5) * row_h;
                    ((x, y), strength)
                })
                .collect()
        } else {
            Vec::new()
        };
        let trail_color = self.trail_color.unwrap_or(colors.trail());
        let typed: Option<SharedString> = self
            .edit
            .as_ref()
            .map(|edit| edit.input.read(cx).value().to_string().into());
        let body_rows = shown_rows.iter().map(|&row| {
            let cells = (0..cols).map(|col| {
                let value = data.z_values[row][col];
                if let Some(edit) = self
                    .edit
                    .as_ref()
                    .filter(|edit| edit.cells.focus == (col, row))
                {
                    return grid_editor(&edit.input, lt)
                        .id(("cell", row * cols + col))
                        .w(px(cell_w))
                        .h(px(row_h))
                        .flex_shrink_0()
                        .into_any_element();
                }
                let selected = self.selected && self.selection.contains((col, row));
                let pending = typed.as_ref().filter(|_| {
                    self.edit
                        .as_ref()
                        .is_some_and(|edit| edit.cells.contains((col, row)))
                });
                let proposal = self.proposed_at(col, row);
                let modified = self
                    .opened
                    .as_ref()
                    .and_then(|o| o.get(row).and_then(|r| r.get(col)))
                    .is_some_and(|&was| (was - value).abs() > f64::EPSILON * was.abs().max(1.0));
                let look = CellLook {
                    heat: Some(table_grid::heat_place(value, lo, hi) as f32),
                    live: live_cell == Some((col, row)),
                    locked: self.locked.contains(&(col, row)),
                    modified,
                    selected,
                    pending: pending.is_some(),
                    bad: value < data.z_format.min || value > data.z_format.max,
                    few: false,
                    change: None,
                    rejected: proposal == Some(Some(false)),
                    proposed: matches!(proposal, Some(None | Some(true))),
                };
                let label = match pending {
                    Some(text) => text.to_string(),
                    None => table_grid::format_value(z.value(value), z.digits),
                };
                grid_cell(label, look, lt)
                    .id(("cell", row * cols + col))
                    .w(px(cell_w))
                    .flex_shrink_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e, window, cx| {
                            this.press_cell((col, row), e, window, cx)
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |this, e, _, cx| this.drag_over((col, row), e, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            this.right_press((col, row), window, cx)
                        }),
                    )
                    .into_any_element()
            });
            grid_row(lt).h(px(row_h)).children(cells)
        });
        let menu_lt = lt.clone();
        let this = cx.entity().downgrade();
        let body = div()
            .id("table-values")
            .flex_1()
            .min_w_0()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            // The headers follow the offset: draw again as it moves.
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.scrolled_by_hand = Some(Instant::now());
                cx.notify()
            }))
            .child(
                div()
                    .w(px(cell_w * cols as f32))
                    .relative()
                    .flex()
                    .flex_col()
                    .children(body_rows)
                    .when(trail.len() > 1, |values| {
                        values.child(grid_trail(trail, trail_color))
                    }),
            )
            .context_menu(move |popup, _, cx| Self::cell_menu(&this, popup, &menu_lt, cx));

        // As big as the table, no bigger than the page: then it scrolls.
        grid_frame(lt)
            .w(px(HEAD_W + cell_w * cols as f32 + 2.))
            .max_w_full()
            .min_h_0()
            .flex_shrink(1.)
            .bg(colors.panel)
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    .child(body),
            )
    }

    /// The operations over the table: Set Equal, Multiply, Add,
    /// Interpolate (from the corners, across, down) and Smooth, each with
    /// its key in the tooltip. Multiply and Add open their amount here in
    /// place of the buttons.
    fn toolbar(
        &self,
        data: &TableData,
        prefs: &UnitPrefs,
        lt: &Lt,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if let Some(adjust) = &self.adjust {
            let this = cx.entity().downgrade();
            let kind = adjust.kind;
            let units = match kind {
                AdjustKind::Multiply => SharedString::default(),
                AdjustKind::Add => Shown::new(&data.z_format, prefs).units,
            };
            let count = self.selection.count();
            let focused = adjust.input.read(cx).focus_handle(cx).is_focused(window);
            return toolbar_row()
                .child(
                    segmented(
                        "table-adjust",
                        vec![("Multiply", AdjustKind::Multiply), ("Add", AdjustKind::Add)],
                        kind,
                        lt,
                        move |kind, cx| {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(adjust) = &mut this.adjust {
                                    adjust.kind = kind;
                                    cx.notify();
                                }
                            });
                        },
                    )
                    .icons(&[crate::assets::icon::MULTIPLY, crate::assets::icon::ADD]),
                )
                .child(number_field(&adjust.input, units, focused, lt).w(px(140.)))
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.muted)
                        .child(if count == 1 {
                            "1 cell".to_string()
                        } else {
                            format!("{count} cells")
                        }),
                )
                .child(
                    primary_button("table-adjust-apply", "Apply")
                        .disabled(!self.selected)
                        .on_click(cx.listener(|this, _, window, cx| this.apply_adjust(window, cx))),
                )
                .child(
                    button("table-adjust-cancel", "Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.close_adjust(window, cx))),
                )
                .into_any_element();
        }
        let shown = crate::keys::Shown::now(cx);
        let tip = |label: &str, id: &str| shown.tip(label, id);
        let off = !self.selected;
        let op = |id: &'static str,
                  icon: &'static str,
                  label: &'static str,
                  help: &str,
                  op: Operation| {
            tool_button(id, icon, label)
                .disabled(off)
                .tooltip(tip(
                    help,
                    OPERATIONS
                        .iter()
                        .find(|(_, o)| *o == op)
                        .map_or("", |(k, _)| k),
                ))
                .on_click(cx.listener(move |this, _, window, cx| this.operate(op, window, cx)))
        };
        toolbar_row()
            .child(
                tool_button("table-set-equal", "icons/equal.svg", "Set Equal")
                    .disabled(off)
                    .tooltip(tip(
                        "Set the selected cells to one value",
                        "table.set_equal",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.set_equal(window, cx))),
            )
            .child(
                tool_button("table-multiply", "icons/x.svg", "Multiply…")
                    .disabled(off)
                    .tooltip(tip("Multiply the selected cells", "table.scale"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_adjust(AdjustKind::Multiply, window, cx)
                    })),
            )
            .child(
                tool_button("table-add", "icons/diff.svg", "Add…")
                    .disabled(off)
                    .tooltip("Add to the selected cells (a minus subtracts)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_adjust(AdjustKind::Add, window, cx)
                    })),
            )
            .child(toolbar_divider(lt))
            .child(op(
                "table-interpolate",
                "icons/scan.svg",
                "Interpolate",
                "Interpolate between the corners",
                Operation::Interpolate,
            ))
            .child(op(
                "table-across",
                "icons/move-horizontal.svg",
                "Across",
                "Interpolate across each row",
                Operation::InterpolateAcross,
            ))
            .child(op(
                "table-down",
                "icons/move-vertical.svg",
                "Down",
                "Interpolate down each column",
                Operation::InterpolateDown,
            ))
            .child(op(
                "table-smooth",
                "icons/waves.svg",
                "Smooth",
                "Smooth towards the neighbours",
                Operation::Smooth,
            ))
            .child(div().flex_1())
            .child({
                let this = cx.entity().downgrade();
                let lt = lt.clone();
                let can_generate = self.generator.is_some();
                let can_resize = data.size_info.as_ref().is_some_and(|i| i.resizable);
                // The surface is seen from the low end either way.
                let grid = self.mode == Mode::Grid;
                let flip = if self.zero_at_bottom {
                    "Put the First Bin at the Top"
                } else {
                    "Put the First Bin at the Bottom"
                };
                crate::ui::icon_button(
                    "table-more",
                    gpui_kit::component::IconName::Ellipsis,
                    "More",
                )
                .dropdown_menu(move |popup, _, _| {
                    let item =
                        |label: &'static str, run: fn(&mut TableView, &mut Context<TableView>)| {
                            let this = this.clone();
                            menu_row_keyed(label, None, &lt).on_click(move |_, _, cx| {
                                let _ = this.update(cx, run);
                            })
                        };
                    popup
                        .min_w(px(220.))
                        .item(item("Load Table from File…", |v, cx| {
                            v.load_from_file(cx)
                        }))
                        .item(item("Save Table to File…", |v, cx| v.save_to_file(cx)))
                        .separator()
                        .when(grid, |popup| popup.item(item(flip, |v, cx| v.flip_y(cx))))
                        .item({
                            let this = this.clone();
                            menu_row_keyed("Re-bin…", None, &lt).on_click(move |_, window, cx| {
                                let _ = this.update(cx, |view, cx| view.open_rebin(window, cx));
                            })
                        })
                        .when(can_resize, |popup| {
                            let this = this.clone();
                            popup.item(menu_row_keyed("Set Table Size…", None, &lt).on_click(
                                move |_, window, cx| {
                                    let _ = this.update(cx, |view, cx| view.open_size(window, cx));
                                },
                            ))
                        })
                        .when(can_generate, |popup| {
                            let this = this.clone();
                            popup.item(menu_row_keyed("Generate…", None, &lt).on_click(
                                move |_, window, cx| {
                                    let _ =
                                        this.update(cx, |view, cx| view.open_generate(window, cx));
                                },
                            ))
                        })
                })
            })
            .child(
                held_button(
                    tool_button("table-follow", "icons/crosshair.svg", "Follow"),
                    self.follow,
                    lt,
                )
                .tooltip(tip(
                    if self.follow {
                        "Following the live position: click to stop"
                    } else {
                        "Show the live position and its trail"
                    },
                    "table.follow",
                ))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_follow(cx))),
            )
            .into_any_element()
    }

    /// Under the grid: the selection and the values' units and range.
    fn status(&self, data: &TableData, prefs: &UnitPrefs, lt: &Lt) -> impl IntoElement {
        let (cols, rows) = size(data);
        let z = Shown::new(&data.z_format, prefs);
        let count = self.selection.count();
        let ((x0, y0), _) = self.selection.bounds();
        let selected = if !self.selected {
            "Nothing selected".to_string()
        } else if count == 1 {
            let value = data.z_values[y0][x0];
            format!(
                "[{x0}, {y0}] {}",
                table_grid::format_value(z.value(value), z.digits)
            )
        } else {
            format!("Selected: {count} cells")
        };
        let mut parts = vec![format!("{cols} × {rows}"), selected];
        if !z.units.is_empty() {
            parts.push(z.units.to_string());
        }
        parts.push(format!(
            "range {} – {}",
            table_grid::bin_label(z.value(data.z_format.min), z.digits),
            table_grid::bin_label(z.value(data.z_format.max), z.digits)
        ));
        let line = div()
            .font_family(text::NUM_FONT)
            .text_size(lt.text(text::SMALL))
            .text_color(lt.colors.muted)
            .child(parts.join("  ·  "));
        let (message, color) = match (&self.problem, &self.warning, &self.notice) {
            (Some(problem), _, _) => (Some(problem.clone()), lt.colors.danger),
            (None, Some(warning), _) => (Some(warning.clone()), lt.colors.warn),
            (None, None, Some(notice)) => (Some(notice.clone()), lt.colors.muted),
            (None, None, None) => (None, lt.colors.muted),
        };
        match message {
            Some(message) => div().flex().flex_col().gap(px(4.)).child(line).child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(color)
                    .child(message),
            ),
            None => div().child(line),
        }
    }
}

impl Focusable for TableView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.data.is_some() {
            self.kept_scroll.apply(window);
        }
        // Clicking elsewhere (the focus leaving the table and its editor)
        // leaves nothing selected; typing commits on its own blur.
        if self._focus_out.is_none() {
            self._focus_out = Some(cx.on_focus_out(&self.focus, window, |this, _, _, cx| {
                if this.edit.is_none()
                    && this.bin_edit.is_none()
                    && (this.selected || this.adjust.is_some())
                {
                    this.selected = false;
                    this.adjust = None;
                    cx.notify();
                }
            }));
        }
        #[cfg(debug_assertions)]
        if self.data.is_some() {
            if let Some(text) = self.debug_edit.take() {
                cx.defer_in(window, move |this, window, cx| {
                    // LIBRETUNE_DEBUG_TABLE_SELECT=c0,r0,c1,r1[,…] selects
                    // a block first, each further four adding one.
                    let corners: Vec<usize> = std::env::var("LIBRETUNE_DEBUG_TABLE_SELECT")
                        .unwrap_or_default()
                        .split(',')
                        .filter_map(|n| n.trim().parse().ok())
                        .collect();
                    for (i, [c0, r0, c1, r1]) in corners.as_chunks::<4>().0.iter().enumerate() {
                        let pick = Selection::cell((*c0, *r0)).extend_to((*c1, *r1));
                        this.selection = if i == 0 {
                            pick
                        } else {
                            this.selection.clone().add_block(pick)
                        };
                    }
                    // LIBRETUNE_DEBUG_TABLE_OP=interpolate|across|down|smooth|
                    // equal|multiply[:n]|add[:n]|copy|paste|lock|select:c0,r0,c1,r1
                    // runs operations in turn, `+` between them; an amount
                    // applies Multiply / Add, without one its bar stays open.
                    for op in std::env::var("LIBRETUNE_DEBUG_TABLE_OP")
                        .unwrap_or_default()
                        .split('+')
                        .filter(|op| !op.is_empty())
                    {
                        let (name, amount) = match op.split_once(':') {
                            Some((name, amount)) => (name, Some(amount.to_string())),
                            None => (op, None),
                        };
                        match name {
                            "interpolate" => this.operate(Operation::Interpolate, window, cx),
                            "across" => this.operate(Operation::InterpolateAcross, window, cx),
                            "down" => this.operate(Operation::InterpolateDown, window, cx),
                            "smooth" => this.operate(Operation::Smooth, window, cx),
                            "equal" => this.set_equal(window, cx),
                            "copy" => this.copy(cx),
                            "paste" => this.paste(window, cx),
                            "lock" => this.toggle_lock(cx),
                            "reset" => this.reset_to_opened(cx),
                            "flip" => this.flip_y(cx),
                            "fillright" => this.fill(false, cx),
                            "filldown" => this.fill(true, cx),
                            "rebin" => this.open_rebin(window, cx),
                            "generate" => this.open_generate(window, cx),
                            "generated" => this.generate(
                                crate::table_dialogs::Generate {
                                    fuel: "Gasoline",
                                    aspiration: "NA",
                                    stroke: "four_stroke",
                                    idle_rpm: 800,
                                    redline_rpm: 6500,
                                    boost_kpa: None,
                                    wot_afr: None,
                                    octane: None,
                                    compression: None,
                                    chamber: None,
                                    rebuild_axes: amount.as_deref() == Some("rebuild"),
                                },
                                cx,
                            ),
                            "rebinx" => {
                                // rebinx:<first>,<last>: X bins evenly
                                // between them, values moved.
                                let n: Vec<f64> = amount
                                    .clone()
                                    .unwrap_or_default()
                                    .split(',')
                                    .filter_map(|n| n.trim().parse().ok())
                                    .collect();
                                if let (Some(data), [a, b]) = (&this.data, &n[..]) {
                                    let x = table_grid::even_bins(*a, *b, data.x_bins.len(), 0);
                                    let y = data.y_bins.clone();
                                    this.rebin(
                                        crate::table_dialogs::Rebin {
                                            x,
                                            y,
                                            interpolate: true,
                                        },
                                        cx,
                                    );
                                }
                            }
                            "save" => this.save_to(amount.unwrap_or_default().into(), cx),
                            "load" => this.load_from(amount.unwrap_or_default().into(), cx),
                            "select" => {
                                let n: Vec<usize> = amount
                                    .unwrap_or_default()
                                    .split(',')
                                    .filter_map(|n| n.trim().parse().ok())
                                    .collect();
                                if let [c0, r0, c1, r1] = n[..] {
                                    this.selection = Selection::cell((c0, r0)).extend_to((c1, r1));
                                }
                            }
                            "multiply" | "add" => {
                                let kind = if name == "add" {
                                    AdjustKind::Add
                                } else {
                                    AdjustKind::Multiply
                                };
                                this.open_adjust(kind, window, cx);
                                if let (Some(amount), Some(adjust)) = (amount, &this.adjust) {
                                    adjust.input.update(cx, |input, cx| {
                                        input.set_value(amount, window, cx)
                                    });
                                    this.apply_adjust(window, cx);
                                }
                            }
                            _ => {}
                        }
                    }
                    let enter = text.ends_with('!');
                    let typed = text.trim_end_matches('!');
                    // One key at a time, as typing would.
                    if !typed.is_empty() {
                        let mut chars = typed.chars().map(String::from);
                        this.start_edit(Some(chars.next().unwrap_or_default()), window, cx);
                        if let Some(edit) = &this.edit {
                            for c in chars {
                                edit.input
                                    .update(cx, |input, cx| input.insert(c, window, cx));
                            }
                        }
                        if enter {
                            this.commit(true, window, cx);
                        }
                    }
                    // LIBRETUNE_DEBUG_TABLE_STEPS=n then presses Increase n
                    // times at once, as a held key would.
                    let steps: usize = std::env::var("LIBRETUNE_DEBUG_TABLE_STEPS")
                        .ok()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0);
                    for _ in 0..steps {
                        this.step(1.0, false, cx);
                    }
                    // LIBRETUNE_DEBUG_TABLE_CLICK=c,r then clicks a cell,
                    // as a click away from the editor would.
                    if let Some((c, r)) = std::env::var("LIBRETUNE_DEBUG_TABLE_CLICK")
                        .ok()
                        .and_then(|v| {
                            let (c, r) = v.split_once(',')?;
                            Some((c.trim().parse().ok()?, r.trim().parse().ok()?))
                        })
                    {
                        this.click_cell((c, r), false, 1, window, cx);
                    }
                    // LIBRETUNE_DEBUG_TABLE_UNDO=n then undoes n changes.
                    let undo: usize = std::env::var("LIBRETUNE_DEBUG_TABLE_UNDO")
                        .ok()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0);
                    for _ in 0..undo {
                        this.walk(true, cx);
                    }
                });
            }
        }
        let mut lt = Lt::get(cx).clone();
        // Settings: the live cell's own colour.
        if let Some(color) = self.cursor_color {
            lt.colors.live_ring = color;
        }
        let prefs = Units::get(cx);
        let page = div()
            .key_context("TableEditor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            // Edit › Undo / Redo in the menu bar.
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.walk(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.walk(false, cx)))
            // Edit › Copy / Paste.
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            // The page's width (its heading spans it), for the cell widths.
            .on_children_prepainted({
                let this = cx.entity().downgrade();
                let sliced = self.slice && self.mode == Mode::Grid && !self.in_dialog;
                let grid_at = if sliced { 2 } else { 1 };
                move |bounds, _, cx| {
                    let Some(heading) = bounds.first() else {
                        return;
                    };
                    let w = f32::from(heading.size.width);
                    // The status line is last, the slice before it when
                    // open, then the grid: what the others leave of the
                    // page is its.
                    let others: f32 = bounds
                        .iter()
                        .rev()
                        .enumerate()
                        .filter(|(i, _)| *i != grid_at)
                        .map(|(_, b)| f32::from(b.size.height) + 12.)
                        .sum();
                    let _ = this.update(cx, |this, cx| {
                        let h = this.page_h - others;
                        if (this.page_w - w).abs() > 0.5 || (this.grid_h - h).abs() > 0.5 {
                            this.page_w = w;
                            this.grid_h = h;
                            cx.notify();
                        }
                    });
                }
            });
        if let Some(error) = self.error.clone() {
            return page
                .child(page_heading(self.target.clone(), "Table", &lt))
                .child(note(format!("Couldn't read this table: {error}"), &lt))
                .child(
                    div().child(button("table-retry", "Try again").on_click(cx.listener(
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
                .child(page_heading(self.target.clone(), "Table", &lt))
                .into_any_element();
        };
        let switch = mode_buttons(&cx.entity(), self.mode, &lt);
        let body = match self.mode {
            Mode::Grid => self.grid(&data, &prefs, &lt, cx).into_any_element(),
            Mode::Surface => self.surface_view(&data, &prefs, &lt, cx).into_any_element(),
        };
        // The slice: through the selected cell, else where the engine is.
        let slice = (self.slice && self.mode == Mode::Grid && !self.in_dialog).then(|| {
            let cell = if self.selected && self.picked {
                Some(self.selection.focus)
            } else {
                self.live
                    .filter(|_| self.follow)
                    .map(|(c, r)| (c.round() as usize, r.round() as usize))
            };
            // What it was when the table opened, dashed, so edits show.
            let opened = self.opened.as_deref().map(|o| {
                (
                    o,
                    libretune_core::table_slice::Second::Before,
                    "When opened",
                )
            });
            crate::table_slice_view::slice_section(&data, opened, cell, &prefs, &lt)
        });
        let slice_toggle = (self.mode == Mode::Grid).then(|| {
            crate::ui::slice_toggle("table-slice-toggle", self.slice).on_click(cx.listener(
                |this, _, _, cx| {
                    this.slice = !this.slice;
                    cx.notify();
                },
            ))
        });
        let page = page
            .when(!self.in_dialog, |page| {
                page.child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(px(16.))
                        .child(page_heading(
                            data.title.clone(),
                            format!("Table · {}", data.name),
                            &lt,
                        ))
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child({
                                    let title = data.title.clone();
                                    crate::ui::tool_button(
                                        "table-ask",
                                        crate::assets::icon::SPARKLES,
                                        "Ask",
                                    )
                                    .tooltip("Ask the AI assistant about this table")
                                    .on_click(cx.listener(
                                        move |_, _, _, cx| cx.emit(TableEvent::Ask(title.clone())),
                                    ))
                                })
                                .children(slice_toggle)
                                .child(switch),
                        ),
                )
            })
            .children(self.log_strip(&lt, cx))
            .children(self.log_note.clone().map(|n| note(n, &lt)))
            .child(self.toolbar(&data, &prefs, &lt, window, cx))
            .child(body)
            .children(slice)
            .child(self.status(&data, &prefs, &lt));
        if self.in_dialog {
            // The dialog says how tall it is.
            return page.into_any_element();
        }
        let this = cx.entity().downgrade();
        div()
            .size_full()
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(b) = bounds.first() {
                    let h = f32::from(b.size.height);
                    let _ = this.update(cx, |this, cx| this.set_height(h, cx));
                }
            })
            .child(page)
            .into_any_element()
    }
}

/// The Grid / 3D switch of a table drawn in a dialog, whose heading is the
/// dialog's.
pub fn mode_switch(view: &Entity<TableView>, lt: &Lt, cx: &App) -> impl IntoElement {
    mode_buttons(view, view.read(cx).mode, lt)
}

fn mode_buttons(view: &Entity<TableView>, mode: Mode, lt: &Lt) -> impl IntoElement {
    let view = view.downgrade();
    div().id(("table-mode-of", view.entity_id())).child(
        segmented(
            "table-mode",
            vec![("Grid", Mode::Grid), ("3D", Mode::Surface)],
            mode,
            lt,
            move |mode, cx| {
                let _ = view.update(cx, |this, cx| this.set_mode(mode, cx));
            },
        )
        .icons(&[crate::assets::icon::GRID, crate::assets::icon::SURFACE]),
    )
}

/// A table's columns and rows.
fn size(data: &TableData) -> (usize, usize) {
    let rows = data.z_values.len();
    let cols = data
        .z_values
        .first()
        .map_or(0, Vec::len)
        .min(data.x_bins.len());
    (cols, rows)
}

/// Numbers of one kind (X bins, Y bins or values) as the user wants them:
/// converted to their units, with the decimals that keep the precision.
#[derive(Clone)]
pub(crate) struct Shown {
    conversion: Option<Conversion>,
    pub(crate) digits: u8,
    pub(crate) units: SharedString,
}

/// The most characters a value or an X bin takes. The digits after the
/// point are fixed, so the ends of the range are the longest.
fn longest_label(data: &TableData, prefs: &UnitPrefs) -> usize {
    let z = Shown::new(&data.z_format, prefs);
    let x = Shown::new(&data.x_format, prefs);
    let (lo, hi) = table_grid::value_range(&data.z_values);
    let values = [lo, hi].map(|v| table_grid::format_value(z.value(v), z.digits));
    let bins = data
        .x_bins
        .iter()
        .map(|b| table_grid::bin_label(x.value(*b), x.digits));
    values
        .into_iter()
        .chain(bins)
        .map(|s| s.chars().count())
        .max()
        .unwrap_or(0)
}

impl Shown {
    pub(crate) fn new(format: &ValueFormat, prefs: &UnitPrefs) -> Self {
        let conversion = prefs.conversion(&format.units);
        match conversion {
            Some(c) => Self {
                digits: c.digits(format.digits),
                units: c.units.into(),
                conversion,
            },
            None => Self {
                conversion: None,
                digits: format.digits,
                units: format.units.clone().into(),
            },
        }
    }

    pub(crate) fn value(&self, value: f64) -> f64 {
        self.conversion.map_or(value, |c| c.apply(value))
    }

    /// A value typed as shown, back in the INI's units.
    pub(crate) fn unvalue(&self, shown: f64) -> f64 {
        self.conversion.map_or(shown, |c| c.unapply(shown))
    }
}

/// An axis' name with its units, unless the name already says them:
/// "Fueling Load (kPa)", but just "RPM".
pub(crate) fn axis_title(name: &str, units: &str) -> String {
    if units.is_empty() || name.to_lowercase().contains(&units.to_lowercase()) {
        name.to_string()
    } else {
        format!("{name} ({units})")
    }
}

/// Whether `spec`, a shortcut's key as the catalogue writes it (">",
/// "shift-.", "secondary-z"), is the key just pressed. A plain symbol
/// matches the character typed, whichever keys make it.
pub(crate) fn pressed(spec: &str, keys: &Keystroke) -> bool {
    // The key is the last part; "-" itself may be the key ("shift--").
    let (mods, key) = match spec.strip_suffix("--") {
        Some(rest) => (rest, "-"),
        None => match spec.rsplit_once('-') {
            Some((mods, key)) if !key.is_empty() => (mods, key),
            _ => ("", spec),
        },
    };
    let m = &keys.modifiers;
    if mods.is_empty() && key.chars().count() == 1 {
        let bare = !m.control && !m.alt && !m.platform;
        return bare && keys.key_char.as_deref() == Some(key);
    }
    let secondary = cfg!(target_os = "macos");
    let (mut shift, mut alt, mut control, mut platform) = (false, false, false, false);
    for part in mods.split('-').filter(|p| !p.is_empty()) {
        match part {
            "shift" => shift = true,
            "alt" => alt = true,
            "ctrl" | "control" => control = true,
            "cmd" | "platform" | "super" | "win" => platform = true,
            "secondary" if secondary => platform = true,
            "secondary" => control = true,
            _ => return false,
        }
    }
    keys.key == key
        && m.shift == shift
        && m.alt == alt
        && m.control == control
        && m.platform == platform
}

impl TableView {
    /// How it is now, to save: grid or surface, the surface's angle, the
    /// selection and the scroll (PLAN "The app reopens as it was left").
    pub fn view_state(&self) -> crate::view_state::ViewState {
        let Camera { yaw, pitch, zoom } = self.camera;
        crate::view_state::ViewState {
            scroll: self.kept_scroll.saved(),
            surface: Some(self.mode == Mode::Surface),
            slice: Some(self.slice),
            camera: Some((yaw, pitch, zoom)),
            selection: self.selected.then(|| crate::view_state::SavedSelection {
                anchor: self.selection.anchor,
                focus: self.selection.focus,
                kept: self.selection.kept.clone(),
            }),
            ..Default::default()
        }
    }

    /// Back to how it was left; the selection is fitted to the table once
    /// it is read.
    pub fn restore_view(&mut self, state: crate::view_state::ViewState) {
        if let Some(surface) = state.surface {
            self.mode = if surface { Mode::Surface } else { Mode::Grid };
        }
        if let Some(slice) = state.slice {
            self.slice = slice;
        }
        if let Some((yaw, pitch, zoom)) = state.camera {
            if yaw.is_finite() && pitch.is_finite() && zoom.is_finite() && zoom > 0.0 {
                self.camera = Camera { yaw, pitch, zoom };
            }
        }
        match state.selection {
            Some(s) => {
                self.selection = Selection {
                    anchor: s.anchor,
                    focus: s.focus,
                    kept: s.kept,
                };
                self.selected = true;
                self.picked = true;
            }
            None => self.selected = false,
        }
        self.kept_scroll.restore(state.scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Modifiers;

    fn key(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.into(),
            key_char: key_char.map(Into::into),
        }
    }

    #[test]
    fn a_plain_symbol_matches_the_character_typed() {
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert!(pressed(">", &key(".", Some(">"), shift)));
        assert!(pressed(".", &key(".", Some("."), Modifiers::default())));
        assert!(pressed(",", &key(",", Some(","), Modifiers::default())));
        assert!(!pressed(">", &key(".", Some("."), Modifiers::default())));
        let cmd = Modifiers {
            platform: true,
            ..Default::default()
        };
        assert!(!pressed(".", &key(".", Some("."), cmd)), "⌘. is not .");
    }

    #[test]
    fn modified_keys_match_exactly() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert!(pressed("ctrl-z", &key("z", None, ctrl)));
        assert!(!pressed("ctrl-shift-z", &key("z", None, ctrl)));
        assert!(pressed("ctrl--", &key("-", None, ctrl)));
    }
}
