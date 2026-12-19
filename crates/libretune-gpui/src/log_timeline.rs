//! A log on a timeline (M6 step 2, `LogTimeline.dc.html`): lanes of
//! channels against time in real units, a cursor with the values under
//! it, a selection summed up, zoom and scroll, and the whole log in an
//! overview strip. The log being recorded is followed as it grows.
//!
//! The data comes from `Backend::log_columns` / `live_columns`; the
//! thinning, cursor lookup, sums, ticks, axis ends and window math are
//! `libretune_core::datalog::view`'s. This file draws and handles input.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Icon;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Selectable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::data_logging::{
    default_timeline, without_dead_channels, LiveColumns, ShownChannel,
};
use libretune_core::datalog::view::{
    axis_range, clock, keep_inside, matching_channels, pan_window, resize_window, sample_at,
    spread, time_ticks, trace, zoom_window, LogChannel, LogColumns,
};
use libretune_core::display_units::UnitPrefs;

use crate::log_tabs::{lanes_for, LogTab, SavedChannel, SavedPanel};
use libretune_backend::log_lens::{filter_offer, FilterChoice, FilterOffer};

mod compare;
#[cfg(test)]
pub use compare::LineUp;
pub use compare::SavedCompare;
mod events;
mod filter;
mod pick;
mod play;
mod scatter;
mod stats;
mod table;
mod visits;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, icon_path_button, note, segmented, toolbar_divider};
use crate::units::Units;

/// The left and right value axes' width.
/// The width a time label needs, with room around it.
const TICK_ROOM: f32 = 84.0;
const AXIS_W: f32 = 48.0;
/// The side panel's width: at first, and the narrowest and widest a drag
/// makes it (and never more than half the timeline).
const PANEL_W: f32 = 300.0;
const PANEL_MIN: f32 = 240.0;
const PANEL_MAX: f32 = 560.0;
/// The overview strip's height, which the panel's tab row matches.
const STRIP_H: f32 = 56.0;
/// How long a live window is when the recording starts following.
const LIVE_SPAN: f64 = 30.0;
/// The shortest stretch zoomed into, in seconds.
const SHORTEST: f64 = 0.5;
/// How often a recording is asked for its new samples.
const LIVE_POLL: Duration = Duration::from_millis(100);

/// The ways a log is looked at (PLAN "Logging: one Log tab, four lenses").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lens {
    Timeline,
    Table,
    Scatter,
    Stats,
}

impl Lens {
    const ALL: [(&'static str, Lens); 4] = [
        ("Timeline", Lens::Timeline),
        ("Table", Lens::Table),
        ("Scatter", Lens::Scatter),
        ("Stats", Lens::Stats),
    ];

    fn name(self) -> &'static str {
        match self {
            Lens::Timeline => "timeline",
            Lens::Table => "table",
            Lens::Scatter => "scatter",
            Lens::Stats => "stats",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().map(|(_, l)| *l).find(|l| l.name() == name)
    }
}

/// One channel on the timeline: what it is, and its colour.
#[derive(Clone)]
struct Shown {
    channel: ShownChannel,
    color: Hsla,
}

/// A lane's channel ready to draw: its points, colour, axis range and
/// unit conversion.
type LaneTrace = (
    Vec<(f64, f32)>,
    Hsla,
    (f64, f64),
    Option<libretune_core::display_units::Conversion>,
);

/// The side panel's tabs.
#[derive(Clone, Copy, PartialEq)]
enum PanelTab {
    /// The values at the cursor, and a selection summed up.
    Values,
    /// Every channel of the log, to put in the lanes.
    Channels,
}

/// The side panel as last left (open, width, tab): a log opened next
/// starts that way. Kept for the session.
#[derive(Clone, Copy)]
struct PanelState {
    open: bool,
    width: f32,
    tab: PanelTab,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            open: true,
            width: PANEL_W,
            tab: PanelTab::Values,
        }
    }
}

impl Global for PanelState {}

impl From<SavedPanel> for PanelState {
    fn from(p: SavedPanel) -> Self {
        Self {
            open: p.open,
            width: p.width.clamp(PANEL_MIN, PANEL_MAX),
            tab: if p.channels {
                PanelTab::Channels
            } else {
                PanelTab::Values
            },
        }
    }
}

impl From<PanelState> for SavedPanel {
    fn from(p: PanelState) -> Self {
        Self {
            open: p.open,
            width: p.width,
            channels: p.tab == PanelTab::Channels,
        }
    }
}

/// Where a channel picked in the picker goes.
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    /// In place of a lane's channel (lane, index).
    Replace(usize, usize),
    /// At the end of a lane.
    Add(usize),
    /// In a lane of its own, under the others.
    NewLane,
}

/// The most channels a lane takes.
const LANE_MOST: usize = 4;
/// The most channels the picker lists; typing narrows the rest.
const PICK_LISTED: usize = 200;

/// What a press on the timeline started.
#[derive(Clone, Copy)]
enum Press {
    /// On the lanes, at this time: a click sets the cursor, a drag selects.
    Lanes { at: f64, x: Pixels },
    /// On the overview: the window moves with the pointer, held this far
    /// (seconds) from its start.
    Overview { grab: f64 },
    /// On a grip of the overview's window: that end (its start when
    /// `start`) follows the pointer.
    Grip { start: bool },
    /// On the side panel's edge: its width follows the pointer, from this
    /// width at this x.
    Panel { x: Pixels, width: f32 },
}

pub enum TimelineEvent {
    /// Back to the list of logs.
    Back,
    /// The lanes, the stretch on screen or the panel changed: worth saving.
    Changed,
    /// Run AutoTune on this log.
    AutoTune(PathBuf),
}

impl EventEmitter<TimelineEvent> for Timeline {}

pub struct Timeline {
    backend: BackendHandle,
    pub path: PathBuf,
    name: String,
    /// Still being recorded: followed as it grows.
    recording: bool,
    lanes: Vec<Vec<Shown>>,
    /// Every channel the log has, for the picker.
    channels: Vec<LogChannel>,
    /// The picker's search box (made on the first render: it needs the
    /// window).
    search: Option<Entity<InputState>>,
    /// Read out at the cursor, not drawn.
    extra: Vec<Shown>,
    data: LogColumns,
    /// Each shown channel's whole-log range, in its own units.
    ranges: Vec<(String, (f64, f64))>,
    /// The stretch on screen, in seconds from the log's start.
    window: (f64, f64),
    /// The window keeps the newest samples in view (a recording).
    follow: bool,
    cursor: Option<f64>,
    selection: Option<(f64, f64)>,
    press: Option<Press>,
    /// Where the first lane's plot and the overview were last painted:
    /// every lane shares the plot's left edge and width.
    plot: Rc<Cell<Option<Bounds<Pixels>>>>,
    overview: Rc<Cell<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    /// Whether it took the keyboard once opened (so Esc works at once).
    focused: bool,
    /// The side panel.
    panel: PanelState,
    /// It sliding in or out.
    panel_fold: crate::ui::SideFold,
    /// How it was left, applied once the log is read (and given back as
    /// its state until then).
    restore: Option<LogTab>,
    loaded: bool,
    error: Option<String>,
    /// The lens shown, and the filter bar the other lenses share.
    lens: Lens,
    filter: FilterChoice,
    /// What the filter's conditions read in this log.
    offer: FilterOffer,
    filter_input: Option<Entity<InputState>>,
    /// Typing in the filter, counted: the last keystroke sorts the samples.
    typing: u64,
    /// Every channel, read once a lens needs it; which samples pass.
    all: Option<std::sync::Arc<LogColumns>>,
    reading_all: bool,
    pass: Option<std::sync::Arc<Vec<bool>>>,
    filter_gen: u64,
    filter_error: Option<String>,
    lens_error: Option<String>,
    stats: Option<Entity<stats::StatsLens>>,
    /// The Stats sort to start with (until its lens is made), and whether
    /// it lists the channels that never change.
    stats_sort: (stats::Col, bool),
    stats_flat: bool,
    scatter: Option<Entity<scatter::ScatterLens>>,
    table: Option<Entity<table::TableLens>>,
    /// The Table lens's choices to start with (until it is made).
    table_pick: Option<crate::log_tabs::TableLensState>,
    /// A table cell's visits marked on the lanes: the cell, the visits,
    /// the one shown.
    visits: Option<crate::log_tabs::Visits>,
    /// The cursor last told to the tables (`log_link`).
    published: Option<f64>,
    /// Moving the cursor through the log (`play`); dropping it pauses.
    playing: Option<Task<()>>,
    /// How fast playing goes: one of [`play::SPEEDS`], 1.0 real time.
    speed: f64,
    /// The events found in the log (`events`), the one gone to last, and
    /// when they were last looked for.
    events: Rc<Vec<libretune_core::datalog::events::LogEvent>>,
    /// The log's markers, with their text (also among `events`).
    markers: Rc<Vec<libretune_core::datalog::ltlog::LogMarker>>,
    event_at: Option<usize>,
    events_read: Option<std::time::Instant>,
    /// The log compared with (`compare`), the folder's other logs for
    /// its list, and one kept from last time waiting for that list.
    compare: Option<compare::Compare>,
    other_logs: Rc<Vec<libretune_backend::data_logging::LogFile>>,
    compare_wanted: Option<compare::SavedCompare>,
    /// The Scatter channels to start with (until its lens is made).
    scatter_pick: Option<(String, String, Option<String>)>,
    /// Debug builds: a picker shown open, for screenshots.
    #[cfg(debug_assertions)]
    debug_pick: Option<Slot>,
}

impl Timeline {
    /// Opens the log at `path`; `restore` is how its tab was left (lanes,
    /// the stretch on screen, the panel), as far as the log allows.
    pub fn new(
        backend: BackendHandle,
        path: PathBuf,
        restore: Option<LogTab>,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let this = Self {
            backend,
            path,
            name,
            recording: false,
            lanes: Vec::new(),
            channels: Vec::new(),
            search: None,
            extra: Vec::new(),
            data: LogColumns::default(),
            ranges: Vec::new(),
            window: (0.0, 1.0),
            follow: false,
            cursor: None,
            selection: None,
            press: None,
            plot: Rc::default(),
            overview: Rc::default(),
            focus: cx.focus_handle(),
            focused: false,
            panel: restore
                .as_ref()
                .and_then(|r| r.panel)
                .map(PanelState::from)
                .or_else(|| cx.try_global::<PanelState>().copied())
                .unwrap_or_default(),
            panel_fold: Default::default(),
            lens: restore
                .as_ref()
                .and_then(|r| r.lens.as_deref())
                .and_then(Lens::from_name)
                .unwrap_or(Lens::Timeline),
            filter: restore
                .as_ref()
                .and_then(|r| r.filter.clone())
                .unwrap_or_default(),
            offer: FilterOffer::default(),
            filter_input: None,
            typing: 0,
            all: None,
            reading_all: false,
            pass: None,
            filter_gen: 0,
            filter_error: None,
            lens_error: None,
            stats: None,
            stats_sort: restore
                .as_ref()
                .and_then(|r| r.stats_sort.as_ref())
                .and_then(|(c, up)| Some((stats::Col::from_name(c)?, *up)))
                .unwrap_or((stats::Col::Name, true)),
            stats_flat: restore.as_ref().and_then(|r| r.stats_flat).unwrap_or(false),
            scatter: None,
            scatter_pick: restore.as_ref().and_then(|r| r.scatter.clone()),
            table: None,
            table_pick: restore.as_ref().and_then(|r| r.table.clone()),
            visits: restore.as_ref().and_then(|r| r.visits.clone()),
            published: None,
            playing: None,
            speed: restore
                .as_ref()
                .and_then(|r| r.speed)
                .filter(|s| play::SPEEDS.contains(s))
                .unwrap_or(1.0),
            events: Rc::default(),
            markers: Rc::default(),
            event_at: None,
            events_read: None,
            compare: None,
            other_logs: Rc::default(),
            compare_wanted: restore.as_ref().and_then(|r| r.compare.clone()),
            restore,
            loaded: false,
            error: None,
            #[cfg(debug_assertions)]
            debug_pick: None,
        };
        this.load(cx);
        this
    }

    /// Opens the log: its channels, the lanes they make, and their samples;
    /// then, for a recording, follows it.
    fn load(&self, cx: &mut Context<Self>) {
        let (backend, path) = (self.backend.clone(), self.path.clone());
        cx.spawn(async move |this, cx| {
            let opened = {
                let path = path.clone();
                backend
                    .run(move |b| async move { b.open_log(path).await })
                    .await
            };
            let opened = match opened {
                Ok(Ok(o)) => o,
                Ok(Err(e)) => return Self::failed(&this, e.to_string(), cx),
                Err(e) => return Self::failed(&this, e, cx),
            };
            let (lanes, extra) = default_timeline(&opened.channels);
            // The lanes it was left with, of the channels this log has.
            let Ok(restore) = this.read_with(cx, |this, _| this.restore.clone()) else {
                return;
            };
            let kept = restore
                .as_ref()
                .and_then(|r| r.lanes.as_deref())
                .and_then(|saved| lanes_for(saved, &opened.channels));
            let lanes = match &kept {
                Some(kept) => kept
                    .iter()
                    .map(|l| {
                        l.iter()
                            .map(|s| ShownChannel {
                                label: s.label.clone(),
                                name: s.name.clone(),
                                unit: s.unit.clone(),
                            })
                            .collect()
                    })
                    .collect(),
                None => lanes,
            };
            let names: Vec<String> = {
                let mut names: Vec<String> = Vec::new();
                for c in lanes.iter().flatten().chain(&extra) {
                    if !names.contains(&c.name) {
                        names.push(c.name.clone());
                    }
                }
                names
            };
            let read = {
                let path = path.clone();
                let names = names.clone();
                backend
                    .run(move |b| async move { b.log_columns(path, names).await })
                    .await
            };
            let data = match read {
                Ok(Ok(d)) => d,
                Ok(Err(e)) => return Self::failed(&this, e.to_string(), cx),
                Err(e) => return Self::failed(&this, e, cx),
            };
            // Lanes someone chose stay as they are; the defaults leave out
            // what never moved.
            let (lanes, extra) = if opened.recording || kept.is_some() {
                (lanes, extra)
            } else {
                without_dead_channels(lanes, extra, &data)
            };
            let Ok(series) = this.read_with(cx, |_, cx| Lt::get(cx).colors.series) else {
                return;
            };
            let mut next = 0;
            let mut paint = |c: ShownChannel| {
                let color = series[next % series.len()];
                next += 1;
                Shown { channel: c, color }
            };
            let lanes: Vec<Vec<Shown>> = match &kept {
                // The colours they had.
                Some(kept) => lanes
                    .into_iter()
                    .zip(kept)
                    .map(|(l, k)| {
                        l.into_iter()
                            .zip(k)
                            .map(|(c, s)| Shown {
                                channel: c,
                                color: series[s.color % series.len()],
                            })
                            .collect()
                    })
                    .collect(),
                None => lanes
                    .into_iter()
                    .map(|l| l.into_iter().map(&mut paint).collect())
                    .collect(),
            };
            let extra: Vec<Shown> = extra.into_iter().map(&mut paint).collect();
            let alive = this.update(cx, |this, cx| {
                this.recording = opened.recording;
                this.offer = filter_offer(&opened.channels);
                this.channels = opened.channels;
                this.lanes = lanes;
                this.extra = extra;
                this.set_data(data);
                let log = this.extent();
                let left = this.restore.take().and_then(|r| r.window);
                this.window = if opened.recording {
                    this.follow = true;
                    // From the start until the recording outgrows it.
                    keep_inside((log.1 - LIVE_SPAN, log.1), log)
                } else {
                    // Where it was left, if it still fits in the log.
                    left.filter(|w| w.1 > w.0)
                        .map_or(log, |w| keep_inside(w, log))
                };
                this.loaded = true;
                this.read_events(cx);
                this.read_other_logs(cx);
                #[cfg(debug_assertions)]
                this.debug_view(cx);
                if this.lens != Lens::Timeline {
                    this.read_all(cx);
                }
                cx.emit(TimelineEvent::Changed);
                cx.notify();
            });
            if alive.is_ok() && opened.recording {
                Self::follow_recording(this, backend, path, cx).await;
            }
        })
        .detach();
    }

    /// Debug builds: `LIBRETUNE_DEBUG_TIMELINE="zoom=2-8,cursor=5,select=3-4.5,pick=0.0"`
    /// shows that window, cursor and selection (seconds), and a lane
    /// chip's picker open, for screenshots.
    /// "play" starts playing a second after the log opens.
    #[cfg(debug_assertions)]
    fn debug_view(&mut self, cx: &mut Context<Self>) {
        let Ok(spec) = std::env::var("LIBRETUNE_DEBUG_TIMELINE") else {
            return;
        };
        let pair = |v: &str| {
            let (a, b) = v.split_once('-')?;
            Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?))
        };
        for part in spec.split(',') {
            match part.split_once('=') {
                Some(("zoom", v)) => {
                    if let Some(w) = pair(v) {
                        self.window = keep_inside(w, self.extent());
                        self.follow = false;
                    }
                }
                Some(("cursor", v)) => self.cursor = v.parse().ok(),
                // "compare=NAME" (a log in the same folder), "+pull" to
                // line up at the first pulls.
                Some(("compare", v)) => {
                    let (name, pull) = match v.strip_suffix("+pull") {
                        Some(n) => (n, true),
                        None => (v, false),
                    };
                    self.compare_wanted = self.path.parent().map(|d| SavedCompare {
                        path: d.join(name),
                        line_up: if pull {
                            compare::LineUp::FirstPull
                        } else {
                            compare::LineUp::Start
                        },
                    });
                }
                None if part == "play" => cx
                    .spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let _ = this.update(cx, |this, cx| this.toggle_play(cx));
                    })
                    .detach(),
                Some(("select", v)) => self.selection = pair(v),
                Some(("panel", "channels")) => self.panel.tab = PanelTab::Channels,
                Some(("panel", "closed")) => self.panel.open = false,
                // "lens=stats"; "filter=steady+warm+fuel".
                Some(("lens", v)) => self.lens = Lens::from_name(v).unwrap_or(self.lens),
                Some(("filter", v)) => {
                    for c in v.split('+') {
                        match c {
                            "steady" => self.filter.steady = true,
                            "warm" => self.filter.warm = true,
                            "fuel" => self.filter.no_fuel_cut = true,
                            _ => {}
                        }
                    }
                }
                // The Table lens: "table=ignitionTableTbl", "cell=2.0"
                // (column 2, row 0 picked).
                Some(("table", v)) => {
                    self.table_pick.get_or_insert_default().table = Some(v.to_string())
                }
                Some(("cell", v)) => {
                    self.table_pick.get_or_insert_default().pick = v
                        .split_once('.')
                        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                }
                // "visits=2-3+6-8": a cell's visits marked.
                Some(("visits", v)) => {
                    let spans: Vec<(f64, f64)> = v.split('+').filter_map(pair).collect();
                    if !spans.is_empty() {
                        self.visits = Some(("1 129 RPM × 20 kPa".into(), spans, 0));
                    }
                }
                // "pick=1.0": lane 1's first chip's picker, open.
                Some(("pick", v)) => {
                    self.debug_pick = v
                        .split_once('.')
                        .and_then(|(a, b)| Some(Slot::Replace(a.parse().ok()?, b.parse().ok()?)))
                }
                _ => {}
            }
        }
    }

    fn failed(this: &WeakEntity<Self>, error: String, cx: &mut AsyncApp) {
        let _ = this.update(cx, |this, cx| {
            this.error = Some(error);
            this.loaded = true;
            cx.notify();
        });
    }

    /// Asks the recording for its new samples until it ends, then reads
    /// the finished file once more.
    async fn follow_recording(
        this: WeakEntity<Self>,
        backend: BackendHandle,
        path: PathBuf,
        cx: &mut AsyncApp,
    ) {
        loop {
            cx.background_executor().timer(LIVE_POLL).await;
            // The channels shown can change while it records.
            let Ok((since, names)) =
                this.read_with(cx, |this, _| (this.data.time_s.len(), this.names()))
            else {
                return;
            };
            let live = {
                let (path, names) = (path.clone(), names.clone());
                backend
                    .run(move |b| async move { b.live_columns(path, since, names).await })
                    .await
            };
            let reread = match live {
                Ok(LiveColumns::More(more)) => {
                    if !more.time_s.is_empty() {
                        let alive = this.update(cx, |this, cx| {
                            let mut data = std::mem::take(&mut this.data);
                            data.append(more);
                            this.set_data(data);
                            this.keep_following();
                            this.read_events_live(cx);
                            cx.notify();
                        });
                        if alive.is_err() {
                            return;
                        }
                    }
                    false
                }
                Ok(LiveColumns::Behind) => true,
                Ok(LiveColumns::Finished) | Err(_) => {
                    let _ = this.update(cx, |this, cx| {
                        this.recording = false;
                        cx.notify();
                    });
                    true
                }
            };
            if reread {
                let read = {
                    let (path, names) = (path.clone(), names.clone());
                    backend
                        .run(move |b| async move { b.log_columns(path, names).await })
                        .await
                };
                let finished = this
                    .update(cx, |this, cx| {
                        if let Ok(Ok(data)) = read {
                            this.set_data(data);
                            this.keep_following();
                            this.read_events(cx);
                        }
                        cx.notify();
                        !this.recording
                    })
                    .unwrap_or(true);
                if finished {
                    return;
                }
            }
        }
    }

    /// How this tab is now, to save: until the log is read, how it was
    /// left.
    pub fn state(&self, cx: &App) -> LogTab {
        if !self.loaded {
            if let Some(r) = &self.restore {
                return LogTab {
                    path: Some(self.path.clone()),
                    ..r.clone()
                };
            }
        }
        let series = Lt::get(cx).colors.series;
        let lanes = self
            .lanes
            .iter()
            .map(|l| {
                l.iter()
                    .map(|s| SavedChannel {
                        label: s.channel.label.clone(),
                        name: s.channel.name.clone(),
                        unit: s.channel.unit.clone(),
                        color: series.iter().position(|c| *c == s.color).unwrap_or(0),
                    })
                    .collect()
            })
            .collect();
        LogTab {
            path: Some(self.path.clone()),
            lanes: self.loaded.then_some(lanes),
            window: self.loaded.then_some(self.window),
            panel: Some(self.panel.into()),
            lens: Some(self.lens.name().to_string()),
            filter: Some(self.filter.clone()),
            stats_sort: Some({
                let (col, up) = self
                    .stats
                    .as_ref()
                    .map_or(self.stats_sort, |s| s.read(cx).sort);
                (col.name().to_string(), up)
            }),
            speed: Some(self.speed),
            stats_flat: Some(
                self.stats
                    .as_ref()
                    .map_or(self.stats_flat, |s| s.read(cx).show_flat),
            ),
            scatter: match &self.scatter {
                Some(s) => {
                    let s = s.read(cx);
                    s.x.clone()
                        .zip(s.y.clone())
                        .map(|(x, y)| (x, y, s.color.clone()))
                }
                None => self.scatter_pick.clone(),
            },
            table: match &self.table {
                Some(t) => Some(t.read(cx).state()),
                None => self.table_pick.clone(),
            },
            visits: self.visits.clone(),
            compare: match &self.compare {
                Some(c) => Some(c.saved()),
                None => self.compare_wanted.clone(),
            },
        }
    }

    /// The channels read: the lanes', then the extra readouts.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for s in self.lanes.iter().flatten().chain(&self.extra) {
            if !names.contains(&s.channel.name) {
                names.push(s.channel.name.clone());
            }
        }
        names
    }

    /// Puts a picked channel where the picker was opened, then reads the
    /// columns again (all of them: a recording's stay the same length).
    fn place(&mut self, slot: Slot, channel: &LogChannel, cx: &mut Context<Self>) {
        let series = Lt::get(cx).colors.series;
        let used: Vec<Hsla> = self.lanes.iter().flatten().map(|s| s.color).collect();
        // The first series colour not in a lane yet.
        let color = series
            .iter()
            .copied()
            .find(|c| !used.contains(c))
            .unwrap_or(series[used.len() % series.len()]);
        let shown = Shown {
            channel: ShownChannel {
                label: channel.name.clone(),
                name: channel.name.clone(),
                unit: channel.unit.clone(),
            },
            color,
        };
        match slot {
            Slot::Replace(lane, j) => {
                if let Some(s) = self.lanes.get_mut(lane).and_then(|l| l.get_mut(j)) {
                    *s = Shown {
                        color: s.color,
                        ..shown
                    };
                }
            }
            Slot::Add(lane) => {
                if let Some(l) = self.lanes.get_mut(lane) {
                    l.push(shown);
                }
            }
            Slot::NewLane => self.lanes.push(vec![shown]),
        }
        self.reread(cx);
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    fn remove(&mut self, lane: usize, j: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.lanes.get_mut(lane) {
            if j < l.len() {
                l.remove(j);
            }
            if l.is_empty() {
                self.lanes.remove(lane);
            }
        }
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    /// Reads the shown channels' columns from the file again.
    fn reread(&self, cx: &mut Context<Self>) {
        let (path, names) = (self.path.clone(), self.names());
        let read = self
            .backend
            .run(move |b| async move { b.log_columns(path, names).await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(data)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.set_data(data);
                    this.keep_following();
                    this.reread_compare(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// A picker of the log's channels, opened by `trigger`, putting the
    /// one picked at `slot`.
    fn picker(
        &self,
        id: ElementId,
        slot: Slot,
        trigger: Button,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> Popover {
        let this = cx.entity().downgrade();
        let search = self.search.clone();
        let lt = lt.clone();
        let popover = Popover::new(id).anchor(Anchor::TopLeft);
        #[cfg(debug_assertions)]
        let popover = popover.when(self.debug_pick == Some(slot), |p| p.open(true));
        popover
            .trigger(trigger)
            .content(move |_, _, cx| picker_rows(&this, search.as_ref(), slot, &lt, cx))
    }

    fn set_data(&mut self, data: LogColumns) {
        self.ranges = data
            .columns
            .iter()
            .map(|(name, values)| {
                let (lo, hi) = values
                    .iter()
                    .filter(|v| !v.is_nan())
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
                        (lo.min(v as f64), hi.max(v as f64))
                    });
                (name.clone(), (lo, hi))
            })
            .collect();
        self.data = data;
    }

    /// The log's first and last sample times (a second long when empty).
    fn extent(&self) -> (f64, f64) {
        match (self.data.time_s.first(), self.data.time_s.last()) {
            (Some(&a), Some(&b)) if b > a => (a, b),
            (Some(&a), _) => (a, a + 1.0),
            _ => (0.0, 1.0),
        }
    }

    fn keep_following(&mut self) {
        if self.follow {
            let span = self.window.1 - self.window.0;
            let log = self.extent();
            self.window = keep_inside((log.1 - span, log.1), log);
        }
    }

    fn set_window(&mut self, window: (f64, f64), cx: &mut Context<Self>) {
        cx.emit(TimelineEvent::Changed);
        let log = self.extent();
        self.window = keep_inside(window, log);
        // Scrolled away from the newest, it stops following; back at the
        // end of a recording, it follows again.
        self.follow = self.recording && self.window.1 >= log.1 - 1e-6;
        // A window longer than a young recording starts at its start.
        if self.recording && self.window.1 - self.window.0 > log.1 - log.0 {
            self.follow = true;
        }
        cx.notify();
    }

    /// Stops the recording; the timeline reads the finished log once more.
    /// Whether this is the log being recorded.
    pub fn live(&self) -> bool {
        self.recording
    }

    /// Its file was renamed.
    pub fn renamed(&mut self, to: PathBuf, cx: &mut Context<Self>) {
        self.name = to
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.path = to;
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        let log = self.extent();
        self.set_window(log, cx);
    }

    fn jump_to_newest(&mut self, cx: &mut Context<Self>) {
        let span = (self.window.1 - self.window.0).min(LIVE_SPAN.max(SHORTEST));
        let end = self.extent().1;
        self.set_window((end - span, end), cx);
        self.follow = self.recording;
    }

    fn zoom(&mut self, at: f64, factor: f64, cx: &mut Context<Self>) {
        let log = self.extent();
        let w = zoom_window(self.window, at, factor, log, SHORTEST);
        self.set_window(w, cx);
    }

    /// The time under a point of the lanes, from where they were painted.
    fn time_at(&self, x: Pixels) -> Option<f64> {
        let b = self.plot.get()?;
        let share = f64::from(f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.0));
        Some(self.window.0 + share.clamp(0.0, 1.0) * (self.window.1 - self.window.0))
    }

    fn press_lanes(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(at) = self.time_at(e.position.x) {
            self.press = Some(Press::Lanes {
                at,
                x: e.position.x,
            });
        }
    }

    /// A press on the overview: inside the window it takes hold of it
    /// where pressed; elsewhere the window centres there first.
    fn press_overview(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(at) = self.overview_time(e.position.x) else {
            return;
        };
        let (start, end) = self.window;
        let grab = if (start..=end).contains(&at) {
            at - start
        } else {
            let half = (end - start) / 2.0;
            self.set_window((at - half, at + half), cx);
            at - self.window.0
        };
        self.press = Some(Press::Overview { grab });
    }

    /// The side panel changed: kept for the next log too.
    fn set_panel(&mut self, panel: PanelState, cx: &mut Context<Self>) {
        self.panel = panel;
        cx.set_global(panel);
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    /// The Channels tab, open, with its search box focused (a lane's +).
    fn show_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(
            PanelState {
                open: true,
                tab: PanelTab::Channels,
                ..self.panel
            },
            cx,
        );
        if let Some(search) = &self.search {
            search.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    fn press_grip(&mut self, start: bool) {
        self.press = Some(Press::Grip { start });
    }

    /// The time under a point of the overview, from where it was painted.
    fn overview_time(&self, x: Pixels) -> Option<f64> {
        let b = self.overview.get()?;
        let log = self.extent();
        let share = f64::from(f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.0));
        Some(log.0 + share.clamp(0.0, 1.0) * (log.1 - log.0))
    }

    fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            return;
        }
        match self.press {
            Some(Press::Lanes { at, x }) if f32::from((e.position.x - x).abs()) > 3.0 => {
                if let Some(now) = self.time_at(e.position.x) {
                    self.selection = Some((at.min(now), at.max(now)));
                    cx.notify();
                }
            }
            Some(Press::Overview { grab }) => {
                if let Some(at) = self.overview_time(e.position.x) {
                    let span = self.window.1 - self.window.0;
                    self.set_window((at - grab, at - grab + span), cx);
                }
            }
            Some(Press::Panel { x, width }) => {
                let w = (width + f32::from(x - e.position.x)).clamp(PANEL_MIN, PANEL_MAX);
                self.set_panel(
                    PanelState {
                        width: w,
                        ..self.panel
                    },
                    cx,
                );
            }
            Some(Press::Grip { start }) => {
                if let Some(at) = self.overview_time(e.position.x) {
                    let w = resize_window(self.window, start, at, self.extent(), SHORTEST);
                    self.set_window(w, cx);
                }
            }
            _ => {}
        }
    }

    fn release(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(Press::Lanes { at, x }) = self.press.take() {
            if f32::from((e.position.x - x).abs()) <= 3.0 {
                self.cursor = Some(at);
                self.selection = None;
                cx.notify();
            }
        }
    }

    /// The wheel: up and down zoom around the pointer, sideways (or with
    /// shift) scrolls.
    fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(16.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let width = self.plot.get().map_or(800.0, |b| f32::from(b.size.width));
        let span = self.window.1 - self.window.0;
        if e.modifiers.shift || dx.abs() > dy.abs() {
            let by = if dx.abs() > dy.abs() { dx } else { dy };
            let log = self.extent();
            let w = pan_window(self.window, -f64::from(by / width) * span, log);
            self.set_window(w, cx);
        } else if dy != 0.0 {
            let at = self
                .time_at(e.position.x)
                .unwrap_or((self.window.0 + self.window.1) / 2.0);
            self.zoom(at, f64::from((-dy / 300.0).exp()), cx);
        }
    }

    /// Space plays and pauses; arrows move the cursor a sample (with
    /// shift, a second); + and − zoom around it; 0 shows the whole log;
    /// Escape clears the selection.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.platform || k.modifiers.control {
            return;
        }
        let around = self.cursor.unwrap_or((self.window.0 + self.window.1) / 2.0);
        match k.key.as_str() {
            // Only with the timeline itself focused: a focused button or
            // field takes its own Space.
            // The recording: a marker (as Space anywhere else); a log:
            // play and pause.
            "space" if self.recording && self.focus.is_focused(window) => {
                window.dispatch_action(Box::new(crate::app_menus::AddMarker), cx)
            }
            "space" if self.lens == Lens::Timeline && self.focus.is_focused(window) => {
                self.toggle_play(cx)
            }
            "left" | "right" => {
                let ahead = k.key == "right";
                let t = &self.data.time_s;
                let now = self.cursor.unwrap_or(self.window.1);
                let next = if k.modifiers.shift {
                    Some(now + if ahead { 1.0 } else { -1.0 })
                } else {
                    sample_at(t, now).and_then(|i| {
                        let j = if ahead {
                            (i + 1).min(t.len() - 1)
                        } else {
                            i.saturating_sub(1)
                        };
                        t.get(j).copied()
                    })
                };
                if let Some(next) = next {
                    let log = self.extent();
                    let next = next.clamp(log.0, log.1);
                    self.cursor = Some(next);
                    // Keep the cursor on screen.
                    let span = self.window.1 - self.window.0;
                    if next < self.window.0 || next > self.window.1 {
                        self.set_window((next - span / 2.0, next + span / 2.0), cx);
                    }
                    cx.notify();
                }
            }
            "=" | "+" => self.zoom(around, 0.5, cx),
            "-" => self.zoom(around, 2.0, cx),
            "0" => self.fit(cx),
            // A selection goes first; then back to the list.
            "escape" if self.selection.is_some() => {
                self.selection = None;
                cx.notify();
            }
            "escape" => cx.emit(TimelineEvent::Back),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The time the values are read at: the cursor, else the newest on
    /// screen.
    fn reading_at(&self) -> f64 {
        self.cursor
            .unwrap_or_else(|| self.window.1.min(self.extent().1))
    }

    fn range_of(&self, name: &str) -> (f64, f64) {
        self.ranges
            .iter()
            .find(|(n, _)| n == name)
            .map_or((0.0, 1.0), |(_, r)| *r)
    }

    fn value_at(&self, name: &str, t: f64) -> Option<f64> {
        let i = sample_at(&self.data.time_s, t)?;
        let v = *self.data.column(name)?.get(i)?;
        (!v.is_nan()).then_some(v as f64)
    }

    fn toolbar(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let log = self.extent();
        let whole = (self.window.1 - self.window.0) >= (log.1 - log.0) - 1e-6;
        // The log's bar (`.logbar`): what is open, and what to do with it.
        h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(10.))
            .bg(colors.panel)
            .border_b_1()
            .border_color(colors.border)
            .child(
                icon_path_button("log-back", icon::BACK, "All logs")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TimelineEvent::Back))),
            )
            .child(
                // Shrinks to a truncated name before the switches do.
                v_flex()
                    .min_w(px(96.))
                    .flex_shrink(1.)
                    .child({
                        let name = h_flex()
                            .id("log-name")
                            .group("log-name")
                            .min_w_0()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(lt.text(text::ROW))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(self.name.clone()),
                            );
                        // A click renames it (not while it records).
                        if self.recording {
                            name
                        } else {
                            let path = self.path.clone();
                            name.cursor_pointer()
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .invisible()
                                        .group_hover("log-name", |s| s.visible())
                                        .child(
                                            Icon::empty()
                                                .path(icon::EDIT)
                                                .size(px(13.))
                                                .text_color(colors.faint),
                                        ),
                                )
                                .tooltip(|window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new("Rename…")
                                        .build(window, cx)
                                })
                                .on_click(move |_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(crate::app_menus::RenameLog {
                                            path: path.clone(),
                                        }),
                                        cx,
                                    )
                                })
                        }
                    })
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .font_family(text::NUM_FONT)
                            .child({
                                let length = if self.recording {
                                    format!("Recording · {}", clock(log.1, false))
                                } else {
                                    clock(log.1 - log.0, false)
                                };
                                if whole {
                                    length
                                } else {
                                    let shown = clock(self.window.1 - self.window.0, false);
                                    format!("{length} · showing {shown}")
                                }
                            }),
                    ),
            )
            .child({
                let this = cx.entity().downgrade();
                segmented(
                    "log-lens",
                    Lens::ALL.to_vec(),
                    self.lens,
                    lt,
                    move |lens, cx| {
                        let _ = this.update(cx, |t, cx| t.set_lens(lens, cx));
                    },
                )
                .icons(&[
                    icon::LOG,
                    icon::LENS_TABLE,
                    icon::LENS_SCATTER,
                    icon::LENS_STATS,
                ])
            })
            .when(self.recording, |t| {
                t.child(crate::ui::tag("Recording", crate::ui::Tone::Danger, lt))
                    .child(
                        Button::new("log-stop")
                            .danger()
                            .icon(Icon::empty().path(icon::STOP))
                            .label("Stop")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::app_menus::StopLogging), cx)
                            }),
                    )
                    .child(
                        button("log-marker", "Marker")
                            .icon(Icon::empty().path(icon::MARKER))
                            .tooltip(crate::keys::tip("Add a marker here", "log.marker", cx))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::app_menus::AddMarker), cx)
                            }),
                    )
            })
            // Viewing a log: a new recording is a click away (it opens in
            // this tab).
            .when(!self.recording, |t| {
                t.child(
                    button("log-record", "Record")
                        .icon(Icon::empty().path(icon::RECORD))
                        .tooltip(crate::keys::tip("Start a new recording", "log.record", cx))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::app_menus::ToggleLogging), cx)
                        }),
                )
            })
            .child(div().flex_1())
            .when(self.lens == Lens::Timeline, |t| {
                t.child(self.timeline_tools(lt, cx))
            })
    }

    /// The bar's buttons for the timeline: newest, whole log, the panel.
    fn timeline_tools(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.extent();
        let whole = (self.window.1 - self.window.0) >= (log.1 - log.0) - 1e-6;
        h_flex()
            .gap(px(10.))
            .when(self.recording && !self.follow, |t| {
                t.child(
                    button("log-newest", "Jump to Newest")
                        .on_click(cx.listener(|this, _, _, cx| this.jump_to_newest(cx))),
                )
            })
            .when(!self.recording, |t| {
                t.child(
                    button("log-autotune", "AutoTune")
                        .icon(Icon::empty().path(icon::AUTOTUNE))
                        .tooltip("Run AutoTune on this log, with the same settings as driving")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(TimelineEvent::AutoTune(this.path.clone()))
                        })),
                )
                .child(self.compare_button(lt, cx))
            })
            .child(
                icon_path_button(
                    "log-play",
                    if self.playing() {
                        icon::PAUSE
                    } else {
                        icon::PLAY
                    },
                    if self.playing() {
                        "Pause (Space)"
                    } else {
                        "Play (Space)"
                    },
                )
                .when(self.recording, |b| b.disabled(true))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))),
            )
            .when(!self.recording, |t| t.child(self.speed_button(lt, cx)))
            .child(
                button("log-fit", "Whole Log")
                    .when(whole, |b| b.disabled(true))
                    .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
            )
            .child(toolbar_divider(lt))
            .child(
                icon_path_button(
                    "log-panel",
                    icon::SIDEBAR_RIGHT,
                    if self.panel.open {
                        "Hide the side panel"
                    } else {
                        "Show the side panel"
                    },
                )
                .selected(self.panel.open)
                .on_click(cx.listener(|this, _, _, cx| {
                    let open = !this.panel.open;
                    this.set_panel(PanelState { open, ..this.panel }, cx);
                    crate::ui::slide_side(
                        &mut this.panel_fold,
                        open,
                        |t: &mut Self| &mut t.panel_fold,
                        cx,
                    );
                })),
            )
    }

    /// A lens other than the timeline: the filter bar over it.
    fn lens_page(&mut self, lt: &Lt, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.filter_input(window, cx);
        if self.lens == Lens::Stats && self.stats.is_none() {
            let (sort, flat) = (self.stats_sort, self.stats_flat);
            let view = cx.new(|cx| stats::StatsLens::new(sort, flat, window, cx));
            cx.subscribe(&view, |_, _, _: &stats::StatsChanged, cx| {
                cx.emit(TimelineEvent::Changed)
            })
            .detach();
            if let (Some(all), Some(pass)) = (self.all.clone(), self.pass.clone()) {
                let channels = self.channels.clone();
                view.update(cx, |s, cx| s.set(all, pass, channels, cx));
            }
            self.stats = Some(view);
        }
        if self.lens == Lens::Scatter && self.scatter.is_none() {
            let picked = self.scatter_pick.clone();
            let view = cx.new(|cx| scatter::ScatterLens::new(picked, window, cx));
            cx.subscribe(&view, |_, _, _: &scatter::ScatterChanged, cx| {
                cx.emit(TimelineEvent::Changed)
            })
            .detach();
            if let (Some(all), Some(pass)) = (self.all.clone(), self.pass.clone()) {
                let channels = self.channels.clone();
                view.update(cx, |s, cx| s.set(all, pass, channels, cx));
            }
            self.scatter = Some(view);
        }
        if self.lens == Lens::Table && self.table.is_none() {
            let (picked, backend) = (self.table_pick.clone(), self.backend.clone());
            let view = cx.new(|cx| table::TableLens::new(picked, backend, window, cx));
            cx.subscribe(&view, |this, _, e: &table::TableLensEvent, cx| match e {
                table::TableLensEvent::Changed => cx.emit(TimelineEvent::Changed),
                table::TableLensEvent::ShowVisits(cell, visits) => {
                    this.show_visits(cell.clone(), visits.clone(), cx)
                }
            })
            .detach();
            if let (Some(all), Some(pass)) = (self.all.clone(), self.pass.clone()) {
                let channels = self.channels.clone();
                view.update(cx, |s, cx| s.set(all, pass, channels, cx));
            }
            self.table = Some(view);
        }
        let colors = lt.colors;
        let body: AnyElement = if let Some(e) = &self.lens_error {
            div()
                .p(px(20.))
                .child(note(format!("Couldn't read the log: {e}"), lt))
                .into_any_element()
        } else if self.all.is_none() {
            div()
                .p(px(20.))
                .text_color(colors.muted)
                .child("Reading every channel…")
                .into_any_element()
        } else {
            match (self.lens, &self.stats) {
                (Lens::Stats, Some(stats)) => stats.clone().into_any_element(),
                (Lens::Scatter, _) if self.scatter.is_some() => {
                    self.scatter.clone().expect("made above").into_any_element()
                }
                (Lens::Table, _) if self.table.is_some() => {
                    self.table.clone().expect("made above").into_any_element()
                }
                _ => div().into_any_element(),
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.filter_bar(lt, cx))
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }

    /// A grip on one end of the overview's window (its start when
    /// `start`): dragged, it moves that end.
    fn grip(&self, start: bool, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.extent();
        let at = if start { self.window.0 } else { self.window.1 };
        let share = ((at - log.0) / (log.1 - log.0).max(f64::EPSILON)) as f32;
        crate::ui::window_grip(
            if start {
                "overview-grip-start"
            } else {
                "overview-grip-end"
            },
            if start { "grip-start" } else { "grip-end" },
            share,
            lt,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.press_grip(start);
            }),
        )
    }

    fn overview_strip(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let log = self.extent();
        let first = self.lanes.first().and_then(|l| l.first()).cloned();
        let line = first.as_ref().map(|s| {
            let col = self.data.column(&s.channel.name).unwrap_or(&[]);
            let (lo, hi) = axis_range_of(self.range_of(&s.channel.name));
            (trace(&self.data.time_s, col, log.0, log.1, 600), lo, hi)
        });
        let (win, recording, drawn) = (self.window, self.recording, self.overview.clone());
        let visits = self.visit_spans();
        let events: Vec<_> = self
            .events
            .iter()
            .map(|e| (events::event_color(e.kind, &colors), e.start, e.end))
            .collect();
        h_flex()
            .h(px(STRIP_H))
            .flex_shrink_0()
            .bg(colors.chrome)
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .w(px(AXIS_W))
                    .h_full()
                    .pt(px(8.))
                    .pr(px(6.))
                    .flex()
                    .justify_end(),
            )
            .child(
                div()
                    .id("log-overview")
                    .relative()
                    .flex_1()
                    .h_full()
                    .py(px(8.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| this.press_overview(e, cx)),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| drawn.set(Some(bounds)),
                            move |b, _, window, _| {
                                let x_of = |t: f64| {
                                    b.origin.x
                                        + b.size.width * (((t - log.0) / (log.1 - log.0)) as f32)
                                };
                                if let Some((points, lo, hi)) = &line {
                                    let y_of = |v: f32| {
                                        b.origin.y
                                            + b.size.height
                                                * (1.0 - ((v as f64 - lo) / (hi - lo)) as f32)
                                                    .clamp(0.0, 1.0)
                                    };
                                    if points.len() > 1 {
                                        let mut area = PathBuilder::fill();
                                        area.move_to(point(x_of(points[0].0), b.bottom()));
                                        for &(t, v) in points {
                                            area.line_to(point(x_of(t), y_of(v)));
                                        }
                                        area.line_to(point(
                                            x_of(points[points.len() - 1].0),
                                            b.bottom(),
                                        ));
                                        area.close();
                                        if let Ok(p) = area.build() {
                                            window.paint_path(p, colors.accent_tint);
                                        }
                                        stroke(
                                            window,
                                            points.iter().map(|&(t, v)| point(x_of(t), y_of(v))),
                                            1.0,
                                            colors.muted,
                                        );
                                    }
                                }
                                for &(s0, s1) in &visits {
                                    let (a, z) = (x_of(s0), x_of(s1));
                                    window.paint_quad(fill(
                                        Bounds::from_corners(
                                            point(a, b.top()),
                                            point(z.max(a + px(2.)), b.bottom()),
                                        ),
                                        colors.warn.opacity(0.5),
                                    ));
                                }
                                // Events: a bar each in the strip's top margin.
                                for &(color, s0, s1) in &events {
                                    let (a, z) = (x_of(s0), x_of(s1));
                                    window.paint_quad(fill(
                                        Bounds::from_corners(
                                            point(a, b.top() - px(7.)),
                                            point(z.max(a + px(3.)), b.top() - px(2.)),
                                        ),
                                        color,
                                    ));
                                }
                                // The window on screen.
                                let (x0, x1) = (x_of(win.0.max(log.0)), x_of(win.1.min(log.1)));
                                let frame = Bounds::from_corners(
                                    point(x0, b.top()),
                                    point(x1.max(x0 + px(2.)), b.bottom()),
                                );
                                window.paint_quad(quad(
                                    frame,
                                    px(4.),
                                    colors.accent.opacity(0.08),
                                    px(1.5),
                                    colors.accent,
                                    BorderStyle::Solid,
                                ));
                                if recording {
                                    window.paint_quad(fill(
                                        Bounds::from_corners(
                                            point(b.right() - px(2.), b.top()),
                                            b.bottom_right(),
                                        ),
                                        colors.danger,
                                    ));
                                }
                            },
                        )
                        .size_full(),
                    )
                    .child(self.grip(true, lt, cx))
                    .child(self.grip(false, lt, cx)),
            )
            .child(div().w(px(AXIS_W)))
    }

    fn lane(
        &self,
        i: usize,
        lane: &[Shown],
        prefs: &UnitPrefs,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = lt.colors;
        let at = self.reading_at();
        let (t0, t1) = self.window;
        // A lane's axes: the first channel on the left; the second on the
        // right when its range or unit differs, else sharing the left.
        let axis = |s: &Shown| {
            let conv = prefs.conversion(&s.channel.unit);
            let (lo, hi) = self.range_of(&s.channel.name);
            let (lo, hi) = match conv {
                Some(c) => {
                    let (a, b) = (c.apply(lo), c.apply(hi));
                    (a.min(b), a.max(b))
                }
                None => (lo, hi),
            };
            axis_range(lo, hi)
        };
        let left = lane.first().map(axis).unwrap_or((0.0, 1.0));
        let right = lane.get(1).map(axis);
        let shares = |r: (f64, f64)| r == left;
        let right_axis = right.filter(|r| !shares(*r));
        let width_hint = self
            .plot
            .get()
            .map_or(800, |b| f32::from(b.size.width) as usize);
        let traces: Vec<LaneTrace> = lane
            .iter()
            .enumerate()
            .map(|(j, s)| {
                let col = self.data.column(&s.channel.name).unwrap_or(&[]);
                // Past the second, a channel is drawn on its own scale (no labels).
                let range = match j {
                    0 => left,
                    1 => right.unwrap_or(left),
                    _ => axis(s),
                };
                (
                    trace(&self.data.time_s, col, t0, t1, width_hint.max(1)),
                    s.color,
                    range,
                    prefs.conversion(&s.channel.unit),
                )
            })
            .collect();
        // The compared log's, faint under them.
        let theirs: Vec<LaneTrace> = lane
            .iter()
            .zip(&traces)
            .filter_map(|(s, (_, color, range, conv))| {
                let (time, col) = self.compare_column(&s.channel.name)?;
                Some((
                    trace(&time, col, t0, t1, width_hint.max(1)),
                    color.opacity(0.4),
                    *range,
                    *conv,
                ))
            })
            .collect();
        let (_, ticks) = time_ticks(t0, t1, self.most_ticks());
        let (cursor, selection) = (self.cursor, self.selection);
        let visits = self.visit_spans();
        let drawn = (i == 0).then(|| self.plot.clone());
        // Markers: a line through every lane, named along the last.
        let marks = self.markers_in(t0, t1);
        let marks_at: Vec<f64> = marks.iter().map(|(t, _)| *t).collect();
        let named = if i + 1 == self.lanes.len() {
            marks
        } else {
            Vec::new()
        };
        let labels = |r: (f64, f64), color: Hsla, align_right: bool| {
            let mid = (r.0 + r.1) / 2.0;
            v_flex()
                .w(px(AXIS_W))
                .h_full()
                .py(px(4.))
                .px(px(6.))
                .justify_between()
                .text_size(lt.text(text::SMALL))
                .font_family(text::NUM_FONT)
                .text_color(color)
                .when(align_right, |c| c.items_end())
                .children([r.1, mid, r.0].map(|v| div().child(axis_label(v))))
        };
        let chips = h_flex()
            .absolute()
            .top(px(6.))
            .left(px(8.))
            .gap(px(6.))
            .items_center()
            // The chips take their own clicks, not the lane's cursor.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // The lane's number, as the Channels tab's buttons name it.
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .font_family(text::NUM_FONT)
                    .text_color(colors.faint)
                    .child((i + 1).to_string()),
            )
            .children(lane.iter().enumerate().map(|(j, s)| {
                let (value, unit) = crate::readouts::shown(
                    self.value_at(&s.channel.name, at),
                    &s.channel.unit,
                    None,
                    prefs,
                );
                let chip = Button::new(("lane-chip", i * 16 + j))
                    .h(px(22.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(colors.chrome)
                    .border_1()
                    .border_color(colors.border)
                    .tooltip("Change or remove this channel")
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .whitespace_nowrap()
                            .child(div().w(px(10.)).h(px(3.)).rounded(px(2.)).bg(s.color))
                            .child(s.channel.label.clone())
                            .child(
                                div()
                                    .font_family(text::NUM_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.text)
                                    .child(value),
                            )
                            .child(unit),
                    );
                self.picker(
                    ElementId::from(("lane-pick", i * 16 + j)),
                    Slot::Replace(i, j),
                    chip,
                    lt,
                    cx,
                )
                .into_any_element()
            }))
            .when(lane.len() < LANE_MOST, |c| {
                c.child(
                    Button::new(("lane-add", i))
                        .ghost()
                        .h(px(22.))
                        .px(px(6.))
                        .icon(Icon::empty().path(icon::ADD))
                        .tooltip("Add channels: the side panel's Channels tab")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.show_channels(window, cx)),
                        ),
                )
            });
        h_flex()
            .flex_1()
            .min_h(px(60.))
            .w_full()
            .border_b_1()
            .border_color(colors.border)
            .child(labels(left, colors.faint, true))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .bg(colors.panel)
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(d) = &drawn {
                                    d.set(Some(bounds));
                                }
                            },
                            move |b, _, window, _| {
                                let x_of = |t: f64| {
                                    b.origin.x + b.size.width * (((t - t0) / (t1 - t0)) as f32)
                                };
                                for f in [0.25f32, 0.5, 0.75] {
                                    let y = b.origin.y + b.size.height * f;
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(b.origin.x, y),
                                            size(b.size.width, px(1.)),
                                        ),
                                        colors.border,
                                    ));
                                }
                                for &t in &ticks {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(x_of(t), b.origin.y),
                                            size(px(1.), b.size.height),
                                        ),
                                        colors.border,
                                    ));
                                }
                                // A table cell's visits, faint behind
                                // the traces.
                                for &(s0, s1) in &visits {
                                    let (a, z) = (x_of(s0), x_of(s1));
                                    if z < b.left() || a > b.right() {
                                        continue;
                                    }
                                    window.paint_quad(fill(
                                        Bounds::from_corners(
                                            point(a.max(b.left()), b.top()),
                                            point(z.max(a + px(2.)).min(b.right()), b.bottom()),
                                        ),
                                        colors.warn.opacity(0.16),
                                    ));
                                }
                                if let Some((s0, s1)) = selection {
                                    let (a, z) = (x_of(s0), x_of(s1));
                                    window.paint_quad(quad(
                                        Bounds::from_corners(
                                            point(a, b.top()),
                                            point(z.max(a + px(1.)), b.bottom()),
                                        ),
                                        px(0.),
                                        colors.accent_tint,
                                        Edges {
                                            left: px(1.),
                                            right: px(1.),
                                            top: px(0.),
                                            bottom: px(0.),
                                        },
                                        colors.accent,
                                        BorderStyle::Solid,
                                    ));
                                }
                                for &t in &marks_at {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(x_of(t), b.origin.y),
                                            size(px(1.), b.size.height),
                                        ),
                                        colors.ok.opacity(0.7),
                                    ));
                                }
                                for (points, color, (lo, hi), conv) in theirs.iter().chain(&traces)
                                {
                                    let y_of = |v: f32| {
                                        let v = conv.map_or(v as f64, |c| c.apply(v as f64));
                                        b.origin.y
                                            + b.size.height
                                                * (1.0 - ((v - lo) / (hi - lo)) as f32)
                                                    .clamp(-0.02, 1.02)
                                    };
                                    stroke(
                                        window,
                                        points.iter().map(|&(t, v)| point(x_of(t), y_of(v))),
                                        1.5,
                                        *color,
                                    );
                                }
                                if let Some(c) = cursor {
                                    if c >= t0 && c <= t1 {
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(x_of(c), b.origin.y),
                                                size(px(1.5), b.size.height),
                                            ),
                                            colors.live_ring,
                                        ));
                                    }
                                }
                            },
                        )
                        .size_full(),
                    )
                    .children(named.into_iter().map(|(t, text)| {
                        div()
                            .absolute()
                            .bottom(px(4.))
                            .left(relative(((t - t0) / (t1 - t0)) as f32))
                            .ml(px(3.))
                            .max_w(px(180.))
                            .truncate()
                            .px(px(5.))
                            .rounded(px(4.))
                            .bg(colors.chrome)
                            .border_1()
                            .border_color(colors.ok.opacity(0.6))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.text)
                            .child(text)
                    }))
                    .child(chips),
            )
            .child(match (right_axis, lane.get(1)) {
                (Some(r), Some(s)) => labels(r, s.color, false).into_any_element(),
                _ => div().w(px(AXIS_W)).into_any_element(),
            })
    }

    /// How many time labels fit the plot's width ("00:08.5" each with
    /// room around it); 8 before it has been laid out.
    fn most_ticks(&self) -> usize {
        self.plot
            .get()
            .map_or(8, |b| (f32::from(b.size.width) / TICK_ROOM) as usize)
            .clamp(2, 12)
    }

    fn time_axis(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let (t0, t1) = self.window;
        let (step, ticks) = time_ticks(t0, t1, self.most_ticks());
        let tenths = step < 1.0;
        let at = |t: f64| relative(((t - t0) / (t1 - t0)) as f32);
        h_flex()
            .h(px(26.))
            .flex_shrink_0()
            .bg(colors.chrome)
            .child(div().w(px(AXIS_W)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .text_size(lt.text(text::SMALL))
                    .font_family(text::NUM_FONT)
                    .text_color(colors.faint)
                    .children(ticks.into_iter().map(|t| {
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(at(t))
                            .ml(px(-20.))
                            .w(px(40.))
                            .flex()
                            .justify_center()
                            .child(clock(t, tenths))
                    }))
                    .when_some(self.cursor.filter(|c| *c >= t0 && *c <= t1), |d, c| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(3.))
                                .left(at(c))
                                .ml(px(-30.))
                                .w(px(60.))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(colors.text)
                                        .text_color(colors.bg)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(clock(c, true)),
                                ),
                        )
                    }),
            )
            .child(div().w(px(AXIS_W)))
    }

    /// The Values tab: the shown channels at the cursor (or the newest),
    /// and a selection's lowest, average and highest.
    fn values_tab(&self, prefs: &UnitPrefs, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let at = self.reading_at();
        let section = |title: &'static str, right: Option<String>| {
            h_flex()
                .justify_between()
                .px(px(16.))
                .pt(px(14.))
                .pb(px(6.))
                .child(
                    div()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children(right.map(|r| {
                    div()
                        .text_size(lt.text(text::SMALL))
                        .font_family(text::NUM_FONT)
                        .text_color(colors.muted)
                        .child(r)
                }))
        };
        let shown: Vec<&Shown> = self.lanes.iter().flatten().chain(&self.extra).collect();
        let lane_count = self.lanes.iter().flatten().count();
        // Comparing: which column is which log.
        let heads = self.compare.as_ref().map(|_| {
            let head = |s: &'static str| {
                div()
                    .w(px(60.))
                    .flex()
                    .justify_end()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(s)
            };
            h_flex()
                .h(px(20.))
                .gap(px(8.))
                .child(div().flex_1())
                .child(head("This"))
                .child(head("Compared"))
                .child(div().w(px(34.)))
        });
        let readout =
            v_flex()
                .px(px(16.))
                .pb(px(8.))
                .children(heads)
                .children(shown.iter().enumerate().map(|(i, s)| {
                    let (value, unit) = crate::readouts::shown(
                        self.value_at(&s.channel.name, at),
                        &s.channel.unit,
                        None,
                        prefs,
                    );
                    let theirs = self.compare.as_ref().map(|_| {
                        crate::readouts::shown(
                            self.compare_value_at(&s.channel.name, at),
                            &s.channel.unit,
                            None,
                            prefs,
                        )
                        .0
                    });
                    h_flex()
                        .h(px(26.))
                        .gap(px(8.))
                        .text_size(lt.text(text::CONTROL))
                        .child(
                            div()
                                .w(px(10.))
                                .h(px(3.))
                                .rounded(px(2.))
                                .when(i < lane_count, |d| d.bg(s.color)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(colors.muted)
                                .child(s.channel.label.clone()),
                        )
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .when(theirs.is_some(), |d| d.w(px(60.)).flex().justify_end())
                                .child(value),
                        )
                        .children(theirs.map(|v| {
                            div()
                                .w(px(60.))
                                .flex()
                                .justify_end()
                                .font_family(text::NUM_FONT)
                                .text_color(colors.muted)
                                .child(v)
                        }))
                        .child(
                            div()
                                .w(px(34.))
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .child(unit),
                        )
                }));
        let selection =
            self.selection.map(|(s0, s1)| {
                let head = |s: &'static str| {
                    div()
                        .w(px(56.))
                        .flex()
                        .justify_end()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(s)
                };
                let rows = self.lanes.iter().flatten().map(|s| {
                    let col = self.data.column(&s.channel.name).unwrap_or(&[]);
                    let sum = spread(&self.data.time_s, col, s0, s1);
                    let cell = |v: Option<f64>| {
                        let (text, _) = crate::readouts::shown(v, &s.channel.unit, None, prefs);
                        div()
                            .w(px(56.))
                            .flex()
                            .justify_end()
                            .font_family(text::NUM_FONT)
                            .child(text)
                    };
                    h_flex()
                        .h(px(24.))
                        .text_size(lt.text(text::CONTROL))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(colors.muted)
                                .child(s.channel.label.clone()),
                        )
                        .child(cell(sum.map(|s| s.min)))
                        .child(cell(sum.map(|s| s.mean)))
                        .child(cell(sum.map(|s| s.max)))
                });
                v_flex()
                    .px(px(16.))
                    .child(
                        h_flex()
                            .h(px(22.))
                            .child(div().flex_1())
                            .child(head("min"))
                            .child(head("mean"))
                            .child(head("max")),
                    )
                    .children(rows)
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .py(px(12.))
                            .child(button("log-zoom-sel", "Zoom to Selection").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.set_window((s0, s1.max(s0 + SHORTEST)), cx);
                                }),
                            ))
                            .child(button("log-clear-sel", "Clear").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.selection = None;
                                    cx.notify();
                                },
                            ))),
                    )
            });
        let rule = || div().mx(px(16.)).border_t_1().border_color(colors.border);
        v_flex()
            .child(section(
                if self.cursor.is_some() { "At the cursor" } else { "Newest" },
                Some(clock(at, true)),
            ))
            .child(readout)
            .child(rule())
            .child(section(
                "Selection",
                self.selection
                    .map(|(a, b)| format!("{}–{}", clock(a, true), clock(b, true))),
            ))
            .map(|c| match selection {
                Some(s) => c.child(s),
                None => c.child(
                    div()
                        .px(px(16.))
                        .pb(px(12.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .line_height(relative(1.4))
                        .child("Drag across the lanes to sum up a stretch: its lowest, average and highest values."),
                ),
            })
    }
}

impl Timeline {
    /// The side panel: its tabs beside the overview, the tab's page, and
    /// an edge that drags to resize it.
    fn panel(&self, prefs: &UnitPrefs, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let tabs = crate::ui::segmented(
            "log-panel-tabs",
            vec![
                ("Values", PanelTab::Values),
                ("Channels", PanelTab::Channels),
            ],
            self.panel.tab,
            lt,
            move |tab, cx| {
                let _ = this.update(cx, |t, cx| t.set_panel(PanelState { tab, ..t.panel }, cx));
            },
        );
        let page = match self.panel.tab {
            PanelTab::Values => self.values_tab(prefs, lt, cx),
            PanelTab::Channels => self.channels_tab(lt, cx),
        };
        div()
            .relative()
            .w(px(self.panel.width))
            .when(!self.panel_fold.moving(), |p| p.max_w(relative(0.5)))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.panel)
            .child(
                // Laid over the panel, so its list's length never sizes
                // the panel (and the lanes beside it): the list scrolls.
                v_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(
                        h_flex()
                            .h(px(STRIP_H))
                            .flex_shrink_0()
                            .px(px(16.))
                            .border_b_1()
                            .border_color(colors.border)
                            .child(tabs),
                    )
                    .child(
                        div()
                            .id("log-panel-page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(page),
                    ),
            )
            .child(
                // The edge: drag to resize.
                div()
                    .id("log-panel-edge")
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(5.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .hover(|s| s.bg(colors.accent.opacity(0.4)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.press = Some(Press::Panel {
                                x: e.position.x,
                                width: this.panel.width,
                            });
                        }),
                    ),
            )
    }

    /// The Channels tab: the lanes and what's in them, then every channel
    /// of the log (narrowed by the search), each with buttons to put it in
    /// a lane or a new one.
    fn channels_tab(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let query = self
            .search
            .as_ref()
            .map_or_else(String::new, |s| s.read(cx).value().to_string());
        let all = matching_channels(&self.channels, &query);
        let count = all.len();
        let heading = |title: String| {
            div()
                .px(px(16.))
                .pt(px(14.))
                .pb(px(6.))
                .text_size(lt.text(text::ROW))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title)
        };
        let swatch = |color: Option<Hsla>| {
            div()
                .flex_shrink_0()
                .w(px(10.))
                .h(px(3.))
                .rounded(px(2.))
                .when_some(color, |d, c| d.bg(c))
        };
        // Each lane, with a remove button per channel.
        let lanes = self.lanes.iter().enumerate().map(|(i, lane)| {
            v_flex()
                .px(px(16.))
                .pb(px(6.))
                .child(
                    div()
                        .h(px(22.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(format!("Lane {}", i + 1)),
                )
                .children(lane.iter().enumerate().map(|(j, s)| {
                    h_flex()
                        .h(px(26.))
                        .gap(px(8.))
                        .text_size(lt.text(text::CONTROL))
                        .child(swatch(Some(s.color)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(s.channel.label.clone()),
                        )
                        .child(
                            icon_path_button(
                                ElementId::from(("lane-remove", i * 16 + j)),
                                icon::CLOSE,
                                "Take it out of the lane",
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(i, j, cx))),
                        )
                }))
        });
        // A channel's colour if it is in a lane.
        let color_of = |name: &str| {
            self.lanes
                .iter()
                .flatten()
                .find(|s| s.channel.name == name)
                .map(|s| s.color)
        };
        let lane_button = |id: ElementId, label: String, tip: String, enabled: bool| {
            div()
                .id(id)
                .flex_shrink_0()
                .min_w(px(22.))
                .h(px(22.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(colors.border)
                .text_size(lt.text(text::SMALL))
                .font_family(text::NUM_FONT)
                .when(enabled, |b| {
                    b.cursor_pointer()
                        .text_color(colors.text)
                        .hover(|s| s.bg(colors.accent_tint).border_color(colors.accent))
                })
                .when(!enabled, |b| b.text_color(colors.faint).opacity(0.5))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(label)
        };
        let rows = all.into_iter().take(PICK_LISTED).enumerate().map(|(r, c)| {
            let in_lane: Vec<bool> = self
                .lanes
                .iter()
                .map(|l| l.iter().any(|s| s.channel.name == c.name))
                .collect();
            h_flex()
                .id(("channel-row", r))
                .group("channel-row")
                .relative()
                .h(px(28.))
                .px(px(16.))
                .gap(px(8.))
                .hover(|s| s.bg(colors.raised))
                .text_size(lt.text(text::CONTROL))
                .child(swatch(color_of(&c.name)))
                .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(c.unit.clone()),
                )
                .child(
                    // Over the row's end, only while pointed at: the
                    // names keep the whole width.
                    h_flex()
                        .absolute()
                        .right(px(12.))
                        .top_0()
                        .bottom_0()
                        .pl(px(8.))
                        .items_center()
                        .gap(px(4.))
                        .bg(colors.raised)
                        .invisible()
                        .group_hover("channel-row", |s| s.visible())
                        .children(self.lanes.iter().enumerate().map(|(i, lane)| {
                            let enabled = !in_lane[i] && lane.len() < LANE_MOST;
                            let tip = if in_lane[i] {
                                format!("Already in lane {}", i + 1)
                            } else if lane.len() >= LANE_MOST {
                                format!("Lane {} is full", i + 1)
                            } else {
                                format!("Add to lane {}", i + 1)
                            };
                            let channel = c.clone();
                            lane_button(
                                ElementId::from(("to-lane", r * 64 + i)),
                                (i + 1).to_string(),
                                tip,
                                enabled,
                            )
                            .when(enabled, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    this.place(Slot::Add(i), &channel, cx)
                                }))
                            })
                        }))
                        .child({
                            let channel = c.clone();
                            lane_button(
                                ElementId::from(("to-new-lane", r)),
                                "+".into(),
                                "Put it in a new lane".into(),
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.place(Slot::NewLane, &channel, cx),
                            ))
                        }),
                )
        });
        v_flex()
            .pb(px(12.))
            .children(self.search.as_ref().map(|s| {
                div()
                    .px(px(16.))
                    .pt(px(14.))
                    .child(crate::ui::search_field(s, lt))
            }))
            .child(heading("Lanes".into()))
            .children(lanes)
            .child(
                div()
                    .mx(px(16.))
                    .mt(px(6.))
                    .border_t_1()
                    .border_color(colors.border),
            )
            .child(heading(format!("All channels · {count}")))
            .child(
                div()
                    .px(px(16.))
                    .pb(px(6.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("Point at a channel: its numbers put it in that lane, + in a new one."),
            )
            .children(rows)
            .when(count > PICK_LISTED, |c| {
                c.child(
                    div()
                        .px(px(16.))
                        .pt(px(6.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(format!(
                            "{} more: type to narrow them down.",
                            count - PICK_LISTED
                        )),
                )
            })
            .when(count == 0, |c| {
                c.child(
                    div()
                        .px(px(16.))
                        .text_color(colors.muted)
                        .child("No channel in this log matches."),
                )
            })
    }
}

impl Focusable for Timeline {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Timeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.publish_cursor(cx);
        if !self.focused {
            self.focused = true;
            window.focus(&self.focus, cx);
        }
        if self.search.is_none() {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
            // Typing re-lists the picker (it renders from this view).
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            self.search = Some(search);
        }
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let prefs = Units::get(cx);
        let page = v_flex()
            .key_context("LogTimeline")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .bg(colors.bg)
            .child(self.toolbar(&lt, cx));
        if let Some(e) = &self.error {
            return page.child(
                div()
                    .p(px(20.))
                    .child(note(format!("Couldn't open this log: {e}"), &lt)),
            );
        }
        if !self.loaded {
            return page.child(
                div()
                    .p(px(20.))
                    .text_color(colors.muted)
                    .child("Reading the log…"),
            );
        }
        if self.lens != Lens::Timeline {
            return page.child(self.lens_page(&lt, window, cx));
        }
        // A cell's visits and the log's events: their own row, so a
        // narrow pane keeps the bar.
        let (visits, events) = (self.visits_chip(&lt, cx), self.events_bar(&lt, cx));
        let comparing = self.compare_row(&lt, cx);
        let page = page.when(comparing.is_some(), |page| {
            page.child(
                h_flex()
                    .flex_shrink_0()
                    .min_h(px(42.))
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(colors.border)
                    .children(comparing),
            )
        });
        let page = page.when(visits.is_some() || events.is_some(), |page| {
            page.child(
                h_flex()
                    .flex_shrink_0()
                    .min_h(px(42.))
                    .px(px(12.))
                    .py(px(6.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(colors.border)
                    .children(visits)
                    .children(events.map(|e| div().flex_1().min_w_0().child(e))),
            )
        });
        if self.lanes.is_empty() {
            return page.child(div().p(px(20.)).child(note(
                "None of the channels the timeline shows by default (RPM, MAP, AFR, advance, TPS) are in this log.",
                &lt,
            )));
        }
        let lanes: Vec<_> = self
            .lanes
            .iter()
            .enumerate()
            .map(|(i, l)| self.lane(i, l, &prefs, &lt, cx).into_any_element())
            .collect();
        // The overview, lanes and time axis on the left, the panel the
        // whole height beside them.
        page.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.overview_strip(&lt, cx))
                        .child(
                            v_flex()
                                .id("log-lanes")
                                .flex_1()
                                .min_h_0()
                                .cursor_crosshair()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, e: &MouseDownEvent, window, cx| {
                                        this.press_lanes(e, window, cx)
                                    }),
                                )
                                .on_scroll(
                                    cx.listener(|this, e: &ScrollEvent, _, cx| this.wheel(e, cx)),
                                )
                                .children(lanes),
                        )
                        .child(self.time_axis(&lt)),
                )
                .when(self.panel_fold.shown(self.panel.open), |row| {
                    row.child(self.panel_fold.wrap(
                        "log-panel-reveal",
                        self.panel.width,
                        self.panel(&prefs, &lt, cx),
                    ))
                }),
        )
        // Drags carry on outside the strip they started in.
        .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| this.drag(e, cx)))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, e: &MouseUpEvent, _, cx| this.release(e, cx)),
        )
    }
}

/// The picker's rows: the search box, "Remove" for a channel already in a
/// lane, then the log's channels matching what's typed.
fn picker_rows(
    timeline: &WeakEntity<Timeline>,
    search: Option<&Entity<InputState>>,
    slot: Slot,
    lt: &Lt,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let colors = lt.colors;
    let Some(t) = timeline.upgrade() else {
        return div().into_any_element();
    };
    let query = search.map_or_else(String::new, |s| s.read(cx).value().to_string());
    let (matches, count, current) = {
        let t = t.read(cx);
        let all = matching_channels(&t.channels, &query);
        let count = all.len();
        let listed: Vec<LogChannel> = all.into_iter().take(PICK_LISTED).cloned().collect();
        let current = match slot {
            Slot::Replace(lane, j) => t
                .lanes
                .get(lane)
                .and_then(|l| l.get(j))
                .map(|s| s.channel.name.clone()),
            _ => None,
        };
        (listed, count, current)
    };
    let popover = cx.entity();
    let row = |id: ElementId| {
        h_flex()
            .id(id)
            .h(px(28.))
            .px(px(8.))
            .gap(px(8.))
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|s| s.bg(colors.raised))
    };
    v_flex()
        .w(px(300.))
        .gap(px(6.))
        .text_size(lt.text(text::CONTROL))
        .children(search.map(|s| crate::ui::search_field(s, lt)))
        .when_some(slot_lane_channel(slot), |c, (lane, j)| {
            let (t, popover) = (timeline.clone(), popover.clone());
            c.child(
                row(ElementId::from("pick-remove"))
                    .text_color(colors.danger)
                    .child("Remove from this lane")
                    .on_click(move |_, window, cx| {
                        let _ = t.update(cx, |t, cx| t.remove(lane, j, cx));
                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                    }),
            )
        })
        .child(
            v_flex()
                .id("pick-rows")
                .max_h(px(320.))
                .overflow_y_scrollbar()
                .children(matches.into_iter().enumerate().map(|(i, c)| {
                    let (t, popover) = (timeline.clone(), popover.clone());
                    let is_current = current.as_deref() == Some(c.name.as_str());
                    row(ElementId::from(("pick-row", i)))
                        .when(is_current, |r| r.bg(colors.accent_tint))
                        .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .child(c.unit.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let _ = t.update(cx, |t, cx| t.place(slot, &c, cx));
                            popover.update(cx, |p, cx| p.dismiss(window, cx));
                        })
                })),
        )
        .when(count > PICK_LISTED, |c| {
            c.child(
                div()
                    .px(px(8.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(format!(
                        "{} more: type to narrow them down.",
                        count - PICK_LISTED
                    )),
            )
        })
        .when(count == 0, |c| {
            c.child(
                div()
                    .px(px(8.))
                    .text_color(colors.muted)
                    .child("No channel in this log matches."),
            )
        })
        .into_any_element()
}

/// The lane and index a slot replaces, if it does.
fn slot_lane_channel(slot: Slot) -> Option<(usize, usize)> {
    match slot {
        Slot::Replace(lane, j) => Some((lane, j)),
        _ => None,
    }
}

/// A channel's whole-log range as round axis ends.
fn axis_range_of(r: (f64, f64)) -> (f64, f64) {
    axis_range(r.0, r.1)
}

/// An axis end: "7000", "12.5", "0.25", without a needless ".0".
fn axis_label(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else if (rounded * 10.0).fract() == 0.0 {
        format!("{rounded:.1}")
    } else {
        format!("{rounded:.2}")
    }
}

/// A line through `points`.
fn stroke(
    window: &mut Window,
    points: impl Iterator<Item = Point<Pixels>>,
    width: f32,
    color: Hsla,
) {
    let mut path = PathBuilder::stroke(px(width));
    let mut any = false;
    for (i, p) in points.enumerate() {
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
            any = true;
        }
    }
    if any {
        if let Ok(p) = path.build() {
            window.paint_path(p, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::axis_label;

    #[test]
    fn axis_ends_read_without_needless_decimals() {
        assert_eq!(axis_label(7000.0), "7000");
        assert_eq!(axis_label(12.5), "12.5");
        assert_eq!(axis_label(0.25), "0.25");
        assert_eq!(axis_label(-15.0), "-15");
    }
}
