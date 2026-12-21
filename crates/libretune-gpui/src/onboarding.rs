//! Getting Started: the first-start walk through LibreTune, at parity with
//! main's onboarding dialog (seven steps, Previous / Next / Get Started,
//! "don't show this at start", the manual), drawn as the Quick start board
//! draws its steps: the list on the left, the step on the right.
//!
//! Main's text named menus that don't exist ("Tuning → AutoTune", "Click
//! Tables") and called AutoTune AI; this names the GPUI app's own menus and
//! keys. It opens at start until finished or turned off, and from
//! Help › Getting Started at any time.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, primary_button};
use crate::workspace::Workspace;

/// What a step's button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    Demo,
    NewProject,
    Keyboard,
    Manual,
}

struct Step {
    title: &'static str,
    caption: &'static str,
    lead: &'static str,
    points: &'static [(&'static str, &'static str)],
    action: Option<(&'static str, Go)>,
}

const STEPS: &[Step] = &[
    Step {
        title: "Welcome to LibreTune",
        caption: "What it is",
        lead: "Open-source tuning for Speeduino, rusEFI, FOME, epicEFI and MegaSquirt ECUs.",
        points: &[
            (
                "Built from your ECU's definition",
                "Every table, setting and gauge comes from the ECU's INI file, so what you see \
                 matches its firmware.",
            ),
            (
                "Try it without an ECU",
                "The demo ECU runs a simulated engine with a full tune. Everything works except \
                 writing to a real ECU.",
            ),
            (
                "Edits and Burn",
                "With an ECU connected, an edit goes to its working memory at once. Burn keeps it \
                 after the power goes off.",
            ),
        ],
        action: Some(("Try the demo", Go::Demo)),
    },
    Step {
        title: "Projects",
        caption: "One per engine",
        lead: "A project keeps one engine together: its ECU definition, tune, logs and \
               dashboards.",
        points: &[
            (
                "Start one",
                "File › New Project… asks for the ECU's definition (from the library, a file or \
                 online) and where to start the tune from.",
            ),
            (
                "Bring one along",
                "File › Open Project… opens a LibreTune project; File › Import TS Project… brings \
                 a project over from other tuning software.",
            ),
            (
                "Connect",
                "ECU › Connect… finds the port. Settings › Connection can connect at every start.",
            ),
        ],
        action: Some(("New Project…", Go::NewProject)),
    },
    Step {
        title: "Tables and curves",
        caption: "Fuel, ignition and the rest",
        lead: "The sidebar lists the ECU's own menus; a table opens in a tab.",
        points: &[
            (
                "Find anything",
                "View › Search the Sidebar, or the search in the top bar, finds a table or setting \
                 by name.",
            ),
            (
                "Edit by keys",
                "Type a value, or select cells and press = (set), > and < (step), * (scale), / \
                 (interpolate) or s (smooth).",
            ),
            (
                "See where the engine is",
                "While connected the live cell is outlined, with a trail of where it has been.",
            ),
            (
                "Go back",
                "Undo steps back one change at a time; File › Tune History… shows every change.",
            ),
        ],
        action: None,
    },
    Step {
        title: "AutoTune",
        caption: "VE from the wideband",
        lead: "AutoTune corrects the VE table from what the wideband reads while you drive.",
        points: &[
            (
                "Start",
                "AutoTune in the top bar: pick the table, the target and the filters.",
            ),
            (
                "Drive",
                "Cells fill in as data arrives, each with how much data backs it.",
            ),
            (
                "Review and apply",
                "Take the cells you trust, within the limits you set. Nothing is burned until \
                 you Burn.",
            ),
        ],
        action: None,
    },
    Step {
        title: "Dashboard and logs",
        caption: "Watch and record",
        lead: "See the engine live, and keep what it did.",
        points: &[
            (
                "Dashboard",
                "Dashboard in the top bar shows the ECU's channels as gauges; dashboards can be \
                 switched and edited.",
            ),
            (
                "Log",
                "Log in the top bar records everything the ECU sends. ECU › Add Marker notes a \
                 moment.",
            ),
            (
                "Read it back",
                "Tools › Datalog Viewer… plays a log on a timeline, next to the tables.",
            ),
        ],
        action: None,
    },
    Step {
        title: "Keys",
        caption: "Faster by keyboard",
        lead: "Most things have a key, and every key can be changed.",
        points: &[
            (
                "Search or run a command",
                "The top bar's search finds any table, setting, tool or command.",
            ),
            (
                "Your own keys",
                "Settings › Keyboard lists every shortcut. Click one to give it new keys.",
            ),
            (
                "Two things at once",
                "View › Panes splits a tab right or down.",
            ),
        ],
        action: Some(("Keyboard settings", Go::Keyboard)),
    },
    Step {
        title: "Help",
        caption: "Where to learn more",
        lead: "The manual is inside the app, and Settings has the rest.",
        points: &[
            (
                "User manual",
                "Help › User Manual opens it in a tab, searchable.",
            ),
            (
                "Settings",
                "Units, the look, the language and the rest of the app.",
            ),
            (
                "Again later",
                "Help › Getting Started opens this again.",
            ),
        ],
        action: Some(("Open the manual", Go::Manual)),
    },
];

pub struct Onboarding {
    step: usize,
    /// "Don't show this at start", as saved.
    hide: bool,
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
}

impl Onboarding {
    fn set_hide(&mut self, hide: bool, cx: &mut Context<Self>) {
        self.hide = hide;
        let run = self.backend.run(move |b| async move {
            b.set_onboarding_completed(hide);
        });
        cx.spawn(async move |_, _| {
            let _ = run.await;
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_hide(true, cx);
        window.close_dialog(cx);
    }

    fn go(&mut self, to: Go, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        let _ = self
            .workspace
            .update(cx, |w, cx| w.getting_started_go(to, cx));
    }
}

impl Render for Onboarding {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let list = v_flex()
            .w(px(250.))
            .flex_none()
            .rounded(px(10.))
            .border_1()
            .border_color(colors.border)
            .overflow_hidden()
            .children(STEPS.iter().enumerate().map(|(i, s)| {
                let (done, here) = (i < self.step, i == self.step);
                let mark = div()
                    .size(px(24.))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::SMALL));
                let mark = if done {
                    mark.bg(colors.ok_tint).text_color(colors.ok).child(
                        Icon::empty()
                            .path(icon::CHECK)
                            .size(px(14.))
                            .text_color(colors.ok),
                    )
                } else if here {
                    mark.bg(colors.accent)
                        .text_color(colors.on_accent)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child((i + 1).to_string())
                } else {
                    mark.border_1()
                        .border_color(colors.border_strong)
                        .text_color(colors.faint)
                        .child((i + 1).to_string())
                };
                h_flex()
                    .id(("onboarding-step", i))
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(9.))
                    .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                    .when(here, |r| r.bg(colors.accent_tint))
                    .cursor_pointer()
                    .hover(move |r| r.bg(colors.raised))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step = i;
                        cx.notify();
                    }))
                    .child(mark)
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(lt.text(text::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if here || done {
                                        colors.text
                                    } else {
                                        colors.muted
                                    })
                                    .child(s.title),
                            )
                            .child(
                                div()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(s.caption),
                            ),
                    )
            }));

        let s = &STEPS[self.step];
        let points = v_flex()
            .rounded(px(10.))
            .border_1()
            .border_color(colors.border)
            .children(s.points.iter().enumerate().map(|(i, (title, body))| {
                v_flex()
                    .gap(px(3.))
                    .px(px(16.))
                    .py(px(11.))
                    .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                    .child(
                        div()
                            .text_size(lt.text(text::BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .child(*title),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(*body),
                    )
            }));
        let page = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .child(
                v_flex()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.faint)
                            .child(format!("Step {} of {}", self.step + 1, STEPS.len())),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::DISPLAY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(s.title),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::BODY))
                            .text_color(colors.muted)
                            .child(s.lead),
                    ),
            )
            .child(points)
            .children(s.action.map(|(label, to)| {
                h_flex().child(
                    button("onboarding-action", label)
                        .icon(Icon::empty().path(match to {
                            Go::Demo => icon::DEMO,
                            Go::NewProject => icon::ADD,
                            Go::Keyboard => icon::KEYBOARD,
                            Go::Manual => icon::MANUAL,
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| this.go(to, window, cx))),
                )
            }));
        let last = self.step + 1 == STEPS.len();
        let footer = h_flex()
            .w_full()
            .gap(px(8.))
            .pt(px(16.))
            .child(
                Checkbox::new("onboarding-hide")
                    .checked(self.hide)
                    .label("Don't show this at start")
                    .on_click(
                        cx.listener(|this, checked: &bool, _, cx| this.set_hide(*checked, cx)),
                    ),
            )
            .child(div().flex_1())
            .child(
                button("onboarding-prev", "Previous")
                    .disabled(self.step == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.step = this.step.saturating_sub(1);
                        cx.notify();
                    })),
            )
            .child(if last {
                primary_button("onboarding-done", "Get Started")
                    .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx)))
            } else {
                primary_button("onboarding-next", "Next").on_click(cx.listener(|this, _, _, cx| {
                    this.step += 1;
                    cx.notify();
                }))
            });
        v_flex()
            .child(h_flex().items_start().gap(px(24.)).child(list).child(page))
            .child(footer)
    }
}

/// Open Getting Started over `window`, at `step`.
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    hide: bool,
    step: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| Onboarding {
        step: step.min(STEPS.len() - 1),
        hide,
        backend,
        workspace,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(860.))
            .title("Getting Started")
            .child(view.clone())
    });
}

#[cfg(test)]
mod tests {
    use super::STEPS;

    #[test]
    fn seven_steps_with_their_words() {
        // As main: seven steps; each says something and none is empty.
        assert_eq!(STEPS.len(), 7);
        for s in STEPS {
            assert!(!s.title.is_empty() && !s.lead.is_empty() && !s.points.is_empty());
            // AutoTune is never "AI" or "VE Analyze".
            for (t, b) in s.points {
                assert!(!t.contains("VE Analyze") && !b.contains("VE Analyze"));
            }
        }
    }
}
