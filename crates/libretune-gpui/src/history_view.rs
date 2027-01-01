//! File › History…: the tune's change history, latest first, grouped by
//! day; pick an entry and Go Back Here. And File › Add Checkpoint… (⌘S).
//!
//! Going back is itself undoable (the entries after it stay, to redo,
//! until the tune changes), so it asks nothing.

use chrono::{DateTime, Local, TimeZone as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::history::{HistoryEntry, Touched, TuneHistory};
use libretune_core::tune::history::Source;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, dot, note, primary_button, tag, text_field, Tone};
use crate::workspace::{Step, Workspace};

/// Why Undo does nothing for some settings
/// ([`TuneHistory::incomplete`]), for its button and for ⌘Z.
pub const UNDO_OFF: &str = "Can't undo here until an ECU has been connected";

/// The same, above the list.
const INCOMPLETE: &str = "Some settings aren't recorded here yet, so changes to them can't be \
     undone. The tune holds them by name only: no ECU was read since it was made, loaded from \
     another program or given another definition. Connect the ECU once and they are recorded.";

/// Who made an edit, as a tag; the user's own edits need none.
pub fn source_tag(source: Source) -> Option<&'static str> {
    match source {
        Source::You => None,
        Source::AutoTune => Some("AutoTune"),
        Source::Assistant => Some("AI assistant"),
        Source::Loaded => Some("Loaded"),
        Source::Reset => Some("Reset"),
        Source::Ecu => Some("ECU"),
        Source::Outside => Some("Changed outside LibreTune"),
    }
}

/// An entry's title: what an edit changed, or what the marker says.
pub fn title(e: &HistoryEntry) -> String {
    match e.kind {
        "burned" => "Burned to the ECU".into(),
        "connected" => "Connected".into(),
        "disconnected" => "Disconnected".into(),
        _ => e.label.clone(),
    }
}

/// "VE Table · 12 values, Injection · 1 value".
pub fn summary(touched: &[Touched]) -> String {
    touched
        .iter()
        .map(|t| {
            let values = if t.values == 1 {
                "1 value".to_string()
            } else {
                format!("{} values", t.values)
            };
            if touched.len() == 1 {
                values
            } else {
                format!("{} · {values}", t.thing)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The day heading an entry goes under: Today, Yesterday, or the date.
pub fn day(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let days = (now.date_naive() - at.date_naive()).num_days();
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => at.format("%-d %B %Y").to_string(),
    }
}

fn local(ms: i64) -> DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Local::now)
}

pub struct HistoryView {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    history: Option<TuneHistory>,
    picked: Option<u64>,
    working: bool,
    problem: Option<String>,
}

impl HistoryView {
    fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            backend,
            workspace,
            history: None,
            picked: None,
            working: false,
            problem: None,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            // An edit made a moment ago shows too.
            b.record_history(Source::You).await;
            b.tune_history().await
        });
        cx.spawn(async move |this, cx| {
            let history = read.await;
            let _ = this.update(cx, |this, cx| {
                match history {
                    Ok(h) => this.history = Some(h),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The entry the tune is at: the latest not undone.
    fn now_id(&self) -> Option<u64> {
        self.history
            .as_ref()?
            .entries
            .iter()
            .find(|e| !e.ahead)
            .map(|e| e.id)
    }

    fn can_go(&self) -> bool {
        !self.working && self.picked.is_some() && self.picked != self.now_id()
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.picked.filter(|_| self.can_go()) else {
            return;
        };
        self.working = true;
        self.problem = None;
        cx.notify();
        let view = cx.entity().downgrade();
        let started = self.workspace.update(cx, |w, cx| {
            w.walk_tune(
                Step::To(id),
                move |result, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.working = false;
                        match result {
                            Ok(_) => this.load(cx),
                            Err(e) => this.problem = Some(format!("Couldn't go back: {e}")),
                        }
                        cx.notify();
                    });
                },
                cx,
            )
        });
        if started.is_err() {
            self.working = false;
        }
    }
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let Some(history) = &self.history else {
            return v_flex()
                .child(
                    div()
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child(
                            self.problem
                                .clone()
                                .unwrap_or_else(|| "Reading the history…".into()),
                        ),
                )
                .into_any_element();
        };
        if history.entries.is_empty() {
            if history.incomplete {
                return note(INCOMPLETE, &lt).into_any_element();
            }
            return note(
                "Nothing has changed yet. Every change to the tune shows here, and you can go back \
                 to any of them.",
                &lt,
            )
            .into_any_element();
        }
        let now = Local::now();
        let now_id = self.now_id();
        let mut list = v_flex().gap(px(2.));
        let mut last_day = String::new();
        for (i, e) in history.entries.iter().enumerate() {
            let at = local(e.until);
            let heading = day(at, now);
            if heading != last_day {
                list = list.child(
                    div()
                        .pt(px(if i == 0 { 0. } else { 10. }))
                        .pb(px(4.))
                        .text_size(lt.text(text::SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted)
                        .child(heading.clone()),
                );
                last_day = heading;
            }
            let on = self.picked == Some(e.id);
            let is_now = now_id == Some(e.id);
            let marker = e.kind != "edit";
            let id = e.id;
            let detail = match (e.kind, e.source.and_then(source_tag)) {
                ("edit", _) => summary(&e.touched),
                ("checkpoint", _) => "Checkpoint".into(),
                _ => String::new(),
            };
            let dot_color = match e.kind {
                "burned" => colors.warn,
                "checkpoint" => colors.accent,
                "edit" => colors.muted,
                _ => colors.faint,
            };
            let row = h_flex()
                .id(("history", i))
                .items_start()
                .gap(px(12.))
                .px(px(10.))
                .py(px(if marker { 5. } else { 8. }))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |r| r.bg(colors.accent_tint))
                .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                .when(e.ahead, |r| r.opacity(0.55))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.picked = Some(id);
                    cx.notify();
                    if event.click_count() >= 2 {
                        this.go_back(cx);
                    }
                }))
                .child(div().pt(px(6.)).child(dot(dot_color)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(lt.text(if marker {
                                            text::CONTROL
                                        } else {
                                            text::ROW
                                        }))
                                        .when(!marker, |d| d.font_weight(FontWeight::MEDIUM))
                                        .when(marker && e.kind != "checkpoint", |d| {
                                            d.text_color(colors.muted)
                                        })
                                        .when(on, |d| d.text_color(colors.accent))
                                        .child(title(e)),
                                )
                                .children(
                                    e.source
                                        .and_then(source_tag)
                                        .map(|s| tag(s, Tone::Neutral, &lt)),
                                )
                                .when(is_now, |r| r.child(tag("Now", Tone::Accent, &lt)))
                                .when(e.ahead, |r| r.child(tag("Undone", Tone::Neutral, &lt))),
                        )
                        .when(!detail.is_empty(), |c| {
                            c.child(
                                div()
                                    .truncate()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(detail),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(at.format("%H:%M").to_string()),
                );
            list = list.child(row);
        }
        v_flex()
            .gap(px(10.))
            .children(history.incomplete.then(|| note(INCOMPLETE, &lt)))
            .child(
                div()
                    .id("history-list")
                    .max_h(px(460.))
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
            .into_any_element()
    }
}

/// File › History….
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| HistoryView::new(backend, workspace, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = view.read(cx);
        let can_go = state.can_go();
        let working = state.working;
        let v = view.clone();
        dialog
            .w(px(600.))
            .title("History")
            .child(view.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(
                        button("history-close", "Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button(
                            "history-go",
                            if working {
                                "Going Back…"
                            } else {
                                "Go Back Here"
                            },
                        )
                        .disabled(!can_go)
                        .on_click(move |_, _, cx| v.update(cx, |v, cx| v.go_back(cx))),
                    ),
            )
    });
}

/// File › Add Checkpoint… (⌘S): a named point to come back to.
pub fn add_checkpoint(
    backend: BackendHandle,
    handle: AnyWindowHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Before the dyno")
            .default_value(Local::now().format("Checkpoint %-d %b %H:%M").to_string())
    });
    name.update(cx, |input, cx| input.focus(window, cx));
    let save = {
        let name = name.clone();
        move |window: &mut Window, cx: &mut App| {
            let text = name.read(cx).value().to_string();
            if text.trim().is_empty() {
                return;
            }
            window.close_dialog(cx);
            let done = backend.run(move |b| async move { b.add_checkpoint(text).await });
            cx.spawn(async move |cx| {
                let result = done.await.and_then(|r| r.map_err(String::from));
                let (kind, message) = match result {
                    Ok(()) => (crate::notify::Kind::Success, "Checkpoint added".to_string()),
                    Err(e) => (
                        crate::notify::Kind::Error,
                        format!("Couldn't add the checkpoint: {e}"),
                    ),
                };
                cx.update(|cx| crate::notify::toast(handle, kind, message, cx));
            })
            .detach();
        }
    };
    let save = std::rc::Rc::new(save);
    let on_enter = save.clone();
    cx.subscribe(&name, move |_, event: &InputEvent, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            let on_enter = on_enter.clone();
            let _ = handle.update(cx, move |_, window, cx| on_enter(window, cx));
        }
    })
    .detach();
    window.open_dialog(cx, move |dialog, window, cx| {
        let lt = Lt::get(cx).clone();
        let focused = name.read(cx).focus_handle(cx).is_focused(window);
        let s2 = save.clone();
        dialog
            .w(px(440.))
            .title("Add Checkpoint")
            .child(
                v_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(lt.colors.muted)
                            .child("A named point in the history, to come back to."),
                    )
                    .child(text_field(&name, focused, &lt)),
            )
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(
                        button("checkpoint-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button("checkpoint-add", "Add")
                            .on_click(move |_, window, cx| s2(window, cx)),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::{day, summary};
    use chrono::{Local, TimeZone as _};
    use libretune_backend::history::Touched;

    #[test]
    fn one_thing_says_how_many_values_several_say_which() {
        let ve = Touched {
            thing: "VE Table".into(),
            values: 12,
        };
        assert_eq!(summary(std::slice::from_ref(&ve)), "12 values");
        let one = Touched {
            thing: "Injection".into(),
            values: 1,
        };
        assert_eq!(
            summary(&[ve, one]),
            "VE Table · 12 values, Injection · 1 value"
        );
    }

    #[test]
    fn entries_go_under_today_yesterday_or_their_date() {
        let now = Local.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap();
        let at = |d, h| Local.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        assert_eq!(day(at(14, 1), now), "Today");
        assert_eq!(day(at(13, 23), now), "Yesterday");
        assert_eq!(day(at(2, 12), now), "2 December 2026");
    }
}
