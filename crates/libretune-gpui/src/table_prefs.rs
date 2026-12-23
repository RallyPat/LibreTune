//! How tables and curves look (Settings › Tables): which way the Y axis
//! runs, the live cell's and the trail's colours, how long the trail lasts.
//! Kept in the backend's settings, as the other apps' table settings are;
//! this is the app-wide copy views read and watch.

use gpui_kit::{App, Global, Hsla};
use libretune_backend::settings::Settings;

use crate::bridge::BackendHandle;

#[derive(Debug, Clone, PartialEq)]
pub struct TablePrefs {
    /// The first Y bin at the bottom of the grid (`table_y_axis_bottom`).
    pub zero_at_bottom: bool,
    /// `#rrggbb`, or empty for the theme's colour.
    pub cursor: String,
    pub trail: String,
    /// Seconds a trail point lasts; 0 keeps them all.
    pub fade: f64,
    /// Warn when a change moves cells by `alert_abs` (the table's units)
    /// or `alert_percent` % or more.
    pub alert: bool,
    pub alert_abs: f64,
    pub alert_percent: f64,
}

impl Default for TablePrefs {
    fn default() -> Self {
        Self {
            zero_at_bottom: false,
            cursor: String::new(),
            trail: String::new(),
            fade: 8.0,
            alert: true,
            alert_abs: 5.0,
            alert_percent: 10.0,
        }
    }
}

impl Global for TablePrefs {}

/// The trail fades offered, in seconds (0: never).
pub const FADES: [(&str, f64); 5] = [
    ("4 s", 4.0),
    ("8 s", 8.0),
    ("15 s", 15.0),
    ("30 s", 30.0),
    ("Never", 0.0),
];

/// The large-change thresholds offered: absolute (in the table's own
/// units) and percent.
pub const ALERT_ABS: [(&str, f64); 5] = [
    ("1", 1.0),
    ("2", 2.0),
    ("5", 5.0),
    ("10", 10.0),
    ("20", 20.0),
];
pub const ALERT_PERCENT: [(&str, f64); 4] =
    [("5 %", 5.0), ("10 %", 10.0), ("20 %", 20.0), ("50 %", 50.0)];

/// The colours offered for the live cell and the trail; `None` is the
/// theme's.
pub const COLORS: [(&str, Option<&str>); 6] = [
    ("Theme", None),
    ("Green", Some("#22c55e")),
    ("Yellow", Some("#eab308")),
    ("Cyan", Some("#06b6d4")),
    ("Magenta", Some("#d946ef")),
    ("Orange", Some("#f97316")),
];

impl TablePrefs {
    pub fn get(cx: &App) -> TablePrefs {
        cx.try_global::<TablePrefs>().cloned().unwrap_or_default()
    }

    pub fn from_settings(s: &Settings) -> Self {
        Self {
            zero_at_bottom: s.table_y_axis_bottom,
            cursor: s.table_cursor_color.trim().to_string(),
            trail: s.table_trail_color.trim().to_string(),
            fade: s.table_trail_fade_sec.max(0.0),
            alert: s.alert_large_change_enabled,
            alert_abs: s.alert_large_change_abs,
            alert_percent: s.alert_large_change_percent,
        }
    }

    pub fn cursor_color(&self) -> Option<Hsla> {
        color(&self.cursor)
    }

    pub fn trail_color(&self) -> Option<Hsla> {
        color(&self.trail)
    }
}

/// `#rrggbb` (or `#rrggbbaa`) as a colour; anything else is the theme's.
pub fn color(hex: &str) -> Option<Hsla> {
    let hex = hex.trim();
    (hex.starts_with('#')
        && matches!(hex.len(), 7 | 9)
        && hex[1..].chars().all(|c| c.is_ascii_hexdigit()))
    .then(|| crate::theme::Palette::color(hex))
}

/// Read the saved table settings into the app-wide copy.
pub fn load(backend: &BackendHandle, cx: &mut App) {
    let read = backend.run(|b| async move { b.get_settings().await.ok() });
    cx.spawn(async move |cx| {
        if let Ok(Some(settings)) = read.await {
            cx.update(|cx| cx.set_global(TablePrefs::from_settings(&settings)));
        }
    })
    .detach();
}

/// Change one table setting: shown at once, saved in the background
/// (`key` and `value` as the backend's `update_setting` takes them).
pub fn change(
    backend: &BackendHandle,
    key: &'static str,
    value: String,
    cx: &mut App,
    edit: impl FnOnce(&mut TablePrefs),
) {
    let mut prefs = TablePrefs::get(cx);
    edit(&mut prefs);
    if prefs == TablePrefs::get(cx) {
        return;
    }
    cx.set_global(prefs);
    let saved = backend.run(move |b| async move { b.update_setting(key.into(), value).await });
    cx.spawn(async move |_| {
        if let Ok(Err(e)) = saved.await {
            eprintln!("could not save {key}: {e}");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hex_colours_are_colours() {
        assert!(color("#22c55e").is_some());
        assert!(color(" #22c55eff ").is_some());
        assert!(color("").is_none());
        assert!(color("green").is_none());
        assert!(color("#22c55").is_none());
        assert!(color("#zzzzzz").is_none());
    }

    #[test]
    fn settings_map_onto_the_prefs() {
        let s = Settings {
            table_y_axis_bottom: true,
            table_cursor_color: " #ffffff ".into(),
            table_trail_fade_sec: -3.0,
            ..Settings::default()
        };
        let p = TablePrefs::from_settings(&s);
        assert!(p.zero_at_bottom);
        assert_eq!(p.cursor, "#ffffff");
        assert_eq!(p.fade, 0.0, "a negative fade keeps the trail");
    }
}
