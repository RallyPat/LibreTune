//! The dashboard: a `.ltdash.xml` / `.dash` file's gauges as instrument
//! cards on a grid that reflows with the window.
//!
//! [`model`] turns the file's gauges into cards (kind, tile size, order);
//! the cards themselves are `ui::gauge`. Numbers show the latest value;
//! arcs and bars glide to it with a time-constant smoothing and stop asking
//! for frames once they arrive.

mod edit;
pub mod geom;
mod light_panel;
mod manage;
pub mod model;
mod panel;
pub mod prefs;

use gpui_kit::component::scroll::ScrollableElement as _;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::channels::ChannelInfo;
use libretune_backend::dash_layout::DashFileInfo;
use libretune_backend::ini_meta::GaugeInfo;
use libretune_core::dash::{DashFile, GaugeConfig, IndicatorConfig, TsColor};
use libretune_core::display_units::UnitPrefs;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::theme::text;
use crate::ui;
use crate::units::Units;
use geom::{demo_at, ema_step, fixed, settled, sweep_at, zone, Peak, Zone};
use model::{Kind, SeriesSpec, Tile};
use prefs::DashPrefs;

/// How many samples a channel's history keeps (at 20 Hz, 15 s).
pub const HISTORY: usize = 300;
/// The grid: its padding, the gap between cards, a cell's narrowest width.
const PAD: f32 = 16.;
const GAP: f32 = 12.;
const MIN_CELL: f32 = 190.;

/// A gauge's moving parts between frames.
struct Motion {
    /// Where the graphic stands, gliding towards `target`.
    shown: f64,
    target: f64,
    peak: Peak,
    zone: Zone,
}

/// A gauge as shown: its file settings in the preferred units.
struct Gauge {
    config: GaugeConfig,
    kind: Kind,
    tile: Tile,
    /// The file's units for the gauge, which its channel's values are in.
    source_units: String,
    /// Its channel's key in the live values, once found.
    key: Option<String>,
    /// A trend's further lines.
    series: Vec<SeriesSpec>,
    /// Whether a value has arrived.
    live: bool,
    /// INI expressions that must all hold for the card to show.
    conditions: Vec<String>,
    motion: Motion,
}

pub struct DashView {
    backend: BackendHandle,
    list: Vec<DashFileInfo>,
    /// The dashboard shown: its path and file as read.
    path: Option<String>,
    file: Option<Rc<DashFile>>,
    /// The file with its gauges' ranges from the INI, when synced.
    synced: Option<Rc<DashFile>>,
    /// When the last values were taken (ms since `started`), to keep to
    /// the refresh rate.
    last_live: Option<f64>,
    problem: Option<String>,
    loading: bool,
    gauges: Vec<Gauge>,
    indicators: Vec<(IndicatorConfig, Vec<String>)>,
    /// The enabled conditions' last results (one that can't be evaluated
    /// shows its card), when they were asked last (ms), and whether an
    /// answer is awaited.
    condition_results: HashMap<String, bool>,
    conditions_asked: f64,
    conditions_pending: bool,
    values: HashMap<String, f64>,
    /// Recent values of the channels a graph shows, by channel key, as
    /// they arrive (in the ECU's units).
    history: HashMap<String, VecDeque<f64>>,
    /// Each channel's units in the INI, for trend lines (which name a
    /// channel but no units).
    channel_units: HashMap<String, String>,
    started: Instant,
    last_frame: Option<f64>,
    /// A sweep through the gauges' ranges: since when (ms), and whether it
    /// is the looping demo (else the startup sweep, once).
    sweep: Option<(f64, bool)>,
    /// The units the gauges were converted to.
    prefs: Option<UnitPrefs>,
    /// The grid's width as last measured.
    width: Rc<Cell<f32>>,
    /// The INI's channels, for the designer's channel search.
    channels: Rc<Vec<ChannelInfo>>,
    /// The INI's gauges, for the designer.
    ini_gauges: Rc<Vec<GaugeInfo>>,
    /// The designer, while the layout is being edited.
    editing: Option<Editing>,
    focus: FocusHandle,
    /// Debug runs: open the designer once the dashboard is read, with
    /// this card's settings (screenshots).
    debug_edit: Option<String>,
    /// Debug builds: the ⋯ menu drawn open (`LIBRETUNE_DEBUG_DASH_MENU`),
    /// for screenshots.
    debug_menu: Option<Entity<gpui_kit::component::menu::PopupMenu>>,
}

/// The designer's state.
struct Editing {
    layout: edit::Layout,
    /// The file the cards came from (ranges as shown).
    base: Rc<DashFile>,
    selected: Option<usize>,
    panel: Option<(Entity<panel::CardPanel>, Subscription)>,
    /// The chosen light, and its settings (only one panel is open).
    light: Option<usize>,
    light_panel: Option<(Entity<light_panel::LightPanel>, Subscription)>,
}

/// A card being dragged to a new place.
#[derive(Clone)]
struct DraggedCard {
    index: usize,
    title: SharedString,
    lt: Lt,
}

impl Render for DraggedCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = self.lt.colors;
        div()
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(colors.panel)
            .border_1()
            .border_color(colors.accent)
            .shadow_md()
            .text_size(self.lt.text(text::BODY))
            .text_color(colors.text)
            .child(self.title.clone())
    }
}

impl DashView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Units>(|this, cx| this.rebuild(cx))
            .detach();
        // Auto-sync turned on syncs the dashboard shown; off shows the
        // file's own ranges again.
        cx.observe_global::<DashPrefs>(|this, cx| {
            let on = DashPrefs::get(cx).auto_sync;
            if on && this.synced.is_none() && this.editing.is_none() {
                this.sync_ranges(None, cx);
            } else if !on && this.synced.is_some() && this.editing.is_none() {
                this.synced = None;
                this.rebuild(cx);
            }
        })
        .detach();
        let mut this = Self {
            backend,
            list: Vec::new(),
            path: None,
            file: None,
            synced: None,
            last_live: None,
            problem: None,
            loading: true,
            gauges: Vec::new(),
            indicators: Vec::new(),
            condition_results: HashMap::new(),
            conditions_asked: f64::NEG_INFINITY,
            conditions_pending: false,
            values: HashMap::new(),
            history: HashMap::new(),
            channel_units: HashMap::new(),
            started: Instant::now(),
            last_frame: None,
            sweep: None,
            prefs: None,
            width: Rc::new(Cell::new(0.)),
            channels: Rc::new(Vec::new()),
            ini_gauges: Rc::new(Vec::new()),
            editing: None,
            focus: cx.focus_handle(),
            debug_edit: None,
            debug_menu: None,
        };
        this.start(cx);
        this
    }

    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.
    }

    /// The dashboards there are, and the one to start with: the last one
    /// chosen, else Telemetry Live, Basic, the first LibreTune one, the
    /// first.
    fn start(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let list = b.list_available_dashes().await.map_err(|e| e.to_string())?;
            let settings = b.get_settings().await.ok();
            Ok::<_, String>((list, settings))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| match result {
                Ok((list, settings)) => {
                    let saved = settings.as_ref().and_then(|s| s.selected_dashboard.clone());
                    if let Some(s) = &settings {
                        cx.set_global(DashPrefs::from_settings(s));
                    }
                    // Debug runs can ask for one by name (screenshots).
                    let asked = cfg!(debug_assertions)
                        .then(|| std::env::var("LIBRETUNE_DEBUG_DASH").ok())
                        .flatten()
                        .and_then(|n| {
                            list.iter()
                                .find(|d| dash_name(&d.path) == n)
                                .map(|d| d.path.clone())
                        });
                    let pick = asked.or_else(|| start_dashboard(&list, saved.as_deref()));
                    // Debug runs can start the gauge demo (screenshots).
                    if cfg!(debug_assertions)
                        && std::env::var_os("LIBRETUNE_DEBUG_DASH_DEMO").is_some()
                    {
                        this.sweep = Some((this.now_ms(), true));
                    }
                    if cfg!(debug_assertions) {
                        if let Ok(card) = std::env::var("LIBRETUNE_DEBUG_DASH_EDIT") {
                            this.debug_edit = Some(card);
                        }
                    }
                    this.list = list;
                    match pick {
                        Some(path) => this.open(path, false, cx),
                        None => {
                            this.loading = false;
                            cx.notify();
                        }
                    }
                }
                Err(e) => {
                    this.loading = false;
                    this.problem = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Show a dashboard; `remember` saves it as the one to start with.
    pub fn open(&mut self, path: String, remember: bool, cx: &mut Context<Self>) {
        self.loading = true;
        self.path = Some(path.clone());
        let p = path.clone();
        let read = self.backend.run(|b| async move {
            let file = b
                .get_dash_file(p.clone())
                .await
                .map_err(|e| e.to_string())?;
            if remember {
                let name = std::path::Path::new(&p)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let _ = b.update_setting("selected_dashboard".into(), name).await;
            }
            Ok::<_, String>(file)
        });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.path.as_deref() != Some(path.as_str()) {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(file) => {
                        this.problem = None;
                        this.file = Some(Rc::new(file));
                        this.synced = None;
                        this.rebuild(cx);
                        if !this.engine_running() && this.sweep.is_none_or(|(_, demo)| !demo) {
                            this.sweep = Some((this.now_ms(), false));
                        }
                        if DashPrefs::get(cx).auto_sync {
                            this.sync_ranges(None, cx);
                        }
                    }
                    Err(e) => {
                        this.file = None;
                        this.gauges.clear();
                        this.indicators.clear();
                        this.problem = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The cards again from the file, in the preferred units.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let prefs = Units::get(cx);
        self.prefs = Some(prefs);
        let Some(file) = self.synced.clone().or_else(|| self.file.clone()) else {
            return;
        };
        // While editing, the designer's cards (all shown); else the file's.
        let source: Vec<(GaugeConfig, Vec<String>)> = match &self.editing {
            Some(e) => e
                .layout
                .cards
                .iter()
                .map(|c| (c.gauge.clone(), Vec::new()))
                .collect(),
            None => model::gauge_order(&file)
                .into_iter()
                .map(|p| (p.item.clone(), p.conditions))
                .collect(),
        };
        let old: HashMap<String, Motion> = std::mem::take(&mut self.gauges)
            .into_iter()
            .map(|g| (g.config.id.clone(), g.motion))
            .collect();
        let mut old = old;
        self.gauges = source
            .into_iter()
            .map(|(raw, conditions)| {
                let g = &raw;
                let config = convert(g, &prefs);
                let kind = model::kind_of(&config);
                let start = config.min;
                Gauge {
                    kind,
                    tile: model::tile_of(&config, kind),
                    source_units: g.units.clone(),
                    series: model::series_specs(&config),
                    key: None,
                    live: false,
                    conditions,
                    // A card edited in the designer keeps its place.
                    motion: old.remove(&g.id).unwrap_or(Motion {
                        shown: start,
                        target: start,
                        peak: Peak::seed(&config, start),
                        zone: Zone::Normal,
                    }),
                    config,
                }
            })
            .collect();
        let indicators = match &self.editing {
            Some(e) => e
                .layout
                .lights
                .iter()
                .map(|l| (l.indicator.clone(), Vec::new()))
                .collect(),
            None => model::indicator_order(&file)
                .into_iter()
                .map(|p| (p.item.clone(), p.conditions))
                .collect(),
        };
        self.indicators = indicators;
        self.last_frame = None;
        let values = std::mem::take(&mut self.values);
        self.take_live(&values, cx);
        cx.notify();
    }

    /// The dashboards again, then show `then` (a path) or, if the one shown
    /// is gone, the start choice.
    fn refresh(&mut self, then: Option<String>, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let list = b.list_available_dashes().await.map_err(|e| e.to_string())?;
            let saved = b
                .get_settings()
                .await
                .ok()
                .and_then(|s| s.selected_dashboard);
            Ok::<_, String>((list, saved))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok((list, saved))) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let current = this
                    .path
                    .clone()
                    .filter(|p| list.iter().any(|d| &d.path == p));
                this.list = list;
                match then.or(current) {
                    Some(path) => this.open(path, true, cx),
                    None => match start_dashboard(&this.list, saved.as_deref()) {
                        Some(path) => this.open(path, true, cx),
                        None => {
                            this.path = None;
                            this.file = None;
                            this.synced = None;
                            this.gauges.clear();
                            this.indicators.clear();
                            cx.notify();
                        }
                    },
                }
            });
        })
        .detach();
    }

    /// Run a file action on the backend; then show the path it returns, or
    /// toast its error.
    fn file_action<F, Fut>(
        &mut self,
        what: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: F,
    ) where
        F: FnOnce(std::sync::Arc<libretune_backend::Backend>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<Option<String>, String>> + Send + 'static,
    {
        let handle = window.window_handle();
        let done = self.backend.run(run);
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| match result {
                Ok(path) => this.refresh(path, cx),
                Err(e) => notify::toast(handle, Toast::Error, format!("Couldn't {what}: {e}"), cx),
            });
        })
        .detach();
    }

    fn current_name(&self) -> String {
        self.path.as_deref().map(dash_name).unwrap_or_default()
    }

    fn new_dashboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        manage::ask_name(
            "New Dashboard",
            "My Dashboard",
            "Create",
            window,
            cx,
            move |name, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.file_action("create the dashboard", window, cx, move |b| async move {
                        b.create_new_dashboard(name, "basic".into())
                            .await
                            .map(Some)
                            .map_err(|e| e.to_string())
                    });
                });
            },
        );
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let this = cx.entity().downgrade();
        let initial = format!("{} (Copy)", self.current_name());
        manage::ask_name(
            "Duplicate Dashboard",
            &initial,
            "Duplicate",
            window,
            cx,
            move |name, window, cx| {
                let path = path.clone();
                let _ = this.update(cx, |this, cx| {
                    this.file_action("duplicate the dashboard", window, cx, move |b| async move {
                        b.duplicate_dashboard(path, name)
                            .await
                            .map(Some)
                            .map_err(|e| e.to_string())
                    });
                });
            },
        );
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let this = cx.entity().downgrade();
        let initial = self.current_name();
        manage::ask_name(
            "Rename Dashboard",
            &initial,
            "Rename",
            window,
            cx,
            move |name, window, cx| {
                let path = path.clone();
                let _ = this.update(cx, |this, cx| {
                    this.file_action("rename the dashboard", window, cx, move |b| async move {
                        b.rename_dashboard(path, name)
                            .await
                            .map(Some)
                            .map_err(|e| e.to_string())
                    });
                });
            },
        );
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let name = self.current_name();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete “{name}”?"),
            Some("The dashboard file is deleted. This can't be undone."),
            &["Delete", "Cancel"],
            cx,
        );
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.path = None;
                    this.file_action("delete the dashboard", window, cx, move |b| async move {
                        b.delete_dashboard(path)
                            .await
                            .map(|_| None)
                            .map_err(|e| e.to_string())
                    });
                });
            });
        })
        .detach();
    }

    /// Save a copy of the dashboard where the user picks.
    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(file), Some(path)) = (self.file.clone(), self.path.clone()) else {
            return;
        };
        let file_name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Dashboard.ltdash.xml".into());
        let folder = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&folder, Some(&file_name));
        let handle = window.window_handle();
        let backend = self.backend.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(to))) = picked.await else {
                return;
            };
            let shown = to.display().to_string();
            let file = (*file).clone();
            let saved = backend
                .run(move |b| async move {
                    b.export_dashboard(to.display().to_string(), file)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
                .and_then(|r| r);
            cx.update(|cx| match saved {
                Ok(()) => notify::toast(handle, Toast::Success, format!("Exported to {shown}"), cx),
                Err(e) => notify::toast(
                    handle,
                    Toast::Error,
                    format!("Couldn't export the dashboard: {e}"),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Copy dashboard files (`.ltdash.xml`, TS `.dash` / `.gauge`) into the
    /// dashboards folder, asking about each one whose name is taken; then
    /// show the first.
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        let handle = window.window_handle();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let mut first: Option<String> = None;
            let (mut done, mut failed) = (0, Vec::new());
            for source in paths {
                let file_name = source
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let name = file_name.clone();
                let conflict = backend
                    .run(move |b| async move { b.check_dash_conflict(name).await.map_err(|e| e.to_string()) })
                    .await
                    .and_then(|r| r);
                let (rename_to, overwrite) = match conflict {
                    Ok(c) if c.has_conflict => {
                        let asked = handle.update(cx, |_, window, cx| {
                            window.prompt(
                                PromptLevel::Info,
                                &format!("“{file_name}” is already in your dashboards"),
                                Some("Keep both (the new one gets another name), replace the one you have, or skip this file."),
                                &["Keep Both", "Replace", "Skip"],
                                cx,
                            )
                        });
                        let index = match asked {
                            Ok(answer) => answer.await.unwrap_or(2),
                            Err(_) => 2,
                        };
                        match index {
                            0 => (c.suggested_name, false),
                            1 => (None, true),
                            _ => continue,
                        }
                    }
                    Ok(_) => (None, false),
                    Err(e) => {
                        failed.push(format!("{file_name}: {e}"));
                        continue;
                    }
                };
                let source = source.display().to_string();
                let result = backend
                    .run(move |b| async move { b.import_dash_file(source, rename_to, overwrite).await.map_err(|e| e.to_string()) })
                    .await
                    .and_then(|r| r);
                match result {
                    Ok(r) if r.success => {
                        done += 1;
                        if first.is_none() {
                            first = r.file_info.map(|i| i.path);
                        }
                    }
                    Ok(r) => failed.push(format!("{file_name}: {}", r.error.unwrap_or_default())),
                    Err(e) => failed.push(format!("{file_name}: {e}")),
                }
            }
            let _ = this.update(cx, |this, cx| {
                if done > 0 {
                    let n = if done == 1 { "1 dashboard".to_string() } else { format!("{done} dashboards") };
                    notify::toast(handle, Toast::Success, format!("Imported {n}"), cx);
                    this.refresh(first, cx);
                }
                if !failed.is_empty() {
                    notify::toast(handle, Toast::Error, format!("Couldn't import {}", failed.join("; ")), cx);
                }
            });
        })
        .detach();
    }

    /// Put the built-in dashboards back, removing every other one.
    fn reset_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            "Reset dashboards to the defaults?",
            Some("Every dashboard file is deleted, yours and imported ones, and Basic, Tuning and Telemetry Live are made again."),
            &["Reset", "Cancel"],
            cx,
        );
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.path = None;
                    this.file_action("reset the dashboards", window, cx, |b| async move {
                        b.reset_dashboards_to_defaults()
                            .await
                            .map(|_| None)
                            .map_err(|e| e.to_string())
                    });
                });
            });
        })
        .detach();
    }

    /// The INI's channels' units.
    /// A new INI: its channels (units, and names for the designer), and
    /// the gauges' ranges again.
    pub fn set_channels(&mut self, channels: Vec<ChannelInfo>, cx: &mut Context<Self>) {
        self.channel_units = channels
            .iter()
            .map(|c| (c.name.clone(), c.units.clone()))
            .collect();
        self.channels = Rc::new(channels);
        self.panel_sources(cx);
        let read = self
            .backend
            .run(|b| async move { b.get_gauge_configs().await.unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            if let Ok(gauges) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.ini_gauges = Rc::new(gauges);
                    this.panel_sources(cx);
                });
            }
        })
        .detach();
        self.rebuild(cx);
        if DashPrefs::get(cx).auto_sync {
            self.sync_ranges(None, cx);
        }
    }

    /// Bring the gauges' ranges in line with the INI. With a window (the
    /// menu's Sync Ranges from INI) the result is saved to the file and a
    /// toast says how many changed; otherwise (on loading) it's only shown.
    fn sync_ranges(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let (Some(file), Some(path)) = (self.file.clone(), self.path.clone()) else {
            return;
        };
        let handle = window.map(|w| w.window_handle());
        let save = handle.is_some();
        let target = path.clone();
        let file = (*file).clone();
        let done = self.backend.run(move |b| async move {
            let (synced, changed) = b.sync_dash_ranges(file).await.map_err(|e| e.to_string())?;
            if save && changed > 0 {
                b.save_dash_file(target, synced.clone())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok::<_, String>((synced, changed))
        });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.path.as_deref() != Some(path.as_str()) {
                    return;
                }
                match result {
                    Ok((synced, changed)) => {
                        let synced = Rc::new(synced);
                        if save {
                            this.file = Some(synced.clone());
                        }
                        this.synced = Some(synced);
                        this.rebuild(cx);
                        if let Some(handle) = handle {
                            let msg = match changed {
                                0 => "The gauges already match the INI".to_string(),
                                1 => "1 gauge updated from the INI".to_string(),
                                n => format!("{n} gauges updated from the INI"),
                            };
                            notify::toast(handle, Toast::Success, msg, cx);
                        }
                    }
                    // Without an INI there is nothing to sync from.
                    Err(e) => {
                        if let Some(handle) = handle {
                            notify::toast(
                                handle,
                                Toast::Error,
                                format!("Couldn't sync the ranges: {e}"),
                                cx,
                            );
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Edit the layout: the cards as shown, in the designer.
    fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.synced.clone().or_else(|| self.file.clone()) else {
            return;
        };
        if self.demo_running() {
            self.sweep = None;
        }
        self.editing = Some(Editing {
            layout: edit::Layout::from_file(&base),
            base,
            selected: None,
            panel: None,
            light: None,
            light_panel: None,
        });
        window.focus(&self.focus, cx);
        self.rebuild(cx);
    }

    /// Leave the designer, asking first when there are changes.
    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.editing.as_ref().is_some_and(|e| e.layout.changed());
        if !changed {
            self.editing = None;
            self.rebuild(cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard the layout changes?",
            None,
            &["Discard", "Keep Editing"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    this.editing = None;
                    this.rebuild(cx);
                });
            }
        })
        .detach();
    }

    /// Save the layout to the dashboard's file and leave the designer.
    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(e), Some(path)) = (&self.editing, self.path.clone()) else {
            return;
        };
        let file = e.layout.apply(&e.base);
        let handle = window.window_handle();
        let to_save = file.clone();
        let saved = self.backend.run(move |b| async move {
            b.save_dash_file(path, to_save)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = saved.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.editing = None;
                    this.file = Some(Rc::new(file));
                    this.synced = None;
                    this.rebuild(cx);
                    notify::toast(handle, Toast::Success, "Dashboard saved", cx);
                }
                Err(e) => notify::toast(
                    handle,
                    Toast::Error,
                    format!("Couldn't save the dashboard: {e}"),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Change the layout, then show it.
    fn edit_layout(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Editing)) {
        if let Some(e) = &mut self.editing {
            f(e);
            if e.selected.is_some_and(|i| i >= e.layout.cards.len()) {
                e.selected = None;
                e.panel = None;
            }
            if e.light.is_some_and(|i| i >= e.layout.lights.len()) {
                e.light = None;
                e.light_panel = None;
            }
            self.rebuild(cx);
        }
    }

    /// The open card panel searches the current channels and gauges.
    fn panel_sources(&mut self, cx: &mut Context<Self>) {
        let (channels, gauges) = (self.channels.clone(), self.ini_gauges.clone());
        if let Some((panel, _)) = self.editing.as_ref().and_then(|e| e.panel.as_ref()) {
            panel.update(cx, |p, cx| p.set_sources(channels.clone(), gauges, cx));
        }
        if let Some((panel, _)) = self.editing.as_ref().and_then(|e| e.light_panel.as_ref()) {
            panel.update(cx, |p, cx| p.set_channels(channels, cx));
        }
    }

    /// Show card `i`'s settings in the side panel (`None`: close it).
    fn select(&mut self, i: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let channels = self.channels.clone();
        let ini_gauges = self.ini_gauges.clone();
        let Some(e) = &mut self.editing else {
            return;
        };
        e.layout.stop_typing();
        if e.selected == i && e.panel.is_some() {
            return;
        }
        e.selected = i;
        if i.is_some() {
            e.light = None;
            e.light_panel = None;
        }
        let gauge = i
            .and_then(|i| e.layout.cards.get(i))
            .map(|c| c.gauge.clone());
        let prefs = self.prefs.unwrap_or_else(|| Units::get(cx));
        let Some(e) = &mut self.editing else {
            return;
        };
        e.panel = gauge.map(|gauge| {
            let gauge = convert(&gauge, &prefs);
            let panel = cx.new(|cx| panel::CardPanel::new(gauge, channels, ini_gauges, window, cx));
            let sub = cx.subscribe_in(&panel, window, Self::panel_event);
            (panel, sub)
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Show light `i`'s settings in the side panel (`None`: close it).
    fn select_light(&mut self, i: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let channels = self.channels.clone();
        let Some(e) = &mut self.editing else {
            return;
        };
        e.layout.stop_typing();
        if e.light == i && e.light_panel.is_some() {
            return;
        }
        e.light = i;
        if i.is_some() {
            e.selected = None;
            e.panel = None;
        }
        let indicator = i
            .and_then(|i| e.layout.lights.get(i))
            .map(|l| l.indicator.clone());
        e.light_panel = indicator.map(|indicator| {
            let panel = cx.new(|cx| light_panel::LightPanel::new(indicator, channels, window, cx));
            let sub = cx.subscribe_in(&panel, window, Self::light_event);
            (panel, sub)
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn light_event(
        &mut self,
        _: &Entity<light_panel::LightPanel>,
        event: &light_panel::LightEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use light_panel::LightEvent as L;
        let Some(i) = self.editing.as_ref().and_then(|e| e.light) else {
            return;
        };
        match event {
            L::Changed(l) => {
                let l = l.clone();
                self.edit_layout(cx, |e| e.layout.type_into_light(i, l));
            }
            L::Picked(l) => {
                let l = l.clone();
                self.edit_layout(cx, |e| e.layout.set_light(i, l));
            }
            L::Delete => {
                self.edit_layout(cx, |e| e.layout.remove_light(i));
                self.select_light(None, window, cx);
            }
            L::Close => self.select_light(None, window, cx),
        }
    }

    /// A new light at the end, its settings open.
    fn add_light(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let indicator = libretune_core::dash::IndicatorConfig {
            on_text: "New light".into(),
            off_text: String::new(),
            on_background_color: light_panel::level_color(ui::Level::Normal),
            ..Default::default()
        };
        let mut added = None;
        self.edit_layout(cx, |e| added = Some(e.layout.add_light(indicator)));
        self.select_light(added, window, cx);
    }

    fn panel_event(
        &mut self,
        panel: &Entity<panel::CardPanel>,
        event: &panel::PanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use panel::PanelEvent as P;
        let Some(i) = self.editing.as_ref().and_then(|e| e.selected) else {
            return;
        };
        // The panel shows the card in the preferred units; the file keeps its own.
        let prefs = self.prefs.unwrap_or_else(|| Units::get(cx));
        let raw = self
            .editing
            .as_ref()
            .and_then(|e| e.layout.cards.get(i))
            .map(|c| c.gauge.clone());
        let Some(raw) = raw else {
            return;
        };
        let back = |g: &GaugeConfig| unconvert(g, &raw, &prefs);
        match event {
            P::Changed(g) => {
                let g = back(g);
                self.edit_layout(cx, |e| e.layout.type_into(i, g));
            }
            P::Picked(g) => {
                let g = back(g);
                self.edit_layout(cx, |e| e.layout.set(i, g));
            }
            P::ChannelPicked(g) => {
                let g = back(g);
                self.edit_layout(cx, |e| e.layout.set(i, g.clone()));
                self.ini_range(i, g, panel.clone(), None, cx);
            }
            P::IniGauge(info, shown) => {
                let mut g = back(shown);
                g.output_channel = info.channel.clone();
                let mut file = DashFile::default();
                file.gauge_cluster
                    .components
                    .push(libretune_core::dash::DashComponent::Gauge(Box::new(g)));
                libretune_backend::dash_files::apply_gauge_infos(
                    &mut file,
                    std::slice::from_ref(info),
                );
                let Some(libretune_core::dash::DashComponent::Gauge(g)) =
                    file.gauge_cluster.components.pop()
                else {
                    return;
                };
                let g = *g;
                self.edit_layout(cx, |e| e.layout.set(i, g.clone()));
                let shown = convert(&g, &prefs);
                panel.update(cx, |p, cx| p.show(shown, window, cx));
            }
            P::UseIniRange => {
                self.ini_range(i, raw, panel.clone(), Some(window.window_handle()), cx);
            }
            P::Delete => {
                self.edit_layout(cx, |e| e.layout.remove(i));
                self.select(None, window, cx);
            }
            P::Close => self.select(None, window, cx),
        }
    }

    /// Card `i` with the INI's title, units, range and limits for its
    /// channel; `toast` says when the INI has none.
    fn ini_range(
        &mut self,
        i: usize,
        gauge: GaugeConfig,
        panel: Entity<panel::CardPanel>,
        toast: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        let mut file = DashFile::default();
        file.gauge_cluster
            .components
            .push(libretune_core::dash::DashComponent::Gauge(Box::new(gauge)));
        let done = self
            .backend
            .run(move |b| async move { b.sync_dash_ranges(file).await.map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let synced = match result {
                    Ok((f, n)) if n > 0 => {
                        f.gauge_cluster
                            .components
                            .into_iter()
                            .find_map(|c| match c {
                                libretune_core::dash::DashComponent::Gauge(g) => Some(*g),
                                _ => None,
                            })
                    }
                    _ => None,
                };
                match (synced, toast) {
                    (Some(g), _) => {
                        this.edit_layout(cx, |e| e.layout.set(i, g.clone()));
                        if let Some(handle) = toast.or_else(|| cx.windows().first().copied()) {
                            let shown = convert(&g, &this.prefs.unwrap_or_else(|| Units::get(cx)));
                            let _ = handle.update(cx, |_, window, cx| {
                                panel.update(cx, |p, cx| p.show(shown, window, cx));
                            });
                        }
                    }
                    (None, Some(handle)) => notify::toast(
                        handle,
                        Toast::Info,
                        "The INI has no gauge for this channel",
                        cx,
                    ),
                    (None, None) => {}
                }
            });
        })
        .detach();
    }

    /// A new card at the end, its settings open.
    fn add_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut g = GaugeConfig {
            title: "New card".into(),
            min: 0.,
            max: 100.,
            value_digits: 0,
            ..GaugeConfig::default()
        };
        edit::set_kind(&mut g, Kind::Number);
        let mut added = None;
        self.edit_layout(cx, |e| added = Some(e.layout.add(g)));
        self.select(added, window, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_layout(cx, |e| {
            e.layout.undo();
        });
        self.refresh_panel(window, cx);
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_layout(cx, |e| {
            e.layout.redo();
        });
        self.refresh_panel(window, cx);
    }

    /// The open panel again from its card (after undo or redo).
    fn refresh_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &mut self.editing else {
            return;
        };
        let (selected, light) = (e.selected, e.light);
        e.panel = None;
        e.selected = None;
        e.light_panel = None;
        e.light = None;
        if light.is_some() {
            self.select_light(light, window, cx);
        } else {
            self.select(selected, window, cx);
        }
    }

    /// The designer's keys: ⌘S saves anywhere; with no field focused, ⌘Z
    /// undoes, ⇧⌘Z / ⌘Y redoes, Delete removes the chosen card, Esc closes
    /// its settings, then the designer.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_none() {
            return;
        }
        let k = &e.keystroke;
        let cmd = k.modifiers.platform || k.modifiers.control;
        if cmd && k.key == "s" {
            cx.stop_propagation();
            self.save_edit(window, cx);
            return;
        }
        if !self.focus.is_focused(window) {
            return;
        }
        let selected = self.editing.as_ref().and_then(|e| e.selected);
        let light = self.editing.as_ref().and_then(|e| e.light);
        match k.key.as_str() {
            "z" if cmd && k.modifiers.shift => self.redo(window, cx),
            "z" if cmd => self.undo(window, cx),
            "y" if cmd => self.redo(window, cx),
            "backspace" | "delete" if selected.is_some() => {
                let i = selected.unwrap_or(0);
                self.edit_layout(cx, |e| e.layout.remove(i));
                self.select(None, window, cx);
            }
            "backspace" | "delete" if light.is_some() => {
                let i = light.unwrap_or(0);
                self.edit_layout(cx, |e| e.layout.remove_light(i));
                self.select_light(None, window, cx);
            }
            "escape" if selected.is_some() => self.select(None, window, cx),
            "escape" if light.is_some() => self.select_light(None, window, cx),
            "escape" => self.cancel_edit(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// A channel's units, by its key in the live values: the INI's, else
    /// those of a gauge here showing it (an ECU's common names, such as
    /// `map`, are not in its INI).
    fn units_of(&self, key: &str) -> String {
        self.channel_units
            .get(key)
            .filter(|u| !u.is_empty())
            .cloned()
            .or_else(|| {
                self.gauges
                    .iter()
                    .find(|g| g.key.as_deref() == Some(key) && !g.source_units.is_empty())
                    .map(|g| g.source_units.clone())
            })
            .unwrap_or_default()
    }

    /// New live values: gauges head for them, graphs take a sample.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        // At most the refresh rate; the cards glide between the values.
        let now = self.now_ms();
        if self
            .last_live
            .is_some_and(|t| now - t >= 0. && now - t < DashPrefs::get(cx).min_gap_ms())
        {
            return;
        }
        self.last_live = Some(now);
        self.take_live(values, cx);
    }

    /// The data stopped (a disconnect): every card shows "—" again, as
    /// offline, until values come back.
    pub fn clear_live(&mut self, cx: &mut Context<Self>) {
        for gauge in &mut self.gauges {
            gauge.live = false;
        }
        self.values.clear();
        self.last_live = None;
        cx.notify();
    }

    fn take_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        if self.prefs.is_none() {
            self.prefs = Some(Units::get(cx));
        }
        self.set_live_quiet(values);
        self.ask_conditions(cx);
        cx.notify();
    }

    /// Whether the engine turns: an RPM channel above 50.
    fn engine_running(&self) -> bool {
        ["rpm", "RPM", "RPMValue", "engineSpeed"]
            .iter()
            .find_map(|k| self.values.get(*k))
            .is_some_and(|v| *v > 50.)
    }

    /// Start or stop the gauge demo.
    fn toggle_demo(&mut self, cx: &mut Context<Self>) {
        if self.sweep.is_some_and(|(_, demo)| demo) {
            // Ending it like a startup sweep that's over.
            self.sweep = Some((f64::NEG_INFINITY, false));
        } else {
            self.sweep = Some((self.now_ms(), true));
        }
        cx.notify();
    }

    fn demo_running(&self) -> bool {
        self.sweep.is_some_and(|(_, demo)| demo)
    }

    /// Read the dashboard's file again, dropping unsaved changes (the
    /// automatic range sync is made again).
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.path.clone() {
            self.open(path, false, cx);
        }
    }

    /// Drop a gauge's held peak.
    fn reset_peak(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(g) = self.gauges.get_mut(index) {
            g.motion.peak = Peak::seed(
                &GaugeConfig {
                    peak_hold: false,
                    ..g.config.clone()
                },
                g.motion.target,
            );
            cx.notify();
        }
    }

    /// `set_live` without asking for a redraw.
    fn set_live_quiet(&mut self, values: &HashMap<String, f64>) {
        let prefs = self.prefs.unwrap_or_else(UnitPrefs::metric);
        let mut graphed: Vec<String> = Vec::new();
        for gauge in &mut self.gauges {
            let g = &gauge.config;
            if gauge.key.as_ref().is_none_or(|k| !values.contains_key(k)) {
                gauge.key = find_key(values, &g.output_channel);
            }
            if let Some(v) = gauge
                .key
                .as_ref()
                .and_then(|k| values.get(k))
                .filter(|_| self.sweep.is_none())
            {
                // The file's units decide the conversion, as for its limits.
                let v = to_preferred(*v, &gauge.source_units, &prefs);
                let m = &mut gauge.motion;
                m.target = if g.peg_limits {
                    v.clamp(g.min.min(g.max), g.max.max(g.min))
                } else {
                    v
                };
                m.zone = zone(g, m.target, m.zone);
                gauge.live = true;
            }
            if gauge.kind.graphs() {
                graphed.extend(gauge.key.clone());
                graphed.extend(
                    gauge
                        .series
                        .iter()
                        .filter_map(|s| find_key(values, &s.channel)),
                );
            }
        }
        graphed.sort();
        graphed.dedup();
        for key in graphed {
            if let Some(&v) = values.get(&key) {
                let h = self.history.entry(key).or_default();
                if h.len() == HISTORY {
                    h.pop_front();
                }
                h.push_back(v);
            }
        }
        self.values = values.clone();
    }

    /// Every 250 ms, the enabled conditions again against the live values
    /// (all of them in one backend call).
    fn ask_conditions(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if self.conditions_pending || now - self.conditions_asked < 250. {
            return;
        }
        let mut exprs: Vec<String> = self
            .gauges
            .iter()
            .flat_map(|g| g.conditions.iter())
            .chain(self.indicators.iter().flat_map(|(_, c)| c.iter()))
            .cloned()
            .collect();
        exprs.sort();
        exprs.dedup();
        if exprs.is_empty() {
            return;
        }
        self.conditions_asked = now;
        self.conditions_pending = true;
        let (asked, values) = (exprs.clone(), self.values.clone());
        let done = self.backend.run(move |b| async move {
            b.evaluate_conditions(asked, values)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.conditions_pending = false;
                let Ok(results) = result else {
                    return;
                };
                let next: HashMap<String, bool> = exprs
                    .into_iter()
                    .zip(results)
                    .map(|(e, r)| (e, r.unwrap_or(true)))
                    .collect();
                if next != this.condition_results {
                    this.condition_results = next;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether every condition holds (one not answered yet does).
    fn enabled(&self, conditions: &[String]) -> bool {
        conditions
            .iter()
            .all(|c| self.condition_results.get(c).copied().unwrap_or(true))
    }

    /// Move every graphic one frame on; true while any is still moving.
    fn step(&mut self) -> bool {
        let now = self.now_ms();
        let dt = self.last_frame.map_or(1000. / 60., |t| now - t);
        self.last_frame = Some(now);
        let mut moving = false;
        let sweep = self.sweep.and_then(|(since, demo)| {
            let t = now - since;
            if demo {
                Some(Some(t))
            } else {
                sweep_at(t).map(|_| Some(t)).or(Some(None))
            }
        });
        match sweep {
            // The startup sweep is over: back to the live values.
            Some(None) => {
                self.sweep = None;
                for gauge in &mut self.gauges {
                    gauge.motion.target = gauge.config.min;
                    gauge.live = false;
                }
                let values = std::mem::take(&mut self.values);
                self.set_live_quiet(&values);
            }
            Some(Some(t)) => {
                let demo = self.sweep.is_some_and(|(_, d)| d);
                for (i, gauge) in self.gauges.iter_mut().enumerate() {
                    let g = &gauge.config;
                    let f = if demo {
                        demo_at(t, i)
                    } else {
                        sweep_at(t).unwrap_or(0.)
                    };
                    let v = g.min + (g.max - g.min) * f;
                    gauge.motion.target = v;
                    // The sweep is the animation: no smoothing behind it.
                    gauge.motion.shown = v;
                    gauge.motion.zone = zone(g, v, gauge.motion.zone);
                    gauge.live = true;
                }
                moving = true;
            }
            None => {}
        }
        for gauge in &mut self.gauges {
            let g = &gauge.config;
            let m = &mut gauge.motion;
            m.peak = m.peak.next(m.target, now, g.history_delay);
            if settled(m.shown, m.target, g) {
                m.shown = m.target;
            } else {
                m.shown = ema_step(m.shown, m.target, dt);
                moving = true;
            }
        }
        if !moving {
            self.last_frame = None;
        }
        moving
    }

    /// A channel's recent values as fractions of `lo`..`hi`, converted
    /// from `units` first.
    fn history_of(
        &self,
        key: Option<&str>,
        units: &str,
        lo: f64,
        hi: f64,
        prefs: &UnitPrefs,
    ) -> Vec<f32> {
        let span = if (hi - lo).abs() < f64::EPSILON {
            1.
        } else {
            hi - lo
        };
        key.and_then(|k| self.history.get(k))
            .map(|h| {
                h.iter()
                    .map(|v| ((to_preferred(*v, units, prefs) - lo) / span) as f32)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// One gauge's card.
    fn card(&self, gauge: &Gauge, prefs: &UnitPrefs, lt: &Lt) -> AnyElement {
        let g = &gauge.config;
        // Data is coming, but not for this gauge's channel.
        if !self.values.is_empty() && gauge.key.is_none() && gauge.kind != Kind::Trend {
            let why = if g.output_channel.trim().is_empty() {
                "No channel chosen".to_string()
            } else {
                format!("This ECU doesn't send “{}”", g.output_channel.trim())
            };
            return ui::missing_card(model::label_of(g).into(), why.into(), lt);
        }
        let level = level_of(gauge.motion.zone);
        let reading = ui::Reading {
            label: model::label_of(g).into(),
            value: if gauge.live {
                fixed(gauge.motion.target, g.value_digits).into()
            } else {
                "—".into()
            },
            units: g.units.clone().into(),
            level,
        };
        let zones: Vec<(f32, f32, ui::Level)> = model::zones(g)
            .into_iter()
            .map(|(a, b, l)| (a, b, level_of_model(l)))
            .collect();
        let scale = || ui::Scale {
            fill: geom::fraction(g, gauge.motion.shown),
            zones: zones.clone(),
            peak: g
                .peak_hold
                .then(|| geom::fraction(g, gauge.motion.peak.value)),
            ends: (
                fixed(g.min, g.label_digits).into(),
                fixed(g.max, g.label_digits).into(),
            ),
        };
        match gauge.kind {
            Kind::Number => ui::number_card(&reading, lt),
            Kind::Bar => ui::bar_card(&reading, &scale(), lt),
            Kind::Dial => ui::dial_card(&reading, &scale(), lt),
            Kind::Graph => {
                // A limit line where each stretch past a limit begins.
                let mut limits: Vec<(f32, ui::Level)> = zones
                    .iter()
                    .map(|(a, b, l)| (if *a <= 0. { *b } else { *a }, *l))
                    .collect();
                limits.dedup_by(|x, y| (x.0 - y.0).abs() < 1e-4);
                let history = ui::History {
                    points: self.history_of(
                        gauge.key.as_deref(),
                        &gauge.source_units,
                        g.min,
                        g.max,
                        prefs,
                    ),
                    limits,
                };
                ui::graph_card(&reading, &history, lt)
            }
            Kind::Trend => {
                let first = ui::TrendLine {
                    label: model::first_series_label(g).into(),
                    value: reading.value.clone(),
                    color: lt.colors.series[0],
                    points: self.history_of(
                        gauge.key.as_deref(),
                        &gauge.source_units,
                        g.min,
                        g.max,
                        prefs,
                    ),
                };
                let rest = gauge.series.iter().enumerate().map(|(i, s)| {
                    let key = find_key(&self.values, &s.channel);
                    let units = key.as_deref().map(|k| self.units_of(k)).unwrap_or_default();
                    let to = |v: f64| to_preferred(v, &units, prefs);
                    let (lo, hi) = (to(s.min), to(s.max));
                    let latest = key
                        .as_ref()
                        .and_then(|k| self.values.get(k))
                        .map(|v| to(*v));
                    let shown_units = prefs
                        .conversion(&units)
                        .filter(|_| !units.is_empty())
                        .map_or(units.clone(), |c| c.units.to_string());
                    ui::TrendLine {
                        label: s.label.clone().into(),
                        value: latest
                            .map(|v| {
                                format!("{} {}", fixed(v, digits_for(hi - lo)), shown_units)
                                    .trim()
                                    .to_string()
                            })
                            .unwrap_or_else(|| "—".into())
                            .into(),
                        color: lt.colors.series[(i + 1) % lt.colors.series.len()],
                        points: self.history_of(key.as_deref(), &units, lo, hi, prefs),
                    }
                });
                let lines: Vec<ui::TrendLine> = std::iter::once(first).chain(rest).collect();
                ui::trend_card(model::label_of(g).into(), &lines, lt)
            }
        }
    }

    /// The indicators as a strip of lights.
    fn lights(&self, lt: &Lt, this: &WeakEntity<Self>) -> Option<AnyElement> {
        let editing = self.editing.is_some();
        let chosen = self.editing.as_ref().and_then(|e| e.light);
        let shown: Vec<(usize, &IndicatorConfig)> = self
            .indicators
            .iter()
            .enumerate()
            .filter(|(_, (_, c))| self.enabled(c))
            .map(|(n, (i, _))| (n, i))
            .collect();
        if shown.is_empty() && !editing {
            return None;
        }
        let colors = lt.colors;
        let lights = shown.into_iter().map(|(n, i)| {
            let on = find_key(&self.values, &i.output_channel)
                .and_then(|k| self.values.get(&k))
                .is_some_and(|v| *v != 0.);
            let label = if on || i.off_text.trim().is_empty() {
                i.on_text.trim()
            } else {
                i.off_text.trim()
            };
            let label = if label.is_empty() {
                i.output_channel.as_str()
            } else {
                label
            };
            let light = ui::indicator(
                label.to_string().into(),
                on,
                light_level(&i.on_background_color),
                lt,
            );
            if !editing {
                return light.into_any_element();
            }
            let this = this.clone();
            div()
                .id(("dash-light", n))
                .rounded_full()
                .border_2()
                .border_color(if chosen == Some(n) {
                    colors.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .cursor_pointer()
                .child(light)
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |v, cx| v.select_light(Some(n), window, cx));
                })
                .into_any_element()
        });
        let add = editing.then(|| {
            let this = this.clone();
            h_flex()
                .id("dash-add-light")
                .h(px(30.))
                .px(px(10.))
                .gap(px(6.))
                .rounded_full()
                .border_1()
                .border_dashed()
                .border_color(colors.border_strong)
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .cursor_pointer()
                .hover(|s| s.bg(colors.panel).text_color(colors.text))
                .child(
                    gpui_kit::component::Icon::empty()
                        .path(icon::ADD)
                        .size(px(13.)),
                )
                .child("Add Light")
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |v, cx| v.add_light(window, cx));
                })
        });
        Some(
            h_flex()
                .flex_wrap()
                .gap(px(8.))
                .px(px(PAD))
                .pb(px(4.))
                .items_center()
                .children(lights)
                .children(add)
                .into_any_element(),
        )
    }

    /// The designer's bar: what is edited, undo and redo, Add Card,
    /// Cancel and Save.
    fn edit_header(&self, e: &Editing, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        use crate::ui::{button, icon_path_button, primary_button};
        use gpui_kit::component::Disableable as _;
        let name = self.current_name();
        let this = cx.entity().downgrade();
        let act = |run: fn(&mut DashView, &mut Window, &mut Context<DashView>)| {
            let this = this.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |v, cx| run(v, window, cx));
            }
        };
        h_flex()
            .flex_shrink_0()
            .px(px(PAD))
            .pt(px(10.))
            .pb(px(6.))
            .gap(px(8.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(lt.colors.text)
                    .child(format!("Editing {name}")),
            )
            .child(
                icon_path_button("dash-undo", icon::UNDO, "Undo")
                    .disabled(!e.layout.can_undo())
                    .on_click(act(|v, w, cx| v.undo(w, cx))),
            )
            .child(
                icon_path_button("dash-redo", icon::REDO, "Redo")
                    .disabled(!e.layout.can_redo())
                    .on_click(act(|v, w, cx| v.redo(w, cx))),
            )
            .child(button("dash-add", "Add Card").on_click(act(|v, w, cx| v.add_card(w, cx))))
            .child(button("dash-cancel", "Cancel").on_click(act(|v, w, cx| v.cancel_edit(w, cx))))
            .child(primary_button("dash-save", "Save").on_click(act(|v, w, cx| v.save_edit(w, cx))))
            .into_any_element()
    }

    fn header(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = &self.editing {
            return self.edit_header(e, lt, cx);
        }
        use crate::ui::{icon_button, menu_group, menu_row};
        use gpui_kit::component::button::ButtonVariants as _;
        use gpui_kit::component::menu::DropdownMenu as _;
        use gpui_kit::component::IconName;
        let name = self
            .path
            .as_deref()
            .map(dash_name)
            .unwrap_or_else(|| "Dashboard".into());
        let this = cx.entity().downgrade();
        let list: Vec<DashFileInfo> = self
            .list
            .iter()
            .map(|d| DashFileInfo {
                name: d.name.clone(),
                path: d.path.clone(),
                category: d.category.clone(),
            })
            .collect();
        let current = self.path.clone();
        let menu_lt = lt.clone();
        let switcher = gpui_kit::component::button::Button::new("dash-switch")
            .ghost()
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_center()
                    .child(
                        div()
                            .text_size(lt.text(text::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(lt.colors.text)
                            .child(name),
                    )
                    .child(
                        gpui_kit::component::Icon::new(IconName::ChevronDown)
                            .size(px(14.))
                            .text_color(lt.colors.muted),
                    ),
            )
            .dropdown_menu(move |mut popup, _, _| {
                popup = popup.min_w(px(240.)).max_h(px(480.)).scrollable(true);
                for (i, (group, items)) in manage::groups(&list).into_iter().enumerate() {
                    if i > 0 {
                        popup = popup.separator();
                    }
                    popup = popup.item(menu_group(group, &menu_lt));
                    for d in items {
                        let (this, path) = (this.clone(), d.path.clone());
                        popup = popup.item(
                            menu_row(dash_name(&d.path), &menu_lt)
                                .checked(current.as_deref() == Some(d.path.as_str()))
                                .on_click(move |_, _, cx| {
                                    let path = path.clone();
                                    let _ = this.update(cx, |this, cx| this.open(path, true, cx));
                                }),
                        );
                    }
                }
                let this = this.clone();
                popup
                    .separator()
                    .item(menu_row("Import Dashboards…", &menu_lt).on_click(
                        move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| this.import(window, cx));
                        },
                    ))
            });
        let this = cx.entity().downgrade();
        let menu_lt = lt.clone();
        let has_file = self.file.is_some();
        let demo = self.demo_running();
        let more = icon_button("dash-more", IconName::Ellipsis, "Dashboard actions")
            .dropdown_menu(move |popup, _, _| actions_menu(popup, &this, has_file, demo, &menu_lt));
        h_flex()
            .flex_shrink_0()
            .px(px(PAD - 8.))
            .pr(px(PAD))
            .pt(px(10.))
            .pb(px(6.))
            .gap(px(10.))
            .items_center()
            .justify_between()
            .child(switcher)
            .child(more)
            .into_any_element()
    }

    fn message(&self, title: &str, detail: String, lt: &Lt) -> AnyElement {
        let colors = lt.colors;
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .child(
                div()
                    .text_size(lt.text(text::BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.text)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(detail),
            )
            .into_any_element()
    }

    /// A card in the designer: click for its settings, drag onto another
    /// to move it there, a toolbar (drag, settings, duplicate, delete) at
    /// its top right; the chosen one ringed in the accent.
    fn edit_card(
        &self,
        card: Stateful<Div>,
        index: usize,
        gauge: &Gauge,
        chosen: bool,
        this: WeakEntity<Self>,
        lt: &Lt,
    ) -> AnyElement {
        use crate::ui::icon_path_button;
        let colors = lt.colors;
        let dragged = DraggedCard {
            index,
            title: model::label_of(&gauge.config).into(),
            lt: lt.clone(),
        };
        let tool =
            |id: &'static str,
             path: &'static str,
             tip: &'static str,
             run: fn(&mut DashView, usize, &mut Window, &mut Context<DashView>)| {
                let this = this.clone();
                icon_path_button((id, index), path, tip).on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = this.update(cx, |v, cx| run(v, index, window, cx));
                })
            };
        let toolbar = h_flex()
            .absolute()
            .when(!chosen, |t| {
                t.invisible().group_hover("dash-card", |s| s.visible())
            })
            .top(px(6.))
            .right(px(6.))
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(colors.overlay)
            .border_1()
            .border_color(colors.border)
            .child(
                div()
                    .px(px(4.))
                    .cursor_grab()
                    .text_color(colors.faint)
                    .child(
                        gpui_kit::component::Icon::empty()
                            .path(icon::GRIP)
                            .size(px(14.)),
                    ),
            )
            .child(tool(
                "dash-card-edit",
                icon::EDIT,
                "Settings",
                |v, i, w, cx| v.select(Some(i), w, cx),
            ))
            .child(tool(
                "dash-card-copy",
                icon::DUPLICATE,
                "Duplicate",
                |v, i, w, cx| {
                    let mut copy = None;
                    v.edit_layout(cx, |e| copy = e.layout.duplicate(i));
                    v.select(copy, w, cx);
                },
            ))
            .child(tool(
                "dash-card-delete",
                icon::DELETE,
                "Delete",
                |v, i, w, cx| {
                    v.edit_layout(cx, |e| e.layout.remove(i));
                    v.select(None, w, cx);
                },
            ));
        let (click, drop) = (this.clone(), this);
        card.group("dash-card")
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                let _ = click.update(cx, |v, cx| v.select(Some(index), window, cx));
            })
            .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
            .drag_over::<DraggedCard>(move |style, _, _, _| style.opacity(0.55))
            .on_drop(move |d: &DraggedCard, _, cx| {
                let from = d.index;
                let _ = drop.update(cx, |v, cx| {
                    v.edit_layout(cx, |e| {
                        e.layout.move_card(from, index);
                        if e.selected == Some(from) {
                            e.selected = Some(index);
                        }
                    });
                });
            })
            .child(toolbar)
            .when(chosen, |c| {
                c.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(10.))
                        .border_2()
                        .border_color(colors.accent),
                )
            })
            .into_any_element()
    }

    /// The cards on the grid, packed for the measured width.
    fn grid(&self, prefs: &UnitPrefs, lt: &Lt, this: WeakEntity<Self>) -> AnyElement {
        use gpui_kit::component::menu::ContextMenuExt as _;
        let width = (self.width.get() - 2. * PAD).max(MIN_CELL);
        let cols = model::columns(width, MIN_CELL, GAP);
        let cell_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let row_h = (cell_w * 0.56).clamp(104., 150.);
        let shown: Vec<(usize, &Gauge)> = self
            .gauges
            .iter()
            .enumerate()
            .filter(|(_, g)| self.enabled(&g.conditions))
            .collect();
        let spans: Vec<(usize, usize)> = shown.iter().map(|(_, g)| g.tile.span(cols)).collect();
        let demo = self.demo_running();
        let editing = self.editing.is_some();
        let selected = self.editing.as_ref().and_then(|e| e.selected);
        // While editing, an Add Card tile after the cards.
        let mut spans = spans;
        if editing {
            spans.push((1, 1));
        }
        let (places, rows) = model::pack(cols, &spans);
        let at = |(c, r): (usize, usize), (w, h): (usize, usize)| {
            let w = w.min(cols);
            (
                px(PAD + c as f32 * (cell_w + GAP)),
                px(r as f32 * (row_h + GAP)),
                px(w as f32 * cell_w + (w - 1) as f32 * GAP),
                px(h as f32 * row_h + (h - 1) as f32 * GAP),
            )
        };
        let cards: Vec<AnyElement> = shown
            .into_iter()
            .zip(places.iter().zip(&spans))
            .map(|((index, gauge), (&place, &span))| {
                let (x, y, w, h) = at(place, span);
                let (this, menu_lt) = (this.clone(), lt.clone());
                let holds_peak = gauge.config.peak_hold;
                let card = div()
                    .id(("dash-card", index))
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(w)
                    .h(h)
                    .child(self.card(gauge, prefs, lt));
                if !editing {
                    return card
                        .context_menu(move |popup, _, _| {
                            card_menu(popup, &this, index, holds_peak, demo, &menu_lt)
                        })
                        .into_any_element();
                }
                self.edit_card(card, index, gauge, selected == Some(index), this, lt)
            })
            .collect();
        let add = editing.then(|| {
            let (x, y, w, h) = at(places[places.len() - 1], (1, 1));
            let this = this.clone();
            let colors = lt.colors;
            div()
                .id("dash-add-tile")
                .absolute()
                .left(x)
                .top(y)
                .w(w)
                .h(h)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_dashed()
                .border_color(colors.border_strong)
                .text_size(lt.text(text::BODY))
                .text_color(colors.muted)
                .cursor_pointer()
                .hover(|s| s.bg(colors.panel).text_color(colors.text))
                .child(
                    gpui_kit::component::Icon::empty()
                        .path(icon::ADD)
                        .size(px(16.)),
                )
                .child("Add Card")
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |v, cx| v.add_card(window, cx));
                })
        });
        let tall = rows as f32 * (row_h + GAP);
        let measured = self.width.clone();
        let measure = canvas(
            move |bounds, window, _| {
                let w = f32::from(bounds.size.width);
                // A new width packs the cards again at the next frame.
                if (w - measured.get()).abs() > 0.5 {
                    measured.set(w);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(1.));
        div()
            .id("dashboard")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .gap(px(8.))
                    .pb(px(PAD))
                    .children(self.lights(lt, &this))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(tall))
                            .child(measure)
                            .children(cards)
                            .children(add),
                    ),
            )
            .into_any_element()
    }
}

impl Render for DashView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        if self.file.is_some() && self.debug_edit.is_some() {
            // A card's index, `L` and a light's, or `+L` to add one.
            let asked = self.debug_edit.take().unwrap_or_default();
            cx.defer_in(window, move |this, window, cx| {
                this.start_edit(window, cx);
                if asked == "+L" {
                    this.add_light(window, cx);
                    return;
                }
                match asked.strip_prefix('L') {
                    Some(n) => this.select_light(n.parse().ok(), window, cx),
                    None => this.select(asked.parse().ok(), window, cx),
                }
            });
        }
        let body = if let Some(problem) = &self.problem {
            self.message("The dashboard couldn't be read", problem.clone(), &lt)
        } else if self.file.is_none() && self.loading {
            self.message("Loading the dashboard…", String::new(), &lt)
        } else if self.file.is_some() {
            if self.step() {
                window.request_animation_frame();
            }
            let prefs = self.prefs.unwrap_or_else(|| Units::get(cx));
            if self.gauges.is_empty() && self.indicators.is_empty() && self.editing.is_none() {
                self.message("This dashboard is empty", String::new(), &lt)
            } else {
                self.grid(&prefs, &lt, cx.entity().downgrade())
            }
        } else {
            self.message(
                "No dashboards",
                "The dashboards folder is empty.".into(),
                &lt,
            )
        };
        let panel = self.editing.as_ref().and_then(|e| {
            e.panel
                .as_ref()
                .map(|(p, _)| p.clone().into_any_element())
                .or_else(|| {
                    e.light_panel
                        .as_ref()
                        .map(|(p, _)| p.clone().into_any_element())
                })
        });
        if cfg!(debug_assertions)
            && self.debug_menu.is_none()
            && self.file.is_some()
            && std::env::var_os("LIBRETUNE_DEBUG_DASH_MENU").is_some()
        {
            let (this, has_file, demo) = (cx.entity().downgrade(), true, self.demo_running());
            let menu_lt = lt.clone();
            self.debug_menu = Some(gpui_kit::component::menu::PopupMenu::build(
                window,
                cx,
                move |popup, _, _| actions_menu(popup, &this, has_file, demo, &menu_lt),
            ));
        }
        let debug_menu = self
            .debug_menu
            .clone()
            .map(|menu| div().absolute().top(px(48.)).right(px(PAD)).child(menu));
        h_flex()
            .relative()
            .size_full()
            .bg(lt.colors.bg)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.header(&lt, cx))
                    .child(div().flex_1().min_h_0().child(body)),
            )
            .children(panel)
            .children(debug_menu)
    }
}

/// The ⋯ menu: edit, the dashboard files, the INI's ranges and the demo,
/// then what deletes or resets, in red.
fn actions_menu(
    popup: gpui_kit::component::menu::PopupMenu,
    this: &WeakEntity<DashView>,
    has_file: bool,
    demo: bool,
    lt: &Lt,
) -> gpui_kit::component::menu::PopupMenu {
    use crate::assets::icon;
    use crate::ui::{menu_item, MenuItem};
    type Act = fn(&mut DashView, &mut Window, &mut Context<DashView>);
    let item = |row: MenuItem, enabled: bool, run: Act| {
        let this = this.clone();
        row.disabled(!enabled)
            .into_item()
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| run(view, window, cx));
            })
    };
    let row = |label: &'static str| menu_item(label, lt);
    let demo_label = if demo {
        "Stop Gauge Demo"
    } else {
        "Gauge Demo"
    };
    popup
        .min_w(px(240.))
        .item(item(
            row("Edit Layout").icon(icon::EDIT),
            has_file,
            |v, w, cx| v.start_edit(w, cx),
        ))
        .separator()
        .item(item(
            row("New Dashboard…").icon(icon::ADD),
            true,
            |v, w, cx| v.new_dashboard(w, cx),
        ))
        .item(item(
            row("Duplicate…").icon(icon::DUPLICATE),
            has_file,
            |v, w, cx| v.duplicate(w, cx),
        ))
        .item(item(row("Rename…"), has_file, |v, w, cx| v.rename(w, cx)))
        .separator()
        .item(item(row("Import Dashboards…"), true, |v, w, cx| {
            v.import(w, cx)
        }))
        .item(item(row("Export…"), has_file, |v, w, cx| v.export(w, cx)))
        .separator()
        .item(item(
            row("Ranges from INI").hint("sync"),
            has_file,
            |v, w, cx| v.sync_ranges(Some(w), cx),
        ))
        .item(item(row(demo_label), has_file, |v, _, cx| {
            v.toggle_demo(cx)
        }))
        .separator()
        .item(item(
            row("Reset Dashboards to Defaults…").danger(),
            true,
            |v, w, cx| v.reset_defaults(w, cx),
        ))
        .item(item(
            row("Delete Dashboard…").danger(),
            has_file,
            |v, w, cx| v.delete(w, cx),
        ))
}

/// What a menu row does to the dashboard.
type Run = Box<dyn Fn(&mut DashView, &mut Context<DashView>)>;

/// The menu on a right-clicked card.
fn card_menu(
    popup: gpui_kit::component::menu::PopupMenu,
    this: &WeakEntity<DashView>,
    index: usize,
    holds_peak: bool,
    demo: bool,
    lt: &Lt,
) -> gpui_kit::component::menu::PopupMenu {
    let item = |label: &'static str, run: Run| {
        let this = this.clone();
        ui::menu_row(label, lt).on_click(move |_, _, cx| {
            let _ = this.update(cx, |view, cx| run(view, cx));
        })
    };
    popup
        .min_w(px(220.))
        .when(holds_peak, |p| {
            p.item(item(
                "Reset Peak",
                Box::new(move |v, cx| v.reset_peak(index, cx)),
            ))
            .separator()
        })
        .item(item(
            if demo {
                "Stop Gauge Demo"
            } else {
                "Gauge Demo"
            },
            Box::new(|v, cx| v.toggle_demo(cx)),
        ))
        .item(item("Reload Dashboard", Box::new(|v, cx| v.reload(cx))))
        .separator()
        .item({
            let this = this.clone();
            ui::menu_row("Edit Layout", lt).on_click(move |_, window, cx| {
                let _ = this.update(cx, |v, cx| v.start_edit(window, cx));
            })
        })
}

fn level_of(z: Zone) -> ui::Level {
    match z {
        Zone::Normal => ui::Level::Normal,
        Zone::Warn => ui::Level::Warn,
        Zone::Critical => ui::Level::Danger,
    }
}

fn level_of_model(l: model::Level) -> ui::Level {
    match l {
        model::Level::Warn => ui::Level::Warn,
        model::Level::Danger => ui::Level::Danger,
    }
}

/// Decimals for a trend line by its range.
fn digits_for(span: f64) -> i32 {
    match span.abs() {
        s if s <= 10. => 2,
        s if s <= 100. => 1,
        _ => 0,
    }
}

/// What a lit indicator means, from the colour the file lights it with:
/// red is a fault, amber a warning, anything else plain on.
pub(super) fn light_level(c: &TsColor) -> ui::Level {
    let (r, g, b) = (c.red as f32, c.green as f32, c.blue as f32);
    if r > 150. && g < 110. && b < 110. {
        ui::Level::Danger
    } else if r > 170. && g > 110. && b < 90. {
        ui::Level::Warn
    } else {
        ui::Level::Normal
    }
}

/// A value in `units`, in the preferred units.
fn to_preferred(v: f64, units: &str, prefs: &UnitPrefs) -> f64 {
    match prefs.conversion(units) {
        Some(c) if !units.is_empty() => c.apply(v),
        _ => v,
    }
}

/// A channel's key in the live values: as written, else ignoring case.
fn find_key(values: &HashMap<String, f64>, channel: &str) -> Option<String> {
    if channel.is_empty() {
        return None;
    }
    if values.contains_key(channel) {
        return Some(channel.to_string());
    }
    values
        .keys()
        .find(|k| k.eq_ignore_ascii_case(channel))
        .cloned()
}

/// One of the INI's gauges, for a dialog that shows it: a bar
/// between its ends with its limits marked, or just the number when the INI
/// gives no usable range.
pub fn ini_gauge(info: &GaugeInfo, value: Option<f64>, prefs: &UnitPrefs, lt: &Lt) -> AnyElement {
    let limit = |v: f64| Some(v).filter(|v| v.is_finite());
    let g = convert(
        &GaugeConfig {
            title: info.title.clone(),
            units: info.units.clone(),
            output_channel: info.channel.clone(),
            min: info.lo,
            max: info.hi,
            low_warning: limit(info.low_warning),
            high_warning: limit(info.high_warning),
            low_critical: limit(info.low_danger),
            high_critical: limit(info.high_danger),
            value_digits: i32::from(info.digits),
            label_digits: i32::from(info.digits),
            ..Default::default()
        },
        prefs,
    );
    let value = value.map(|v| to_preferred(v, &info.units, prefs));
    let reading = ui::Reading {
        label: model::label_of(&g).into(),
        value: value.map_or_else(|| "—".into(), |v| fixed(v, g.value_digits).into()),
        units: g.units.clone().into(),
        level: value.map_or(ui::Level::Normal, |v| level_of(zone(&g, v, Zone::Normal))),
    };
    if !g.min.is_finite() || !g.max.is_finite() || (g.max - g.min).abs() < f64::EPSILON {
        return ui::gauge_plain(&reading, None, lt);
    }
    let scale = ui::Scale {
        fill: value.map_or(0., |v| geom::fraction(&g, v)),
        zones: model::zones(&g)
            .into_iter()
            .map(|(a, b, l)| (a, b, level_of_model(l)))
            .collect(),
        peak: None,
        ends: (
            fixed(g.min, g.label_digits).into(),
            fixed(g.max, g.label_digits).into(),
        ),
    };
    ui::gauge_plain(&reading, Some(&scale), lt)
}

/// A gauge in the preferred units: its ends, limits and unit label
/// converted when its units have a preferred alternative.
fn convert(g: &GaugeConfig, prefs: &UnitPrefs) -> GaugeConfig {
    let mut g = g.clone();
    if g.units.is_empty() {
        return g;
    }
    let Some(c) = prefs.conversion(&g.units) else {
        return g;
    };
    let f = |v: f64| c.apply(v);
    g.min = f(g.min);
    g.max = f(g.max);
    for limit in [
        &mut g.low_warning,
        &mut g.high_warning,
        &mut g.low_critical,
        &mut g.high_critical,
    ] {
        *limit = limit.map(f);
    }
    g.hysteresis = g.hysteresis.map(|h| h * c.scale);
    if g.major_ticks > 0. {
        g.major_ticks *= c.scale;
    }
    g.value_digits = c.digits(g.value_digits.max(0) as u8) as i32;
    g.label_digits = c.digits(g.label_digits.max(0) as u8) as i32;
    g.history_value = f(g.history_value);
    g.units = c.units.to_string();
    g
}

/// A card's settings as typed in the shown units (`shown`) back in the
/// file's units, against what the file held (`raw`). A field left as it
/// was shown keeps the file's exact value; new units typed in mean the
/// numbers are in those.
fn unconvert(shown: &GaugeConfig, raw: &GaugeConfig, prefs: &UnitPrefs) -> GaugeConfig {
    let was = convert(raw, prefs);
    let conversion = prefs
        .conversion(&raw.units)
        .filter(|_| !raw.units.is_empty());
    let Some(c) = conversion.filter(|_| shown.units == was.units) else {
        return shown.clone();
    };
    let mut g = shown.clone();
    g.units = raw.units.clone();
    // The panel shows six decimals at most: within that, it's untouched.
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1.);
    let back = |now: f64, shown_was: f64, raw: f64| {
        if same(now, shown_was) {
            raw
        } else {
            c.unapply(now)
        }
    };
    g.min = back(shown.min, was.min, raw.min);
    g.max = back(shown.max, was.max, raw.max);
    let limits = [
        (&mut g.low_warning, was.low_warning, raw.low_warning),
        (&mut g.high_warning, was.high_warning, raw.high_warning),
        (&mut g.low_critical, was.low_critical, raw.low_critical),
        (&mut g.high_critical, was.high_critical, raw.high_critical),
    ];
    for (now, shown_was, raw) in limits {
        *now = match (*now, shown_was) {
            (Some(v), Some(w)) if same(v, w) => raw,
            (v, _) => v.map(|v| c.unapply(v)),
        };
    }
    g.value_digits = if shown.value_digits == was.value_digits {
        raw.value_digits
    } else {
        (shown.value_digits - (was.value_digits - raw.value_digits.max(0))).max(0)
    };
    g.label_digits = raw.label_digits;
    g.hysteresis = raw.hysteresis;
    g.major_ticks = raw.major_ticks;
    g.history_value = raw.history_value;
    g
}

/// A dashboard's name: its file name without the extension.
pub fn dash_name(path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    for ext in [".ltdash.xml", ".dash", ".gauge", ".xml"] {
        if name.to_lowercase().ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name
}

/// The dashboard to start with: the one chosen last, else Telemetry Live,
/// Basic, the first LibreTune one, the first.
fn start_dashboard(list: &[DashFileInfo], saved: Option<&str>) -> Option<String> {
    let by_name = |n: &str| list.iter().find(|d| d.name == n).map(|d| d.path.clone());
    saved
        .and_then(by_name)
        .or_else(|| by_name("Telemetry Live.ltdash.xml"))
        .or_else(|| by_name("Basic.ltdash.xml"))
        .or_else(|| {
            list.iter()
                .find(|d| d.category == "LibreTune")
                .map(|d| d.path.clone())
        })
        .or_else(|| list.first().map(|d| d.path.clone()))
}

#[cfg(test)]
mod tests {
    use super::{convert, dash_name, find_key, start_dashboard, unconvert};
    use libretune_backend::dash_layout::DashFileInfo;
    use libretune_core::dash::GaugeConfig;
    use libretune_core::display_units::UnitPrefs;
    use std::collections::HashMap;

    fn info(name: &str, category: &str) -> DashFileInfo {
        DashFileInfo {
            name: name.into(),
            path: format!("/d/{name}"),
            category: category.into(),
        }
    }

    #[test]
    fn the_start_dashboard_is_the_last_one_then_the_defaults() {
        let list = vec![
            info("A.dash", "Legacy (TunerStudio)"),
            info("Basic.ltdash.xml", "LibreTune"),
            info("Telemetry Live.ltdash.xml", "LibreTune"),
        ];
        assert_eq!(
            start_dashboard(&list, Some("A.dash")).as_deref(),
            Some("/d/A.dash")
        );
        assert_eq!(
            start_dashboard(&list, Some("Gone.dash")).as_deref(),
            Some("/d/Telemetry Live.ltdash.xml")
        );
        assert_eq!(
            start_dashboard(&list[..2], None).as_deref(),
            Some("/d/Basic.ltdash.xml")
        );
        assert_eq!(
            start_dashboard(&list[..1], None).as_deref(),
            Some("/d/A.dash")
        );
        assert_eq!(start_dashboard(&[], None), None);
    }

    #[test]
    fn typed_settings_go_back_to_the_file_units() {
        let prefs = UnitPrefs::imperial();
        let raw = GaugeConfig {
            units: "C".into(),
            min: -40.,
            max: 120.,
            high_warning: Some(100.),
            value_digits: 0,
            ..GaugeConfig::default()
        };
        let mut shown = convert(&raw, &prefs);
        assert_ne!(shown.units, raw.units, "shown in °F");
        // Untouched fields keep the file's exact values.
        assert_eq!(unconvert(&shown, &raw, &prefs).max, 120.);
        // A typed one goes back through the conversion.
        shown.max = 212.;
        let back = unconvert(&shown, &raw, &prefs);
        assert!((back.max - 100.).abs() < 1e-9);
        assert_eq!(back.units, "C");
        assert_eq!(back.high_warning, Some(100.));
        // Shown rounded (as the panel does): still untouched.
        let mut rounded = convert(&raw, &prefs);
        rounded.max = (rounded.max * 1e6).round() / 1e6 + 1e-9;
        assert_eq!(unconvert(&rounded, &raw, &prefs).max, 120.);
        // New units typed in: the numbers are in those.
        shown.units = "K".into();
        assert_eq!(unconvert(&shown, &raw, &prefs).units, "K");
    }

    #[test]
    fn names_drop_the_extension() {
        assert_eq!(dash_name("/x/Telemetry Live.ltdash.xml"), "Telemetry Live");
        assert_eq!(dash_name("C:/x/My.DASH"), "My");
    }

    #[test]
    fn channels_are_found_ignoring_case() {
        let values = HashMap::from([("RPM".to_string(), 1.)]);
        assert_eq!(find_key(&values, "rpm").as_deref(), Some("RPM"));
        assert_eq!(find_key(&values, "map"), None);
    }

    #[test]
    fn a_gauge_converts_with_its_units() {
        let g = GaugeConfig {
            units: "°C".into(),
            min: -40.,
            max: 120.,
            high_warning: Some(100.),
            ..GaugeConfig::default()
        };
        let f = convert(&g, &UnitPrefs::imperial());
        assert_eq!(f.units, "°F");
        assert!((f.min - -40.).abs() < 1e-9 && (f.max - 248.).abs() < 1e-9);
        assert!((f.high_warning.unwrap() - 212.).abs() < 1e-9);
        assert_eq!(convert(&g, &UnitPrefs::metric()).units, "°C");
    }
}
