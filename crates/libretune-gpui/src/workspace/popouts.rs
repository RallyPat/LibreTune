//! Tabs in windows of their own (#424). Any tab can pop out: from its
//! menu, the ↗ on the active tab, or a double click on it. The window
//! draws the same view the tab did, so a pop-out and the main window never
//! disagree (one table, one log, one dashboard), and live data reaches it
//! as it reaches the panes. Its header has the tab's name, Burn and Dock;
//! Dock puts it back as the last tab of the focused pane, and closing the
//! window closes the tab (⌘⇧T brings it back). Opening something that is
//! popped out brings its window forward instead of opening it twice.
//!
//! The popped tabs are kept with the pane layout ([`Panes::popped`]), each
//! with where its window was, so they come back in their windows.
//!
//! The AI assistant pops out too (its header's ↗): the same chat in a
//! 460 × 720 window whose title bar is the panel's header, with Dock in
//! place of Hide. Closing that window hides the assistant. Whether it is
//! popped, and where, is kept in the app's layout.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex, Icon, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{ask, burn_button, Answer, Workspace};
use crate::app_menus::{CloseTab, CloseWindow, Minimize, ToggleFullScreen, Zoom};
use crate::assets::icon;
use crate::layout::{SavedWindow, WindowState};
use crate::leaving;
use crate::look::Lt;
use crate::panes::PoppedTab;
use crate::tabs::{Content, Tab};
use crate::theme::text;

/// A popped tab: its content and copy.
pub(super) type Key = (Content, u32);

/// A pop-out's header, under the window's own buttons on macOS.
const HEADER: f32 = 40.0;
/// A new pop-out's size, and the smallest it can be made.
const SIZE: (f32, f32) = (900.0, 640.0);
const MIN: (f32, f32) = (360.0, 240.0);
/// The assistant's window, new, and at its smallest; its header's height.
const ASSISTANT_SIZE: (f32, f32) = (460.0, 720.0);
const ASSISTANT_MIN: (f32, f32) = (360.0, 420.0);
const ASSISTANT_HEADER: f32 = 46.0;

/// The open pop-out windows, by tab.
#[derive(Default)]
pub(super) struct PopOuts {
    windows: Vec<(Key, AnyWindowHandle)>,
    /// Asked to open, not open yet.
    coming: Vec<Key>,
    /// The AI assistant's window, and whether it is on its way.
    assistant: Option<AnyWindowHandle>,
    assistant_coming: bool,
}

impl PopOuts {
    fn window(&self, key: &Key) -> Option<AnyWindowHandle> {
        self.windows.iter().find(|(k, _)| k == key).map(|(_, w)| *w)
    }
}

impl Workspace {
    /// Back into the focused pane, its window closed.
    pub(super) fn dock(&mut self, key: &Key, cx: &mut Context<Self>) {
        if self.panes.dock(key) {
            self.panes_changed(cx);
        }
    }

    /// A window for every popped tab, none for tabs no longer popped; and
    /// the one [`crate::panes::Panes::open`] asked for, brought forward.
    pub(super) fn sync_popouts(&mut self, cx: &mut Context<Self>) {
        let popped: Vec<PoppedTab> = self.panes.popped().to_vec();
        let gone: Vec<(Key, AnyWindowHandle)> = self
            .popouts
            .windows
            .iter()
            .filter(|(k, _)| !popped.iter().any(|p| &p.key() == k))
            .cloned()
            .collect();
        for (key, window) in gone {
            self.popouts.windows.retain(|(k, _)| k != &key);
            // Not a close by its button: that asks first (`should_close`).
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
        for p in popped {
            let key = p.key();
            if self.popouts.window(&key).is_none() && !self.popouts.coming.contains(&key) {
                self.open_popout(p, cx);
            }
        }
        if let Some(window) = self
            .panes
            .take_raise()
            .and_then(|key| self.popouts.window(&key))
        {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            });
        }
    }

    fn open_popout(&mut self, popped: PoppedTab, cx: &mut Context<Self>) {
        let key = popped.key();
        self.popouts.coming.push(key.clone());
        let workspace = cx.entity();
        let main = self.window;
        cx.defer(move |cx| {
            let bounds = popout_bounds(popped.window, main, SIZE, MIN, cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(px(MIN.0), px(MIN.1))),
                titlebar: Some(TitlebarOptions {
                    title: Some(popped.tab.title.clone().into()),
                    traffic_light_position: Some(point(px(14.), px((HEADER - 16.) / 2.))),
                    ..TitleBar::title_bar_options()
                }),
                app_id: Some(crate::WINDOW_CLASS.into()),
                ..TitleBar::window_options()
            };
            #[cfg(debug_assertions)]
            let options = WindowOptions {
                focus: !crate::screenshot_run(),
                ..options
            };
            let built = workspace.clone();
            let built_key = key.clone();
            let task = gpui_kit::open_window(options, cx, move |window, cx| {
                // Screenshot runs: drawn while behind others, as the main one.
                #[cfg(all(debug_assertions, target_os = "macos"))]
                if crate::screenshot_run() {
                    crate::pass_clicks_through(window);
                }
                let key = built_key.clone();
                let closing = built.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    closing
                        .update(cx, |w, cx| w.popout_should_close(&key, cx))
                        .unwrap_or(true)
                });
                cx.new(|cx| PopOutView::new(&built, built_key, window, cx))
            });
            let workspace = workspace.downgrade();
            cx.spawn(async move |cx| {
                let opened = task.await.ok().map(|(window, _)| window);
                let _ = workspace.update(cx, |w, cx| {
                    w.popouts.coming.retain(|k| k != &key);
                    let Some(window) = opened else {
                        return;
                    };
                    let wanted = w.panes.popped().iter().any(|p| p.key() == key);
                    if wanted {
                        // Where it opened is where it comes back.
                        let place = window
                            .update(cx, |_, window, _| saved_window(window.window_bounds()))
                            .ok();
                        if let Some(place) = place {
                            if w.panes.set_popped_window(&key, place) {
                                w.save_panes(cx);
                            }
                        }
                        w.popouts.windows.push((key, window));
                    } else {
                        // Docked, or another project's, while opening.
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, _| window.remove_window());
                        });
                    }
                    // What changed meanwhile (a project opened again).
                    w.sync_popouts(cx);
                });
            })
            .detach();
        });
    }

    /// A pop-out's close button, or ⌘W in it: the tab closes. Work that
    /// ends with its tab is asked about first, as closing a tab does.
    fn popout_should_close(&mut self, key: &Key, cx: &mut Context<Self>) -> bool {
        // Already docked or gone: let it close.
        let Some(tab) = self
            .panes
            .popped()
            .iter()
            .find(|p| &p.key() == key)
            .map(|p| p.tab.clone())
        else {
            return true;
        };
        let busy: Vec<leaving::Busy> = self
            .tab_work(&tab, cx)
            .filter(|b| b.ends_with_tab())
            .into_iter()
            .collect();
        let Some(question) = leaving::busy_question(&busy, "Close") else {
            self.popped_closed(key, cx);
            return true;
        };
        let window = self.popouts.window(key).unwrap_or(self.window);
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            if ask(window, &question, cx).await == Answer::Quit {
                let _ = this.update(cx, |this, cx| {
                    this.stop_work(&busy, cx);
                    this.popped_closed(&key, cx);
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, _| window.remove_window());
                    });
                });
            }
        })
        .detach();
        false
    }

    fn popped_closed(&mut self, key: &Key, cx: &mut Context<Self>) {
        self.popouts.windows.retain(|(k, _)| k != key);
        if self.panes.close_popped(key) {
            self.panes_changed(cx);
        }
    }

    /// Close every pop-out window, leaving the tabs popped (the project
    /// closes, or the app quits): they reopen with the project.
    pub(super) fn close_popout_windows(&mut self, cx: &mut Context<Self>) {
        for (_, window) in std::mem::take(&mut self.popouts.windows) {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// A pop-out moved or was resized: keep where it is, saved with the
    /// layout once it has stayed put a moment.
    fn popout_moved(&mut self, key: &Key, window: &Window, cx: &mut Context<Self>) {
        let place = saved_window(window.window_bounds());
        if self.panes.set_popped_window(key, place) {
            self.popout_save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |this, cx| this.save_panes(cx));
            }));
        }
    }

    /// What a pop-out shows: its tab's page, and what its header needs.
    fn popout_parts(&mut self, key: &Key, lt: &Lt, cx: &mut Context<Self>) -> Option<PopOutParts> {
        let tab: Tab = self
            .panes
            .popped()
            .iter()
            .find(|p| &p.key() == key)?
            .tab
            .clone();
        Some(PopOutParts {
            icon: self.tab_icon(&tab),
            busy: self.tab_busy(&tab, cx),
            body: self.tab_body(Some(tab.clone()), lt, cx),
            title: tab.label().into(),
            connected: self.connected(),
            burning: self.burning,
            unburned: self.unburned,
        })
    }
}

struct PopOutParts {
    title: SharedString,
    icon: SharedString,
    busy: Option<&'static str>,
    body: AnyElement,
    connected: bool,
    burning: bool,
    unburned: bool,
}

impl Workspace {
    /// The assistant into a window of its own (its header's ↗).
    pub(crate) fn pop_out_assistant(&mut self, cx: &mut Context<Self>) {
        self.layout.assistant_popped = true;
        self.save_layout(cx);
        self.sync_assistant_window(cx);
        cx.notify();
    }

    /// Back into the main window's side panel, shown (its window's Dock).
    pub(crate) fn dock_assistant(&mut self, cx: &mut Context<Self>) {
        self.layout.assistant_popped = false;
        self.layout.assistant_open = true;
        self.save_layout(cx);
        self.sync_assistant_window(cx);
        self.focus_assistant(cx);
        cx.notify();
    }

    /// The window the assistant is in.
    pub(super) fn assistant_window_handle(&self) -> AnyWindowHandle {
        self.popouts
            .assistant
            .filter(|_| self.layout.assistant_popped)
            .unwrap_or(self.window)
    }

    /// Its window open while it is popped out, closed when not.
    pub(super) fn sync_assistant_window(&mut self, cx: &mut Context<Self>) {
        let popped = self.layout.assistant_popped;
        self.assistant.update(cx, |a, cx| a.set_popped(popped, cx));
        match (popped, self.popouts.assistant) {
            (true, None) if !self.popouts.assistant_coming => self.open_assistant_window(cx),
            (false, Some(window)) => {
                self.popouts.assistant = None;
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                });
            }
            _ => {}
        }
    }

    fn open_assistant_window(&mut self, cx: &mut Context<Self>) {
        self.popouts.assistant_coming = true;
        let workspace = cx.entity();
        let assistant = self.assistant.clone();
        let (main, saved) = (self.window, self.layout.assistant_window);
        cx.defer(move |cx| {
            let bounds = popout_bounds(saved, main, ASSISTANT_SIZE, ASSISTANT_MIN, cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(px(ASSISTANT_MIN.0), px(ASSISTANT_MIN.1))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Assistant".into()),
                    traffic_light_position: Some(point(px(14.), px((ASSISTANT_HEADER - 16.) / 2.))),
                    ..TitleBar::title_bar_options()
                }),
                app_id: Some(crate::WINDOW_CLASS.into()),
                ..TitleBar::window_options()
            };
            #[cfg(debug_assertions)]
            let options = WindowOptions {
                focus: !crate::screenshot_run(),
                ..options
            };
            let built = workspace.downgrade();
            let task = gpui_kit::open_window(options, cx, move |window, cx| {
                #[cfg(all(debug_assertions, target_os = "macos"))]
                if crate::screenshot_run() {
                    crate::pass_clicks_through(window);
                }
                window.set_window_title("Assistant — LibreTune");
                let closing = built.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    let _ = closing.update(cx, |w, cx| w.assistant_window_closed(cx));
                    true
                });
                cx.new(|cx| AssistantWindow::new(assistant, built, window, cx))
            });
            let workspace = workspace.downgrade();
            cx.spawn(async move |cx| {
                let opened = task.await.ok().map(|(window, _)| window);
                let _ = workspace.update(cx, |w, cx| {
                    w.popouts.assistant_coming = false;
                    let Some(window) = opened else {
                        return;
                    };
                    if w.layout.assistant_popped {
                        // Where it opened is where it comes back.
                        if let Ok(place) =
                            window.update(cx, |_, window, _| saved_window(window.window_bounds()))
                        {
                            if w.layout.assistant_window != Some(place) {
                                w.layout.assistant_window = Some(place);
                                w.save_layout(cx);
                            }
                        }
                        w.popouts.assistant = Some(window);
                        w.focus_assistant(cx);
                    } else {
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, _| window.remove_window());
                        });
                    }
                });
            })
            .detach();
        });
    }

    /// Its window's close button, ⌘W or ⇧⌘W: the assistant hides (⌘I
    /// shows it again, in the side panel).
    fn assistant_window_closed(&mut self, cx: &mut Context<Self>) {
        self.popouts.assistant = None;
        self.layout.assistant_popped = false;
        self.layout.assistant_open = false;
        self.assistant.update(cx, |a, cx| a.set_popped(false, cx));
        self.save_layout(cx);
        cx.notify();
    }

    /// The assistant's window moved or was resized: keep where it is.
    fn assistant_moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        let place = saved_window(window.window_bounds());
        if self.layout.assistant_window != Some(place) {
            self.layout.assistant_window = Some(place);
            self.layout_save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |this, cx| this.save_layout(cx));
            }));
        }
    }
}

/// The assistant's own window: its panel, edge to edge.
struct AssistantWindow {
    assistant: Entity<crate::assistant::Assistant>,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
}

impl AssistantWindow {
    fn new(
        assistant: Entity<crate::assistant::Assistant>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_bounds(window, |this: &mut Self, window, cx| {
            let _ = this
                .workspace
                .update(cx, |w, cx| w.assistant_moved(window, cx));
        })
        .detach();
        Self {
            assistant,
            workspace,
            focus: cx.focus_handle(),
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .workspace
            .update(cx, |w, cx| w.assistant_window_closed(cx));
        window.remove_window();
    }
}

impl Render for AssistantWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Workspace")
            .font_family(text::UI_FONT)
            .text_size(lt.body())
            .bg(lt.colors.panel)
            .text_color(lt.colors.text)
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| this.close(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .child(self.assistant.clone())
    }
}

/// A window's place, as the layout keeps it.
fn saved_window(bounds: WindowBounds) -> SavedWindow {
    let (state, b) = match bounds {
        WindowBounds::Windowed(b) => (WindowState::Normal, b),
        WindowBounds::Maximized(b) => (WindowState::Maximized, b),
        WindowBounds::Fullscreen(b) => (WindowState::FullScreen, b),
    };
    SavedWindow {
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        width: f32::from(b.size.width),
        height: f32::from(b.size.height),
        state,
    }
}

/// Where a pop-out opens: where it was, if that's still on a display;
/// otherwise [`SIZE`], a little in from the main window's corner.
fn popout_bounds(
    saved: Option<SavedWindow>,
    main: AnyWindowHandle,
    new: (f32, f32),
    min: (f32, f32),
    cx: &mut App,
) -> WindowBounds {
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
    if let Some(w) = saved.filter(|w| w.reachable(&displays)) {
        let bounds = Bounds::new(
            point(px(w.x), px(w.y)),
            size(px(w.width.max(min.0)), px(w.height.max(min.1))),
        );
        return match w.state {
            WindowState::Normal => WindowBounds::Windowed(bounds),
            WindowState::Maximized => WindowBounds::Maximized(bounds),
            WindowState::FullScreen => WindowBounds::Fullscreen(bounds),
        };
    }
    let from = main
        .update(cx, |_, window, _| window.bounds().origin)
        .unwrap_or_default();
    WindowBounds::Windowed(Bounds::new(
        point(from.x + px(80.), from.y + px(80.)),
        size(px(new.0), px(new.1)),
    ))
}

/// A pop-out window's content: a header and its tab's page.
pub(super) struct PopOutView {
    workspace: WeakEntity<Workspace>,
    key: Key,
    focus: FocusHandle,
    title: SharedString,
    _observe: Subscription,
}

impl PopOutView {
    fn new(
        workspace: &Entity<Workspace>,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(workspace, |_, _, cx| cx.notify());
        let moved = key.clone();
        cx.observe_window_bounds(window, move |this: &mut Self, window, cx| {
            let key = moved.clone();
            let _ = this
                .workspace
                .update(cx, |w, cx| w.popout_moved(&key, window, cx));
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            workspace: workspace.downgrade(),
            key,
            focus,
            title: SharedString::default(),
            _observe: observe,
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.clone();
        let close = self
            .workspace
            .update(cx, |w, cx| w.popout_should_close(&key, cx))
            .unwrap_or(true);
        if close {
            window.remove_window();
        }
    }
}

impl Render for PopOutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let key = self.key.clone();
        let parts = self
            .workspace
            .update(cx, |w, cx| w.popout_parts(&key, &lt, cx))
            .ok()
            .flatten();
        let Some(parts) = parts else {
            return div().size_full().bg(colors.bg).into_any_element();
        };
        if parts.title != self.title {
            self.title = parts.title.clone();
            window.set_window_title(&format!("{} — LibreTune", parts.title));
        }
        let lang = crate::i18n::language(cx);
        let workspace = self.workspace.clone();
        let docking = self.workspace.clone();
        let dock_key = self.key.clone();
        let header = TitleBar::new()
            .h(px(HEADER))
            .bg(colors.chrome)
            .border_color(colors.border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(8.))
                    .pr(px(10.))
                    .child(
                        Icon::empty()
                            .path(parts.icon)
                            .size(px(15.))
                            .text_color(colors.accent),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(parts.title),
                    )
                    .when_some(parts.busy, |row, what| {
                        row.child(crate::ui::busy_badge("popout-busy", what, &lt))
                    })
                    .child(div().flex_1())
                    .child(
                        burn_button(
                            "popout-burn",
                            true,
                            parts.connected,
                            parts.burning,
                            parts.unburned,
                            lang,
                            &lt,
                        )
                        .on_click(move |_, _, cx| {
                            let _ = workspace.update(cx, |w, cx| w.burn(cx));
                        }),
                    )
                    .child(
                        crate::ui::tool_button("popout-dock", icon::DOCK, "Dock")
                            .tooltip("Put it back in the main window")
                            .on_click(move |_, _, cx| {
                                let _ = docking.update(cx, |w, cx| w.dock(&dock_key, cx));
                            }),
                    ),
            );
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Workspace")
            .font_family(text::UI_FONT)
            .text_size(lt.body())
            .bg(colors.bg)
            .text_color(colors.text)
            // These are about this window, not the main one.
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| this.close(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .child(header)
            .child(div().flex_1().min_h_0().child(parts.body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{saved_window, SavedWindow, WindowState};
    use gpui_kit::{point, px, size, Bounds, WindowBounds};

    #[test]
    fn a_pop_outs_place_is_kept_as_the_main_windows_is() {
        let b = Bounds::new(point(px(10.), px(20.)), size(px(300.), px(200.)));
        assert_eq!(
            saved_window(WindowBounds::Maximized(b)),
            SavedWindow {
                x: 10.,
                y: 20.,
                width: 300.,
                height: 200.,
                state: WindowState::Maximized,
            }
        );
    }
}
