//! Every keyboard shortcut LibreTune has, its default keys, and the user's
//! own keys for it (Settings › Keyboard).
//!
//! Keys are written as GPUI does: modifiers then the key, joined by `-`
//! (`secondary-shift-s`, `ctrl-tab`, `alt--`, `/`). `secondary` is ⌘ on
//! macOS and Ctrl elsewhere, so one string serves every platform.
//!
//! The user's keys are kept as `id → keys` (the backend's
//! `hotkey_bindings`). A custom binding replaces all of a shortcut's default
//! keys; an empty one leaves it without keys.

use std::collections::{BTreeMap, HashMap};

/// Where a shortcut works. Keys only clash within one scope: a table's own
/// `/` (interpolate) wins inside the table over the app's `/` (search).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Anywhere in the window.
    App,
    /// In a table or curve editor.
    Table,
}

/// How the Keyboard page groups shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    General,
    View,
    TabsAndPanes,
    TableEditing,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::General,
        Group::View,
        Group::TabsAndPanes,
        Group::TableEditing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::View => "View",
            Group::TabsAndPanes => "Tabs and panes",
            Group::TableEditing => "Table editing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    /// Stable id, the key it is saved under.
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub scope: Scope,
    pub defaults: &'static [&'static str],
    /// The milestone that brings what this shortcut does, while it's still
    /// to come ("in M2"); its keys can be set already.
    pub arrives: Option<&'static str>,
}

const fn s(
    id: &'static str,
    label: &'static str,
    group: Group,
    scope: Scope,
    defaults: &'static [&'static str],
    arrives: Option<&'static str>,
) -> Shortcut {
    Shortcut {
        id,
        label,
        group,
        scope,
        defaults,
        arrives,
    }
}

use Group as G;
use Scope as S;

#[cfg(target_os = "macos")]
const TOGGLE_SIDEBAR: &[&str] = &["secondary-\\", "ctrl-cmd-s"];
#[cfg(not(target_os = "macos"))]
const TOGGLE_SIDEBAR: &[&str] = &["secondary-\\"];

// Chrome's tab keys: ⌥⌘→ / ⌘} on macOS, Ctrl+PgDn elsewhere, Ctrl+Tab
// everywhere.
#[cfg(target_os = "macos")]
const NEXT_TAB: &[&str] = &["ctrl-tab", "cmd-alt-right", "cmd-}"];
#[cfg(not(target_os = "macos"))]
const NEXT_TAB: &[&str] = &["ctrl-tab", "ctrl-pagedown"];
#[cfg(target_os = "macos")]
const PREVIOUS_TAB: &[&str] = &["ctrl-shift-tab", "cmd-alt-left", "cmd-{"];
#[cfg(not(target_os = "macos"))]
const PREVIOUS_TAB: &[&str] = &["ctrl-shift-tab", "ctrl-pageup"];

/// Every shortcut, in the order the Keyboard page lists them.
pub const SHORTCUTS: &[Shortcut] = &[
    s(
        "app.settings",
        "Settings",
        G::General,
        S::App,
        &["secondary-,"],
        None,
    ),
    s(
        "app.new_project",
        "New project / connect ECU",
        G::General,
        S::App,
        &["secondary-n"],
        None,
    ),
    s(
        "app.load_tune",
        "Load tune",
        G::General,
        S::App,
        &["secondary-o"],
        None,
    ),
    s(
        "app.checkpoint",
        "Add a checkpoint",
        G::General,
        S::App,
        &["secondary-s"],
        None,
    ),
    s(
        "app.export_tune",
        "Export tune",
        G::General,
        S::App,
        &["secondary-shift-s"],
        None,
    ),
    s(
        "app.burn",
        "Burn to ECU",
        G::General,
        S::App,
        &["secondary-b"],
        None,
    ),
    s(
        "app.connect",
        "Connect",
        G::General,
        S::App,
        &["secondary-shift-c"],
        None,
    ),
    s(
        "app.disconnect",
        "Disconnect",
        G::General,
        S::App,
        &["secondary-shift-d"],
        None,
    ),
    s(
        "app.quit",
        "Quit LibreTune",
        G::General,
        S::App,
        &["secondary-q"],
        None,
    ),
    s(
        "view.command_palette",
        "Find anything (fields, tables, channels, commands)",
        G::View,
        S::App,
        &["secondary-k", "secondary-p"],
        None,
    ),
    s(
        "view.search_sidebar",
        "Search the sidebar",
        G::View,
        S::App,
        &["/"],
        None,
    ),
    s(
        "view.toggle_sidebar",
        "Show or hide the sidebar",
        G::View,
        S::App,
        TOGGLE_SIDEBAR,
        None,
    ),
    s(
        "view.toggle_assistant",
        "Show or hide the AI assistant",
        G::View,
        S::App,
        &["secondary-i"],
        None,
    ),
    s(
        "view.text_larger",
        "Larger text",
        G::View,
        S::App,
        &["secondary-=", "secondary-shift-="],
        None,
    ),
    s(
        "view.text_smaller",
        "Smaller text",
        G::View,
        S::App,
        &["secondary--"],
        None,
    ),
    s(
        "view.text_reset",
        "Default text size",
        G::View,
        S::App,
        &["secondary-0"],
        None,
    ),
    s(
        "log.record",
        "Start or stop logging",
        G::General,
        S::App,
        &["secondary-l"],
        None,
    ),
    s(
        "log.marker",
        "Add a marker to the log",
        G::General,
        S::App,
        &["space"],
        None,
    ),
    s(
        "alerts.mute",
        "Mute the sound alerts that are on",
        G::General,
        S::App,
        &["m"],
        None,
    ),
    s(
        "tabs.new",
        "New tab",
        G::TabsAndPanes,
        S::App,
        &["secondary-t"],
        None,
    ),
    s(
        "tabs.close",
        "Close tab",
        G::TabsAndPanes,
        S::App,
        &["secondary-w"],
        None,
    ),
    s(
        "tabs.reopen",
        "Reopen closed tab",
        G::TabsAndPanes,
        S::App,
        &["secondary-shift-t"],
        None,
    ),
    s(
        "tabs.next",
        "Next tab",
        G::TabsAndPanes,
        S::App,
        NEXT_TAB,
        None,
    ),
    s(
        "tabs.previous",
        "Previous tab",
        G::TabsAndPanes,
        S::App,
        PREVIOUS_TAB,
        None,
    ),
    s(
        "tabs.move_left",
        "Move tab left",
        G::TabsAndPanes,
        S::App,
        &["ctrl-shift-pageup"],
        None,
    ),
    s(
        "tabs.move_right",
        "Move tab right",
        G::TabsAndPanes,
        S::App,
        &["ctrl-shift-pagedown"],
        None,
    ),
    s(
        "tabs.go_1",
        "Tab 1",
        G::TabsAndPanes,
        S::App,
        &["secondary-1"],
        None,
    ),
    s(
        "tabs.go_2",
        "Tab 2",
        G::TabsAndPanes,
        S::App,
        &["secondary-2"],
        None,
    ),
    s(
        "tabs.go_3",
        "Tab 3",
        G::TabsAndPanes,
        S::App,
        &["secondary-3"],
        None,
    ),
    s(
        "tabs.go_4",
        "Tab 4",
        G::TabsAndPanes,
        S::App,
        &["secondary-4"],
        None,
    ),
    s(
        "tabs.go_5",
        "Tab 5",
        G::TabsAndPanes,
        S::App,
        &["secondary-5"],
        None,
    ),
    s(
        "tabs.go_6",
        "Tab 6",
        G::TabsAndPanes,
        S::App,
        &["secondary-6"],
        None,
    ),
    s(
        "tabs.go_7",
        "Tab 7",
        G::TabsAndPanes,
        S::App,
        &["secondary-7"],
        None,
    ),
    s(
        "tabs.go_8",
        "Tab 8",
        G::TabsAndPanes,
        S::App,
        &["secondary-8"],
        None,
    ),
    s(
        "tabs.go_last",
        "Last tab",
        G::TabsAndPanes,
        S::App,
        &["secondary-9"],
        None,
    ),
    s(
        "panes.split_right",
        "Split right",
        G::TabsAndPanes,
        S::App,
        &["secondary-alt-\\"],
        None,
    ),
    s(
        "panes.split_down",
        "Split down",
        G::TabsAndPanes,
        S::App,
        &["secondary-alt--"],
        None,
    ),
    s(
        "panes.focus_next",
        "Next pane",
        G::TabsAndPanes,
        S::App,
        &["ctrl-alt-right"],
        None,
    ),
    s(
        "panes.focus_previous",
        "Previous pane",
        G::TabsAndPanes,
        S::App,
        &["ctrl-alt-left"],
        None,
    ),
    s(
        "panes.move_tab_next",
        "Move tab to the next pane",
        G::TabsAndPanes,
        S::App,
        &["secondary-alt-shift-right"],
        None,
    ),
    s(
        "panes.move_tab_previous",
        "Move tab to the previous pane",
        G::TabsAndPanes,
        S::App,
        &["secondary-alt-shift-left"],
        None,
    ),
    s(
        "window.close",
        "Close window",
        G::TabsAndPanes,
        S::App,
        &["secondary-shift-w"],
        None,
    ),
    s(
        "window.minimize",
        "Minimize",
        G::TabsAndPanes,
        S::App,
        &["secondary-m"],
        None,
    ),
    s(
        "table.undo",
        "Undo",
        G::TableEditing,
        S::Table,
        &["secondary-z"],
        None,
    ),
    s(
        "table.redo",
        "Redo",
        G::TableEditing,
        S::Table,
        &["secondary-shift-z"],
        None,
    ),
    s(
        "table.set_equal",
        "Set Equal",
        G::TableEditing,
        S::Table,
        &["="],
        None,
    ),
    s(
        "table.increase",
        "Increase selected cells",
        G::TableEditing,
        S::Table,
        &[">", "."],
        None,
    ),
    s(
        "table.decrease",
        "Decrease selected cells",
        G::TableEditing,
        S::Table,
        &["<", ","],
        None,
    ),
    s(
        "table.scale",
        "Multiply selected cells",
        G::TableEditing,
        S::Table,
        &["*"],
        None,
    ),
    s(
        "table.interpolate",
        "Interpolate between corners",
        G::TableEditing,
        S::Table,
        &["/"],
        None,
    ),
    s(
        "table.interpolate_h",
        "Interpolate across rows",
        G::TableEditing,
        S::Table,
        &["h"],
        None,
    ),
    s(
        "table.interpolate_v",
        "Interpolate down columns",
        G::TableEditing,
        S::Table,
        &["v"],
        None,
    ),
    s(
        "table.smooth",
        "Smooth",
        G::TableEditing,
        S::Table,
        &["s"],
        None,
    ),
    s(
        "table.follow",
        "Follow the live position",
        G::TableEditing,
        S::Table,
        &["f"],
        None,
    ),
    s(
        "table.jump_to_live",
        "Jump to the live position",
        G::TableEditing,
        S::Table,
        &["g"],
        None,
    ),
    s(
        "table.copy",
        "Copy cells",
        G::TableEditing,
        S::Table,
        &["secondary-c"],
        None,
    ),
    s(
        "table.paste",
        "Paste cells",
        G::TableEditing,
        S::Table,
        &["secondary-v"],
        None,
    ),
];

pub fn find(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

/// The keys `shortcut` answers to: the user's own if set (none, when set
/// empty), else its defaults.
pub fn keys(shortcut: &Shortcut, custom: &HashMap<String, String>) -> Vec<String> {
    match custom.get(shortcut.id) {
        Some(k) if k.trim().is_empty() => Vec::new(),
        Some(k) => vec![k.trim().to_string()],
        None => shortcut.defaults.iter().map(|k| k.to_string()).collect(),
    }
}

/// Whether the user changed `shortcut`'s keys.
pub fn is_changed(shortcut: &Shortcut, custom: &HashMap<String, String>) -> bool {
    keys(shortcut, custom)
        != shortcut
            .defaults
            .iter()
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
}

/// `custom` without entries for unknown shortcuts or ones set back to their
/// defaults: what is worth saving (and exporting).
pub fn changes(custom: &HashMap<String, String>) -> BTreeMap<String, String> {
    SHORTCUTS
        .iter()
        .filter(|s| is_changed(s, custom))
        .filter_map(|s| {
            custom
                .get(s.id)
                .map(|k| (s.id.to_string(), k.trim().to_string()))
        })
        .collect()
}

/// Two or more shortcuts on the same keys in the same scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The keys as one of the shortcuts writes them.
    pub keys: String,
    pub ids: Vec<&'static str>,
}

/// Every clash among the shortcuts' keys.
pub fn conflicts(custom: &HashMap<String, String>) -> Vec<Conflict> {
    let mut seen: BTreeMap<(Scope, String), Conflict> = BTreeMap::new();
    for shortcut in SHORTCUTS {
        for k in keys(shortcut, custom) {
            let entry = seen
                .entry((shortcut.scope, normalize(&k)))
                .or_insert_with(|| Conflict {
                    keys: k.clone(),
                    ids: Vec::new(),
                });
            if !entry.ids.contains(&shortcut.id) {
                entry.ids.push(shortcut.id);
            }
        }
    }
    seen.into_values().filter(|c| c.ids.len() > 1).collect()
}

/// The shortcuts other than `id` (in its scope) that already use `keys`.
pub fn taken_by(id: &str, keys_: &str, custom: &HashMap<String, String>) -> Vec<&'static Shortcut> {
    let Some(me) = find(id) else {
        return Vec::new();
    };
    let wanted = normalize(keys_);
    SHORTCUTS
        .iter()
        .filter(|s| s.id != id && s.scope == me.scope)
        .filter(|s| keys(s, custom).iter().any(|k| normalize(k) == wanted))
        .collect()
}

/// Whether `keys` has a modifier (a bare "/" or "s" has none).
pub fn has_modifier(keys_: &str) -> bool {
    normalize(keys_).len() > 1
        && MODIFIERS
            .iter()
            .any(|m| normalize(keys_).starts_with(&format!("{m}-")))
}

const MODIFIERS: [&str; 5] = ["ctrl", "alt", "shift", "cmd", "fn"];

/// One spelling per key combination, for comparing: modifiers in a fixed
/// order, `secondary` resolved for this platform, case ignored.
pub fn normalize(keys_: &str) -> String {
    let mut rest = keys_.trim().to_lowercase();
    let mut mods: Vec<&str> = Vec::new();
    loop {
        let found = [
            "ctrl",
            "control",
            "alt",
            "option",
            "shift",
            "cmd",
            "command",
            "super",
            "win",
            "secondary",
            "fn",
        ]
        .into_iter()
        .find(|m| {
            rest.len() > m.len() + 1 && rest.starts_with(m) && rest[m.len()..].starts_with('-')
        });
        let Some(m) = found else { break };
        rest = rest[m.len() + 1..].to_string();
        mods.push(match m {
            "control" => "ctrl",
            "option" => "alt",
            "command" | "super" | "win" => "cmd",
            "secondary" if cfg!(target_os = "macos") => "cmd",
            "secondary" => "ctrl",
            other => other,
        });
    }
    let mut out: Vec<&str> = MODIFIERS.into_iter().filter(|m| mods.contains(m)).collect();
    out.push(&rest);
    out.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn ids_are_unique_and_the_defaults_do_not_clash() {
        let mut ids: Vec<_> = SHORTCUTS.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SHORTCUTS.len());
        assert_eq!(conflicts(&HashMap::new()), vec![]);
    }

    #[test]
    fn normalizing_orders_modifiers_and_resolves_secondary() {
        assert_eq!(normalize("Shift-Ctrl-S"), "ctrl-shift-s");
        assert_eq!(normalize("alt--"), "alt--");
        assert_eq!(normalize("secondary-alt--"), normalize("alt-secondary--"));
        assert_eq!(normalize("/"), "/");
        assert!(has_modifier("alt--") && has_modifier("secondary-k"));
        assert!(!has_modifier("/") && !has_modifier("-") && !has_modifier("shift"));
        let primary = if cfg!(target_os = "macos") {
            "cmd-b"
        } else {
            "ctrl-b"
        };
        assert_eq!(normalize("secondary-b"), primary);
    }

    #[test]
    fn a_custom_binding_replaces_the_defaults_and_empty_unbinds() {
        let search = find("view.search_sidebar").unwrap();
        assert_eq!(keys(search, &HashMap::new()), ["/"]);
        let c = custom(&[("view.search_sidebar", "secondary-p"), ("app.quit", "")]);
        assert_eq!(keys(search, &c), ["secondary-p"]);
        assert!(keys(find("app.quit").unwrap(), &c).is_empty());
        assert!(is_changed(search, &c));
        assert!(!is_changed(find("app.burn").unwrap(), &c));
    }

    #[test]
    fn clashes_are_found_within_a_scope_only() {
        // ⌘B for Settings too: a clash with Burn.
        let c = custom(&[("app.settings", "secondary-b")]);
        let found = conflicts(&c);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ids, ["app.settings", "app.burn"]);
        assert_eq!(
            taken_by("app.settings", "SECONDARY-B", &c)
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            ["app.burn"]
        );
        // "/" searches the sidebar and interpolates in a table: no clash.
        assert!(taken_by("table.interpolate", "/", &HashMap::new()).is_empty());
    }

    #[test]
    fn only_real_changes_are_kept() {
        let c = custom(&[
            ("app.burn", "secondary-b"),
            ("app.quit", "secondary-shift-q"),
            ("no.such", "x"),
        ]);
        assert_eq!(
            changes(&c),
            BTreeMap::from([("app.quit".to_string(), "secondary-shift-q".to_string())])
        );
    }
}
