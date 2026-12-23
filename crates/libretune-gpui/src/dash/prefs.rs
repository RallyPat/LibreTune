//! The dashboard's settings, app-wide: read with the dashboard list,
//! changed from the Settings window.

use gpui_kit::{App, Global};
use libretune_backend::settings::Settings;

use crate::bridge::BackendHandle;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DashPrefs {
    /// A dashboard's gauges take the INI's ranges when it opens
    /// (`auto_sync_gauge_ranges`).
    pub auto_sync: bool,
    /// How often the gauges take new values (`dashboard_refresh_hz`).
    pub refresh_hz: u32,
}

impl Global for DashPrefs {}

impl Default for DashPrefs {
    fn default() -> Self {
        Self {
            auto_sync: true,
            refresh_hz: 30,
        }
    }
}

/// The rates offered (the backend takes these only).
pub const RATES: [u32; 5] = [10, 15, 20, 25, 30];

impl DashPrefs {
    pub fn get(cx: &App) -> DashPrefs {
        cx.try_global::<DashPrefs>().copied().unwrap_or_default()
    }

    pub fn from_settings(s: &Settings) -> Self {
        Self {
            auto_sync: s.auto_sync_gauge_ranges,
            refresh_hz: if RATES.contains(&s.dashboard_refresh_hz) {
                s.dashboard_refresh_hz
            } else {
                30
            },
        }
    }

    /// The least time between two sets of values, in ms (a little under
    /// the period, so a stream at exactly the rate isn't halved).
    pub fn min_gap_ms(&self) -> f64 {
        1000. / self.refresh_hz.max(1) as f64 - 4.
    }
}

/// Change one dashboard setting: in effect at once, saved in the
/// background (`key` and `value` as the backend's `update_setting` takes
/// them).
pub fn change(
    backend: &BackendHandle,
    key: &'static str,
    value: String,
    cx: &mut App,
    edit: impl FnOnce(&mut DashPrefs),
) {
    let mut prefs = DashPrefs::get(cx);
    edit(&mut prefs);
    if prefs == DashPrefs::get(cx) {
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
    fn settings_map_onto_the_prefs() {
        let s = Settings {
            auto_sync_gauge_ranges: false,
            dashboard_refresh_hz: 15,
            ..Settings::default()
        };
        let p = DashPrefs::from_settings(&s);
        assert!(!p.auto_sync);
        assert_eq!(p.refresh_hz, 15);
        let odd = Settings {
            dashboard_refresh_hz: 7,
            ..Settings::default()
        };
        assert_eq!(
            DashPrefs::from_settings(&odd).refresh_hz,
            30,
            "only the offered rates"
        );
        assert!(DashPrefs::default().min_gap_ms() < 1000. / 30.);
    }
}
