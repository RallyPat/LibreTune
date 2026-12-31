//! Start Here (Help › Start Here, and by itself the first time a project
//! opens until it's finished or turned off): the way from a first start to
//! a tuned engine, as the "Guide · Start here" board has it.
//!
//! On the left the steps, which tick themselves (`libretune_backend::guide`
//! works them out from what the project has), and ways to look around. On
//! the right the step picked: what it's for, what it needs, what happens,
//! and the button that does it. The sensor check is a page of its own here:
//! each reading beside what it should be with the engine off
//! (`libretune_core::sensor_check`).

use std::collections::HashMap;

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::channels::ChannelInfo;
use libretune_backend::guide::{Guide, GuideStep, StepState};
use libretune_core::sensor_check::{self, Reason, Sensor, Verdict};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::readouts::shown;
use crate::theme::text;
use crate::ui::{
    button, divided, note, page_heading, primary_button, progress, section_box, section_header,
    step_row, tool_button, warn_note, StepMark,
};
use crate::units::Units;
use crate::workspace::Workspace;

/// What a button here does, in the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Demo,
    NewProject,
    OpenProject,
    Connect,
    Record,
    OpenLog,
    AutoTune,
    Burn,
    Checkpoint,
    Manual,
    Assistant,
    /// Search or run a command, with these words typed.
    Find(&'static str),
    /// The tour of the window.
    Tour,
    /// Point at the control a step is done with.
    Show(GuideStep),
    /// A tool of the Tools menu, by id.
    Tool(&'static str),
}

/// A step's words. The app's own, so they say what is on the screen.
struct Words {
    title: &'static str,
    todo: &'static str,
    time: &'static str,
    lead: &'static str,
    need: &'static [(&'static str, &'static str)],
    happens: &'static [&'static str],
}

fn words(step: GuideStep) -> Words {
    match step {
        GuideStep::Project => Words {
            title: "Make a project",
            todo: "One per engine",
            time: "2 min",
            lead: "A project keeps one engine together: its ECU's definition, tune, logs and \
                   dashboards. Everything you change is kept in it as you go.",
            need: &[(icon::DEFINITIONS, "The ECU, or its definition file (.ini)")],
            happens: &[
                "New Project asks the ECU what it is, or you pick a definition",
                "The project opens with the ECU's own menus in the sidebar",
            ],
        },
        GuideStep::Connect => Words {
            title: "Connect to the ECU",
            todo: "Over USB, Bluetooth or Wi-Fi",
            time: "2 min",
            lead: "Connecting reads the tune out of the ECU and starts the live readings. \
                   Nothing is written to it until you change something.",
            need: &[
                (icon::USB, "The ECU plugged in"),
                (
                    icon::COMMAND,
                    "Ignition on, if it doesn't run from USB alone",
                ),
            ],
            happens: &[
                "LibreTune finds the port the ECU answers on",
                "Its firmware is checked against the project's definition",
                "The tune is read, and the readings start",
            ],
        },
        GuideStep::Sensors => Words {
            title: "Check the sensors",
            todo: "Ignition on, engine off",
            time: "5 min",
            lead: "Before the engine runs, make sure the ECU reads the world the way it is. A \
                   coolant sensor set to the wrong type can read 40 °C on a cold engine, and \
                   the ECU then fuels for the wrong temperature.",
            need: &[
                (icon::CONNECTION, "The ECU connected"),
                (icon::COMMAND, "Ignition on, engine off"),
                ("icons/thermometer.svg", "A cold engine, if you can"),
            ],
            happens: &[
                "Each reading shows beside what it should be",
                "A wrong one leads to the setting that fixes it",
                "You press the throttle once, to see it reach the end",
            ],
        },
        GuideStep::Log => Words {
            title: "Record a first log",
            todo: "Drive with Log on",
            time: "15 min",
            lead: "Start logging, then drive: idle for a while, cruise at a few steady speeds, \
                   and make slow pulls through the gears. AutoTune learns from the cells the \
                   engine sits in again and again, so smooth driving beats fast driving.",
            need: &[
                (icon::CONNECTION, "The ECU connected, the engine warm"),
                (icon::GAUGE, "A wideband, for AutoTune later"),
            ],
            happens: &[
                "The status bar counts the time while it records",
                "Stop logging and the log is kept with the project",
                "The Log tab plays it back beside the tables",
            ],
        },
        GuideStep::AutoTune => Words {
            title: "Let AutoTune fix the VE table",
            todo: "From the log, or live while you drive",
            time: "20 min",
            lead: "AutoTune compares what the wideband read with the target, and works out \
                   what the VE table should have said. You look over every change before any \
                   is taken.",
            need: &[
                (icon::LOG, "A log, or the engine running"),
                (icon::GAUGE, "A wideband the ECU reads"),
            ],
            happens: &[
                "It checks first what would get in its way, and offers to fix it",
                "Cells fill in, each with how much data backs it",
                "You take the changes you trust",
            ],
        },
        GuideStep::Burn => Words {
            title: "Burn and name a checkpoint",
            todo: "So the ECU keeps it with the power off",
            time: "1 min",
            lead: "Changes go to the ECU's working memory at once, which it forgets with the \
                   ignition off. Burn makes them last. A checkpoint gives this tune a name you \
                   can come back to.",
            need: &[(icon::CONNECTION, "The ECU connected")],
            happens: &[
                "Burn writes the tune to the ECU's permanent memory",
                "The checkpoint shows in File › Tune History",
            ],
        },
    }
}

/// The step as the status bar's "Next: …" says it.
pub fn next_label(step: GuideStep) -> &'static str {
    match step {
        GuideStep::Project => "make a project",
        GuideStep::Connect => "connect to the ECU",
        GuideStep::Sensors => "check the sensors",
        GuideStep::Log => "record a first log",
        GuideStep::AutoTune => "let AutoTune fix the VE table",
        GuideStep::Burn => "burn and name a checkpoint",
    }
}

/// How the tab was left (`ViewState.guide`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedGuide {
    /// The step picked, when it isn't the next one.
    pub step: Option<GuideStep>,
    /// On the sensor check's page.
    pub sensors: bool,
}

/// A reading as the sensor check shows it.
#[derive(Debug, Clone, PartialEq)]
struct Reading {
    text: String,
    verdict: Verdict,
}

pub struct GuideView {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    guide: Option<Guide>,
    picked: Option<GuideStep>,
    checking: bool,
    /// A log is being recorded: its step's button stops it.
    recording: bool,
    readings: HashMap<Sensor, Reading>,
    /// The most the throttle has read while the check is open, in %.
    widest: Option<f64>,
    scroll: ScrollHandle,
}

impl GuideView {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        guide: Option<Guide>,
        saved: Option<SavedGuide>,
    ) -> Self {
        let saved = saved.unwrap_or_default();
        Self {
            backend,
            workspace,
            guide,
            picked: saved.step,
            checking: saved.sensors,
            recording: false,
            readings: HashMap::new(),
            widest: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn saved_state(&self) -> SavedGuide {
        SavedGuide {
            step: self.picked,
            sensors: self.checking,
        }
    }

    /// How far the project is now. A picked step that was just done gives
    /// way to the next one.
    pub fn set_guide(&mut self, guide: Option<Guide>, cx: &mut Context<Self>) {
        if self.guide == guide {
            return;
        }
        if let (Some(p), Some(old), Some(new)) = (self.picked, &self.guide, &guide) {
            if old.state(p) != Some(StepState::Done) && new.state(p) == Some(StepState::Done) {
                self.picked = None;
            }
        }
        self.guide = guide;
        cx.notify();
    }

    pub fn set_recording(&mut self, now: bool, cx: &mut Context<Self>) {
        if self.recording != now {
            self.recording = now;
            cx.notify();
        }
    }

    /// Show `step` (the status bar's chip, a debug run).
    pub fn show(&mut self, step: Option<GuideStep>, checking: bool, cx: &mut Context<Self>) {
        self.picked = step;
        self.checking = checking;
        self.widest = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// The live stream: the sensor check's readings.
    pub fn set_live(
        &mut self,
        values: &HashMap<String, f64>,
        channels: &[ChannelInfo],
        cx: &mut Context<Self>,
    ) {
        if !self.checking {
            return;
        }
        let prefs = Units::get(cx);
        let read = |s: Sensor| {
            let name = s.channel(channels.iter().map(|c| c.name.as_str()))?;
            let units = &channels.iter().find(|c| c.name == name)?.units;
            let value = *values.get(name)?;
            Some((value, units.as_str(), s.canonical(value, units)))
        };
        let air = read(Sensor::Air).map(|(_, _, v)| v);
        let turning = read(Sensor::Speed).is_some_and(|(_, _, v)| v >= 1.0);
        let mut now = HashMap::new();
        for s in Sensor::ALL {
            if let Some((value, units, v)) = read(s) {
                let (value, units) = shown(Some(value), units, None, &prefs);
                now.insert(
                    s,
                    Reading {
                        text: format!("{value} {units}").trim_end().to_string(),
                        verdict: sensor_check::check(s, v, air, turning),
                    },
                );
            }
        }
        let widest = match (read(Sensor::Throttle), self.widest) {
            (Some((_, _, v)), Some(w)) => Some(v.max(w)),
            (Some((_, _, v)), None) => Some(v),
            (None, w) => w,
        };
        if now != self.readings || widest.map(f64::round) != self.widest.map(f64::round) {
            self.readings = now;
            cx.notify();
        }
        self.widest = widest;
    }

    /// The step on the right: the one picked, else the next, else the last.
    fn step(&self) -> GuideStep {
        let Some(g) = &self.guide else {
            return GuideStep::Project;
        };
        self.picked
            .filter(|p| g.state(*p).is_some())
            .or(g.next())
            .or(g.steps.last().map(|(s, _)| *s))
            .unwrap_or(GuideStep::Project)
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        // The workspace may update this view: after this update is over.
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |w, cx| w.guide_act(act, cx));
        });
    }

    /// Save a step's outcome, then ask how far the project is.
    fn settle(&mut self, step: GuideStep, done: bool, skip: bool, cx: &mut Context<Self>) {
        let saved = self.backend.run(move |b| async move {
            if done {
                b.guide_done(step).await
            } else {
                b.guide_skip(step, skip).await
            }
        });
        self.picked = None;
        self.checking = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
        let workspace = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let _ = saved.await;
            let _ = workspace.update(cx, |w, cx| w.refresh_guide(cx));
        })
        .detach();
    }

    /// What a done step found, for the line under its name.
    fn detail(&self, step: GuideStep, state: StepState) -> String {
        let Some(g) = &self.guide else {
            return String::new();
        };
        if state == StepState::Skipped {
            return "Skipped".into();
        }
        if state == StepState::Todo {
            return words(step).todo.into();
        }
        match step {
            GuideStep::Project => match &g.project {
                Some((name, signature)) => format!("{name} · {signature}"),
                None => "The demo ECU, a simulated engine".into(),
            },
            GuideStep::Connect if g.demo => "The demo is always connected".into(),
            GuideStep::Connect => match &g.port {
                Some((port, baud)) => format!("{port} at {baud}"),
                None => "The ECU has answered".into(),
            },
            GuideStep::Sensors => "Checked".into(),
            GuideStep::Log => match g.logs {
                0 => "Recorded".into(),
                1 => "1 log".into(),
                n => format!("{n} logs"),
            },
            GuideStep::AutoTune => "Changes taken into the table".into(),
            GuideStep::Burn => "Burned, with a checkpoint to go back to".into(),
        }
    }

    fn steps(&self, g: &Guide, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let here = self.step();
        let next = g.next();
        section_box(lt)
            .child(
                section_header("From first start to a tuned engine", lt).child(
                    div()
                        .ml_auto()
                        .text_size(lt.text(text::CAPTION))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(lt.colors.faint)
                        .child(match g.steps.len() - g.behind() {
                            0 => "All done".to_string(),
                            n => format!("{n} to go"),
                        }),
                ),
            )
            .child(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .child(progress(g.behind() as f32 / g.steps.len() as f32, true, lt))
                    .child(
                        div()
                            .pt(px(9.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.faint)
                            .child("The list ticks itself as you go. Do the steps in any order."),
                    ),
            )
            .children(g.steps.iter().enumerate().map(|(i, &(step, state))| {
                let mark = match state {
                    StepState::Done => StepMark::Done,
                    StepState::Skipped => StepMark::Skipped,
                    StepState::Todo if next == Some(step) => StepMark::Now,
                    StepState::Todo => StepMark::Todo,
                };
                let time = (state == StepState::Todo).then(|| {
                    div()
                        .flex_none()
                        .text_size(lt.text(text::CAPTION))
                        .text_color(lt.colors.faint)
                        .child(words(step).time)
                        .into_any_element()
                });
                div().border_t_1().border_color(lt.colors.border).child(
                    step_row(
                        ("guide-step", i),
                        i + 1,
                        mark,
                        words(step).title,
                        self.detail(step, state),
                        time,
                        here == step,
                        lt,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show(Some(step), false, cx);
                    })),
                )
            }))
    }

    /// "Find your way around": the search, the assistant, the demo.
    fn around(&self, g: &Guide, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let mut rows: Vec<(&'static str, &'static str, Act)> = vec![
            (icon::TOUR, "Tour the window", Act::Tour),
            (
                icon::SEARCH,
                "Find any table, setting or command",
                Act::Find(""),
            ),
            (
                icon::ASSISTANT,
                "Ask the assistant about your tune",
                Act::Assistant,
            ),
        ];
        if g.demo {
            rows.push((
                icon::ADD,
                "Make a project for your own engine",
                Act::NewProject,
            ));
        } else {
            rows.push((icon::DEMO, "Practise on the demo ECU", Act::Demo));
        }
        let keys = crate::keys::Shown::now(cx).first("view.command_palette");
        section_box(lt)
            .child(section_header("Find your way around", lt))
            .children(rows.into_iter().enumerate().map(|(i, (path, label, act))| {
                divided(
                    i,
                    h_flex()
                        .id(("guide-around", i))
                        .gap(px(10.))
                        .px(px(16.))
                        .py(px(10.))
                        .cursor_pointer()
                        .hover(move |r| r.bg(colors.raised))
                        .text_size(lt.text(text::BODY))
                        .child(
                            Icon::empty()
                                .path(path)
                                .size(px(16.))
                                .text_color(colors.faint),
                        )
                        .child(div().flex_1().min_w_0().child(label))
                        .child(match (&act, &keys) {
                            (Act::Find(_), Some(keys)) => div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(keys.clone())
                                .into_any_element(),
                            _ => Icon::empty()
                                .path(icon::CHEVRON_RIGHT)
                                .size(px(14.))
                                .text_color(colors.faint)
                                .into_any_element(),
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.act(act, cx))),
                    lt,
                )
            }))
    }

    /// What the step needs, or what happens in it.
    fn list(title: &'static str, rows: Vec<AnyElement>, lt: &Lt) -> Div {
        section_box(lt)
            .w_auto()
            .flex_1()
            .min_w(px(240.))
            .px(px(16.))
            .py(px(14.))
            .gap(px(9.))
            .child(
                div()
                    .text_size(lt.text(text::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(lt.colors.muted)
                    .child(title),
            )
            .children(rows)
    }

    fn step_page(&self, g: &Guide, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let step = self.step();
        let w = words(step);
        let state = g.state(step).unwrap_or(StepState::Todo);
        let number = g.steps.iter().position(|(s, _)| *s == step).unwrap_or(0) + 1;
        let over = match state {
            StepState::Done => format!("Step {number} of {} · done", g.steps.len()),
            StepState::Skipped => format!("Step {number} of {} · skipped", g.steps.len()),
            StepState::Todo => format!("Step {number} of {} · about {}", g.steps.len(), w.time),
        };
        let line = |lead: AnyElement, body: &'static str| {
            h_flex()
                .items_start()
                .gap(px(10.))
                .text_size(lt.text(text::BODY))
                .line_height(relative(1.45))
                .child(lead)
                .child(div().flex_1().min_w_0().child(body))
                .into_any_element()
        };
        let need = w
            .need
            .iter()
            .map(|(path, body)| {
                line(
                    Icon::empty()
                        .path(*path)
                        .size(px(16.))
                        .mt(px(1.))
                        .text_color(colors.faint)
                        .into_any_element(),
                    body,
                )
            })
            .collect();
        let happens = w
            .happens
            .iter()
            .enumerate()
            .map(|(i, body)| {
                line(
                    div()
                        .w(px(16.))
                        .flex_none()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.faint)
                        .child((i + 1).to_string())
                        .into_any_element(),
                    body,
                )
            })
            .collect();
        v_flex()
            .gap(px(18.))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.faint)
                            .child(over),
                    )
                    .child(page_heading(w.title, w.lead, lt)),
            )
            .child(
                h_flex()
                    .items_stretch()
                    .flex_wrap()
                    .gap(px(16.))
                    .child(Self::list("You need", need, lt))
                    .child(Self::list("What happens", happens, lt)),
            )
            .child(self.actions(g, step, state, cx))
            .children(
                self.after(g, step)
                    .map(|next| self.coming(next, lt, cx).into_any_element()),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(lt.text(text::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Stuck?"),
                    )
                    .child(
                        button("guide-manual", "Read the manual")
                            .ghost()
                            .icon(Icon::empty().path(icon::MANUAL))
                            .on_click(cx.listener(|this, _, _, cx| this.act(Act::Manual, cx))),
                    )
                    .child(
                        button("guide-assistant", "Ask the assistant")
                            .ghost()
                            .icon(Icon::empty().path(icon::ASSISTANT))
                            .on_click(cx.listener(|this, _, _, cx| this.act(Act::Assistant, cx))),
                    ),
            )
    }

    /// The step after `step` still to do.
    fn after(&self, g: &Guide, step: GuideStep) -> Option<GuideStep> {
        g.steps
            .iter()
            .find(|(s, st)| *s > step && *st == StepState::Todo)
            .map(|(s, _)| *s)
    }

    /// "Next": a look at the step after this one.
    fn coming(&self, next: GuideStep, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let w = words(next);
        section_box(lt)
            .child(
                section_header(format!("Next: {}", w.title), lt).child(
                    div()
                        .ml_auto()
                        .text_size(lt.text(text::CAPTION))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(colors.faint)
                        .child(format!("about {}", w.time)),
                ),
            )
            .child(
                h_flex()
                    .gap(px(16.))
                    .px(px(16.))
                    .py(px(13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(lt.text(text::BODY))
                            .line_height(relative(1.5))
                            .text_color(colors.muted)
                            .child(w.lead),
                    )
                    .child(
                        button("guide-look-ahead", "Look ahead")
                            .icon(Icon::empty().path(icon::CHEVRON_RIGHT))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show(Some(next), false, cx);
                            })),
                    ),
            )
    }

    /// The step's buttons: what does it, and skipping it.
    fn actions(
        &self,
        g: &Guide,
        step: GuideStep,
        state: StepState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let main = |id: &'static str, path: &'static str, label: &'static str| {
            primary_button(id, label).icon(Icon::empty().path(path))
        };
        let go =
            |act: Act| cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.act(act, cx));
        let mut row = h_flex().flex_wrap().gap(px(8.));
        row = match step {
            GuideStep::Project => row
                .child(
                    main("guide-new", icon::NEW_PROJECT, "New Project…")
                        .on_click(go(Act::NewProject)),
                )
                .child(
                    tool_button("guide-open", icon::OPEN, "Open Project…")
                        .on_click(go(Act::OpenProject)),
                ),
            GuideStep::Connect if g.demo => row,
            GuideStep::Connect => row.child(
                main("guide-connect", icon::CONNECTION, "Connect…").on_click(go(Act::Connect)),
            ),
            GuideStep::Sensors => row.child(
                main("guide-sensors", icon::PLAY, "Start the sensor check").on_click(
                    cx.listener(|this, _, _, cx| this.show(Some(GuideStep::Sensors), true, cx)),
                ),
            ),
            GuideStep::Log => row
                .child(
                    if self.recording {
                        main("guide-log", icon::STOP, "Stop Logging")
                    } else {
                        main("guide-log", icon::RECORD, "Start Logging")
                    }
                    .on_click(go(Act::Record)),
                )
                .child(
                    tool_button("guide-log-tab", icon::LOG, "Open the Log Tab")
                        .on_click(go(Act::OpenLog)),
                ),
            GuideStep::AutoTune => row.child(
                main("guide-autotune", icon::AUTOTUNE, "Open AutoTune").on_click(go(Act::AutoTune)),
            ),
            GuideStep::Burn => row
                .child(main("guide-burn", icon::BURN, "Burn").on_click(go(Act::Burn)))
                .child(
                    tool_button("guide-checkpoint", icon::MARKER, "Name a Checkpoint…")
                        .on_click(go(Act::Checkpoint)),
                ),
        };
        let shows = crate::workspace::hints::for_step(step).is_some()
            && !(g.demo && step == GuideStep::Connect);
        row.when(shows, |r| {
            r.child(
                tool_button("guide-show", icon::POINT_AT, "Show me where")
                    .on_click(go(Act::Show(step))),
            )
        })
        .child(div().flex_1())
        .when(
            state == StepState::Todo && step != GuideStep::Project,
            |r| {
                r.child(
                    button("guide-skip", "Skip for now")
                        .ghost()
                        .icon(Icon::empty().path(icon::SKIP))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.settle(step, false, true, cx)),
                        ),
                )
            },
        )
        .when(state == StepState::Skipped, |r| {
            r.child(
                button("guide-unskip", "Take it up again")
                    .ghost()
                    .icon(Icon::empty().path(icon::REFRESH))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.settle(step, false, false, cx)),
                    ),
            )
        })
    }

    /// Every step done: what there is now.
    fn finished(&self, g: &Guide, lt: &Lt) -> impl IntoElement {
        note(
            if g.demo {
                "That was the whole way round, on the demo. Your own engine goes the same way: \
                 make a project for it."
            } else {
                "That's the whole way round. From here it's the same loop: drive with Log on, let \
                 AutoTune look at it, burn what's good and name a checkpoint."
            },
            lt,
        )
    }

    /// The sensor check: each reading beside what it should be.
    fn sensor_page(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let turning = self
            .readings
            .get(&Sensor::Speed)
            .is_some_and(|r| r.verdict != Verdict::Good);
        let demo = self.guide.as_ref().is_some_and(|g| g.demo);
        let mut rows: Vec<AnyElement> = Vec::new();
        for s in Sensor::ALL {
            let reading = self.readings.get(&s);
            let (name, hint, fix) = sensor_words(s);
            let (value, verdict) = match reading {
                Some(r) => (r.text.clone(), Some(r.verdict)),
                None => ("—".to_string(), None),
            };
            rows.push(self.sensor_row(rows.len(), name, hint, value, verdict, fix, lt, cx));
            if s == Sensor::Throttle && reading.is_some() {
                let open = self.widest.unwrap_or(0.0);
                let reached = open >= sensor_check::WIDE_OPEN;
                rows.push(self.sensor_row(
                    rows.len(),
                    "Throttle, pressed",
                    if reached {
                        "Reached the end"
                    } else {
                        "Press the pedal to the floor and let go: it should reach 100 %"
                    },
                    format!("{open:.0} %"),
                    reached.then_some(Verdict::Good),
                    fix,
                    lt,
                    cx,
                ));
            }
        }
        v_flex()
            .gap(px(16.))
            .child(page_heading(
                "Check the sensors",
                "Ignition on, engine off. Each reading should look like the hint beside it; a \
                 wrong one usually means the wrong sensor type in the settings.",
                lt,
            ))
            .when(self.readings.is_empty(), |p| {
                p.child(
                    warn_note("There are no readings: the ECU isn't connected.", lt).child(
                        button("guide-sensors-connect", "Connect…")
                            .icon(Icon::empty().path(icon::CONNECTION))
                            .on_click(cx.listener(|this, _, _, cx| this.act(Act::Connect, cx))),
                    ),
                )
            })
            .when(turning, |p| {
                p.child(note(
                    if demo {
                        "The demo's engine is running, so the readings that need it off can't be \
                         judged here. On your own, do this with the engine off."
                    } else {
                        "The engine is turning. Stop it and leave the ignition on: most of these \
                         only tell with it off. If it is off, the trigger picks up noise."
                    },
                    lt,
                ))
            })
            .child(section_box(lt).children(rows))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("guide-sensors-back", "Back")
                            .icon(Icon::empty().path(icon::BACK))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show(Some(GuideStep::Sensors), false, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        button("guide-sensors-skip", "Skip for now")
                            .ghost()
                            .icon(Icon::empty().path(icon::SKIP))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settle(GuideStep::Sensors, false, true, cx)
                            })),
                    )
                    .child(
                        primary_button("guide-sensors-done", "Looks Right")
                            .icon(Icon::empty().path(icon::CHECK))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settle(GuideStep::Sensors, true, false, cx)
                            })),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn sensor_row(
        &self,
        i: usize,
        name: &'static str,
        hint: &'static str,
        value: String,
        verdict: Option<Verdict>,
        fix: Act,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = lt.colors;
        let (path, color, why) = match verdict {
            Some(Verdict::Good) => (icon::CHECK, colors.ok, None),
            // The note above says why; the readings themselves aren't at fault.
            Some(Verdict::Look(r @ Reason::Turning)) => {
                (icon::STEP_WAITING, colors.faint, Some(reason(r)))
            }
            Some(Verdict::Look(r)) => (icon::WARNING, colors.warn, Some(reason(r))),
            Some(Verdict::Wrong(r)) => (icon::ALERT, colors.danger, Some(reason(r))),
            None => (icon::STEP_WAITING, colors.faint, None),
        };
        // Nothing to set when it's only that the engine runs.
        let fixable = matches!(
            verdict,
            Some(Verdict::Look(r) | Verdict::Wrong(r))
                if !matches!(r, Reason::Turning | Reason::WarmEngine | Reason::Charging)
        );
        divided(
            i,
            h_flex()
                .min_h(px(56.))
                .gap(px(16.))
                .px(px(16.))
                .py(px(9.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(lt.text(text::BODY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(if why.is_some() && color != colors.faint {
                                    colors.text
                                } else {
                                    colors.muted
                                })
                                .child(why.unwrap_or(hint)),
                        ),
                )
                .when(fixable, |r| {
                    r.child(
                        button(("guide-fix", i), "Settings")
                            .icon(Icon::empty().path(icon::FIELD))
                            .on_click(cx.listener(move |this, _, _, cx| this.act(fix, cx))),
                    )
                })
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_right()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::TITLE))
                        .child(value),
                )
                .child(Icon::empty().path(path).size(px(16.)).text_color(color)),
            lt,
        )
        .into_any_element()
    }
}

/// A sensor's name, what it should read, and where its settings are.
fn sensor_words(s: Sensor) -> (&'static str, &'static str, Act) {
    match s {
        Sensor::Coolant => (
            "Coolant",
            "As warm as the air on a cold engine",
            Act::Find("coolant sensor"),
        ),
        Sensor::Air => (
            "Air temperature",
            "Close to the weather",
            Act::Find("intake air sensor"),
        ),
        Sensor::Manifold => (
            "Manifold pressure",
            "The pressure outside: about 100 kPa at sea level, less higher up",
            Act::Find("map sensor"),
        ),
        Sensor::Throttle => (
            "Throttle, closed",
            "0 % with your foot off",
            Act::Find("tps"),
        ),
        Sensor::Battery => (
            "Battery",
            "12 to 13 V with the ignition on",
            Act::Find("battery"),
        ),
        Sensor::Speed => ("Engine speed", "0 rpm", Act::Tool("tooth_logger")),
    }
}

fn reason(r: Reason) -> &'static str {
    match r {
        Reason::WarmEngine => "Warm: right if the engine ran today, wrong if it's cold",
        Reason::ApartFromAir => "A cold engine should be as warm as the air",
        Reason::EndOfRange => "The end of the range: unplugged, shorted, or the wrong sensor type",
        Reason::NotAirTemperature => "The air isn't this warm or cold: check the sensor type",
        Reason::NotOutsidePressure => "Not the pressure outside: check the sensor type",
        Reason::NotClosed => "Should be 0 % closed: calibrate the throttle",
        Reason::LowBattery => "Low: charge the battery before going on",
        Reason::Charging => "High for a resting battery: is a charger on?",
        Reason::Turning => "Can't be judged with the engine turning",
    }
}

impl Render for GuideView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let page = div()
            .id("guide")
            .size_full()
            .bg(colors.bg)
            .text_color(colors.text)
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let Some(g) = self.guide.clone() else {
            return page.into_any_element();
        };
        let left = v_flex()
            .flex_basis(px(380.))
            .flex_grow(1.)
            .min_w(px(300.))
            .max_w(px(420.))
            .gap(px(18.))
            .child(self.steps(&g, &lt, cx))
            .child(self.around(&g, &lt, cx))
            .child(
                Checkbox::new("guide-hide")
                    .checked(!g.hidden)
                    .label("Show this for new projects, and the next step in the status bar")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let hide = !*on;
                        let saved = this
                            .backend
                            .run(move |b| async move { b.set_onboarding_completed(hide) });
                        let workspace = this.workspace.clone();
                        cx.spawn(async move |_, cx| {
                            let _ = saved.await;
                            let _ = workspace.update(cx, |w, cx| w.refresh_guide(cx));
                        })
                        .detach();
                    })),
            );
        let right = v_flex()
            .flex_basis(px(480.))
            .flex_grow(1.)
            .min_w(px(360.))
            .gap(px(18.))
            .when(g.next().is_none() && !self.checking, |r| {
                r.child(self.finished(&g, &lt))
            })
            .child(if self.checking {
                self.sensor_page(&lt, cx).into_any_element()
            } else {
                self.step_page(&g, &lt, cx).into_any_element()
            });
        page.child(
            h_flex()
                // Reversed, so that in a narrow pane the step's page wraps
                // above the list and not out of sight below it (the end is
                // the top then).
                .items_end()
                .flex_wrap_reverse()
                .max_w(px(1180.))
                .mx_auto()
                .gap(px(28.))
                .p(px(28.))
                .child(left)
                .child(right),
        )
        .into_any_element()
    }
}

/// The first start, with nothing open: what LibreTune is, and the two ways
/// in. Whichever is taken, Start Here opens with it.
pub struct Greeting {
    workspace: WeakEntity<Workspace>,
}

const GREETING: [(&str, &str, &str); 3] = [
    (
        icon::DEFINITIONS,
        "Built from your ECU's definition",
        "Every table, setting and gauge comes from the ECU's INI file, so what you see matches \
         its firmware.",
    ),
    (
        icon::DEMO,
        "Try it without an ECU",
        "The demo ECU runs a simulated engine with a full tune. Everything works except writing \
         to a real ECU.",
    ),
    (
        icon::BURN,
        "Edits and Burn",
        "With an ECU connected, an edit goes to its working memory at once. Burn keeps it after \
         the power goes off.",
    ),
];

impl Greeting {
    fn go(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        window.close_dialog(cx);
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |w, cx| w.guide_act(act, cx));
        });
    }
}

impl Render for Greeting {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        v_flex()
            .gap(px(16.))
            .child(
                div()
                    .text_size(lt.text(text::BODY))
                    .text_color(colors.muted)
                    .line_height(relative(1.5))
                    .child(
                        "Open-source tuning for Speeduino, rusEFI, FOME, epicEFI and MegaSquirt \
                         ECUs.",
                    ),
            )
            .child(section_box(&lt).children(GREETING.iter().enumerate().map(
                |(i, (path, title, body))| {
                    divided(
                        i,
                        h_flex()
                            .items_start()
                            .gap(px(12.))
                            .px(px(16.))
                            .py(px(12.))
                            .child(
                                Icon::empty()
                                    .path(*path)
                                    .size(px(18.))
                                    .mt(px(1.))
                                    .text_color(colors.faint),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(3.))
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
                                            .line_height(relative(1.45))
                                            .child(*body),
                                    ),
                            ),
                        &lt,
                    )
                },
            )))
            .child(note(
                "Either way in, Start Here opens and goes with you: connecting, checking the \
                 sensors, a first log, AutoTune.",
                &lt,
            ))
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        tool_button("greeting-demo", icon::DEMO, "Try the Demo").on_click(
                            cx.listener(|this, _, window, cx| this.go(Act::Demo, window, cx)),
                        ),
                    )
                    .child(
                        primary_button("greeting-new", "New Project…")
                            .icon(Icon::empty().path(icon::NEW_PROJECT))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go(Act::NewProject, window, cx)
                            })),
                    ),
            )
    }
}

/// Open the greeting over `window`.
pub fn greet(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::WindowExt as _;
    let view = cx.new(|_| Greeting { workspace });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(620.))
            .title("Welcome to LibreTune")
            .child(view.clone())
    });
}

#[cfg(test)]
mod tests {
    use super::{reason, sensor_words, words, GREETING};
    use libretune_backend::guide::GuideStep;
    use libretune_core::sensor_check::{Reason, Sensor};

    #[test]
    fn every_step_and_sensor_has_its_words() {
        let mut said: Vec<&str> = GREETING.iter().flat_map(|(_, t, b)| [*t, *b]).collect();
        for step in GuideStep::ALL {
            let w = words(step);
            assert!(!w.need.is_empty() && w.happens.len() > 1, "{step:?}");
            said.extend([w.title, w.todo, w.time, w.lead]);
            said.extend(w.happens);
        }
        for s in Sensor::ALL {
            let (name, hint, _) = sensor_words(s);
            said.extend([name, hint]);
        }
        said.push(reason(Reason::EndOfRange));
        for s in said {
            assert!(!s.is_empty() && !s.contains("VE Analyze"), "{s}");
        }
    }
}
