//! Icons: gpui-kit's own set, plus the few Lucide icons LibreTune adds
//! (`assets/icons`, ISC-licensed: `assets/LICENSE-LUCIDE`).

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// Icons LibreTune adds to gpui-kit's set, by asset path.
const EXTRA: &[(&str, &[u8])] = &[
    (
        "icons/equal.svg",
        include_bytes!("../assets/icons/equal.svg"),
    ),
    ("icons/x.svg", include_bytes!("../assets/icons/x.svg")),
    (
        "icons/square-arrow-down-left.svg",
        include_bytes!("../assets/icons/square-arrow-down-left.svg"),
    ),
    (
        "icons/skip-forward.svg",
        include_bytes!("../assets/icons/skip-forward.svg"),
    ),
    ("icons/map.svg", include_bytes!("../assets/icons/map.svg")),
    (
        "icons/mouse-pointer-2.svg",
        include_bytes!("../assets/icons/mouse-pointer-2.svg"),
    ),
    (
        "icons/power.svg",
        include_bytes!("../assets/icons/power.svg"),
    ),
    ("icons/info.svg", include_bytes!("../assets/icons/info.svg")),
    (
        "icons/grid-3x3.svg",
        include_bytes!("../assets/icons/grid-3x3.svg"),
    ),
    (
        "icons/chart-scatter.svg",
        include_bytes!("../assets/icons/chart-scatter.svg"),
    ),
    (
        "icons/sigma.svg",
        include_bytes!("../assets/icons/sigma.svg"),
    ),
    (
        "icons/monitor.svg",
        include_bytes!("../assets/icons/monitor.svg"),
    ),
    ("icons/wifi.svg", include_bytes!("../assets/icons/wifi.svg")),
    ("icons/diff.svg", include_bytes!("../assets/icons/diff.svg")),
    ("icons/scan.svg", include_bytes!("../assets/icons/scan.svg")),
    (
        "icons/move-horizontal.svg",
        include_bytes!("../assets/icons/move-horizontal.svg"),
    ),
    (
        "icons/move-vertical.svg",
        include_bytes!("../assets/icons/move-vertical.svg"),
    ),
    (
        "icons/waves.svg",
        include_bytes!("../assets/icons/waves.svg"),
    ),
    (
        "icons/crosshair.svg",
        include_bytes!("../assets/icons/crosshair.svg"),
    ),
    ("icons/pin.svg", include_bytes!("../assets/icons/pin.svg")),
    ("icons/flag.svg", include_bytes!("../assets/icons/flag.svg")),
    (
        "icons/pencil.svg",
        include_bytes!("../assets/icons/pencil.svg"),
    ),
    (
        "icons/trash.svg",
        include_bytes!("../assets/icons/trash.svg"),
    ),
    (
        "icons/grip-vertical.svg",
        include_bytes!("../assets/icons/grip-vertical.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/arrow-left.svg",
        include_bytes!("../assets/icons/arrow-left.svg"),
    ),
    (
        "icons/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    (
        "icons/palette.svg",
        include_bytes!("../assets/icons/palette.svg"),
    ),
    ("icons/plug.svg", include_bytes!("../assets/icons/plug.svg")),
    (
        "icons/wrench.svg",
        include_bytes!("../assets/icons/wrench.svg"),
    ),
    (
        "icons/ruler.svg",
        include_bytes!("../assets/icons/ruler.svg"),
    ),
    ("icons/bot.svg", include_bytes!("../assets/icons/bot.svg")),
    (
        "icons/keyboard.svg",
        include_bytes!("../assets/icons/keyboard.svg"),
    ),
    ("icons/cpu.svg", include_bytes!("../assets/icons/cpu.svg")),
    (
        "icons/table-2.svg",
        include_bytes!("../assets/icons/table-2.svg"),
    ),
    (
        "icons/spline.svg",
        include_bytes!("../assets/icons/spline.svg"),
    ),
    (
        "icons/sliders-horizontal.svg",
        include_bytes!("../assets/icons/sliders-horizontal.svg"),
    ),
    (
        "icons/gauge.svg",
        include_bytes!("../assets/icons/gauge.svg"),
    ),
    (
        "icons/circle-question-mark.svg",
        include_bytes!("../assets/icons/circle-question-mark.svg"),
    ),
    (
        "icons/flame.svg",
        include_bytes!("../assets/icons/flame.svg"),
    ),
    (
        "icons/wand-sparkles.svg",
        include_bytes!("../assets/icons/wand-sparkles.svg"),
    ),
    (
        "icons/activity.svg",
        include_bytes!("../assets/icons/activity.svg"),
    ),
    (
        "icons/chevrons-down-up.svg",
        include_bytes!("../assets/icons/chevrons-down-up.svg"),
    ),
    (
        "icons/panel-right.svg",
        include_bytes!("../assets/icons/panel-right.svg"),
    ),
    (
        "icons/folder-open.svg",
        include_bytes!("../assets/icons/folder-open.svg"),
    ),
    (
        "icons/file-plus.svg",
        include_bytes!("../assets/icons/file-plus.svg"),
    ),
    (
        "icons/refresh-cw.svg",
        include_bytes!("../assets/icons/refresh-cw.svg"),
    ),
    (
        "icons/circle-play.svg",
        include_bytes!("../assets/icons/circle-play.svg"),
    ),
    (
        "icons/volume-2.svg",
        include_bytes!("../assets/icons/volume-2.svg"),
    ),
    (
        "icons/volume-off.svg",
        include_bytes!("../assets/icons/volume-off.svg"),
    ),
    (
        "icons/folder-input.svg",
        include_bytes!("../assets/icons/folder-input.svg"),
    ),
];

/// Icon paths for the views (`Icon::empty().path(...)`).
pub mod icon {
    pub const TABLE: &str = "icons/table-2.svg";
    pub const CURVE: &str = "icons/spline.svg";
    pub const DIALOG: &str = "icons/sliders-horizontal.svg";
    pub const GAUGE: &str = "icons/gauge.svg";
    pub const HELP: &str = "icons/circle-question-mark.svg";
    pub const BURN: &str = "icons/flame.svg";
    /// A note's mark (`.note > svg`), and a warning note's.
    pub const INFO: &str = "icons/info.svg";
    pub const ALERT: &str = "icons/circle-alert.svg";
    pub const AUTOTUNE: &str = "icons/wand-sparkles.svg";
    pub const LOG: &str = "icons/activity.svg";
    /// Play and pause a log (gpui-kit's set).
    pub const PLAY: &str = "icons/play.svg";
    pub const PAUSE: &str = "icons/pause.svg";
    /// Start a recording (gpui-kit's set).
    pub const RECORD: &str = "icons/circle-dot.svg";
    /// Stop a recording (gpui-kit's set).
    pub const STOP: &str = "icons/square.svg";
    /// The AFR delay test's tab; its steps done, under way, waiting.
    /// The ECU console tab.
    pub const CONSOLE: &str = "icons/terminal.svg";
    /// The palette: a dialog field, a command.
    pub const FIELD: &str = "icons/settings-2.svg";
    pub const COMMAND: &str = "icons/zap.svg";
    /// Changing it needs a power cycle.
    pub const POWER: &str = "icons/power.svg";
    /// Sound alerts: their settings, silence.
    pub const SOUND: &str = "icons/volume-2.svg";
    pub const MUTED: &str = "icons/volume-off.svg";
    /// A command that asks first.
    pub const WARNING: &str = "icons/triangle-alert.svg";
    pub const DELAY_TEST: &str = "icons/timer.svg";
    /// The Lua tab: the tab, its reference, sending.
    pub const LUA: &str = "icons/file-code.svg";
    /// Math channels: their tab and tool.
    pub const MATH: &str = "icons/sigma.svg";
    /// Dyno: power and torque against RPM.
    pub const DYNO: &str = "icons/trending-up.svg";
    /// The user manual (its tab), its first page, and a page on the web.
    pub const MANUAL: &str = "icons/book-open.svg";
    /// Firmware: the ECU's chip.
    pub const FIRMWARE: &str = "icons/cpu.svg";
    pub const HOME: &str = "icons/house.svg";
    pub const EXTERNAL: &str = "icons/external-link.svg";
    /// A pop-out's Dock: back into the main window.
    pub const DOCK: &str = "icons/square-arrow-down-left.svg";
    /// Start Here: its tab, a skipped step, the tour, Show me where.
    pub const GUIDE: &str = "icons/flag.svg";
    pub const SKIP: &str = "icons/skip-forward.svg";
    pub const TOUR: &str = "icons/map.svg";
    pub const POINT_AT: &str = "icons/mouse-pointer-2.svg";
    /// Swap two things (Table Compare's A and B).
    pub const SWAP: &str = "icons/arrow-left-right.svg";
    /// Settings › Language.
    pub const LANGUAGE: &str = "icons/globe.svg";
    /// Plugins: their tab and each plugin.
    pub const PLUGIN: &str = "icons/puzzle.svg";
    pub const REFERENCE: &str = "icons/book-open.svg";
    pub const SEND: &str = "icons/send.svg";
    pub const SIDEBAR_LEFT: &str = "icons/panel-left.svg";
    pub const CHECK: &str = "icons/check.svg";
    pub const SPINNER: &str = "icons/loader-circle.svg";
    pub const STEP_WAITING: &str = "icons/circle.svg";
    /// The Trigger tab's loggers, and the tab itself.
    pub const TOOTH_LOG: &str = "icons/chart-column.svg";
    pub const COMPOSITE_LOG: &str = "icons/square-activity.svg";
    pub const SCOPE_LOG: &str = "icons/audio-waveform.svg";
    /// The CAN bus tab.
    pub const CAN_BUS: &str = "icons/network.svg";
    pub const LINK: &str = "icons/arrow-up-down.svg";
    pub const DOWNLOAD: &str = "icons/download.svg";
    pub const CHEVRON_LEFT: &str = "icons/chevron-left.svg";
    pub const CHEVRON_RIGHT: &str = "icons/chevron-right.svg";
    /// Compare two logs.
    pub const COMPARE: &str = "icons/diff.svg";
    pub const COLLAPSE_ALL: &str = "icons/chevrons-down-up.svg";
    pub const SIDEBAR_RIGHT: &str = "icons/panel-right.svg";
    /// The slice under a grid: its row and column as lines.
    pub const SLICE: &str = "icons/chart-line.svg";
    pub const BACK: &str = "icons/arrow-left.svg";
    pub const TAB_LIST: &str = "icons/chevron-down.svg";
    // Settings sections.
    pub const GENERAL: &str = "icons/settings.svg";
    pub const APPEARANCE: &str = "icons/palette.svg";
    pub const CONNECTION: &str = "icons/plug.svg";
    pub const UNITS: &str = "icons/ruler.svg";
    pub const ASSISTANT: &str = "icons/bot.svg";
    pub const KEYBOARD: &str = "icons/keyboard.svg";
    pub const DEFINITIONS: &str = "icons/cpu.svg";
    // From gpui-kit's own set.
    pub const EXPAND_ALL: &str = "icons/chevrons-up-down.svg";
    pub const UNDO: &str = "icons/undo-2.svg";
    pub const REDO: &str = "icons/redo-2.svg";
    pub const SEARCH: &str = "icons/search.svg";
    // From gpui-kit's own set.
    pub const FOLDER: &str = "icons/folder.svg";
    pub const DASHBOARD: &str = "icons/layout-dashboard.svg";
    pub const SIDEBAR: &str = "icons/panel-left.svg";
    pub const CLOSE: &str = "icons/close.svg";
    pub const DUPLICATE: &str = "icons/copy.svg";
    pub const ADD: &str = "icons/plus.svg";
    // LibreTune's own (`EXTRA`).
    pub const PIN: &str = "icons/pin.svg";
    pub const TOOL: &str = "icons/wrench.svg";
    pub const EDIT: &str = "icons/pencil.svg";
    pub const MARKER: &str = "icons/flag.svg";
    pub const GRIP: &str = "icons/grip-vertical.svg";
    pub const DELETE: &str = "icons/trash.svg";
    pub const OPEN: &str = "icons/folder-open.svg";
    pub const NEW_PROJECT: &str = "icons/file-plus.svg";
    pub const DEMO: &str = "icons/circle-play.svg";
    pub const IMPORT: &str = "icons/folder-input.svg";
    pub const REFRESH: &str = "icons/refresh-cw.svg";
    // Switches between views and modes (gpui-kit's set).
    pub const LENS_TABLE: &str = "icons/grid-3x3.svg";
    pub const LENS_SCATTER: &str = "icons/chart-scatter.svg";
    pub const LENS_STATS: &str = "icons/sigma.svg";
    pub const GRID: &str = "icons/grid-3x3.svg";
    pub const SURFACE: &str = "icons/move-3d.svg";
    pub const NIGHT: &str = "icons/moon.svg";
    pub const DAY: &str = "icons/sun.svg";
    pub const SYSTEM: &str = "icons/monitor.svg";
    pub const USB: &str = "icons/usb.svg";
    pub const WIFI: &str = "icons/wifi.svg";
    pub const MULTIPLY: &str = "icons/x.svg";
    // AutoTune's review.
    pub const CHANGES: &str = "icons/diff.svg";
    pub const COVERAGE: &str = "icons/chart-scatter.svg";
    pub const BEFORE: &str = "icons/history.svg";
    pub const SMOOTH: &str = "icons/waves.svg";
    pub const LOCK: &str = "icons/lock.svg";
    // The assistant.
    pub const SPARKLES: &str = "icons/sparkles.svg";
    pub const NEW_CHAT: &str = "icons/square-pen.svg";
    pub const CHATS: &str = "icons/history.svg";
    pub const HIDE_RIGHT: &str = "icons/panel-right-close.svg";
    pub const SHOW: &str = "icons/eye.svg";
    pub const HIDE: &str = "icons/eye-off.svg";
    pub const COPY: &str = "icons/copy.svg";
    pub const KEY: &str = "icons/key-round.svg";

    pub const UNLOCK: &str = "icons/lock-open.svg";
}

/// The design's fonts (`lt.css`: Inter for text, IBM Plex Mono for numbers),
/// both under the SIL Open Font License (`assets/fonts/LICENSE-*`).
pub const FONTS: [&[u8]; 8] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"),
];

/// Make the bundled fonts available to the app.
pub fn load_fonts(cx: &gpui_kit::App) {
    let fonts = FONTS.iter().map(|f| Cow::Borrowed(*f)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("could not load the bundled fonts: {e}");
    }
}

pub struct AppAssets;

/// `icons/<name>.svg` for each name, from `assets/icons`.
macro_rules! icon_files {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/", $name, ".svg")) as &[u8],
        )),*]
    };
}

/// The sidebar's icons picked from row labels (core `sidebar_icons`) that
/// [`EXTRA`] doesn't already have.
const SIDEBAR: &[(&str, &[u8])] = icon_files!(
    "air-vent",
    "arrow-up-down",
    "battery-charging",
    "box",
    "cable",
    "car",
    "chart-line",
    "circle-alert",
    "circle-dot",
    "circuit-board",
    "code",
    "cog",
    "disc-3",
    "droplet",
    "droplets",
    "fan",
    "flask-conical",
    "footprints",
    "git-branch",
    "key-round",
    "layers",
    "lightbulb",
    "list-ordered",
    "memory-stick",
    "microchip",
    "mountain",
    "move-3d",
    "network",
    "puzzle",
    "radio",
    "rocket",
    "rotate-ccw",
    "rotate-cw",
    "route",
    "scroll-text",
    "settings-2",
    "shield-alert",
    "shield-check",
    "sliders-vertical",
    "snowflake",
    "sparkles",
    "stethoscope",
    "terminal",
    "thermometer",
    "toggle-left",
    "toggle-right",
    "trending-up",
    "triangle-alert",
    "usb",
    "wind",
    "zap",
);

/// Every file this crate ships.
/// The diagnostics tabs' icons (gpui-kit's default bundle lacks them).
const DIAGNOSTICS: &[(&str, &[u8])] = icon_files!(
    "audio-waveform",
    "chart-column",
    "chevron-left",
    "chevron-right",
    "download",
    "square-activity",
);

/// AutoTune's review: locking a cell, the values before.
const REVIEW: &[(&str, &[u8])] = icon_files!("lock", "lock-open", "history");

/// The AFR delay test: its tab, and its steps done, under way, waiting.
const DELAY: &[(&str, &[u8])] = icon_files!("timer", "check", "loader-circle", "circle");

/// The Lua tab's icons.
const LUA: &[(&str, &[u8])] = icon_files!("file-code", "book-open", "send", "panel-left");

/// The assistant's icons: new chat (its others are in sets above).
const ASSISTANT: &[(&str, &[u8])] = icon_files!("square-pen");

/// The manual's icons: its first page, a page on the web.
const MANUAL: &[(&str, &[u8])] = icon_files!("house", "external-link", "globe", "arrow-left-right");

fn own() -> impl Iterator<Item = &'static (&'static str, &'static [u8])> {
    EXTRA
        .iter()
        .chain(SIDEBAR)
        .chain(DIAGNOSTICS)
        .chain(REVIEW)
        .chain(DELAY)
        .chain(LUA)
        .chain(ASSISTANT)
        .chain(MANUAL)
}

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match own().find(|(p, _)| *p == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(
            own()
                .filter(|(p, _)| p.starts_with(path))
                .map(|(p, _)| SharedString::from(*p)),
        );
        all.sort();
        all.dedup();
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::{icon, AppAssets, FONTS};
    use gpui_kit::AssetSource;

    #[test]
    fn every_sidebar_icon_core_can_pick_loads() {
        for name in libretune_core::sidebar_icons::ALL {
            let path = format!("icons/{name}.svg");
            assert!(
                AppAssets.load(&path).ok().flatten().is_some(),
                "{path} doesn't load"
            );
        }
    }

    #[test]
    fn every_icon_the_views_use_loads() {
        for path in [
            icon::TABLE,
            icon::CURVE,
            icon::DIALOG,
            icon::GAUGE,
            icon::HELP,
            icon::BURN,
            icon::AUTOTUNE,
            icon::LOG,
            icon::COLLAPSE_ALL,
            icon::EXPAND_ALL,
            icon::UNDO,
            icon::REDO,
            icon::SEARCH,
            icon::FOLDER,
            icon::DASHBOARD,
            icon::SIDEBAR,
            icon::SIDEBAR_RIGHT,
            icon::CLOSE,
            icon::BACK,
            icon::TAB_LIST,
            icon::GENERAL,
            icon::APPEARANCE,
            icon::CONNECTION,
            icon::UNITS,
            icon::ASSISTANT,
            icon::KEYBOARD,
            icon::DEFINITIONS,
            icon::TOOL,
            icon::TOOTH_LOG,
            icon::COMPOSITE_LOG,
            icon::SCOPE_LOG,
            icon::CAN_BUS,
            icon::DOWNLOAD,
            icon::CHEVRON_LEFT,
            icon::CHEVRON_RIGHT,
            icon::RECORD,
            icon::STOP,
            icon::PLAY,
            icon::EDIT,
            icon::GRIP,
            icon::DELETE,
            icon::OPEN,
            icon::NEW_PROJECT,
            icon::DEMO,
            icon::IMPORT,
            icon::REFRESH,
            icon::CHANGES,
            icon::COVERAGE,
            icon::BEFORE,
            icon::SMOOTH,
            icon::LOCK,
            icon::UNLOCK,
            icon::SPARKLES,
            icon::NEW_CHAT,
            icon::CHATS,
            icon::HIDE_RIGHT,
            icon::SHOW,
            icon::HIDE,
            icon::COPY,
            icon::KEY,
        ] {
            let svg = AppAssets
                .load(path)
                .unwrap()
                .unwrap_or_else(|| panic!("{path} missing"));
            assert!(svg.starts_with(b"<svg"), "{path} is an SVG");
        }
        assert!(
            AppAssets.load("icons/no-such-icon.svg").is_err(),
            "a missing icon is an error, as in gpui-kit"
        );
        for font in FONTS {
            assert_eq!(&font[..4], &[0, 1, 0, 0], "a TrueType font");
        }
        assert!(AppAssets
            .list("icons/")
            .unwrap()
            .iter()
            .any(|p| p.as_ref() == icon::TABLE));
    }
}
