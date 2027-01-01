//! The views behind the open tabs: a table, curve, dialog or help topic
//! gets its view when its tab opens and loses it when the last such tab
//! closes ([`Workspace::sync_views`]), so its selection and scroll survive
//! moving the tab between panes.

use super::*;

/// The Trigger tab's id: Tools › Tooth Logger, Composite Logger and Trigger
/// Scope all open it.
pub(super) const TRIGGER_TAB: &str = "trigger";
/// The CAN bus tab's id (Tools › CAN Traffic Monitor).
pub(super) const CAN_TAB: &str = "slcan";

pub(super) fn trigger_tab() -> Content {
    Content::Tool {
        id: TRIGGER_TAB.into(),
    }
}

/// The Data link tab's id (Tools › Data Link).
pub(super) const LINK_TAB: &str = "output_channels";

pub(super) fn link_tab() -> Content {
    Content::Tool {
        id: LINK_TAB.into(),
    }
}

/// The AutoTune tab's id (Tools › AutoTune, the title bar's AutoTune).
pub(super) const AUTOTUNE_TAB: &str = "autotune";

pub(super) fn autotune_tab() -> Content {
    Content::Tool {
        id: AUTOTUNE_TAB.into(),
    }
}

/// The ECU console's tab id (Tools › ECU Console).
pub(super) const CONSOLE_TAB: &str = "console";

pub(super) fn console_tab() -> Content {
    Content::Tool {
        id: CONSOLE_TAB.into(),
    }
}

/// The Lua script's tab id (Tools › ECU Lua Editor).
pub(super) const LUA_TAB: &str = "lua_editor";

pub(super) fn lua_tab() -> Content {
    Content::Tool { id: LUA_TAB.into() }
}

/// The plugins tab id (Tools › Plugins…).
pub(super) const PLUGINS_TAB: &str = "plugins";

pub(super) fn plugins_tab() -> Content {
    Content::Tool {
        id: PLUGINS_TAB.into(),
    }
}

/// The firmware tab id (Tools › Update ECU Firmware…).
pub(super) const FIRMWARE_TAB: &str = "firmware_update";

pub(super) fn firmware_tab() -> Content {
    Content::Tool {
        id: FIRMWARE_TAB.into(),
    }
}

/// Table Compare's tab id (Tools › Table Compare).
pub(super) const COMPARE_TAB: &str = "table_compare";
/// Tune File Diff's tab id (Tools › Tune File Diff…).
pub(super) const DIFF_TAB: &str = "tune_diff";

pub(super) fn tool_content(id: &'static str) -> Content {
    Content::Tool { id: id.into() }
}

/// The user manual's tab id (Help › User Manual).
pub(super) const MANUAL_TAB: &str = "manual";

pub(super) fn manual_tab() -> Content {
    Content::Tool {
        id: MANUAL_TAB.into(),
    }
}

/// Start Here's tab id (Help › Start Here).
pub(super) const GUIDE_TAB: &str = "start_here";

pub(super) fn guide_tab() -> Content {
    Content::Tool {
        id: GUIDE_TAB.into(),
    }
}

/// The dyno tab id (Tools › Dyno Data…).
pub(super) const DYNO_TAB: &str = "dyno";

pub(super) fn dyno_tab() -> Content {
    Content::Tool {
        id: DYNO_TAB.into(),
    }
}

/// The math channels' tab id (Tools › Math Channels…).
pub(super) const MATH_TAB: &str = "math_channels";

pub(super) fn math_tab() -> Content {
    Content::Tool {
        id: MATH_TAB.into(),
    }
}

/// The AFR delay test's tab id (Tools › AFR Delay Test).
pub(super) const DELAY_TAB: &str = "afr_delay_test";

pub(super) fn delay_tab() -> Content {
    Content::Tool {
        id: DELAY_TAB.into(),
    }
}

/// Warm-up AutoTune's tab id (Tools › Warm-Up AutoTune).
pub(super) const WARMUP_TAB: &str = "warmup_autotune";

pub(super) fn warmup_tab() -> Content {
    Content::Tool {
        id: WARMUP_TAB.into(),
    }
}

pub(super) fn can_tab() -> Content {
    Content::Tool { id: CAN_TAB.into() }
}

/// The open tabs' views, by INI target and tab copy ([`Tab::copy`]).
#[derive(Default)]
pub(super) struct TabViews {
    /// One view per table tab (also a dialog built around one table).
    pub(super) tables: HashMap<(String, u32), Entity<TableView>>,
    /// Each table view's events: its undo/redo changed (the title bar).
    pub(super) table_events: HashMap<(String, u32), Subscription>,
    pub(super) curves: HashMap<(String, u32), (Entity<CurveView>, Subscription)>,
    /// A page for every open dialog tab (one built around a single table
    /// shows that table instead).
    pub(super) dialogs: HashMap<(String, u32), (Entity<DialogView>, Subscription)>,
    pub(super) helps: HashMap<(String, u32), Entity<HelpView>>,
    /// Tools › Calibrate Throttle Sensor, while its tab is open.
    pub(super) tps: Option<(Entity<TpsView>, Subscription)>,
    /// Calibrate AFR Sensor (`std_ms2geno2`), while its tab is open.
    pub(super) afr_cal: Option<Entity<AfrCalView>>,
    /// Calibrate Temperature Sensors (`std_ms2gentherm`), while its tab is open.
    pub(super) temp_cal: Option<Entity<TempCalView>>,
    /// The Trigger tab (Tooth Logger, Composite Logger, Trigger Scope).
    pub(super) trigger: Option<Entity<crate::trigger_view::TriggerView>>,
    /// The CAN bus tab (CAN Traffic Monitor).
    pub(super) can: Option<Entity<crate::can_view::CanView>>,
    /// The Data link tab (Output Channel Status).
    pub(super) link: Option<Entity<crate::link_view::LinkView>>,
    /// The AutoTune tab.
    pub(super) autotune: Option<Entity<crate::autotune_view::AutoTuneView>>,
    /// The AFR delay test tab.
    pub(super) delay: Option<Entity<crate::afr_delay_view::AfrDelayView>>,
    /// The Warm-up AutoTune tab.
    pub(super) warmup: Option<Entity<crate::warmup_view::WarmupView>>,
    /// The ECU console tab.
    pub(super) console: Option<Entity<crate::console_view::ConsoleView>>,
    /// The Lua script tab.
    pub(super) lua: Option<Entity<crate::lua_view::LuaView>>,
    /// The math channels tab, and its word that channels changed.
    pub(super) math: Option<(Entity<crate::math_view::MathView>, Subscription)>,
    pub(super) dyno: Option<Entity<crate::dyno_view::DynoView>>,
    pub(super) manual: Option<Entity<crate::manual_view::ManualView>>,
    /// Start Here, while its tab is open.
    pub(super) guide: Option<Entity<crate::guide_view::GuideView>>,
    pub(super) firmware: Option<(Entity<crate::firmware_view::FirmwareView>, Subscription)>,
    pub(super) table_compare: Option<Entity<crate::table_compare_view::TableCompareView>>,
    pub(super) file_diff: Option<(Entity<crate::file_diff_view::FileDiffView>, Subscription)>,
    /// The plugins tab, and its word that a plugin wrote to the tune.
    pub(super) plugins: Option<(Entity<crate::plugins_view::PluginsView>, Subscription)>,
    /// The views watched for their tabs' busy badges, by kind.
    pub(super) busy_watch: HashMap<&'static str, (EntityId, Subscription)>,
    /// Each Log tab's page, by its copy number, while it is open, and
    /// what saves it when it changes.
    pub(super) logs: HashMap<u32, Entity<crate::log_view::LogView>>,
    pub(super) log_watch: HashMap<u32, Subscription>,
    /// For each open dialog tab, the table it is built around, once the
    /// backend has said (`None`: none).
    pub(super) dialog_tables: HashMap<String, Option<String>>,
}

impl TabViews {
    /// Every view goes (the project closed).
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What the open tabs need a view for, by target and copy.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Wanted {
    pub(super) tables: HashSet<(String, u32)>,
    pub(super) curves: HashSet<(String, u32)>,
    /// Dialogs and help topics, with their tabs' titles.
    pub(super) dialogs: HashMap<(String, u32), String>,
    pub(super) helps: HashMap<(String, u32), String>,
    pub(super) tps: bool,
    pub(super) afr_cal: bool,
    pub(super) temp_cal: bool,
    pub(super) trigger: bool,
    pub(super) can: bool,
    pub(super) link: bool,
    pub(super) autotune: bool,
    pub(super) delay: bool,
    pub(super) warmup: bool,
    pub(super) console: bool,
    pub(super) lua: bool,
    pub(super) math: bool,
    pub(super) dyno: bool,
    pub(super) manual: bool,
    pub(super) guide: bool,
    pub(super) firmware: bool,
    pub(super) table_compare: bool,
    pub(super) file_diff: bool,
    pub(super) plugins: bool,
    /// The Log tabs' copy numbers.
    pub(super) logs: HashSet<u32>,
}

impl Wanted {
    pub(super) fn of<'a>(tabs: impl IntoIterator<Item = &'a Tab>) -> Self {
        let mut wanted = Self::default();
        for tab in tabs {
            let key = |target: &String| (target.clone(), tab.copy);
            match &tab.content {
                Content::Ini { kind, target } => match kind {
                    Kind::Table => {
                        wanted.tables.insert(key(target));
                    }
                    Kind::Curve => {
                        wanted.curves.insert(key(target));
                    }
                    Kind::Dialog => {
                        wanted.dialogs.insert(key(target), tab.title.clone());
                    }
                    Kind::Help => {
                        wanted.helps.insert(key(target), tab.title.clone());
                    }
                    Kind::Builtin if target == "std_ms2geno2" => wanted.afr_cal = true,
                    Kind::Builtin if target == "std_ms2gentherm" => wanted.temp_cal = true,
                    _ => {}
                },
                Content::Tool { id } if id == "tps_calibration" => wanted.tps = true,
                Content::Tool { id } if id == TRIGGER_TAB => wanted.trigger = true,
                Content::Tool { id } if id == CAN_TAB => wanted.can = true,
                Content::Tool { id } if id == LINK_TAB => wanted.link = true,
                Content::Tool { id } if id == AUTOTUNE_TAB => wanted.autotune = true,
                Content::Tool { id } if id == DELAY_TAB => wanted.delay = true,
                Content::Tool { id } if id == WARMUP_TAB => wanted.warmup = true,
                Content::Tool { id } if id == CONSOLE_TAB => wanted.console = true,
                Content::Tool { id } if id == LUA_TAB => wanted.lua = true,
                Content::Tool { id } if id == MATH_TAB => wanted.math = true,
                Content::Tool { id } if id == DYNO_TAB => wanted.dyno = true,
                Content::Tool { id } if id == MANUAL_TAB => wanted.manual = true,
                Content::Tool { id } if id == GUIDE_TAB => wanted.guide = true,
                Content::Tool { id } if id == FIRMWARE_TAB => wanted.firmware = true,
                Content::Tool { id } if id == COMPARE_TAB => wanted.table_compare = true,
                Content::Tool { id } if id == DIFF_TAB => wanted.file_diff = true,
                Content::Tool { id } if id == PLUGINS_TAB => wanted.plugins = true,
                Content::Log => {
                    wanted.logs.insert(tab.copy);
                }
                _ => {}
            }
        }
        wanted
    }
}

impl Workspace {
    /// A view for every open tab that needs one, none for closed ones.
    pub(super) fn sync_views(&mut self, cx: &mut Context<Self>) {
        let mut wanted = Wanted::of(
            self.panes
                .order()
                .into_iter()
                .filter_map(|pane| self.panes.tabs(pane))
                .flat_map(|tabs| tabs.all())
                .chain(self.panes.popped().iter().map(|p| &p.tab)),
        );
        // A closed Settings tab lets its view go (a whole-window one stays).
        if self.settings_in_tab() && !self.panes.is_open(&Content::Settings) {
            self.settings = None;
        }
        if self.panes.find(&Content::NewTab).is_none() {
            self.new_tab = None;
        }
        self.make_window_views(cx);
        self.sync_tools(&wanted, cx);
        self.sync_helps(&wanted.helps, cx);
        self.sync_dialogs(&wanted.dialogs, cx);
        // A dialog built around one table shows that table.
        self.views
            .dialog_tables
            .retain(|dialog, _| wanted.dialogs.keys().any(|(d, _)| d == dialog));
        for (dialog, copy) in wanted.dialogs.keys() {
            match self.views.dialog_tables.get(dialog) {
                Some(Some(table)) => {
                    wanted.tables.insert((table.clone(), *copy));
                }
                Some(None) => {}
                None => self.ask_dialog_table(dialog.clone(), cx),
            }
        }
        self.sync_curves(&wanted.curves, cx);
        self.sync_tables(&wanted.tables, cx);
    }

    /// The calibration pages: one each, while its tab is open.
    fn sync_tools(&mut self, wanted: &Wanted, cx: &mut Context<Self>) {
        let backend = &self.backend;
        if !wanted.temp_cal {
            self.views.temp_cal = None;
        } else if self.views.temp_cal.is_none() {
            let backend = backend.clone();
            self.views.temp_cal = Some(cx.new(|cx| TempCalView::new(backend, cx)));
        }
        if !wanted.trigger {
            self.views.trigger = None;
        } else if self.views.trigger.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("trigger", "", 0))
                .and_then(|v| v.trigger);
            let view = cx.new(|cx| crate::trigger_view::TriggerView::new(backend, saved, cx));
            self.views.trigger = Some(view);
        }
        if !wanted.link {
            self.views.link = None;
        } else if self.views.link.is_none() {
            let (backend, me) = (backend.clone(), cx.entity().downgrade());
            self.views.link = Some(cx.new(|cx| crate::link_view::LinkView::new(backend, me, cx)));
        }
        if !wanted.autotune {
            self.views.autotune = None;
        } else if self.views.autotune.is_none() {
            let (backend, me) = (backend.clone(), cx.entity().downgrade());
            let saved = self
                .saved_view(&view_key("autotune", "", 0))
                .and_then(|v| v.autotune);
            self.views.autotune =
                Some(cx.new(|cx| crate::autotune_view::AutoTuneView::new(backend, me, saved, cx)));
        }
        if !wanted.delay {
            self.views.delay = None;
        } else if self.views.delay.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("delay", "", 0))
                .and_then(|v| v.delay);
            self.views.delay =
                Some(cx.new(|cx| crate::afr_delay_view::AfrDelayView::new(backend, saved, cx)));
        }
        if !wanted.warmup {
            self.views.warmup = None;
        } else if self.views.warmup.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("warmup", "", 0))
                .and_then(|v| v.warmup);
            self.views.warmup =
                Some(cx.new(|cx| crate::warmup_view::WarmupView::new(backend, saved, cx)));
        }
        if !wanted.lua {
            self.views.lua = None;
        } else if self.views.lua.is_none() {
            let backend = backend.clone();
            let saved = self.saved_view(&view_key("lua", "", 0)).and_then(|v| v.lua);
            self.views.lua = Some(cx.new(|cx| crate::lua_view::LuaView::new(backend, saved, cx)));
        }
        if !wanted.table_compare {
            self.views.table_compare = None;
        } else if self.views.table_compare.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("table_compare", "", 0))
                .and_then(|v| v.table_compare);
            self.views.table_compare =
                Some(cx.new(|cx| {
                    crate::table_compare_view::TableCompareView::new(backend, saved, cx)
                }));
        }
        if !wanted.file_diff {
            self.views.file_diff = None;
        } else if self.views.file_diff.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("file_diff", "", 0))
                .and_then(|v| v.file_diff);
            let view = cx.new(|cx| crate::file_diff_view::FileDiffView::new(backend, saved, cx));
            let events = cx.subscribe(
                &view,
                |this, _, event: &crate::file_diff_view::FileDiffEvent, cx| match event {
                    crate::file_diff_view::FileDiffEvent::Merged { count, file } => {
                        this.tune_merged(*count, file, cx)
                    }
                },
            );
            self.views.file_diff = Some((view, events));
        }
        if !wanted.firmware {
            self.views.firmware = None;
        } else if self.views.firmware.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("firmware", "", 0))
                .and_then(|v| v.firmware);
            let (connected, demo) = (
                self.ecu_connected(),
                self.status.as_ref().is_some_and(|s| s.demo_mode),
            );
            let view = cx.new(|cx| {
                let mut v = crate::firmware_view::FirmwareView::new(backend, saved, cx);
                v.set_link(connected, demo, cx);
                v
            });
            let events = cx.subscribe(
                &view,
                |this, _, event: &crate::firmware_view::FirmwareEvent, cx| match event {
                    crate::firmware_view::FirmwareEvent::Reconnect => {
                        this.reconnect_after_firmware(cx)
                    }
                },
            );
            self.views.firmware = Some((view, events));
        }
        if !wanted.guide {
            self.views.guide = None;
        } else if self.views.guide.is_none() {
            let saved = self
                .saved_view(&view_key("guide", "", 0))
                .and_then(|v| v.guide);
            let (backend, guide) = (backend.clone(), self.guide.clone());
            let this = cx.entity().downgrade();
            self.views.guide =
                Some(cx.new(|_| crate::guide_view::GuideView::new(backend, this, guide, saved)));
        }
        if !wanted.manual {
            self.views.manual = None;
        } else if self.views.manual.is_none() {
            let saved = self
                .saved_view(&view_key("manual", "", 0))
                .and_then(|v| v.manual);
            self.views.manual = Some(cx.new(|cx| crate::manual_view::ManualView::new(saved, cx)));
        }
        if !wanted.dyno {
            self.views.dyno = None;
        } else if self.views.dyno.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("dyno", "", 0))
                .and_then(|v| v.dyno);
            self.views.dyno =
                Some(cx.new(|cx| crate::dyno_view::DynoView::new(backend, saved, cx)));
        }
        if !wanted.math {
            self.views.math = None;
        } else if self.views.math.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("math", "", 0))
                .and_then(|v| v.math);
            let view = cx.new(|cx| crate::math_view::MathView::new(backend, saved, cx));
            let events =
                cx.subscribe(
                    &view,
                    |this, _, event: &crate::math_view::MathEvent, cx| match event {
                        crate::math_view::MathEvent::Changed => this.refresh_channel_info(cx),
                    },
                );
            self.views.math = Some((view, events));
        }
        if !wanted.plugins {
            self.views.plugins = None;
        } else if self.views.plugins.is_none() {
            let backend = backend.clone();
            let view = cx.new(|cx| crate::plugins_view::PluginsView::new(backend, cx));
            let events = cx.subscribe(
                &view,
                |this, _, event: &crate::plugins_view::PluginsEvent, cx| match event {
                    crate::plugins_view::PluginsEvent::Wrote => {
                        this.unburned = true;
                        this.burn_changed(cx);
                        this.reload_all(cx);
                        cx.notify();
                    }
                },
            );
            self.views.plugins = Some((view, events));
        }
        if !wanted.console {
            self.views.console = None;
        } else if self.views.console.is_none() {
            let backend = backend.clone();
            let saved = self
                .saved_view(&view_key("console", "", 0))
                .and_then(|v| v.console);
            self.views.console =
                Some(cx.new(|cx| crate::console_view::ConsoleView::new(backend, saved, cx)));
        }
        if !wanted.can {
            self.views.can = None;
        } else if self.views.can.is_none() {
            let backend = backend.clone();
            let saved = self.saved_view(&view_key("can", "", 0)).and_then(|v| v.can);
            let handle = self.window;
            let this = cx.entity().downgrade();
            // Its fields need the window.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let view =
                        cx.new(|cx| crate::can_view::CanView::new(backend, saved, window, cx));
                    let _ = this.update(cx, |w, cx| {
                        if w.views.can.is_none() && w.panes.find(&can_tab()).is_some() {
                            w.views.can = Some(view);
                            w.watch_busy(cx);
                        }
                        cx.notify();
                    });
                });
            });
        }
        if !wanted.afr_cal {
            self.views.afr_cal = None;
        } else if self.views.afr_cal.is_none() {
            let backend = backend.clone();
            self.views.afr_cal = Some(cx.new(|cx| AfrCalView::new(backend, cx)));
        }
        self.views.logs.retain(|copy, _| wanted.logs.contains(copy));
        self.views
            .log_watch
            .retain(|copy, _| wanted.logs.contains(copy));
        // A Log tab comes back as it was left.
        let mut saved = None;
        for &copy in &wanted.logs {
            if self.views.logs.contains_key(&copy) {
                continue;
            }
            let saved = saved.get_or_insert_with(|| {
                match (&self.project_key, cx.try_global::<AppData>()) {
                    (Some(key), Some(AppData(dir))) => crate::log_tabs::LogTabs::load(dir, key),
                    _ => Default::default(),
                }
            });
            let left = saved.tabs.remove(&copy);
            let list = self.saved_view(&view_key("log", "", copy));
            let (backend, me) = (backend.clone(), cx.entity().downgrade());
            let view = cx.new(|cx| {
                let mut view = crate::log_view::LogView::new(backend, me, cx);
                if let Some(left) = left {
                    view.restore(left, cx);
                }
                view.restore_view(list.unwrap_or_default());
                view
            });
            let watch = cx.subscribe(&view, |this, _, _: &crate::log_view::LogViewChanged, cx| {
                this.log_tabs_changed(cx)
            });
            self.views.logs.insert(copy, view);
            self.views.log_watch.insert(copy, watch);
        }
        if !wanted.tps {
            self.views.tps = None;
        } else if self.views.tps.is_none() {
            let backend = backend.clone();
            let view = cx.new(|cx| TpsView::new(backend, cx));
            let events = cx.subscribe(&view, |this, _, event: &TpsEvent, cx| match event {
                TpsEvent::Written => {
                    this.unburned = true;
                    this.burn_changed(cx);
                    this.reload_all(cx);
                    cx.notify();
                }
            });
            self.views.tps = Some((view, events));
        }
        self.watch_busy(cx);
    }

    /// Watches the views that work out of sight (AutoTune, Trigger, CAN
    /// bus) so their tabs' busy badges redraw as they start and stop.
    pub(super) fn watch_busy(&mut self, cx: &mut Context<Self>) {
        let autotune = self.views.autotune.clone();
        let trigger = self.views.trigger.clone();
        let can = self.views.can.clone();
        let delay = self.views.delay.clone();
        self.watch_one("delay", delay, cx);
        let warmup = self.views.warmup.clone();
        self.watch_one("warmup", warmup, cx);
        let console = self.views.console.clone();
        self.watch_one("console", console, cx);
        let lua = self.views.lua.clone();
        self.watch_one("lua", lua, cx);
        self.watch_one("autotune", autotune, cx);
        self.watch_one("trigger", trigger, cx);
        self.watch_one("can", can, cx);
        self.check_busy(cx);
    }

    fn watch_one<V: 'static>(
        &mut self,
        kind: &'static str,
        view: Option<Entity<V>>,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = view else {
            self.views.busy_watch.remove(kind);
            return;
        };
        let id = view.entity_id();
        if self
            .views
            .busy_watch
            .get(kind)
            .is_none_or(|(watched, _)| *watched != id)
        {
            let watch = cx.observe(&view, |w, _, cx| w.check_busy(cx));
            self.views.busy_watch.insert(kind, (id, watch));
        }
    }

    /// A Settings or new tab in a layout brought back has no view yet:
    /// make it, as it was left (both need the window, which this update
    /// may not have).
    fn make_window_views(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.is_none()
            && !self.settings_coming
            && self.panes.is_open(&Content::Settings);
        let new_tab = self.new_tab.is_none()
            && !self.new_tab_coming
            && self.panes.find(&Content::NewTab).is_some();
        if !settings && !new_tab {
            return;
        }
        self.settings_coming |= settings;
        self.new_tab_coming |= new_tab;
        let saved = self.saved_view("settings").unwrap_or_default();
        let this = cx.entity().downgrade();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let settings = settings.then(|| {
                    let workspace = this.clone();
                    cx.new(|cx| {
                        let mut view = SettingsView::new(Section::default(), workspace, window, cx);
                        view.restore_view(saved, cx);
                        view
                    })
                });
                let new_tab = new_tab.then(|| {
                    let workspace = this.clone();
                    cx.new(|cx| NewTabView::new(workspace, window, cx))
                });
                let _ = this.update(cx, |w, cx| {
                    if let Some(view) = settings {
                        w.settings_coming = false;
                        // Still open (it may have closed meanwhile).
                        if w.settings.is_none() && w.panes.is_open(&Content::Settings) {
                            w.settings = Some(view);
                        }
                    }
                    if let Some(view) = new_tab {
                        w.new_tab_coming = false;
                        if w.new_tab.is_none() && w.panes.find(&Content::NewTab).is_some() {
                            w.new_tab = Some(view);
                        }
                    }
                    cx.notify();
                });
            });
        });
    }

    fn sync_helps(&mut self, wanted: &HashMap<(String, u32), String>, cx: &mut Context<Self>) {
        self.views.helps.retain(|key, _| wanted.contains_key(key));
        for (key, label) in wanted {
            if !self.views.helps.contains_key(key) {
                let (backend, target, label) = (self.backend.clone(), key.0.clone(), label.clone());
                let saved = self.saved_view(&view_key("help", &key.0, key.1));
                let view = cx.new(|cx| {
                    let mut view = HelpView::new(backend, target, label, cx);
                    view.restore_view(saved.unwrap_or_default());
                    view
                });
                self.views.helps.insert(key.clone(), view);
            }
        }
    }

    fn sync_dialogs(&mut self, wanted: &HashMap<(String, u32), String>, cx: &mut Context<Self>) {
        self.views.dialogs.retain(|key, _| wanted.contains_key(key));
        for (key, label) in wanted {
            if self.views.dialogs.contains_key(key) {
                continue;
            }
            let (backend, project) = (self.backend.clone(), self.project_key.clone());
            let (target, label) = (key.0.clone(), label.clone());
            let saved = self.saved_view(&view_key("dialog", &key.0, key.1));
            let marks = self.assistant_marks.clone();
            let view = cx.new(|cx| {
                let mut view = DialogView::new(backend, target, label, project, cx);
                view.restore_view(saved.unwrap_or_default());
                view.set_proposed(marks, cx);
                view
            });
            let from = key.clone();
            let events = cx.subscribe(&view, move |this, _, event: &DialogEvent, cx| {
                this.on_dialog_event(&from, event, cx)
            });
            self.views.dialogs.insert(key.clone(), (view, events));
        }
    }

    fn on_dialog_event(
        &mut self,
        from: &(String, u32),
        event: &DialogEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DialogEvent::Written => {
                self.unburned = true;
                self.burn_changed(cx);
                self.dialog_written(from, cx);
            }
            DialogEvent::EmbedWritten(kind, name) => {
                self.unburned = true;
                self.burn_changed(cx);
                // Every tab copy reads again (no tab is the writer).
                match kind {
                    Kind::Table => {
                        for (key, view) in &self.views.tables {
                            if &key.0 == name {
                                view.update(cx, |v, cx| v.load(cx));
                            }
                        }
                    }
                    _ => {
                        for (key, (view, _)) in &self.views.curves {
                            if &key.0 == name {
                                view.update(cx, |v, cx| v.load(cx));
                            }
                        }
                    }
                }
                self.embeds_written(*kind, name, Some(from), cx);
                cx.notify();
            }
            DialogEvent::Open(kind, name, title) => {
                let title = if title.is_empty() {
                    name.clone()
                } else {
                    title.clone()
                };
                self.leave_settings_window(cx);
                self.panes.open(
                    Content::Ini {
                        kind: *kind,
                        target: name.clone(),
                    },
                    title,
                );
                self.panes_changed(cx);
            }
        }
    }

    fn sync_curves(&mut self, wanted: &HashSet<(String, u32)>, cx: &mut Context<Self>) {
        self.views.curves.retain(|key, _| wanted.contains(key));
        for key in wanted {
            if self.views.curves.contains_key(key) {
                continue;
            }
            let backend = self.backend.clone();
            let saved = self.saved_view(&view_key("curve", &key.0, key.1));
            let view = cx.new(|cx| {
                let mut view = CurveView::new(backend, key.0.clone(), cx);
                view.restore_view(saved.unwrap_or_default());
                view
            });
            let from = key.clone();
            let events = cx.subscribe(&view, move |this, emitter, event: &CurveEvent, cx| {
                this.on_curve_event(&from, emitter, event, cx)
            });
            self.views.curves.insert(key.clone(), (view, events));
        }
    }

    fn on_curve_event(
        &mut self,
        from: &(String, u32),
        emitter: Entity<CurveView>,
        event: &CurveEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CurveEvent::History => self.refresh_undo(cx),
            CurveEvent::Walk(back) => {
                let (back, curve) = (*back, emitter.downgrade());
                self.walk_tune(
                    if back { Step::Undo } else { Step::Redo },
                    move |r, cx| {
                        if r == Ok(false) {
                            let _ = curve.update(cx, |c, cx| c.walk_local(back, cx));
                        }
                    },
                    cx,
                )
            }
            CurveEvent::Written => {
                self.unburned = true;
                self.burn_changed(cx);
                self.curve_written(from, cx);
                self.refresh_undo(cx);
            }
        }
    }

    fn sync_tables(&mut self, wanted: &HashSet<(String, u32)>, cx: &mut Context<Self>) {
        self.views.tables.retain(|key, _| wanted.contains(key));
        self.views
            .table_events
            .retain(|key, _| wanted.contains(key));
        for key in wanted {
            if self.views.tables.contains_key(key) {
                continue;
            }
            let (backend, project) = (self.backend.clone(), self.project_key.clone());
            let marks = self.assistant_marks.clone();
            let saved = self.saved_view(&view_key("table", &key.0, key.1));
            let view = cx.new(|cx| {
                let mut view = TableView::new(backend, key.0.clone(), project, cx);
                if let Some(saved) = saved {
                    view.restore_view(saved);
                }
                view.set_proposed(marks.clone(), cx);
                view
            });
            let from = key.clone();
            let events = cx.subscribe(&view, move |this, emitter, event: &TableEvent, cx| {
                this.on_table_event(&from, emitter, event, cx)
            });
            self.views.table_events.insert(key.clone(), events);
            self.views.tables.insert(key.clone(), view);
        }
    }

    fn on_table_event(
        &mut self,
        from: &(String, u32),
        emitter: Entity<TableView>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::History => self.refresh_undo(cx),
            TableEvent::Ask(title) => self.ask_assistant(title.clone(), cx),
            TableEvent::Walk(back) => {
                // Nothing in the tune's history (a tune it can't see): the
                // table's own steps.
                let (back, table) = (*back, emitter.downgrade());
                self.walk_tune(
                    if back { Step::Undo } else { Step::Redo },
                    move |r, cx| {
                        if r == Ok(false) {
                            let _ = table.update(cx, |t, cx| t.walk_local(back, cx));
                        }
                    },
                    cx,
                )
            }
            TableEvent::Written => {
                self.unburned = true;
                self.burn_changed(cx);
                self.table_written(from, cx);
                self.refresh_undo(cx);
            }
        }
    }

    /// A copy of a table wrote new values: the other copies read them.
    pub(super) fn table_written(&mut self, from: &(String, u32), cx: &mut Context<Self>) {
        for (key, view) in &self.views.tables {
            if key.0 == from.0 && key != from {
                view.update(cx, |view, cx| view.load(cx));
            }
        }
        self.embeds_written(Kind::Table, &from.0, None, cx);
    }

    /// Dialog pages' copies of table or curve `name` read again, all but
    /// the page `skip` (the one that wrote).
    pub(super) fn embeds_written(
        &mut self,
        kind: Kind,
        name: &str,
        skip: Option<&(String, u32)>,
        cx: &mut Context<Self>,
    ) {
        for (key, (view, _)) in &self.views.dialogs {
            if Some(key) != skip {
                view.update(cx, |v, cx| v.embed_written(kind, name, cx));
            }
        }
    }

    /// Tables and curves whose tab just came to the front read their values
    /// again (something else may have changed them meanwhile). New views
    /// read on their own.
    pub(super) fn reload_brought_forward(&mut self, cx: &mut Context<Self>) {
        let now: HashSet<(Kind, String, u32)> = self
            .shown_tabs()
            .into_iter()
            .filter_map(|tab| match tab.content {
                Content::Ini { kind, target }
                    if matches!(kind, Kind::Table | Kind::Curve | Kind::Dialog) =>
                {
                    Some((kind, target, tab.copy))
                }
                _ => None,
            })
            .collect();
        for (kind, target, copy) in now.difference(&self.in_front) {
            let key = (target.clone(), *copy);
            match kind {
                Kind::Table => {
                    if let Some(view) = self.views.tables.get(&key) {
                        view.update(cx, |v, cx| v.load(cx));
                    }
                }
                Kind::Dialog => {
                    if let Some((view, _)) = self.views.dialogs.get(&key) {
                        view.update(cx, |v, cx| v.load(cx));
                    }
                }
                _ => {
                    if let Some((view, _)) = self.views.curves.get(&key) {
                        view.update(cx, |v, cx| v.load(cx));
                    }
                }
            }
        }
        self.in_front = now;
    }

    /// The tune changed under every open table and curve: they read again.
    pub(super) fn reload_all(&mut self, cx: &mut Context<Self>) {
        for view in self.views.tables.values() {
            view.update(cx, |v, cx| v.load(cx));
        }
        for (view, _) in self.views.curves.values() {
            view.update(cx, |v, cx| v.load(cx));
        }
        for (view, _) in self.views.dialogs.values() {
            view.update(cx, |v, cx| v.load(cx));
        }
        if let Some((view, _)) = &self.views.tps {
            view.update(cx, |v, cx| v.load(cx));
        }
        if let Some(view) = &self.views.autotune {
            view.update(cx, |v, cx| v.tune_changed(cx));
        }
        if let Some(view) = &self.views.warmup {
            view.update(cx, |v, cx| v.tune_changed(cx));
        }
        if let Some(view) = &self.views.table_compare {
            view.update(cx, |v, cx| v.reload(cx));
        }
        if let Some((view, _)) = &self.views.file_diff {
            view.update(cx, |v, cx| v.tune_changed(cx));
        }
    }

    /// A dialog wrote a constant: other dialogs read theirs again (their
    /// conditions and values may follow it).
    pub(super) fn dialog_written(&mut self, from: &(String, u32), cx: &mut Context<Self>) {
        for (key, (view, _)) in &self.views.dialogs {
            if key != from {
                view.update(cx, |view, cx| view.load(cx));
            }
        }
    }

    /// A copy of a curve wrote new values: the other copies read them.
    pub(super) fn curve_written(&mut self, from: &(String, u32), cx: &mut Context<Self>) {
        for (key, (view, _)) in &self.views.curves {
            if key.0 == from.0 && key != from {
                view.update(cx, |view, cx| view.load(cx));
            }
        }
        self.embeds_written(Kind::Curve, &from.0, None, cx);
    }

    /// The dialog page `tab` shows, if any.
    pub(super) fn tab_dialog(&self, tab: &Tab) -> Option<Entity<DialogView>> {
        match &tab.content {
            Content::Ini {
                kind: Kind::Dialog,
                target,
            } => self
                .views
                .dialogs
                .get(&(target.clone(), tab.copy))
                .map(|(view, _)| view.clone()),
            _ => None,
        }
    }

    /// The curve `tab` shows, if any.
    pub(super) fn tab_curve(&self, tab: &Tab) -> Option<Entity<CurveView>> {
        match &tab.content {
            Content::Ini {
                kind: Kind::Curve,
                target,
            } => self
                .views
                .curves
                .get(&(target.clone(), tab.copy))
                .map(|(view, _)| view.clone()),
            _ => None,
        }
    }

    /// The view `tab` shows, once it has one ([`Workspace::sync_views`]).
    pub(super) fn tab_view(&self, tab: &Tab) -> Option<AnyElement> {
        // Tables, curves and dialogs redraw only when they change, not at
        // the live data's rate: a 32x32 grid is a thousand cells.
        let cached = |view: AnyView| {
            view.cached(StyleRefinement::default().size_full())
                .into_any_element()
        };
        let key = |target: &String| (target.clone(), tab.copy);
        match &tab.content {
            Content::Ini { kind, target } => match kind {
                Kind::Table => self
                    .views
                    .tables
                    .get(&key(target))
                    .map(|v| cached(v.clone().into())),
                Kind::Curve => self
                    .views
                    .curves
                    .get(&key(target))
                    .map(|(v, _)| cached(v.clone().into())),
                Kind::Dialog => self
                    .dialog_table_view(target, tab.copy)
                    .map(|v| cached(v.into()))
                    .or_else(|| {
                        let (v, _) = self.views.dialogs.get(&key(target))?;
                        Some(cached(v.clone().into()))
                    }),
                Kind::Help => self
                    .views
                    .helps
                    .get(&key(target))
                    .map(|v| v.clone().into_any_element()),
                Kind::Builtin if target == "std_ms2gentherm" => {
                    self.views.temp_cal.clone().map(|v| v.into_any_element())
                }
                Kind::Builtin if target == "std_ms2geno2" => {
                    self.views.afr_cal.clone().map(|v| v.into_any_element())
                }
                _ => None,
            },
            Content::Log => self
                .views
                .logs
                .get(&tab.copy)
                .map(|v| v.clone().into_any_element()),
            Content::Tool { id } if id == "tps_calibration" => self
                .views
                .tps
                .as_ref()
                .map(|(v, _)| v.clone().into_any_element()),
            Content::Tool { id } if id == TRIGGER_TAB => {
                self.views.trigger.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == DELAY_TAB => {
                self.views.delay.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == WARMUP_TAB => {
                self.views.warmup.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == CONSOLE_TAB => {
                self.views.console.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == LUA_TAB => {
                self.views.lua.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == PLUGINS_TAB => self
                .views
                .plugins
                .as_ref()
                .map(|(v, _)| v.clone().into_any_element()),
            Content::Tool { id } if id == COMPARE_TAB => self
                .views
                .table_compare
                .clone()
                .map(|v| v.into_any_element()),
            Content::Tool { id } if id == DIFF_TAB => self
                .views
                .file_diff
                .as_ref()
                .map(|(v, _)| v.clone().into_any_element()),
            Content::Tool { id } if id == FIRMWARE_TAB => self
                .views
                .firmware
                .as_ref()
                .map(|(v, _)| v.clone().into_any_element()),
            Content::Tool { id } if id == GUIDE_TAB => {
                self.views.guide.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == MANUAL_TAB => {
                self.views.manual.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == DYNO_TAB => {
                self.views.dyno.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == MATH_TAB => self
                .views
                .math
                .as_ref()
                .map(|(v, _)| v.clone().into_any_element()),
            Content::Tool { id } if id == CAN_TAB => {
                self.views.can.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == LINK_TAB => {
                self.views.link.clone().map(|v| v.into_any_element())
            }
            Content::Tool { id } if id == AUTOTUNE_TAB => {
                self.views.autotune.clone().map(|v| v.into_any_element())
            }
            _ => None,
        }
    }

    /// The table each pane shows, if any.
    pub(super) fn visible_tables(&self) -> Vec<Entity<TableView>> {
        self.shown_tabs()
            .iter()
            .filter_map(|tab| self.tab_table(tab))
            .collect()
    }

    /// The tabs on screen: each pane's active one, and those in windows of
    /// their own.
    pub(super) fn shown_tabs(&self) -> Vec<Tab> {
        self.panes
            .order()
            .into_iter()
            .filter_map(|pane| self.panes.tabs(pane)?.active().cloned())
            .chain(self.panes.popped().iter().map(|p| p.tab.clone()))
            .collect()
    }

    /// The table `tab` shows, directly or as its dialog's.
    pub(super) fn tab_table(&self, tab: &Tab) -> Option<Entity<TableView>> {
        match &tab.content {
            Content::Ini {
                kind: Kind::Table,
                target,
            } => self.views.tables.get(&(target.clone(), tab.copy)).cloned(),
            Content::Ini {
                kind: Kind::Dialog,
                target,
            } => self.dialog_table_view(target, tab.copy),
            _ => None,
        }
    }

    /// The table view a dialog tab shows until M3, if it has one.
    pub(super) fn dialog_table_view(&self, dialog: &str, copy: u32) -> Option<Entity<TableView>> {
        let table = self.views.dialog_tables.get(dialog)?.as_ref()?;
        self.views.tables.get(&(table.clone(), copy)).cloned()
    }

    /// Ask which table `dialog` is built around, then show it.
    pub(super) fn ask_dialog_table(&mut self, dialog: String, cx: &mut Context<Self>) {
        // Asked once: a failed answer counts as "none".
        self.views.dialog_tables.insert(dialog.clone(), None);
        let name = dialog.clone();
        let ask = self
            .backend
            .run(|b| async move { b.get_table_only_dialog(name).await.ok().flatten() });
        cx.spawn(async move |this, cx| {
            let table = ask.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if table.is_some() && this.views.dialog_tables.contains_key(&dialog) {
                    this.views.dialog_tables.insert(dialog, table);
                    this.sync_views(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::Wanted;
    use crate::menu_tree::Kind;
    use crate::tabs::{Content, Tab};

    fn ini(kind: Kind, target: &str, title: &str, copy: u32) -> Tab {
        let mut tab = Tab::new(
            Content::Ini {
                kind,
                target: target.into(),
            },
            title,
        );
        tab.copy = copy;
        tab
    }

    #[test]
    fn each_open_tab_asks_for_its_own_view() {
        let tabs = [
            ini(Kind::Table, "veTable1Tbl", "VE Table", 0),
            ini(Kind::Table, "veTable1Tbl", "VE Table", 1),
            ini(Kind::Curve, "cltCorr", "Warmup", 0),
            ini(Kind::Dialog, "injChars", "Injector Setup", 0),
            ini(Kind::Help, "veHelp", "About VE", 0),
            ini(Kind::Builtin, "std_ms2geno2", "Calibrate AFR", 0),
            ini(Kind::Builtin, "std_separator", "Nothing", 0),
            Tab::new(
                Content::Tool {
                    id: "tps_calibration".into(),
                },
                "Calibrate TPS",
            ),
            Tab::new(Content::Dashboard, "Dashboard"),
            Tab::new(Content::Settings, "Settings"),
            Tab::new(Content::Log, "Log"),
            Tab {
                copy: 2,
                ..Tab::new(Content::Log, "Log")
            },
        ];
        let wanted = Wanted::of(&tabs);
        let key = |t: &str, c| (t.to_string(), c);
        assert_eq!(
            wanted.tables,
            [key("veTable1Tbl", 0), key("veTable1Tbl", 1)].into()
        );
        assert_eq!(wanted.curves, [key("cltCorr", 0)].into());
        assert_eq!(
            wanted.dialogs,
            [(key("injChars", 0), "Injector Setup".to_string())].into()
        );
        assert_eq!(
            wanted.helps,
            [(key("veHelp", 0), "About VE".to_string())].into()
        );
        assert!(wanted.afr_cal && wanted.tps && !wanted.temp_cal);
        assert_eq!(wanted.logs, [0, 2].into());
        assert_eq!(Wanted::of(&[]), Wanted::default());
    }
}
