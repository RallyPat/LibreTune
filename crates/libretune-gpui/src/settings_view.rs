//! The Settings view, after the canvas's `Appearance.dc.html`: not a tab but
//! a view of its own that takes over the main window under the title bar,
//! with a section list and a search box on the left and the section's page
//! on the right. ⌘, opens it; Esc, ⌘W, ⌘, or the back button close it.
//!
//! What sections and settings exist, and searching them, is
//! [`crate::settings_model`]; this file draws them.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::icon;
use crate::dash::prefs::{self as dash_prefs, DashPrefs};
use crate::keys;
use crate::layout::Side;
use crate::log_prefs::{self, LogPrefs};
use crate::look::{self, Density, Look, Lt, Mode, TableColours, TextSize, Variant};
use crate::notify::{self, Kind as Toast};
use crate::settings_definitions::Definitions;
use crate::settings_model::{self, Section, Setting, Topic};
use crate::status_channels;
use crate::table_prefs::{self, TablePrefs};
use crate::theme::{text, Colors};
use crate::ui::motion::{appear, ring_in, sliding, Axis};
use crate::ui::{
    button, divided, group_heading, icon_button, keycaps, menu_row, note, page_heading,
    search_field, section_box, segmented, select_button, setting_row, switch, tag, Tone,
};
use crate::units::{self, Units};
use crate::workspace::{ProjectLink, Workspace};
use libretune_backend::data_logging::LoggedChannel;
use libretune_backend::discord::presence::DetailLevel;
use libretune_backend::discord::task::DiscordStatus;
use libretune_backend::settings::RecordMode;
use libretune_core::display_units::{Fuel, Mixture, Preset, Pressure, Speed, Temperature};
use libretune_core::hotkeys::{self, Group};

/// Accent choices: (name, seed). `None` is the theme's own.
pub const ACCENTS: [(&str, Option<&str>); 7] = [
    ("Theme", None),
    ("Blue", Some("#4c8dff")),
    ("Teal", Some("#22b5a5")),
    ("Green", Some("#4fb35f")),
    ("Amber", Some("#e0a031")),
    ("Coral", Some("#e5604f")),
    ("Violet", Some("#9a7cf0")),
];

/// A setting's control, and anything shown below its row.
pub(crate) type Control = (AnyElement, Option<AnyElement>);

pub struct SettingsView {
    /// The page's scroll offset, kept with the app's state.
    scroll: crate::view_state::KeptScroll,
    focus: FocusHandle,
    section: Section,
    search: Entity<InputState>,
    /// The filter over channels that can be added to the status bar.
    channel_search: Entity<InputState>,
    /// The filter over keyboard shortcuts.
    key_filter: Entity<InputState>,
    /// The shortcut whose new keys are being pressed.
    recording: Option<&'static str>,
    /// Keys just pressed for a shortcut that other shortcuts already use:
    /// (shortcut, keys, the ones that have them).
    clash: Option<(&'static str, String, Vec<&'static str>)>,
    /// Takes key presses while recording, before any shortcut sees them.
    _keys: Subscription,
    /// For the window-layout settings (the sidebar's side).
    pub(crate) workspace: WeakEntity<Workspace>,
    /// The INI library and include folders (ECU definitions).
    definitions: Option<Entity<Definitions>>,
    /// `runtime_packet_mode`, once read.
    packet_mode: Option<String>,
    /// `open_last_project`, once read.
    open_last: Option<bool>,
    /// Discord Rich Presence: on or off, talking to Discord or not, its
    /// detail level. Asked again every 2 s while Settings is open, as the
    /// link comes and goes with the Discord app.
    discord: Option<DiscordStatus>,
    _discord_poll: Task<()>,
    /// Sound alerts, read when the section is shown.
    pub(crate) sound: Option<crate::settings_sound::SoundAlerts>,
    /// The loaded definition's channels a recording can keep, each on or
    /// off (Data logging); read when the section is shown.
    log_channels: Option<Vec<LoggedChannel>>,
    /// The filter over them.
    log_channel_search: Entity<InputState>,
    /// The filter over the channels that can sound.
    pub(crate) alert_channel_search: Entity<InputState>,
    /// Where recordings go.
    log_folder: Option<std::path::PathBuf>,
    /// The AI Assistant page.
    ai: Option<Entity<crate::settings_ai::AiSettings>>,
}

impl SettingsView {
    pub fn new(
        section: Section,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        // Debug builds: LIBRETUNE_DEBUG_SETTINGS_SEARCH="status bar" opens
        // with that search, for screenshots of settings low on a page.
        #[cfg(debug_assertions)]
        if let Ok(query) = std::env::var("LIBRETUNE_DEBUG_SETTINGS_SEARCH") {
            search.update(cx, |s, cx| s.set_value(query, window, cx));
        }
        let channel_search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        cx.subscribe(&channel_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let log_channel_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        cx.subscribe(&log_channel_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let alert_channel_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        cx.subscribe(&alert_channel_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let key_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a shortcut"));
        cx.subscribe(&key_filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let me = cx.entity().downgrade();
        let keys_sub = cx.intercept_keystrokes(move |event, _, cx| {
            let taken = me
                .update(cx, |view, cx| view.key_pressed(&event.keystroke, cx))
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        });
        // The Log page changes the same recording settings.
        cx.observe_global::<LogPrefs>(|_, cx| cx.notify()).detach();
        // The sidebar's side can also change from the View menu.
        if let Some(workspace) = workspace.upgrade() {
            cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
        }
        let definitions = workspace.upgrade().map(|w| {
            let backend = w.read(cx).backend().clone();
            let weak = workspace.clone();
            let definitions = cx.new(|cx| Definitions::new(backend, weak, cx));
            cx.observe(&definitions, |_, _, cx| cx.notify()).detach();
            definitions
        });
        if let Some(w) = workspace.upgrade() {
            let read = w.read(cx).backend().run(|b| async move {
                let s = b.load_settings();
                (s.runtime_packet_mode, s.open_last_project)
            });
            cx.spawn(async move |this, cx| {
                if let Ok((mode, open_last)) = read.await {
                    let _ = this.update(cx, |this, cx| {
                        this.packet_mode = Some(mode);
                        this.open_last = Some(open_last);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        let ai = workspace.upgrade().map(|w| {
            let backend = w.read(cx).backend().clone();
            let ai = cx.new(|cx| crate::settings_ai::AiSettings::new(backend, window, cx));
            cx.observe(&ai, |_, _, cx| cx.notify()).detach();
            ai
        });
        let poll_backend = workspace.upgrade().map(|w| w.read(cx).backend().clone());
        let discord_poll = cx.spawn(async move |this, cx| {
            let Some(backend) = poll_backend else {
                return;
            };
            loop {
                if let Ok(status) = backend.run(|b| async move { b.discord_status() }).await {
                    let alive = this
                        .update(cx, |this, cx| {
                            if this.discord.as_ref() != Some(&status) {
                                this.discord = Some(status);
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        return;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        });
        Self {
            scroll: Default::default(),
            focus,
            section,
            search,
            channel_search,
            key_filter,
            recording: None,
            clash: None,
            _keys: keys_sub,
            workspace,
            definitions,
            packet_mode: None,
            open_last: None,
            discord: None,
            _discord_poll: discord_poll,
            sound: None,
            log_channels: None,
            log_channel_search,
            alert_channel_search,
            log_folder: None,
            ai,
        }
        .reading_logging(cx)
    }

    fn reading_logging(mut self, cx: &mut Context<Self>) -> Self {
        self.read_logging(cx);
        self.read_sound(cx);
        self
    }

    pub fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        if section == Section::DataLogging {
            // The project (and its definition) may have changed since.
            self.read_logging(cx);
        }
        if section == Section::SoundAlerts {
            self.read_sound(cx);
        }
        cx.notify();
    }

    /// Read the channels a recording can keep, and where logs go.
    fn read_logging(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend(cx) else {
            return;
        };
        let read = backend.run(|b| async move { (b.log_channels().await, b.log_folder().await) });
        cx.spawn(async move |this, cx| {
            if let Ok((channels, folder)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.log_channels = Some(channels);
                    this.log_folder = Some(folder);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Turn channels on or off: shown at once, saved for this ECU.
    fn set_log_channels(&mut self, edit: impl Fn(&mut LoggedChannel), cx: &mut Context<Self>) {
        let Some(channels) = self.log_channels.as_mut() else {
            return;
        };
        channels.iter_mut().for_each(edit);
        let off: Vec<String> = channels
            .iter()
            .filter(|c| !c.on)
            .map(|c| c.name.clone())
            .collect();
        cx.notify();
        if let Some(backend) = self.backend(cx) {
            let saved = backend.run(move |b| async move { b.set_log_channels_off(off).await });
            cx.spawn(async move |_, _| {
                if let Ok(Err(e)) = saved.await {
                    eprintln!("could not save the logged channels: {e}");
                }
            })
            .detach();
        }
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    fn nav(
        &self,
        searching: bool,
        lt: &Lt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = lt.colors;
        let in_tab = self.in_tab(cx);
        // The selection slides from section to section.
        let picked = (!searching)
            .then(|| Section::ALL.iter().position(|s| *s == self.section))
            .flatten();
        let slide = sliding(
            "settings-nav",
            Axis::Vertical,
            picked,
            Section::ALL.len(),
            window,
            cx,
        );
        let measured = slide.measured();
        let piece = slide.piece(
            div()
                .left_0()
                .right_0()
                .rounded(px(6.))
                .bg(colors.accent_tint),
            0.,
        );
        v_flex()
            .w(px(210.))
            .h_full()
            .flex_shrink_0()
            .px(px(10.))
            .py(px(12.))
            .gap(px(2.))
            .bg(colors.panel)
            .border_r_1()
            .border_color(colors.border)
            .when(in_tab, |nav| {
                nav.child(
                    div()
                        .h(px(30.))
                        .mb(px(8.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Settings"),
                )
            })
            .when(!in_tab, |nav| {
                nav.child({
                    let workspace = self.workspace.clone();
                    h_flex()
                        .id("settings-back")
                        .h(px(30.))
                        .mb(px(8.))
                        .px(px(8.))
                        .gap(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.raised))
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            Icon::empty()
                                .path(icon::BACK)
                                .size(px(15.))
                                .text_color(colors.muted),
                        )
                        .child("Settings")
                        .tooltip(|window, cx| {
                            Tooltip::new("Back to the tune (Esc)").build(window, cx)
                        })
                        .on_click(move |_, _, cx| close(&workspace, cx))
                })
            })
            .child(div().mb(px(10.)).child(search_field(&self.search, lt)))
            .child(
                div().relative().children(piece).child(
                    v_flex()
                        .gap(px(2.))
                        .on_children_prepainted(slide.measure())
                        .children(Section::ALL.iter().enumerate().map(|(i, section)| {
                            let section = *section;
                            let active = !searching && section == self.section;
                            let search = self.search.clone();
                            h_flex()
                                .id(("section", i))
                                .h(px(30.))
                                .px(px(12.))
                                .rounded(px(6.))
                                .text_size(lt.text(text::ROW))
                                .cursor_pointer()
                                .text_color(colors.text)
                                .when(active, |s| s.font_weight(FontWeight::SEMIBOLD))
                                .when(active && !measured, |s| s.bg(colors.accent_tint))
                                .when(!active, |s| s.hover(|s| s.bg(colors.raised)))
                                .gap(px(10.))
                                .child(
                                    Icon::empty()
                                        .path(section_icon(section))
                                        .size(px(15.))
                                        .text_color(if active {
                                            colors.accent
                                        } else {
                                            colors.muted
                                        }),
                                )
                                .child(section.label())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    // Picking a section ends a search.
                                    search.update(cx, |s, cx| s.set_value("", window, cx));
                                    this.show(section, cx);
                                }))
                        })),
                ),
            )
    }

    fn page(&self, query: &str, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        if !query.is_empty() {
            return self.results(query, lt, cx);
        }
        let section = self.section;
        if section == Section::About {
            return v_flex()
                .gap(px(12.))
                .child(page_heading(section.label(), section.summary(), lt))
                .child(crate::about::page(self.backend(cx), lt, cx))
                .into_any_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut group = None;
        for t in settings_model::topics(section) {
            if t.group != group {
                group = t.group;
                if let Some(title) = group {
                    rows.push(
                        div()
                            .pt(px(18.))
                            .child(group_heading(title, None, lt))
                            .into_any_element(),
                    );
                }
            }
            rows.push(self.topic_row(t, lt, cx));
        }
        v_flex()
            .gap(px(12.))
            .child(page_heading(section.label(), section.summary(), lt))
            .child(v_flex().children(rows))
            .into_any_element()
    }

    /// Search results across every section, grouped by section.
    fn results(&self, query: &str, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let found = settings_model::search(query);
        let summary = match found.len() {
            0 => format!("Nothing matches “{query}”."),
            1 => format!("1 setting matches “{query}”."),
            n => format!("{n} settings match “{query}”."),
        };
        let mut groups = Vec::new();
        for section in Section::ALL {
            let rows: Vec<AnyElement> = found
                .iter()
                .filter(|t| t.section == section)
                .map(|t| self.topic_row(t, lt, cx))
                .collect();
            if rows.is_empty() {
                continue;
            }
            groups.push(
                v_flex()
                    .pt(px(14.))
                    .child(group_heading(section.label(), None, lt))
                    .children(rows),
            );
        }
        v_flex()
            .child(page_heading("Search", summary, lt))
            .children(groups)
            .into_any_element()
    }

    fn topic_row(&self, topic: &Topic, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let setting = topic.setting;
        let library = matches!(setting, Setting::Definitions | Setting::IncludeFolders);
        if library && self.definitions.is_none() {
            return div().into_any_element();
        }
        let (control, extra) = match setting {
            // Found by search: the About page itself.
            Setting::About => (
                button("about-open", "Open About")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        this.show(Section::About, cx);
                    }))
                    .into_any_element(),
                None,
            ),
            Setting::AutoUpdate => (crate::about::auto_control(self.backend(cx), lt, cx), None),
            Setting::StatusBar | Setting::Shortcuts | Setting::Sidebar => {
                self.layout_control(setting, lt, cx)
            }
            Setting::Mode
            | Setting::Theme
            | Setting::Accent
            | Setting::Palette
            | Setting::TableColours
            | Setting::Density
            | Setting::TextSize => self.look_control(setting, lt),
            Setting::UnitPreset
            | Setting::Temperature
            | Setting::Pressure
            | Setting::Mixture
            | Setting::Speed
            | Setting::Fuel => self.units_control(setting, lt, cx),
            Setting::YAxis
            | Setting::LiveColor
            | Setting::TrailColor
            | Setting::TrailFade
            | Setting::LargeChange
            | Setting::LargeAbs
            | Setting::LargePercent => self.tables_control(setting, lt, cx),
            Setting::DashSync | Setting::DashRate => self.dash_control(setting, lt, cx),
            Setting::Port
            | Setting::Traffic
            | Setting::OpenLast
            | Setting::Language
            | Setting::Discord
            | Setting::DiscordDetail
            | Setting::Demo
            | Setting::AutoConnect
            | Setting::PacketMode => self.connection_control(setting, lt, cx),
            Setting::Definitions | Setting::IncludeFolders | Setting::IniTemperature => {
                self.definitions_control(setting, lt, cx)
            }
            Setting::AlertsOn | Setting::AlertVolume | Setting::AlertChannels => {
                self.sound_control(setting, lt, cx)
            }
            Setting::RecordStart
            | Setting::RecordRate
            | Setting::LogChannels
            | Setting::LogFolder
            | Setting::CsvCopy
            | Setting::AskLogName => self.logging_control(setting, lt, cx),
            Setting::AiUse
            | Setting::AiRisk
            | Setting::AiProvider
            | Setting::AiTier
            | Setting::McpOn
            | Setting::McpPort
            | Setting::McpToken
            | Setting::McpCommand => match self.ai.clone() {
                Some(ai) => ai.update(cx, |ai, cx| ai.control(setting, lt, cx)),
                None => return div().into_any_element(),
            },
        };
        setting_row(lt, topic.title, topic.hint, control, extra).into_any_element()
    }

    /// The window: the status bar, the sidebar and the shortcuts.
    fn layout_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        match setting {
            Setting::StatusBar => {
                let workspace = self.workspace.clone();
                (
                    button("status-defaults", "Use the INI's defaults")
                        .tooltip("Show what the ECU definition suggests")
                        .on_click(move |_, _, cx| {
                            let _ = workspace.update(cx, |w, cx| w.set_status_channels(vec![], cx));
                        })
                        .into_any_element(),
                    Some(self.status_channels_editor(lt, cx).into_any_element()),
                )
            }
            Setting::Shortcuts => {
                let changed = !hotkeys::changes(&keys::custom(cx)).is_empty();
                (
                    h_flex()
                        .gap(px(8.))
                        .child(
                            button("keys-export", "Export…")
                                .tooltip("Save your changed shortcuts as JSON")
                                .disabled(!changed)
                                .on_click(|_, window, cx| {
                                    export_shortcuts(window.window_handle(), cx)
                                }),
                        )
                        .child(
                            button("keys-reset-all", "Reset all")
                                .disabled(!changed)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.recording = None;
                                    this.clash = None;
                                    keys::reset_all(cx);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                    Some(self.shortcuts_editor(lt, cx).into_any_element()),
                )
            }
            Setting::Sidebar => {
                let side = self
                    .workspace
                    .upgrade()
                    .map_or(Side::Left, |w| w.read(cx).sidebar_side());
                let workspace = self.workspace.clone();
                let me = cx.entity().downgrade();
                (
                    segmented(
                        "sidebar-side",
                        vec![("Left", Side::Left), ("Right", Side::Right)],
                        side,
                        lt,
                        move |side, cx| {
                            let _ = workspace.update(cx, |w, cx| w.set_sidebar_side(side, cx));
                            let _ = me.update(cx, |_, cx| cx.notify());
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            _ => unreachable!("{setting:?} is not shown by layout_control"),
        }
    }

    /// How it looks: mode, theme, colours, density and text size.
    fn look_control(&self, setting: Setting, lt: &Lt) -> Control {
        let look = lt.look.clone();
        match setting {
            Setting::Mode => (
                segmented(
                    "mode",
                    vec![
                        ("Night", Mode::Night),
                        ("Day", Mode::Day),
                        ("Match system", Mode::System),
                    ],
                    look.mode,
                    lt,
                    |m, cx| look::change(cx, |l| l.mode = m),
                )
                .icons(&[icon::NIGHT, icon::DAY, icon::SYSTEM])
                .into_any_element(),
                None,
            ),
            Setting::Theme => (
                div().into_any_element(),
                Some(theme_cards(lt).into_any_element()),
            ),
            Setting::Accent => (accent_picker(lt).into_any_element(), None),
            Setting::Palette => (
                div().into_any_element(),
                Some(palette(lt).into_any_element()),
            ),
            Setting::TableColours => (
                segmented(
                    "table-colours",
                    vec![("Calm", TableColours::Calm), ("Vivid", TableColours::Vivid)],
                    look.table_colours,
                    lt,
                    |t, cx| look::change(cx, |l| l.table_colours = t),
                )
                .into_any_element(),
                Some(heat_scale(lt).into_any_element()),
            ),
            Setting::Density => (
                segmented(
                    "density",
                    vec![
                        ("Comfortable", Density::Comfortable),
                        ("Compact", Density::Compact),
                    ],
                    look.density,
                    lt,
                    |d, cx| look::change(cx, |l| l.density = d),
                )
                .into_any_element(),
                None,
            ),
            Setting::TextSize => (
                segmented(
                    "text-size",
                    TextSize::ALL.iter().map(|t| (t.label(), *t)).collect(),
                    look.text_size,
                    lt,
                    |t, cx| look::change(cx, |l| l.text_size = t),
                )
                .into_any_element(),
                None,
            ),
            _ => unreachable!("{setting:?} is not shown by look_control"),
        }
    }

    /// The units values show in.
    fn units_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let prefs = Units::get(cx);
        match setting {
            Setting::UnitPreset => (
                segmented(
                    "unit-preset",
                    vec![
                        ("Metric", Some(Preset::Metric)),
                        ("Imperial", Some(Preset::Imperial)),
                        // Shown when the units below are a mix; picking it
                        // changes nothing.
                        ("Custom", None),
                    ],
                    prefs.preset(),
                    lt,
                    |p, cx| {
                        if let Some(p) = p {
                            units::change(cx, |u| *u = u.with_preset(p));
                        }
                    },
                )
                .into_any_element(),
                None,
            ),
            Setting::Temperature => (
                segmented(
                    "temperature",
                    vec![
                        ("°C", Temperature::Celsius),
                        ("°F", Temperature::Fahrenheit),
                        ("K", Temperature::Kelvin),
                    ],
                    prefs.temperature,
                    lt,
                    |t, cx| units::change(cx, |u| u.temperature = t),
                )
                .into_any_element(),
                None,
            ),
            Setting::Pressure => (
                segmented(
                    "pressure",
                    vec![
                        ("kPa", Pressure::Kpa),
                        ("PSI", Pressure::Psi),
                        ("bar", Pressure::Bar),
                        ("inHg", Pressure::InHg),
                    ],
                    prefs.pressure,
                    lt,
                    |p, cx| units::change(cx, |u| u.pressure = p),
                )
                .into_any_element(),
                None,
            ),
            Setting::Mixture => (
                segmented(
                    "mixture",
                    vec![("AFR", Mixture::Afr), ("λ Lambda", Mixture::Lambda)],
                    prefs.mixture,
                    lt,
                    |m, cx| units::change(cx, |u| u.mixture = m),
                )
                .into_any_element(),
                None,
            ),
            Setting::Speed => (
                segmented(
                    "speed",
                    vec![("km/h", Speed::Kmh), ("mph", Speed::Mph)],
                    prefs.speed,
                    lt,
                    |s, cx| units::change(cx, |u| u.speed = s),
                )
                .into_any_element(),
                None,
            ),
            Setting::Fuel => (
                segmented(
                    "fuel",
                    Fuel::ALL.iter().map(|f| (f.label(), *f)).collect(),
                    prefs.fuel,
                    lt,
                    |f, cx| units::change(cx, |u| u.fuel = f),
                )
                .into_any_element(),
                Some(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.muted)
                        .child(format!(
                            "λ 1.00 is AFR {:.1} with this fuel.",
                            prefs.fuel.stoich()
                        ))
                        .into_any_element(),
                ),
            ),
            _ => unreachable!("{setting:?} is not shown by units_control"),
        }
    }

    /// Table editing: axes, the live cursor and its trail, large-change warnings.
    fn tables_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        match setting {
            Setting::YAxis => {
                let backend = self.backend(cx);
                (
                    segmented(
                        "y-axis",
                        vec![("First bin at the top", false), ("At the bottom", true)],
                        TablePrefs::get(cx).zero_at_bottom,
                        lt,
                        move |bottom, cx| {
                            if let Some(b) = &backend {
                                table_prefs::change(
                                    b,
                                    "table_y_axis_bottom",
                                    bottom.to_string(),
                                    cx,
                                    |p| p.zero_at_bottom = bottom,
                                );
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::LiveColor | Setting::TrailColor => {
                let live = setting == Setting::LiveColor;
                let prefs = TablePrefs::get(cx);
                let (now, own) = if live {
                    (prefs.cursor, lt.colors.live_ring)
                } else {
                    (prefs.trail, lt.colors.accent)
                };
                (
                    color_swatches(live, &now, own, self.backend(cx), lt).into_any_element(),
                    None,
                )
            }
            Setting::TrailFade => {
                let backend = self.backend(cx);
                let fade = TablePrefs::get(cx).fade;
                let picked = table_prefs::FADES
                    .iter()
                    .map(|(_, s)| *s)
                    .min_by(|a, b| (a - fade).abs().total_cmp(&(b - fade).abs()))
                    .unwrap_or(8.0);
                (
                    segmented(
                        "trail-fade",
                        table_prefs::FADES
                            .iter()
                            .map(|(label, s)| (*label, Fade(*s)))
                            .collect(),
                        Fade(picked),
                        lt,
                        move |Fade(s), cx| {
                            if let Some(b) = &backend {
                                table_prefs::change(
                                    b,
                                    "table_trail_fade_sec",
                                    s.to_string(),
                                    cx,
                                    |p| p.fade = s,
                                );
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::LargeChange => {
                let backend = self.backend(cx);
                (
                    segmented(
                        "large-change",
                        vec![("Off", false), ("On", true)],
                        TablePrefs::get(cx).alert,
                        lt,
                        move |on, cx| {
                            if let Some(b) = &backend {
                                table_prefs::change(
                                    b,
                                    "alert_large_change_enabled",
                                    on.to_string(),
                                    cx,
                                    |p| p.alert = on,
                                );
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::LargeAbs | Setting::LargePercent => {
                let backend = self.backend(cx);
                let abs = setting == Setting::LargeAbs;
                let prefs = TablePrefs::get(cx);
                let (choices, now): (&[(&'static str, f64)], f64) = if abs {
                    (&table_prefs::ALERT_ABS, prefs.alert_abs)
                } else {
                    (&table_prefs::ALERT_PERCENT, prefs.alert_percent)
                };
                let picked = choices
                    .iter()
                    .map(|(_, v)| *v)
                    .min_by(|a, b| (a - now).abs().total_cmp(&(b - now).abs()))
                    .unwrap_or(now);
                (
                    segmented(
                        if abs { "large-abs" } else { "large-percent" },
                        choices.iter().map(|(l, v)| (*l, Fade(*v))).collect(),
                        Fade(picked),
                        lt,
                        move |Fade(v), cx| {
                            if let Some(b) = &backend {
                                let key = if abs {
                                    "alert_large_change_abs"
                                } else {
                                    "alert_large_change_percent"
                                };
                                table_prefs::change(b, key, v.to_string(), cx, |p| {
                                    if abs {
                                        p.alert_abs = v
                                    } else {
                                        p.alert_percent = v
                                    }
                                });
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            _ => unreachable!("{setting:?} is not shown by tables_control"),
        }
    }

    /// Dashboards.
    fn dash_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        match setting {
            Setting::DashSync => {
                let backend = self.backend(cx);
                (
                    segmented(
                        "dash-sync",
                        vec![("Off", false), ("On", true)],
                        DashPrefs::get(cx).auto_sync,
                        lt,
                        move |on, cx| {
                            if let Some(b) = &backend {
                                dash_prefs::change(
                                    b,
                                    "auto_sync_gauge_ranges",
                                    on.to_string(),
                                    cx,
                                    |p| p.auto_sync = on,
                                );
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::DashRate => {
                let backend = self.backend(cx);
                let labels: Vec<(&'static str, u32)> = dash_prefs::RATES
                    .iter()
                    .map(|hz| {
                        let label: &'static str = match hz {
                            10 => "10 Hz",
                            15 => "15 Hz",
                            20 => "20 Hz",
                            25 => "25 Hz",
                            _ => "30 Hz",
                        };
                        (label, *hz)
                    })
                    .collect();
                (
                    segmented(
                        "dash-rate",
                        labels,
                        DashPrefs::get(cx).refresh_hz,
                        lt,
                        move |hz, cx| {
                            if let Some(b) = &backend {
                                dash_prefs::change(
                                    b,
                                    "dashboard_refresh_hz",
                                    hz.to_string(),
                                    cx,
                                    |p| p.refresh_hz = hz,
                                );
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            _ => unreachable!("{setting:?} is not shown by dash_control"),
        }
    }

    /// Data logging: how recordings start, what they keep, where they go.
    fn logging_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let colors = lt.colors;
        let backend = self.backend(cx);
        let prefs = LogPrefs::get(cx);
        let (Some(backend), Some(p)) = (backend, prefs) else {
            return (div().into_any_element(), None);
        };
        match setting {
            Setting::RecordStart => {
                let choices = p.mode_choices();
                let now = choices
                    .iter()
                    .find(|(m, _, _)| *m == p.mode)
                    .map_or("", |(_, title, _)| *title);
                let menu = {
                    let (backend, lt) = (backend.clone(), lt.clone());
                    select_button("set-record-start", now).dropdown_menu(move |popup, _, _| {
                        choices.iter().fold(popup, |popup, (mode, title, _)| {
                            let (backend, mode) = (backend.clone(), *mode);
                            popup.item(menu_row(*title, &lt).on_click(move |_, _, cx| {
                                log_prefs::change(&backend, cx, |p| p.mode = mode)
                            }))
                        })
                    })
                };
                // When the engine counts as running, and as stopped.
                let limits = (p.mode == RecordMode::Engine).then(|| {
                    let (on, off) = log_prefs::engine_pickers("settings", p, &backend, lt);
                    let labelled = |label: &'static str, picker: AnyElement| {
                        h_flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(label),
                            )
                            .child(picker)
                    };
                    h_flex()
                        .flex_wrap()
                        .gap(px(20.))
                        .child(labelled("Running above", on))
                        .child(labelled("Stopped after", off))
                        .into_any_element()
                });
                (div().w(px(260.)).child(menu).into_any_element(), limits)
            }
            Setting::RecordRate => (
                log_prefs::rate_picker("set-record-rate", p, &backend, lt),
                None,
            ),
            Setting::CsvCopy => (
                segmented(
                    "csv-copy",
                    vec![("Off", false), ("On", true)],
                    p.csv_copy,
                    lt,
                    move |on, cx| log_prefs::change(&backend, cx, |p| p.csv_copy = on),
                )
                .into_any_element(),
                None,
            ),
            Setting::AskLogName => (
                segmented(
                    "ask-log-name",
                    vec![("Off", false), ("On", true)],
                    p.ask_name,
                    lt,
                    move |on, cx| log_prefs::change(&backend, cx, |p| p.ask_name = on),
                )
                .into_any_element(),
                None,
            ),
            Setting::LogFolder => {
                let folder = self.log_folder.clone();
                let shown = folder
                    .as_ref()
                    .map(|f| f.display().to_string())
                    .unwrap_or_default();
                (
                    h_flex()
                        .gap(px(12.))
                        .max_w(px(420.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(shown.clone()),
                        )
                        .child(
                            button("settings-log-folder", "Show Folder")
                                .tooltip(SharedString::from(shown))
                                .disabled(folder.is_none())
                                .on_click(move |_, _, cx| {
                                    if let Some(folder) = &folder {
                                        // There before the first recording.
                                        let _ = std::fs::create_dir_all(folder);
                                        cx.open_with_system(folder);
                                    }
                                }),
                        )
                        .into_any_element(),
                    None,
                )
            }
            Setting::LogChannels => self.log_channels_control(lt, cx),
            _ => unreachable!("{setting:?} is not shown by logging_control"),
        }
    }

    /// How many channels are logged, with All On, and below it the list
    /// with a switch each.
    fn log_channels_control(&self, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let colors = lt.colors;
        let Some(channels) = self.log_channels.as_ref() else {
            return (div().into_any_element(), None);
        };
        if channels.is_empty() {
            return (
                div()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.muted)
                    .child("Open a project or the demo first")
                    .into_any_element(),
                None,
            );
        }
        let on = channels.iter().filter(|c| c.on).count();
        let total = channels.len();
        let control = h_flex()
            .gap(px(12.))
            .child(
                div()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.muted)
                    .child(if on == total {
                        format!("All {total}")
                    } else {
                        format!("{on} of {total}")
                    }),
            )
            .child(
                button("log-channels-all", "All On")
                    .disabled(on == total)
                    .on_click(
                        cx.listener(|this, _, _, cx| this.set_log_channels(|c| c.on = true, cx)),
                    ),
            )
            .into_any_element();
        let query = self.log_channel_search.read(cx).value().to_lowercase();
        let shown: Vec<(usize, &LoggedChannel)> = channels
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                query.is_empty()
                    || c.label.to_lowercase().contains(query.trim())
                    || c.name.to_lowercase().contains(query.trim())
            })
            .collect();
        let rows = shown.iter().map(|(i, c)| {
            let (i, name, on) = (*i, c.name.clone(), c.on);
            let detail = match (c.label != c.name, c.unit.is_empty()) {
                (true, true) => c.name.clone(),
                (true, false) => format!("{} · {}", c.name, c.unit),
                (false, false) => c.unit.clone(),
                (false, true) => String::new(),
            };
            h_flex()
                .id(("log-channel", i))
                .flex_shrink_0()
                .h(px(40.))
                .px(px(10.))
                .gap(px(12.))
                .rounded(px(6.))
                .hover(|s| s.bg(colors.raised))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .text_size(lt.text(text::BODY))
                        .child(div().truncate().child(c.label.clone()))
                        .when(!detail.is_empty(), |r| {
                            r.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.faint)
                                    .child(detail),
                            )
                        }),
                )
                .child(switch(("log-channel-on", i), on, false, lt, {
                    let me = cx.entity().downgrade();
                    move |on: bool, _: &mut Window, cx: &mut App| {
                        let name = name.clone();
                        let _ = me.update(cx, |this, cx| {
                            this.set_log_channels(
                                move |c| {
                                    if c.name == name {
                                        c.on = on
                                    }
                                },
                                cx,
                            )
                        });
                    }
                }))
        });
        let list = v_flex()
            .gap(px(8.))
            .child(
                div()
                    .max_w(px(360.))
                    .child(search_field(&self.log_channel_search, lt)),
            )
            .child(
                section_box(lt)
                    .id("log-channel-list")
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .p(px(4.))
                    .children(rows)
                    .when(shown.is_empty(), |l| {
                        l.child(
                            div()
                                .p(px(10.))
                                .text_color(colors.muted)
                                .child("No channel matches the search."),
                        )
                    }),
            )
            .into_any_element();
        (control, Some(list))
    }

    /// Connecting and starting up.
    fn connection_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        match setting {
            Setting::Port => {
                let link = self
                    .workspace
                    .upgrade()
                    .and_then(|w| w.read(cx).project_link());
                let now = match &link {
                    None => "No project open".to_string(),
                    Some(l) if l.over_tcp => "TCP / WiFi".to_string(),
                    Some(ProjectLink {
                        port: Some(p),
                        baud,
                        ..
                    }) => format!("{p} at {baud} baud"),
                    Some(_) => "Not connected yet".to_string(),
                };
                let workspace = self.workspace.clone();
                (
                    h_flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(lt.text(text::CONTROL))
                                .text_color(lt.colors.muted)
                                .child(now),
                        )
                        .child(
                            button("settings-connect", "Connect…")
                                .disabled(link.is_none())
                                .on_click(move |_, _, cx| {
                                    let _ = workspace.update(cx, |w, cx| {
                                        w.leave_settings_window(cx);
                                        w.open_connect(cx);
                                    });
                                }),
                        )
                        .into_any_element(),
                    None,
                )
            }
            Setting::Traffic => {
                let text = match self.workspace.upgrade() {
                    Some(w) => {
                        let w = w.read(cx);
                        match w.metrics() {
                            Some(m) => traffic(m),
                            None if w.in_demo() => "None: the demo ECU is simulated".into(),
                            None => "Not connected".into(),
                        }
                    }
                    None => "Not connected".into(),
                };
                (
                    div()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::CONTROL))
                        .text_color(lt.colors.muted)
                        .child(text)
                        .into_any_element(),
                    None,
                )
            }
            Setting::Language => {
                // The board's list: each language in its own words, its
                // English name, and how much of the app it covers.
                let current = crate::i18n::language(cx);
                let rows =
                    crate::i18n::languages()
                        .iter()
                        .enumerate()
                        .map(|(i, (code, own, english))| {
                            let share = crate::i18n::coverage(code);
                            let backend = self.backend(cx);
                            let me = cx.entity().downgrade();
                            let code: &'static str = code;
                            crate::ui::choice_row(
                                ("language", i),
                                code == current,
                                *own,
                                *english,
                                lt,
                            )
                            .items_center()
                            .when(i > 0, |r| r.border_t_1().border_color(lt.colors.border))
                            .child(div().flex_1())
                            .child(
                                h_flex()
                                    .w(px(200.))
                                    .flex_shrink_0()
                                    .gap(px(10.))
                                    .child(crate::ui::progress(share, share >= 0.9, lt))
                                    .child(
                                        div()
                                            .w(px(42.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .font_family(text::NUM_FONT)
                                            .text_size(lt.text(text::SMALL))
                                            .text_color(lt.colors.muted)
                                            .child(format!("{:.0} %", share * 100.)),
                                    ),
                            )
                            .on_click(move |_, _, cx| {
                                crate::i18n::switch(code, cx);
                                let _ = me.update(cx, |_, cx| cx.notify());
                                if let Some(b) = &backend {
                                    let saved = b.run(move |b| async move {
                                        b.update_setting("language".into(), code.into()).await
                                    });
                                    cx.spawn(async move |_| {
                                        let _ = saved.await;
                                    })
                                    .detach();
                                }
                            })
                        });
                (
                    div().into_any_element(),
                    Some(
                        v_flex()
                            .gap(px(12.))
                            .child(crate::ui::section_box(lt).children(rows))
                            .child(
                                div()
                                    .id("help-translate")
                                    .cursor_pointer()
                                    .on_click(|_, _, cx| cx.open_url(TRANSLATE_URL))
                                    .child(crate::ui::note(
                                        "Missing a language or a word? The translations are \
                                         JSON files in LibreTune's repository: click to open \
                                         them on GitHub.",
                                        lt,
                                    )),
                            )
                            .into_any_element(),
                    ),
                )
            }
            Setting::OpenLast => {
                let backend = self.backend(cx);
                let me = cx.entity().downgrade();
                (
                    segmented(
                        "open-last",
                        vec![("Off", false), ("On", true)],
                        self.open_last.unwrap_or(true),
                        lt,
                        move |on, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.open_last = Some(on);
                                cx.notify();
                            });
                            if let Some(b) = &backend {
                                let saved = b.run(move |b| async move {
                                    b.update_setting("open_last_project".into(), on.to_string())
                                        .await
                                });
                                cx.spawn(async move |_| {
                                    let _ = saved.await;
                                })
                                .detach();
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::Discord => {
                let backend = self.backend(cx);
                let me = cx.entity().downgrade();
                let status = self.discord.clone();
                let on = status.as_ref().is_some_and(|s| s.enabled);
                let (said, warn) = discord_link(status.as_ref());
                (
                    h_flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(lt.text(text::CONTROL))
                                .text_color(if warn {
                                    lt.colors.warn
                                } else {
                                    lt.colors.muted
                                })
                                .child(said),
                        )
                        .child(segmented(
                            "discord",
                            vec![("Off", false), ("On", true)],
                            on,
                            lt,
                            move |on, cx| {
                                let Some(b) = &backend else { return };
                                let set =
                                    b.run(move |b| async move { b.discord_set_enabled(on).await });
                                let me = me.clone();
                                cx.spawn(async move |cx| {
                                    if let Ok(Ok(status)) = set.await {
                                        let _ = me.update(cx, |this, cx| {
                                            this.discord = Some(status);
                                            cx.notify();
                                        });
                                    }
                                })
                                .detach();
                            },
                        ))
                        .into_any_element(),
                    None,
                )
            }
            Setting::DiscordDetail => {
                let backend = self.backend(cx);
                let me = cx.entity().downgrade();
                let rich = self
                    .discord
                    .as_ref()
                    .is_some_and(|s| s.detail == DetailLevel::Rich);
                (
                    segmented(
                        "discord-detail",
                        vec![("Modest", false), ("Rich", true)],
                        rich,
                        lt,
                        move |rich, cx| {
                            let Some(b) = &backend else { return };
                            let level = if rich { "rich" } else { "modest" };
                            let set = b.run(move |b| async move {
                                b.discord_set_detail_level(level.to_string()).await
                            });
                            let me = me.clone();
                            cx.spawn(async move |cx| {
                                if let Ok(Ok(status)) = set.await {
                                    let _ = me.update(cx, |this, cx| {
                                        this.discord = Some(status);
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            Setting::Demo => {
                let in_demo = self
                    .workspace
                    .upgrade()
                    .is_some_and(|w| w.read(cx).in_demo());
                let workspace = self.workspace.clone();
                let (now, label) = if in_demo {
                    ("Running the demo ECU.", "Leave the Demo")
                } else {
                    ("Not running.", "Start the Demo")
                };
                (
                    h_flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(lt.text(text::CONTROL))
                                .text_color(lt.colors.muted)
                                .child(now),
                        )
                        .child(button("settings-demo", label).on_click(move |_, _, cx| {
                            let _ = workspace.update(cx, |w, cx| {
                                w.close_settings(cx);
                                if in_demo {
                                    w.close_project(cx);
                                } else {
                                    w.open(crate::workspace::Opening::Demo, cx);
                                }
                            });
                        }))
                        .into_any_element(),
                    in_demo.then(|| {
                        note("Leaving it goes back to the welcome screen.", lt).into_any_element()
                    }),
                )
            }
            Setting::AutoConnect => {
                let link = self
                    .workspace
                    .upgrade()
                    .and_then(|w| w.read(cx).project_link());
                let why = match &link {
                    None => Some("Open a project to choose."),
                    Some(l) if l.over_tcp => Some("Serial only: this project connects over TCP."),
                    Some(l) if l.port.is_none() => {
                        Some("Connect once from ECU › Connect…, so LibreTune knows the port.")
                    }
                    _ => None,
                };
                let workspace = self.workspace.clone();
                (
                    segmented(
                        "auto-connect",
                        vec![("Off", false), ("On", true)],
                        link.as_ref().is_some_and(|l| l.auto),
                        lt,
                        move |on, cx| {
                            let _ = workspace.update(cx, |w, cx| w.set_auto_connect(on, cx));
                        },
                    )
                    .into_any_element(),
                    why.map(|w| note(w, lt).into_any_element()),
                )
            }
            Setting::PacketMode => {
                let backend = self.backend(cx);
                let me = cx.entity().downgrade();
                let current = self.packet_mode.clone().unwrap_or_else(|| "Auto".into());
                let current = crate::connect::PACKET_MODES
                    .iter()
                    .map(|(v, _)| *v)
                    .find(|v| *v == current)
                    .unwrap_or("Auto");
                (
                    segmented(
                        "packet-mode",
                        crate::connect::PACKET_MODES
                            .iter()
                            .map(|(v, l)| (*l, *v))
                            .collect(),
                        current,
                        lt,
                        move |mode, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.packet_mode = Some(mode.to_string());
                                cx.notify();
                            });
                            if let Some(b) = &backend {
                                let saved = b.run(move |b| async move {
                                    b.update_setting("runtime_packet_mode".into(), mode.into())
                                        .await
                                });
                                cx.spawn(async move |_| {
                                    let _ = saved.await;
                                })
                                .detach();
                            }
                        },
                    )
                    .into_any_element(),
                    None,
                )
            }
            _ => unreachable!("{setting:?} is not shown by connection_control"),
        }
    }

    /// ECU definitions (INI files).
    fn definitions_control(&self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        match setting {
            Setting::Definitions => {
                // topic_row shows no row without the library.
                let Some(d) = self.definitions.clone() else {
                    return (div().into_any_element(), None);
                };
                let busy = d.read(cx).working();
                let (online, import) = (d.clone(), d.clone());
                let list = d.update(cx, |d, cx| d.library(lt, cx));
                (
                    h_flex()
                        .gap(px(8.))
                        .child(
                            button("ini-online", "Search Online…")
                                .tooltip("Definitions the firmware projects publish")
                                .on_click(move |_, _, cx| {
                                    online.update(cx, |d, cx| d.search_online(cx))
                                }),
                        )
                        .child(
                            button("ini-import", "Import INI File…")
                                .disabled(busy)
                                .on_click(move |_, _, cx| import.update(cx, |d, cx| d.import(cx))),
                        )
                        .into_any_element(),
                    Some(list),
                )
            }
            Setting::IncludeFolders => {
                // topic_row shows no row without the library.
                let Some(d) = self.definitions.clone() else {
                    return (div().into_any_element(), None);
                };
                let (look, add) = (d.clone(), d.clone());
                let list = d.update(cx, |d, cx| d.include_folders(lt, cx));
                (
                    h_flex()
                        .gap(px(8.))
                        .child(
                            button("include-look", "Look for Folders")
                                .tooltip(
                                    "Include folders of other tuning software on this computer",
                                )
                                .on_click(move |_, _, cx| {
                                    look.update(cx, |d, cx| d.look_for_folders(cx))
                                }),
                        )
                        .child(
                            button("include-add-folder", "Add Folder…")
                                .on_click(move |_, _, cx| add.update(cx, |d, cx| d.add_folder(cx))),
                        )
                        .into_any_element(),
                    Some(list),
                )
            }
            Setting::IniTemperature => {
                let status = self.workspace.upgrade().map(|w| {
                    let w = w.read(cx);
                    (
                        w.project_link().is_some(),
                        w.temperature_units()
                            .map(|t| (t.ini_uses_celsius, t.celsius)),
                    )
                });
                let workspace = self.workspace.clone();
                let control = match status {
                    Some((true, Some((true, celsius)))) => segmented(
                        "ini-temperature",
                        vec![("Celsius", true), ("Fahrenheit", false)],
                        celsius,
                        lt,
                        move |celsius, cx| {
                            let _ =
                                workspace.update(cx, |w, cx| w.set_temperature_units(celsius, cx));
                        },
                    )
                    .into_any_element(),
                    Some((true, Some((false, _)))) => div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.faint)
                        .child("This project's definition has no choice")
                        .into_any_element(),
                    _ => div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(lt.colors.faint)
                        .child("Open a project to choose")
                        .into_any_element(),
                };
                (control, None)
            }
            _ => unreachable!("{setting:?} is not shown by definitions_control"),
        }
    }
}

impl SettingsView {
    /// The backend, through the window's workspace.
    pub(crate) fn backend(&self, cx: &App) -> Option<crate::bridge::BackendHandle> {
        self.workspace
            .upgrade()
            .map(|w| w.read(cx).backend().clone())
    }

    /// Whether this Settings is a tab (a project is open) rather than the
    /// whole window over the welcome screen.
    fn in_tab(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).settings_in_tab())
    }

    /// While recording, a key press becomes the shortcut's keys: Esc
    /// cancels, Backspace leaves it without keys. Returns whether the press
    /// was taken (so nothing else acts on it).
    fn key_pressed(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.recording else {
            return false;
        };
        if stroke.is_modifier_key() {
            return true;
        }
        let bare = !stroke.modifiers.modified();
        self.recording = None;
        cx.notify();
        match stroke.key.as_str() {
            "escape" if bare => {}
            "backspace" | "delete" if bare => keys::set(id, Some(String::new()), cx),
            _ => {
                let pressed = keys::recorded(stroke, cx.platform_info().os);
                let others = hotkeys::taken_by(id, &pressed, &keys::custom(cx));
                if others.is_empty() {
                    keys::set(id, Some(pressed), cx);
                } else {
                    self.clash = Some((id, pressed, others.iter().map(|s| s.id).collect()));
                }
            }
        }
        true
    }

    /// Every shortcut by group: its keys (click to record new ones), a mark
    /// and a reset button when changed.
    fn shortcuts_editor(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let os = cx.platform_info().os;
        let custom = keys::custom(cx);
        let query = self.key_filter.read(cx).value().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        fn label_of(id: &str) -> &str {
            hotkeys::find(id).map_or(id, |s| s.label)
        }

        let clash = self.clash.clone().map(|(id, pressed, others)| {
            let names = others
                .iter()
                .map(|o| format!("“{}”", label_of(o)))
                .collect::<Vec<_>>()
                .join(", ");
            appear(
                "keys-clash",
                crate::ui::warn_note(
                    format!(
                        "{} is already used by {names}. Use it for “{}” instead?",
                        keys::display(&pressed, os),
                        label_of(id)
                    ),
                    lt,
                )
                .child(
                    Button::new("clash-take")
                        .primary()
                        .label("Use it here")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            keys::take(id, pressed.clone(), cx);
                            this.clash = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("clash-cancel")
                        .ghost()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clash = None;
                            cx.notify();
                        })),
                ),
            )
        });
        // Clashes can only come from a settings file edited by hand.
        let clashes = hotkeys::conflicts(&custom);
        let clashes_note = (!clashes.is_empty()).then(|| {
            crate::ui::warn_note(
                clashes
                    .iter()
                    .map(|c| {
                        let names: Vec<_> = c.ids.iter().map(|id| label_of(id)).collect();
                        format!(
                            "{} is used by both {}: only one of them works.",
                            keys::display(&c.keys, os),
                            names.join(" and ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                lt,
            )
        });

        let groups: Vec<_> = Group::ALL
            .into_iter()
            .filter_map(|group| {
                let rows: Vec<AnyElement> = keys::in_group(group)
                    .filter(|s| {
                        let shown = hotkeys::keys(s, &custom)
                            .iter()
                            .map(|k| keys::display(k, os).to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" ");
                        let text = format!("{} {} {shown}", s.label.to_lowercase(), s.id);
                        words.iter().all(|w| text.contains(w))
                    })
                    .enumerate()
                    .map(|(n, s)| {
                        divided(n, self.shortcut_row(s, &custom, os, lt, cx), lt).into_any_element()
                    })
                    .collect();
                (!rows.is_empty()).then(|| {
                    v_flex()
                        .gap(px(8.))
                        .pt(px(10.))
                        .child(group_heading(group.label(), None, lt))
                        .child(section_box(lt).children(rows))
                })
            })
            .collect();
        let nothing_found = groups.is_empty();
        v_flex()
            .w_full()
            .gap(px(10.))
            .children(clash)
            .children(clashes_note)
            .child(search_field(&self.key_filter, lt))
            .children(groups)
            .when(nothing_found, |page| {
                page.child(
                    div()
                        .py(px(16.))
                        .text_color(colors.muted)
                        .child("No shortcut matches the search."),
                )
            })
    }

    fn shortcut_row(
        &self,
        shortcut: &'static hotkeys::Shortcut,
        custom: &HashMap<String, String>,
        os: OperatingSystem,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = lt.colors;
        let id = shortcut.id;
        let recording = self.recording == Some(id);
        let changed = hotkeys::is_changed(shortcut, custom);
        let keys_now = hotkeys::keys(shortcut, custom);
        let faint = |t: &str| div().text_color(colors.faint).child(t.to_string());
        let shown: AnyElement = if recording {
            div()
                .text_color(colors.accent)
                .child("Press the new keys…")
                .into_any_element()
        } else if keys_now.is_empty() {
            faint("Not set").into_any_element()
        } else {
            let mut alternatives = h_flex().gap(px(6.));
            for (n, k) in keys_now.iter().enumerate() {
                if n > 0 {
                    alternatives = alternatives.child(faint("or"));
                }
                alternatives = alternatives.child(keycaps(&keys::caps(k, os), lt));
            }
            alternatives.into_any_element()
        };
        h_flex()
            .id(("shortcut", id_hash(id)))
            .min_h(px(46.))
            .px(px(14.))
            .gap(px(12.))
            .text_size(lt.text(text::BODY))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(10.))
                    .child(div().truncate().child(shortcut.label))
                    .when(changed, |r| r.child(tag("Changed", Tone::Accent, lt)))
                    .children(
                        shortcut
                            .arrives
                            .map(|m| tag(format!("Works {m}"), Tone::Neutral, lt)),
                    ),
            )
            .child(
                h_flex()
                    .id(("keys", id_hash(id)))
                    .flex_shrink_0()
                    .min_h(px(32.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if recording {
                        colors.accent
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(recording, |k| k.bg(colors.accent_tint))
                    .hover(|k| k.bg(colors.raised))
                    .cursor_pointer()
                    .child(shown)
                    .tooltip(move |window, cx| {
                        let tip = if recording {
                            "Esc cancels, Backspace clears"
                        } else {
                            "Click to change"
                        };
                        Tooltip::new(tip).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.clash = None;
                        this.recording = if this.recording == Some(id) {
                            None
                        } else {
                            Some(id)
                        };
                        cx.notify();
                    })),
            )
            .child(
                icon_button(
                    ("key-reset", id_hash(id)),
                    IconName::Undo2,
                    "Back to the default",
                )
                .disabled(!changed)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.recording = None;
                    keys::set(id, None, cx);
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    /// The chosen channels (move up, down, remove) beside the ones that can
    /// be added (search, add).
    fn status_channels_editor(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let query = self.channel_search.read(cx).value().to_string();
        // (name, readable title) for the chosen channels and the addable
        // ones (at most LISTED of them), and how many could be added.
        let (chosen, chosen_titles, addable, addable_count) = self
            .workspace
            .upgrade()
            .map(|w| {
                let w = w.read(cx);
                let chosen = w.status_channels().to_vec();
                let titles: Vec<String> = chosen.iter().map(|n| w.channel_title(n)).collect();
                let all = status_channels::available(w.channel_info(), &chosen, &query);
                let count = all.len();
                let addable: Vec<(String, String)> = all
                    .into_iter()
                    .take(status_channels::LISTED)
                    .map(|i| (i.name.clone(), w.channel_title(&i.name)))
                    .collect();
                (chosen, titles, addable, count)
            })
            .unwrap_or_default();
        let full = chosen.len() >= status_channels::MAX;
        // The title, with the raw name beside it when they differ.
        let title_and_name = |name: &str, title: &str| {
            if title == name {
                (name.to_string(), None)
            } else {
                (title.to_string(), Some(name.to_string()))
            }
        };
        let set = {
            let workspace = self.workspace.clone();
            move |list: Vec<String>, cx: &mut App| {
                let _ = workspace.update(cx, |w, cx| w.set_status_channels(list, cx));
            }
        };
        let column = |title: &'static str, count: usize| {
            v_flex()
                .flex_1()
                .min_w(px(260.))
                .gap(px(8.))
                .child(group_heading(title, Some(count), lt))
        };
        // The shown list also spans the search box's height, so both lists
        // end level. The scroll area needs the id as well: it's named after
        // its line in the source otherwise, and the two lists would share
        // one scroll position.
        // The frame stays put while the rows scroll in it.
        let list_box =
            |id: &'static str, height: f32, rows: Vec<AnyElement>, none: &'static str| {
                let empty = rows.is_empty();
                section_box(lt).h(px(height)).child(
                    v_flex()
                        .id(id)
                        .size_full()
                        .overflow_y_scrollbar()
                        .id(id)
                        .p(px(4.))
                        .children(rows)
                        .when(empty, |l| {
                            l.child(div().p(px(10.)).text_color(colors.muted).child(none))
                        }),
                )
            };
        let name_cell = |title: String, name: Option<String>| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .child(div().truncate().child(title))
                .children(name.map(|n| {
                    div()
                        .flex_shrink_0()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(n)
                }))
        };
        let row_box = |id: ElementId| {
            h_flex()
                .id(id)
                .flex_shrink_0()
                .h(px(40.))
                .px(px(10.))
                .gap(px(2.))
                .rounded(px(6.))
                .text_size(lt.text(text::BODY))
                .hover(|s| s.bg(colors.raised))
        };

        let last = chosen.len().saturating_sub(1);
        let chosen_rows = chosen.iter().enumerate().map(|(i, name)| {
            let (title, shown_name) = title_and_name(name, &chosen_titles[i]);
            // Every row has all three buttons, so they line up; the ones
            // that can't act are disabled.
            let tool = |id: &'static str,
                        icon: IconName,
                        tip: &'static str,
                        list: Vec<String>,
                        enabled: bool| {
                let set = set.clone();
                icon_button((id, i), icon, tip)
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| set(list.clone(), cx))
            };
            let mut without = chosen.clone();
            without.remove(i);
            row_box(("chosen", i).into())
                .child(name_cell(title, shown_name))
                .child(tool(
                    "up",
                    IconName::ChevronUp,
                    "Move up",
                    status_channels::moved(&chosen, i, -1),
                    i > 0,
                ))
                .child(tool(
                    "down",
                    IconName::ChevronDown,
                    "Move down",
                    status_channels::moved(&chosen, i, 1),
                    i < last,
                ))
                .child(tool("remove", IconName::Close, "Remove", without, true))
        });
        let listed = addable.len();
        let addable_rows = addable.into_iter().enumerate().map(|(i, (name, title))| {
            let mut with = chosen.clone();
            with.push(name.clone());
            let set = set.clone();
            let (title, shown_name) = title_and_name(&name, &title);
            let add_row = {
                let (set, with) = (set.clone(), with.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| set(with.clone(), cx)
            };
            row_box(("addable", i).into())
                .when(!full, |r| r.cursor_pointer().on_click(add_row))
                .child(name_cell(title, shown_name))
                .child(
                    icon_button(("add", i), IconName::Plus, "Add to the status bar")
                        .disabled(full)
                        .on_click(move |_, _, cx| set(with.clone(), cx)),
                )
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap(px(16.))
            .child(column("Shown", chosen.len()).child(list_box(
                "chosen-channels",
                404.,
                chosen_rows.map(IntoElement::into_any_element).collect(),
                "None yet: add some from the list beside.",
            )))
            .child(
                column("Available", addable_count)
                    .child(search_field(&self.channel_search, lt))
                    .child(list_box(
                        "addable-channels",
                        360.,
                        addable_rows.map(IntoElement::into_any_element).collect(),
                        "No channel matches the search.",
                    ))
                    .children(
                        if full {
                            Some(format!(
                                "The status bar is full: it shows at most {} channels.",
                                status_channels::MAX
                            ))
                        } else if listed < addable_count {
                            Some(format!(
                                "Showing the first {listed}: search to find the rest."
                            ))
                        } else {
                            None
                        }
                        .map(|t| {
                            div()
                                .text_size(lt.text(text::CAPTION))
                                .text_color(colors.muted)
                                .child(t)
                        }),
                    ),
            )
    }
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scroll.apply(window);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let query = self.query(cx);
        let nav = self.nav(!query.is_empty(), &lt, window, cx);
        if let Some(ai) = self.ai.clone() {
            ai.update(cx, |ai, cx| ai.fill_fields(window, cx));
        }
        let page = self.page(&query, &lt, cx);
        let workspace = self.workspace.clone();
        // Esc leaves the whole-window Settings; a tab closes like any tab.
        let in_tab = self.in_tab(cx);
        h_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Settings")
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                if !in_tab && event.keystroke.key == "escape" {
                    close(&workspace, cx);
                }
            })
            .bg(colors.bg)
            .child(nav)
            .child(
                crate::view_state::scroll_y(
                    "settings-page",
                    &self.scroll,
                    // The page column, centred in the space beside the list.
                    div().w_full().flex().justify_center().child(
                        div()
                            .w_full()
                            .max_w(px(820.))
                            .px(px(32.))
                            .py(px(22.))
                            // A new section's page shows at once, as tabs
                            // do (the user found a fade-in in the way).
                            .child(page),
                    ),
                )
                .flex_1()
                .min_w_0()
                .h_full(),
            )
    }
}

/// A number (a trail fade in seconds, a threshold) as a segmented
/// control's value.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fade(f64);

/// The colours a table's live cell (`live`) or trail can take: the theme's
/// (`own`) or one of a few that stand out on every heat colour.
fn color_swatches(
    live: bool,
    now: &str,
    own: gpui_kit::Hsla,
    backend: Option<crate::bridge::BackendHandle>,
    lt: &Lt,
) -> impl IntoElement {
    let colors = lt.colors;
    let now = now.to_lowercase();
    h_flex()
        .gap(px(8.))
        .children(
            table_prefs::COLORS
                .iter()
                .enumerate()
                .map(move |(i, (name, hex))| {
                    let selected = match hex {
                        None => table_prefs::color(&now).is_none(),
                        Some(hex) => now == *hex,
                    };
                    let fill = hex.and_then(table_prefs::color).unwrap_or(own);
                    let backend = backend.clone();
                    let swatch = div()
                        .id((if live { "live-color" } else { "trail-color" }, i))
                        .size(px(24.))
                        .rounded_full()
                        .border_2()
                        .border_color(colors.border)
                        .p(px(3.))
                        .cursor_pointer()
                        .child(div().size_full().rounded_full().bg(fill))
                        .tooltip({
                            let name = *name;
                            move |window, cx| Tooltip::new(name).build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            let value = hex.unwrap_or("").to_string();
                            if let Some(b) = &backend {
                                let key = if live {
                                    "table_cursor_color"
                                } else {
                                    "table_trail_color"
                                };
                                let v = value.clone();
                                table_prefs::change(b, key, value, cx, move |p| {
                                    if live {
                                        p.cursor = v
                                    } else {
                                        p.trail = v
                                    }
                                });
                            }
                        });
                    if selected {
                        ring_in(
                            format!("{}-ring-{i}", if live { "live" } else { "trail" }),
                            swatch,
                            colors.border,
                            colors.text,
                        )
                        .into_any_element()
                    } else {
                        swatch.into_any_element()
                    }
                }),
        )
}

/// Where the translations live, for "Missing a language or a word?".
const TRANSLATE_URL: &str =
    "https://github.com/RallyPat/LibreTune/tree/main/crates/libretune-gpui/locales";

fn section_icon(section: Section) -> &'static str {
    match section {
        Section::General => icon::GENERAL,
        Section::Appearance => icon::APPEARANCE,
        Section::Connection => icon::CONNECTION,
        Section::Units => icon::UNITS,
        Section::Tables => icon::TABLE,
        Section::Dashboards => icon::DASHBOARD,
        Section::SoundAlerts => icon::SOUND,
        Section::DataLogging => icon::LOG,
        Section::Assistant => icon::ASSISTANT,
        Section::Keyboard => icon::KEYBOARD,
        Section::Language => icon::LANGUAGE,
        Section::Definitions => icon::DEFINITIONS,
        Section::About => icon::INFO,
    }
}

fn close(workspace: &WeakEntity<Workspace>, cx: &mut App) {
    let _ = workspace.update(cx, |w, cx| w.close_settings(cx));
}

/// One card per theme: its night side and its day side in its own colours,
/// its name and what it is for. Picking one leaves Mode alone.
fn theme_cards(lt: &Lt) -> impl IntoElement {
    let look = &lt.look;
    let colors = lt.colors;
    h_flex()
        .flex_wrap()
        .items_stretch()
        .gap(px(12.))
        .children(Variant::ALL.map(|variant| {
            let card = v_flex()
                .id(("theme-card", variant as usize))
                .w(px(180.))
                .rounded(px(9.))
                .overflow_hidden()
                .border_2()
                .border_color(colors.border)
                .bg(colors.panel)
                .cursor_pointer()
                .hover(|c| c.bg(colors.raised))
                .child(
                    h_flex()
                        // The card's corners don't clip what is in it.
                        .child(theme_preview(&look.colors_for(variant, true)).rounded_tl(px(7.)))
                        .child(theme_preview(&look.colors_for(variant, false)).rounded_tr(px(7.))),
                )
                .child(
                    v_flex()
                        .px(px(10.))
                        .pt(px(8.))
                        .pb(px(10.))
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(variant.name()),
                        )
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .line_height(relative(1.4))
                                .child(variant.hint()),
                        ),
                )
                .on_click(move |_, _, cx| look::change(cx, |l| l.variant = variant));
            if look.variant == variant {
                ring_in(
                    format!("theme-ring-{}", variant as usize),
                    card,
                    colors.border,
                    colors.accent,
                )
                .into_any_element()
            } else {
                card.into_any_element()
            }
        }))
}

/// Half a theme's card, a tiny window in `c`'s colours: sidebar, heading,
/// heatmap, a button and the three meaning colours.
fn theme_preview(c: &Colors) -> Div {
    const PATTERN: [[usize; 4]; 4] = [[0, 2, 4, 6], [1, 3, 3, 5], [7, 1, 2, 6], [6, 2, 1, 7]];
    let heat = c.heat;
    let bar = |color: Hsla| div().h(px(4.)).rounded(px(2.)).bg(color);
    let dot = |color: Hsla| div().size(px(6.)).rounded_full().bg(color);
    h_flex()
        .flex_1()
        .min_w_0()
        .h(px(92.))
        .bg(c.bg)
        .child(
            v_flex()
                .w(px(20.))
                .h_full()
                .flex_shrink_0()
                .gap(px(5.))
                .px(px(4.))
                .py(px(9.))
                .when(c.dark, |d| d.rounded_tl(px(7.)))
                .bg(c.chrome)
                .border_r_1()
                .border_color(c.border)
                .children(
                    [
                        c.border_strong,
                        c.border_strong,
                        c.accent,
                        c.border_strong,
                        c.border_strong,
                    ]
                    .map(bar),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(7.))
                .p(px(8.))
                .child(div().h(px(5.)).w(relative(0.7)).rounded(px(2.)).bg(c.text))
                .child(v_flex().gap(px(2.)).children(PATTERN.map(|line| {
                    h_flex().gap(px(2.)).children(
                        line.map(|i| div().flex_1().h(px(9.)).rounded(px(2.)).bg(heat[i])),
                    )
                })))
                .child(
                    h_flex()
                        .gap(px(4.))
                        .child(div().h(px(11.)).w(px(22.)).rounded(px(3.)).bg(c.accent))
                        .children([c.ok, c.warn, c.danger].map(dot)),
                ),
        )
}

fn accent_picker(lt: &Lt) -> impl IntoElement {
    let look = lt.look.clone();
    let colors = lt.colors;
    // The theme's own accent, for the "Theme" swatch.
    let own = Look {
        accent: None,
        ..look.clone()
    }
    .colors_for(look.variant, colors.dark)
    .accent;
    h_flex()
        .gap(px(8.))
        .children(ACCENTS.iter().enumerate().map(move |(i, (name, seed))| {
            let selected = look.accent.as_deref() == *seed;
            let fill = seed.map(crate::theme::Palette::color).unwrap_or(own);
            let swatch = div()
                .id(("accent", i))
                .size(px(24.))
                .rounded_full()
                .border_2()
                .border_color(colors.border)
                .p(px(3.))
                .cursor_pointer()
                .child(div().size_full().rounded_full().bg(fill))
                .tooltip({
                    let name = *name;
                    move |window, cx| Tooltip::new(name).build(window, cx)
                })
                .on_click(move |_, _, cx| {
                    look::change(cx, |l| l.accent = seed.map(str::to_string))
                });
            if selected {
                ring_in(
                    format!("accent-ring-{i}"),
                    swatch,
                    colors.border,
                    colors.text,
                )
                .into_any_element()
            } else {
                swatch.into_any_element()
            }
        }))
        .child(
            h_flex()
                .ml(px(4.))
                .h(px(28.))
                .px(px(10.))
                .gap(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(colors.border)
                .bg(colors.bg)
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::CONTROL))
                .child(div().size(px(12.)).rounded(px(3.)).bg(colors.accent))
                .child(hex(colors.accent)),
        )
}

/// The table colours now, low to high, with numbers on them.
fn heat_scale(lt: &Lt) -> impl IntoElement {
    const CELLS: usize = 16;
    let colors = lt.colors;
    h_flex()
        .w_full()
        .rounded(px(6.))
        .overflow_hidden()
        .border_1()
        .border_color(colors.border)
        .children((0..CELLS).map(|i| {
            let t = i as f32 / (CELLS - 1) as f32;
            div()
                .flex_1()
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .bg(colors.heat_at(t))
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::SMALL))
                .text_color(colors.cell_text)
                .child(format!("{:.0}", 30. + t * 75.))
        }))
}

/// The theme's night and day palettes with the current accent.
fn palette(lt: &Lt) -> impl IntoElement {
    const NAMES: [&str; 8] = [
        "Background",
        "Panel",
        "Raised",
        "Border",
        "Muted text",
        "Text",
        "Accent",
        "Accent tint",
    ];
    let look = lt.look.clone();
    let colors = lt.colors;
    let caption = lt.text(text::CAPTION);
    let strip = |label: &'static str, night: bool| {
        let c = look.colors_for(look.variant, night);
        let swatches = [
            c.bg,
            c.panel,
            c.raised,
            c.border,
            c.muted,
            c.text,
            c.accent,
            c.accent_tint,
        ];
        h_flex()
            .gap(px(10.))
            .child(
                div()
                    .w(px(44.))
                    .text_size(caption)
                    .text_color(colors.muted)
                    .child(label),
            )
            .child(
                h_flex()
                    .flex_1()
                    .rounded(px(6.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(colors.border)
                    .children(swatches.into_iter().enumerate().map(move |(i, color)| {
                        div().id((label, i)).flex_1().h(px(30.)).bg(color).tooltip(
                            move |window, cx| {
                                Tooltip::new(format!("{} {}", NAMES[i], hex(color)))
                                    .build(window, cx)
                            },
                        )
                    })),
            )
    };
    v_flex()
        .gap(px(6.))
        .child(strip("Night", true))
        .child(strip("Day", false))
        .child(
            h_flex()
                .gap(px(10.))
                .child(div().w(px(44.)))
                .child(h_flex().flex_1().children(NAMES.map(|name| {
                    div()
                        .flex_1()
                        .text_size(lt.text(text::TINY))
                        .text_color(colors.faint)
                        .text_center()
                        .child(name)
                }))),
        )
}

/// `#RRGGBB` for a colour.
fn hex(color: Hsla) -> String {
    let c: Rgba = color.into();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b))
}

/// A number for a shortcut id, for element ids.
fn id_hash(id: &str) -> usize {
    id.bytes()
        .fold(5381usize, |h, b| h.wrapping_mul(33) ^ b as usize)
}

/// Save the changed shortcuts as JSON (`id → keys`), where the user picks.
fn export_shortcuts(window: AnyWindowHandle, cx: &mut App) {
    let changes = hotkeys::changes(&keys::custom(cx));
    let json = serde_json::to_string_pretty(&changes).expect("a map of strings serializes");
    let folder = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
    let picked = cx.prompt_for_new_path(&folder, Some("libretune-shortcuts.json"));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(path))) = picked.await else {
            return;
        };
        let (kind, message) = match std::fs::write(&path, json) {
            Ok(()) => (
                Toast::Success,
                format!("Exported {} changed shortcuts", changes.len()),
            ),
            Err(e) => (Toast::Error, format!("Couldn't export the shortcuts: {e}")),
        };
        cx.update(|cx| notify::toast(window, kind, message, cx));
    })
    .detach();
}

/// "In 1.2 KB/s · Out 96 B/s · 21 packets/s".
fn traffic(m: &libretune_backend::metrics::ConnectionMetrics) -> String {
    format!(
        "In {} · Out {} · {:.0} packets/s",
        rate(m.rx_bps),
        rate(m.tx_bps),
        m.rx_pkts_s + m.tx_pkts_s
    )
}

/// Bytes a second, in B/s below a kilobyte, else KB/s with one decimal.
fn rate(bps: f64) -> String {
    if bps < 1000.0 {
        format!("{:.0} B/s", bps.max(0.0))
    } else {
        format!("{:.1} KB/s", bps / 1000.0)
    }
}

impl SettingsView {
    /// How it is now, to save: its section and scroll (PLAN "The app
    /// reopens as it was left").
    pub fn view_state(&self) -> crate::view_state::ViewState {
        crate::view_state::ViewState {
            scroll: self.scroll.saved(),
            section: Some(self.section.label().to_string()),
            ..Default::default()
        }
    }

    /// Back to how it was left.
    pub fn restore_view(&mut self, state: crate::view_state::ViewState, cx: &mut Context<Self>) {
        if let Some(section) = state
            .section
            .and_then(|l| Section::ALL.into_iter().find(|s| s.label() == l))
        {
            self.show(section, cx);
        }
        self.scroll.restore(state.scroll);
    }
}

/// What the Discord link is doing, said for Settings, and whether it is a
/// problem worth colouring.
fn discord_link(status: Option<&DiscordStatus>) -> (String, bool) {
    match status {
        None => (String::new(), false),
        Some(s) if !s.enabled => (String::new(), false),
        Some(s) if s.connected => ("Showing on Discord".into(), false),
        Some(DiscordStatus {
            last_error: Some(e),
            ..
        }) => (format!("Not shown: {e}"), true),
        Some(_) => ("Waiting for the Discord app".into(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::{discord_link, hex, DetailLevel, DiscordStatus};

    #[test]
    fn the_discord_link_is_said_plainly() {
        let status = |enabled, connected, last_error: Option<&str>| DiscordStatus {
            enabled,
            connected,
            detail: DetailLevel::Modest,
            last_error: last_error.map(str::to_string),
        };
        assert_eq!(discord_link(None), (String::new(), false));
        assert_eq!(
            discord_link(Some(&status(false, false, None))),
            (String::new(), false)
        );
        assert_eq!(
            discord_link(Some(&status(true, true, None))),
            ("Showing on Discord".to_string(), false)
        );
        assert_eq!(
            discord_link(Some(&status(true, false, None))),
            ("Waiting for the Discord app".to_string(), false)
        );
        assert_eq!(
            discord_link(Some(&status(true, false, Some("no pipe")))),
            ("Not shown: no pipe".to_string(), true)
        );
    }

    #[test]
    fn rates_read_in_bytes_or_kilobytes() {
        assert_eq!(super::rate(96.4), "96 B/s");
        assert_eq!(super::rate(1234.0), "1.2 KB/s");
        assert_eq!(super::rate(-1.0), "0 B/s");
    }
    use crate::theme::Palette;

    #[test]
    fn colours_print_as_hex() {
        assert_eq!(hex(Palette::color("#4c8dff")), "#4C8DFF");
        assert_eq!(hex(Palette::color("#000000")), "#000000");
    }
}
