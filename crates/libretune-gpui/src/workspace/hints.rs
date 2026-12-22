//! Hints over the window: "Show me where" (Start Here) and the tour of the
//! window. A card points at the real control, the rest is dimmed, and the
//! control itself stays usable: pressing it is the way on.
//!
//! Controls say where they are with [`marked`] or [`spot`], which keep
//! their place as they're laid out. The workspace draws the overlay
//! (`Workspace::hints_overlay`, below).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::guide::GuideStep;

use crate::assets::icon;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::theme::text;
use crate::ui::{button, note, primary_button};
use crate::workspace::Workspace;

/// A control a hint can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spot {
    Projects,
    Burn,
    AutoTune,
    Log,
    /// Burn to Log, as one.
    Toolbar,
    Search,
    Sidebar,
    Tabs,
    Status,
    /// The status bar's connection.
    Link,
    /// The Log tab's Start Logging.
    Record,
}

/// Where the marked controls are, by window.
#[derive(Default)]
struct Spots {
    at: HashMap<(WindowId, Spot), Bounds<Pixels>>,
    /// A hint is up: a control that moves redraws it.
    showing: bool,
}

impl Global for Spots {}

/// Put in a `relative` element: keeps where that element is, as `spot`.
pub fn spot(spot: Spot) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let key = (window.window_handle().window_id(), spot);
            let spots = cx.default_global::<Spots>();
            if spots.at.insert(key, bounds) != Some(bounds) && spots.showing {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// `el`, its place kept as `at`.
pub fn marked(at: Spot, el: impl IntoElement) -> impl IntoElement {
    div().relative().flex_none().child(el).child(spot(at))
}

fn place_of(at: Spot, window: WindowId, cx: &App) -> Option<Bounds<Pixels>> {
    let spots = cx.try_global::<Spots>()?;
    let get = |s: Spot| spots.at.get(&(window, s)).copied();
    match at {
        Spot::Toolbar => Some(get(Spot::Burn)?.union(&get(Spot::Log)?)),
        other => get(other),
    }
}

/// What must be on screen before a hint can point at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    Nothing,
    Sidebar,
    LogTab,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hint {
    at: Spot,
    title: &'static str,
    body: &'static str,
    /// The shortcut that does the same.
    keys: Option<&'static str>,
    note: Option<&'static str>,
    before: Before,
}

const fn hint(at: Spot, title: &'static str, body: &'static str) -> Hint {
    Hint {
        at,
        title,
        body,
        keys: None,
        note: None,
        before: Before::Nothing,
    }
}

/// "Where things are": the window, once round.
const TOUR: [Hint; 5] = [
    Hint {
        keys: Some("view.search_sidebar"),
        before: Before::Sidebar,
        ..hint(
            Spot::Sidebar,
            "Your ECU's own menus",
            "Every table and setting its firmware has, grouped the way its definition groups \
             them. Type in the filter to find one, also by a field inside it.",
        )
    },
    hint(
        Spot::Toolbar,
        "What you do all the time",
        "Burn keeps your changes in the ECU. Undo and Redo walk through every change to the \
         tune. Dashboard, AutoTune and Log open their tabs.",
    ),
    hint(
        Spot::Tabs,
        "Everything opens in a tab",
        "Drag a tab to an edge to see two things side by side, or double-click it to give it a \
         window of its own. It all comes back the way you left it.",
    ),
    Hint {
        keys: Some("view.command_palette"),
        ..hint(
            Spot::Search,
            "Find anything",
            "One search for every table, setting, live channel and command. When you know what \
             you want but not where it is, start here.",
        )
    },
    hint(
        Spot::Status,
        "What the ECU is doing",
        "On the left, whether it's connected. Then the live readings (Settings › Status Bar \
         picks them), if a log is being recorded, and your next step.",
    ),
];

const LOG: [Hint; 2] = [
    Hint {
        keys: Some("log.record"),
        ..hint(
            Spot::Log,
            "Logs are here",
            "Log opens the recordings. The shortcut starts and stops one from anywhere, without \
             opening it.",
        )
    },
    Hint {
        keys: Some("log.record"),
        note: Some(
            "On a road? Have someone else watch the screen, or just drive and look afterwards.",
        ),
        before: Before::LogTab,
        ..hint(
            Spot::Record,
            "Press this to start, and again to stop",
            "The status bar shows the time while it records. Logs are kept with the project, so \
             there is nothing to save.",
        )
    },
];

const PROJECT: [Hint; 1] = [hint(
    Spot::Projects,
    "Projects are under the name",
    "Press it to switch between your projects, or to make or open one.",
)];

const CONNECT: [Hint; 1] = [Hint {
    keys: Some("app.connect"),
    ..hint(
        Spot::Link,
        "The connection is down here",
        "Press it to connect. It turns green when the ECU answers, and says so when the link is \
         lost.",
    )
}];

const AUTOTUNE: [Hint; 1] = [hint(
    Spot::AutoTune,
    "AutoTune is here",
    "It checks first what would get in its way. Then drive with it running, or press From a \
     Log… to use one you recorded.",
)];

const BURN: [Hint; 1] = [Hint {
    keys: Some("app.burn"),
    note: Some("Name a checkpoint after a good burn: File › Add Checkpoint…"),
    ..hint(
        Spot::Burn,
        "Burn keeps your changes",
        "It's filled while the ECU would lose something with the power off, and plain when \
         everything is kept.",
    )
}];

/// The hints for a step; none when its own button already leads there.
pub fn for_step(step: GuideStep) -> Option<&'static [Hint]> {
    Some(match step {
        GuideStep::Project => &PROJECT,
        GuideStep::Connect => &CONNECT,
        GuideStep::Sensors => return None,
        GuideStep::Log => &LOG,
        GuideStep::AutoTune => &AUTOTUNE,
        GuideStep::Burn => &BURN,
    })
}

/// The hints on screen.
pub struct Showing {
    hints: &'static [Hint],
    at: usize,
    tour: bool,
    since: Instant,
    focus: FocusHandle,
    back_to: Option<FocusHandle>,
}

/// A hint's card, and the gap to what it points at.
const WIDTH: f32 = 360.;
/// A generous guess at its height, to choose a side.
const HEIGHT: f32 = 250.;
const GAP: f32 = 14.;
const EDGE: f32 = 12.;

/// Where the card goes: its left, and its top or its bottom, in px from
/// that side of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    left: f32,
    top: Option<f32>,
    bottom: Option<f32>,
}

/// Beside what the hint points at: under it, else over it; next to
/// something as tall as the window (the sidebar).
fn place(hole: Option<(f32, f32, f32, f32)>, view: (f32, f32)) -> Place {
    let (vw, vh) = view;
    let within = |left: f32| left.min(vw - WIDTH - EDGE).max(EDGE);
    let Some((x, y, w, h)) = hole else {
        return Place {
            left: within((vw - WIDTH) / 2.),
            top: Some((vh * 0.3).max(EDGE)),
            bottom: None,
        };
    };
    let below = y + h + GAP;
    if below + HEIGHT <= vh {
        return Place {
            left: within(x + w / 2. - WIDTH / 2.),
            top: Some(below),
            bottom: None,
        };
    }
    if y - GAP - HEIGHT >= 0. {
        return Place {
            left: within(x + w / 2. - WIDTH / 2.),
            top: None,
            bottom: Some(vh - y + GAP),
        };
    }
    let right = x + w + GAP;
    let left = if right + WIDTH + EDGE <= vw {
        right
    } else {
        x - GAP - WIDTH
    };
    Place {
        left: within(left),
        top: Some((y + 40.).min(vh - HEIGHT).max(EDGE)),
        bottom: None,
    }
}

impl Workspace {
    /// The tour of the window ("Tour the window", Help).
    pub fn show_tour(&mut self, cx: &mut Context<Self>) {
        self.show_hints(&TOUR, true, cx);
    }

    /// "Show me where" for a step.
    pub fn show_step(&mut self, step: GuideStep, cx: &mut Context<Self>) {
        if let Some(hints) = for_step(step) {
            self.show_hints(hints, false, cx);
        }
    }

    fn show_hints(&mut self, hints: &'static [Hint], tour: bool, cx: &mut Context<Self>) {
        // They point at the window with something open in it.
        if self.nothing_open() {
            notify::toast(
                self.window,
                Toast::Info,
                "Open a project or the demo first.",
                cx,
            );
            return;
        }
        self.leave_settings_window(cx);
        let handle = self.window;
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    let focus = cx.focus_handle();
                    w.hints = Some(Showing {
                        hints,
                        at: 0,
                        tour,
                        since: Instant::now(),
                        focus: focus.clone(),
                        back_to: window.focused(cx),
                    });
                    window.focus(&focus, cx);
                    w.hint_arrives(window, cx);
                });
            });
        });
    }

    /// The hint at hand is new: bring up what it points at. Every place is
    /// asked again, so one no longer on screen isn't pointed at.
    fn hint_arrives(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.hints else {
            return;
        };
        s.since = Instant::now();
        let before = s.hints[s.at].before;
        let id = window.window_handle().window_id();
        let spots = cx.default_global::<Spots>();
        spots.at.retain(|(w, _), _| *w != id);
        spots.showing = true;
        match before {
            Before::Nothing => {}
            Before::Sidebar => self.show_sidebar(true, cx),
            Before::LogTab => self.open_log(cx),
        }
        cx.notify();
        window.refresh();
    }

    /// The next hint, or `back` to the one before; past the last, done.
    pub(crate) fn step_hint(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.hints else {
            return;
        };
        if back {
            s.at = s.at.saturating_sub(1);
        } else if s.at + 1 < s.hints.len() {
            s.at += 1;
        } else {
            self.stop_hints(window, cx);
            return;
        }
        self.hint_arrives(window, cx);
    }

    fn stop_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.hints.take() else {
            return;
        };
        cx.default_global::<Spots>().showing = false;
        // Not away from what the hint's own control just opened.
        if s.focus.is_focused(window) {
            if let Some(f) = &s.back_to {
                window.focus(f, cx);
            }
        }
        cx.notify();
    }

    /// The dimmed window with a hole at the control, and the hint's card.
    pub(crate) fn hints_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let s = self.hints.as_ref()?;
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let hint = s.hints[s.at];
        let (at, of, tour) = (s.at, s.hints.len(), s.tour);
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let bounds = place_of(hint.at, window.window_handle().window_id(), cx);
        // Not laid out yet (its tab is just opening): only dim, so that the
        // card doesn't jump.
        let waiting = bounds.is_none() && s.since.elapsed() < Duration::from_millis(400);
        if waiting {
            window.request_animation_frame();
        }
        let hole = bounds.map(|b| {
            // A little room around small controls; none past the window.
            let room = 4.;
            let x = (f32::from(b.origin.x) - room).max(0.);
            let y = (f32::from(b.origin.y) - room).max(0.);
            let right = (f32::from(b.right()) + room).min(vw);
            let bottom = (f32::from(b.bottom()) + room).min(vh);
            (x, y, (right - x).max(0.), (bottom - y).max(0.))
        });
        let shade = |x: f32, y: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(0.)))
                .h(px(h.max(0.)))
                .occlude()
                .bg(hsla(0., 0., 0., 0.55))
        };
        let shades = match hole {
            Some((x, y, w, h)) => vec![
                shade(0., 0., vw, y),
                shade(0., y + h, vw, vh - y - h),
                shade(0., y, x, h),
                shade(x + w, y, vw - x - w, h),
            ],
            None => vec![shade(0., 0., vw, vh)],
        };
        let ring = hole.map(|(x, y, w, h)| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .rounded(px(8.))
                .border_2()
                .border_color(colors.accent)
        });
        // Pressing the control a step points at is doing it: on to the
        // next. (The tour only looks: there it can be tried.)
        let pressed = (!tour).then_some(bounds).flatten().map(|b| {
            let this = cx.entity().downgrade();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || e.button != MouseButton::Left
                            || !b.contains(&e.position)
                        {
                            return;
                        }
                        let this = this.clone();
                        // After the control's own click.
                        window.defer(cx, move |window, cx| {
                            let _ = this.update(cx, |w, cx| w.step_hint(false, window, cx));
                        });
                    });
                },
            )
            .absolute()
            .size_0()
        });
        let keys = hint
            .keys
            .and_then(|id| crate::keys::Shown::now(cx).first(id));
        let spot = place(hole, (vw, vh));
        let last = at + 1 == of;
        let card = (!waiting).then(|| {
            v_flex()
                .absolute()
                .left(px(spot.left))
                .when_some(spot.top, |c, t| c.top(px(t)))
                .when_some(spot.bottom, |c, b| c.bottom(px(b)))
                .w(px(WIDTH))
                .occlude()
                .p(px(16.))
                .gap(px(8.))
                .rounded(px(12.))
                .bg(colors.overlay)
                .border_1()
                .border_color(colors.border_strong)
                .shadow_lg()
                .child(
                    h_flex()
                        .text_size(lt.text(text::CAPTION))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.accent)
                                .child(if tour {
                                    "Where things are"
                                } else {
                                    "Show me where"
                                }),
                        )
                        .when(of > 1, |r| {
                            r.child(
                                div()
                                    .ml_auto()
                                    .text_color(colors.faint)
                                    .child(format!("{} of {of}", at + 1)),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(lt.text(text::TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(hint.title),
                )
                .child(
                    div()
                        .text_size(lt.text(text::BODY))
                        .text_color(colors.muted)
                        .line_height(relative(1.5))
                        .child(hint.body),
                )
                .children(keys.map(|keys| {
                    h_flex()
                        .gap(px(8.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child("Shortcut")
                        .child(
                            div()
                                .px(px(7.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(colors.border_strong)
                                .bg(colors.raised)
                                .text_color(colors.text)
                                .child(keys),
                        )
                }))
                .children(hint.note.map(|n| note(n, &lt)))
                .child(
                    h_flex()
                        .pt(px(6.))
                        .gap(px(8.))
                        .when(!last, |r| {
                            r.child(
                                button("hint-stop", if tour { "End tour" } else { "Stop" })
                                    .ghost()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.stop_hints(window, cx)
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when(at > 0, |r| {
                            r.child(
                                button("hint-back", "Back")
                                    .icon(Icon::empty().path(icon::BACK))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.step_hint(true, window, cx)
                                    })),
                            )
                        })
                        .child(
                            primary_button("hint-next", if last { "Done" } else { "Next" })
                                .icon(Icon::empty().path(if last {
                                    icon::CHECK
                                } else {
                                    icon::CHEVRON_RIGHT
                                }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.step_hint(false, window, cx)
                                })),
                        ),
                )
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .track_focus(&s.focus)
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    match e.keystroke.key.as_str() {
                        "escape" => this.stop_hints(window, cx),
                        "enter" | "right" => this.step_hint(false, window, cx),
                        "left" => this.step_hint(true, window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .children(shades)
                .children(ring)
                .children(pressed)
                .children(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{for_step, place, EDGE, GAP, HEIGHT, TOUR, WIDTH};
    use libretune_backend::guide::GuideStep;
    use libretune_core::hotkeys::SHORTCUTS;

    const VIEW: (f32, f32) = (1440., 900.);

    #[test]
    fn a_card_goes_under_what_it_points_at_and_stays_in_the_window() {
        let p = place(Some((680., 10., 70., 30.)), VIEW);
        assert_eq!((p.top, p.bottom), (Some(40. + GAP), None));
        assert_eq!(p.left, 715. - WIDTH / 2.);
        // At the right edge it moves in.
        let p = place(Some((1380., 10., 50., 30.)), VIEW);
        assert_eq!(p.left, 1440. - WIDTH - EDGE);
    }

    #[test]
    fn over_the_status_bar_and_beside_the_sidebar() {
        let p = place(Some((0., 872., 1440., 28.)), VIEW);
        assert_eq!((p.top, p.bottom), (None, Some(28. + GAP)));
        let p = place(Some((0., 52., 240., 820.)), VIEW);
        assert_eq!(p.left, 240. + GAP);
        // With the sidebar on the right, on its left.
        let p = place(Some((1200., 52., 240., 820.)), VIEW);
        assert_eq!(p.left, 1200. - GAP - WIDTH);
        assert!(p.top.unwrap() + HEIGHT <= 900.);
    }

    #[test]
    fn hints_name_real_shortcuts() {
        let steps = GuideStep::ALL.into_iter().filter_map(for_step).flatten();
        for h in TOUR.iter().chain(steps) {
            assert!(!h.title.is_empty() && !h.body.is_empty());
            if let Some(id) = h.keys {
                assert!(SHORTCUTS.iter().any(|s| s.id == id), "{id}");
            }
        }
    }
}
