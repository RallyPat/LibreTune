//! The app's menus (File, Edit, View, Tools, Help), actions and shortcuts.
//!
//! Only app commands live here; the INI's menus are in the sidebar. On macOS
//! these are the system menu bar; on Windows and Linux the title bar shows
//! them (gpui-kit's `AppMenuBar` reads the same list). An action with no
//! handler yet is shown greyed out: that is how later milestones' commands
//! appear before they exist.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;
use libretune_core::tools_menu::{self, Entry};

/// Open a tool from the Tools menu (`libretune_core::tools_menu` ids).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = libretune, no_json)]
pub struct OpenTool {
    pub id: &'static str,
}

/// ⌘1–⌘8: the focused pane's tab at `index`; ⌘9 (`usize::MAX`): its
/// last tab, as in Chrome.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = libretune, no_json)]
pub struct ActivateTab {
    pub index: usize,
}

/// Rename… a log (its row on the Log page, its name above the timeline).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = libretune, no_json)]
pub struct RenameLog {
    pub path: std::path::PathBuf,
}

/// The Tools menu as it is now: the workspace sets it when an INI loads or
/// the connection changes ([`set_tools`]).
#[derive(Default)]
pub struct ToolsMenu(pub Vec<Entry>);

impl Global for ToolsMenu {}

/// Show `entries` as the Tools menu.
pub fn set_tools(entries: Vec<Entry>, cx: &mut App) {
    cx.set_global(ToolsMenu(entries));
    crate::keys::refresh_menus(cx);
}

/// Whether a log is being recorded: a marker can go into it.
#[derive(Default)]
struct Recording(bool);

impl Global for Recording {}

pub fn recording(cx: &App) -> bool {
    cx.try_global::<Recording>().is_some_and(|r| r.0)
}

/// The workspace says when a recording starts or stops.
pub fn set_recording(now: bool, cx: &mut App) {
    if recording(cx) != now {
        cx.set_global(Recording(now));
        crate::keys::refresh_menus(cx);
    }
}

/// A Tools entry's label key, by the tool's id (`libretune_core::tools_menu`).
fn tool_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "autotune" => "menu:tools.autotune",
        "slcan" => "menu:tools.canMonitor",
        "datalog" => "menu:tools.dataLogging",
        "datalog_viewer" => "menu:tools.datalogViewer",
        "output_channels" => "menu:tools.dataLink",
        "tooth_logger" => "menu:tools.toothLogger",
        "composite_logger" => "menu:tools.compositeLogger",
        "trigger_scope" => "menu:tools.triggerScope",
        "console" => "menu:tools.ecuConsole",
        "lua_editor" => "menu:tools.ecuLuaEditor",
        "firmware_update" => "menu:tools.updateFirmware",
        "enter_dfu" => "menu:tools.enterDfuMode",
        "table_compare" => "menu:tools.tableCompare",
        "tune_diff" => "menu:tools.tuneFileDiff",
        "dyno" => "menu:tools.dynoData",
        "math_channels" => "menu:tools.mathChannels",
        "afr_delay_test" => "menu:tools.afrDelayTest",
        "tps_calibration" => "menu:tools.tpsCalibration",
        "base_map" => "menu:tools.generateBaseMap",
        "plugins" => "menu:tools.plugins",
        "ai_assistant" => "menu:tools.aiAssistant",
        "check_updates" => "menu:tools.checkUpdates",
        _ => return None,
    })
}

fn tools(entries: &[Entry], lang: &str) -> Menu {
    // Before an INI loads: every tool, greyed out.
    let fallback;
    let entries = if entries.is_empty() {
        fallback = tools_menu::all()
            .into_iter()
            .map(|tool| Entry::Tool {
                tool,
                enabled: false,
            })
            .collect::<Vec<_>>();
        &fallback
    } else {
        entries
    };
    Menu::new(crate::i18n::tr(lang, "menu:tools.title")).items(entries.iter().map(|e| match e {
        Entry::Separator => MenuItem::separator(),
        Entry::Tool { tool, enabled } => {
            let label = tool_key(tool.id)
                .map_or_else(|| tool.label.to_string(), |k| crate::i18n::tr(lang, k));
            MenuItem::action(label, OpenTool { id: tool.id }).disabled(!enabled)
        }
    }))
}

actions!(
    libretune,
    [
        // App
        Quit,
        About,
        InstallUpdate,
        LaterUpdate,
        StartHere,
        TourWindow,
        OpenSettings,
        // macOS app menu
        HideApp,
        HideOthers,
        ShowAll,
        // File (M5 wires the project and tune commands). There is no Save:
        // every change is kept as it happens (PLAN.md, "Autosave and
        // history"); ⌘S adds a named checkpoint to the history instead.
        NewProject,
        OpenProject,
        ImportTsProject,
        CloseProject,
        SearchIniOnline,
        AddCheckpoint,
        ShowHistory,
        LoadTune,
        ExportTune,
        BurnTune,
        NewTab,
        CloseTab,
        ReopenClosedTab,
        // ECU (M5)
        Connect,
        Disconnect,
        // Logging (M6)
        ToggleLogging,
        AddMarker,
        /// Stop the recording (the timeline's Stop), asking for its name
        /// when Settings › Data logging says to.
        StopLogging,
        // View
        ToggleSidebar,
        ToggleAssistant,
        /// ⌘K: find anything (the command palette).
        CommandPalette,
        /// "/": the sidebar's search.
        SearchSidebar,
        SidebarOnLeft,
        SidebarOnRight,
        NextTab,
        PreviousTab,
        MoveTabLeft,
        MoveTabRight,
        // View › Panes (#424)
        SplitRight,
        SplitDown,
        FocusNextPane,
        FocusPreviousPane,
        MoveTabToNextPane,
        MoveTabToPreviousPane,
        MergePanes,
        // Window (#425)
        Minimize,
        Zoom,
        CloseWindow,
        BringAllToFront,
        ToggleFullScreen,
        TextLarger,
        TextSmaller,
        TextReset,
        ToggleCompact,
        AppearanceSystem,
        AppearanceNight,
        AppearanceDay,
        // Help (M8)
        UserManual,
        KeyboardShortcuts,
    ]
);

/// The action a shortcut runs, by its id in `libretune_core::hotkeys`.
/// `None` for shortcuts whose actions belong to a view (tables, from M2).
pub fn action_for(id: &str) -> Option<Box<dyn Action>> {
    Some(match id {
        "app.settings" => Box::new(OpenSettings),
        "app.new_project" => Box::new(NewProject),
        "app.load_tune" => Box::new(OpenProject),
        "app.checkpoint" => Box::new(AddCheckpoint),
        "app.export_tune" => Box::new(ExportTune),
        "app.burn" => Box::new(BurnTune),
        "app.connect" => Box::new(Connect),
        "app.disconnect" => Box::new(Disconnect),
        "app.quit" => Box::new(Quit),
        "view.search_sidebar" => Box::new(SearchSidebar),
        "view.command_palette" => Box::new(CommandPalette),
        "view.toggle_sidebar" => Box::new(ToggleSidebar),
        "view.toggle_assistant" => Box::new(ToggleAssistant),
        "view.text_larger" => Box::new(TextLarger),
        "view.text_smaller" => Box::new(TextSmaller),
        "view.text_reset" => Box::new(TextReset),
        "tabs.new" => Box::new(NewTab),
        "log.record" => Box::new(ToggleLogging),
        "log.marker" => Box::new(AddMarker),
        "tabs.close" => Box::new(CloseTab),
        "tabs.next" => Box::new(NextTab),
        "tabs.previous" => Box::new(PreviousTab),
        "tabs.reopen" => Box::new(ReopenClosedTab),
        "tabs.move_left" => Box::new(MoveTabLeft),
        "tabs.move_right" => Box::new(MoveTabRight),
        "tabs.go_last" => Box::new(ActivateTab { index: usize::MAX }),
        id if id.starts_with("tabs.go_") => Box::new(ActivateTab {
            index: id["tabs.go_".len()..]
                .parse::<usize>()
                .ok()?
                .checked_sub(1)?,
        }),
        "panes.split_right" => Box::new(SplitRight),
        "panes.split_down" => Box::new(SplitDown),
        "panes.focus_next" => Box::new(FocusNextPane),
        "panes.focus_previous" => Box::new(FocusPreviousPane),
        "panes.move_tab_next" => Box::new(MoveTabToNextPane),
        "panes.move_tab_previous" => Box::new(MoveTabToPreviousPane),
        "window.close" => Box::new(CloseWindow),
        "window.minimize" => Box::new(Minimize),
        _ => return None,
    })
}

/// Keys the operating system's conventions fix, not the user (they're not
/// on the Keyboard page): Hide, Hide Others and full screen on macOS,
/// F11 for full screen elsewhere.
pub fn system_bindings(os: OperatingSystem) -> Vec<KeyBinding> {
    if os == OperatingSystem::Mac {
        vec![
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
            KeyBinding::new("cmd-ctrl-f", ToggleFullScreen, None),
        ]
    } else {
        vec![KeyBinding::new("f11", ToggleFullScreen, None)]
    }
}

/// The app menus for `os`. macOS gets its app menu (About, Settings,
/// Services, Hide, Quit) and Window menu; Windows and Linux keep Settings
/// and Exit in File and About in Help, as their apps do.
pub fn menus(
    os: OperatingSystem,
    tool_entries: &[Entry],
    recording: bool,
    lang: &str,
) -> Vec<Menu> {
    let mac = os == OperatingSystem::Mac;
    let l = |key: &str| crate::i18n::tr(lang, key);
    let mut out = Vec::new();
    if mac {
        out.push(Menu::new("LibreTune").items([
            MenuItem::action(l("menu:help.about"), About),
            MenuItem::separator(),
            MenuItem::action(l("menu:file.settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu(l("menu:app.services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(l("menu:app.hide"), HideApp),
            MenuItem::action(l("menu:app.hideOthers"), HideOthers),
            MenuItem::action(l("menu:app.showAll"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(l("menu:app.quit"), Quit),
        ]));
    }
    let mut file = vec![
        MenuItem::action(l("menu:file.newProject"), NewProject),
        MenuItem::action(l("menu:file.openProject"), OpenProject),
        MenuItem::action(l("menu:file.importProject"), ImportTsProject),
        MenuItem::action(l("menu:file.closeProject"), CloseProject),
        MenuItem::separator(),
        MenuItem::action(l("menu:file.searchIniOnline"), SearchIniOnline),
        MenuItem::separator(),
        MenuItem::action(l("menu:file.addCheckpoint"), AddCheckpoint),
        MenuItem::action(l("menu:file.tuneHistory"), ShowHistory),
        MenuItem::separator(),
        MenuItem::action(l("menu:file.loadTune"), LoadTune),
        MenuItem::action(l("menu:file.exportTune"), ExportTune),
        MenuItem::separator(),
        MenuItem::action(l("menu:file.burnToEcu"), BurnTune),
        MenuItem::separator(),
        MenuItem::action(l("menu:file.newTab"), NewTab),
        MenuItem::action(l("menu:file.closeTab"), CloseTab),
        MenuItem::action(l("menu:file.reopenClosedTab"), ReopenClosedTab),
    ];
    if !mac {
        file.extend([
            MenuItem::separator(),
            MenuItem::action(l("menu:file.settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(l("menu:file.exit"), Quit),
        ]);
    }
    out.push(Menu::new(l("menu:file.title")).items(file));
    out.extend([
        Menu::new(l("menu:edit.title")).items([
            MenuItem::os_action(l("menu:edit.undo"), Undo, OsAction::Undo),
            MenuItem::os_action(l("menu:edit.redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(l("menu:edit.cut"), Cut, OsAction::Cut),
            MenuItem::os_action(l("menu:edit.copy"), Copy, OsAction::Copy),
            MenuItem::os_action(l("menu:edit.paste"), Paste, OsAction::Paste),
            MenuItem::os_action(l("menu:edit.selectAll"), SelectAll, OsAction::SelectAll),
        ]),
        Menu::new(l("menu:view.title")).items([
            MenuItem::action(l("menu:view.toggleSidebar"), ToggleSidebar),
            MenuItem::action(l("menu:view.toggleAssistant"), ToggleAssistant),
            MenuItem::action(l("menu:view.commandPalette"), CommandPalette),
            MenuItem::action(l("menu:view.searchSidebar"), SearchSidebar),
            MenuItem::action(l("menu:view.sidebarLeft"), SidebarOnLeft),
            MenuItem::action(l("menu:view.sidebarRight"), SidebarOnRight),
            MenuItem::separator(),
            MenuItem::action(l("menu:view.nextTab"), NextTab),
            MenuItem::action(l("menu:view.previousTab"), PreviousTab),
            MenuItem::action(l("menu:view.moveTabLeft"), MoveTabLeft),
            MenuItem::action(l("menu:view.moveTabRight"), MoveTabRight),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new(l("menu:view.panes")).items([
                MenuItem::action(l("menu:view.splitRight"), SplitRight),
                MenuItem::action(l("menu:view.splitDown"), SplitDown),
                MenuItem::separator(),
                MenuItem::action(l("menu:view.focusNextPane"), FocusNextPane),
                MenuItem::action(l("menu:view.focusPreviousPane"), FocusPreviousPane),
                MenuItem::action(l("menu:view.moveTabNextPane"), MoveTabToNextPane),
                MenuItem::action(l("menu:view.moveTabPreviousPane"), MoveTabToPreviousPane),
                MenuItem::separator(),
                MenuItem::action(l("menu:view.mergePanes"), MergePanes),
            ])),
            MenuItem::separator(),
            MenuItem::action(l("menu:view.textLarger"), TextLarger),
            MenuItem::action(l("menu:view.textSmaller"), TextSmaller),
            MenuItem::action(l("menu:view.textReset"), TextReset),
            MenuItem::action(l("menu:view.compact"), ToggleCompact),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new(l("menu:view.appearance")).items([
                MenuItem::action(l("menu:view.followSystem"), AppearanceSystem),
                MenuItem::action(l("menu:view.night"), AppearanceNight),
                MenuItem::action(l("menu:view.day"), AppearanceDay),
            ])),
            MenuItem::separator(),
            MenuItem::action(l("menu:view.fullScreen"), ToggleFullScreen),
        ]),
        tools(tool_entries, lang),
        Menu::new(l("menu:ecu.title")).items([
            MenuItem::action(l("menu:ecu.connect"), Connect),
            MenuItem::action(l("menu:ecu.disconnect"), Disconnect),
            MenuItem::separator(),
            MenuItem::action(l("menu:ecu.toggleLogging"), ToggleLogging),
            MenuItem::action(l("menu:ecu.addMarker"), AddMarker).disabled(!recording),
        ]),
    ]);
    if mac {
        out.push(Menu::new(l("menu:window.title")).items([
            MenuItem::action(l("menu:window.minimize"), Minimize),
            MenuItem::action(l("menu:window.zoom"), Zoom),
            MenuItem::separator(),
            MenuItem::action(l("menu:window.closeWindow"), CloseWindow),
            MenuItem::separator(),
            MenuItem::action(l("menu:window.bringAllToFront"), BringAllToFront),
        ]));
    }
    let mut help = vec![
        MenuItem::action(l("menu:help.startHere"), StartHere),
        MenuItem::action(l("menu:help.tour"), TourWindow),
        MenuItem::action(l("menu:help.userManual"), UserManual),
        MenuItem::action(l("menu:help.keyboardShortcuts"), KeyboardShortcuts),
    ];
    if !mac {
        help.extend([
            MenuItem::separator(),
            MenuItem::action(l("menu:help.about"), About),
        ]);
    }
    out.push(Menu::new(l("menu:help.title")).items(help));
    out
}

#[cfg(test)]
mod tests {
    use super::{action_for, menus, tool_key};
    use gpui_kit::{Keystroke, OperatingSystem};
    use libretune_core::hotkeys::{Scope, SHORTCUTS};

    #[test]
    fn every_tool_has_a_translated_label_that_matches_in_english() {
        for tool in libretune_core::tools_menu::all() {
            let key = tool_key(tool.id).unwrap_or_else(|| panic!("{} has no label key", tool.id));
            assert_eq!(crate::i18n::tr("en", key), tool.label, "{}", tool.id);
        }
    }

    #[test]
    fn no_default_shortcut_takes_a_system_key() {
        // ⌘H, ⌥⌘H, ⌃⌘F on macOS and F11 elsewhere (system_bindings).
        let system = ["secondary-h", "secondary-alt-h", "secondary-ctrl-f", "f11"];
        for s in SHORTCUTS {
            for keys in s.defaults {
                assert!(!system.contains(keys), "{} takes {keys}", s.id);
            }
        }
    }

    #[test]
    fn every_app_shortcut_has_an_action_and_keys_gpui_reads() {
        for s in SHORTCUTS {
            assert_eq!(
                action_for(s.id).is_some(),
                s.scope == Scope::App,
                "{} has an action exactly when it works app-wide",
                s.id
            );
            for keys in s.defaults {
                for os in [OperatingSystem::Mac, OperatingSystem::Linux] {
                    for stroke in keys.split_whitespace() {
                        assert!(Keystroke::parse_with_os(stroke, os).is_ok(), "{keys:?}");
                    }
                }
            }
        }
        for os in [OperatingSystem::Mac, OperatingSystem::Linux] {
            assert!(menus(os, &[], false, "en")
                .iter()
                .all(|m| !m.items.is_empty()));
        }
        let marker_off = |recording| {
            let menus = menus(OperatingSystem::Mac, &[], recording, "en");
            let ecu = menus.iter().find(|m| m.name == "ECU").unwrap();
            let last = ecu.items.last().unwrap();
            matches!(last, gpui_kit::MenuItem::Action { disabled, .. } if *disabled)
        };
        assert!(marker_off(false), "nothing to put a marker in");
        assert!(!marker_off(true));
        let names = |os| {
            menus(os, &[], false, "en")
                .iter()
                .map(|m| m.name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(OperatingSystem::Mac),
            [
                "LibreTune",
                "File",
                "Edit",
                "View",
                "Tools",
                "ECU",
                "Window",
                "Help"
            ]
        );
        assert_eq!(
            names(OperatingSystem::Linux),
            ["File", "Edit", "View", "Tools", "ECU", "Help"]
        );
    }
}
