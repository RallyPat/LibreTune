//! LibreTune, the desktop app.

// No console window beside a release build on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// What is printed goes to the log: a packaged app has no console.
// Tests print as usual.
#[cfg(not(test))]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        libretune_core::printed::line(module_path!(), format_args!($($arg)*))
    };
}

mod about;
mod afr_cal_view;
mod afr_delay_view;
mod app_menus;
mod assets;
mod assistant;
mod auto_connect;
mod autotune_setup;
mod autotune_view;
mod base_map_view;
mod bridge;
mod can_view;
mod connect;
mod connect_wizard;
mod console_view;
mod crash;
mod curve_view;
mod dash;
mod dialog_layout;
mod dialog_view;
mod dyno_view;
mod file_diff_view;
mod firmware_view;
mod guide_view;
mod help_view;
mod history_view;
mod i18n;
mod ini_mismatch;
mod keys;
mod layout;
mod leaving;
mod link_view;
mod locks;
mod log_link;
mod log_output;
mod log_prefs;
mod log_rename;
mod log_tabs;
mod log_timeline;
mod log_view;
mod look;
mod lua_view;
mod manual_view;
mod math_view;
mod menu_tree;
mod new_ecu;
mod new_project;
mod new_tab;
mod notify;
mod online_ini;
mod palette;
mod panes;
mod plugins_view;
mod readouts;
mod settings_ai;
mod settings_definitions;
mod settings_model;
mod settings_view;
mod status_channels;
mod table_compare_view;
mod table_dialogs;
mod table_prefs;
mod table_slice_view;
mod table_view;
mod tabs;
mod temp_cal_view;
mod theme;
mod tps_view;
mod trigger_view;
mod ts_import;
mod tune_diff;
mod tune_files;
mod ui;
mod units;
mod view_state;
mod welcome;
mod workspace;

use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use libretune_backend::Backend;

use crate::app_menus::*;
use crate::bridge::{BackendHandle, GpuiHost, Paths};
use crate::layout::{Layout, WindowState};
use crate::look::{AppData, Density, Look, Mode, TextSize};
use crate::workspace::Workspace;

fn main() {
    let paths = Paths::for_this_app();
    let app_data = paths.app_data.clone();
    log_output::install(&app_data);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("libretune-backend")
        .build()
        .expect("start the backend's tokio runtime");
    // A crash is reported at the next start, one in the background at once.
    let last_crash = crash::take(&app_data);
    let background_crashes = crash::install(app_data.clone());
    // The assistant's API key is in the system keychain. A run on scratch
    // data never touches it.
    // Debug builds: LIBRETUNE_DEBUG_KEYCHAIN=off does the same for a run on
    // the usual folders (of another HOME, say).
    #[cfg(debug_assertions)]
    if screenshot_run() || std::env::var_os("LIBRETUNE_DEBUG_KEYCHAIN").is_some() {
        libretune_backend::keychain::keep_in_memory();
    }
    let (host, events) = GpuiHost::new(paths);
    let backend = BackendHandle::new(Arc::new(Backend::new(host)), runtime.handle().clone());
    // Discord Rich Presence, if it was left on (Settings › General). A
    // Discord app that isn't running is no error: the backend keeps trying.
    // `run` has already spawned it; the answer isn't needed.
    #[allow(clippy::let_underscore_future)]
    let _ = backend.run(|b| async move {
        if let Err(e) = b.discord_start_on_boot().await {
            eprintln!("[discord] Rich Presence did not start: {e}");
        }
    });
    // The MCP server, if it was left on (Settings › AI Assistant); its page
    // shows it as off when its port is taken.
    #[allow(clippy::let_underscore_future)]
    let _ = backend.run(|b| async move {
        if let Err(e) = b.mcp_start_on_boot().await {
            eprintln!("[mcp] The server did not start: {e}");
        }
    });

    // The language chosen in Settings › Appearance (none: the system's).
    // LIBRETUNE_LANG=<code> overrides it for this run (screenshots).
    let language = std::env::var("LIBRETUNE_LANG").ok().or_else(|| {
        futures::executor::block_on(backend.run(|b| async move { b.load_settings() }))
            .ok()
            .and_then(|s| s.language)
    });

    // The user's own shortcuts (Settings › Keyboard), before the app runs.
    let custom_keys =
        futures::executor::block_on(backend.run(|b| async move { b.hotkey_bindings() }))
            .unwrap_or_default();

    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_app_identity(APP_ID, "LibreTune");
            i18n::init(language.as_deref(), cx);
            assets::load_fonts(cx);
            let layout = layout::Layout::load(&app_data);
            let mut look = Look::load(&app_data);
            // LIBRETUNE_APPEARANCE=night|day overrides the saved mode for this run.
            match std::env::var("LIBRETUNE_APPEARANCE").as_deref() {
                Ok("night") => look.mode = Mode::Night,
                Ok("day") => look.mode = Mode::Day,
                _ => {}
            }
            cx.set_global(units::Units(units::load(&app_data)));
            cx.set_global(AppData(app_data));
            look::apply(look, cx.window_appearance(), cx);
            // Scrollbars follow macOS's "Show scroll bars" setting.
            gpui_kit::component::theme::Theme::sync_scrollbar_appearance(cx);
            // LIBRETUNE_SCROLLBARS=always keeps them shown, for screenshots.
            if std::env::var("LIBRETUNE_SCROLLBARS").as_deref() == Ok("always") {
                gpui_kit::component::theme::Theme::set_scrollbar_mode(
                    gpui_kit::component::scroll::ScrollbarMode::Always,
                    cx,
                );
            }

            app_actions(cx);
            // Binds the shortcuts and sets the menus, which show them.
            keys::install(custom_keys.clone(), backend.clone(), cx);
            // One main window: closing it quits, as the Tauri app does,
            // with any tab windows (they come back at the next start).
            cx.on_window_closed(|cx, closed| {
                let main = cx.try_global::<MainWindow>().map(|m| m.0);
                if cx.windows().is_empty() || main == Some(closed) {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(window_bounds(&layout, cx)),
                window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
                app_id: Some(WINDOW_CLASS.into()),
                // The design's title bar is 52 px; centre the traffic lights in it.
                titlebar: Some(TitlebarOptions {
                    traffic_light_position: Some(workspace::traffic_lights()),
                    ..TitleBar::title_bar_options()
                }),
                ..TitleBar::window_options()
            };
            #[cfg(debug_assertions)]
            let options = WindowOptions {
                focus: !screenshot_run(),
                ..options
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.set_global(MainWindow(window.window_handle().window_id()));
                #[cfg(all(debug_assertions, target_os = "macos"))]
                if screenshot_run() {
                    pass_clicks_through(window);
                }
                crash::show_background(
                    background_crashes,
                    cx.global::<AppData>().0.clone(),
                    window.window_handle(),
                    cx,
                );
                if let Some(details) = last_crash {
                    notify::error_dialog(
                        window.window_handle(),
                        "LibreTune closed unexpectedly",
                        "The last time it ran, LibreTune stopped because of a bug.",
                        Some(details),
                        cx,
                    );
                }
                // As main does: a quiet look for a newer release at every
                // start, offered in a bar if there is one. Not in screenshot
                // runs.
                #[cfg(debug_assertions)]
                let look = !screenshot_run();
                #[cfg(not(debug_assertions))]
                let look = true;
                if look {
                    about::check(backend.clone(), cx);
                    libretune_backend::update_install::clear_replaced();
                }
                let workspace = cx.new(|cx| Workspace::new(backend, events, layout, window, cx));
                workspace::install_actions(workspace.downgrade(), cx);
                workspace
            });
            // With no window there is nothing to show an error in, and
            // nothing to close: without this the program would run on unseen.
            cx.spawn(async move |_| {
                if let Err(e) = opened.await {
                    eprintln!("LibreTune couldn't open its window: {e:#}");
                    eprintln!("{NO_WINDOW_HELP}");
                    std::process::exit(1);
                }
            })
            .detach();
            #[cfg(debug_assertions)]
            let activate = !screenshot_run();
            #[cfg(not(debug_assertions))]
            let activate = true;
            if activate {
                cx.activate(true);
            }
            // Debug: LIBRETUNE_DEBUG_PANIC=1 crashes once the window is up,
            // to see the report at the next start.
            #[cfg(debug_assertions)]
            if std::env::var_os("LIBRETUNE_DEBUG_PANIC").is_some() {
                cx.spawn(async |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(2))
                        .await;
                    // =background: on another thread, which the app survives.
                    if std::env::var("LIBRETUNE_DEBUG_PANIC").as_deref() == Ok("background") {
                        let _ = std::thread::spawn(|| panic!("a test crash in the background"));
                        return;
                    }
                    panic!("a test crash (LIBRETUNE_DEBUG_PANIC)");
                })
                .detach();
            }
        });
    drop(runtime);
}

const NO_WINDOW_HELP: &str = if cfg!(target_os = "linux") {
    "It draws with Vulkan or OpenGL: check that the graphics driver is installed \
     (mesa-vulkan-drivers on Debian and Ubuntu). LIBRETUNE_LOG=info says what it found."
} else {
    "Check that the graphics driver is up to date. LIBRETUNE_LOG=info says what it found."
};

/// The main window, to quit when it closes (not when a tab's own
/// window does).
struct MainWindow(WindowId);

impl Global for MainWindow {}

/// Debug builds: a run on scratch data (`LIBRETUNE_DEBUG_DATA`) is a
/// screenshot run. Its window must never take the user's input: it opens
/// without focus, doesn't bring the app forward, floats (so it keeps being
/// drawn) and lets clicks through to whatever is under it (someone clicking their own LibreTune window where
/// this one appeared would otherwise change this run's settings).
#[cfg(debug_assertions)]
pub(crate) fn screenshot_run() -> bool {
    std::env::var_os("LIBRETUNE_DEBUG_DATA").is_some()
}

#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn pass_clicks_through(window: &Window) {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: the handle's view is the live NSView of this window, on the
    // main thread; `window` and `setIgnoresMouseEvents:` are plain AppKit.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if !ns_window.is_null() {
            let _: () = msg_send![ns_window, setIgnoresMouseEvents: Bool::YES];
            // Floating, so it stays drawn: macOS stops drawing a window
            // hidden behind others. Clicks still pass through to them.
            let _: () = msg_send![ns_window, setLevel: 3isize];
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
    }
}

/// Where the window opens: where it was left, when that's still on a
/// display; otherwise centred at 1280 × 800. Debug builds take
/// `LIBRETUNE_DEBUG_SIZE=900x700` (centred), for checking narrow layouts.
fn window_bounds(layout: &Layout, cx: &App) -> WindowBounds {
    #[cfg(debug_assertions)]
    if let Some((w, h)) = std::env::var("LIBRETUNE_DEBUG_SIZE").ok().and_then(|v| {
        v.split_once('x')
            .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))
    }) {
        return WindowBounds::centered(None, size(px(w), px(h)), cx);
    }
    let displays: Vec<[f32; 4]> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.bounds();
            [
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
            ]
        })
        .collect();
    match layout.window.filter(|w| w.reachable(&displays)) {
        Some(w) => {
            let bounds = Bounds::new(
                point(px(w.x), px(w.y)),
                size(px(w.width.max(MIN_WIDTH)), px(w.height.max(MIN_HEIGHT))),
            );
            match w.state {
                WindowState::Normal => WindowBounds::Windowed(bounds),
                WindowState::Maximized => WindowBounds::Maximized(bounds),
                WindowState::FullScreen => WindowBounds::Fullscreen(bounds),
            }
        }
        None => WindowBounds::centered(None, size(px(1280.), px(800.)), cx),
    }
}

/// The app to macOS and Windows (the Tauri app's, so shortcuts and
/// permissions carry over).
const APP_ID: &str = "com.libretune.app";
/// Its windows on Linux: the name of the .desktop file.
pub(crate) const WINDOW_CLASS: &str = "libretune";

// Wider where the menus are in the title bar, beside the window's buttons.
const MIN_WIDTH: f32 = if cfg!(target_os = "macos") {
    720.0
} else {
    820.0
};
const MIN_HEIGHT: f32 = 480.0;

/// App-wide actions: the ones that don't need the window.
fn app_actions(cx: &mut App) {
    // Quit asks about an unburned tune first: see workspace::install_actions.
    cx.on_action(|_: &TextLarger, cx| look::change(cx, |l| l.text_size = l.text_size.step(1)));
    cx.on_action(|_: &TextSmaller, cx| look::change(cx, |l| l.text_size = l.text_size.step(-1)));
    cx.on_action(|_: &TextReset, cx| look::change(cx, |l| l.text_size = TextSize::Default));
    cx.on_action(|_: &ToggleCompact, cx| {
        look::change(cx, |l| {
            l.density = match l.density {
                Density::Comfortable => Density::Compact,
                Density::Compact => Density::Comfortable,
            }
        })
    });
    cx.on_action(|_: &AppearanceSystem, cx| look::change(cx, |l| l.mode = Mode::System));
    cx.on_action(|_: &AppearanceNight, cx| look::change(cx, |l| l.mode = Mode::Night));
    cx.on_action(|_: &AppearanceDay, cx| look::change(cx, |l| l.mode = Mode::Day));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // One window, so bringing all to front is bringing the app forward.
    cx.on_action(|_: &BringAllToFront, cx| cx.activate(true));
}
