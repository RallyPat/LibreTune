//! The AutoTune tab (M7, step 1: watching). AutoTune runs in the backend,
//! so the session outlives this tab: closed and opened again, it finds the
//! session still running. The grid shows each cell's proposed value,
//! coloured by how far AutoTune would move it (blue richer, orange
//! leaner), with cells that have too few samples hatched; beside it the
//! picked cell, why samples were left out, and the engine now.
//!
//! Saved (`SavedAutoTune`): the table picked, the second table and which
//! of the two shows, and the picked cell. The session itself is the
//! backend's.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::autotune_misc::{AutoTuneHeatEntry, AutotuneStatus};
use libretune_backend::table_internals::TableData;
use libretune_core::autotune::AutoTuneState;
use libretune_core::table_grid;
use libretune_core::table_surface::bin_position;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::autotune_setup::{Row as SetupRow, SetupEvent, SetupPage};
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::table_prefs::TablePrefs;
use crate::table_view::{axis_title, Shown};
use crate::theme::text;
use crate::ui::{
    button, fold_side, grid_cell, grid_corner, grid_frame, grid_head, grid_row, keep_cell_in_view,
    menu_row, note, page_heading, primary_button, section_box, section_header, segmented,
    select_button, side_edge, side_toggle, steps, warn_note, CellLook, SideColumn, SideDrag,
    SideFold, CELL_MAX_W, CELL_MIN_W, HAND_SCROLL_HOLD, HEAD_W,
};
use crate::units::Units;
use crate::workspace::Workspace;

mod reviewing;

/// A cell with fewer samples than this is hatched: too few to go by.
pub use libretune_core::autotune::review::FEW;
pub use reviewing::Lens;
use reviewing::{coverage_step, Choice, Review};
/// The change, in %, at either end of the colour scale.
const SCALE_PCT: f64 = 6.0;
/// Changes smaller than this, in %, are left uncoloured.
const QUIET_PCT: f64 = 0.5;
/// How often the session is asked how it's doing.
const POLL: Duration = Duration::from_millis(500);
/// The room between the main column and the cards.
const GAP: f32 = 24.0;

/// How the tab was left.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedAutoTune {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub showing_second: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<(usize, usize)>,
    /// "How AutoTune works" folded to its heading.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guide_folded: bool,
    /// The cards' column.
    #[serde(default, skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
    /// "Before starting" was open, and which of its rows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setting_up: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_row: Option<SetupRow>,
    /// The review: what the grid shows, the changes smoothed, the ones
    /// turned down (by table), and how long the drive was.
    #[serde(default, skip_serializing_if = "Lens::is_changes")]
    pub lens: Lens,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub smoothed: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub rejected: HashMap<String, Vec<(usize, usize)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drove_secs: Option<u64>,
}

pub struct AutoTuneView {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    /// The fuel tables AutoTune can tune, the definition's own first.
    tables: Vec<String>,
    table: Option<String>,
    /// A second fuel table tuned in the same drive.
    second: Option<String>,
    showing_second: bool,
    /// Each table's layout and values, by name.
    data: HashMap<String, TableData>,
    status: Option<AutotuneStatus>,
    /// Each table's proposals, by (column, row).
    heat: HashMap<String, HashMap<(usize, usize), AutoTuneHeatEntry>>,
    picked: Option<(usize, usize)>,
    /// The latest live values.
    values: HashMap<String, f64>,
    /// When the session this tab started began; `None` for one found
    /// running.
    started: Option<Instant>,
    starting: bool,
    /// Start as soon as the tables are known (a debug hook).
    start_soon: bool,
    problem: Option<String>,
    /// The main column's width, for the cell widths.
    main_w: f32,
    scroll: ScrollHandle,
    /// When the user last scrolled the grid: it stops following the
    /// engine for a while.
    scrolled_by_hand: Option<Instant>,
    /// A session just stopped: its review opens on the largest change.
    pick_first: bool,
    /// "How AutoTune works" folded to its heading (saved).
    guide_folded: bool,
    /// The cards' column: shown or hidden, its width (saved).
    side: SideColumn,
    /// Its edge being dragged.
    side_drag: Option<SideDrag>,
    /// It sliding in or out.
    side_fold: SideFold,
    /// For its Burn: connected, changes not burned yet, a burn running.
    /// Asked with each status, as the workspace says.
    burn: (bool, bool, bool),
    /// "Before starting", shown in place of the grid.
    setup_page: Option<Entity<SetupPage>>,
    /// Its row open (saved).
    setup_row: Option<SetupRow>,
    /// Open it once the tables are known (it was open when left).
    setup_soon: bool,
    _setup_sub: Option<Subscription>,
    /// The review (saved): what the grid shows, the changes smoothed, the
    /// ones turned down by table, how long the drive was.
    lens: Lens,
    smoothed: bool,
    rejected: HashMap<String, HashSet<(usize, usize)>>,
    drove: Option<Duration>,
    /// Each table's locked cells, kept with its set-up.
    locked: HashMap<String, HashSet<(usize, usize)>>,
    /// Changes being written.
    accepting: bool,
    /// The review's list of changes.
    list_scroll: ScrollHandle,
    _poll: Task<()>,
}

impl AutoTuneView {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        saved: Option<SavedAutoTune>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = saved.unwrap_or_default();
        let poll = {
            let backend = backend.clone();
            cx.spawn(async move |this, cx| loop {
                let asked = backend
                    .run(|b| async move { b.get_autotune_status().await })
                    .await;
                let Ok(Ok(status)) = asked else {
                    cx.background_executor().timer(POLL).await;
                    continue;
                };
                // Proposals change only while it runs, or when it stops.
                let tables = this
                    .update(cx, |this, cx| this.take_status(status, cx))
                    .ok();
                let Some(tables) = tables else { return };
                for table in tables {
                    let name = table.clone();
                    let heat = backend
                        .run(move |b| async move { b.get_autotune_heatmap(Some(name)).await })
                        .await;
                    if let Ok(Ok(heat)) = heat {
                        let alive = this
                            .update(cx, |this, cx| this.take_heat(table, heat, cx))
                            .is_ok();
                        if !alive {
                            return;
                        }
                    }
                }
                cx.background_executor().timer(POLL).await;
            })
        };
        let me = Self {
            backend,
            workspace,
            tables: Vec::new(),
            table: saved.table,
            second: saved.second,
            showing_second: saved.showing_second,
            data: HashMap::new(),
            status: None,
            heat: HashMap::new(),
            picked: saved.picked,
            values: HashMap::new(),
            started: None,
            starting: false,
            start_soon: false,
            problem: None,
            main_w: 0.0,
            scroll: ScrollHandle::new(),
            scrolled_by_hand: None,
            pick_first: false,
            guide_folded: saved.guide_folded,
            side: saved.side.restored(),
            side_drag: None,
            side_fold: SideFold::default(),
            burn: (false, false, false),
            setup_page: None,
            setup_row: saved.setup_row,
            setup_soon: saved.setting_up,
            _setup_sub: None,
            lens: saved.lens,
            smoothed: saved.smoothed,
            rejected: saved
                .rejected
                .into_iter()
                .map(|(t, cells)| (t, cells.into_iter().collect()))
                .collect(),
            drove: saved.drove_secs.map(Duration::from_secs),
            locked: HashMap::new(),
            accepting: false,
            list_scroll: ScrollHandle::new(),
            _poll: poll,
        };
        me.read_tables(cx);
        me
    }

    /// Its Burn's state: connected, changes not burned yet, a burn running.
    pub fn set_burn(&mut self, burn: (bool, bool, bool), cx: &mut Context<Self>) {
        if burn != self.burn {
            self.burn = burn;
            cx.notify();
        }
    }

    pub fn saved_state(&self) -> SavedAutoTune {
        SavedAutoTune {
            table: self.table.clone(),
            second: self.second.clone(),
            showing_second: self.showing_second,
            picked: self.picked,
            guide_folded: self.guide_folded,
            side: self.side,
            setting_up: self.setup_page.is_some(),
            setup_row: self.setup_row,
            lens: self.lens,
            smoothed: self.smoothed,
            rejected: self
                .rejected
                .iter()
                .filter(|(_, cells)| !cells.is_empty())
                .map(|(t, cells)| {
                    let mut cells: Vec<_> = cells.iter().copied().collect();
                    cells.sort_unstable();
                    (t.clone(), cells)
                })
                .collect(),
            drove_secs: self.drove.map(|d| d.as_secs()),
        }
    }

    /// New live values: the engine's cell on the grid and the "Now"
    /// numbers, which change on every update.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let before = self.live_cell();
        self.values = values.clone();
        if self.running() && self.live_cell() != before {
            self.keep_live_in_view(cx);
        }
        cx.notify();
    }

    /// While a session runs, the engine's cell is kept in view (a table may
    /// not fit), unless the user scrolled the grid in the last few seconds.
    fn keep_live_in_view(&self, cx: &App) {
        let by_hand = self
            .scrolled_by_hand
            .is_some_and(|t| t.elapsed() < HAND_SCROLL_HOLD);
        let (Some((c, r)), Some(data)) = (
            self.live_cell(),
            self.shown_table().and_then(|t| self.data.get(t)),
        ) else {
            return;
        };
        let rows = data.z_values.len().min(data.y_bins.len());
        let cols = data
            .z_values
            .first()
            .map_or(0, Vec::len)
            .min(data.x_bins.len());
        if by_hand || cols == 0 || rows == 0 {
            return;
        }
        let (c, r) = (c.min(cols - 1), r.min(rows - 1));
        let shown = if TablePrefs::get(cx).zero_at_bottom {
            rows - 1 - r
        } else {
            r
        };
        keep_cell_in_view(
            &self.scroll,
            (c, shown),
            (cols, rows),
            self.cell_w(cols),
            Lt::get(cx).metrics.row,
        );
    }

    /// The tunable tables, and each one's layout.
    fn read_tables(&self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let names = b.list_tunable_tables().await.unwrap_or_default();
            let mut data = Vec::new();
            let mut locked = HashMap::new();
            for name in &names {
                if let Ok(d) = b.get_table_data(name.clone()).await {
                    data.push((name.clone(), d));
                }
                if let Ok(setup) = b.autotune_setup(name.clone()).await {
                    locked.insert(name.clone(), setup.locked.into_iter().collect());
                }
            }
            (names, data, locked)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((names, data, locked)) = read.await {
                let _ =
                    this.update(cx, |this, cx| {
                        this.data = data.into_iter().collect();
                        this.locked = locked;
                        this.tables = names;
                        if !this.table.as_ref().is_some_and(|t| this.tables.contains(t)) {
                            this.table = this.tables.first().cloned();
                        }
                        if this.second.as_ref().is_some_and(|s| {
                            !this.tables.contains(s) || Some(s) == this.table.as_ref()
                        }) {
                            this.second = None;
                            this.showing_second = false;
                        }
                        if std::mem::take(&mut this.start_soon) {
                            this.start(cx);
                        } else if std::mem::take(&mut this.setup_soon) && !this.running() {
                            this.open_setup(cx);
                        }
                        cx.notify();
                    });
            }
        })
        .detach();
    }

    /// The tune changed under the tab (a review's changes taken, undone):
    /// the tables' values again.
    pub fn tune_changed(&mut self, cx: &mut Context<Self>) {
        self.read_tables(cx);
    }

    /// The session's state; returns the tables whose proposals to read.
    fn take_status(&mut self, status: AutotuneStatus, cx: &mut Context<Self>) -> Vec<String> {
        let was_running = self.status.as_ref().is_some_and(|s| s.running);
        if status.running && self.setup_page.take().is_some() {
            // Started elsewhere (a debug hook): nothing left to set up.
            self._setup_sub = None;
        }
        if status.running {
            // A session found running decides what shows.
            if status.table_name.is_some() && status.table_name != self.table {
                self.table = status.table_name.clone();
                self.picked = None;
            }
            if status.secondary_table_name != self.second {
                self.second = status.secondary_table_name.clone();
                self.showing_second &= self.second.is_some();
            }
        } else if was_running {
            // How long the drive was, for the review.
            self.drove = self.started.take().map(|t| t.elapsed());
            self.pick_first = true;
            // The tables may have been sent to: read them again.
            self.read_tables(cx);
        }
        let burn = self.workspace.upgrade().map_or((false, false, false), |w| {
            let w = w.read(cx);
            let (unburned, burning) = w.burn_state();
            (w.connected(), unburned, burning)
        });
        self.set_burn(burn, cx);
        let read_heat = status.running || was_running || self.heat.is_empty();
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status);
            cx.notify();
        }
        if !read_heat {
            return Vec::new();
        }
        self.table
            .iter()
            .chain(self.second.iter())
            .cloned()
            .collect()
    }

    fn take_heat(&mut self, table: String, heat: Vec<AutoTuneHeatEntry>, cx: &mut Context<Self>) {
        let cells: HashMap<(usize, usize), AutoTuneHeatEntry> = heat
            .into_iter()
            .map(|e| ((e.cell_x, e.cell_y), e))
            .collect();
        if self.heat.get(&table) != Some(&cells) {
            self.heat.insert(table, cells);
            cx.notify();
        }
    }

    /// Whether a session is watching the engine (the tab's busy badge).
    pub fn running(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.running)
    }

    fn connected(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).connected())
    }

    /// The table on show: the second when that is picked.
    fn shown_table(&self) -> Option<&String> {
        if self.showing_second {
            self.second.as_ref().or(self.table.as_ref())
        } else {
            self.table.as_ref()
        }
    }

    fn title_of<'a>(&'a self, name: &'a str) -> &'a str {
        self.data
            .get(name)
            .map(|d| d.title.as_str())
            .filter(|t| !t.is_empty())
            .unwrap_or(name)
    }

    fn pick_table(&mut self, name: String, cx: &mut Context<Self>) {
        if self.running() || self.table.as_ref() == Some(&name) {
            return;
        }
        if self.second.as_ref() == Some(&name) {
            self.second = None;
            self.showing_second = false;
        }
        self.table = Some(name);
        self.picked = None;
        cx.notify();
    }

    fn pick_second(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.running() {
            return;
        }
        self.second = name;
        self.showing_second = false;
        cx.notify();
    }

    /// "Before starting" for the table picked, in place of the grid.
    pub fn open_setup(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.table.clone() else {
            return;
        };
        if self.running() || self.setup_page.is_some() {
            return;
        }
        let title = self.title_of(&table).to_string();
        let units = self
            .data
            .get(&table)
            .map(|d| d.z_format.units.clone())
            .unwrap_or_default();
        let second = self
            .second
            .clone()
            .map(|s| (s.clone(), self.title_of(&s).to_string()));
        let (backend, workspace, row) =
            (self.backend.clone(), self.workspace.clone(), self.setup_row);
        let page =
            cx.new(|cx| SetupPage::new(backend, workspace, (table, title), units, second, row, cx));
        self._setup_sub = Some(cx.subscribe(&page, |this, _, e: &SetupEvent, cx| {
            match e {
                SetupEvent::Cancel => {}
                SetupEvent::Started => this.session_began(),
                SetupEvent::Opened(row) => {
                    this.setup_row = *row;
                    return;
                }
            }
            this.setup_page = None;
            this._setup_sub = None;
            cx.notify();
        }));
        self.setup_page = Some(page);
        self.problem = None;
        cx.notify();
    }

    /// Opens "Before starting" once the tables are known.
    pub fn setup_when_ready(&mut self, row: Option<SetupRow>, cx: &mut Context<Self>) {
        self.setup_row = row.or(self.setup_row);
        if self.tables.is_empty() {
            self.setup_soon = true;
        } else {
            self.open_setup(cx);
        }
    }

    /// Starts once the tables are known.
    pub fn start_when_ready(&mut self, cx: &mut Context<Self>) {
        if self.tables.is_empty() {
            self.start_soon = true;
        } else {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.table.clone() else {
            return;
        };
        if self.starting || self.running() {
            return;
        }
        self.starting = true;
        self.problem = None;
        cx.notify();
        let second = self.second.clone();
        let started = self
            .backend
            .run(move |b| async move { b.start_autotune_setup(table, second).await });
        cx.spawn(async move |this, cx| {
            let result = started.await;
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                match result {
                    Ok(Ok(())) => this.session_began(),
                    Ok(Err(e)) => this.problem = Some(format!("AutoTune didn't start: {e}")),
                    Err(e) => this.problem = Some(format!("AutoTune didn't start: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A session this tab started began: the last one's review is gone.
    fn session_began(&mut self) {
        self.started = Some(Instant::now());
        self.heat.clear();
        self.rejected.clear();
        self.drove = None;
        self.picked = None;
        self.pick_first = false;
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        let stopped = self.backend.run(|b| async move { b.stop_autotune().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(e)) = stopped.await {
                let _ = this.update(cx, |this, cx| {
                    this.problem = Some(format!("AutoTune didn't stop: {e}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Where the engine is on the shown table, as a cell.
    fn live_cell(&self) -> Option<(usize, usize)> {
        let data = self.data.get(self.shown_table()?)?;
        live_cell(data, &self.values)
    }

    fn cell_w(&self, cols: usize) -> f32 {
        if cols == 0 {
            CELL_MIN_W
        } else {
            ((self.main_w - HEAD_W - 2.) / cols as f32).clamp(CELL_MIN_W, CELL_MAX_W)
        }
    }
}

/// Where the engine is on `data`, as its nearest cell: from the table's own
/// axis channels, or RPM and MAP when its INI names none.
pub fn live_cell(data: &TableData, values: &HashMap<String, f64>) -> Option<(usize, usize)> {
    let channel = |named: &Option<String>, fallback: &str| match named {
        Some(name) => values.get(name).copied(),
        None => values.get(fallback).copied(),
    };
    let x = channel(&data.x_output_channel, "rpm")?;
    let y = channel(&data.y_output_channel, "map")?;
    let c = bin_position(&data.x_bins, x)?;
    let r = bin_position(&data.y_bins, y)?;
    Some((c.round() as usize, r.round() as usize))
}

/// A proposal's change, in % of the value it started from.
pub fn change_pct(e: &AutoTuneHeatEntry) -> f64 {
    if e.beginning_value.abs() < 1e-9 {
        0.0
    } else {
        (e.recommended_value - e.beginning_value) / e.beginning_value * 100.0
    }
}

/// A change's step on the diverging ramp (0 richer … 7 leaner), or `None`
/// when it is too small to colour.
pub fn change_step(pct: f64, steps: usize) -> Option<usize> {
    if !pct.is_finite() || pct.abs() < QUIET_PCT {
        return None;
    }
    let t = ((pct + SCALE_PCT) / (2.0 * SCALE_PCT)).clamp(0.0, 1.0);
    Some(((t * steps as f64) as usize).min(steps - 1))
}

/// "12:40" for a session's length.
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// 18412 as "18 412".
fn count(n: u64) -> String {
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

impl AutoTuneView {
    fn heading(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let running = self.running();
        let title = match &self.table {
            Some(t) => format!("AutoTune · {}", self.title_of(t)),
            None => "AutoTune".to_string(),
        };
        let accepted = self.status.as_ref().map_or(0, |s| s.accepted_samples);
        let left_out: u64 = self
            .status
            .as_ref()
            .map_or(0, |s| s.rejections.iter().map(|r| r.count).sum());
        let subtitle = if running {
            let clock = self
                .started
                .map(|t| format!(" · {}", clock(t.elapsed())))
                .unwrap_or_default();
            format!(
                "Watching the engine{clock} · {} samples used, {} left out",
                count(accepted),
                count(left_out)
            )
        } else if !self.connected(cx) {
            "Not connected. AutoTune watches the engine, so it needs the ECU.".to_string()
        } else if self.heat.values().any(|h| !h.is_empty()) {
            format!(
                "Stopped · {} samples used. The proposals stay until the next start.",
                count(accepted)
            )
        } else {
            "Drive, and AutoTune proposes each cell's value from the wideband.".to_string()
        };
        // Not connected, the set-up can still be made.
        let can_start = self.table.is_some() && !self.starting;
        let action = if running {
            button("autotune-stop", "Stop")
                .icon(Icon::empty().path(icon::STOP))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .into_any_element()
        } else {
            primary_button(
                "autotune-start",
                if self.starting {
                    "Starting…"
                } else {
                    "Start"
                },
            )
            .icon(Icon::empty().path(icon::PLAY))
            .disabled(!can_start)
            .on_click(cx.listener(|this, _, _, cx| this.open_setup(cx)))
            .into_any_element()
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
                    .items_center()
                    .gap(px(12.))
                    .when(running, |row| {
                        row.child(
                            h_flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child(crate::ui::dot(colors.danger))
                                .child("Watching"),
                        )
                    })
                    .child(action)
                    .child(
                        side_toggle("autotune-side-toggle", self.side.open).on_click(cx.listener(
                            |this, _, _, cx| {
                                fold_side(
                                    &mut this.side,
                                    &mut this.side_fold,
                                    |v: &mut Self| &mut v.side_fold,
                                    cx,
                                )
                            },
                        )),
                    ),
            )
    }

    /// The tables: what is tuned, a second table, which of them shows.
    fn tables_row(&self, reviewing: bool, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let running = self.running();
        let me = cx.entity().downgrade();
        // In the review only which of the two tables shows.
        if reviewing {
            let (Some(first), Some(second)) = (self.table.clone(), self.second.clone()) else {
                return div().into_any_element();
            };
            return h_flex()
                .child(segmented(
                    "autotune-showing",
                    vec![
                        (self.title_of(&first).to_string(), false),
                        (self.title_of(&second).to_string(), true),
                    ],
                    self.showing_second,
                    lt,
                    move |second, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.showing_second = second;
                            this.picked = None;
                            cx.notify();
                        });
                    },
                ))
                .into_any_element();
        }
        let table_label = self
            .table
            .as_ref()
            .map(|t| self.title_of(t).to_string())
            .unwrap_or_else(|| "No fuel table".into());
        let options: Vec<(String, String)> = self
            .tables
            .iter()
            .map(|t| (t.clone(), self.title_of(t).to_string()))
            .collect();
        let table_pick = {
            let (me, lt2, options) = (me.clone(), lt.clone(), options.clone());
            select_button("autotune-table", table_label)
                .disabled(running || options.is_empty())
                .dropdown_menu(move |popup, _, _| {
                    options.iter().fold(popup, |popup, (name, title)| {
                        let (me, name) = (me.clone(), name.clone());
                        popup.item(menu_row(title.clone(), &lt2).on_click(move |_, _, cx| {
                            let _ = me.update(cx, |this, cx| this.pick_table(name.clone(), cx));
                        }))
                    })
                })
        };
        let others: Vec<(String, String)> = options
            .iter()
            .filter(|(n, _)| Some(n) != self.table.as_ref())
            .cloned()
            .collect();
        let second_label = match &self.second {
            Some(s) => self.title_of(s).to_string(),
            None if others.is_empty() => "No other fuel tables".to_string(),
            None => "None".to_string(),
        };
        let second_pick = {
            let (me, lt2) = (me.clone(), lt.clone());
            select_button("autotune-second", second_label)
                .disabled(running || others.is_empty())
                .dropdown_menu(move |popup, _, _| {
                    let none = {
                        let me = me.clone();
                        menu_row("None", &lt2).on_click(move |_, _, cx| {
                            let _ = me.update(cx, |this, cx| this.pick_second(None, cx));
                        })
                    };
                    others
                        .iter()
                        .fold(popup.item(none), |popup, (name, title)| {
                            let (me, name) = (me.clone(), name.clone());
                            popup.item(menu_row(title.clone(), &lt2).on_click(move |_, _, cx| {
                                let _ = me.update(cx, |this, cx| {
                                    this.pick_second(Some(name.clone()), cx)
                                });
                            }))
                        })
                })
        };
        let label = |s: &'static str| {
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(lt.colors.muted)
                .child(s)
        };
        let mut row = h_flex()
            .gap(px(8.))
            .flex_wrap()
            .child(label("Tune"))
            .child(div().w(px(200.)).child(table_pick))
            .child(label("and"))
            .child(div().w(px(200.)).child(second_pick));
        if let (Some(first), Some(second)) = (self.table.clone(), self.second.clone()) {
            let me = me.clone();
            row = row.child(div().w(px(12.))).child(segmented(
                "autotune-showing",
                vec![
                    (self.title_of(&first).to_string(), false),
                    (self.title_of(&second).to_string(), true),
                ],
                self.showing_second,
                lt,
                move |second, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.showing_second = second;
                        this.picked = None;
                        cx.notify();
                    });
                },
            ));
        }
        row.into_any_element()
    }

    fn legend(&self, data: &TableData, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let swatches = h_flex().rounded(px(3.)).overflow_hidden().children(
            colors
                .div
                .iter()
                .map(|c| div().w(px(18.)).h(px(10.)).bg(*c)),
        );
        let num = |s: String| {
            div()
                .font_family(text::NUM_FONT)
                .text_color(colors.faint)
                .child(s)
        };
        let hatch = div()
            .relative()
            .w(px(14.))
            .h(px(10.))
            .border_1()
            .border_color(colors.border)
            .child(
                grid_cell(
                    "",
                    CellLook {
                        few: true,
                        ..CellLook::default()
                    },
                    lt,
                )
                .absolute()
                .inset_0(),
            );
        h_flex()
            .w_full()
            .gap(px(12.))
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(if data.z_format.units.is_empty() {
                "Proposed values · the colour shows the change".to_string()
            } else {
                format!(
                    "Proposed values, {} · the colour shows the change",
                    data.z_format.units
                )
            })
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(num(format!("−{SCALE_PCT:.0} %")))
                    .child(swatches)
                    .child(num(format!("+{SCALE_PCT:.0} %"))),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(hatch)
                    .child(format!("Under {FEW} samples")),
            )
    }

    fn grid(
        &self,
        name: &str,
        data: &TableData,
        review: Option<&Review>,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefs = Units::get(cx);
        let zero_at_bottom = TablePrefs::get(cx).zero_at_bottom;
        let x = Shown::new(&data.x_format, &prefs);
        let y = Shown::new(&data.y_format, &prefs);
        let z = Shown::new(&data.z_format, &prefs);
        let rows = data.z_values.len().min(data.y_bins.len());
        let cols = data
            .z_values
            .first()
            .map_or(0, Vec::len)
            .min(data.x_bins.len());
        let colors = lt.colors;
        let row_h = lt.metrics.row;
        let cell_w = self.cell_w(cols);
        let offset = self.scroll.offset();
        let heat = self.heat.get(name);
        let live = self.live_cell();
        let picked = self.picked;
        let locks = self.locked_on(name);

        let axes = format!(
            "{} across · {} down",
            axis_title(&data.x_axis_name, &x.units),
            axis_title(&data.y_axis_name, &y.units)
        );
        let corner = grid_corner(&data.x_axis_name, &data.y_axis_name, lt)
            .id("autotune-axes")
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(axes.clone()).build(window, cx)
            })
            .w(px(HEAD_W))
            .h(px(row_h))
            .flex_shrink_0();
        let x_heads = (0..cols).map(|c| {
            grid_head(
                table_grid::bin_label(x.value(data.x_bins[c]), x.digits),
                false,
                lt,
            )
            .w(px(cell_w))
            .flex_shrink_0()
            .when(picked.is_some_and(|p| p.0 == c), |h| {
                h.text_color(colors.accent)
            })
        });
        let top = div().flex().flex_row().flex_shrink_0().child(corner).child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(row_h))
                .overflow_hidden()
                .child(grid_row(lt).relative().left(offset.x).children(x_heads)),
        );
        let shown_rows: Vec<usize> = (0..rows)
            .map(|shown| table_grid::data_row(shown, rows, zero_at_bottom))
            .collect();
        let y_heads = shown_rows.iter().map(|&r| {
            grid_head(
                table_grid::bin_label(y.value(data.y_bins[r]), y.digits),
                false,
                lt,
            )
            .h(px(row_h))
            .when(picked.is_some_and(|p| p.1 == r), |h| {
                h.text_color(colors.accent)
            })
        });
        let left = div()
            .w(px(HEAD_W))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .child(v_flex().relative().top(offset.y).children(y_heads));
        let offered: HashSet<(usize, usize)> = review
            .map(|rv| rv.changes.iter().map(|p| p.cell()).collect())
            .unwrap_or_default();
        let body_rows = shown_rows.iter().map(|&r| {
            grid_row(lt).children((0..cols).map(|c| {
                // A cell no sample reached shows its value, uncoloured.
                let entry = heat
                    .and_then(|h| h.get(&(c, r)))
                    .filter(|e| e.hit_count > 0);
                let shown = |v: f64| table_grid::format_value(z.value(v), z.digits);
                let base = CellLook {
                    live: live == Some((c, r)),
                    selected: picked == Some((c, r)),
                    locked: locks.contains(&(c, r)),
                    ..CellLook::default()
                };
                let few = entry.is_some_and(|e| e.hit_count < FEW);
                let (label, look) = match (review, self.lens) {
                    (None, _) => (
                        shown(entry.map_or(data.z_values[r][c], |e| e.recommended_value)),
                        CellLook {
                            change: entry
                                .and_then(|e| change_step(change_pct(e), colors.div.len())),
                            few,
                            ..base
                        },
                    ),
                    (Some(rv), Lens::Changes) => {
                        // Only the changes offered: too few samples or too
                        // small a change keeps the value as it is.
                        let p = rv
                            .proposals
                            .get(&(c, r))
                            .filter(|_| offered.contains(&(c, r)));
                        (
                            shown(p.map_or(data.z_values[r][c], |p| p.after)),
                            CellLook {
                                change: p.and_then(|p| change_step(p.pct(), colors.div.len())),
                                few,
                                rejected: p.is_some()
                                    && rv.choice(self, (c, r)) == Choice::Rejected,
                                ..base
                            },
                        )
                    }
                    (Some(_), Lens::Coverage) => (
                        entry.map(|e| count(e.hit_count as u64)).unwrap_or_default(),
                        CellLook {
                            heat: entry.and_then(|e| coverage_step(e.hit_count, colors.heat.len())),
                            few,
                            ..base
                        },
                    ),
                    (Some(_), Lens::Before) => (shown(data.z_values[r][c]), base),
                };
                grid_cell(label, look, lt)
                    .id(("autotune-cell", r * cols + c))
                    .w(px(cell_w))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.picked = Some((c, r));
                        cx.notify();
                    }))
            }))
        });
        let body = div()
            .id("autotune-values")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.scrolled_by_hand = Some(Instant::now());
                cx.notify()
            }))
            .child(v_flex().w(px(cell_w * cols as f32)).children(body_rows));
        grid_frame(lt)
            .w(px(HEAD_W + cell_w * cols as f32 + 2.))
            .max_w_full()
            // The space left in the pane, no taller than the table.
            .flex_1()
            .flex_basis(px(0.))
            .min_h_0()
            .max_h(px(row_h * (rows + 1) as f32 + 2.))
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

    /// The picked cell: its proposal, from what, and on how many samples.
    fn cell_card(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let (Some(name), Some((c, r))) = (self.shown_table(), self.picked) else {
            return section_box(lt)
                .child(section_header("Cell", lt))
                .child(
                    div()
                        .p(px(16.))
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child("Pick a cell to see what AutoTune knows about it."),
                )
                .into_any_element();
        };
        let Some(data) = self.data.get(name) else {
            return div().into_any_element();
        };
        let prefs = Units::get(cx);
        let x = Shown::new(&data.x_format, &prefs);
        let y = Shown::new(&data.y_format, &prefs);
        let z = Shown::new(&data.z_format, &prefs);
        let at = format!(
            "{} {} × {} {}",
            table_grid::bin_label(
                x.value(data.x_bins.get(c).copied().unwrap_or(0.0)),
                x.digits
            ),
            x.units,
            table_grid::bin_label(
                y.value(data.y_bins.get(r).copied().unwrap_or(0.0)),
                y.digits
            ),
            y.units
        );
        let entry = self
            .heat
            .get(name)
            .and_then(|h| h.get(&(c, r)))
            .filter(|e| e.hit_count > 0);
        let now = data
            .z_values
            .get(r)
            .and_then(|row| row.get(c))
            .copied()
            .unwrap_or(0.0);
        let value = |v: f64| table_grid::format_value(z.value(v), z.digits);
        let kv = |k: &str, v: String| {
            h_flex()
                .w_full()
                .justify_between()
                .py(px(5.))
                .text_size(lt.text(text::CONTROL))
                .child(div().text_color(colors.muted).child(k.to_string()))
                .child(div().font_family(text::NUM_FONT).child(v))
        };
        let mut body = v_flex().p(px(16.)).gap(px(4.)).child(
            div()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::ROW))
                .font_weight(FontWeight::SEMIBOLD)
                .child(at),
        );
        match entry {
            Some(e) => {
                let pct = change_pct(e);
                body = body
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap(px(10.))
                            .mt(px(8.))
                            .child(
                                div()
                                    .font_family(text::NUM_FONT)
                                    .text_size(lt.text(text::NUM_LG))
                                    .child(value(e.recommended_value)),
                            )
                            .child(
                                div()
                                    .font_family(text::NUM_FONT)
                                    .text_color(colors.muted)
                                    .text_size(lt.text(text::CONTROL))
                                    .child(format!("was {}", value(e.beginning_value))),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .font_family(text::NUM_FONT)
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(if pct.abs() < QUIET_PCT {
                                        colors.muted
                                    } else if pct > 0.0 {
                                        colors.warn
                                    } else {
                                        colors.accent
                                    })
                                    .child(format!("{pct:+.1} %")),
                            ),
                    )
                    .child(kv("Samples", count(e.hit_count as u64)))
                    .child(kv("Weight", format!("{:.2}", e.hit_weighting)))
                    .when(e.hit_count < FEW, |b| {
                        b.child(
                            div()
                                .mt(px(4.))
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .child(format!("Under {FEW} samples: too few to go by yet.")),
                        )
                    });
            }
            None => {
                body = body.child(kv("Now", value(now))).child(
                    div()
                        .mt(px(4.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child("No samples here yet."),
                );
            }
        }
        let locked = self.locked_on(name).contains(&(c, r));
        let lock = button("autotune-cell-lock", if locked { "Unlock" } else { "Lock" })
            .icon(Icon::empty().path(if locked { icon::UNLOCK } else { icon::LOCK }))
            .tooltip(if locked {
                "AutoTune may change this cell again"
            } else {
                "AutoTune leaves this cell alone, in this session and the next"
            })
            .on_click(cx.listener(move |this, _, _, cx| this.lock((c, r), !locked, cx)));
        section_box(lt)
            .child(section_header("Cell", lt).justify_between().child(lock))
            .child(body)
            .when(locked, |b| {
                b.child(
                    div()
                        .px(px(16.))
                        .pb(px(12.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child("Locked: AutoTune leaves it alone."),
                )
            })
            .into_any_element()
    }

    fn reasons_card(&self, lt: &Lt) -> AnyElement {
        let colors = lt.colors;
        let reasons = self
            .status
            .as_ref()
            .map(|s| s.rejections.clone())
            .unwrap_or_default();
        let most = reasons.iter().map(|r| r.count).max().unwrap_or(0).max(1);
        let rows = reasons.iter().take(6).map(|r| {
            let share = r.count as f32 / most as f32;
            v_flex()
                .w_full()
                .py(px(4.))
                .gap(px(4.))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .text_size(lt.text(text::CONTROL))
                        .child(AutoTuneState::rejection_label(&r.reason).to_string())
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .text_color(colors.muted)
                                .child(count(r.count)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded(px(3.))
                        .bg(colors.raised)
                        .child(
                            div()
                                .h_full()
                                .w(relative(share))
                                .rounded(px(3.))
                                .bg(colors.faint),
                        ),
                )
        });
        let body = if reasons.is_empty() {
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child(if self.running() {
                    "None left out so far."
                } else {
                    "Shown while AutoTune runs."
                })
                .into_any_element()
        } else {
            v_flex().children(rows).into_any_element()
        };
        section_box(lt)
            .child(section_header("Why samples were left out", lt))
            .child(div().p(px(16.)).child(body))
            .into_any_element()
    }

    /// How a session goes, from watching to keeping the changes, with the
    /// step it's at marked, and Burn at its end: so it's clear what reaches
    /// the ECU, when, and that only a burn keeps it. Folds to its heading
    /// (Burn stays beside it) for those who know it.
    fn steps_card(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        // Review and Burn come with the review (M7 step 3).
        let at = 0;
        const STEPS: [(&str, &str); 3] = [
            ("Watch", "Drive. The ECU is unchanged."),
            ("Review", "Accepted changes work at once, until power-off."),
            ("Burn", "Keeps them for good."),
        ];
        let (connected, unburned, burning) = self.burn;
        let workspace = self.workspace.clone();
        let burn =
            crate::workspace::burn_button("autotune-burn", true, connected, burning, unburned, lt)
                .when(connected && !burning, |b| {
                    b.on_click(move |_, _, cx| {
                        // Not a click on the heading it may sit in.
                        cx.stop_propagation();
                        let _ = workspace.update(cx, |w, cx| w.burn(cx));
                    })
                })
                .into_any_element();
        let folded = self.guide_folded;
        // Beside the heading when folded, else at the Burn step.
        let (head_burn, step_burn) = if folded {
            (Some(burn), None)
        } else {
            (None, Some((2, burn)))
        };
        let heading = section_header("How AutoTune works", lt)
            .id("autotune-guide-fold")
            .justify_between()
            .gap(px(8.))
            .cursor_pointer()
            .when(folded, |h| h.border_b_0())
            .on_click(cx.listener(|this, _, _, cx| {
                this.guide_folded = !this.guide_folded;
                cx.notify();
            }))
            .child(
                h_flex().gap(px(8.)).children(head_burn).child(
                    Icon::new(if folded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronUp
                    })
                    .size(px(16.))
                    .text_color(colors.muted),
                ),
            );
        section_box(lt)
            .child(heading)
            .when(!folded, |b| {
                b.child(
                    div()
                        .px(px(16.))
                        .py(px(8.))
                        .child(steps(&STEPS, at, step_burn, lt)),
                )
            })
            .into_any_element()
    }

    fn now_card(&self, lt: &Lt, cx: &App) -> AnyElement {
        let colors = lt.colors;
        let prefs = Units::get(cx);
        let ws = self.workspace.upgrade();
        let units = |name: &str| -> String {
            ws.as_ref()
                .map(|w| w.read(cx).channel_units_of(name))
                .unwrap_or_default()
        };
        let table = self.shown_table().and_then(|t| self.data.get(t));
        let load_channel = table
            .and_then(|d| d.y_output_channel.clone())
            .unwrap_or_else(|| "map".into());
        // The load in the unit of the table's own load axis, so it reads
        // like the cell it lands in.
        let load_units = table.map(|d| d.y_format.units.clone());
        let lines = [
            ("RPM", "rpm".to_string(), None),
            ("Load", load_channel, load_units),
            ("AFR", "afr".to_string(), None),
            ("Coolant", "coolant".to_string(), None),
        ];
        let rows = lines.into_iter().map(|(label, channel, unit)| {
            let unit = unit
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| units(&channel));
            let (value, unit) =
                crate::readouts::shown(self.values.get(&channel).copied(), &unit, None, &prefs);
            h_flex()
                .w_full()
                .justify_between()
                .py(px(5.))
                .text_size(lt.text(text::CONTROL))
                .child(div().text_color(colors.muted).child(label))
                .child(div().font_family(text::NUM_FONT).child(if unit.is_empty() {
                    value
                } else {
                    format!("{value} {unit}")
                }))
        });
        section_box(lt)
            .child(section_header("Now", lt))
            .child(v_flex().p(px(16.)).children(rows))
            .into_any_element()
    }
}

impl Render for AutoTuneView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        if let Some(page) = &self.setup_page {
            return div()
                .id("autotune-page")
                .size_full()
                .bg(colors.bg)
                .child(page.clone())
                .into_any_element();
        }
        // The grid scrolls inside the pane, under its headers; the page
        // itself doesn't.
        let review = self.review(cx);
        if let Some(first) = review.as_ref().and_then(|rv| rv.changes.first()) {
            if std::mem::take(&mut self.pick_first) {
                self.show_cell(first.cell(), cx);
            }
        }
        let heading = match &review {
            Some(rv) => self.review_heading(rv, &lt, cx),
            None => self.heading(&lt, cx).into_any_element(),
        };
        let mut main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .gap(px(14.))
            .child(heading)
            .child(self.tables_row(review.is_some(), &lt, cx));
        if let Some(problem) = self.problem.clone() {
            main = main.child(warn_note(problem, &lt));
        }
        let shown = self.shown_table().cloned();
        match shown
            .as_ref()
            .and_then(|n| self.data.get(n).map(|d| (n, d)))
        {
            Some((name, data)) => {
                let data = data.clone();
                let legend = match &review {
                    Some(_) => self.review_legend(&data, &lt),
                    None => self.legend(&data, &lt).into_any_element(),
                };
                main = main
                    .child(legend)
                    .child(self.grid(name, &data, review.as_ref(), &lt, cx));
            }
            None if self.tables.is_empty() => {
                main = main.child(note(
                    "This ECU definition has no fuel table AutoTune can tune.",
                    &lt,
                ));
            }
            None => {}
        }
        let side = self.side_fold.drawn(&self.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            // The gap before the cards is the column's own, so it slides
            // with it.
            let column = div()
                .relative()
                .w(px(self.side.width + GAP))
                .when(!self.side_fold.moving(), |c| c.max_w(relative(0.6)))
                .h_full()
                .flex_shrink_0()
                .pl(px(GAP))
                .child(match &review {
                    // The changes fill the column; their list scrolls.
                    Some(rv) => v_flex()
                        .id("autotune-side")
                        .size_full()
                        .child(self.changes_card(rv, &lt, cx)),
                    None => v_flex()
                        .id("autotune-side")
                        .size_full()
                        .overflow_y_scroll()
                        .gap(px(14.))
                        .child(self.cell_card(&lt, cx))
                        .child(self.reasons_card(&lt))
                        .child(self.now_card(&lt, cx))
                        .child(self.steps_card(&lt, cx)),
                })
                .child(
                    // In the gap left of the cards.
                    side_edge(
                        "autotune-side-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.side.width = SideColumn::default().width;
                                cx.notify();
                            });
                        },
                    )
                    .left(px(10.)),
                );
            self.side_fold
                .wrap("autotune-side-reveal", self.side.width + GAP, column)
        });
        div()
            .id("autotune-page")
            .size_full()
            .bg(colors.bg)
            // Dragging the side column's edge: the pointer may be anywhere.
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.side.width = drag.width_at(e.position.x);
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
                    .size_full()
                    .items_start()
                    .px(px(24.))
                    .py(px(18.))
                    // The main column's width, for the cell widths.
                    .on_children_prepainted({
                        let this = cx.entity().downgrade();
                        move |bounds, _, cx| {
                            let Some(first) = bounds.first() else { return };
                            let w = f32::from(first.size.width);
                            let _ = this.update(cx, |this, cx| {
                                if (this.main_w - w).abs() > 0.5 {
                                    this.main_w = w;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .child(main)
                    .children(side),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{change_pct, change_step, clock, count, SavedAutoTune};
    use libretune_backend::autotune_misc::AutoTuneHeatEntry;
    use std::time::Duration;

    fn entry(from: f64, to: f64) -> AutoTuneHeatEntry {
        AutoTuneHeatEntry {
            cell_x: 0,
            cell_y: 0,
            hit_weighting: 1.0,
            change_magnitude: (to - from).abs(),
            beginning_value: from,
            recommended_value: to,
            hit_count: 30,
        }
    }

    #[test]
    fn a_change_is_coloured_by_its_size_and_direction() {
        assert!((change_pct(&entry(50.0, 53.0)) - 6.0).abs() < 1e-9);
        assert_eq!(change_pct(&entry(0.0, 5.0)), 0.0);
        // Too small to colour.
        assert_eq!(change_step(0.3, 8), None);
        // Richer is blue (low steps), leaner orange (high), the ends clamp.
        assert_eq!(change_step(-6.0, 8), Some(0));
        assert_eq!(change_step(-20.0, 8), Some(0));
        assert_eq!(change_step(6.0, 8), Some(7));
        assert_eq!(change_step(1.0, 8), Some(4));
        assert_eq!(change_step(-1.0, 8), Some(3));
        assert_eq!(change_step(f64::NAN, 8), None);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(count(18412), "18 412");
        assert_eq!(count(999), "999");
        assert_eq!(clock(Duration::from_secs(760)), "12:40");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn how_the_tab_was_left_is_kept() {
        let saved = SavedAutoTune {
            table: Some("veTable1Tbl".into()),
            second: Some("veTable2Tbl".into()),
            showing_second: true,
            picked: Some((3, 4)),
            guide_folded: true,
            side: crate::ui::SideColumn {
                open: false,
                width: 480.,
            },
            setting_up: true,
            setup_row: Some(crate::autotune_setup::Row::Delay),
            lens: super::Lens::Coverage,
            smoothed: true,
            rejected: [("veTable1Tbl".to_string(), vec![(1, 2), (3, 0)])].into(),
            drove_secs: Some(1560),
        };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedAutoTune>(&json).unwrap(), saved);
        assert_eq!(
            serde_json::from_str::<SavedAutoTune>("{}").unwrap(),
            SavedAutoTune::default()
        );
    }
}
