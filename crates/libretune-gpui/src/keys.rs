//! The app's keyboard shortcuts as the user set them (Settings › Keyboard),
//! bound into GPUI's keymap. The catalogue, defaults and clash rules are in
//! core (`libretune_core::hotkeys`); the user's keys are the backend's
//! `hotkey_bindings` setting.
//!
//! GPUI's keymap can't drop single bindings, and clearing it would drop
//! gpui-kit's own (text boxes, lists). So a change appends: an `Unbind` for
//! each key a shortcut no longer has, then its current keys. Later bindings
//! win, so the keymap always says what the settings say.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::{
    App, Entity, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, OperatingSystem,
    SharedString, Unbind, WeakEntity,
};
use libretune_core::hotkeys::{self, Scope, Shortcut, SHORTCUTS};

use crate::app_menus::{action_for, menus, ToolsMenu};
use crate::bridge::BackendHandle;

pub struct Keys {
    custom: HashMap<String, String>,
    /// Every key ever bound to each shortcut this run, to unbind the ones
    /// it no longer has.
    bound: HashMap<&'static str, BTreeSet<String>>,
    backend: BackendHandle,
}

impl Global for Keys {}

/// Bind the shortcuts with the user's `custom` keys. Called once at start.
pub fn install(custom: HashMap<String, String>, backend: BackendHandle, cx: &mut App) {
    cx.set_global(Keys {
        custom,
        bound: HashMap::new(),
        backend,
    });
    // First, so a user's own key for one of these wins.
    cx.bind_keys(crate::app_menus::system_bindings(cx.platform_info().os));
    apply(cx);
}

/// The user's keys, `id → keys` ("" for none).
pub fn custom(cx: &App) -> HashMap<String, String> {
    cx.try_global::<Keys>()
        .map(|k| k.custom.clone())
        .unwrap_or_default()
}

/// Give `id` the keys `keys` (`Some("")` for none), or its defaults again
/// (`None`). Applies at once and saves.
pub fn set(id: &str, keys: Option<String>, cx: &mut App) {
    edit(cx, |custom| match keys {
        Some(k) => {
            custom.insert(id.to_string(), k);
        }
        None => {
            custom.remove(id);
        }
    });
}

/// Give `id` the keys `keys`, taking them from the shortcuts that had them:
/// each keeps its other keys, or is left without.
pub fn take(id: &str, keys: String, cx: &mut App) {
    edit(cx, |custom| {
        for other in hotkeys::taken_by(id, &keys, custom) {
            let wanted = hotkeys::normalize(&keys);
            let rest: Vec<String> = hotkeys::keys(other, custom)
                .into_iter()
                .filter(|k| hotkeys::normalize(k) != wanted)
                .collect();
            // A shortcut holds one custom key; keep the first left.
            custom.insert(
                other.id.to_string(),
                rest.into_iter().next().unwrap_or_default(),
            );
        }
        custom.insert(id.to_string(), keys);
    });
}

/// Every shortcut back to its defaults.
pub fn reset_all(cx: &mut App) {
    edit(cx, HashMap::clear);
}

fn edit(cx: &mut App, change: impl FnOnce(&mut HashMap<String, String>)) {
    let Some(keys) = cx.try_global::<Keys>() else {
        return;
    };
    let mut custom = keys.custom.clone();
    change(&mut custom);
    // Keep only real changes, so a shortcut set back by hand is default
    // again (and follows a changed default later).
    let custom: HashMap<String, String> = hotkeys::changes(&custom).into_iter().collect();
    let backend = keys.backend.clone();
    cx.global_mut::<Keys>().custom = custom.clone();
    apply(cx);
    let saving = backend.run(move |b| async move { b.save_hotkey_bindings(custom) });
    cx.spawn(async move |_| {
        if let Err(e) = saving.await {
            eprintln!("could not save the shortcuts: {e}");
        }
    })
    .detach();
}

fn apply(cx: &mut App) {
    let Some(keys) = cx.try_global::<Keys>() else {
        return;
    };
    let custom = keys.custom.clone();
    let mut bound = keys.bound.clone();
    // A key with no modifier ("/", Space) would fire while typing: only
    // outside text boxes. A focused log timeline has its own (Space plays
    // it, or marks the recording it shows).
    let not_typing = KeyBindingContextPredicate::parse("Workspace && !Input && !LogTimeline")
        .ok()
        .map(Rc::new);
    let mut out = Vec::new();
    for shortcut in SHORTCUTS.iter().filter(|s| s.scope == Scope::App) {
        let Some(name) = action_for(shortcut.id).map(|a| a.name()) else {
            continue;
        };
        let now = hotkeys::keys(shortcut, &custom);
        let ever = bound.entry(shortcut.id).or_default();
        let context = |k: &str| {
            (!hotkeys::has_modifier(k))
                .then(|| not_typing.clone())
                .flatten()
        };
        for old in ever.iter().filter(|k| !now.contains(k)) {
            let unbind = Box::new(Unbind(name.into()));
            match KeyBinding::load(old, unbind, context(old), false, None, cx) {
                Ok(b) => out.push(b),
                Err(e) => eprintln!("can't unbind {old:?}: {e}"),
            }
        }
        for k in &now {
            let Some(action) = action_for(shortcut.id) else {
                continue;
            };
            match KeyBinding::load(k, action, context(k), false, None, cx) {
                Ok(b) => {
                    out.push(b);
                    ever.insert(k.clone());
                }
                Err(e) => eprintln!("can't bind {k:?} for {}: {e}", shortcut.id),
            }
        }
    }
    cx.global_mut::<Keys>().bound = bound;
    cx.bind_keys(out);
    // The menus show each command's shortcut: rebuild them.
    refresh_menus(cx);
}

/// Whether File, Edit… are in the title bar: everywhere but on macOS, which
/// has them at the top of the screen. LIBRETUNE_DEBUG_MENUS=1 puts them there
/// on macOS too (debug builds), to check the bar as Windows and Linux have it.
fn menus_in_window() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("LIBRETUNE_DEBUG_MENUS").is_some() {
        return true;
    }
    cfg!(not(target_os = "macos"))
}

/// The menu bar drawn in the main window, to refresh with the menus.
struct InWindow(WeakEntity<AppMenuBar>);

impl Global for InWindow {}

/// The menu bar for the main window's title bar, if it goes there.
pub fn menu_bar(cx: &mut App) -> Option<Entity<AppMenuBar>> {
    menus_in_window().then(|| {
        let bar = AppMenuBar::new(cx);
        cx.set_global(InWindow(bar.downgrade()));
        bar
    })
}

/// Rebuild the app menus: after keys change, or the Tools menu does.
pub fn refresh_menus(cx: &mut App) {
    let os = cx.platform_info().os;
    let tools = cx
        .try_global::<ToolsMenu>()
        .map(|t| t.0.clone())
        .unwrap_or_default();
    let lang = crate::i18n::language(cx);
    let recording = crate::app_menus::recording(cx);
    cx.set_menus(menus(os, &tools, recording, lang));
    if !menus_in_window() {
        return;
    }
    gpui_kit::component::GlobalState::global_mut(cx).set_app_menus(
        menus(os, &tools, recording, lang)
            .into_iter()
            .map(|m| m.owned())
            .collect(),
    );
    // The bar keeps its own copy of the menus. Deferred: one of its own
    // items may be what changed them.
    cx.defer(|cx| {
        if let Some(bar) = cx.try_global::<InWindow>().and_then(|w| w.0.upgrade()) {
            bar.update(cx, |bar, cx| bar.reload(cx));
        }
    });
}

/// The shortcuts' keys as they are now (the user's own, else the
/// defaults), read once for a view's tooltips and menu rows.
pub struct Shown {
    custom: HashMap<String, String>,
    os: OperatingSystem,
}

impl Shown {
    pub fn now(cx: &App) -> Self {
        Self {
            custom: custom(cx),
            os: cx.platform_info().os,
        }
    }

    /// Shortcut `id`'s keys, as this platform shows them.
    fn all(&self, id: &str) -> Vec<String> {
        hotkeys::find(id)
            .map(|s| hotkeys::keys(s, &self.custom))
            .unwrap_or_default()
            .iter()
            .map(|k| display(k, self.os))
            .collect()
    }

    /// Shortcut `id`'s first key, for a menu row's key column.
    pub fn first(&self, id: &str) -> Option<String> {
        self.all(id).into_iter().next()
    }

    /// A tooltip that names a shortcut's keys: "Close (⌘W)", "Show or hide
    /// the sidebar (⌘\\ or ⌃⌘S)"; just the label when it has none.
    pub fn tip(&self, label: &str, id: &str) -> SharedString {
        tip_text(label, &self.all(id)).into()
    }
}

/// [`Shown::tip`], for one tooltip.
pub fn tip(label: &str, id: &str, cx: &App) -> SharedString {
    Shown::now(cx).tip(label, id)
}

fn tip_text(label: &str, keys: &[String]) -> String {
    if keys.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({})", keys.join(" or "))
    }
}

/// Keys as this platform shows them: "⇧⌘S" on macOS, "Ctrl+Shift+S"
/// elsewhere.
pub fn display(keys: &str, os: OperatingSystem) -> String {
    let plus = if os == OperatingSystem::Mac { "" } else { "+" };
    caps(keys, os)
        .iter()
        .map(|stroke| stroke.join(plus))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Keys as keycaps, one list per keystroke: `["⌘", "⇧", "S"]` on macOS,
/// `["Ctrl", "Shift", "S"]` elsewhere.
pub fn caps(keys: &str, os: OperatingSystem) -> Vec<Vec<String>> {
    let mac = os == OperatingSystem::Mac;
    keys.split_whitespace()
        .map(|stroke| {
            let Ok(k) = Keystroke::parse_with_os(stroke, os) else {
                return vec![stroke.to_string()];
            };
            let m = &k.modifiers;
            let mut caps: Vec<String> = [
                (m.control, "⌃", "Ctrl"),
                (m.alt, "⌥", "Alt"),
                (m.shift, "⇧", "Shift"),
                (m.platform, "⌘", "Super"),
                (m.function, "fn", "Fn"),
            ]
            .into_iter()
            .filter(|(on, ..)| *on)
            .map(|(_, mac_cap, other)| if mac { mac_cap } else { other }.to_string())
            .collect();
            caps.push(key_cap(&k.key, mac));
            caps
        })
        .collect()
}

fn key_cap(key: &str, mac: bool) -> String {
    let named = match key {
        "tab" => Some(("⇥", "Tab")),
        "enter" => Some(("↩", "Enter")),
        "escape" => Some(("Esc", "Esc")),
        "backspace" => Some(("⌫", "Backspace")),
        "delete" => Some(("⌦", "Delete")),
        "space" => Some(("Space", "Space")),
        "left" => Some(("←", "←")),
        "right" => Some(("→", "→")),
        "up" => Some(("↑", "↑")),
        "down" => Some(("↓", "↓")),
        "pageup" => Some(("PgUp", "PgUp")),
        "pagedown" => Some(("PgDn", "PgDn")),
        "home" => Some(("Home", "Home")),
        "end" => Some(("End", "End")),
        _ => None,
    };
    match named {
        Some((m, o)) => if mac { m } else { o }.to_string(),
        None => {
            let mut c = key.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        }
    }
}

/// A pressed key, written the platform-neutral way the settings keep:
/// ⌘ on macOS (Ctrl elsewhere) becomes `secondary`.
pub fn recorded(keystroke: &Keystroke, os: OperatingSystem) -> String {
    let written = keystroke.unparse(os);
    let primary = if os == OperatingSystem::Mac {
        "cmd-"
    } else {
        "ctrl-"
    };
    written.replacen(primary, "secondary-", 1)
}

/// The shortcuts the Keyboard page lists under a heading, in order.
pub fn in_group(group: hotkeys::Group) -> impl Iterator<Item = &'static Shortcut> {
    SHORTCUTS.iter().filter(move |s| s.group == group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tooltip_names_every_key_or_none() {
        let keys = ["⌘\\".to_string(), "⌃⌘S".to_string()];
        assert_eq!(tip_text("Sidebar", &keys), "Sidebar (⌘\\ or ⌃⌘S)");
        assert_eq!(tip_text("Add", &[]), "Add");
    }

    #[test]
    fn pressed_keys_are_kept_platform_neutral_and_shown_natively() {
        let mac = OperatingSystem::Mac;
        let stroke = Keystroke::parse_with_os("cmd-shift-s", mac).unwrap();
        assert_eq!(recorded(&stroke, mac), "secondary-shift-s");
        let linux = OperatingSystem::Linux;
        let stroke = Keystroke::parse_with_os("ctrl-tab", linux).unwrap();
        assert_eq!(recorded(&stroke, linux), "secondary-tab");
        assert_eq!(display("secondary-shift-s", mac), "⇧⌘S");
        assert_eq!(display("secondary-b", linux), "Ctrl+B");
        assert_eq!(caps("secondary-shift-s", mac), [["⇧", "⌘", "S"]]);
        assert_eq!(caps("secondary-shift-s", linux), [["Ctrl", "Shift", "S"]]);
        assert_eq!(display("secondary-shift-s", linux), "Ctrl+Shift+S");
        assert_eq!(caps("ctrl-tab", mac), [["⌃", "⇥"]]);
        assert_eq!(caps("/", linux), [["/"]]);
        assert_eq!(caps("cmd-}", mac), [["⌘", "}"]]);
        assert_eq!(caps("cmd-alt-right", mac), [["⌥", "⌘", "→"]]);
        assert_eq!(
            caps("ctrl-shift-pagedown", linux),
            [["Ctrl", "Shift", "PgDn"]]
        );
        assert_eq!(caps("secondary-k secondary-s", linux).len(), 2);
    }
}
