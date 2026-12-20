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

fn tools(entries: &[Entry]) -> Menu {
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
    Menu::new("Tools").items(entries.iter().map(|e| match e {
        Entry::Separator => MenuItem::separator(),
        Entry::Tool { tool, enabled } => {
            MenuItem::action(tool.label, OpenTool { id: tool.id }).disabled(!enabled)
        }
    }))
}

actions!(
    libretune,
    [
        // App
        Quit,
        About,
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
        /// ⌘K or "/": the sidebar's search, until M9's command palette.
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
pub fn menus(os: OperatingSystem, tool_entries: &[Entry]) -> Vec<Menu> {
    let mac = os == OperatingSystem::Mac;
    let mut out = Vec::new();
    if mac {
        out.push(Menu::new("LibreTune").items([
            MenuItem::action("About LibreTune", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide LibreTune", HideApp),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit LibreTune", Quit),
        ]));
    }
    let mut file = vec![
        MenuItem::action("New Project…", NewProject),
        MenuItem::action("Open Project…", OpenProject),
        MenuItem::action("Import TS Project…", ImportTsProject),
        MenuItem::action("Close Project", CloseProject),
        MenuItem::separator(),
        MenuItem::action("Search for INI Online…", SearchIniOnline),
        MenuItem::separator(),
        MenuItem::action("Add Checkpoint…", AddCheckpoint),
        MenuItem::action("History…", ShowHistory),
        MenuItem::separator(),
        MenuItem::action("Load Tune…", LoadTune),
        MenuItem::action("Export Tune…", ExportTune),
        MenuItem::separator(),
        MenuItem::action("Burn to ECU", BurnTune),
        MenuItem::separator(),
        MenuItem::action("New Tab", NewTab),
        MenuItem::action("Close Tab", CloseTab),
        MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
    ];
    if !mac {
        file.extend([
            MenuItem::separator(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Exit", Quit),
        ]);
    }
    out.push(Menu::new("File").items(file));
    out.extend([
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Show/Hide Sidebar", ToggleSidebar),
            MenuItem::action("Show/Hide AI Assistant", ToggleAssistant),
            MenuItem::action("Search the Sidebar", SearchSidebar),
            MenuItem::action("Sidebar on the Left", SidebarOnLeft),
            MenuItem::action("Sidebar on the Right", SidebarOnRight),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::action("Move Tab Left", MoveTabLeft),
            MenuItem::action("Move Tab Right", MoveTabRight),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Panes").items([
                MenuItem::action("Split Right", SplitRight),
                MenuItem::action("Split Down", SplitDown),
                MenuItem::separator(),
                MenuItem::action("Focus Next Pane", FocusNextPane),
                MenuItem::action("Focus Previous Pane", FocusPreviousPane),
                MenuItem::action("Move Tab to Next Pane", MoveTabToNextPane),
                MenuItem::action("Move Tab to Previous Pane", MoveTabToPreviousPane),
                MenuItem::separator(),
                MenuItem::action("Merge All Panes", MergePanes),
            ])),
            MenuItem::separator(),
            MenuItem::action("Bigger Text", TextLarger),
            MenuItem::action("Smaller Text", TextSmaller),
            MenuItem::action("Default Text Size", TextReset),
            MenuItem::action("Compact Layout", ToggleCompact),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Appearance").items([
                MenuItem::action("Follow System", AppearanceSystem),
                MenuItem::action("Night", AppearanceNight),
                MenuItem::action("Day", AppearanceDay),
            ])),
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", ToggleFullScreen),
        ]),
        tools(tool_entries),
        Menu::new("ECU").items([
            MenuItem::action("Connect…", Connect),
            MenuItem::action("Disconnect", Disconnect),
            MenuItem::separator(),
            MenuItem::action("Start/Stop Logging", ToggleLogging),
            MenuItem::action("Add Marker", AddMarker),
        ]),
    ]);
    if mac {
        out.push(Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
            MenuItem::separator(),
            MenuItem::action("Bring All to Front", BringAllToFront),
        ]));
    }
    let mut help = vec![MenuItem::action("User Manual", UserManual)];
    if !mac {
        help.extend([
            MenuItem::separator(),
            MenuItem::action("About LibreTune", About),
        ]);
    }
    out.push(Menu::new("Help").items(help));
    out
}

#[cfg(test)]
mod tests {
    use super::{action_for, menus};
    use gpui_kit::{Keystroke, OperatingSystem};
    use libretune_core::hotkeys::{Scope, SHORTCUTS};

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
            assert!(menus(os, &[]).iter().all(|m| !m.items.is_empty()));
        }
        let names = |os| {
            menus(os, &[])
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
