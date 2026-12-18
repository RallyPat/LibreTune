//! How recordings are made, app-wide: how one starts, its sample rate,
//! when the engine counts as running, and whether a CSV copy is kept. Kept
//! in the backend's settings; the Log page and Settings › Data logging both
//! read and change this copy, so each shows the other's changes at once.

use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::{div, px, AnyElement, App, Global, IntoElement, ParentElement, Styled};
use libretune_backend::settings::{RecordMode, Settings};

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::ui::{menu_row, select_button};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogPrefs {
    pub mode: RecordMode,
    /// Samples a second (`log_sample_rate_hz`).
    pub rate_hz: f64,
    /// The engine counts as running above this (`key_on_threshold_rpm`).
    pub key_on_rpm: f64,
    /// And as stopped this long after (`key_off_timeout_sec`).
    pub key_off_s: u32,
    /// A CSV copy of each finished recording (`log_csv_copy`).
    pub csv_copy: bool,
    /// Ask for a name when a recording is stopped (`log_name_on_stop`).
    pub ask_name: bool,
}

impl Global for LogPrefs {}

/// The sample rates offered, in Hz.
pub const RATES: [f64; 6] = [1.0, 5.0, 10.0, 20.0, 50.0, 100.0];
/// The engine counts as running above this many rpm (settings allow
/// 50–500).
pub const KEY_ON_RPM: [f64; 5] = [50.0, 100.0, 200.0, 300.0, 500.0];
/// And as stopped after this many seconds below it (1–10).
pub const KEY_OFF_S: [u32; 5] = [1, 2, 3, 5, 10];

impl LogPrefs {
    /// The saved settings, once read at start.
    pub fn get(cx: &App) -> Option<LogPrefs> {
        cx.try_global::<LogPrefs>().copied()
    }

    pub fn from_settings(s: &Settings) -> Self {
        Self {
            mode: s.record_mode,
            rate_hz: s.log_sample_rate_hz,
            key_on_rpm: s.key_on_threshold_rpm,
            key_off_s: s.key_off_timeout_sec,
            csv_copy: s.log_csv_copy,
            ask_name: s.log_name_on_stop,
        }
    }

    /// What differs from `old`, as the backend's `update_setting` takes it.
    fn changes(&self, old: &LogPrefs) -> Vec<(&'static str, String)> {
        let mut changes = Vec::new();
        if old.mode != self.mode {
            let mode = match self.mode {
                RecordMode::Button => "button",
                RecordMode::Engine => "engine",
                RecordMode::Connected => "connected",
            };
            changes.push(("record_mode", mode.to_string()));
        }
        if old.rate_hz != self.rate_hz {
            changes.push(("log_sample_rate_hz", self.rate_hz.to_string()));
        }
        if old.key_on_rpm != self.key_on_rpm {
            changes.push(("key_on_threshold_rpm", self.key_on_rpm.to_string()));
        }
        if old.key_off_s != self.key_off_s {
            changes.push(("key_off_timeout_sec", self.key_off_s.to_string()));
        }
        if old.csv_copy != self.csv_copy {
            changes.push(("log_csv_copy", self.csv_copy.to_string()));
        }
        if old.ask_name != self.ask_name {
            changes.push(("log_name_on_stop", self.ask_name.to_string()));
        }
        changes
    }

    /// The three ways a recording starts: (mode, title, what it means).
    pub fn mode_choices(&self) -> [(RecordMode, &'static str, String); 3] {
        [
            (
                RecordMode::Button,
                "When I press Start",
                "Start and Stop are yours. Each recording is one log.".to_string(),
            ),
            (
                RecordMode::Engine,
                "When the engine runs",
                format!(
                    "Starts above {} rpm and stops {} s after the engine stops.",
                    self.key_on_rpm.round(),
                    self.key_off_s
                ),
            ),
            (
                RecordMode::Connected,
                "The whole time I'm connected",
                "Never miss a moment: one log for each time you connect.".to_string(),
            ),
        ]
    }
}

/// Read the saved logging settings into the app-wide copy.
pub fn load(backend: &BackendHandle, cx: &mut App) {
    let read = backend.run(|b| async move { b.get_settings().await.ok() });
    cx.spawn(async move |cx| {
        if let Ok(Some(settings)) = read.await {
            cx.update(|cx| cx.set_global(LogPrefs::from_settings(&settings)));
        }
    })
    .detach();
}

/// Change the logging settings: shown at once, saved in the background.
/// Does nothing before they're read.
pub fn change(backend: &BackendHandle, cx: &mut App, edit: impl FnOnce(&mut LogPrefs)) {
    let Some(old) = LogPrefs::get(cx) else {
        return;
    };
    let mut prefs = old;
    edit(&mut prefs);
    let changes = prefs.changes(&old);
    if changes.is_empty() {
        return;
    }
    cx.set_global(prefs);
    for (key, value) in changes {
        let saved = backend.run(move |b| async move { b.update_setting(key.into(), value).await });
        cx.spawn(async move |_| {
            if let Ok(Err(e)) = saved.await {
                eprintln!("could not save {key}: {e}");
            }
        })
        .detach();
    }
}

/// "20", "2.5": a rate without a needless ".0".
pub fn rate_label(hz: f64) -> String {
    if hz.fract() == 0.0 {
        format!("{hz:.0}")
    } else {
        format!("{hz}")
    }
}

/// A 110 px drop-down of `items`; picking one applies its edit.
fn picker(
    id: &'static str,
    label: String,
    items: Vec<(String, LogPrefs)>,
    backend: &BackendHandle,
    lt: &Lt,
) -> AnyElement {
    let backend = backend.clone();
    let lt = lt.clone();
    div()
        .w(px(110.))
        .child(select_button(id, label).dropdown_menu(move |popup, _, _| {
            items.iter().fold(popup, |popup, (label, p)| {
                let (backend, p) = (backend.clone(), *p);
                popup.item(menu_row(label.clone(), &lt).on_click(move |_, _, cx| {
                    change(&backend, cx, |now| *now = p);
                }))
            })
        }))
        .into_any_element()
}

/// The sample rate's drop-down.
pub fn rate_picker(id: &'static str, p: LogPrefs, backend: &BackendHandle, lt: &Lt) -> AnyElement {
    picker(
        id,
        format!("{} Hz", rate_label(p.rate_hz)),
        RATES
            .iter()
            .map(|&rate_hz| {
                (
                    format!("{} Hz", rate_label(rate_hz)),
                    LogPrefs { rate_hz, ..p },
                )
            })
            .collect(),
        backend,
        lt,
    )
}

/// When the engine counts as running, and as stopped: two drop-downs.
pub fn engine_pickers(
    id: &'static str,
    p: LogPrefs,
    backend: &BackendHandle,
    lt: &Lt,
) -> (AnyElement, AnyElement) {
    let on_id: &'static str = if id == "log" {
        "log-key-on"
    } else {
        "set-key-on"
    };
    let off_id: &'static str = if id == "log" {
        "log-key-off"
    } else {
        "set-key-off"
    };
    let on = picker(
        on_id,
        format!("{} rpm", p.key_on_rpm.round()),
        KEY_ON_RPM
            .iter()
            .map(|&key_on_rpm| (format!("{key_on_rpm} rpm"), LogPrefs { key_on_rpm, ..p }))
            .collect(),
        backend,
        lt,
    );
    let off = picker(
        off_id,
        format!("{} s", p.key_off_s),
        KEY_OFF_S
            .iter()
            .map(|&key_off_s| (format!("{key_off_s} s"), LogPrefs { key_off_s, ..p }))
            .collect(),
        backend,
        lt,
    );
    (on, off)
}

#[cfg(test)]
mod tests {
    use super::{rate_label, LogPrefs, RecordMode, Settings};

    #[test]
    fn only_what_changed_is_saved() {
        let s = Settings {
            log_sample_rate_hz: 50.0,
            log_csv_copy: true,
            log_name_on_stop: true,
            ..Settings::default()
        };
        let old = LogPrefs::from_settings(&s);
        assert_eq!(old.rate_hz, 50.0);
        assert!(old.csv_copy);
        assert!(old.changes(&old).is_empty());
        let new = LogPrefs {
            mode: RecordMode::Engine,
            key_off_s: 5,
            ask_name: false,
            ..old
        };
        assert_eq!(
            new.changes(&old),
            [
                ("record_mode", "engine".to_string()),
                ("key_off_timeout_sec", "5".to_string()),
                ("log_name_on_stop", "false".to_string())
            ]
        );
    }

    #[test]
    fn rates_drop_a_needless_point() {
        assert_eq!(rate_label(20.0), "20");
        assert_eq!(rate_label(2.5), "2.5");
    }
}
