//! The main window: title bar, sidebar (the INI's menus), tabs, status bar.
//! Laid out after the canvas's main screen (`Main.dc.html`).

#[cfg(debug_assertions)]
mod debug;
pub(crate) mod hints;
mod popouts;
mod views;

use views::TabViews;

use gpui_kit::component::scroll::ScrollableElement as _;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, Redo, Undo};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::{tree, TreeEvent, TreeItem, TreeState};
use gpui_kit::component::{h_flex, v_flex, Icon, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::channels::ChannelInfo;
use libretune_backend::ini_meta::GaugeInfo;
use libretune_backend::types::{ConnectionStatus, CurrentProjectInfo, SignatureMatchType};
use libretune_backend::update_install::ReadyUpdate;
use libretune_core::protocol::ConnectionState;

use self::hints::Spot;
use crate::afr_cal_view::AfrCalView;
use crate::app_menus::{
    About, AddCheckpoint, AddMarker, CloseProject, CloseTab, CloseWindow, CommandPalette, Connect,
    Disconnect, ExportTune, FocusNextPane, FocusPreviousPane, ImportTsProject, InstallUpdate,
    KeyboardShortcuts, LoadTune, MergePanes, Minimize, MoveTabLeft, MoveTabRight,
    MoveTabToNextPane, MoveTabToPreviousPane, NewProject, NewTab, NextTab, OpenProject,
    OpenSettings, OpenTool, PreviousTab, Quit, ReopenClosedTab, SearchIniOnline, SearchSidebar,
    ShowHistory, SidebarOnLeft, SidebarOnRight, SplitDown, SplitRight, StartHere, StopLogging,
    ToggleAssistant, ToggleFullScreen, ToggleLogging, ToggleSidebar, TourWindow, UserManual, Zoom,
};
use crate::assets::icon;
use crate::bridge::{BackendHandle, UiEvent, UiEvents};
use crate::connect::{ConnectRequest, LinkPrefs, Via};
use crate::curve_view::{CurveEvent, CurveView};
use crate::dash::DashView;
use crate::dialog_view::{DialogEvent, DialogView};
use crate::help_view::HelpView;
use crate::ini_mismatch::Choice;
use crate::layout::{
    clamp_sidebar, title_fit, Layout, OpenFolders, SavedWindow, Side, WindowState, SIDEBAR_DEFAULT,
};
use crate::leaving::{self, Answer, Busy, Question, TuneState};
use crate::look::{AppData, Lt};
use crate::menu_tree::{self, Kind, Node};
use crate::new_tab::{NewTabView, Pick};
use crate::notify::{self, Kind as Toast};
use crate::palette::{Palette, PaletteEvent};
use crate::panes::{self, drop_zone, Axis, Edge, PaneId, Panes, Zone};
use crate::readouts::{
    channel_label, channel_units, logging_dot_lit, logging_label, shown, RateMeter,
};
use crate::settings_model::Section;
use crate::settings_view::SettingsView;
use crate::table_view::{TableEvent, TableView};
use crate::tabs::{Content, Tab, Tabs};
use crate::temp_cal_view::TempCalView;
use crate::theme::text;
use crate::tps_view::{TpsEvent, TpsView};
use crate::ui::motion::{self, fade_in, sliding, Axis as MotionAxis};
use crate::ui::{
    bar_button, bar_separator, button, dot, menu_heading, menu_item, menu_row, menu_row_keyed,
    note, page_heading, pill, primary_button,
};
use crate::units::Units;
use crate::welcome::{WelcomeEvent, WelcomeView};
use libretune_backend::search_index::{FindKind, Findable};

/// Realtime stream interval asked of the backend, in milliseconds.
const STREAM_INTERVAL_MS: u64 = 50;
const TITLE_BAR_HEIGHT: f32 = 52.0;
const TREE_INDENT: f32 = 20.0;

/// Where macOS draws the traffic lights in the 52 px title bar.
pub fn traffic_lights() -> Point<Pixels> {
    point(px(16.), px((TITLE_BAR_HEIGHT - 16.) / 2.))
}

pub struct Workspace {
    backend: BackendHandle,
    /// Bumped whenever the INI library changes, so open lists reload.
    definitions_changes: u64,
    focus: FocusHandle,
    /// The Settings view, while it's open: it takes the place of the
    /// sidebar and the panes.
    settings: Option<Entity<SettingsView>>,
    /// The page every new tab shows (one search, shared: one is focused at
    /// a time). Made with the first new tab, dropped with the last.
    new_tab: Option<Entity<NewTabView>>,
    /// A save of the Log tabs is on its way (`log_tabs_changed`).
    log_tabs_pending: bool,
    /// How the project's views were left (read when it opens), and what
    /// was written last (to write only what changed).
    view_states: crate::view_state::ViewStates,
    view_states_written: String,
    /// A Settings or new-tab view being made (they need the window).
    settings_coming: bool,
    new_tab_coming: bool,
    /// What was opened lately in this project, newest first, for a new tab.
    recent: Vec<(Content, String)>,
    status: Option<ConnectionStatus>,
    /// The INI front page's gauges, in order.
    gauges: Vec<GaugeInfo>,
    /// The status bar's channels (also the readouts when the INI has no front page).
    channels: Vec<String>,
    channel_info: Vec<ChannelInfo>,
    values: HashMap<String, f64>,
    rate: RateMeter,
    /// The window's regions as views of their own, so that live data only
    /// redraws what shows it. See [`Region`].
    regions: Regions,
    /// Whether data was arriving at the last check.
    was_live: bool,
    error: Option<String>,
    nodes: Vec<Node>,
    /// The words inside each INI item, for the sidebar's search (from
    /// `findables`).
    search_index: HashMap<String, Vec<String>>,
    /// Everything in the INI a search can go to (the backend's
    /// `search_index`), read again each time the palette opens.
    findables: Vec<Findable>,
    /// The windows of tabs popped out of the panes (#424).
    popouts: popouts::PopOuts,
    /// Saves the layout once a pop-out has stayed put a moment.
    popout_save: Option<Task<()>>,
    /// The command palette (⌘K), made when first opened; shown while
    /// `palette_open`.
    palette: Option<Entity<Palette>>,
    palette_open: bool,
    _palette_events: Option<Subscription>,
    /// Where the focus was before the palette took it.
    palette_return: Option<FocusHandle>,
    /// What the palette picked lately (its keys), latest first; kept with
    /// the project's view state.
    palette_recent: Vec<String>,
    /// The table and curve tabs at the front of their panes, by kind,
    /// target and copy: one coming to the front reads its values again.
    in_front: HashSet<(Kind, String, u32)>,
    /// The views behind the open tables, curves, dialogs, help topics and
    /// tools, kept while their tabs are open.
    views: TabViews,
    /// The dashboard tab's view.
    dash: Entity<DashView>,
    /// The sidebar's current search result.
    found: menu_tree::Found,
    tree: Entity<TreeState>,
    /// The sidebar tree's scroll offset, kept (its list's handle).
    sidebar_scroll: crate::view_state::KeptScroll,
    filter: Entity<InputState>,
    /// Folders open (the default) or closed, for the expand/collapse-all button.
    /// What the app is busy with ("Initializing LibreTune…"), and since
    /// when: the loading overlay shows it.
    busy: Option<(SharedString, Instant)>,
    /// The sidebar's open or close in progress: (opening, which one).
    sidebar_motion: Option<(bool, u64)>,
    sidebar_run: u64,
    /// Sidebar rows coming in or going out as folders open or close.
    tree_motion: Option<TreeMotion>,
    tree_run: u64,
    /// Data logging: (recording, how long in ms), from `poll_logging`.
    logging: Option<(bool, u64)>,
    /// The tabs busy out of sight (see `tab_busy`), as last drawn.
    busy_tabs: Vec<(PaneId, usize)>,
    /// Open sidebar folders (saved per project).
    open_folders: BTreeSet<String>,
    /// A layout save waiting for the window to stop moving.
    layout_save: Option<Task<()>>,
    /// The editor area: tabs in one or more tiled panes.
    panes: Panes,
    /// Whose pane layout this is (saved per project); set once loaded.
    project_key: Option<String>,
    /// The Connect wizard, while it's open.
    finding_ecu: Option<WeakEntity<crate::connect_wizard::ConnectWizard>>,
    /// The hints over the window (Show me where, the tour).
    hints: Option<hints::Showing>,
    /// How far the project is on its way to a tuned engine (Start Here).
    guide: Option<libretune_backend::guide::Guide>,
    /// The open project; `None` for the demo ECU or with nothing open.
    project: Option<CurrentProjectInfo>,
    /// The projects folder's projects, latest first: the title bar's
    /// switcher lists them.
    projects: Vec<libretune_backend::project_listing::ProjectInfoResponse>,
    /// The tune holds the ECU's values. A project made without a tune file
    /// has none until the ECU's tune is read or one is loaded, and its
    /// tables, curves and dialogs say so instead of showing made-up values.
    tune_has_values: bool,
    /// Watches the project's serial port: auto-connect, and a lost link.
    watch: crate::auto_connect::Watch,
    /// The serial port of the connected ECU (not over TCP).
    serial_port: Option<String>,
    /// The project was last connected over TCP (it doesn't auto-connect).
    over_tcp: bool,
    /// Whether the definition has a Celsius/Fahrenheit switch, and how it
    /// was read.
    temperature: Option<libretune_backend::temperature_units::UnitsStatus>,
    /// The temperature question is open: nothing connects meanwhile.
    asking_units: bool,
    /// The last autosave error shown, so it isn't repeated.
    autosave_failed: Option<String>,
    /// Whether the tune's change history can undo / redo (the title bar's
    /// buttons and the Edit menu).
    undo_state: (bool, bool),
    /// Changes to some settings can't be undone until an ECU was read.
    undo_incomplete: bool,
    /// Connect like this once the project being opened has loaded (a
    /// project the New Project wizard just made for a detected ECU).
    then_connect: Option<(ConnectRequest, LinkPrefs)>,
    /// That connect's project is new: it takes the ECU's tune unasked.
    take_ecu_tune: bool,
    /// The link's traffic, once a second while connected.
    metrics: Option<libretune_backend::metrics::ConnectionMetrics>,
    /// The welcome screen, while nothing is open.
    welcome: Option<(Entity<WelcomeView>, Subscription)>,
    /// A connect under way, and how far its tune read has got.
    link: Link,
    /// The last tune read left pages out: (read, of).
    partial_sync: Option<(u8, u8)>,
    /// The loaded INI's capabilities (the Tools menu follows them and the
    /// connection).
    caps: Option<libretune_core::ini::IniCapabilities>,
    /// The last connect's request, for connecting again after a firmware
    /// update.
    last_connect: Option<(ConnectRequest, Option<LinkPrefs>)>,
    /// Each pane's tab-strip scroll, and the (active tab, tab count) it last
    /// scrolled into view for.
    tab_scroll: HashMap<PaneId, ScrollHandle>,
    tab_scrolled_to: HashMap<PaneId, (usize, usize)>,
    /// Where a dragged tab would land if dropped on a pane now.
    drop_target: Option<(PaneId, Zone)>,
    /// The split (by its path from the root) whose divider is being dragged,
    /// and every split's bounds from the last frame, to turn the pointer
    /// into a ratio.
    resizing_split: Option<(Vec<bool>, Axis)>,
    split_bounds: Rc<RefCell<HashMap<Vec<bool>, Bounds<Pixels>>>>,
    layout: Layout,
    /// The sidebar's edge is being dragged.
    resizing: bool,
    /// The AI assistant's panel (drawn while `layout.assistant_open`).
    assistant: Entity<crate::assistant::Assistant>,
    /// The project the assistant keeps its chats in, as last told.
    assistant_project: Option<String>,
    /// A drag on the assistant panel's edge.
    assistant_drag: Option<crate::ui::SideDrag>,
    /// The cells the assistant's review proposes: (table, x, y, decision).
    assistant_marks: Vec<(String, usize, usize, Option<bool>)>,
    window: AnyWindowHandle,
    /// A quit is being checked or asked about; `leave_confirmed` lets the
    /// window close once it's settled.
    leaving: bool,
    leave_confirmed: bool,
    /// A burn is under way.
    burning: bool,
    /// Changes written to the ECU since the last burn: they go at
    /// key-off unless burned. The Burn button fills with the accent.
    unburned: bool,
    menu_bar: Option<Entity<gpui_kit::component::menu::AppMenuBar>>,
}

/// What the backend gives us once the ECU is up.
struct Loaded {
    project: Option<CurrentProjectInfo>,
    status: ConnectionStatus,
    gauges: Vec<GaugeInfo>,
    channels: Vec<String>,
    channel_info: Vec<ChannelInfo>,
    menus: Vec<libretune_core::ini::Menu>,
    caps: libretune_core::ini::IniCapabilities,
    curves: HashSet<String>,
    /// Everything a search can go to.
    findables: Vec<Findable>,
    /// The tune holds the ECU's values (see [`Workspace::tune_has_values`]).
    has_values: bool,
}

impl Workspace {
    pub fn new(
        backend: BackendHandle,
        events: UiEvents,
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Follow the system's night/day when the look says so.
        cx.observe_window_appearance(window, |_, window, cx| {
            let look = Lt::get(cx).look.clone();
            crate::look::apply(look, window.appearance(), cx);
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
        cx.subscribe_in(
            &filter,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.refresh_tree(cx),
                InputEvent::PressEnter { .. } => this.open_first_result(cx),
                _ => {}
            },
        )
        .detach();
        // Remember where the window is, to open it there next time.
        cx.observe_window_bounds(window, |this, window, cx| this.window_moved(window, cx))
            .detach();
        let tree = cx.new(|cx| TreeState::new(cx));
        let sidebar_scroll = crate::view_state::KeptScroll::on(
            tree.read(cx).scroll_handle().0.borrow().base_handle.clone(),
        );
        cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
            this.folder_toggled(event, cx)
        })
        .detach();
        Self::listen(events, cx);
        Self::tick(cx);
        Self::poll_logging(backend.clone(), cx);
        Self::keep_guide_fresh(cx);
        Self::poll_ports(backend.clone(), cx);
        Self::keep_online_listing_fresh(backend.clone(), cx);
        Self::keep_view_states_saved(cx);
        Self::autosave(backend.clone(), cx);
        crate::table_prefs::load(&backend, cx);
        crate::log_prefs::load(&backend, cx);
        // "Install updates automatically": fetch a newer version once both
        // it and the setting are known, whichever comes last.
        cx.observe_global::<crate::about::Updates>(Self::update_by_itself)
            .detach();
        cx.observe_global::<crate::about::Auto>(Self::update_by_itself)
            .detach();
        crate::about::load_auto(&backend, cx);
        Self::start(backend.clone(), layout.demo, cx);
        // The assistant comes back in its own window if it was left there.
        if layout.assistant_popped {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |w, cx| w.sync_assistant_window(cx));
            });
        }
        // The close button asks first, like Quit (#425).
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |w, cx| {
                if !w.leave_confirmed {
                    w.request_leave(cx);
                }
                w.leave_confirmed
            })
            .unwrap_or(true)
        });
        let dash = cx.new(|cx| DashView::new(backend.clone(), cx));
        let assistant = {
            let (backend, me) = (backend.clone(), cx.entity().downgrade());
            cx.new(|cx| crate::assistant::Assistant::new(backend, me, window, cx))
        };
        Self {
            assistant,
            assistant_project: None,
            assistant_drag: None,
            assistant_marks: Vec::new(),
            backend,
            definitions_changes: 0,
            focus,
            dash,
            settings: None,
            new_tab: None,
            recent: Vec::new(),
            status: None,
            gauges: Vec::new(),
            channels: Vec::new(),
            channel_info: Vec::new(),
            values: HashMap::new(),
            rate: RateMeter::default(),
            regions: Regions::new(cx),
            was_live: false,
            error: None,
            nodes: Vec::new(),
            search_index: HashMap::new(),
            findables: Vec::new(),
            popouts: Default::default(),
            popout_save: None,
            palette: None,
            palette_open: false,
            _palette_events: None,
            palette_return: None,
            palette_recent: Vec::new(),
            views: TabViews::default(),
            in_front: HashSet::new(),
            found: menu_tree::Found::default(),
            tree,
            filter,
            open_folders: BTreeSet::new(),
            logging: None,
            busy_tabs: Vec::new(),
            busy: Some(("Initializing LibreTune…".into(), Instant::now())),
            sidebar_motion: None,
            sidebar_run: 0,
            tree_motion: None,
            tree_run: 0,
            layout_save: None,
            panes: Panes::default(),
            sidebar_scroll,
            view_states: Default::default(),
            view_states_written: String::new(),
            settings_coming: false,
            new_tab_coming: false,
            log_tabs_pending: false,
            project_key: None,
            hints: None,
            finding_ecu: None,
            guide: None,
            project: None,
            watch: Default::default(),
            serial_port: None,
            over_tcp: false,
            temperature: None,
            asking_units: false,
            autosave_failed: None,
            undo_state: (false, false),
            undo_incomplete: false,
            projects: Vec::new(),
            tune_has_values: true,
            then_connect: None,
            take_ecu_tune: false,
            metrics: None,
            welcome: None,
            link: Link::Idle,
            partial_sync: None,
            caps: None,
            last_connect: None,
            tab_scroll: HashMap::new(),
            tab_scrolled_to: HashMap::new(),
            drop_target: None,
            resizing_split: None,
            split_bounds: Rc::default(),
            layout,
            resizing: false,
            window: window.window_handle(),
            leaving: false,
            burning: false,
            unburned: false,
            leave_confirmed: false,
            menu_bar: crate::keys::menu_bar(cx),
        }
    }

    /// Apply backend events to this view until the backend goes away.
    fn listen(mut events: UiEvents, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |this, cx| this.on_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Redraw twice a second, so the rate and the connection state drop
    /// when updates stop arriving. (Not every frame: that rebuilt the whole
    /// window 120 times a second for nothing.)
    fn tick(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            if this
                .update(cx, |w, cx| {
                    w.regions.live(cx);
                    w.live_changed(cx);
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
    }

    /// Data starting or stopping changes more than the live readouts (the
    /// title bar's connection dot): redraw everything when it does.
    fn live_changed(&mut self, cx: &mut Context<Self>) {
        let live = self.rate.per_second(Instant::now()) > 0;
        if live != self.was_live {
            self.was_live = live;
            cx.notify();
        }
    }

    /// What a tab is doing out of sight, for the badge on it (its tooltip
    /// says what); `None` while it's idle. A recording shows on the first
    /// Log tab.
    pub(super) fn tab_busy(&self, tab: &Tab, cx: &App) -> Option<&'static str> {
        self.tab_work(tab, cx).map(Busy::badge)
    }

    /// The work going on in a tab.
    fn tab_work(&self, tab: &Tab, cx: &App) -> Option<Busy> {
        match &tab.content {
            Content::Tool { id } if id == views::AUTOTUNE_TAB => self
                .views
                .autotune
                .as_ref()
                .filter(|v| v.read(cx).running())
                .map(|_| Busy::AutoTune),
            Content::Tool { id } if id == views::DELAY_TAB => self
                .views
                .delay
                .as_ref()
                .filter(|v| v.read(cx).running())
                .map(|_| Busy::DelayTest),
            Content::Tool { id } if id == views::TRIGGER_TAB => self
                .views
                .trigger
                .as_ref()
                .filter(|v| v.read(cx).capturing())
                .map(|_| Busy::Capturing),
            Content::Tool { id } if id == views::CAN_TAB => self
                .views
                .can
                .as_ref()
                .filter(|v| v.read(cx).listening())
                .map(|_| Busy::Listening),
            Content::Log if self.recording() && self.views.logs.keys().min() == Some(&tab.copy) => {
                Some(Busy::Recording)
            }
            _ => None,
        }
    }

    fn recording(&self) -> bool {
        self.logging.is_some_and(|(recording, _)| recording)
    }

    /// Everything going on that quitting would cut short.
    fn work_running(&self, cx: &App) -> Vec<Busy> {
        let mut busy = Vec::new();
        if self.burning {
            busy.push(Busy::Burning);
        }
        let views = &self.views;
        if views
            .autotune
            .as_ref()
            .is_some_and(|v| v.read(cx).running())
        {
            busy.push(Busy::AutoTune);
        }
        if self.recording() {
            busy.push(Busy::Recording);
        }
        if views
            .trigger
            .as_ref()
            .is_some_and(|v| v.read(cx).capturing())
        {
            busy.push(Busy::Capturing);
        }
        if views.can.as_ref().is_some_and(|v| v.read(cx).listening()) {
            busy.push(Busy::Listening);
        }
        if views.delay.as_ref().is_some_and(|v| v.read(cx).running()) {
            busy.push(Busy::DelayTest);
        }
        busy
    }

    /// Stop the work in `busy` (the recording is finished on quit anyway).
    fn stop_work(&mut self, busy: &[Busy], cx: &mut Context<Self>) {
        for work in busy {
            match work {
                Busy::AutoTune => {
                    if let Some(v) = &self.views.autotune {
                        v.update(cx, |v, cx| v.stop(cx));
                    }
                }
                Busy::Capturing => {
                    if let Some(v) = &self.views.trigger {
                        v.update(cx, |v, cx| v.stop(cx));
                    }
                }
                Busy::Listening => {
                    if let Some(v) = &self.views.can {
                        v.update(cx, |v, cx| v.stop(cx));
                    }
                }
                Busy::DelayTest => {
                    if let Some(v) = &self.views.delay {
                        v.update(cx, |v, cx| v.stop(cx));
                    }
                }
                Busy::Recording | Busy::Burning => {}
            }
        }
    }

    /// Close tabs of `pane`: one, or all but one. Work that ends with its
    /// tab (AutoTune watching, a capture, the CAN bus) is asked about
    /// first: Keep Running, or Stop and Close.
    pub(crate) fn close_tabs(&mut self, pane: PaneId, closing: Closing, cx: &mut Context<Self>) {
        let Some(tabs) = self.panes.tabs(pane) else {
            return;
        };
        let going: Vec<&Tab> = match closing {
            Closing::One(i) => tabs.all().get(i).into_iter().collect(),
            Closing::Others(keep) => tabs
                .all()
                .iter()
                .enumerate()
                .filter(|(i, t)| *i != keep && !t.pinned)
                .map(|(_, t)| t)
                .collect(),
        };
        let busy: Vec<Busy> = going
            .iter()
            .filter_map(|t| self.tab_work(t, cx))
            .filter(|b| b.ends_with_tab())
            .collect();
        let close = move |this: &mut Self, cx: &mut Context<Self>| {
            let closed = match closing {
                Closing::One(i) => this.panes.close(pane, i),
                Closing::Others(keep) => this.panes.close_others(pane, keep),
            };
            if closed {
                this.panes_changed(cx);
            }
        };
        let Some(question) = leaving::busy_question(&busy, "Close") else {
            close(self, cx);
            return;
        };
        let window = self.window;
        cx.spawn(async move |this, cx| {
            if ask(window, &question, cx).await == Answer::Quit {
                let _ = this.update(cx, |this, cx| {
                    this.stop_work(&busy, cx);
                    close(this, cx);
                });
            }
        })
        .detach();
    }

    /// Which tabs are busy, to redraw the tab strips (drawn apart from the
    /// views) when that changes.
    pub(super) fn check_busy(&mut self, cx: &mut Context<Self>) {
        let busy: Vec<(PaneId, usize)> = self
            .panes
            .order()
            .into_iter()
            .flat_map(|pane| {
                let tabs = self
                    .panes
                    .tabs(pane)
                    .map(|t| t.all().to_vec())
                    .unwrap_or_default();
                tabs.into_iter()
                    .enumerate()
                    .filter(|(_, t)| self.tab_busy(t, cx).is_some())
                    .map(move |(i, _)| (pane, i))
                    .collect::<Vec<_>>()
            })
            .collect();
        if busy != self.busy_tabs {
            self.busy_tabs = busy;
            self.regions.panes.update(cx, |_, cx| cx.notify());
        }
    }

    /// Whether a data log is recording, and for how long: asked once a
    /// second for the status bar.
    fn poll_logging(backend: BackendHandle, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let logging = backend
                .run(|b| async move { b.get_logging_status().await })
                .await
                .ok()
                .and_then(Result::ok)
                .map(|s| (s.is_recording, s.duration_ms));
            let updated = this.update(cx, |w, cx| {
                if w.logging != logging {
                    w.logging = logging;
                    w.check_busy(cx);
                    cx.notify();
                }
            });
            if updated.is_err() {
                break;
            }
        })
        .detach();
    }

    fn on_event(&mut self, event: UiEvent, cx: &mut Context<Self>) {
        // A new link or tune: the Trigger tab's speed limit and wheel may
        // differ.
        if let UiEvent::Backend(
            libretune_backend::Event::PageLoadingComplete
            | libretune_backend::Event::DemoChanged(_)
            | libretune_backend::Event::TuneLoaded(_),
        ) = &event
        {
            if let Some(trigger) = &self.views.trigger {
                trigger.update(cx, |t, cx| t.link_changed(cx));
            }
        }
        match event {
            UiEvent::Realtime(values) => {
                self.values = values;
                // An open palette shows channels' values.
                if let Some(p) = self.palette.as_ref().filter(|_| self.palette_open) {
                    p.update(cx, |_, cx| cx.notify());
                }
                self.rate.tick(Instant::now());
                // Only what shows live values redraws: the sidebar, tabs
                // and tables are left as they were.
                self.regions.live(cx);
                self.live_changed(cx);
                self.dash.update(cx, |d, cx| d.set_live(&self.values, cx));
                // Tables on screen move their live cell; each redraws
                // only when it moved.
                for table in self.visible_tables() {
                    table.update(cx, |t, cx| t.set_live(&self.values, cx));
                }
                for tab in self.shown_tabs() {
                    if let Some(curve) = self.tab_curve(&tab) {
                        curve.update(cx, |c, cx| c.set_live(&self.values, cx));
                    }
                    if let Some(dialog) = self.tab_dialog(&tab) {
                        dialog.update(cx, |d, cx| d.set_live(&self.values, cx));
                    }
                }
                if let Some((tps, _)) = &self.views.tps {
                    tps.update(cx, |t, cx| t.set_live(&self.values, cx));
                }
                if let Some(trigger) = &self.views.trigger {
                    trigger.update(cx, |t, cx| t.set_live(&self.values, cx));
                }
                if let Some(autotune) = &self.views.autotune {
                    autotune.update(cx, |a, cx| a.set_live(&self.values, cx));
                }
                if let Some(delay) = &self.views.delay {
                    delay.update(cx, |d, cx| d.set_live(&self.values, cx));
                }
                if let Some(guide) = &self.views.guide {
                    guide.update(cx, |g, cx| g.set_live(&self.values, &self.channel_info, cx));
                }
                if let Some((math, _)) = &self.views.math {
                    math.update(cx, |m, cx| m.set_live(&self.values, cx));
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::AgentProgress(progress)) => {
                self.assistant
                    .update(cx, |a, cx| a.on_progress(progress, cx));
                return;
            }
            UiEvent::Backend(libretune_backend::Event::SettingsChanged(key))
                if key.starts_with("ai_") || key == "__batch__" =>
            {
                self.assistant.update(cx, |a, cx| a.read_setup(cx));
                return;
            }
            UiEvent::Backend(libretune_backend::Event::LuaProposed) => {
                self.lua_proposed(cx);
                return;
            }
            UiEvent::Backend(libretune_backend::Event::ToothLogRecords(records)) => {
                if let Some(trigger) = &self.views.trigger {
                    trigger.update(cx, |t, _| t.add_records(records));
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::AfrDelayTestProgress(progress)) => {
                if let Some(delay) = &self.views.delay {
                    delay.update(cx, |d, cx| d.on_progress(progress, cx));
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::FirmwareUpdateLog(line)) => {
                if let Some((f, _)) = &self.views.firmware {
                    f.update(cx, |f, cx| f.add_log(line, cx));
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::SlcanFrame(frame)) => {
                if let Some(can) = &self.views.can {
                    can.update(cx, |c, _| c.add_frame(frame));
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::ConnectionMetrics(m)) => {
                // Once a second: only Settings › Connection shows it.
                self.metrics = Some(m);
                if let Some(settings) = &self.settings {
                    settings.update(cx, |_, cx| cx.notify());
                }
                return;
            }
            UiEvent::Backend(libretune_backend::Event::RealtimeError(message)) => {
                self.error = Some(message)
            }
            UiEvent::Backend(libretune_backend::Event::TuneMismatch(pages)) => {
                #[cfg(debug_assertions)]
                eprintln!("[tune-diff] pages {:?}", pages.diff_pages);
                let _ = pages;
                let backend = self.backend.clone();
                let this = cx.entity().downgrade();
                let w = self.window;
                let labels = menu_tree::target_labels(&self.nodes);
                // A project just made for this ECU has only the definition's
                // defaults: it takes the ECU's tune.
                let new_project = std::mem::take(&mut self.take_ecu_tune);
                // Debug: LIBRETUNE_DEBUG_TUNE_DIFF=ecu|project picks at once.
                let pick = if new_project {
                    Some("ecu".to_string())
                } else if cfg!(debug_assertions) {
                    std::env::var("LIBRETUNE_DEBUG_TUNE_DIFF").ok()
                } else {
                    None
                };
                if let Some(pick) = pick {
                    let ecu = pick == "ecu";
                    cx.spawn(async move |this, cx| {
                        let r = backend
                            .run(move |b| async move {
                                if ecu {
                                    b.use_ecu_tune().await
                                } else {
                                    b.use_project_tune().await
                                }
                            })
                            .await
                            .and_then(|r| r.map_err(String::from));
                        #[cfg(debug_assertions)]
                        eprintln!("[tune-diff] use {pick}: {r:?}");
                        let _ = this.update(cx, |w, cx| match r {
                            Ok(()) => w.tune_diff_settled(ecu, cx),
                            Err(e) => notify::toast(
                                w.window,
                                Toast::Error,
                                format!("Couldn't take the ECU's tune: {e}"),
                                cx,
                            ),
                        });
                    })
                    .detach();
                    return;
                }
                cx.defer(move |cx| {
                    let _ = w.update(cx, |_, window, cx| {
                        crate::tune_diff::open(backend, labels, this, window, cx)
                    });
                });
            }
            UiEvent::Backend(libretune_backend::Event::SyncProgress(p)) => {
                if !p.complete && self.link != Link::Idle {
                    self.link = Link::Syncing(sync_percent(p.bytes_read, p.total_bytes));
                }
            }
            UiEvent::Backend(
                libretune_backend::Event::TuneLoaded(_)
                | libretune_backend::Event::PageLoadingComplete,
            ) => {
                self.reload_all(cx);
                self.refresh_undo(cx);
                self.check_tune_values(cx);
            }
            UiEvent::Backend(libretune_backend::Event::MigrationNeeded(report)) => {
                self.show_migration(report, cx)
            }
            UiEvent::Backend(libretune_backend::Event::LoadAudit(summary)) => {
                self.load_audit(summary.errors, summary.warnings, cx)
            }
            UiEvent::OpenUrl(url) => cx.open_url(&url),
            UiEvent::Backend(_) => {}
        }
        cx.notify();
    }

    /// What the tune's change to another definition means for its values,
    /// once no other dialog is open: the one that picked the definition
    /// closes whatever is on top when it is done.
    fn show_migration(
        &self,
        report: libretune_core::tune::MigrationReport,
        cx: &mut Context<Self>,
    ) {
        let window = self.window;
        cx.spawn(async move |_, cx| loop {
            let waiting = window.update(cx, |_, window, cx| {
                use gpui_kit::component::WindowExt as _;
                if window.has_active_dialog(cx) {
                    return true;
                }
                crate::tune_files::show_migration(report.clone(), window, cx);
                false
            });
            if !matches!(waiting, Ok(true)) {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
        })
        .detach();
    }

    /// At start: the demo again if that's what was open when the app last
    /// quit, else the last project, else the welcome screen.
    fn start(backend: BackendHandle, demo_last: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (last, open_last, repository) = backend
                .run(|b| async move {
                    // The definitions folder: New Project lists it.
                    let repository = b.init_ini_repository().await.err();
                    let settings = b.load_settings();
                    (
                        settings.last_project_path,
                        settings.open_last_project,
                        repository,
                    )
                })
                .await
                .unwrap_or((None, true, None));
            if let Some(e) = repository {
                eprintln!("[start] the definitions folder didn't open: {e}");
            }
            // Settings › General › Open the last project at startup.
            let (demo_last, last) = if open_last {
                (demo_last, last)
            } else {
                (false, None)
            };
            let first = first_opening(debug_start(), demo_last, last);
            let _ = this.update(cx, |this, cx| match first {
                Some(opening) => this.open(opening, cx),
                None => {
                    this.busy = None;
                    this.show_welcome(cx);
                    this.greet_first_start(cx);
                }
            });
        })
        .detach();
    }

    /// Save the open project, then leave it with `then`. If it can't be
    /// saved the user decides, and by default everything stays as it is.
    fn once_saved(
        &mut self,
        without: &'static str,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        let (backend, window) = (self.backend.clone(), self.window);
        cx.spawn(async move |this, cx| {
            let saved = saved_or_given_up(&backend, window, without, cx).await;
            if saved == Saved::GivenUp {
                let _ = backend
                    .run(|b| async move { b.forget_unsaved_changes().await })
                    .await;
            }
            let _ = this.update(cx, |this, cx| {
                this.leaving = false;
                if saved != Saved::Stay {
                    then(this, cx);
                }
            });
        })
        .detach();
    }

    /// Open the demo ECU or a project in place of whatever is open now,
    /// which is saved first. If it fails, the welcome screen says why.
    pub fn open(&mut self, opening: Opening, cx: &mut Context<Self>) {
        self.once_saved(
            "Open Without Saving",
            |this, cx| this.open_now(opening, cx),
            cx,
        );
    }

    fn open_now(&mut self, opening: Opening, cx: &mut Context<Self>) {
        self.clear_session(cx);
        let message = match &opening {
            Opening::Demo => "Starting the demo ECU…",
            Opening::Project(_) => "Opening the project…",
        };
        self.busy = Some((message.into(), Instant::now()));
        if let Some((welcome, _)) = &self.welcome {
            welcome.update(cx, |w, cx| w.set_busy(true, cx));
        }
        let demo = matches!(opening, Opening::Demo);
        let backend = self.backend.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .run(move |b| async move {
                    let opened = async {
                        let project = match opening {
                            Opening::Demo => {
                                b.set_demo_mode(true).await?;
                                b.start_realtime_stream(Some(STREAM_INTERVAL_MS)).await?;
                                None
                            }
                            Opening::Project(path) => {
                                b.set_demo_mode(false).await?;
                                Some(b.open_project(path).await?)
                            }
                        };
                        load_session(&b, project).await
                    }
                    .await;
                    if opened.is_err() {
                        // The project from before is still open in the
                        // backend, and no longer on screen.
                        let _ = b.close_project().await;
                    }
                    opened
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(loaded) => {
                        this.hide_welcome(cx);
                        if this.layout.demo != demo {
                            this.layout.demo = demo;
                            this.save_layout(cx);
                        }
                        this.loaded(loaded, cx);
                    }
                    Err(e) => {
                        let (title, why, details) = if demo {
                            (
                                "Could not start the demo ECU",
                                "LibreTune couldn't start its simulated ECU.".to_string(),
                                Some(e),
                            )
                        } else {
                            let (why, details) = why_not_opened(e);
                            ("Could not open the project", why, details)
                        };
                        notify::error_dialog(this.window, title, why, details, cx);
                        this.show_welcome(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// File › Close Project: back to the welcome screen. The next start
    /// shows it too.
    pub fn close_project(&mut self, cx: &mut Context<Self>) {
        if self.welcome.is_some() || self.busy.is_some() {
            return;
        }
        self.once_saved(
            "Close Without Saving",
            |this, cx| this.close_project_now(cx),
            cx,
        );
    }

    fn close_project_now(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.clear_session(cx);
        if self.layout.demo {
            self.layout.demo = false;
            self.save_layout(cx);
        }
        self.show_welcome(cx);
        cx.spawn(async move |this, cx| {
            let closed = backend
                .run(|b| async move {
                    b.set_demo_mode(false).await?;
                    b.stop_realtime_stream().await?;
                    b.close_project().await?;
                    b.update_setting("last_project_path".into(), String::new())
                        .await
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = closed {
                    notify::toast(
                        this.window,
                        Toast::Error,
                        format!("Couldn't close it: {e}"),
                        cx,
                    );
                }
                if let Some((welcome, _)) = &this.welcome {
                    welcome.update(cx, |w, cx| w.refresh(cx));
                }
            });
        })
        .detach();
    }

    /// File › Open Project…: a project folder from anywhere.
    pub fn open_project_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.into_iter().next() {
                    let path = path.display().to_string();
                    let _ = this.update(cx, |this, cx| this.open(Opening::Project(path), cx));
                }
            }
        })
        .detach();
    }

    /// File › Import TS Project…: pick a folder, see what it holds, import.
    pub fn import_ts_project(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let backend = self.backend.clone();
        cx.defer(move |cx| crate::ts_import::start(backend, this, cx));
    }

    /// File › New Project… (⌘N): the wizard for the ECU that's plugged in,
    /// which opens New Project without an ECU itself when asked.
    pub fn new_project(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let backend = self.backend.clone();
        let handle = self.window;
        cx.spawn(async move |_, cx| {
            let settings = backend.run(|b| async move { b.load_settings() }).await.ok();
            let start = crate::connect::Start {
                project_port: None,
                project_baud: 0,
                last_port: settings.as_ref().and_then(|s| s.last_serial_port.clone()),
                packet_mode: settings
                    .map(|s| s.runtime_packet_mode)
                    .unwrap_or_else(|| "Auto".into()),
                link: LinkPrefs::default(),
            };
            let _ = handle.update(cx, |_, window, cx| {
                crate::new_ecu::open(backend, this, start, window, cx);
            });
        })
        .detach();
    }

    /// Connect with `req` once the project being opened has loaded.
    pub fn connect_once_open(&mut self, req: ConnectRequest, link: LinkPrefs) {
        self.then_connect = Some((req, link));
    }

    /// Help › Start Here: its tab. With nothing open there is no project to
    /// guide: the greeting instead.
    pub fn start_here(&mut self, cx: &mut Context<Self>) {
        if self.guide.is_none() {
            let this = cx.entity().downgrade();
            let _ = self.window.update(cx, |_, window, cx| {
                crate::guide_view::greet(this, window, cx);
            });
            return;
        }
        self.leave_settings_window(cx);
        self.panes.open(views::guide_tab(), "Start Here");
        self.panes_changed(cx);
    }

    /// Nothing is open at this start: greet, until Start Here is finished
    /// or turned off.
    fn greet_first_start(&mut self, cx: &mut Context<Self>) {
        // A greeting would cover what a screenshot run came to see.
        #[cfg(debug_assertions)]
        if crate::screenshot_run() && std::env::var_os("LIBRETUNE_DEBUG_GREET").is_none() {
            return;
        }
        let done = self
            .backend
            .run(|b| async move { b.is_onboarding_completed() });
        cx.spawn(async move |this, cx| {
            if !done.await.unwrap_or(true) {
                let _ = this.update(cx, |w, cx| {
                    if w.guide.is_none() {
                        w.start_here(cx);
                    }
                });
            }
        })
        .detach();
    }

    /// A button of Start Here (or of the greeting).
    pub fn guide_act(&mut self, act: crate::guide_view::Act, cx: &mut Context<Self>) {
        use crate::guide_view::Act;
        match act {
            Act::Demo => self.open(Opening::Demo, cx),
            Act::NewProject => self.new_project(cx),
            Act::OpenProject => self.open_project_folder(cx),
            Act::Connect => self.find_ecu(cx),
            Act::Record => self.toggle_logging(cx),
            Act::OpenLog => self.open_log(cx),
            Act::AutoTune => self.open_tool(views::AUTOTUNE_TAB, cx),
            Act::Burn => self.burn(cx),
            Act::Checkpoint => self.add_checkpoint(cx),
            Act::Manual => self.open_tool(views::MANUAL_TAB, cx),
            Act::Assistant => self.focus_assistant(cx),
            Act::Tool(id) => self.open_tool(id, cx),
            Act::Tour => self.show_tour(cx),
            Act::Show(step) => self.show_step(step, cx),
            Act::Find(words) => {
                let handle = self.window;
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let words = Some(words).filter(|w| !w.is_empty());
                        let _ = this.update(cx, |w, cx| w.toggle_palette(words, window, cx));
                    });
                });
            }
        }
    }

    /// Ask the backend how far the project is on its way to a tuned engine:
    /// Start Here and the status bar's next step.
    pub fn refresh_guide(&mut self, cx: &mut Context<Self>) {
        let guide = self.backend.run(|b| async move { b.guide().await });
        let key = self.project_key.clone();
        cx.spawn(async move |this, cx| {
            let Ok(guide) = guide.await else {
                return;
            };
            let _ = this.update(cx, |w, cx| {
                if w.project_key != key || w.guide == guide {
                    return;
                }
                w.guide = guide.clone();
                if let Some(view) = &w.views.guide {
                    view.update(cx, |v, cx| v.set_guide(guide, cx));
                }
                w.open_guide_once(cx);
                w.regions.status.update(cx, |_, cx| cx.notify());
            });
        })
        .detach();
    }

    /// The first time a project opens, until the guide is finished or
    /// turned off, Start Here opens by itself.
    fn open_guide_once(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if crate::screenshot_run() && std::env::var_os("LIBRETUNE_DEBUG_GREET").is_none() {
            return;
        }
        let Some(g) = &mut self.guide else {
            return;
        };
        if g.hidden || g.shown || g.next().is_none() {
            return;
        }
        g.shown = true;
        let shown = self.backend.run(|b| async move { b.guide_shown().await });
        cx.spawn(async move |_, _| {
            let _ = shown.await;
        })
        .detach();
        self.start_here(cx);
    }

    /// Logs, burns and checkpoints come from all over the app: how far the
    /// project is gets asked every few seconds while anything shows it.
    fn keep_guide_fresh(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let asked = this.update(cx, |w, cx| {
                let shows = w.views.guide.is_some() || w.guide_chip().is_some();
                if shows && w.guide.is_some() {
                    w.refresh_guide(cx);
                }
            });
            if asked.is_err() {
                break;
            }
        })
        .detach();
    }

    /// Nothing is open: the welcome screen.
    fn nothing_open(&self) -> bool {
        self.welcome.is_some()
    }

    /// The next step, for the status bar, while the guide is on.
    /// With its number, and how many there are.
    fn guide_chip(&self) -> Option<(libretune_backend::guide::GuideStep, usize, usize)> {
        let g = self.guide.as_ref().filter(|g| !g.hidden)?;
        let next = g.next()?;
        let at = g.steps.iter().position(|(s, _)| *s == next)?;
        Some((next, at + 1, g.steps.len()))
    }

    /// File › Search for INI Online….
    pub fn search_ini_online(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let backend = self.backend.clone();
        let handle = self.window;
        let project = self.project.is_some();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                crate::online_ini::open(backend, this, project, window, cx);
            });
        });
    }

    /// The project took another definition (outside a connect): a link made
    /// under the old one is closed (its protocol came from it), and what
    /// comes from the definition is read again.
    pub fn definition_switched(&mut self, cx: &mut Context<Self>) {
        let connected = self.ecu_connected();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            if connected {
                let _ = backend
                    .run(|b| async move {
                        let _ = b.stop_realtime_stream().await;
                        b.disconnect_ecu().await
                    })
                    .await;
            }
            let loaded = backend
                .run(|b| async move {
                    let project = b.get_current_project().await?;
                    load_session(&b, project).await
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if connected {
                    this.link_closed(cx);
                    // With auto-connect on, it connects again under the new
                    // definition.
                    this.watch.arm();
                    notify::toast(
                        this.window,
                        Toast::Warning,
                        "Disconnected: connect again to read the ECU with the new definition.",
                        cx,
                    );
                }
                match loaded {
                    Ok(loaded) => this.definition_changed(loaded, cx),
                    Err(e) => notify::toast(this.window, Toast::Error, e, cx),
                }
                this.refresh_status(cx);
            });
        })
        .detach();
    }

    /// ECU › Connect…: the Connect dialog, set up from the project.
    pub fn open_connect(&mut self, cx: &mut Context<Self>) {
        self.open_connect_over(None, cx);
    }

    /// The Connect dialog, at the serial or the TCP page (`None`: as the
    /// project last connected).
    pub fn open_connect_over(&mut self, via: Option<Via>, cx: &mut Context<Self>) {
        self.with_connect_start(cx, move |mut start, backend, this, window, cx| {
            if let Some(via) = via {
                start.link.via = via;
            }
            crate::connect::open(backend, this, start, window, cx);
        });
    }

    /// The Connect wizard: finds the port the ECU is on.
    pub fn find_ecu(&mut self, cx: &mut Context<Self>) {
        self.with_connect_start(cx, |start, backend, this, window, cx| {
            let wizard = crate::connect_wizard::open(backend, this.clone(), start, window, cx);
            let _ = this.update(cx, |w, _| w.finding_ecu = Some(wizard));
        });
    }

    /// Start Here, at the sensor check (the Connect wizard's way on).
    pub fn check_sensors(&mut self, cx: &mut Context<Self>) {
        self.start_here(cx);
        if let Some(view) = &self.views.guide {
            let step = libretune_backend::guide::GuideStep::Sensors;
            view.update(cx, |v, cx| v.show(Some(step), true, cx));
        }
    }

    /// How far the ECU's tune is read, while it is.
    pub fn sync_percent(&self) -> Option<u8> {
        match self.link {
            Link::Syncing(p) => Some(p),
            _ => None,
        }
    }

    /// Open a dialog that connects, with what the project last used; says
    /// why when there's nothing to connect.
    fn with_connect_start(
        &mut self,
        cx: &mut Context<Self>,
        open: impl FnOnce(
                crate::connect::Start,
                BackendHandle,
                WeakEntity<Workspace>,
                &mut Window,
                &mut App,
            ) + 'static,
    ) {
        let w = self.window;
        if self.link != Link::Idle {
            return;
        }
        if self.status.as_ref().is_some_and(|s| s.demo_mode) {
            notify::toast(
                w,
                Toast::Info,
                "The demo ECU is simulated. Open a project to connect to a real ECU.",
                cx,
            );
            return;
        }
        let Some(project) = &self.project else {
            notify::toast(w, Toast::Info, "Open or create a project first.", cx);
            return;
        };
        if self.ecu_connected() {
            notify::toast(w, Toast::Info, "Already connected.", cx);
            return;
        }
        let key = self.project_key.clone().unwrap_or_default();
        let link = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| crate::connect::load_link(dir, &key))
            .unwrap_or_default();
        let (project_port, project_baud) = (
            project.connection.port.clone(),
            project.connection.baud_rate,
        );
        let backend = self.backend.clone();
        let this = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let settings = backend.run(|b| async move { b.load_settings() }).await.ok();
            let start = crate::connect::Start {
                project_port,
                project_baud,
                last_port: settings.as_ref().and_then(|s| s.last_serial_port.clone()),
                packet_mode: settings
                    .map(|s| s.runtime_packet_mode)
                    .unwrap_or_else(|| "Auto".into()),
                link,
            };
            let _ = w.update(cx, |_, window, cx| open(start, backend, this, window, cx));
        })
        .detach();
    }

    /// Connect, check the ECU's signature, read its tune and start the live
    /// data; `done` hears how it went (the Connect dialog closes or says
    /// why). `link` is remembered for the project once connected.
    pub fn connect(
        &mut self,
        req: ConnectRequest,
        link: Option<LinkPrefs>,
        done: ConnectDone,
        cx: &mut Context<Self>,
    ) {
        if self.link != Link::Idle {
            done(Err("A connect is already under way.".into()), cx);
            return;
        }
        self.link = Link::Connecting;
        self.last_connect = Some((req.clone(), link.clone()));
        self.partial_sync = None;
        cx.notify();
        let backend = self.backend.clone();
        let window = self.window;
        let key = self.project_key.clone();
        let started_for = self.project.as_ref().map(|p| p.path.clone());
        let shake = req.clone();
        cx.spawn(async move |this, cx| {
            let r = shake;
            let connected = backend
                .run(move |b| async move {
                    let tcp = r.via == Via::Tcp;
                    b.connect_to_ecu(
                        if tcp { String::new() } else { r.port },
                        r.baud,
                        Some(r.timeout_ms),
                        Some(r.packet_mode),
                        Some(if tcp { "tcp" } else { "serial" }.into()),
                        tcp.then_some(r.host),
                        tcp.then_some(r.tcp_port),
                    )
                    .await
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let result = match connected {
                Err(e) => Err(connect_error(&e)),
                Ok(result) => {
                    // A different ECU: ask before reading its tune.
                    let go = match &result.mismatch_info {
                        Some(m) if m.match_type == SignatureMatchType::Mismatch => {
                            let choice = ask_about_firmware(&backend, window, m.clone(), cx).await;
                            if choice == Choice::Switched {
                                // The link's protocol came from the old
                                // definition: connect again under the new one.
                                let _ = backend
                                    .run(|b| async move { b.disconnect_ecu().await })
                                    .await;
                                let _ = this.update(cx, |this, cx| {
                                    this.link = Link::Idle;
                                    this.reconnect_with_new_definition(req, link, done, cx);
                                });
                                return;
                            }
                            choice == Choice::Continue
                        }
                        Some(m) => {
                            let message = format!(
                                "The ECU's firmware ({}) is close to the project's definition, \
                                 not the same.",
                                m.ecu_signature
                            );
                            let _ = this.update(cx, |this, cx| {
                                notify::toast(this.window, Toast::Warning, message, cx)
                            });
                            true
                        }
                        None => true,
                    };
                    if go {
                        Ok(result.signature)
                    } else {
                        let _ = backend
                            .run(|b| async move { b.disconnect_ecu().await })
                            .await;
                        Err(FIRMWARE_DECLINED.into())
                    }
                }
            };
            let signature = match result {
                Ok(s) => s,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.link = Link::Idle;
                        this.refresh_status(cx);
                        done(Err(e), cx);
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.link = Link::Syncing(0);
                cx.notify();
            });
            let serial = (req.via == Via::Serial).then(|| req.port.clone());
            let r = req;
            let synced = backend
                .run(move |b| async move {
                    let sync = b.sync_ecu_data().await;
                    let project = b.get_current_project().await.ok().flatten();
                    // The port isn't for a project opened meanwhile.
                    let same = project.as_ref().map(|p| &p.path) == started_for.as_ref();
                    if same && r.via == Via::Serial {
                        let _ = b
                            .update_project_connection(Some(r.port.clone()), r.baud)
                            .await;
                        let _ = b.update_setting("last_serial_port".into(), r.port).await;
                    }
                    b.start_realtime_stream(Some(STREAM_INTERVAL_MS)).await?;
                    Ok::<_, libretune_backend::BackendError>((sync.map_err(String::from), project))
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.link = Link::Idle;
                // Another project was opened meanwhile, which ended this
                // connection: nothing here is about that one.
                if this.project_key != key {
                    this.refresh_status(cx);
                    done(Ok(()), cx);
                    return;
                }
                match synced {
                    Ok((sync, project)) => {
                        // Just read: what the ECU runs is what it has burned.
                        this.unburned = false;
                        this.burn_changed(cx);
                        this.over_tcp = serial.is_none();
                        this.serial_port = serial;
                        if let (Some(link), Some(key)) = (&link, &this.project_key) {
                            crate::connect::remember(key, link, cx);
                        }
                        if project.is_some() {
                            this.project = project;
                        }
                        let w = this.window;
                        match sync {
                            Ok(s) if s.pages_failed == 0 => notify::toast(
                                w,
                                Toast::Success,
                                format!("Connected to {signature}"),
                                cx,
                            ),
                            Ok(s) => {
                                this.partial_sync = Some((s.pages_synced, s.total_pages));
                                notify::toast(
                                    w,
                                    Toast::Warning,
                                    format!(
                                        "Connected, but {} of {} tune pages couldn't be read.",
                                        s.pages_failed, s.total_pages
                                    ),
                                    cx,
                                );
                            }
                            Err(e) => notify::toast(
                                w,
                                Toast::Warning,
                                format!("Connected, but the tune couldn't be read: {e}"),
                                cx,
                            ),
                        }
                        this.refresh_status(cx);
                        this.reload_all(cx);
                        done(Ok(()), cx);
                    }
                    Err(e) => {
                        this.refresh_status(cx);
                        done(Err(e), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The project took another definition while connecting: what comes
    /// from the definition (sidebar, channels, Tools) is read again, then
    /// the connect starts over.
    fn reconnect_with_new_definition(
        &mut self,
        req: ConnectRequest,
        link: Option<LinkPrefs>,
        done: ConnectDone,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .run(|b| async move {
                    let project = b.get_current_project().await?;
                    load_session(&b, project).await
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| match loaded {
                Ok(loaded) => {
                    this.definition_changed(loaded, cx);
                    notify::toast(
                        this.window,
                        Toast::Success,
                        "The project now uses the new definition",
                        cx,
                    );
                    this.connect(req, link, done, cx);
                }
                Err(e) => {
                    this.refresh_status(cx);
                    done(Err(e), cx);
                }
            });
        })
        .detach();
    }

    /// Take what a new definition brings, keeping the open tabs (they read
    /// their pages again).
    fn definition_changed(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        if loaded.project.is_some() {
            self.project = loaded.project;
        }
        self.status = Some(loaded.status);
        self.gauges = loaded.gauges;
        self.channels = loaded.channels;
        self.channel_info = loaded.channel_info;
        let channels = self.channel_info.clone();
        self.dash.update(cx, |d, cx| d.set_channels(channels, cx));
        self.nodes = menu_tree::build(&loaded.menus, &loaded.curves);
        self.search_index = libretune_backend::search_index::words_by_target(&loaded.findables);
        self.findables = loaded.findables;
        self.set_tools_menu(&loaded.caps, cx);
        self.caps = Some(loaded.caps);
        self.refresh_tree(cx);
        self.reload_all(cx);
        self.set_title(cx);
        cx.notify();
    }

    /// The tune difference was settled: the open views read the tune again.
    pub fn tune_diff_settled(&mut self, ecu: bool, cx: &mut Context<Self>) {
        if !ecu {
            // Written and burned.
            self.unburned = false;
            self.burn_changed(cx);
        }
        self.reload_all(cx);
        let message = if ecu {
            "The project now has the ECU's tune"
        } else {
            "Wrote the project's tune to the ECU and burned it"
        };
        notify::toast(self.window, Toast::Success, message, cx);
        cx.notify();
    }

    /// ECU › Disconnect: ask about an unburned tune first.
    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        if !self.ecu_connected() || self.link != Link::Idle {
            return;
        }
        let backend = self.backend.clone();
        let window = self.window;
        let unburned = self.unburned;
        cx.spawn(async move |this, cx| {
            if unburned {
                let asked = window.update(cx, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "Burn before disconnecting?",
                        Some(
                            "The ECU runs changes it hasn't saved to its flash. They are lost \
                             when it turns off unless burned.",
                        ),
                        &["Burn and Disconnect", "Disconnect", "Cancel"],
                        cx,
                    )
                });
                let answer = match asked {
                    Ok(a) => a.await.unwrap_or(2),
                    Err(_) => 2,
                };
                if answer == 2 {
                    return;
                }
                if answer == 0 {
                    let burned = backend
                        .run(|b| async move { b.burn_to_ecu(None).await })
                        .await
                        .and_then(|r| r.map_err(String::from));
                    if let Err(e) = burned {
                        let _ = this.update(cx, |this, cx| {
                            notify::error_dialog(
                                this.window,
                                "Burn failed",
                                "The ECU is still connected.",
                                Some(e),
                                cx,
                            )
                        });
                        return;
                    }
                }
            }
            let _ = backend
                .run(|b| async move {
                    let _ = b.stop_realtime_stream().await;
                    b.disconnect_ecu().await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.link_closed(cx);
                // Not again until the ECU is unplugged and plugged back.
                this.watch.disarm();
                notify::toast(this.window, Toast::Info, "Disconnected", cx);
            });
        })
        .detach();
    }

    /// Ask the backend how the connection is, and follow it: the title
    /// bar, the Burn button, the Tools menu.
    fn refresh_status(&mut self, cx: &mut Context<Self>) {
        let status = self
            .backend
            .run(|b| async move { b.get_connection_status().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(status)) = status.await {
                let _ = this.update(cx, |this, cx| {
                    this.status = Some(status);
                    if let Some(caps) = this.caps.clone() {
                        this.set_tools_menu(&caps, cx);
                    }
                    if let Some((f, _)) = &this.views.firmware {
                        let connected = this.ecu_connected();
                        let demo = this.status.as_ref().is_some_and(|s| s.demo_mode);
                        f.update(cx, |f, cx| f.set_link(connected, demo, cx));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Tools › Enter DFU Mode…: ask, then send the INI's DFU command (main's
    /// prompt and its 20 s limit). The ECU restarts into its bootloader and
    /// the link drops.
    fn enter_dfu(&mut self, cx: &mut Context<Self>) {
        let w = self.window;
        if self.status.as_ref().is_some_and(|s| s.demo_mode) {
            notify::toast(
                w,
                Toast::Info,
                "The demo ECU is simulated: it has no DFU mode.",
                cx,
            );
            return;
        }
        if !self.ecu_connected() {
            notify::toast(w, Toast::Info, "Connect to the ECU first.", cx);
            return;
        }
        let Some(name) = self.caps.as_ref().and_then(|c| c.dfu_command_name.clone()) else {
            notify::toast(
                w,
                Toast::Info,
                "This ECU's definition has no DFU command.",
                cx,
            );
            return;
        };
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let asked = w.update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    "Restart the ECU into DFU mode?",
                    Some(
                        "The ECU restarts into its firmware bootloader and the connection \
                         drops. Write new firmware with Tools › Update ECU Firmware…, or \
                         STM32CubeProgrammer or dfu-util.",
                    ),
                    &["Enter DFU Mode", "Cancel"],
                    cx,
                )
            });
            let Ok(answer) = asked else { return };
            if answer.await != Ok(0) {
                return;
            }
            let sent = backend.run(move |b| async move {
                let timeout = std::time::Duration::from_secs(20);
                match tokio::time::timeout(timeout, b.execute_controller_command(name)).await {
                    Ok(r) => r.map_err(|e| e.to_string()),
                    Err(_) => Err("the ECU didn't answer in 20 s".to_string()),
                }
            });
            let result = sent.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => notify::toast(
                        w,
                        Toast::Success,
                        "Sent: the ECU should now restart into DFU mode.",
                        cx,
                    ),
                    Err(e) => notify::toast(w, Toast::Error, format!("Couldn't send it: {e}"), cx),
                }
                this.refresh_status(cx);
            });
        })
        .detach();
    }

    /// After a firmware update: connect again with the last connect's
    /// settings, when Settings says so (`auto_reconnect_after_firmware`, on
    /// by default), as main does: wait 8 s, then up to 10 tries 8 s apart.
    fn reconnect_after_firmware(&mut self, cx: &mut Context<Self>) {
        let Some((req, link)) = self.last_connect.clone() else {
            return;
        };
        // The update dropped the link inside the backend: start from that.
        self.link_closed(cx);
        let backend = self.backend.clone();
        let w = self.window;
        cx.spawn(async move |this, cx| {
            let on = backend
                .run(|b| async move { b.load_settings() })
                .await
                .map(|s| s.auto_reconnect_after_firmware)
                .unwrap_or(true);
            if !on {
                return;
            }
            let _ = this.update(cx, |_, cx| {
                notify::toast(
                    w,
                    Toast::Info,
                    "Connecting again after the firmware update…",
                    cx,
                )
            });
            for attempt in 1..=10 {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(8))
                    .await;
                let (tx, rx) = futures::channel::oneshot::channel();
                let started = this.update(cx, |this, cx| {
                    if this.ecu_connected() {
                        return false;
                    }
                    if this.link != Link::Idle {
                        // Another connect is under way: let it be.
                        return false;
                    }
                    this.connect(
                        req.clone(),
                        link.clone(),
                        Box::new(move |r, _| {
                            let _ = tx.send(r.is_ok());
                        }),
                        cx,
                    );
                    true
                });
                if !matches!(started, Ok(true)) {
                    return;
                }
                if rx.await == Ok(true) {
                    return;
                }
                if attempt == 10 {
                    let _ = this.update(cx, |_, cx| {
                        notify::toast(
                            w,
                            Toast::Error,
                            "Couldn't connect again after the firmware update. Check the cable \
                             and connect by hand.",
                            cx,
                        )
                    });
                }
            }
        })
        .detach();
    }

    /// After a disconnect: no live values, nothing read partly.
    fn link_closed(&mut self, cx: &mut Context<Self>) {
        self.values.clear();
        self.metrics = None;
        self.dash.update(cx, |d, cx| d.clear_live(cx));
        self.partial_sync = None;
        self.serial_port = None;
        self.refresh_status(cx);
    }

    /// The project auto-connects, over serial, to a port it knows.
    fn auto_connects(&self) -> Option<String> {
        let project = self.project.as_ref()?;
        if !project.connection.auto_connect {
            return None;
        }
        if self.over_tcp {
            return None;
        }
        project.connection.port.clone()
    }

    /// Every [`crate::auto_connect::POLL`]: list the serial ports when one
    /// matters (the connected ECU's, or the one the project auto-connects
    /// to) and do what [`crate::auto_connect::Watch`] says.
    fn poll_ports(backend: BackendHandle, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(crate::auto_connect::POLL)
                .await;
            let wanted = this.update(cx, |w, _| {
                let demo = w.status.as_ref().is_some_and(|s| s.demo_mode);
                if demo || w.project.is_none() {
                    return None;
                }
                w.serial_port.clone().or_else(|| w.auto_connects())
            });
            let port = match wanted {
                Err(_) => break,
                Ok(None) => continue,
                Ok(Some(port)) => port,
            };
            let listed = backend
                .run(|b| async move { b.get_serial_ports(Some(false)).await })
                .await
                .ok()
                .and_then(Result::ok);
            let Some(ports) = listed else { continue };
            let present = ports.contains(&port);
            if this.update(cx, |w, cx| w.port_seen(present, cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    /// Every [`AUTOSAVE`], write the open project's tune to its tune file
    /// if it changed (PLAN.md, "Autosave and history"). Not while a connect
    /// is reading the ECU's tune.
    fn autosave(backend: BackendHandle, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(AUTOSAVE).await;
            let due = this.update(cx, |w, _| {
                w.project.is_some() && w.link == Link::Idle && w.busy.is_none()
            });
            match due {
                Err(_) => break,
                Ok(false) => continue,
                Ok(true) => {}
            }
            let saved = backend
                .run(|b| async move { b.autosave_tune().await })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |w, cx| match saved {
                Ok(_) => {
                    w.autosave_failed = None;
                    w.refresh_undo(cx);
                }
                // Said once per kind of failure, not every two seconds.
                Err(e) if w.autosave_failed.as_deref() != Some(e.as_str()) => {
                    notify::toast(
                        w.window,
                        Toast::Error,
                        format!("Couldn't save the tune: {e}"),
                        cx,
                    );
                    w.autosave_failed = Some(e);
                }
                Err(_) => {}
            });
        })
        .detach();
    }

    /// Every two seconds, save how the views are, if it changed (scroll
    /// offsets change without telling anyone): a crash loses at most that.
    fn keep_view_states_saved(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if this
                .update(cx, |this, cx| this.save_view_states(cx))
                .is_err()
            {
                break;
            }
        })
        .detach();
    }

    /// How an open view was left, by its key (see `view_key`).
    pub(super) fn saved_view(&self, key: &str) -> Option<crate::view_state::ViewState> {
        self.view_states.views.get(key).cloned()
    }

    /// Saves how every open view is, when it changed since the last save.
    fn save_view_states(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(AppData(dir))) = (&self.project_key, cx.try_global::<AppData>())
        else {
            return;
        };
        let now = self.view_states_now(cx);
        let json = serde_json::to_string(&now).unwrap_or_default();
        if json == self.view_states_written {
            return;
        }
        match now.save(dir, key) {
            Ok(()) => {
                self.view_states_written = json;
                self.view_states = now;
            }
            Err(e) => eprintln!("[view-state] couldn't save: {e}"),
        }
    }

    fn sidebar_view_state(&self, _cx: &App) -> crate::view_state::ViewState {
        crate::view_state::ViewState {
            scroll: self.sidebar_scroll.saved(),
            ..Default::default()
        }
    }

    /// Every open view's state, by its key.
    fn view_states_now(&self, cx: &App) -> crate::view_state::ViewStates {
        use crate::view_state::ViewStates;
        let mut states = ViewStates::default();
        let mut put = |key: String, state: crate::view_state::ViewState| {
            if state != Default::default() {
                states.views.insert(key, state);
            }
        };
        let recent = match (&self.palette, self.palette_open) {
            (Some(p), true) => p.read(cx).recent().to_vec(),
            _ => self.palette_recent.clone(),
        };
        put(
            "palette".into(),
            crate::view_state::ViewState {
                recent,
                ..Default::default()
            },
        );
        for ((target, copy), view) in &self.views.tables {
            put(view_key("table", target, *copy), view.read(cx).view_state());
        }
        for ((target, copy), (view, _)) in &self.views.curves {
            put(view_key("curve", target, *copy), view.read(cx).view_state());
        }
        for ((target, copy), (view, _)) in &self.views.dialogs {
            put(
                view_key("dialog", target, *copy),
                view.read(cx).view_state(cx),
            );
        }
        for ((target, copy), view) in &self.views.helps {
            put(view_key("help", target, *copy), view.read(cx).view_state());
        }
        for (copy, view) in &self.views.logs {
            put(view_key("log", "", *copy), view.read(cx).view_state());
        }
        if let Some(view) = &self.views.trigger {
            let trigger = Some(view.read(cx).saved_state(cx));
            put(
                view_key("trigger", "", 0),
                crate::view_state::ViewState {
                    trigger,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("trigger", "", 0)) {
            // Closed: how it was left, for when it opens again.
            put(view_key("trigger", "", 0), left);
        }
        if let Some(view) = &self.views.can {
            let can = Some(view.read(cx).saved_state(cx));
            put(
                view_key("can", "", 0),
                crate::view_state::ViewState {
                    can,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("can", "", 0)) {
            put(view_key("can", "", 0), left);
        }
        if let Some(view) = &self.views.delay {
            let delay = Some(view.read(cx).saved_state());
            put(
                view_key("delay", "", 0),
                crate::view_state::ViewState {
                    delay,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("delay", "", 0)) {
            put(view_key("delay", "", 0), left);
        }
        if let Some(view) = &self.views.console {
            let console = Some(view.read(cx).saved_state());
            put(
                view_key("console", "", 0),
                crate::view_state::ViewState {
                    console,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("console", "", 0)) {
            put(view_key("console", "", 0), left);
        }
        if let Some(view) = &self.views.lua {
            let lua = Some(view.read(cx).saved_state(cx));
            put(
                view_key("lua", "", 0),
                crate::view_state::ViewState {
                    lua,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("lua", "", 0)) {
            put(view_key("lua", "", 0), left);
        }
        if let Some((view, _)) = &self.views.math {
            let math = Some(view.read(cx).saved_state(cx));
            put(
                view_key("math", "", 0),
                crate::view_state::ViewState {
                    math,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("math", "", 0)) {
            put(view_key("math", "", 0), left);
        }
        if let Some(view) = &self.views.table_compare {
            let table_compare = Some(view.read(cx).saved_state());
            put(
                view_key("table_compare", "", 0),
                crate::view_state::ViewState {
                    table_compare,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("table_compare", "", 0)) {
            put(view_key("table_compare", "", 0), left);
        }
        if let Some((view, _)) = &self.views.file_diff {
            let file_diff = Some(view.read(cx).saved_state());
            put(
                view_key("file_diff", "", 0),
                crate::view_state::ViewState {
                    file_diff,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("file_diff", "", 0)) {
            put(view_key("file_diff", "", 0), left);
        }
        if let Some((view, _)) = &self.views.firmware {
            let firmware = Some(view.read(cx).saved_state());
            put(
                view_key("firmware", "", 0),
                crate::view_state::ViewState {
                    firmware,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("firmware", "", 0)) {
            put(view_key("firmware", "", 0), left);
        }
        if let Some(view) = &self.views.manual {
            let manual = Some(view.read(cx).saved_state());
            put(
                view_key("manual", "", 0),
                crate::view_state::ViewState {
                    manual,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("manual", "", 0)) {
            put(view_key("manual", "", 0), left);
        }
        if let Some(view) = &self.views.guide {
            let guide = Some(view.read(cx).saved_state());
            put(
                view_key("guide", "", 0),
                crate::view_state::ViewState {
                    guide,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("guide", "", 0)) {
            put(view_key("guide", "", 0), left);
        }
        if let Some(view) = &self.views.dyno {
            let dyno = Some(view.read(cx).saved_state());
            put(
                view_key("dyno", "", 0),
                crate::view_state::ViewState {
                    dyno,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("dyno", "", 0)) {
            put(view_key("dyno", "", 0), left);
        }
        if let Some(view) = &self.views.autotune {
            let autotune = Some(view.read(cx).saved_state());
            put(
                view_key("autotune", "", 0),
                crate::view_state::ViewState {
                    autotune,
                    ..Default::default()
                },
            );
        } else if let Some(left) = self.saved_view(&view_key("autotune", "", 0)) {
            put(view_key("autotune", "", 0), left);
        }
        if let Some(view) = &self.settings {
            put("settings".into(), view.read(cx).view_state());
        }
        put("sidebar".into(), self.sidebar_view_state(cx));
        states
    }

    /// Every 30 minutes, refresh the online INI listing if it's older than
    /// a day (the backend decides), so Search for INI Online opens at once.
    fn keep_online_listing_fresh(backend: BackendHandle, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(30 * 60))
                .await;
            if this.update(cx, |_, _| ()).is_err() {
                break;
            }
            let refreshed = backend
                .run(|b| async move { b.refresh_online_inis_if_stale().await })
                .await;
            if let Ok(Err(e)) = refreshed {
                eprintln!("[online-ini] background refresh failed: {e}");
            }
        })
        .detach();
    }

    fn port_seen(&mut self, present: bool, cx: &mut Context<Self>) {
        use crate::auto_connect::{Seen, Step};
        let seen = Seen {
            enabled: self.auto_connects().is_some(),
            present,
            connected: self.ecu_connected() && self.serial_port.is_some(),
            busy: self.link != Link::Idle
                || self.busy.is_some()
                || self.asking_units
                // The wizard has the ports open.
                || self.finding_ecu.as_ref().is_some_and(|w| w.upgrade().is_some()),
        };
        let was_waiting = self.watch.waiting();
        match self.watch.step(seen, Instant::now()) {
            Step::Wait => {
                if was_waiting != self.watch.waiting() {
                    cx.notify();
                }
            }
            Step::Connect => self.auto_connect(cx),
            Step::Lost => self.link_lost(cx),
        }
    }

    /// Connect to the project's port as it was last connected, quietly:
    /// a failure is tried again a few times, then left until a replug.
    fn auto_connect(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let Some(port) = project.connection.port.clone() else {
            return;
        };
        let baud = match project.connection.baud_rate {
            0 => crate::connect::BAUDS[0],
            b => b,
        };
        let key = self.project_key.clone().unwrap_or_default();
        let link = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| crate::connect::load_link(dir, &key))
            .unwrap_or_default();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let (mode, defaults) = backend
                .run(|b| async move {
                    (
                        b.load_settings().runtime_packet_mode,
                        b.get_protocol_defaults().await.ok(),
                    )
                })
                .await
                .unwrap_or_else(|_| ("Auto".into(), None));
            let timeout_ms = link
                .timeout_ms
                .or_else(|| defaults.map(|d| d.timeout_ms as u64).filter(|t| *t > 0))
                .unwrap_or(2000);
            let req = ConnectRequest {
                via: Via::Serial,
                port,
                baud,
                host: link.host.clone(),
                tcp_port: link.tcp_port,
                timeout_ms,
                packet_mode: mode,
            };
            let me = this.clone();
            let done: ConnectDone = Box::new(move |result, cx| {
                if let Err(e) = result {
                    eprintln!("[auto-connect] {e}");
                    let _ = me.update(cx, |w, cx| {
                        if e == FIRMWARE_DECLINED {
                            // Asked and answered: not again until a replug.
                            w.watch.disarm();
                        } else {
                            w.watch.failed(Instant::now());
                        }
                        cx.notify();
                    });
                }
            });
            let _ = this.update(cx, |w, cx| w.connect(req, None, done, cx));
        })
        .detach();
    }

    /// The connected ECU's port went away (unplugged, or the ECU reset):
    /// close the link and say so.
    fn link_lost(&mut self, cx: &mut Context<Self>) {
        let port = self.serial_port.clone().unwrap_or_default();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend
                .run(|b| async move {
                    let _ = b.stop_realtime_stream().await;
                    b.disconnect_ecu().await
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                w.link_closed(cx);
                let again = if w.auto_connects().is_some() {
                    " LibreTune connects again when it's back."
                } else {
                    ""
                };
                notify::toast(
                    w.window,
                    Toast::Warning,
                    format!("Lost the ECU: {port} went away.{again}"),
                    cx,
                );
            });
        })
        .detach();
    }

    /// AutoTune's review wrote changes: they wait for a burn.
    pub(crate) fn autotune_wrote(&mut self, cx: &mut Context<Self>) {
        self.unburned = true;
        self.burn_changed(cx);
        self.refresh_undo(cx);
    }

    /// `unburned` or `burning` changed: redraw what shows them now (the
    /// title bar and the status bar are cached), not at their next redraw.
    fn burn_changed(&mut self, cx: &mut Context<Self>) {
        self.regions.title.update(cx, |_, cx| cx.notify());
        self.regions.status.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(crate) fn ecu_connected(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| !s.demo_mode && s.state == ConnectionState::Connected)
    }

    fn welcome_event(&mut self, event: &WelcomeEvent, cx: &mut Context<Self>) {
        match event {
            WelcomeEvent::Open(path) => self.open(Opening::Project(path.clone()), cx),
            WelcomeEvent::NewProject => self.new_project(cx),
            WelcomeEvent::OpenFolder => self.open_project_folder(cx),
            WelcomeEvent::ImportTs => self.import_ts_project(cx),
            WelcomeEvent::Demo => self.open(Opening::Demo, cx),
        }
    }

    fn show_welcome(&mut self, cx: &mut Context<Self>) {
        self.set_title(cx);
        if let Some((welcome, _)) = &self.welcome {
            welcome.update(cx, |w, cx| {
                w.set_busy(false, cx);
                w.refresh(cx);
            });
            return;
        }
        let backend = self.backend.clone();
        let welcome = cx.new(|cx| WelcomeView::new(backend, cx));
        let events = cx.subscribe(&welcome, |this, _, event: &WelcomeEvent, cx| {
            this.welcome_event(event, cx)
        });
        self.welcome = Some((welcome, events));
        cx.defer(|cx| crate::app_menus::set_tools(Vec::new(), cx));
        #[cfg(debug_assertions)]
        self.debug_welcome(cx);
        cx.notify();
    }

    fn hide_welcome(&mut self, cx: &mut Context<Self>) {
        if self.welcome.take().is_some() {
            cx.notify();
        }
    }

    /// Forget everything about what was open: its tabs and their views,
    /// the sidebar's tree, the live values. Its pane layout is already
    /// saved.
    fn clear_session(&mut self, cx: &mut Context<Self>) {
        // How its views and Log tabs were left, saved before they go.
        self.save_view_states(cx);
        self.save_log_tabs(cx);
        cx.set_global(crate::log_tabs::KeptLanes::default());
        self.project_key = None;
        self.guide = None;
        self.view_states = Default::default();
        self.project = None;
        self.settings = None;
        self.recent.clear();
        self.close_popout_windows(cx);
        self.panes = Panes::default();
        self.sync_views(cx);
        self.views.clear();
        self.in_front.clear();
        self.tab_scroll.clear();
        self.tab_scrolled_to.clear();
        self.nodes.clear();
        self.search_index.clear();
        self.findables.clear();
        // The next project's palette starts with its own picks.
        self.palette = None;
        self._palette_events = None;
        self.palette_open = false;
        self.status = None;
        self.gauges.clear();
        self.channels.clear();
        self.values.clear();
        self.error = None;
        self.unburned = false;
        self.burn_changed(cx);
        self.partial_sync = None;
        self.caps = None;
        self.open_folders.clear();
        self.refresh_tree(cx);
        cx.notify();
    }

    fn loaded(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        self.project = loaded.project;
        self.tune_has_values = loaded.has_values;
        self.list_projects(cx);
        self.status = Some(loaded.status);
        self.gauges = loaded.gauges;
        self.channels = loaded.channels;
        self.channel_info = loaded.channel_info;
        let channels = self.channel_info.clone();
        self.dash.update(cx, |d, cx| d.set_channels(channels, cx));
        self.nodes = menu_tree::build(&loaded.menus, &loaded.curves);
        self.search_index = libretune_backend::search_index::words_by_target(&loaded.findables);
        self.findables = loaded.findables;
        self.set_tools_menu(&loaded.caps, cx);
        self.caps = Some(loaded.caps);
        self.restore_panes(cx);
        self.over_tcp = match (&self.project_key, cx.try_global::<AppData>()) {
            (Some(key), Some(AppData(dir))) => crate::connect::load_link(dir, key).via == Via::Tcp,
            _ => false,
        };
        self.watch.arm();
        self.refresh_guide(cx);
        self.check_temperature_units(cx);
        self.restore_folders(cx);
        self.refresh_tree(cx);
        self.set_title(cx);
        if let Some((req, link)) = self.then_connect.take() {
            let w = self.window;
            let this = cx.entity().downgrade();
            self.take_ecu_tune = true;
            self.connect(
                req,
                Some(link),
                Box::new(move |r, cx| {
                    if let Err(e) = r {
                        notify::toast(w, Toast::Error, format!("Couldn't connect: {e}"), cx);
                    }
                    // After the sync's events: later connects ask again.
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |w, _| w.take_ecu_tune = false);
                    });
                }),
                cx,
            );
        }
        #[cfg(debug_assertions)]
        self.debug_open(cx);
        #[cfg(debug_assertions)]
        self.debug_connect(cx);
        // Debug: LIBRETUNE_DEBUG_ONLINE_INI=1 opens Search for INI Online.
        #[cfg(debug_assertions)]
        if std::env::var_os("LIBRETUNE_DEBUG_ONLINE_INI").is_some() {
            self.search_ini_online(cx);
        }
    }

    /// The Tools menu for the loaded INI and the connection. M5 brings
    /// projects; until then the loaded INI (the demo ECU's) is the project.
    fn set_tools_menu(&self, caps: &libretune_core::ini::IniCapabilities, cx: &mut Context<Self>) {
        let connected = self
            .status
            .as_ref()
            .is_some_and(|s| s.state == ConnectionState::Connected);
        let entries = libretune_core::tools_menu::entries(libretune_core::tools_menu::Context {
            caps: Some(caps),
            project_open: true,
            connected,
        });
        cx.defer(move |cx| crate::app_menus::set_tools(entries, cx));
    }

    /// Open a Tools menu tool in a tab (a placeholder until its milestone).
    /// The Log tab (one): the title bar's Log, Tools › Data Logging.
    pub fn open_log(&mut self, cx: &mut Context<Self>) {
        self.leave_settings_window(cx);
        self.panes.open(Content::Log, "Log");
        self.panes_changed(cx);
    }

    /// The Log tab, showing the log at `path` ("Open in the Log Tab").
    pub fn show_log_file(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.open_log(cx);
        if let Some(view) = self.log_view_in_front() {
            view.update(cx, |v, cx| v.open(path, cx));
        }
    }

    /// The AutoTune tab, run on the log at `path` (the Log tab's AutoTune).
    pub fn autotune_log(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.open_tool(views::AUTOTUNE_TAB, cx);
        if let Some(view) = &self.views.autotune {
            view.update(cx, |v, cx| v.run_log_when_ready(path, cx));
        }
    }

    /// The Log tab to act in: the focused pane's, if it shows one, else the
    /// first.
    fn log_view_in_front(&self) -> Option<Entity<crate::log_view::LogView>> {
        let front = self
            .panes
            .focused_tabs()
            .active()
            .filter(|t| t.content == Content::Log)
            .map(|t| t.copy);
        front
            .and_then(|c| self.views.logs.get(&c))
            .or_else(|| {
                self.views
                    .logs
                    .iter()
                    .min_by_key(|(c, _)| **c)
                    .map(|(_, v)| v)
            })
            .cloned()
    }

    /// A Log tab changed: save how they all are, a moment from now (a drag
    /// changes it many times a second).
    pub(super) fn log_tabs_changed(&mut self, cx: &mut Context<Self>) {
        if self.log_tabs_pending {
            return;
        }
        self.log_tabs_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |this, cx| this.save_log_tabs(cx));
        })
        .detach();
    }

    /// Saves how every Log tab of the project is (PLAN "The app reopens
    /// as it was left").
    fn save_log_tabs(&mut self, cx: &mut Context<Self>) {
        self.log_tabs_pending = false;
        let (Some(key), Some(AppData(dir))) = (
            self.project_key.clone(),
            cx.try_global::<AppData>().map(|d| AppData(d.0.clone())),
        ) else {
            return;
        };
        let tabs: std::collections::BTreeMap<_, _> = self
            .views
            .logs
            .iter()
            .map(|(copy, view)| (*copy, view.read(cx).state(cx)))
            .collect();
        let kept = cx.default_global::<crate::log_tabs::KeptLanes>();
        for tab in tabs.values() {
            if let (Some(path), Some(lanes)) = (&tab.path, &tab.lanes) {
                kept.keep(path.clone(), lanes.clone());
            }
        }
        let tabs = crate::log_tabs::LogTabs {
            tabs,
            lanes_by_log: kept.0.clone(),
        };
        if let Err(e) = tabs.save(&dir, &key) {
            notify::toast(
                self.window,
                Toast::Warning,
                format!("Couldn't save the Log tabs: {e}"),
                cx,
            );
        }
    }

    /// Start or stop a recording (⌘L, ECU › Start/Stop Logging), whether
    /// or not the Log tab is open.
    fn toggle_logging(&mut self, cx: &mut Context<Self>) {
        let front = self.log_view_in_front();
        if self.recording() || front.as_ref().is_some_and(|v| v.read(cx).is_recording()) {
            self.stop_logging(cx);
            return;
        }
        if let Some(view) = front {
            view.update(cx, |v, cx| v.toggle(cx));
            return;
        }
        let done = self
            .backend
            .run(|b| async move { b.start_recording().await });
        let window = self.window;
        cx.spawn(async move |_, cx| {
            let error = match done.await {
                Ok(Ok(())) => return,
                Ok(Err(e)) => e.to_string(),
                Err(e) => e,
            };
            cx.update(|cx| {
                crate::notify::toast(
                    window,
                    crate::notify::Kind::Error,
                    format!("Couldn't start logging: {error}"),
                    cx,
                )
            });
        })
        .detach();
    }

    /// Stop the recording (⌘L, Stop on the Log page or above the
    /// timeline); then, when Settings › Data logging says to, ask for the
    /// log's name.
    pub fn stop_logging(&mut self, cx: &mut Context<Self>) {
        let ask = crate::log_prefs::LogPrefs::get(cx).is_some_and(|p| p.ask_name);
        let done = self.backend.run(|b| async move {
            let path = b
                .get_logging_status()
                .await
                .ok()
                .filter(|s| s.is_recording)
                .and_then(|s| s.stream_path);
            b.stop_logging().await.map(|()| path)
        });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |w, cx| {
                match result {
                    Ok(path) => {
                        // Shown stopped at once, not at the next poll.
                        if let Some((recording, _)) = &mut w.logging {
                            *recording = false;
                        }
                        w.check_busy(cx);
                        for view in w.views.logs.values() {
                            view.update(cx, |v, cx| v.recording_stopped(cx));
                        }
                        if let Some(path) = path.filter(|_| ask) {
                            w.ask_log_name(path.into(), crate::log_rename::Asked::Stopped, cx);
                        }
                    }
                    Err(e) => notify::toast(
                        w.window,
                        Toast::Warning,
                        format!("Couldn't stop logging: {e}"),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Space (Log › Add Marker): a marker in the recording, now; the Log
    /// tabs showing the recording show it at once.
    pub fn add_marker(&mut self, cx: &mut Context<Self>) {
        let done = self
            .backend
            .run(|b| async move { b.add_log_marker(String::new()).await });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |w, cx| match result {
                Ok(marker) => {
                    let at = libretune_core::datalog::view::clock(marker.time.as_secs_f64(), false);
                    notify::toast(
                        w.window,
                        Toast::Success,
                        format!("{} at {at}", marker.text),
                        cx,
                    );
                    for view in w.views.logs.values() {
                        view.update(cx, |v, cx| v.marker_added(marker.clone(), cx));
                    }
                }
                Err(e) => notify::toast(w.window, Toast::Info, e, cx),
            });
        })
        .detach();
    }

    /// Ask for a log's (new) name, then rename it.
    pub fn ask_log_name(
        &mut self,
        path: std::path::PathBuf,
        asked: crate::log_rename::Asked,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        let me = cx.entity().downgrade();
        let window = self.window;
        // Deferred: a click or key that asks is still being handled in the
        // window, which can't be updated from inside itself.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                crate::log_rename::ask(backend, me, path, asked, window, cx)
            });
        });
    }

    /// A log was renamed: the Log tabs, their saved state and its kept
    /// lanes follow it.
    pub fn log_renamed(
        &mut self,
        from: &std::path::Path,
        to: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        cx.default_global::<crate::log_tabs::KeptLanes>()
            .rename(from, to);
        for view in self.views.logs.values() {
            view.update(cx, |v, cx| v.log_renamed(from, to, cx));
        }
        self.log_tabs_changed(cx);
    }

    fn open_tool(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if matches!(id, "datalog" | "datalog_viewer") {
            self.open_log(cx);
            return;
        }
        if id == "base_map" {
            let backend = self.backend.clone();
            let handle = self.window;
            self.leave_settings_window(cx);
            let _ = self.window.update(cx, |_, window, cx| {
                crate::base_map_view::open(backend, handle, window, cx)
            });
            return;
        }
        // The three trigger loggers share one tab, switched inside it.
        let logger = match id {
            "tooth_logger" => Some(libretune_core::diagnostics::capture::Kind::Tooth),
            "composite_logger" => Some(libretune_core::diagnostics::capture::Kind::Composite),
            "trigger_scope" => Some(libretune_core::diagnostics::capture::Kind::Scope),
            _ => None,
        };
        if let Some(kind) = logger {
            self.leave_settings_window(cx);
            self.panes.open(views::trigger_tab(), "Trigger");
            self.panes_changed(cx);
            if let Some(view) = &self.views.trigger {
                view.update(cx, |v, cx| v.show_kind(kind, cx));
            }
            return;
        }
        if id == views::LINK_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::link_tab(), "Data link");
            self.panes_changed(cx);
            return;
        }
        if id == views::AUTOTUNE_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::autotune_tab(), "AutoTune");
            self.panes_changed(cx);
            return;
        }
        if id == views::PLUGINS_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::plugins_tab(), "Plugins");
            self.panes_changed(cx);
            return;
        }
        if id == "check_updates" {
            // As main: About, checking right away.
            self.open_settings_at(Some(Section::About), cx);
            crate::about::check(self.backend.clone(), cx);
            return;
        }
        if id == "enter_dfu" {
            self.enter_dfu(cx);
            return;
        }
        if id == views::COMPARE_TAB || id == views::DIFF_TAB {
            self.leave_settings_window(cx);
            let title = if id == views::COMPARE_TAB {
                "Table Compare"
            } else {
                "Tune Diff"
            };
            self.panes.open(views::tool_content(id), title);
            self.panes_changed(cx);
            return;
        }
        if id == views::FIRMWARE_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::firmware_tab(), "Firmware");
            self.panes_changed(cx);
            return;
        }
        if id == views::GUIDE_TAB {
            self.start_here(cx);
            return;
        }
        if id == views::MANUAL_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::manual_tab(), "Manual");
            self.panes_changed(cx);
            return;
        }
        if id == views::DYNO_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::dyno_tab(), "Dyno");
            self.panes_changed(cx);
            return;
        }
        if id == views::MATH_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::math_tab(), "Math channels");
            self.panes_changed(cx);
            return;
        }
        if id == views::LUA_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::lua_tab(), "Lua script");
            self.panes_changed(cx);
            return;
        }
        if id == views::CONSOLE_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::console_tab(), "ECU console");
            self.panes_changed(cx);
            return;
        }
        if id == views::DELAY_TAB {
            self.leave_settings_window(cx);
            self.panes.open(views::delay_tab(), "AFR delay test");
            self.panes_changed(cx);
            return;
        }
        if id == "slcan" {
            self.leave_settings_window(cx);
            self.panes.open(views::can_tab(), "CAN bus");
            self.panes_changed(cx);
            return;
        }
        let Some(tool) = libretune_core::tools_menu::all()
            .into_iter()
            .find(|t| t.id == id)
        else {
            return;
        };
        let title = tool.label.trim_end_matches('…').to_string();
        self.leave_settings_window(cx);
        self.panes.open(Content::Tool { id: id.to_string() }, title);
        self.panes_changed(cx);
    }

    /// The window's title: "<project> — LibreTune", or "LibreTune" with no
    /// project (the Window menu and the app switcher show it).
    fn set_title(&self, cx: &mut Context<Self>) {
        let title = window_title(self.session_name());
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.set_window_title(&title));
        });
    }

    /// Rebuild the sidebar from the INI tree, the filter and expand-all.
    /// While filtering, every folder is open so the matches show.
    fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().to_string();
        let found = menu_tree::search(&self.nodes, &query, &self.search_index);
        let filtering = !query.trim().is_empty();
        // Folders that are closing stay open until their rows have faded.
        let open = match &self.tree_motion {
            Some(m) if !m.entering => &m.shown_open,
            _ => &self.open_folders,
        };
        let items: Vec<TreeItem> = found
            .nodes
            .iter()
            .map(|n| tree_item(n, open, filtering))
            .collect();
        self.found = found;
        self.tree.update(cx, |tree, cx| tree.set_items(items, cx));
        cx.notify();
    }

    /// Collapse every folder when any is open; otherwise open them all.
    fn toggle_expand_all(&mut self, cx: &mut Context<Self>) {
        let open = if self.open_folders.is_empty() {
            menu_tree::folder_ids(&self.nodes)
        } else {
            BTreeSet::new()
        };
        self.set_open_folders(open, cx);
        self.save_folders(cx);
        self.refresh_tree(cx);
    }

    /// Opens and closes folders, animating the rows that come and go:
    /// new rows cascade in; leaving rows fade out first, their folders
    /// kept open until then.
    fn set_open_folders(&mut self, open: BTreeSet<String>, cx: &mut Context<Self>) {
        let before = menu_tree::visible_rows(&self.nodes, &self.open_folders);
        let after = menu_tree::visible_rows(&self.nodes, &open);
        let was: HashSet<&String> = before.iter().collect();
        let will: HashSet<&String> = after.iter().collect();
        let entering: Vec<String> = after.iter().filter(|r| !was.contains(r)).cloned().collect();
        let leaving: Vec<String> = before
            .iter()
            .filter(|r| !will.contains(r))
            .cloned()
            .collect();
        let shown_open = std::mem::replace(&mut self.open_folders, open);
        let (entering_rows, rows) = if !leaving.is_empty() {
            (false, leaving)
        } else {
            (true, entering)
        };
        if rows.is_empty() {
            return;
        }
        self.tree_run += 1;
        let run = self.tree_run;
        self.tree_motion = Some(TreeMotion {
            entering: entering_rows,
            run,
            rows: rows
                .into_iter()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect(),
            shown_open,
        });
        let span = if entering_rows {
            motion::list_in_span()
        } else {
            motion::list_out_span()
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(span).await;
            let _ = this.update(cx, |this, cx| {
                if this.tree_motion.as_ref().is_some_and(|m| m.run == run) {
                    this.tree_motion = None;
                    this.refresh_tree(cx);
                }
            });
        })
        .detach();
    }

    /// A folder opened or closed by hand. Not while filtering: then every
    /// folder shows open, and clearing the filter brings back the ones that
    /// were.
    fn folder_toggled(&mut self, event: &TreeEvent, cx: &mut Context<Self>) {
        if !self.filter.read(cx).value().trim().is_empty() {
            return;
        }
        let mut open = self.open_folders.clone();
        let changed = match event {
            TreeEvent::Expanded(id) => open.insert(id.to_string()),
            TreeEvent::Collapsed(id) => open.remove(id.as_ref()),
        };
        if changed {
            self.set_open_folders(open, cx);
            self.save_folders(cx);
            // Re-set the rows: a closing folder stays open while its rows
            // fade.
            self.refresh_tree(cx);
        }
    }

    fn restore_folders(&mut self, cx: &mut Context<Self>) {
        let folders = menu_tree::folder_ids(&self.nodes);
        self.open_folders = match (&self.project_key, cx.try_global::<AppData>()) {
            (Some(key), Some(AppData(dir))) => OpenFolders::load(dir, key, &folders).open,
            _ => folders,
        };
    }

    fn save_folders(&self, cx: &mut App) {
        if let (Some(key), Some(AppData(dir))) = (&self.project_key, cx.try_global::<AppData>()) {
            let folders = OpenFolders {
                open: self.open_folders.clone(),
            };
            if let Err(e) = folders.save(dir, key) {
                notify::toast(
                    self.window,
                    Toast::Warning,
                    format!("Couldn't save which sidebar folders are open: {e}"),
                    cx,
                );
            }
        }
    }

    /// The window moved, was resized, maximized or made full screen: save
    /// where it is once it has stayed put for half a second.
    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (state, bounds) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (WindowState::Normal, b),
            WindowBounds::Maximized(b) => (WindowState::Maximized, b),
            WindowBounds::Fullscreen(b) => (WindowState::FullScreen, b),
        };
        let saved = SavedWindow {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            state,
        };
        if self.layout.window == Some(saved) {
            return;
        }
        self.layout.window = Some(saved);
        self.layout_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |this, cx| this.save_layout(cx));
        }));
    }

    /// What a sidebar row opens, and its tab's title (none for a folder or
    /// a disabled row).
    fn node_content(&self, id: &str) -> Option<(Content, String)> {
        let node = menu_tree::find(&self.nodes, id)?;
        if node.kind == Kind::Group || !node.enabled {
            return None;
        }
        let content = if node.target == "std_realtime" {
            Content::Dashboard
        } else {
            Content::Ini {
                kind: node.kind,
                target: node.target.clone(),
            }
        };
        Some((content, node.label.clone()))
    }

    fn open_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((content, title)) = self.node_content(id) else {
            return;
        };
        // Opening something shows it: leave a full-window Settings.
        self.leave_settings_window(cx);
        let found_inside = self.found_inside(id, cx);
        self.panes.open(content, title);
        self.panes_changed(cx);
        if let Some((target, field)) = found_inside {
            self.reveal_field(&target, &field, cx);
        }
    }

    /// A dialog row the sidebar's search found by a field inside it, not
    /// by its own name: that field (its dialog and constant), to show.
    fn found_inside(&self, id: &str, cx: &App) -> Option<(String, String)> {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let node = menu_tree::find(&self.nodes, id)?;
        if query.is_empty()
            || node.kind != Kind::Dialog
            || node.label.to_lowercase().contains(&query)
            || node.target.to_lowercase().contains(&query)
        {
            return None;
        }
        self.findables
            .iter()
            .filter(|f| f.kind == FindKind::Field && f.target == node.target && !f.hidden)
            .find(|f| {
                f.label.to_lowercase().contains(&query)
                    || f.names.iter().any(|n| n.to_lowercase().contains(&query))
            })
            .and_then(|f| Some((f.target.clone(), f.field.clone()?)))
    }

    /// Scroll the focused pane's dialog `target` to field `field` and light
    /// it (it was just opened or brought forward).
    fn reveal_field(&mut self, target: &str, field: &str, cx: &mut Context<Self>) {
        let dialog = Content::Ini {
            kind: Kind::Dialog,
            target: target.to_string(),
        };
        let Some(copy) = self
            .panes
            .focused_tabs()
            .active()
            .filter(|t| t.content == dialog)
            .map(|t| t.copy)
        else {
            return;
        };
        if let Some((view, _)) = self.views.dialogs.get(&(target.to_string(), copy)) {
            let field = field.to_string();
            view.update(cx, |v, cx| v.reveal(field, cx));
        }
    }

    /// ⌘K or the title bar's search: open the palette, or close it when
    /// it's open.
    pub fn open_palette(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| w.toggle_palette(None, window, cx));
            });
        });
    }

    pub(crate) fn toggle_palette(
        &mut self,
        query: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette_open {
            self.close_palette(window, cx);
            return;
        }
        self.palette_return = window.focused(cx);
        let palette = match &self.palette {
            Some(p) => p.clone(),
            None => {
                let recent = self.palette_recent.clone();
                let workspace = cx.entity().downgrade();
                let p = cx.new(|cx| Palette::new(workspace, recent, window, cx));
                self._palette_events = Some(cx.subscribe_in(&p, window, Self::on_palette));
                self.palette = Some(p.clone());
                p
            }
        };
        let entries = self.palette_entries(window, cx);
        palette.update(cx, |p, cx| {
            p.set_entries(entries, cx);
            p.start(query, window, cx);
        });
        self.palette_open = true;
        cx.notify();
        // The INI's conditions checked again against the tune as it is now.
        let backend = self.backend.clone();
        let handle = self.window;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(index)) = backend.run(|b| async move { b.search_index().await }).await else {
                return;
            };
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    w.findables = index;
                    if w.palette_open {
                        let entries = w.palette_entries(window, cx);
                        if let Some(p) = &w.palette {
                            p.update(cx, |p, cx| p.set_entries(entries, cx));
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn palette_entries(&self, window: &Window, cx: &App) -> Vec<crate::palette::Entry> {
        let mut out: Vec<crate::palette::Entry> = self
            .findables
            .iter()
            .cloned()
            .map(crate::palette::Entry::from_findable)
            .collect();
        out.extend(crate::palette::commands(window, cx));
        out.extend(crate::palette::settings());
        out
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        if let Some(p) = &self.palette {
            self.palette_recent = p.read(cx).recent().to_vec();
        }
        match self.palette_return.take() {
            Some(f) => window.focus(&f, cx),
            None => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    fn on_palette(
        &mut self,
        _: &Entity<Palette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PaletteEvent::Close => self.close_palette(window, cx),
            PaletteEvent::Go(entry, beside) => {
                let (entry, beside) = (entry.clone(), *beside);
                self.close_palette(window, cx);
                match &entry.go {
                    crate::palette::Go::Command(action) => {
                        // Once the focus is back where it was, so the
                        // command acts there.
                        let action = action.boxed_clone();
                        window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
                    }
                    crate::palette::Go::Setting(section) => {
                        self.open_settings_at(Some(*section), cx)
                    }
                    crate::palette::Go::Ini(found) => self.go_to_found(found, beside, cx),
                }
            }
        }
    }

    /// Go to something the palette found in the INI.
    pub(super) fn go_to_found(&mut self, found: &Findable, beside: bool, cx: &mut Context<Self>) {
        if found.kind == FindKind::Channel {
            let name = found.target.clone();
            let title = self.channel_title(&name);
            let mut list = self.channels.clone();
            let message = match list.iter().position(|c| *c == name) {
                Some(i) => {
                    list.remove(i);
                    format!("{title} is out of the status bar.")
                }
                None => {
                    list.push(name);
                    format!("{title} is in the status bar.")
                }
            };
            self.set_status_channels(list, cx);
            notify::toast(self.window, Toast::Info, message, cx);
            return;
        }
        let kind = match found.kind {
            FindKind::Table => Kind::Table,
            FindKind::Curve => Kind::Curve,
            FindKind::Builtin => Kind::Builtin,
            FindKind::Help => Kind::Help,
            FindKind::Dialog | FindKind::Field => Kind::Dialog,
            FindKind::Channel => return,
        };
        let (content, title) = menu_tree::find_target(&self.nodes, &found.target)
            .and_then(|n| self.node_content(&n.id))
            .unwrap_or_else(|| {
                let content = if found.target == "std_realtime" {
                    Content::Dashboard
                } else {
                    Content::Ini {
                        kind,
                        target: found.target.clone(),
                    }
                };
                let title = found.place.last().cloned().unwrap_or(found.label.clone());
                (
                    content,
                    if found.field.is_some() {
                        title
                    } else {
                        found.label.clone()
                    },
                )
            });
        self.leave_settings_window(cx);
        if beside {
            self.panes.open_beside(content, title);
        } else {
            self.panes.open(content, title);
        }
        self.panes_changed(cx);
        if let Some(field) = &found.field {
            if found.hidden {
                notify::toast(
                    self.window,
                    Toast::Info,
                    format!(
                        "{} isn't shown now. {}",
                        found.label,
                        found
                            .off
                            .as_ref()
                            .map(|c| format!("It needs {c}."))
                            .unwrap_or_default()
                    ),
                    cx,
                );
            } else {
                self.reveal_field(&found.target, field, cx);
            }
        }
    }

    /// A channel's live value as the status bar shows it ("850 rpm").
    pub fn live_text(&self, name: &str, cx: &App) -> String {
        let (value, units) = crate::readouts::shown(
            self.values.get(name).copied(),
            &self.channel_units_of(name),
            None,
            &Units::get(cx),
        );
        format!("{value} {units}").trim_end().to_string()
    }

    /// Whether the status bar shows channel `name`.
    pub fn in_status_bar(&self, name: &str) -> bool {
        self.channels.iter().any(|c| c == name)
    }

    /// Whether Settings opens as a tab: with a project open. On the
    /// welcome screen it takes the whole window.
    pub fn settings_in_tab(&self) -> bool {
        self.welcome.is_none()
    }

    /// Settings taking the whole window (over the welcome screen).
    fn settings_window(&self) -> bool {
        self.settings.is_some() && !self.settings_in_tab()
    }

    /// ⌘,: open Settings, or close it when it's what you're looking at.
    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        let looking = if self.settings_in_tab() {
            self.panes.active_content() == Some(&Content::Settings)
        } else {
            self.settings.is_some()
        };
        if looking {
            self.close_settings(cx);
        } else {
            self.open_settings_at(None, cx);
        }
    }

    pub(crate) fn open_settings_at(&mut self, section: Option<Section>, cx: &mut Context<Self>) {
        if self.settings_in_tab() {
            // One Settings tab: opening it again brings it forward.
            self.panes.open(Content::Settings, "Settings");
            self.panes_changed(cx);
        }
        if let Some(view) = self.settings.clone() {
            let handle = self.window;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| {
                        if let Some(section) = section {
                            v.show(section, cx);
                        }
                        window.focus(&v.focus_handle(cx), cx);
                    });
                });
            });
            return;
        }
        // Making the view needs the window, which an app-level action
        // doesn't have: do it once this update is over.
        let this = cx.entity().downgrade();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let workspace = this.clone();
                let view = cx.new(|cx| {
                    SettingsView::new(section.unwrap_or_default(), workspace, window, cx)
                });
                let _ = this.update(cx, |w, cx| {
                    w.settings = Some(view);
                    cx.notify();
                });
            });
        });
    }

    /// Close Settings: its tab, or the whole-window view and back to the
    /// welcome screen, with the focus.
    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        if let Some((pane, index)) = self.panes.find(&Content::Settings) {
            self.close_tabs(pane, Closing::One(index), cx);
            return;
        }
        self.leave_settings_window(cx);
    }

    /// Leave a whole-window Settings; a Settings tab stays open.
    pub fn leave_settings_window(&mut self, cx: &mut Context<Self>) {
        if !self.settings_window() {
            return;
        }
        self.settings = None;
        let focus = self.focus.clone();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| window.focus(&focus, cx));
        });
        cx.notify();
    }

    /// Remember the focused tab for a new tab's "opened lately" (not the
    /// dashboard, Settings or a new tab itself).
    fn note_recent(&mut self) {
        const KEEP: usize = 8;
        let Some(tab) = self.panes.focused_tabs().active() else {
            return;
        };
        if matches!(
            tab.content,
            Content::Dashboard | Content::Settings | Content::NewTab
        ) {
            return;
        }
        self.recent.retain(|(c, _)| *c != tab.content);
        self.recent
            .insert(0, (tab.content.clone(), tab.title.clone()));
        self.recent.truncate(KEEP);
    }

    /// ⌘T or + in the tab strip: a new tab in the focused pane, with the
    /// focus in its search. Only with a project open (there are no tabs on
    /// the welcome screen).
    pub fn open_new_tab(&mut self, cx: &mut Context<Self>) {
        if !self.settings_in_tab() {
            return;
        }
        self.leave_settings_window(cx);
        self.panes.open_new_tab();
        self.panes_changed(cx);
        let this = cx.entity().downgrade();
        let existing = self.new_tab.clone();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let view = match existing {
                    Some(view) => view,
                    None => {
                        let view = cx.new(|cx| NewTabView::new(this.clone(), window, cx));
                        let _ = this.update(cx, |w, cx| {
                            w.new_tab = Some(view.clone());
                            cx.notify();
                        });
                        view
                    }
                };
                view.update(cx, |v, cx| v.start(window, cx));
            });
        });
    }

    /// The new tab's rows for `query` (see `new_tab::rows`).
    pub fn new_tab_rows(&self, query: &str) -> Vec<crate::new_tab::Row> {
        let recent: Vec<(Content, String, SharedString)> = self
            .recent
            .iter()
            .map(|(content, title)| {
                let icon = match content {
                    Content::Ini { kind, .. } => row_icon(*kind, title),
                    other => content_icon(other).into(),
                };
                (content.clone(), title.clone(), icon)
            })
            .collect();
        let tools: Vec<crate::new_tab::ToolRow> = libretune_core::tools_menu::all()
            .into_iter()
            .map(|t| {
                let (tab, also, icon) = tool_tab(t.id);
                crate::new_tab::ToolRow {
                    id: t.id,
                    label: t.label,
                    tab,
                    also,
                    icon,
                }
            })
            .collect();
        crate::new_tab::rows(
            &self.nodes,
            &self.search_index,
            &recent,
            &tools,
            query,
            |node| row_icon(node.kind, &node.label),
        )
    }

    /// Open what was picked on a new tab, in its place.
    pub fn open_from_new_tab(&mut self, pick: Pick, cx: &mut Context<Self>) {
        // A table or the Log open already: a fresh copy here (a Log copy
        // starts at its list of logs).
        let wanted = match &pick {
            Pick::Node(id) => self.node_content(id),
            Pick::Tool(id) if matches!(*id, "datalog" | "datalog_viewer") => {
                Some((Content::Log, "Log".to_string()))
            }
            Pick::Again(content, title) => Some((content.clone(), title.clone())),
            _ => None,
        };
        if let Some((content, title)) = wanted {
            if self.panes.fill_new_tab(content, title) {
                self.panes_changed(cx);
                return;
            }
        }
        let spot = self.panes.active_new_tab();
        match pick {
            Pick::Node(id) => self.open_node(&id, cx),
            Pick::Tool(id) => self.open_tool(id, cx),
            Pick::Settings => self.open_settings_at(None, cx),
            Pick::Again(content, title) => {
                self.panes.open(content, title);
                self.panes_changed(cx);
            }
        }
        // It opened after the new tab (or was open already, elsewhere):
        // the new tab goes, leaving it in its place.
        let Some((pane, _)) = spot else {
            return;
        };
        let still = self
            .panes
            .tabs(pane)
            .and_then(|t| t.position(&Content::NewTab));
        let showing = self.panes.focused() == pane
            && self.panes.focused_tabs().active().map(|t| &t.content) == Some(&Content::NewTab);
        if let Some(index) = still.filter(|_| !showing) {
            if self.panes.close(pane, index) {
                self.panes_changed(cx);
            }
        }
    }

    pub fn sidebar_side(&self) -> Side {
        self.layout.sidebar_side
    }

    /// The status bar's channels, in order.
    pub fn status_channels(&self) -> &[String] {
        &self.channels
    }

    /// A channel's readable name: a gauge's title, else the INI's label,
    /// else its name (what the status bar shows).
    pub fn channel_title(&self, name: &str) -> String {
        channel_label(name, &self.gauges, &self.channel_info)
    }

    /// Every channel the INI defines, for choosing status-bar channels.
    /// A channel's unit, from a gauge that shows it or its INI entry.
    pub fn channel_units_of(&self, name: &str) -> String {
        channel_units(name, &self.gauges, &self.channel_info).to_string()
    }

    /// Read the channel list again (math channels were added, renamed or
    /// deleted): the dashboard's pickers, the status bar and searches use it.
    pub(crate) fn refresh_channel_info(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { b.get_available_channels().await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(info)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.channel_info = info;
                let channels = this.channel_info.clone();
                this.dash.update(cx, |d, cx| d.set_channels(channels, cx));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn channel_info(&self) -> &[ChannelInfo] {
        &self.channel_info
    }

    /// Shows `channels` in the status bar and saves the choice; an empty
    /// list goes back to the INI's defaults.
    pub fn set_status_channels(&mut self, channels: Vec<String>, cx: &mut Context<Self>) {
        let channels: Vec<String> = channels
            .into_iter()
            .take(crate::status_channels::MAX)
            .collect();
        let reset = channels.is_empty();
        if !reset {
            self.channels = channels.clone();
            cx.notify();
        }
        let json = serde_json::to_string(&channels).expect("a list of names serializes");
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let saved = backend
                .run(move |b| async move {
                    b.update_setting("status_bar_channels".into(), json).await?;
                    // With nothing saved this is the INI's own choice.
                    b.get_status_bar_defaults().await
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |w, cx| {
                match saved {
                    Ok(defaults) if reset => w.channels = defaults,
                    Ok(_) => {}
                    Err(e) => notify::toast(
                        w.window,
                        Toast::Warning,
                        format!("Couldn't save the status bar channels: {e}"),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘W: the focused pane's tab, or the pane when it's empty; never the
    /// window (#425).
    pub fn close_tab(&mut self, cx: &mut Context<Self>) {
        let tabs = self.panes.focused_tabs();
        let active = tabs.active().map(|t| (t.pinned, tabs.active_index()));
        if self.settings_window() {
            self.close_settings(cx);
        } else if let Some((pinned, index)) = active {
            if !pinned {
                self.close_tabs(self.panes.focused(), Closing::One(index), cx);
            }
        } else if self.panes.close_active() {
            self.panes_changed(cx);
        }
    }

    pub fn cycle_tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.panes.cycle(forward);
        self.panes_changed(cx);
    }

    /// ⌘⇧T: the last tab closed, where it was.
    pub fn reopen_tab(&mut self, cx: &mut Context<Self>) {
        if self.panes.reopen() {
            self.panes_changed(cx);
        }
    }

    /// Ctrl+Shift+PgUp / PgDn: the active tab one place along its strip.
    pub fn shift_tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        let pane = self.panes.focused();
        let index = self.panes.focused_tabs().active_index();
        if self.panes.shift(pane, index, forward) {
            self.panes_changed(cx);
        }
    }

    /// ⌘1–⌘8, ⌘9 for the last: a tab of the focused pane.
    pub fn go_to_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let pane = self.panes.focused();
        let count = self.panes.focused_tabs().all().len();
        if count == 0 {
            return;
        }
        let index = if index == usize::MAX {
            count - 1
        } else {
            index
        };
        if index < count {
            self.panes.activate(pane, index);
            self.panes_changed(cx);
        }
    }

    pub fn split(&mut self, edge: Edge, cx: &mut Context<Self>) {
        self.panes.split_active(edge);
        self.panes_changed(cx);
    }

    pub fn focus_next_pane(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.panes.focus_next(forward);
        self.panes_changed(cx);
    }

    pub fn move_tab_to_next_pane(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.panes.move_active_to_next(forward);
        self.panes_changed(cx);
    }

    pub fn merge_panes(&mut self, cx: &mut Context<Self>) {
        self.panes.merge_all();
        self.panes_changed(cx);
    }

    /// The pane layout changed: keep it and redraw.
    fn panes_changed(&mut self, cx: &mut Context<Self>) {
        self.note_recent();
        // Also checks which tabs are busy, by their new places.
        self.sync_views(cx);
        self.sync_popouts(cx);
        self.reload_brought_forward(cx);
        self.save_panes(cx);
        cx.notify();
    }

    /// Keep the pane layout (with the pop-outs) for this project.
    fn save_panes(&mut self, cx: &mut Context<Self>) {
        if let (Some(key), Some(AppData(dir))) = (&self.project_key, cx.try_global::<AppData>()) {
            if let Err(e) = self.panes.save(dir, key) {
                notify::toast(
                    self.window,
                    Toast::Warning,
                    format!("Couldn't save the tab layout: {e}"),
                    cx,
                );
            }
        }
    }

    /// Bring back this project's pane layout, without items the INI no
    /// longer has (and with their current names).
    fn restore_panes(&mut self, cx: &mut Context<Self>) {
        let key = session_key(self.project.as_ref(), self.status.as_ref());
        let mut panes = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| Panes::load(dir, &key))
            .unwrap_or_default();
        // How its views were left, for them to come back so.
        self.view_states = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| crate::view_state::ViewStates::load(dir, &key))
            .unwrap_or_default();
        self.view_states_written = serde_json::to_string(&self.view_states).unwrap_or_default();
        self.palette_recent = self
            .view_states
            .views
            .get("palette")
            .map(|v| v.recent.clone())
            .unwrap_or_default();
        // Each log's lanes as it was left.
        let kept = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| crate::log_tabs::LogTabs::load(dir, &key).lanes_by_log)
            .unwrap_or_default();
        cx.set_global(crate::log_tabs::KeptLanes(kept));
        self.sidebar_scroll
            .restore(self.saved_view("sidebar").and_then(|s| s.scroll));
        let nodes = &self.nodes;
        panes.retain_retitle(|tab| match &tab.content {
            Content::Ini { target, .. } => menu_tree::find_target(nodes, target)
                .filter(|n| n.enabled)
                .map(|n| n.label.clone()),
            _ => Some(tab.title.clone()),
        });
        self.close_popout_windows(cx);
        self.panes = panes;
        self.project_key = Some(key);
        self.sync_views(cx);
        self.sync_popouts(cx);
    }

    /// Quit, Close Window or the close button (#425): ask first when the
    /// tune isn't burned, then quit (closing the main window quits).
    pub fn request_leave(&mut self, cx: &mut Context<Self>) {
        self.leave(None, cx);
    }

    /// "Update and restart": fetch the newer version and check its signature,
    /// then leave as Quit does, questions included, and come back as that
    /// version. One that is already here only needs the restart.
    fn install_update(&mut self, cx: &mut Context<Self>) {
        match crate::about::staged(cx) {
            Some(ready) => {
                crate::about::set_install(crate::about::Install::Restarting, cx);
                self.leave(Some(ready), cx);
            }
            None => self.fetch_update(false, cx),
        }
    }

    /// With "Install updates automatically" on, fetch a newer version as soon
    /// as it is known. It waits for a restart or for quitting.
    fn update_by_itself(&mut self, cx: &mut Context<Self>) {
        use crate::about::{auto, available, install_state, Install};
        let can = available(cx).is_some_and(|r| libretune_backend::update_install::can_install(&r));
        if auto(cx) && can && install_state(cx) == Install::No {
            self.fetch_update(true, cx);
        }
    }

    fn fetch_update(&mut self, background: bool, cx: &mut Context<Self>) {
        use crate::about::{install_state, set_install, Install};
        let Some(release) = crate::about::available(cx) else {
            return;
        };
        if matches!(
            install_state(cx),
            Install::Downloading { .. } | Install::Restarting
        ) {
            return;
        }
        let state = move |done| Install::Downloading { done, background };
        set_install(state(0.), cx);
        let (heard, mut news) = futures::channel::mpsc::unbounded::<f32>();
        let run = self.backend.run(move |b| async move {
            let current = env!("LIBRETUNE_VERSION").to_string();
            b.download_update(release, current, move |f| {
                let _ = heard.unbounded_send(f);
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            // Ends when the download does: it owns the sender.
            while let Some(f) = futures::StreamExt::next(&mut news).await {
                cx.update(|cx| set_install(state(f), cx));
            }
            let ready = run.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| match ready {
                Ok(ready) if background => crate::about::stage(Arc::new(ready), cx),
                // The bar offers it as if it hadn't been tried.
                Err(e) if background => {
                    eprintln!("[update] {e}");
                    set_install(Install::No, cx);
                }
                Ok(ready) => {
                    set_install(Install::Restarting, cx);
                    this.leave(Some(Arc::new(ready)), cx);
                }
                Err(e) => set_install(Install::Failed(e), cx),
            });
        })
        .detach();
    }

    /// Everything is saved: replace this copy and start the new one. On
    /// Windows the installer takes over from here and this doesn't return.
    fn restart_into(&mut self, update: Arc<ReadyUpdate>, cx: &mut Context<Self>) {
        match update.install() {
            Ok(path) => {
                cx.set_restart_path(path);
                cx.restart();
            }
            Err(e) => {
                self.leave_confirmed = false;
                crate::about::set_install(crate::about::Install::Failed(e.to_string()), cx);
            }
        }
    }

    fn leave(&mut self, update: Option<Arc<ReadyUpdate>>, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        let backend = self.backend.clone();
        let window = self.window;
        let state = TuneState {
            connected: self.ecu_connected(),
            unburned: self.unburned,
        };
        let busy = self.work_running(cx);
        cx.spawn(async move |this, cx| {
            let mut go = true;
            // Work going on first: kept running unless the user stops it
            // (a burn is only waited for).
            if let Some(question) = leaving::busy_question(&busy, "Quit") {
                go = ask(window, &question, cx).await == Answer::Quit;
                if go {
                    let _ = this.update(cx, |this, cx| this.stop_work(&busy, cx));
                }
            }
            if let Some(question) = leaving::question(state).filter(|_| go) {
                go = match ask(window, &question, cx).await {
                    Answer::Quit => true,
                    Answer::Stay => false,
                    Answer::BurnAndQuit => {
                        let burned = backend
                            .run(|b| async move { b.burn_to_ecu(None).await })
                            .await
                            .and_then(|r| r.map_err(String::from));
                        match burned {
                            Ok(()) => true,
                            Err(e) => {
                                let shown = window.update(cx, |_, window, cx| {
                                    window.prompt(
                                        PromptLevel::Critical,
                                        "Burn failed",
                                        Some(&e),
                                        &["OK"],
                                        cx,
                                    )
                                });
                                if let Ok(answer) = shown {
                                    let _ = answer.await;
                                }
                                false
                            }
                        }
                    }
                };
            }
            // Edits since the last autosave. Given up, they still count as
            // unsaved: the app stays open if an update can't be installed.
            if go {
                go = saved_or_given_up(&backend, window, "Quit Without Saving", cx).await
                    != Saved::Stay;
            }
            if go {
                // A recording finished properly (its length written) rather
                // than cut off.
                let _ = backend.run(|b| async move { b.stop_logging().await }).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.leaving = false;
                if go {
                    this.leave_confirmed = true;
                    // A window move still waiting to be saved.
                    this.save_layout(cx);
                    // And how the Log tabs and views were left, without
                    // waiting.
                    this.save_log_tabs(cx);
                    this.save_view_states(cx);
                    match update {
                        Some(update) => this.restart_into(update, cx),
                        None => {
                            // "Install updates automatically".
                            let ready = crate::about::staged(cx).filter(|_| crate::about::auto(cx));
                            if let Some(Err(e)) = ready.map(ReadyUpdate::install_quietly) {
                                eprintln!("[update] {e}");
                            }
                            cx.quit()
                        }
                    }
                } else if update.is_some() {
                    // Kept open: the update can be installed later.
                    crate::about::stand_by(cx);
                }
            });
        })
        .detach();
    }

    /// Whether the ECU is connected (the demo counts).
    pub(crate) fn connected(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| s.state == ConnectionState::Connected)
    }

    /// Burn: the ECU writes what it is running to its flash, so it starts
    /// with it after the next key-off. Pins assigned twice are asked about
    /// first (Cancel or Burn Anyway); then a toast says it's done, or a
    /// dialog says why not.
    pub fn burn(&mut self, cx: &mut Context<Self>) {
        if self.burning {
            return;
        }
        let w = self.window;
        if !self.connected() {
            notify::toast(w, Toast::Warning, "Connect to an ECU to burn", cx);
            return;
        }
        self.burning = true;
        self.burn_changed(cx);
        cx.notify();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            // Pins used twice are asked about first: a burn anyway is the
            // user's call.
            let report = backend
                .run(|b| async move { b.check_pin_conflicts().await })
                .await
                .ok()
                .and_then(|r| r.ok());
            let mut force = false;
            if let Some(report) = report.filter(|r| r.has_conflicts()) {
                let summary = report.summary();
                let asked = w.update(cx, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "The same pin is used twice",
                        Some(&summary),
                        &["Cancel", "Burn Anyway"],
                        cx,
                    )
                });
                let answer = match asked {
                    Ok(answer) => answer.await.unwrap_or(0),
                    Err(_) => 0,
                };
                if answer != 1 {
                    let _ = this.update(cx, |this, cx| {
                        this.burning = false;
                        this.burn_changed(cx);
                        cx.notify();
                    });
                    return;
                }
                force = true;
            }
            let result = backend
                .run(move |b| async move { b.burn_to_ecu(Some(force)).await })
                .await
                .and_then(|r| r.map_err(String::from));
            #[cfg(debug_assertions)]
            eprintln!("[burn] {result:?}");
            let _ = this.update(cx, |this, cx| {
                this.burning = false;
                this.burn_changed(cx);
                match result {
                    Ok(()) => {
                        this.unburned = false;
                        this.burn_changed(cx);
                        notify::toast(w, Toast::Success, "Burned to the ECU", cx)
                    }
                    Err(e) => notify::error_dialog(
                        w,
                        "Couldn't burn",
                        "The ECU keeps running the changes, but they won't outlast a key-off.",
                        Some(e),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn window_handle(&self) -> AnyWindowHandle {
        self.window
    }

    pub fn set_sidebar_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.layout.sidebar_side = side;
        self.show_sidebar(true, cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// Opens or closes the sidebar, revealing it (or hiding it) with the
    /// design's panel motion; a closing sidebar is drawn until that ends.
    fn show_sidebar(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.layout.sidebar_visible == visible {
            return;
        }
        self.layout.sidebar_visible = visible;
        self.sidebar_run += 1;
        let run = self.sidebar_run;
        self.sidebar_motion = Some((visible, run));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(motion::paced(motion::PANEL))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.sidebar_motion.is_some_and(|(_, r)| r == run) {
                    this.sidebar_motion = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// "/": into the sidebar's search (showing the sidebar, and
    /// leaving a full-window Settings, if need be).
    pub fn search_sidebar(&mut self, cx: &mut Context<Self>) {
        self.leave_settings_window(cx);
        if !self.layout.sidebar_visible {
            self.show_sidebar(true, cx);
            self.save_layout(cx);
        }
        let filter = self.filter.clone();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                filter.update(cx, |input, cx| input.focus(window, cx))
            });
        });
        cx.notify();
    }

    /// Esc in the search: clear it and give the focus back.
    fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        window.focus(&self.focus, cx);
        self.refresh_tree(cx);
    }

    /// Enter in the search: open the first result.
    fn open_first_result(&mut self, cx: &mut Context<Self>) {
        if self.filter.read(cx).value().trim().is_empty() {
            return;
        }
        if let Some(id) = menu_tree::first_row(&self.found.nodes).map(|n| n.id.clone()) {
            self.open_node(&id, cx);
        }
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.show_sidebar(!self.layout.sidebar_visible, cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// Show or hide the AI assistant (⌘I); shown, its question field
    /// takes the keys.
    pub fn toggle_assistant(&mut self, cx: &mut Context<Self>) {
        // In its own window: that window comes forward.
        if self.layout.assistant_popped {
            self.focus_assistant(cx);
            return;
        }
        self.layout.assistant_open = !self.layout.assistant_open;
        self.save_layout(cx);
        if self.layout.assistant_open {
            self.focus_assistant(cx);
        }
        cx.notify();
    }

    fn focus_assistant(&mut self, cx: &mut Context<Self>) {
        let (assistant, handle) = (self.assistant.clone(), self.assistant_window_handle());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                assistant.update(cx, |a, cx| a.focus_input(window, cx))
            });
        });
    }

    /// Ask the assistant about a table (its toolbar's Ask button).
    pub fn ask_assistant(&mut self, title: String, cx: &mut Context<Self>) {
        self.layout.assistant_open = true;
        self.save_layout(cx);
        let (assistant, handle) = (self.assistant.clone(), self.assistant_window_handle());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                assistant.update(cx, |a, cx| a.ask_about(title, window, cx))
            });
        });
        cx.notify();
    }

    pub fn start_assistant_resize(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let side = crate::ui::SideColumn {
            open: true,
            width: self.layout.assistant_width,
        };
        self.assistant_drag = Some(crate::ui::SideDrag::start(x, &side));
        self.assistant.update(cx, |a, cx| a.set_dragging(true, cx));
        cx.notify();
    }

    pub fn set_assistant_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = crate::assistant::clamp_width(width);
        if width != self.layout.assistant_width {
            self.layout.assistant_width = width;
            if self.assistant_drag.is_none() {
                self.save_layout(cx);
            }
            cx.notify();
        }
    }

    /// The assistant's review changed: tables mark its cells.
    pub fn set_assistant_marks(
        &mut self,
        marks: Vec<(String, usize, usize, Option<bool>)>,
        cx: &mut Context<Self>,
    ) {
        if marks == self.assistant_marks {
            return;
        }
        self.assistant_marks = marks;
        for view in self.views.tables.values() {
            let marks = self.assistant_marks.clone();
            view.update(cx, |v, cx| v.set_proposed(marks, cx));
        }
        for (view, _) in self.views.dialogs.values() {
            let marks = self.assistant_marks.clone();
            view.update(cx, |v, cx| v.set_proposed(marks, cx));
        }
    }

    /// The assistant applied changes: they wait for a burn, and what's open
    /// reads them.
    pub(crate) fn assistant_wrote(&mut self, cx: &mut Context<Self>) {
        self.unburned = true;
        self.burn_changed(cx);
        self.refresh_undo(cx);
        self.reload_all(cx);
    }

    /// Whether a pane shows the Lua tab.
    fn lua_shown(&self) -> bool {
        self.panes.order().into_iter().any(|p| {
            self.panes
                .tabs(p)
                .and_then(|t| t.active())
                .is_some_and(|t| matches!(&t.content, Content::Tool { id } if id == views::LUA_TAB))
        })
    }

    /// What the assistant reads from the Lua tab, when one shows.
    pub fn lua_context(&self, cx: &App) -> Option<crate::lua_view::LuaContext> {
        if !self.lua_shown() {
            return None;
        }
        self.views
            .lua
            .as_ref()
            .map(|v| v.read(cx).assistant_context(cx))
    }

    /// The assistant wrote a script: into the Lua tab's editor (opened if
    /// it isn't), for the user to accept or reject.
    pub(crate) fn assistant_lua(
        &mut self,
        script: String,
        reason: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.lua_shown() {
            self.open_tool(views::LUA_TAB, cx);
        }
        // Opening the tab makes its view at once.
        if let Some(v) = &self.views.lua {
            v.update(cx, |v, cx| v.propose(script, reason, false, cx));
        }
    }

    /// Another app proposed a script over MCP. An open Lua tab takes it; when
    /// that isn't in front, a toast says so rather than taking the view away
    /// from someone who is driving. The tab takes a waiting one as it opens.
    fn lua_proposed(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = &self.views.lua {
            v.update(cx, |v, cx| v.take_proposal(cx));
        }
        if self.lua_shown() {
            return;
        }
        let me = cx.entity().downgrade();
        notify::toast_with_action(
            self.window,
            Toast::Info,
            "Another app proposed a Lua script",
            "Review",
            move |cx| {
                let _ = me.update(cx, |w, cx| w.open_tool(views::LUA_TAB, cx));
            },
            cx,
        );
    }

    /// Tell the assistant which project's chats to keep (none in the demo).
    fn sync_assistant_project(&mut self, cx: &mut Context<Self>) {
        let now = self.project.as_ref().and(self.project_key.clone());
        if now != self.assistant_project {
            self.assistant_project = now.clone();
            let assistant = self.assistant.clone();
            cx.defer(move |cx| assistant.update(cx, |a, cx| a.project_changed(now, cx)));
        }
    }

    fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = clamp_sidebar(width);
        if width != self.layout.sidebar_width {
            self.layout.sidebar_width = width;
            cx.notify();
        }
    }

    fn save_layout(&self, cx: &mut App) {
        if let Some(AppData(dir)) = cx.try_global::<AppData>() {
            if let Err(e) = self.layout.save(dir) {
                notify::toast(
                    self.window,
                    Toast::Warning,
                    format!("Couldn't save the window layout: {e}"),
                    cx,
                );
            }
        }
    }

    // ---- title bar -------------------------------------------------------

    fn title_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let fit = title_fit(
            f32::from(window.viewport_size().width),
            lt.look.text_size.scale(),
            self.menu_bar.is_some(),
        );
        let name = self.session_name().unwrap_or("LibreTune").to_string();
        let signature = self
            .project
            .as_ref()
            .map(|p| p.signature.clone())
            .or_else(|| {
                self.status
                    .as_ref()
                    .and_then(|s| s.signature.clone().or_else(|| s.ini_name.clone()))
            })
            .unwrap_or_else(|| {
                if self.welcome.is_some() {
                    "No project open".into()
                } else {
                    "Starting…".into()
                }
            });
        let open = self.welcome.is_none();
        let label = |on: bool, text: SharedString| on.then_some(text);
        let bar = TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(colors.chrome)
            .border_color(colors.border);
        // The menu bar fills what holds it, so it gets a box of its own
        // width: straight in the bar, it pushed everything else out of it.
        bar.when_some(self.menu_bar.clone(), |bar, menus| {
            bar.child(div().flex_none().h_full().child(menus))
        })
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(px(4.))
                .pr(px(10.))
                .child(
                    bar_button(
                        "toggle-sidebar",
                        match self.layout.sidebar_side {
                            Side::Left => icon::SIDEBAR,
                            Side::Right => icon::SIDEBAR_RIGHT,
                        },
                        None,
                        crate::keys::tip("Show or hide the sidebar", "view.toggle_sidebar", cx),
                        open,
                        &lt,
                    )
                    .when(open, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
                    }),
                )
                .child(hints::marked(
                    Spot::Projects,
                    self.project_switcher(name, signature, fit.signature, open, &lt, cx),
                ))
                // No Save button: changes are kept as they happen (M5).
                // The welcome screen has nothing to burn, undo or show.
                .when(!open, |row| {
                    row.child(div().flex_1().min_w_0()).child(search_button(
                        fit.search_prompt,
                        crate::keys::Shown::now(cx).first("view.command_palette"),
                        crate::i18n::language(cx),
                        &lt,
                    ))
                })
                .when(open, |row| {
                    row.child(hints::marked(
                        Spot::Burn,
                        burn_button(
                            "burn",
                            fit.burn_label,
                            self.connected(),
                            self.burning,
                            self.unburned,
                            crate::i18n::language(cx),
                            &lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.burn(cx))),
                    ))
                    .when(fit.history, |row| {
                        // Undo and redo walk the tune's change history, or
                        // the open table's own steps (as Cmd+Z does).
                        let (can_undo, can_redo) = self.undo_buttons(cx);
                        let undo_says = if self.undo_incomplete && !can_undo {
                            crate::history_view::UNDO_OFF
                        } else {
                            "Undo"
                        };
                        row.child(bar_separator(&lt))
                            .child(
                                bar_button("undo", icon::UNDO, None, undo_says, can_undo, &lt)
                                    .when(can_undo, |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.walk_from_bar(true, cx)
                                        }))
                                    }),
                            )
                            .child(
                                bar_button("redo", icon::REDO, None, "Redo", can_redo, &lt).when(
                                    can_redo,
                                    |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.walk_from_bar(false, cx)
                                        }))
                                    },
                                ),
                            )
                    })
                    .child(bar_separator(&lt))
                    .child(
                        bar_button(
                            "dashboard",
                            icon::DASHBOARD,
                            label(fit.view_labels, crate::i18n::t(cx, "common:bar.dashboard")),
                            crate::i18n::t(cx, "common:bar.dashboardTip"),
                            true,
                            &lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.panes.open(Content::Dashboard, "Dashboard");
                            this.panes_changed(cx);
                        })),
                    )
                    .child(hints::marked(
                        Spot::AutoTune,
                        bar_button(
                            "autotune",
                            icon::AUTOTUNE,
                            label(fit.view_labels, crate::i18n::t(cx, "common:bar.autotune")),
                            crate::i18n::t(cx, "common:bar.autotuneTip"),
                            true,
                            &lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_tool("autotune", cx))),
                    ))
                    .child(hints::marked(
                        Spot::Log,
                        bar_button(
                            "log",
                            icon::LOG,
                            label(fit.view_labels, crate::i18n::t(cx, "common:bar.log")),
                            crate::keys::tip(
                                &crate::i18n::t(cx, "common:bar.logTip"),
                                "log.record",
                                cx,
                            ),
                            true,
                            &lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_log(cx))),
                    ))
                    .child(div().flex_1().min_w_0())
                    .child(hints::marked(
                        Spot::Search,
                        search_button(
                            fit.search_prompt,
                            crate::keys::Shown::now(cx).first("view.command_palette"),
                            crate::i18n::language(cx),
                            &lt,
                        ),
                    ))
                    .child(
                        bar_button(
                            "toggle-assistant",
                            icon::SPARKLES,
                            None,
                            crate::keys::tip(
                                &crate::i18n::t(cx, "common:bar.assistantTip"),
                                "view.toggle_assistant",
                                cx,
                            ),
                            true,
                            &lt,
                        )
                        .when(
                            self.layout.assistant_open || self.layout.assistant_popped,
                            |b| b.bg(lt.colors.accent_tint).text_color(lt.colors.accent),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_assistant(cx))),
                    )
                }),
        )
    }

    // ---- sidebar ---------------------------------------------------------

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let nodes = self.nodes.clone();
        let active_target = match self.panes.active_content() {
            Some(Content::Ini { target, .. }) => Some(target.clone()),
            _ => None,
        };
        let row_size = lt.text(text::ROW);
        let row_height = lt.metrics.tree;
        let any_open = !self.open_folders.is_empty();
        let query = self.filter.read(cx).value().trim().to_string();
        let inside = Rc::new(self.found.inside.clone());
        let results = (!query.is_empty()).then(|| match self.found.rows {
            0 => format!("No results for “{query}”"),
            1 => "1 result".to_string(),
            n => format!("{n} results"),
        });
        let caption = lt.text(text::CAPTION);
        let resize_handle = self.resize_handle(&lt, cx);
        let tree_motion = Rc::new(
            self.tree_motion
                .as_ref()
                .map(|m| (m.entering, m.run, m.rows.clone())),
        );
        let on_right = self.layout.sidebar_side == Side::Right;
        v_flex()
            .relative()
            .w(px(self.layout.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .bg(colors.panel)
            .when(on_right, |s| s.border_l_1())
            .when(!on_right, |s| s.border_r_1())
            .border_color(colors.border)
            .gap(px(8.))
            .px(px(8.))
            .py(px(10.))
            .child(hints::spot(Spot::Sidebar))
            .child(
                h_flex()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(30.))
                            .pl(px(10.))
                            .gap(px(4.))
                            .border_1()
                            .border_color(colors.border)
                            .rounded(px(7.))
                            .bg(colors.bg)
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.faint)
                            .child(
                                Icon::empty()
                                    .path(icon::SEARCH)
                                    .size(px(14.))
                                    .text_color(colors.faint),
                            )
                            .child(
                                Input::new(&self.filter)
                                    .appearance(false)
                                    .cleanable(true)
                                    .h(px(28.)),
                            )
                            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                                this.leave_search(window, cx)
                            })),
                    )
                    .child(
                        bar_button(
                            "expand-all",
                            if any_open {
                                icon::COLLAPSE_ALL
                            } else {
                                icon::EXPAND_ALL
                            },
                            None,
                            if any_open {
                                "Collapse all"
                            } else {
                                "Expand all"
                            },
                            true,
                            &lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_expand_all(cx))),
                    ),
            )
            .children(results.map(|line| {
                div()
                    .px(px(10.))
                    .text_size(caption)
                    .text_color(colors.faint)
                    .child(line)
            }))
            .child(div().flex_1().min_h_0().child(tree(
                &self.tree,
                move |ix, entry, _selected, _window, _cx| {
                    let item = entry.item();
                    let id = item.id.to_string();
                    let node = menu_tree::find(&nodes, &id);
                    let kind = node.map(|n| n.kind).unwrap_or(Kind::Group);
                    let enabled = node.is_none_or(|n| n.enabled);
                    let active = kind != Kind::Group
                        && node.is_some_and(|n| Some(&n.target) == active_target.as_ref());
                    let top_group = kind == Kind::Group && entry.depth() == 0;
                    let icon_color = if active { colors.accent } else { colors.faint };
                    let label = item.label.clone();
                    let row_icon = row_icon(kind, &label);
                    let ranges = menu_tree::match_ranges(&label, &query);
                    let mark = HighlightStyle {
                        color: Some(colors.accent),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    };
                    let label = StyledText::new(label)
                        .with_highlights(ranges.into_iter().map(|r| (r, mark)));
                    let found_inside = inside.get(&id).cloned();
                    let searched = found_inside.is_some();
                    let this = this.clone();
                    // A row a folder is adding or removing comes or goes.
                    let moving = tree_motion
                        .as_ref()
                        .as_ref()
                        .and_then(|(entering, run, rows)| {
                            rows.get(&id).map(|i| (*entering, *run, *i))
                        });
                    ListItem::new(ix)
                        .h(px(row_height))
                        .p_0()
                        .rounded(px(6.))
                        .child(tree_row_motion(
                            moving,
                            &id,
                            // The open page's highlight is on the content,
                            // so it comes and goes with the row.
                            // The row's height, not h_full: the list item
                            // wraps its children in a box of its own height,
                            // so the highlight came out narrower than hover's.
                            h_flex()
                                .w_full()
                                .h(px(row_height))
                                .rounded(px(6.))
                                .when(active, |row| row.bg(colors.accent_tint))
                                .gap(px(8.))
                                .pl(px(8. + entry.depth() as f32 * TREE_INDENT))
                                .pr(px(8.))
                                .text_size(row_size)
                                .text_color(if enabled { colors.text } else { colors.faint })
                                .when(top_group || active, |row| {
                                    row.font_weight(FontWeight::SEMIBOLD)
                                })
                                .child(
                                    Icon::empty()
                                        .path(row_icon)
                                        .size(px(15.))
                                        .text_color(icon_color),
                                )
                                .child(
                                    div()
                                        .when(searched, |d| d.max_w(relative(0.66)))
                                        .when(!searched, |d| d.flex_1())
                                        .min_w_0()
                                        .truncate()
                                        .child(label),
                                )
                                // Found by a field inside it: which one.
                                // Its name keeps up to two thirds of the row;
                                // the field gives way first.
                                .when_some(found_inside, |row, field| {
                                    let ranges = menu_tree::match_ranges(&field, &query);
                                    row.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(caption)
                                            .text_color(colors.muted)
                                            .font_weight(FontWeight::NORMAL)
                                            .child(StyledText::new(field).with_highlights(
                                                ranges.into_iter().map(|r| (r, mark)),
                                            )),
                                    )
                                }),
                        ))
                        .on_click(move |_, _, cx| {
                            let id = id.clone();
                            let _ = this.update(cx, |w, cx| w.open_node(&id, cx));
                        })
                },
            )))
            .child(resize_handle)
    }

    /// The sidebar's right edge: drag to resize, double-click for the
    /// default width.
    fn resize_handle(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let grip = lt.colors.accent.opacity(0.5);
        div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            // On the sidebar's inner edge, whichever side it is on.
            .when(self.layout.sidebar_side == Side::Left, |d| d.right_0())
            .when(self.layout.sidebar_side == Side::Right, |d| d.left_0())
            .w(px(5.))
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(move |s| s.bg(grip))
            .when(self.resizing, move |d| d.bg(grip))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.resizing = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                if event.click_count() >= 2 {
                    this.set_sidebar_width(SIDEBAR_DEFAULT, cx);
                    this.save_layout(cx);
                }
            }))
    }

    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.assistant_drag.take().is_some() {
            self.assistant.update(cx, |a, cx| a.set_dragging(false, cx));
            self.save_layout(cx);
            cx.notify();
        }
        if self.resizing {
            self.resizing = false;
            self.save_layout(cx);
            cx.notify();
        }
        if self.resizing_split.take().is_some() {
            self.panes_changed(cx);
        }
    }

    // ---- tabs and content ------------------------------------------------

    // ---- editor: tiled panes of tabs (#424) ------------------------------

    /// A node of the pane tree: a pane, or two sides with a divider.
    fn node(
        &mut self,
        node: &panes::Node,
        path: Vec<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (axis, ratio, first, second) = match node {
            panes::Node::Pane(id) => return self.pane(*id, window, cx).into_any_element(),
            panes::Node::Split {
                axis,
                ratio,
                first,
                second,
            } => (*axis, *ratio, first, second),
        };
        let first = self.node(first, [path.as_slice(), &[false]].concat(), window, cx);
        let second = self.node(second, [path.as_slice(), &[true]].concat(), window, cx);
        let divider = self.divider(path.clone(), axis, cx);
        let bounds = self.split_bounds.clone();
        let row = axis == Axis::Row;
        let side = |d: Div| d.min_w_0().min_h_0().overflow_hidden();
        let container = if row { h_flex() } else { v_flex() };
        container
            .relative()
            .size_full()
            // Note where this split is, to turn a divider drag into a ratio.
            .child(
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(path, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                side(div().flex_shrink_0())
                    .when(row, |d| d.h_full().w(relative(ratio)))
                    .when(!row, |d| d.w_full().h(relative(ratio)))
                    .child(first),
            )
            .child(divider)
            .child(
                side(div().flex_1())
                    .when(row, |d| d.h_full())
                    .when(!row, |d| d.w_full())
                    .child(second),
            )
            .into_any_element()
    }

    /// The line between two panes: drag to resize, double-click for half
    /// and half.
    fn divider(&self, path: Vec<bool>, axis: Axis, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Lt::get(cx).colors;
        let dragging = self
            .resizing_split
            .as_ref()
            .is_some_and(|(p, _)| *p == path);
        let row = axis == Axis::Row;
        let grip = colors.accent.opacity(0.5);
        let id: SharedString = format!(
            "divider-{}",
            path.iter()
                .map(|s| if *s { '1' } else { '0' })
                .collect::<String>()
        )
        .into();
        let down_path = path.clone();
        div()
            .id(id)
            .flex()
            .flex_shrink_0()
            .justify_center()
            .when(row, |d| {
                d.w(px(5.)).h_full().cursor(CursorStyle::ResizeLeftRight)
            })
            .when(!row, |d| {
                d.h(px(5.))
                    .w_full()
                    .flex_col()
                    .cursor(CursorStyle::ResizeUpDown)
            })
            .bg(colors.chrome)
            .hover(move |s| s.bg(grip))
            .when(dragging, move |d| d.bg(grip))
            .child(
                div()
                    .bg(colors.border)
                    .when(row, |d| d.w(px(1.)).h_full())
                    .when(!row, |d| d.h(px(1.)).w_full()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.resizing_split = Some((down_path.clone(), axis));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() >= 2 {
                    this.panes.set_ratio(&path, 0.5);
                    this.panes_changed(cx);
                }
            }))
    }

    fn drag_divider(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((path, axis)) = self.resizing_split.clone() else {
            return;
        };
        let Some(b) = self.split_bounds.borrow().get(&path).copied() else {
            return;
        };
        let ratio = match axis {
            Axis::Row => (position.x - b.origin.x) / b.size.width,
            Axis::Column => (position.y - b.origin.y) / b.size.height,
        };
        self.panes.set_ratio(&path, ratio);
        cx.notify();
    }

    fn resizing_split_axis(&self) -> Option<Axis> {
        self.resizing_split.as_ref().map(|(_, axis)| *axis)
    }

    /// One pane: its tab strip over the active tab's page. A tab dragged
    /// over the page shows where it would land: an edge splits the pane,
    /// the middle moves the tab in.
    fn pane(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let tab_bar = self.tab_bar(id, &lt, window, cx);
        let content = self.content(id, &lt, cx);
        let zone = self
            .drop_target
            .filter(|(pane, _)| *pane == id && cx.has_active_drag())
            .map(|(_, zone)| zone);
        let key = id as usize;
        v_flex()
            .id(("pane", key))
            .size_full()
            .min_w_0()
            .min_h_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.panes.focused() != id {
                        this.panes.focus(id);
                        this.panes_changed(cx);
                    }
                }),
            )
            .child(tab_bar)
            .child(
                div()
                    .id(("pane-body", key))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move::<DraggedTab>(cx.listener(
                        move |this, event: &DragMoveEvent<DraggedTab>, _, cx| {
                            let b = event.bounds;
                            let at = event.event.position;
                            let target = if b.contains(&at) {
                                let x = (at.x - b.origin.x) / b.size.width;
                                let y = (at.y - b.origin.y) / b.size.height;
                                Some((id, drop_zone(x, y)))
                            } else if this.drop_target.is_some_and(|(p, _)| p == id) {
                                None
                            } else {
                                return;
                            };
                            if this.drop_target != target {
                                this.drop_target = target;
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                        let zone = this
                            .drop_target
                            .take()
                            .filter(|(p, _)| *p == id)
                            .map_or(Zone::Center, |(_, zone)| zone);
                        let from = (dragged.pane, dragged.index);
                        match zone {
                            Zone::Center => this.panes.move_tab(from, id, usize::MAX),
                            Zone::Edge(edge) => {
                                this.panes.split(from, id, edge);
                            }
                        }
                        this.panes_changed(cx);
                    }))
                    .child(
                        div()
                            .id(("pane-scroll", key))
                            .size_full()
                            .overflow_y_scrollbar()
                            // Switching tabs shows the content at once (the
                            // user found a fade-in in the way).
                            .child(div().size_full().child(content)),
                    )
                    .when_some(zone, |d, zone| {
                        d.child(fade_in(
                            format!("drop-{id}-{zone:?}"),
                            drop_preview(zone, &lt),
                        ))
                    }),
            )
    }

    fn tab_bar(
        &mut self,
        pane: PaneId,
        lt: &Lt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = lt.colors;
        let strip = self.panes.tabs(pane).cloned().unwrap_or_else(Tabs::empty);
        let (tabs, active) = (strip.all().to_vec(), strip.active_index());
        let busy: Vec<Option<&'static str>> = tabs.iter().map(|t| self.tab_busy(t, cx)).collect();
        // The focused pane's active tab has the accent underline; with
        // several panes, the others' is quieter.
        let underline = if self.panes.focused() == pane {
            colors.accent
        } else {
            colors.border_strong
        };
        // Bring the active tab into view when it changes (opened, cycled
        // to, or moved); the strip scrolls sideways when the tabs overflow.
        let scroll = self.tab_scroll.entry(pane).or_default().clone();
        let key = (active, tabs.len());
        if self.tab_scrolled_to.get(&pane) != Some(&key) {
            scroll.scroll_to_item(active);
            self.tab_scrolled_to.insert(pane, key);
        }
        // More tabs than fit: a ▾ at the end lists them all.
        let overflowing = scroll.max_offset().x > px(0.);
        let tab_list = overflowing.then(|| self.tab_list(pane, lt, cx));
        let count = tabs.len();
        // The underline slides from tab to tab.
        let slide = sliding(
            format!("tab-underline-{pane}"),
            MotionAxis::Horizontal,
            (count > 0).then_some(active),
            count,
            window,
            cx,
        );
        let measured = slide.measured();
        let measure = slide.measure();
        let underline_piece = slide.piece(div().bottom_0().h(px(2.)).bg(underline), 0.);
        let workspace = cx.entity().downgrade();
        let items = tabs.iter().enumerate().map(|(i, tab)| {
            let is_active = i == active;
            let closable = !tab.pinned;
            let pinned = tab.pinned;
            let menu = TabMenu {
                duplicate: self.duplicable(tab),
                pinned,
                left: strip.can_shift(i, false),
                right: strip.can_shift(i, true),
                new_pane: tabs.len() >= 2,
                close: true,
                close_others: strip.can_close_others(i),
            };
            let workspace = workspace.clone();
            let dragged = DraggedTab {
                pane,
                index: i,
                title: tab.label().into(),
                icon: self.tab_icon(tab),
                lt: lt.clone(),
            };
            h_flex()
                .id(("tab", i))
                .relative()
                .flex_shrink_0()
                .h_full()
                .gap(px(8.))
                .px(px(12.))
                .border_r_1()
                .border_color(colors.border)
                .text_size(lt.text(text::CONTROL))
                .whitespace_nowrap()
                .when(is_active, |t| t.bg(colors.panel).text_color(colors.text))
                .when(is_active && !measured, |t| {
                    t.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(2.))
                            .bg(underline),
                    )
                })
                .when(!is_active, |t| {
                    t.text_color(colors.muted)
                        .hover(|s| s.text_color(colors.text))
                })
                .child(
                    Icon::empty()
                        .path(self.tab_icon(tab))
                        .size(px(14.))
                        .text_color(if is_active {
                            colors.accent
                        } else {
                            colors.faint
                        }),
                )
                .child(tab.label())
                .when_some(busy[i], |t, what| {
                    t.child(crate::ui::busy_badge(("tab-busy", i), what, lt))
                })
                // A pinned tab shows a pin where the × would be; it unpins.
                .when(pinned, |t| {
                    t.child(
                        div()
                            .id(("unpin-tab", i))
                            .flex()
                            .rounded(px(4.))
                            .text_color(colors.faint)
                            .hover(|s| s.bg(colors.raised).text_color(colors.text))
                            .child(Icon::empty().path(icon::PIN).size(px(13.)))
                            .tooltip(|window, cx| Tooltip::new("Unpin").build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.tab_command(pane, i, TabCommand::Pin(false), cx);
                            })),
                    )
                })
                // The active tab can pop out into a window of its own.
                .when(is_active && tab.content != Content::NewTab, |t| {
                    t.child(
                        div()
                            .id(("pop-out-tab", i))
                            .flex()
                            .rounded(px(4.))
                            .text_color(colors.faint)
                            .hover(|s| s.bg(colors.raised).text_color(colors.text))
                            .child(Icon::empty().path(icon::EXTERNAL).size(px(12.)))
                            .tooltip(|window, cx| {
                                Tooltip::new("Open in New Window").build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.tab_command(pane, i, TabCommand::PopOut, cx);
                            })),
                    )
                })
                .when(closable, |t| {
                    t.child(
                        div()
                            .id(("close-tab", i))
                            .flex()
                            .rounded(px(4.))
                            .text_color(colors.faint)
                            .hover(|s| s.bg(colors.raised).text_color(colors.text))
                            .child(Icon::empty().path(icon::CLOSE).size(px(13.)))
                            .tooltip({
                                let tip = crate::keys::tip("Close", "tabs.close", cx);
                                move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_tabs(pane, Closing::One(i), cx);
                            })),
                    )
                })
                // Middle-click closes, as in browsers (not a pinned tab).
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| {
                        if closable {
                            this.close_tabs(pane, Closing::One(i), cx);
                        }
                    }),
                )
                // A double click pops it out, as in the Tauri app.
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        this.tab_command(pane, i, TabCommand::PopOut, cx);
                        return;
                    }
                    this.panes.activate(pane, i);
                    this.panes_changed(cx);
                }))
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                .drag_over::<DraggedTab>(move |style, _, _, _| style.bg(colors.accent_tint))
                .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                    this.drop_target = None;
                    this.panes.move_tab((dragged.pane, dragged.index), pane, i);
                    this.panes_changed(cx);
                }))
                .context_menu({
                    let lt = lt.clone();
                    move |popup, _, _| menu.build(popup, &lt, &workspace, pane, i)
                })
        });
        h_flex()
            .relative()
            .h(px(lt.metrics.tab))
            .flex_shrink_0()
            .bg(colors.chrome)
            .when(self.panes.focused() == pane, |b| {
                b.child(hints::spot(Spot::Tabs))
            })
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .id("tab-strip")
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .relative()
                    .child(
                        h_flex()
                            .h_full()
                            .flex_shrink_0()
                            .on_children_prepainted(measure)
                            .children(items),
                    )
                    .child(
                        div().flex_shrink_0().px(px(4.)).child(
                            crate::ui::icon_path_button(
                                ("new-tab", pane as usize),
                                icon::ADD,
                                crate::keys::tip("New Tab", "tabs.new", cx),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.panes.focus(pane);
                                    this.open_new_tab(cx);
                                },
                            )),
                        ),
                    )
                    .children(underline_piece)
                    // The empty space after the last tab: dropping here moves a tab last.
                    .child(
                        div()
                            .id("tab-strip-end")
                            .flex_1()
                            .min_w(px(32.))
                            .h_full()
                            // A double click on the empty strip opens a new tab.
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                if event.click_count() == 2 {
                                    this.panes.focus(pane);
                                    this.open_new_tab(cx);
                                }
                            }))
                            .drag_over::<DraggedTab>(move |style, _, _, _| {
                                style.bg(colors.accent_tint)
                            })
                            .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                                this.drop_target = None;
                                this.panes
                                    .move_tab((dragged.pane, dragged.index), pane, count);
                                this.panes_changed(cx);
                            })),
                    ),
            )
            .children(tab_list)
    }

    /// Whether a second copy of `tab` is any use: a table's, or a dialog's
    /// that shows a table (until M3 builds dialogs).
    fn duplicable(&self, tab: &Tab) -> bool {
        tab.duplicable()
            || matches!(&tab.content, Content::Ini { kind: Kind::Dialog, target }
                if matches!(self.views.dialog_tables.get(target), Some(Some(_))))
    }

    /// Do what a tab's menu (or its pin) asks.
    fn tab_command(
        &mut self,
        pane: PaneId,
        index: usize,
        command: TabCommand,
        cx: &mut Context<Self>,
    ) {
        let changed = match command {
            TabCommand::Duplicate => {
                let ok = self
                    .panes
                    .tabs(pane)
                    .and_then(|t| t.all().get(index))
                    .is_some_and(|t| self.duplicable(t));
                // A duplicated Log starts as its source is: its log, lanes,
                // stretch and panel.
                let log = self
                    .panes
                    .tabs(pane)
                    .and_then(|t| t.all().get(index))
                    .filter(|t| t.content == Content::Log)
                    .and_then(|t| self.views.logs.get(&t.copy))
                    .map(|v| v.read(cx).state(cx));
                let done = ok && self.panes.duplicate(pane, index);
                if done {
                    if let Some(state) = log {
                        self.panes_changed(cx);
                        if let Some(view) = self.log_view_in_front() {
                            view.update(cx, |v, cx| v.restore_copy(state, cx));
                        }
                        self.log_tabs_changed(cx);
                        return;
                    }
                }
                done
            }
            TabCommand::Pin(pinned) => {
                self.panes.set_pinned(pane, index, pinned);
                true
            }
            TabCommand::Shift(forward) => self.panes.shift(pane, index, forward),
            TabCommand::NewPane => self.panes.split((pane, index), pane, Edge::Right),
            TabCommand::PopOut => self.panes.pop_out(pane, index),
            TabCommand::Close => {
                self.close_tabs(pane, Closing::One(index), cx);
                false
            }
            TabCommand::CloseOthers => {
                self.close_tabs(pane, Closing::Others(index), cx);
                false
            }
        };
        if changed {
            self.panes_changed(cx);
        }
    }

    /// The ▾ at the end of an overflowing tab strip: every tab of the pane,
    /// to pick one or close it.
    fn tab_list(&self, pane: PaneId, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let lt = lt.clone();
        Popover::new(("tab-list", pane as usize))
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new(("tab-list-button", pane as usize))
                    .ghost()
                    .small()
                    .icon(Icon::empty().path(icon::TAB_LIST))
                    .tooltip("All tabs"),
            )
            .trigger_style(
                StyleRefinement::default()
                    .mx(px(4.))
                    .text_color(colors.muted),
            )
            .content(move |_, _, cx| tab_list_rows(&this, pane, &lt, cx))
    }

    fn content(&self, pane: PaneId, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.panes.tabs(pane).and_then(|t| t.active()).cloned();
        self.tab_body(tab, lt, cx)
    }

    /// A tab's page (none: an empty pane's), in a pane or a pop-out.
    fn tab_body(&self, tab: Option<Tab>, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        if tab.as_ref().is_some_and(|t| t.content == Content::NewTab) {
            return match &self.new_tab {
                Some(view) => view.clone().into_any_element(),
                None => div().size_full().bg(lt.colors.bg).into_any_element(),
            };
        }
        // The Log tab lays itself out: its page, or a log edge to edge.
        if let Some(t) = tab.as_ref().filter(|t| t.content == Content::Log) {
            return match self.views.logs.get(&t.copy) {
                Some(view) => view.clone().into_any_element(),
                None => div().size_full().bg(lt.colors.bg).into_any_element(),
            };
        }
        // The Trigger and CAN bus tabs too.
        if let Some(t) = tab.as_ref().filter(|t| {
            matches!(&t.content, Content::Tool { id } if id == views::TRIGGER_TAB || id == views::CAN_TAB || id == views::LINK_TAB || id == views::AUTOTUNE_TAB || id == views::DELAY_TAB || id == views::CONSOLE_TAB || id == views::LUA_TAB || id == views::MATH_TAB || id == views::PLUGINS_TAB || id == views::DYNO_TAB || id == views::MANUAL_TAB || id == views::GUIDE_TAB || id == views::FIRMWARE_TAB || id == views::COMPARE_TAB || id == views::DIFF_TAB)
        }) {
            return self
                .tab_view(t)
                .unwrap_or_else(|| div().size_full().bg(lt.colors.bg).into_any_element());
        }
        // Settings brings its own layout, edge to edge.
        if tab.as_ref().is_some_and(|t| t.content == Content::Settings) {
            return match &self.settings {
                Some(view) => view
                    .clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element(),
                None => div().size_full().bg(lt.colors.bg).into_any_element(),
            };
        }
        let page = match tab {
            Some(tab)
                if !self.tune_has_values
                    && matches!(
                        tab.content,
                        Content::Ini {
                            kind: Kind::Table | Kind::Curve | Kind::Dialog,
                            ..
                        }
                    ) =>
            {
                self.no_tune(&tab.title, lt, cx)
            }
            // The last pane can't close, so ⌘W is said only with others.
            None if self.panes.count() < 2 => v_flex()
                .gap(px(12.))
                .max_w(px(640.))
                .child(page_heading(
                    "Nothing open",
                    "Open something from the sidebar, the Dashboard from the title bar, or a new tab with +.",
                    lt,
                ))
                .into_any_element(),
            None => v_flex()
                .gap(px(12.))
                .max_w(px(640.))
                .child(page_heading(
                    "Empty pane",
                    "Open something from the sidebar, or drag a tab here.",
                    lt,
                ))
                .child(note("⌘W closes this pane.", lt))
                .into_any_element(),
            Some(tab) => match (self.tab_view(&tab), tab.content) {
                (Some(view), _) => view,
                (None, Content::Dashboard) => self.dash.clone().into_any_element(),
                (None, Content::Ini { kind, target }) => {
                    placeholder(&tab.title, kind, &target, lt).into_any_element()
                }
                (None, Content::Tool { id }) => v_flex()
                    .gap(px(12.))
                    .max_w(px(640.))
                    .child(page_heading(tab.title.clone(), "Tool", lt))
                    .child(note(tool_arrives(&id), lt))
                    .into_any_element(),
                // Drawn edge to edge above.
                // Drawn edge to edge above, or its view is on its way.
                (None, Content::Settings | Content::NewTab | Content::Log) => {
                    div().into_any_element()
                }
            },
        };
        v_flex()
            .size_full()
            .px(px(20.))
            .py(px(18.))
            .gap(px(12.))
            .bg(lt.colors.bg)
            .child(page)
            .into_any_element()
    }

    // ---- status bar ------------------------------------------------------

    fn status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let rate = self.rate.per_second(Instant::now());
        let demo = self.status.as_ref().is_some_and(|s| s.demo_mode);
        let (color, state) = match (&self.error, rate > 0) {
            _ if self.link == Link::Connecting => (
                colors.warn,
                crate::i18n::t(cx, "common:state.connecting").to_string(),
            ),
            _ if matches!(self.link, Link::Syncing(_)) => {
                let Link::Syncing(p) = self.link else {
                    unreachable!()
                };
                (
                    colors.warn,
                    crate::i18n::tf(cx, "common:bar.readingTune", &[("percent", &p.to_string())])
                        .to_string(),
                )
            }
            (Some(e), _) => (colors.danger, e.clone()),
            (None, true) if demo => (
                colors.ok,
                crate::i18n::t(cx, "common:bar.demoEcu").to_string(),
            ),
            (None, true) => match self.partial_sync {
                Some((read, of)) => (
                    colors.warn,
                    crate::i18n::tf(
                        cx,
                        "common:bar.pagesRead",
                        &[("read", &read.to_string()), ("of", &of.to_string())],
                    )
                    .to_string(),
                ),
                None => (
                    colors.ok,
                    crate::i18n::t(cx, "common:state.connected").to_string(),
                ),
            },
            (None, false) => match self.auto_connects() {
                Some(port) if self.watch.waiting() && !demo => (
                    colors.faint,
                    crate::i18n::tf(cx, "common:bar.waitingFor", &[("port", &port)]).to_string(),
                ),
                _ => (
                    colors.faint,
                    crate::i18n::t(cx, "common:bar.notConnected").to_string(),
                ),
            },
        };
        let prefs = Units::get(cx);
        let channels = self
            .channels
            .iter()
            .map(|name| {
                let label = channel_label(name, &self.gauges, &self.channel_info);
                let (value, units) = shown(
                    self.values.get(name).copied(),
                    channel_units(name, &self.gauges, &self.channel_info),
                    None,
                    &prefs,
                );
                (label, format!("{value} {units}").trim_end().to_string())
            })
            .collect::<Vec<_>>();
        // Readings that don't fit wrap onto a second line, which is hidden,
        // so a narrow window drops whole readings instead of cutting one.
        let channels = h_flex()
            .flex_1()
            .min_w_0()
            .h(px(28.))
            .flex_wrap()
            .justify_end()
            .content_start()
            .overflow_hidden()
            .children(channels.into_iter().enumerate().map(|(i, (label, value))| {
                h_flex()
                    .h(px(28.))
                    .flex_shrink_0()
                    .gap(px(6.))
                    .when(i > 0, |c| {
                        c.pl(px(6.))
                            .child(div().text_color(colors.faint).child("·"))
                    })
                    .child(label)
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_color(colors.text)
                            .child(value),
                    )
            }));
        h_flex()
            .h(px(28.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(14.))
            .bg(colors.chrome)
            .border_t_1()
            .border_color(colors.border)
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .whitespace_nowrap()
            .relative()
            .child(hints::spot(Spot::Status))
            .child(hints::marked(
                Spot::Link,
                h_flex()
                    .id("status-link")
                    .gap(px(6.))
                    .child(dot(color))
                    .child(state)
                    // Not connected: pressing it connects.
                    .when(self.project.is_some() && !self.connected(), |s| {
                        s.cursor_pointer()
                            .hover(|s| s.text_color(colors.text))
                            .tooltip(|window, cx| Tooltip::new("Connect…").build(window, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.open_connect(cx)))
                    }),
            ))
            .child(channels)
            .child(
                div()
                    .font_family(text::NUM_FONT)
                    .child(format!("{rate} Hz")),
            )
            // Changes the ECU would lose at power-off: said where it's
            // seen, with why to burn on hover.
            .when(self.unburned && self.ecu_connected(), |bar| {
                bar.child(
                    pill(
                        colors.warn,
                        crate::i18n::t(cx, "common:bar.notBurned"),
                        true,
                        &lt,
                    )
                    .text_color(colors.text)
                    .id("status-unburned")
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t(cx, "common:bar.burnWhy")).build(window, cx)
                    }),
                )
            })
            .child({
                // A pill like the connection's: a faint dot when idle, a
                // blinking red one while recording.
                let (recording, ms) = self.logging.unwrap_or((false, 0));
                let color = match (recording, logging_dot_lit(recording, ms)) {
                    (false, _) => colors.faint,
                    (true, true) => colors.danger,
                    (true, false) => colors.danger.opacity(0.25),
                };
                // Clicking it opens the Log tab.
                let tip = crate::i18n::t(cx, "common:bar.openLogTab");
                let label = match logging_label(recording, ms).strip_prefix("Logging ") {
                    Some(time) => crate::i18n::tf(cx, "common:bar.logging", &[("time", time)]),
                    None => crate::i18n::t(cx, "common:bar.notLogging"),
                };
                pill(color, label, true, &lt)
                    .when(recording, |p| p.text_color(colors.text))
                    .id("status-logging")
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.raised))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.open_log(cx)))
            })
            .children(crate::about::put_off(cx).map(|release| {
                let tip = format!("{} is available", release.title());
                h_flex()
                    .id("status-update")
                    .flex_none()
                    .h(px(20.))
                    .px(px(9.))
                    .gap(px(6.))
                    .rounded_full()
                    .bg(colors.accent_tint)
                    .text_color(colors.text)
                    .cursor_pointer()
                    .child(
                        Icon::empty()
                            .path(icon::DOWNLOAD)
                            .size(px(12.))
                            .text_color(colors.accent),
                    )
                    .child("Update available")
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(|_, _, cx| crate::about::ask_again(cx))
            }))
            .children(self.guide_chip().map(|(step, number, of)| {
                let next = crate::guide_view::next_label(step);
                h_flex()
                    .id("status-guide")
                    .flex_none()
                    .h(px(20.))
                    .pl(px(5.))
                    .pr(px(9.))
                    .gap(px(7.))
                    .rounded_full()
                    .bg(colors.accent_tint)
                    .text_color(colors.text)
                    .cursor_pointer()
                    .child(crate::ui::progress_ring(
                        (number - 1) as f32 / of as f32,
                        13.,
                        &lt,
                    ))
                    .child(format!("Next: {next}"))
                    .child(
                        div()
                            .text_color(colors.muted)
                            .child(format!("Step {number} of {of}")),
                    )
                    .tooltip(|window, cx| Tooltip::new("Open Start Here").build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_here(cx);
                        if let Some(view) = &this.views.guide {
                            view.update(cx, |v, cx| v.show(None, false, cx));
                        }
                    }))
            }))
            .child(
                div()
                    .id("app-version")
                    .child(concat!("v", env!("LIBRETUNE_VERSION")))
                    .tooltip(|window, cx| {
                        Tooltip::new(concat!(
                            "LibreTune v",
                            env!("LIBRETUNE_VERSION"),
                            " (build ",
                            env!("LIBRETUNE_BUILD_ID"),
                            ")"
                        ))
                        .build(window, cx)
                    }),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The sidebar's scroll as it was left, once its tree is long enough.
        self.sidebar_scroll.apply(window);
        self.sync_assistant_project(cx);
        let lua = self.lua_shown();
        let assistant = self.assistant.clone();
        if assistant.read(cx).lua_front != lua {
            cx.defer(move |cx| assistant.update(cx, |a, cx| a.set_lua_front(lua, cx)));
        }
        let lt = Lt::get(cx).clone();
        let title_bar = self.regions.title.clone().cached(
            StyleRefinement::default()
                .w_full()
                .flex_shrink_0()
                .h(px(TITLE_BAR_HEIGHT)),
        );
        let body = match self.settings.as_ref().filter(|_| !self.settings_in_tab()) {
            _ if self.settings.is_none() && self.welcome.is_some() => {
                let (welcome, _) = self.welcome.as_ref().expect("checked");
                div()
                    .flex_1()
                    .min_h_0()
                    .child(welcome.clone())
                    .into_any_element()
            }
            Some(settings) => h_flex()
                .flex_1()
                .min_h_0()
                .child(
                    settings
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
                .into_any_element(),
            None => {
                // A closing sidebar is still drawn while it slides away.
                let closing = matches!(self.sidebar_motion, Some((false, _)));
                let sidebar = (self.layout.sidebar_visible || closing).then(|| {
                    let panel = self
                        .regions
                        .sidebar
                        .clone()
                        .cached(
                            StyleRefinement::default()
                                .w(px(self.layout.sidebar_width))
                                .h_full()
                                .flex_shrink_0(),
                        )
                        .into_any_element();
                    match self.sidebar_motion {
                        Some((opening, run)) => motion::reveal(
                            ElementId::NamedInteger("sidebar-reveal".into(), run),
                            MotionAxis::Horizontal,
                            self.layout.sidebar_width,
                            opening,
                            // Slides out towards its own side.
                            self.layout.sidebar_side == Side::Left,
                            panel,
                        ),
                        None => panel,
                    }
                });
                let (sidebar_left, sidebar_right) = match self.layout.sidebar_side {
                    Side::Left => (sidebar, None),
                    Side::Right => (None, sidebar),
                };
                let editor = self
                    .regions
                    .panes
                    .clone()
                    .cached(StyleRefinement::default().size_full());
                let assistant = (self.layout.assistant_open
                    && !self.layout.assistant_popped
                    && self.welcome.is_none())
                .then(|| {
                    div()
                        .w(px(self.layout.assistant_width))
                        .h_full()
                        .flex_shrink_0()
                        .child(self.assistant.clone())
                });
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .children(sidebar_left)
                    .child(div().flex_1().min_w_0().h_full().child(editor))
                    .children(sidebar_right)
                    .children(assistant)
                    .into_any_element()
            }
        };
        // The welcome screen has no live values to show.
        let status_bar = self.welcome.is_none().then(|| self.regions.status.clone());
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Workspace")
            // Dragging the sidebar's edge: the pointer may be anywhere.
            // Dragging a pane divider too.
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some(drag) = this.assistant_drag {
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.finish_resize(cx);
                    } else {
                        this.set_assistant_width(drag.width_at(event.position.x), cx);
                    }
                    return;
                }
                if !this.resizing && this.resizing_split.is_none() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    this.finish_resize(cx);
                } else if this.resizing {
                    let width = this.layout.sidebar_side.width_at(
                        f32::from(event.position.x),
                        f32::from(window.viewport_size().width),
                    );
                    this.set_sidebar_width(width, cx);
                } else {
                    this.drag_divider(event.position, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_resize(cx)),
            )
            .when(self.resizing || self.assistant_drag.is_some(), |root| {
                root.cursor(CursorStyle::ResizeLeftRight)
            })
            .when_some(self.resizing_split_axis(), |root, axis| {
                root.cursor(match axis {
                    Axis::Row => CursorStyle::ResizeLeftRight,
                    Axis::Column => CursorStyle::ResizeUpDown,
                })
            })
            .font_family(text::UI_FONT)
            .text_size(lt.body())
            .line_height(relative(1.4))
            .bg(lt.colors.bg)
            .text_color(lt.colors.text)
            .relative()
            .child(title_bar)
            .children(crate::about::banner(&lt, cx))
            .child(body)
            .children(status_bar)
            .children(self.hints_overlay(window, cx))
            .children(self.loading_overlay(&lt))
            .children(self.palette.clone().filter(|_| self.palette_open))
    }
}

impl Workspace {
    /// The loading overlay: a message with a spinner over the window, which
    /// takes no clicks. Shown only once the work has taken 300 ms, so a
    /// quick start doesn't flash it.
    fn loading_overlay(&self, lt: &Lt) -> Option<AnyElement> {
        let (message, since) = self.busy.clone()?;
        if since.elapsed() < Duration::from_millis(300) {
            return None;
        }
        let colors = lt.colors;
        Some(
            fade_in(
                "loading-overlay-in",
                div()
                    .id("loading-overlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(colors.bg.opacity(0.6))
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .px(px(22.))
                            .py(px(16.))
                            .rounded(px(10.))
                            .bg(colors.overlay)
                            .border_1()
                            .border_color(colors.border_strong)
                            .shadow_lg()
                            .child(Spinner::new().color(colors.accent))
                            .child(message),
                    ),
            )
            .into_any_element(),
        )
    }
}

/// Told how a connect went: connected, or why not.
fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        many
    }
}

/// How often the tune is written to the project when it changed.
const AUTOSAVE: Duration = Duration::from_secs(2);

/// The open project's link, as Settings › Connection shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectLink {
    pub port: Option<String>,
    pub baud: u32,
    pub auto: bool,
    pub over_tcp: bool,
}

/// Why a connect ended when the firmware dialog's Disconnect was picked.
const FIRMWARE_DECLINED: &str = "Disconnected: the ECU's firmware doesn't match the project.";

pub type ConnectDone = Box<dyn FnOnce(Result<(), String>, &mut App)>;

/// A connect under way.
/// A move along the tune's change history.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Undo,
    Redo,
    /// To just after this entry.
    To(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Idle,
    Connecting,
    /// Reading the tune, this far (percent).
    Syncing(u8),
}

fn sync_percent(read: usize, total: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    ((read.min(total) * 100) / total) as u8
}

/// A connect error as the user should read it, with what to try.
pub(crate) fn connect_error(e: &str) -> String {
    let lower = e.to_lowercase();
    if lower.contains("access is denied") || lower.contains("access denied") {
        format!(
            "{e}\n\nThe port is held by another program (often a firmware updater). \
             Unplug the ECU, wait five seconds, plug it back in and connect again."
        )
    } else if lower.contains("busy") || lower.contains("resource busy") {
        format!("{e}\n\nAnother program has the port open. Close it and connect again.")
    } else {
        e.to_string()
    }
}

/// What to open: the demo ECU, or the project in a folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Opening {
    Demo,
    Project(String),
}

/// What opens at start: the debug choice (`LIBRETUNE_DEBUG_START`), else
/// the demo if it was open when the app quit, else the last project, else
/// nothing (the welcome screen).
fn first_opening(
    debug: Option<String>,
    demo_last: bool,
    last_project: Option<String>,
) -> Option<Opening> {
    match debug.as_deref() {
        Some("demo") => return Some(Opening::Demo),
        Some("welcome") => return None,
        Some(path) if !path.is_empty() => return Some(Opening::Project(path.to_string())),
        _ => {}
    }
    if demo_last {
        return Some(Opening::Demo);
    }
    last_project.filter(|p| !p.is_empty()).map(Opening::Project)
}

/// Debug builds: `LIBRETUNE_DEBUG_START=demo|welcome|last|<project folder>`
/// picks what opens (`last`: as a normal start). A screenshot run (`LIBRETUNE_DEBUG_DATA`) starts the
/// demo unless told otherwise, so the other hooks have a tune to work on.
fn debug_start() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        if let Ok(start) = std::env::var("LIBRETUNE_DEBUG_START") {
            // `last`: what a normal start would open.
            return (start != "last").then_some(start);
        }
        if std::env::var_os("LIBRETUNE_DEBUG_DATA").is_some() {
            return Some("demo".into());
        }
    }
    None
}

/// Everything the window shows about an open ECU definition.
async fn load_session(
    b: &libretune_backend::Backend,
    project: Option<CurrentProjectInfo>,
) -> Result<Loaded, libretune_backend::BackendError> {
    let front = b
        .get_frontpage()
        .await?
        .map(|f| f.gauges)
        .unwrap_or_default();
    let all = b.get_gauge_configs().await?;
    Ok(Loaded {
        project,
        status: b.get_connection_status().await?,
        gauges: front_page_gauges(&front, all),
        channels: b.get_status_bar_defaults().await?,
        channel_info: b.get_available_channels().await?,
        menus: b.get_menu_tree(None).await?,
        caps: b.get_ini_capabilities().await?,
        curves: b.get_curves().await?.into_iter().map(|c| c.name).collect(),
        // Searching by name still works without it.
        findables: b.search_index().await.unwrap_or_default(),
        has_values: b.tune_has_values().await,
    })
}

/// Ask what to do about an ECU whose firmware the project's definition isn't
/// for. Debug runs answer at once with `LIBRETUNE_DEBUG_INI_MISMATCH=
/// [backup,]continue|disconnect|use` (use: the first definition offered;
/// backup: back up the ECU's tune first).
async fn ask_about_firmware(
    backend: &BackendHandle,
    window: AnyWindowHandle,
    info: libretune_backend::types::SignatureMismatchInfo,
    cx: &mut AsyncApp,
) -> Choice {
    #[cfg(debug_assertions)]
    if let Ok(how) = std::env::var("LIBRETUNE_DEBUG_INI_MISMATCH") {
        eprintln!(
            "[ini-mismatch] ecu {:?} ini {:?} offered {:?}",
            info.ecu_signature,
            info.ini_signature,
            info.matching_inis
                .iter()
                .map(|m| &m.name)
                .collect::<Vec<_>>()
        );
        if how.split(',').any(|h| h == "backup") {
            let r = backend
                .run(|b| async move { b.backup_ecu_tune().await })
                .await
                .and_then(|r| r.map_err(String::from));
            eprintln!("[ini-mismatch] backup: {r:?}");
        }
        return match how.rsplit(',').next().unwrap_or_default() {
            "continue" => Choice::Continue,
            "use" => {
                let Some(m) = crate::ini_mismatch::first_pick(&info.matching_inis)
                    .map(|i| info.matching_inis[i].path.clone())
                else {
                    return Choice::Disconnect;
                };
                let r = backend
                    .run(move |b| async move { b.update_project_ini(m, false).await })
                    .await
                    .and_then(|r| r.map_err(String::from));
                eprintln!("[ini-mismatch] use: {r:?}");
                if r.is_ok() {
                    Choice::Switched
                } else {
                    Choice::Disconnect
                }
            }
            _ => Choice::Disconnect,
        };
    }
    let backend = backend.clone();
    let asked = window.update(cx, |_, window, cx| {
        crate::ini_mismatch::open(backend, info, window, cx)
    });
    match asked {
        Ok(rx) => rx.await.unwrap_or(Choice::Disconnect),
        Err(_) => Choice::Disconnect,
    }
}

/// Whose tab layout and open folders these are: the demo's, or a
/// project's (by its folder's name, which is unique among projects).
fn session_key(project: Option<&CurrentProjectInfo>, status: Option<&ConnectionStatus>) -> String {
    if let Some(p) = project {
        let folder = std::path::Path::new(&p.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.name.clone());
        return format!("project-{folder}");
    }
    match status {
        Some(s) if s.demo_mode => "demo".to_string(),
        Some(s) => s.ini_name.clone().unwrap_or_else(|| "no-project".into()),
        None => "no-project".into(),
    }
}

impl Workspace {
    /// What is open, by name: the project, "Demo ECU", or nothing.
    fn session_name(&self) -> Option<&str> {
        if let Some(p) = &self.project {
            return Some(&p.name);
        }
        self.status
            .as_ref()
            .is_some_and(|s| s.demo_mode)
            .then_some("Demo ECU")
    }
}

/// "<project> — LibreTune", or "LibreTune" with none.
fn window_title(project: Option<&str>) -> String {
    match project {
        Some(name) => format!("{name} — LibreTune"),
        None => "LibreTune".to_string(),
    }
}

impl Workspace {
    /// The backend, for views added in later milestones.
    #[allow(dead_code)]
    pub fn backend(&self) -> &BackendHandle {
        &self.backend
    }

    /// How the open project reaches its ECU, for Settings › Connection.
    pub fn project_link(&self) -> Option<ProjectLink> {
        let p = self.project.as_ref()?;
        Some(ProjectLink {
            port: p.connection.port.clone(),
            baud: p.connection.baud_rate,
            auto: p.connection.auto_connect,
            over_tcp: self.over_tcp,
        })
    }

    /// Turn the open project's auto-connect on or off.
    pub fn set_auto_connect(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.project {
            p.connection.auto_connect = on;
        }
        if on {
            self.watch.arm();
        }
        cx.notify();
        let saved = self
            .backend
            .run(move |b| async move { b.update_project_auto_connect(on).await });
        cx.spawn(async move |this, cx| {
            if let Err(e) = saved.await.and_then(|r| r.map_err(String::from)) {
                let _ = this.update(cx, |this, cx| {
                    if let Some(p) = &mut this.project {
                        p.connection.auto_connect = !on;
                    }
                    notify::toast(
                        this.window,
                        Toast::Error,
                        format!("Couldn't save auto-connect: {e}"),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    /// Undo, redo or go back to an entry of the tune's change history, once
    /// the table and curve writes under way are in (so an undo takes back
    /// the latest change). `done` hears how it went.
    pub fn walk_tune(
        &mut self,
        step: Step,
        done: impl FnOnce(Result<bool, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.project.is_none() {
            done(Ok(false), cx);
            return;
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            for _ in 0..100 {
                let settled = this.update(cx, |w, cx| w.settled(cx)).unwrap_or(true);
                if settled {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
            }
            let result = backend
                .run(move |b| async move {
                    match step {
                        Step::Undo => b.undo_tune().await,
                        Step::Redo => b.redo_tune().await,
                        Step::To(id) => b.tune_back_to(id).await,
                    }
                })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |w, cx| {
                match &result {
                    Ok(true) if w.ecu_connected() => {
                        w.unburned = true;
                        w.burn_changed(cx);
                    }
                    Err(e) => notify::toast(
                        w.window,
                        Toast::Error,
                        format!("Couldn't change the tune: {e}"),
                        cx,
                    ),
                    _ => {}
                }
                w.refresh_undo(cx);
            });
            cx.update(|cx| done(result, cx));
        })
        .detach();
    }

    /// No table or curve has a write under way.
    fn settled(&self, cx: &App) -> bool {
        self.views.tables.values().all(|t| t.read(cx).settled())
            && self
                .views
                .curves
                .values()
                .all(|(c, _)| c.read(cx).settled())
    }

    /// The focused pane's open table or curve.
    fn active_editor(&self) -> Option<Editor> {
        let tab = self.panes.focused_tabs().active()?;
        let Content::Ini { kind, target } = &tab.content else {
            return None;
        };
        let key = (target.clone(), tab.copy);
        match kind {
            Kind::Table => self
                .views
                .tables
                .get(&key)
                .map(|t| Editor::Table(t.clone())),
            Kind::Curve => self
                .views
                .curves
                .get(&key)
                .map(|(c, _)| Editor::Curve(c.clone())),
            _ => None,
        }
    }

    /// What the title bar's undo and redo offer: the tune's history, or
    /// the open editor's own steps for a tune the history can't see (no
    /// page images).
    fn undo_buttons(&self, cx: &App) -> (bool, bool) {
        let (undo, redo) = self.undo_state;
        let (local_undo, local_redo) = match self.active_editor() {
            Some(Editor::Table(t)) => t.read(cx).local_steps(),
            Some(Editor::Curve(c)) => c.read(cx).local_steps(),
            None => (false, false),
        };
        (undo || local_undo, redo || local_redo)
    }

    /// The title bar's undo or redo: the tune's history first, then the open
    /// editor's own steps, as Cmd+Z in the editor does.
    fn walk_from_bar(&mut self, back: bool, cx: &mut Context<Self>) {
        let step = if back { Step::Undo } else { Step::Redo };
        let editor = self.active_editor();
        self.walk_tune(
            step,
            move |r, cx| {
                if r != Ok(false) {
                    return;
                }
                match editor {
                    Some(Editor::Table(t)) => t.update(cx, |t, cx| t.walk_local(back, cx)),
                    Some(Editor::Curve(c)) => c.update(cx, |c, cx| c.walk_local(back, cx)),
                    None => {}
                }
            },
            cx,
        )
    }

    /// Ask the backend again whether the tune holds the ECU's values.
    fn check_tune_values(&mut self, cx: &mut Context<Self>) {
        let has = self
            .backend
            .run(|b| async move { b.tune_has_values().await });
        cx.spawn(async move |this, cx| {
            if let Ok(has) = has.await {
                let _ = this.update(cx, |w, cx| {
                    if w.tune_has_values != has {
                        w.tune_has_values = has;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// A table, curve or dialog of a project with no tune yet: where its
    /// values come from.
    fn no_tune(&self, title: &str, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.ecu_connected();
        v_flex()
            .gap(px(12.))
            .max_w(px(640.))
            .child(page_heading(title.to_string(), "No tune yet", lt))
            .child(note(
                "This project was made without a tune, and its definition has no values \
                 to start from. Connect to the ECU to read its tune, or load a tune file.",
                lt,
            ))
            .child(
                h_flex()
                    .gap(px(8.))
                    .when(!connected, |row| {
                        row.child(
                            primary_button("no-tune-connect", "Connect…")
                                .on_click(cx.listener(|this, _, _, cx| this.open_connect(cx))),
                        )
                    })
                    .child(
                        button("no-tune-load", "Load Tune File…")
                            .on_click(cx.listener(|this, _, _, cx| this.load_tune(cx))),
                    ),
            )
            .into_any_element()
    }

    /// List the projects folder again, for the switcher.
    fn list_projects(&mut self, cx: &mut Context<Self>) {
        let listed = self.backend.run(|b| async move { b.list_projects().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(projects)) = listed.await {
                let _ = this.update(cx, |w, cx| {
                    w.projects = projects;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The title bar's project name and definition. With something open it
    /// is a menu: the other projects, to switch to, and New, Open and Close.
    fn project_switcher(
        &self,
        name: String,
        signature: String,
        show_signature: bool,
        open: bool,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = lt.colors;
        let width = if show_signature { 140. } else { 90. };
        // With a menu, its chevron follows the name, on the name's line.
        let chevron = open.then(|| {
            Icon::empty()
                .path(icon::TAB_LIST)
                .size(px(14.))
                .flex_shrink_0()
                .text_color(colors.muted)
        });
        let text = v_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .line_height(relative(1.2))
            .child(
                h_flex()
                    .max_w_full()
                    .gap(px(4.))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .truncate()
                            .child(name),
                    )
                    .children(chevron),
            )
            .when(show_signature, |col| {
                col.child(
                    div()
                        .w_full()
                        .text_size(lt.text(text::TINY))
                        .text_color(colors.muted)
                        .truncate()
                        .child(signature),
                )
            });
        if !open {
            return div()
                .w(px(width))
                .flex_shrink_0()
                .px(px(6.))
                .child(text)
                .into_any_element();
        }
        let this = cx.entity().downgrade();
        let projects = self.projects.clone();
        let current = self.project.as_ref().map(|p| p.path.clone());
        let lt = lt.clone();
        Button::new("project-switcher")
            .ghost()
            .w(px(width + 12.))
            .h(px(40.))
            .flex_shrink_0()
            .px(px(6.))
            .tooltip("Switch project")
            .child(text)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.list_projects(cx)),
            )
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu
                    .min_w(px(280.))
                    .max_h(px(420.))
                    .scrollable(true)
                    .item(menu_heading("Projects", &lt));
                for p in &projects {
                    let here = current.as_deref() == Some(p.path.as_str());
                    let (this, path) = (this.clone(), p.path.clone());
                    menu = menu.item(
                        menu_row_keyed(p.name.clone(), Some(p.signature.clone()), &lt)
                            .checked(here)
                            .on_click(move |_, _, cx| {
                                if !here {
                                    let path = path.clone();
                                    let _ =
                                        this.update(cx, |w, cx| w.open(Opening::Project(path), cx));
                                }
                            }),
                    );
                }
                let command =
                    |label: &'static str, run: fn(&mut Workspace, &mut Context<Workspace>)| {
                        let this = this.clone();
                        menu_row(label, &lt).on_click(move |_, _, cx| {
                            let _ = this.update(cx, run);
                        })
                    };
                menu.separator()
                    .item(command("New Project…", Workspace::new_project))
                    .item(command("Open Project…", Workspace::open_project_folder))
                    .item(command("Close Project", Workspace::close_project))
            })
            .into_any_element()
    }

    /// Ask the backend whether there's something to undo or redo.
    fn refresh_undo(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.project.is_none() {
            self.undo_state = (false, false);
            self.undo_incomplete = false;
            return;
        }
        let status = self
            .backend
            .run(|b| async move { (b.history_status().await, b.history_incomplete().await) });
        cx.spawn(async move |this, cx| {
            if let Ok((state, incomplete)) = status.await {
                let _ = this.update(cx, |w, cx| {
                    if (w.undo_state, w.undo_incomplete) != (state, incomplete) {
                        w.undo_state = state;
                        w.undo_incomplete = incomplete;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// The link's traffic, while connected.
    pub fn metrics(&self) -> Option<&libretune_backend::metrics::ConnectionMetrics> {
        self.metrics
            .as_ref()
            .filter(|_| self.ecu_connected() || self.in_demo())
    }

    /// Whether the demo ECU is what's open.
    pub fn in_demo(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.demo_mode)
    }

    /// File › History….
    pub fn show_history(&mut self, cx: &mut Context<Self>) {
        if self.project.is_none() {
            notify::toast(self.window, Toast::Info, "Open a project first.", cx);
            return;
        }
        let backend = self.backend.clone();
        let this = cx.entity().downgrade();
        let _ = self.window.update(cx, |_, window, cx| {
            crate::history_view::open(backend, this, window, cx)
        });
    }

    /// File › Add Checkpoint… (⌘S).
    pub fn add_checkpoint(&mut self, cx: &mut Context<Self>) {
        if self.project.is_none() {
            notify::toast(self.window, Toast::Info, "Open a project first.", cx);
            return;
        }
        let backend = self.backend.clone();
        let handle = self.window;
        let _ = self.window.update(cx, |_, window, cx| {
            crate::history_view::add_checkpoint(backend, handle, window, cx)
        });
    }

    /// File › Load Tune….
    pub fn load_tune(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            notify::toast(self.window, Toast::Info, "Open a project first.", cx);
            return;
        };
        let open = Some(std::path::PathBuf::from(&project.path));
        let backend = self.backend.clone();
        let this = cx.entity().downgrade();
        let _ = self.window.update(cx, |_, window, cx| {
            crate::tune_files::open_load(backend, this, open, window, cx)
        });
    }

    /// Settings were taken from a tune file (Tune File Diff): say so, the
    /// open tables read again, and with an ECU connected offer to send the
    /// tune there.
    pub fn tune_merged(&mut self, count: usize, file: &str, cx: &mut Context<Self>) {
        let what = if count == 1 { "setting" } else { "settings" };
        notify::toast(
            self.window,
            Toast::Success,
            format!("Took {count} {what} from {file}. Undo puts them back."),
            cx,
        );
        self.reload_all(cx);
        self.offer_to_send(
            "Send the merged tune to the ECU?",
            "The ECU still runs the tune before the merge. Write and Burn puts the merged one \
             on it.",
            cx,
        );
    }

    /// A tune file became the project's: say so, and with an ECU
    /// connected offer to send it there.
    pub fn tune_file_loaded(&mut self, path: &str, cx: &mut Context<Self>) {
        let name = std::path::Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string());
        notify::toast(
            self.window,
            Toast::Success,
            format!("Loaded {name}. The tune before it is in the restore points."),
            cx,
        );
        self.reload_all(cx);
        self.offer_to_send(
            "Send the loaded tune to the ECU?",
            "The ECU still runs its own tune. Write and Burn puts the loaded one on it, merged \
             onto the ECU's pages.",
            cx,
        );
    }

    /// With an ECU connected, ask whether to write the project's tune to it
    /// and burn (after a load or a merge).
    fn offer_to_send(&mut self, title: &'static str, detail: &'static str, cx: &mut Context<Self>) {
        if !self.ecu_connected() {
            return;
        }
        let backend = self.backend.clone();
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let asked = window.update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    title,
                    Some(detail),
                    &["Write and Burn", "Not Now"],
                    cx,
                )
            });
            let write = match asked {
                Ok(a) => a.await.ok() == Some(0),
                Err(_) => false,
            };
            if !write {
                return;
            }
            let written = backend
                .run(|b| async move { b.use_project_tune().await })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| match written {
                Ok(()) => {
                    this.unburned = false;
                    this.burn_changed(cx);
                    this.reload_all(cx);
                    notify::toast(
                        this.window,
                        Toast::Success,
                        "Wrote the loaded tune to the ECU and burned it",
                        cx,
                    );
                }
                Err(e) => notify::error_dialog(
                    this.window,
                    "Couldn't send the tune",
                    "The project has the loaded tune; the ECU still runs its own.",
                    Some(e),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// File › Export Tune….
    pub fn export_tune(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            notify::toast(self.window, Toast::Info, "Open a project first.", cx);
            return;
        };
        let folder = std::path::PathBuf::from(&project.path);
        let name = project.name.clone();
        crate::tune_files::export(self.backend.clone(), self.window, folder, name, cx);
    }

    /// The definition or tune loaded with problems: say how many, with
    /// Review to list them.
    fn load_audit(&mut self, errors: usize, warnings: usize, cx: &mut Context<Self>) {
        let message = match (errors, warnings) {
            (0, 0) => return,
            (e, 0) => format!("{e} {} while loading", plural(e, "error", "errors")),
            (0, w) => format!("{w} {} while loading", plural(w, "warning", "warnings")),
            (e, w) => format!(
                "{e} {} and {w} {} while loading",
                plural(e, "error", "errors"),
                plural(w, "warning", "warnings")
            ),
        };
        let backend = self.backend.clone();
        let window = self.window;
        notify::toast_with_action(
            window,
            if errors > 0 {
                Toast::Warning
            } else {
                Toast::Info
            },
            message,
            "Review",
            move |cx| {
                let issues = backend.run(|b| async move { b.load_audit().await });
                cx.spawn(async move |cx| {
                    if let Ok(issues) = issues.await {
                        let _ = window.update(cx, |_, window, cx| {
                            crate::tune_files::show_audit(issues, window, cx)
                        });
                    }
                })
                .detach();
            },
            cx,
        );
    }

    /// Whether the open project's definition reads temperatures in Celsius,
    /// when it has the choice.
    pub fn temperature_units(&self) -> Option<&libretune_backend::temperature_units::UnitsStatus> {
        self.temperature.as_ref()
    }

    /// Read how the definition takes temperatures; ask when it has the
    /// choice and nothing has answered it.
    fn check_temperature_units(&mut self, cx: &mut Context<Self>) {
        self.temperature = None;
        if self.project.is_none() {
            return;
        }
        let status = self
            .backend
            .run(|b| async move { b.get_temperature_units_status().await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(status)) = status.await else {
                return;
            };
            let ask = status.needs_choice;
            let _ = this.update(cx, |this, cx| {
                this.temperature = Some(status);
                if ask {
                    this.ask_temperature_units(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_temperature_units(&mut self, cx: &mut Context<Self>) {
        self.asking_units = true;
        let window = self.window;
        cx.spawn(async move |this, cx| {
            // Debug: LIBRETUNE_DEBUG_TEMP_UNITS=c|f answers at once.
            #[cfg(debug_assertions)]
            if let Ok(answer) = std::env::var("LIBRETUNE_DEBUG_TEMP_UNITS") {
                eprintln!("[temp-units] asked; answering {answer}");
                let _ = this.update(cx, |this, cx| {
                    this.asking_units = false;
                    this.set_temperature_units(answer == "c", cx);
                });
                return;
            }
            let asked = window.update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    "Celsius or Fahrenheit for this ECU's temperatures?",
                    Some(
                        "This definition can read and write the ECU's temperature settings \
                         and tables in either unit. LibreTune remembers the answer in the \
                         project. What you see is still set in Settings › Units.",
                    ),
                    &["Celsius", "Fahrenheit"],
                    cx,
                )
            });
            let answer = match asked {
                Ok(a) => a.await.ok(),
                Err(_) => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.asking_units = false;
                if let Some(answer) = answer {
                    this.set_temperature_units(answer == 0, cx);
                }
            });
        })
        .detach();
    }

    /// Record the definition's temperature unit in the project and open it
    /// again, so the definition is read with it.
    pub fn set_temperature_units(&mut self, celsius: bool, cx: &mut Context<Self>) {
        let Some(path) = self.project.as_ref().map(|p| p.path.clone()) else {
            return;
        };
        if self.ecu_connected() {
            notify::toast(
                self.window,
                Toast::Info,
                "Disconnect first: the definition is read again.",
                cx,
            );
            return;
        }
        let saved = self
            .backend
            .run(move |b| async move { b.set_temperature_units(celsius).await });
        cx.spawn(async move |this, cx| {
            let result = saved.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| match result {
                Ok(_) => {
                    let unit = if celsius { "°C" } else { "°F" };
                    notify::toast(
                        this.window,
                        Toast::Success,
                        format!("Temperatures in the definition are now in {unit}"),
                        cx,
                    );
                    this.open(Opening::Project(path), cx);
                }
                Err(e) => notify::toast(
                    this.window,
                    Toast::Error,
                    format!("Couldn't save the temperature unit: {e}"),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// How many times the INI library has changed since the start.
    pub fn definitions_changes(&self) -> u64 {
        self.definitions_changes
    }

    /// A definition was added to or removed from the library.
    pub fn note_definitions_changed(&mut self, cx: &mut Context<Self>) {
        self.definitions_changes += 1;
        cx.notify();
    }
}

/// A tab being dragged to a new place; also draws itself under the pointer.
/// Sidebar rows a folder change is bringing in or taking out.
struct TreeMotion {
    entering: bool,
    run: u64,
    /// Row id → its place among the moving rows (for the cascade).
    rows: HashMap<String, usize>,
    /// The folders shown open while rows leave (the ones open before).
    shown_open: BTreeSet<String>,
}

/// A sidebar row's content, coming in or going out with a folder.
fn tree_row_motion(moving: Option<(bool, u64, usize)>, id: &str, row: Div) -> AnyElement {
    match moving {
        Some((true, run, index)) => motion::list_in(
            ElementId::NamedInteger(format!("tree-in-{id}").into(), run),
            index,
            row,
        )
        .into_any_element(),
        Some((false, run, _)) => motion::list_out(
            ElementId::NamedInteger(format!("tree-out-{id}").into(), run),
            row,
        )
        .into_any_element(),
        None => row.into_any_element(),
    }
}

/// An open table or curve editor.
enum Editor {
    Table(Entity<TableView>),
    Curve(Entity<CurveView>),
}

#[derive(Clone)]
struct DraggedTab {
    pane: PaneId,
    index: usize,
    title: SharedString,
    icon: SharedString,
    lt: Lt,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = self.lt.colors;
        h_flex()
            .h(px(self.lt.metrics.tab))
            .px(px(12.))
            .gap(px(8.))
            .rounded(px(6.))
            .bg(colors.panel)
            .border_1()
            .border_color(colors.border_strong)
            .shadow_md()
            .font_family(text::UI_FONT)
            .text_size(self.lt.text(text::CONTROL))
            .text_color(colors.text)
            .opacity(0.9)
            .child(
                Icon::empty()
                    .path(self.icon.clone())
                    .size(px(14.))
                    .text_color(colors.accent),
            )
            .child(self.title.clone())
    }
}

/// The window's commands, handled at the app level so they work wherever the
/// focus is (or when nothing has it).
pub fn install_actions(workspace: WeakEntity<Workspace>, cx: &mut App) {
    fn on<A: Action>(
        workspace: &WeakEntity<Workspace>,
        cx: &mut App,
        run: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) {
        let workspace = workspace.clone();
        cx.on_action(move |_: &A, cx| {
            let _ = workspace.update(cx, |w, cx| run(w, cx));
        });
    }
    on::<OpenSettings>(&workspace, cx, |w, cx| w.open_settings(cx));
    on::<CommandPalette>(&workspace, cx, |w, cx| w.open_palette(cx));
    on::<StartHere>(&workspace, cx, |w, cx| w.start_here(cx));
    on::<TourWindow>(&workspace, cx, |w, cx| w.show_tour(cx));
    on::<About>(&workspace, cx, |w, cx| {
        w.open_settings_at(Some(Section::About), cx)
    });
    on::<NewProject>(&workspace, cx, |w, cx| w.new_project(cx));
    on::<OpenProject>(&workspace, cx, |w, cx| w.open_project_folder(cx));
    on::<ImportTsProject>(&workspace, cx, |w, cx| w.import_ts_project(cx));
    on::<CloseProject>(&workspace, cx, |w, cx| w.close_project(cx));
    on::<SearchIniOnline>(&workspace, cx, |w, cx| w.search_ini_online(cx));
    on::<LoadTune>(&workspace, cx, |w, cx| w.load_tune(cx));
    on::<Undo>(&workspace, cx, |w, cx| {
        let (window, incomplete) = (w.window, w.undo_incomplete);
        let said = move |r, cx: &mut App| {
            if incomplete && r == Ok(false) {
                notify::toast(window, Toast::Info, crate::history_view::UNDO_OFF, cx);
            }
        };
        w.walk_tune(Step::Undo, said, cx)
    });
    on::<Redo>(&workspace, cx, |w, cx| {
        w.walk_tune(Step::Redo, |_, _| {}, cx)
    });
    on::<ShowHistory>(&workspace, cx, |w, cx| w.show_history(cx));
    on::<AddCheckpoint>(&workspace, cx, |w, cx| w.add_checkpoint(cx));
    on::<ExportTune>(&workspace, cx, |w, cx| w.export_tune(cx));
    on::<Connect>(&workspace, cx, |w, cx| w.open_connect(cx));
    on::<Disconnect>(&workspace, cx, |w, cx| w.disconnect(cx));
    on::<NewTab>(&workspace, cx, |w, cx| w.open_new_tab(cx));
    on::<ToggleLogging>(&workspace, cx, |w, cx| w.toggle_logging(cx));
    on::<StopLogging>(&workspace, cx, |w, cx| w.stop_logging(cx));
    on::<AddMarker>(&workspace, cx, |w, cx| w.add_marker(cx));
    {
        let workspace = workspace.clone();
        cx.on_action(move |a: &crate::app_menus::RenameLog, cx| {
            let path = a.path.clone();
            let _ = workspace.update(cx, |w, cx| {
                w.ask_log_name(path, crate::log_rename::Asked::Rename, cx)
            });
        });
    }
    on::<CloseTab>(&workspace, cx, |w, cx| w.close_tab(cx));
    on::<NextTab>(&workspace, cx, |w, cx| w.cycle_tab(true, cx));
    on::<PreviousTab>(&workspace, cx, |w, cx| w.cycle_tab(false, cx));
    on::<ReopenClosedTab>(&workspace, cx, |w, cx| w.reopen_tab(cx));
    on::<UserManual>(&workspace, cx, |w, cx| w.open_tool(views::MANUAL_TAB, cx));
    on::<KeyboardShortcuts>(&workspace, cx, |w, cx| {
        w.open_tool(views::MANUAL_TAB, cx);
        if let Some(v) = &w.views.manual {
            v.update(cx, |v, cx| v.open("reference/shortcuts", None, cx));
        }
    });
    on::<MoveTabLeft>(&workspace, cx, |w, cx| w.shift_tab(false, cx));
    on::<MoveTabRight>(&workspace, cx, |w, cx| w.shift_tab(true, cx));
    {
        let workspace = workspace.clone();
        cx.on_action(move |a: &crate::app_menus::ActivateTab, cx| {
            let index = a.index;
            let _ = workspace.update(cx, |w, cx| w.go_to_tab(index, cx));
        });
    }
    on::<ToggleSidebar>(&workspace, cx, |w, cx| w.toggle_sidebar(cx));
    on::<ToggleAssistant>(&workspace, cx, |w, cx| w.toggle_assistant(cx));
    on::<SearchSidebar>(&workspace, cx, |w, cx| w.search_sidebar(cx));
    on::<SidebarOnLeft>(&workspace, cx, |w, cx| w.set_sidebar_side(Side::Left, cx));
    on::<SidebarOnRight>(&workspace, cx, |w, cx| w.set_sidebar_side(Side::Right, cx));
    on::<SplitRight>(&workspace, cx, |w, cx| w.split(Edge::Right, cx));
    on::<SplitDown>(&workspace, cx, |w, cx| w.split(Edge::Bottom, cx));
    on::<FocusNextPane>(&workspace, cx, |w, cx| w.focus_next_pane(true, cx));
    on::<FocusPreviousPane>(&workspace, cx, |w, cx| w.focus_next_pane(false, cx));
    on::<MoveTabToNextPane>(&workspace, cx, |w, cx| w.move_tab_to_next_pane(true, cx));
    on::<MoveTabToPreviousPane>(&workspace, cx, |w, cx| w.move_tab_to_next_pane(false, cx));
    on::<MergePanes>(&workspace, cx, |w, cx| w.merge_panes(cx));
    on::<crate::app_menus::BurnTune>(&workspace, cx, |w, cx| w.burn(cx));
    {
        let workspace = workspace.clone();
        cx.on_action(move |a: &OpenTool, cx| {
            let id = a.id;
            let _ = workspace.update(cx, |w, cx| w.open_tool(id, cx));
        });
    }
    // One main window, so Close Window quits, with the same check (#425).
    on::<InstallUpdate>(&workspace, cx, |w, cx| w.install_update(cx));
    on::<crate::app_menus::LaterUpdate>(&workspace, cx, |_, cx| crate::about::later(cx));
    on::<Quit>(&workspace, cx, |w, cx| w.request_leave(cx));
    on::<CloseWindow>(&workspace, cx, |w, cx| w.request_leave(cx));
    // Deferred: the window may be mid-update while an action dispatches.
    on::<Minimize>(&workspace, cx, |w, cx| {
        let window = w.window_handle();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        });
    });
    on::<Zoom>(&workspace, cx, |w, cx| {
        let window = w.window_handle();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.zoom_window());
        });
    });
    on::<ToggleFullScreen>(&workspace, cx, |w, cx| {
        let window = w.window_handle();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        });
    });
}

/// Where a tab dropped now would land in a pane: the half it would take,
/// or the whole pane.
fn drop_preview(zone: Zone, lt: &Lt) -> Div {
    let colors = lt.colors;
    let d = div()
        .absolute()
        .rounded(px(6.))
        .bg(colors.accent.opacity(0.14))
        .border_2()
        .border_color(colors.accent.opacity(0.6));
    match zone {
        Zone::Center => d.top_0().bottom_0().left_0().right_0(),
        Zone::Edge(Edge::Left) => d.top_0().bottom_0().left_0().w(relative(0.5)),
        Zone::Edge(Edge::Right) => d.top_0().bottom_0().right_0().w(relative(0.5)),
        Zone::Edge(Edge::Top) => d.left_0().right_0().top_0().h(relative(0.5)),
        Zone::Edge(Edge::Bottom) => d.left_0().right_0().bottom_0().h(relative(0.5)),
    }
}

/// A sidebar row; a folder is open when it's in `open`, or always while
/// filtering (so the matches show).
fn tree_item(node: &Node, open: &BTreeSet<String>, filtering: bool) -> TreeItem {
    TreeItem::new(node.id.clone(), node.label.clone())
        .disabled(!node.enabled)
        .expanded(node.kind == Kind::Group && (filtering || open.contains(&node.id)))
        .children(node.children.iter().map(|n| tree_item(n, open, filtering)))
}

/// The title bar's Burn: filled with the accent while there are changes
/// the ECU would lose at key-off (`unburned`), a plain button otherwise;
/// dimmed with no ECU or while burning.
pub(crate) fn burn_button(
    id: &'static str,
    with_label: bool,
    connected: bool,
    burning: bool,
    unburned: bool,
    lang: &str,
    lt: &Lt,
) -> Stateful<Div> {
    use crate::i18n::tr;
    let colors = lt.colors;
    let tip: SharedString = if burning {
        tr(lang, "common:state.burning")
    } else if !connected {
        tr(lang, "common:bar.burnConnectFirst")
    } else if unburned {
        tr(lang, "common:bar.burnWhy")
    } else {
        tr(lang, "common:bar.burnNothing")
    }
    .into();
    let (burning_label, burn_label) = (
        tr(lang, "common:state.burning"),
        tr(lang, "common:bar.burn"),
    );
    let live = connected && !burning;
    let (bg, hover, fg) = if unburned {
        (colors.accent, colors.accent_hover, colors.on_accent)
    } else {
        (colors.raised, colors.overlay, colors.text)
    };
    h_flex()
        .id(id)
        .flex_shrink_0()
        .h(px(28.))
        .px(px(if with_label { 10. } else { 7. }))
        .gap(px(6.))
        .rounded(px(6.))
        .bg(bg)
        // A border either way, so the button keeps its size.
        .border_1()
        .border_color(if unburned { bg } else { colors.border })
        .text_color(fg)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(lt.text(text::CONTROL))
        .opacity(if live { 1. } else { 0.45 })
        .when(live, |b| b.cursor_pointer().hover(move |b| b.bg(hover)))
        .child(Icon::empty().path(icon::BURN).size(px(15.)))
        .when(with_label, |b| {
            b.child(if burning { burning_label } else { burn_label })
        })
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

/// The title bar's search: opens the command palette.
fn search_button(with_prompt: bool, keys: Option<String>, lang: &str, lt: &Lt) -> impl IntoElement {
    let (prompt, tip) = (
        crate::i18n::tr(lang, "common:bar.search"),
        SharedString::from(crate::i18n::tr(lang, "common:bar.searchTip")),
    );
    let colors = lt.colors;
    h_flex()
        .id("command-search")
        .flex_shrink_0()
        .gap(px(8.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.bg)
        .text_color(colors.faint)
        .text_size(lt.text(text::SMALL))
        .child(Icon::empty().path(icon::SEARCH).size(px(14.)))
        .when(with_prompt, |b| b.child(prompt))
        .children(keys.map(|keys| {
            div()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::TINY))
                .child(keys)
        }))
        .cursor_pointer()
        .hover(|b| b.text_color(colors.muted))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(CommandPalette), cx))
}

/// A sidebar row's icon: one picked from its label (core
/// `sidebar_icons`), else the icon of what it opens.
fn row_icon(kind: Kind, label: &str) -> SharedString {
    match libretune_core::sidebar_icons::for_label(label) {
        Some(name) => format!("icons/{name}.svg").into(),
        None => kind_icon(kind).into(),
    }
}

fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Group => icon::FOLDER,
        Kind::Dialog => icon::DIALOG,
        Kind::Table => icon::TABLE,
        Kind::Curve => icon::CURVE,
        Kind::Builtin => icon::GAUGE,
        Kind::Help => icon::HELP,
    }
}

/// The rows of a pane's tab list (see `Workspace::tab_list`).
fn tab_list_rows(
    workspace: &WeakEntity<Workspace>,
    pane: PaneId,
    lt: &Lt,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let colors = lt.colors;
    let Some((tabs, active, (icons, busy))) = workspace.upgrade().and_then(|w| {
        let w = w.read(cx);
        w.panes.tabs(pane).map(|t| {
            let icons: Vec<SharedString> = t.all().iter().map(|tab| w.tab_icon(tab)).collect();
            let busy: Vec<Option<&'static str>> =
                t.all().iter().map(|tab| w.tab_busy(tab, cx)).collect();
            (t.all().to_vec(), t.active_index(), (icons, busy))
        })
    }) else {
        return div().into_any_element();
    };
    let popover = cx.entity();
    v_flex()
        .id("tab-list-rows")
        .min_w(px(220.))
        .max_w(px(360.))
        .max_h(px(420.))
        .overflow_y_scrollbar()
        .gap(px(1.))
        .text_size(lt.text(text::CONTROL))
        .children(tabs.into_iter().enumerate().map(|(i, tab)| {
            let is_active = i == active;
            let pick = workspace.clone();
            let close = workspace.clone();
            let popover = popover.clone();
            h_flex()
                .id(("tab-list-row", i))
                .h(px(28.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(if is_active { colors.text } else { colors.muted })
                .when(is_active, |r| r.bg(colors.accent_tint))
                .when(!is_active, |r| {
                    r.hover(|s| s.bg(colors.raised).text_color(colors.text))
                })
                .child(
                    Icon::empty()
                        .path(icons[i].clone())
                        .size(px(14.))
                        .text_color(if is_active {
                            colors.accent
                        } else {
                            colors.faint
                        }),
                )
                .child(div().flex_1().min_w_0().truncate().child(tab.label()))
                .when_some(busy[i], |r, what| {
                    r.child(crate::ui::busy_badge(("tab-list-busy", i), what, lt))
                })
                .child(
                    div()
                        .id(("tab-list-close", i))
                        .flex()
                        .rounded(px(4.))
                        .text_color(colors.faint)
                        .hover(|s| s.bg(colors.raised).text_color(colors.text))
                        .child(Icon::empty().path(icon::CLOSE).size(px(13.)))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = close.update(cx, |w, cx| {
                                w.close_tabs(pane, Closing::One(i), cx);
                            });
                        }),
                )
                .on_click(move |_, window, cx| {
                    let _ = pick.update(cx, |w, cx| {
                        w.panes.activate(pane, i);
                        w.panes_changed(cx);
                    });
                    popover.update(cx, |p, cx| p.dismiss(window, cx));
                })
        }))
        .into_any_element()
}

/// What a tab's right-click menu can do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TabCommand {
    Duplicate,
    Pin(bool),
    /// One place right (`true`) or left.
    Shift(bool),
    NewPane,
    /// Into a window of its own.
    PopOut,
    Close,
    CloseOthers,
}

/// A tab's right-click menu, worked out when the strip is drawn.
#[derive(Clone, Copy)]
struct TabMenu {
    duplicate: bool,
    pinned: bool,
    left: bool,
    right: bool,
    new_pane: bool,
    close: bool,
    close_others: bool,
}

impl TabMenu {
    fn build(
        &self,
        popup: PopupMenu,
        lt: &Lt,
        workspace: &WeakEntity<Workspace>,
        pane: PaneId,
        index: usize,
    ) -> PopupMenu {
        let item = |label: &'static str, enabled: bool, command: TabCommand| {
            let workspace = workspace.clone();
            let row = menu_item(label, lt);
            let row = match command {
                TabCommand::Duplicate => row.icon(icon::DUPLICATE),
                TabCommand::Pin(_) => row.icon(icon::PIN),
                TabCommand::PopOut => row.icon(icon::EXTERNAL),
                _ => row,
            };
            row.disabled(!enabled)
                .into_item()
                .on_click(move |_, _, cx| {
                    let _ = workspace.update(cx, |w, cx| w.tab_command(pane, index, command, cx));
                })
        };
        popup
            .min_w(px(200.))
            .item(item("Duplicate", self.duplicate, TabCommand::Duplicate))
            .item(if self.pinned {
                item("Unpin", true, TabCommand::Pin(false))
            } else {
                item("Pin", true, TabCommand::Pin(true))
            })
            .separator()
            .item(item("Move Left", self.left, TabCommand::Shift(false)))
            .item(item("Move Right", self.right, TabCommand::Shift(true)))
            .item(item("Move to New Pane", self.new_pane, TabCommand::NewPane))
            .item(item("Open in New Window", true, TabCommand::PopOut))
            .separator()
            .item(item("Close", self.close, TabCommand::Close))
            .item(item(
                "Close Other Tabs",
                self.close_others,
                TabCommand::CloseOthers,
            ))
    }
}

impl Workspace {
    /// A tab's icon: the one its sidebar row shows, so the two match. A
    /// tab no row opens (one opened from inside a dialog) goes by its
    /// title, with the same rules.
    fn tab_icon(&self, tab: &Tab) -> SharedString {
        match &tab.content {
            Content::Ini { kind, target } => {
                let label = menu_tree::find_target(&self.nodes, target)
                    .map(|n| n.label.as_str())
                    .unwrap_or(&tab.title);
                row_icon(*kind, label)
            }
            other => content_icon(other).into(),
        }
    }
}

fn content_icon(content: &Content) -> &'static str {
    match content {
        Content::Dashboard => icon::DASHBOARD,
        Content::Ini { kind, .. } => kind_icon(*kind),
        Content::Tool { id } if id == "autotune" => icon::AUTOTUNE,
        Content::Tool { id } if id == views::DELAY_TAB => icon::DELAY_TEST,
        Content::Tool { id } if id == views::CONSOLE_TAB => icon::CONSOLE,
        Content::Tool { id } if id == views::LUA_TAB => icon::LUA,
        Content::Tool { id } if id == views::MATH_TAB => icon::MATH,
        Content::Tool { id } if id == views::DYNO_TAB => icon::DYNO,
        Content::Tool { id } if id == views::MANUAL_TAB => icon::MANUAL,
        Content::Tool { id } if id == views::GUIDE_TAB => icon::GUIDE,
        Content::Tool { id } if id == views::FIRMWARE_TAB => icon::FIRMWARE,
        Content::Tool { id } if id == views::COMPARE_TAB || id == views::DIFF_TAB => icon::COMPARE,
        Content::Tool { id } if id == views::PLUGINS_TAB => icon::PLUGIN,
        Content::Tool { id } if id == views::TRIGGER_TAB => icon::COMPOSITE_LOG,
        Content::Tool { id } if id == views::CAN_TAB => icon::CAN_BUS,
        Content::Tool { id } if id == views::LINK_TAB => icon::LINK,
        Content::Tool { .. } => icon::TOOL,
        Content::Settings => icon::GENERAL,
        Content::NewTab => icon::SEARCH,
        Content::Log => icon::LOG,
    }
}

/// The tab a Tools menu tool opens when it has its own, other names it
/// goes by (for the New Tab search), and its icon.
fn tool_tab(id: &str) -> (Option<&'static str>, &'static str, &'static str) {
    match id {
        "tooth_logger" => (Some("Trigger"), "", icon::TOOTH_LOG),
        "composite_logger" => (Some("Trigger"), "", icon::COMPOSITE_LOG),
        "trigger_scope" => (Some("Trigger"), "oscilloscope", icon::SCOPE_LOG),
        "slcan" => (Some("CAN bus"), "", icon::CAN_BUS),
        id if id == views::LINK_TAB => (Some("Data link"), "Output Channel Status", icon::LINK),
        "datalog" | "datalog_viewer" => (Some("Log"), "", icon::LOG),
        "autotune" => (None, "", icon::AUTOTUNE),
        "console" => (Some("ECU console"), "terminal commands", icon::CONSOLE),
        "lua_editor" => (Some("Lua script"), "lua editor script", icon::LUA),
        "math_channels" => (Some("Math channels"), "formula virtual channel", icon::MATH),
        "dyno" => (Some("Dyno"), "dynamometer power torque hp", icon::DYNO),
        "start_here" => (
            Some("Start Here"),
            "getting started guide first steps newcomer help",
            icon::GUIDE,
        ),
        "manual" => (
            Some("Manual"),
            "user manual help documentation",
            icon::MANUAL,
        ),
        "table_compare" => (
            Some("Table Compare"),
            "compare tables difference",
            icon::COMPARE,
        ),
        "tune_diff" => (
            Some("Tune Diff"),
            "compare tunes msq difference merge",
            icon::COMPARE,
        ),
        "firmware_update" => (
            Some("Firmware"),
            "flash dfu update recovery",
            icon::FIRMWARE,
        ),
        "plugins" => (
            Some("Plugins"),
            "wasm plugin add-on extension",
            icon::PLUGIN,
        ),
        "afr_delay_test" => (
            Some("AFR delay test"),
            "wideband lambda transport",
            icon::DELAY_TEST,
        ),
        _ => (None, "", icon::TOOL),
    }
}

/// Which milestone brings a Tools menu tool (PLAN.md's table).
fn tool_arrives(id: &str) -> &'static str {
    match id {
        "datalog" | "datalog_viewer" => "Logging arrives in M6.",
        _ => "This tool arrives in M8.",
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Group => "Menu",
        Kind::Dialog => "Dialog",
        Kind::Table => "Table",
        Kind::Curve => "Curve",
        Kind::Builtin => "Built-in view",
        Kind::Help => "Help topic",
    }
}

/// Which milestone brings the editor for `kind`.
fn arrives_in(kind: Kind) -> &'static str {
    match kind {
        Kind::Table | Kind::Curve => "",
        Kind::Dialog => "",
        Kind::Builtin => "Built-in views arrive with their milestone (M4–M8).",
        Kind::Help => "",
        Kind::Group => "",
    }
}

fn placeholder(title: &str, kind: Kind, target: &str, lt: &Lt) -> impl IntoElement {
    v_flex()
        .gap(px(12.))
        .max_w(px(640.))
        .child(page_heading(
            title.to_string(),
            format!("{} · {target}", kind_name(kind)),
            lt,
        ))
        .when(!builtin_note(kind, target).is_empty(), |page| {
            page.child(note(builtin_note(kind, target), lt))
        })
}

/// What a page that isn't built says: a std target with no view of its own,
/// or the milestone that brings it.
fn builtin_note(kind: Kind, target: &str) -> &'static str {
    match target {
        // React's port editor had made-up pins and saved nowhere the ECU
        // reads; dropped (parity.md "Decide").
        "std_port_edit" => {
            "Outputs and inputs are assigned to pins in this ECU's own settings \
             dialogs (their pin fields), which write to the tune."
        }
        _ => arrives_in(kind),
    }
}

/// The gauges the INI's front page names, in its order; names with no
/// gauge definition are skipped.
fn front_page_gauges(front: &[String], all: Vec<GaugeInfo>) -> Vec<GaugeInfo> {
    front
        .iter()
        .filter_map(|name| all.iter().find(|g| &g.name == name).cloned())
        .collect()
}

/// Which tabs of a pane to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closing {
    One(usize),
    /// Every tab but this one that isn't pinned.
    Others(usize),
}

/// Whether the open project can be left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// Its last changes are saved.
    Yes,
    /// They can't be, and the user goes on without them.
    GivenUp,
    /// They can't be, and the user stays.
    Stay,
}

/// Save the open project's last changes. If that fails, ask whether to go
/// on `without` them.
async fn saved_or_given_up(
    backend: &BackendHandle,
    window: AnyWindowHandle,
    without: &'static str,
    cx: &mut AsyncApp,
) -> Saved {
    let saved = backend
        .run(|b| async move { b.autosave_tune().await })
        .await
        .and_then(|r| r.map_err(String::from));
    let Err(e) = saved else {
        return Saved::Yes;
    };
    match ask(window, &leaving::unsaved_question(&e, without), cx).await {
        Answer::Quit => Saved::GivenUp,
        _ => Saved::Stay,
    }
}

/// What to say when a project doesn't open, and the details for a bug
/// report if it isn't something the user can see to.
fn why_not_opened(e: String) -> (String, Option<String>) {
    match e.strip_prefix("Failed to open project: ") {
        Some(why) => (why.to_string(), Some(e)),
        None if e.starts_with("Failed") => {
            ("The project's files couldn't be read.".to_string(), Some(e))
        }
        None => (e, None),
    }
}

/// Ask `question` in the window; a dismissed prompt is its last answer
/// (Cancel or Keep Running).
async fn ask(window: AnyWindowHandle, question: &Question, cx: &mut AsyncApp) -> Answer {
    let labels = question.labels();
    let picked = window.update(cx, |_, window, cx| {
        window.prompt(
            PromptLevel::Warning,
            &question.message,
            Some(&question.detail),
            &labels,
            cx,
        )
    });
    let index = match picked {
        Ok(answer) => answer.await.unwrap_or(usize::MAX),
        Err(_) => usize::MAX,
    };
    question.answer(index)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's own `test` macro.
    use super::{
        arrives_in, first_opening, front_page_gauges, kind_icon, kind_name, session_key,
        why_not_opened, window_title, GaugeInfo, Kind, Opening,
    };
    use libretune_backend::types::{
        ConnectionSettingsResponse, ConnectionStatus, CurrentProjectInfo,
    };
    use libretune_core::protocol::ConnectionState;

    #[test]
    fn the_start_reopens_what_was_open() {
        let last = || Some("/p/Track Car".to_string());
        // The demo, if it was open when the app quit.
        assert_eq!(first_opening(None, true, last()), Some(Opening::Demo));
        // Else the last project; else the welcome screen.
        assert_eq!(
            first_opening(None, false, last()),
            Some(Opening::Project("/p/Track Car".into()))
        );
        assert_eq!(first_opening(None, false, None), None);
        assert_eq!(first_opening(None, false, Some(String::new())), None);
        // The debug choice wins.
        assert_eq!(first_opening(Some("welcome".into()), true, last()), None);
        assert_eq!(
            first_opening(Some("demo".into()), false, None),
            Some(Opening::Demo)
        );
        assert_eq!(
            first_opening(Some("/q".into()), true, None),
            Some(Opening::Project("/q".into()))
        );
    }

    #[test]
    fn a_project_that_does_not_open_says_why() {
        let e = "Failed to open project: CurrentTune.msq is damaged.".to_string();
        assert_eq!(
            why_not_opened(e.clone()),
            ("CurrentTune.msq is damaged.".into(), Some(e))
        );
        let e = "Failed to parse project INI: line 7".to_string();
        assert_eq!(
            why_not_opened(e.clone()),
            ("The project's files couldn't be read.".into(), Some(e))
        );
        let e = "This project is already open in another copy of LibreTune.".to_string();
        assert_eq!(why_not_opened(e.clone()), (e, None));
    }

    #[test]
    fn each_project_keeps_its_own_tabs() {
        let project = |name: &str, path: &str| CurrentProjectInfo {
            name: name.into(),
            path: path.into(),
            signature: "speeduino 202501".into(),
            has_tune: true,
            tune_modified: false,
            connection: ConnectionSettingsResponse {
                port: None,
                baud_rate: 115_200,
                auto_connect: false,
            },
        };
        let demo = ConnectionStatus {
            state: ConnectionState::Connected,
            signature: None,
            has_definition: true,
            ini_name: None,
            demo_mode: true,
        };
        let a = project("Track", "/projects/Track");
        assert_eq!(session_key(Some(&a), Some(&demo)), "project-Track");
        // Two projects with one name live in different folders.
        let b = project("Track", "/projects/Track_2");
        assert_eq!(session_key(Some(&b), None), "project-Track_2");
        assert_eq!(session_key(None, Some(&demo)), "demo");
    }

    #[test]
    fn the_window_is_titled_after_the_project() {
        assert_eq!(window_title(Some("Demo ECU")), "Demo ECU — LibreTune");
        assert_eq!(window_title(None), "LibreTune");
    }

    fn gauge(name: &str) -> GaugeInfo {
        GaugeInfo {
            name: name.into(),
            channel: name.to_lowercase(),
            title: name.into(),
            units: String::new(),
            lo: 0.0,
            hi: 1.0,
            low_warning: 0.0,
            high_warning: 1.0,
            low_danger: 0.0,
            high_danger: 1.0,
            digits: 0,
        }
    }

    #[test]
    fn front_page_gauges_keep_the_front_page_order_and_skip_unknown_names() {
        let all = vec![gauge("A"), gauge("B"), gauge("C")];
        let front = vec!["C".to_string(), "missing".into(), "A".into()];
        let names: Vec<_> = front_page_gauges(&front, all)
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(names, ["C", "A"]);
    }

    #[test]
    fn every_openable_kind_has_an_icon_a_name_and_a_milestone() {
        for kind in [
            Kind::Dialog,
            Kind::Table,
            Kind::Curve,
            Kind::Builtin,
            Kind::Help,
        ] {
            assert!(kind_icon(kind).ends_with(".svg"));
            assert!(!kind_name(kind).is_empty());
            // Tables, curves and dialogs have their pages now.
            let built = matches!(kind, Kind::Table | Kind::Curve | Kind::Dialog | Kind::Help);
            assert_eq!(arrives_in(kind).contains('M'), !built, "{kind:?}");
        }
    }
}

/// A part of the window drawn as a view of its own.
///
/// GPUI redraws the window whenever any view changes, and an uncached view
/// is rebuilt each time. Live data arrives 20 times a second, and rebuilding
/// the whole window for it, sidebar and tabs and all, kept a core busy for
/// a few numbers. So the sidebar and the panes are cached views, redrawn
/// only when the workspace itself changes (they observe it), and live data
/// notifies only the status bar and the dashboard. A notified view redraws
/// with the views around it, so the panes follow the dashboard only while
/// it is on screen.
///
/// Each region draws with the workspace's own methods: the workspace keeps
/// the state, a region only decides when.
struct Region {
    workspace: WeakEntity<Workspace>,
    part: Part,
}

#[derive(Clone, Copy)]
enum Part {
    Title,
    Sidebar,
    Panes,
    Status,
}

impl Region {
    fn new(workspace: &Entity<Workspace>, part: Part, cx: &mut Context<Self>) -> Self {
        if matches!(part, Part::Title | Part::Sidebar | Part::Panes) {
            cx.observe(workspace, |_, _, cx| cx.notify()).detach();
        }
        Self {
            workspace: workspace.downgrade(),
            part,
        }
    }
}

impl Render for Region {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part;
        self.workspace
            .update(cx, |w, cx| match part {
                Part::Title => w.title_bar(window, cx).into_any_element(),
                Part::Sidebar => w.sidebar(cx).into_any_element(),
                Part::Panes => {
                    let root = w.panes.root().clone();
                    w.node(&root, Vec::new(), window, cx)
                }
                Part::Status => w.status_bar(cx).into_any_element(),
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

struct Regions {
    title: Entity<Region>,
    sidebar: Entity<Region>,
    panes: Entity<Region>,
    status: Entity<Region>,
    /// When the status bar last redrew for live data.
    status_drawn: Instant,
}

/// Shortest time between the status bar's live redraws.
const STATUS_REDRAW: Duration = Duration::from_millis(200);

impl Regions {
    fn new(cx: &mut Context<Workspace>) -> Self {
        let workspace = cx.entity();
        let mut region = |part| cx.new(|cx| Region::new(&workspace, part, cx));
        Self {
            title: region(Part::Title),
            sidebar: region(Part::Sidebar),
            panes: region(Part::Panes),
            status: region(Part::Status),
            status_drawn: Instant::now(),
        }
    }

    /// New live data, or a check that it still arrives: redraw what shows
    /// it. Gauges move at the data's rate; the status bar's numbers at most
    /// [`STATUS_REDRAW`] apart, which is as fast as they can be read and a
    /// quarter of the window redraws when no gauge is on screen.
    fn live(&mut self, cx: &mut App) {
        let now = Instant::now();
        if now.duration_since(self.status_drawn) >= STATUS_REDRAW {
            self.status_drawn = now;
            self.status.update(cx, |_, cx| cx.notify());
        }
    }
}

/// A view's key in the saved view states: its kind, INI target and tab
/// copy ("table:veTable1Tbl#0").
pub(crate) fn view_key(kind: &str, target: &str, copy: u32) -> String {
    format!("{kind}:{target}#{copy}")
}
