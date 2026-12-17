//! Events found in the log (core `datalog::events`, read by the backend's
//! `log_events`): marked on the overview in their colours, and stepped
//! through from the row under the log's bar. Going to one shows it with
//! some time around it, the cursor at its start and the event selected,
//! so the panel sums it up.
//!
//! Which event was gone to last isn't kept between launches: the window,
//! cursor and selection it set are, and the events are found again.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, IconName};
use gpui_kit::*;
use libretune_core::datalog::events::EventKind;
use libretune_core::datalog::view::clock;

use super::Timeline;
use crate::look::Lt;
use crate::theme::{text, Colors};
use crate::ui::icon_button;

/// While it records, the events are found again this often.
const LIVE_EVERY: Duration = Duration::from_secs(5);

/// An event kind's colour, on the overview and in the row.
pub(super) fn event_color(kind: EventKind, colors: &Colors) -> Hsla {
    match kind {
        EventKind::Pull => colors.accent,
        EventKind::Knock => colors.danger,
        EventKind::FuelCut => colors.faint,
        EventKind::RevLimit => colors.warn,
    }
}

impl Timeline {
    /// Finds the log's events (again).
    pub(super) fn read_events(&mut self, cx: &mut Context<Self>) {
        self.events_read = Some(Instant::now());
        let (path, channels) = (self.path.clone(), self.channels.clone());
        let read = self
            .backend
            .run(move |b| async move { b.log_events(path, channels).await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(events)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.event_at = this.event_at.filter(|i| *i < events.len());
                    this.events = Rc::new(events);
                    // Debug: LIBRETUNE_DEBUG_EVENT=3 goes to the fourth.
                    #[cfg(debug_assertions)]
                    if let Some(i) = std::env::var("LIBRETUNE_DEBUG_EVENT")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .filter(|_| this.event_at.is_none())
                    {
                        this.go_to_event(i, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// While recording: the events again, every [`LIVE_EVERY`].
    pub(super) fn read_events_live(&mut self, cx: &mut Context<Self>) {
        if self.events_read.is_none_or(|t| t.elapsed() >= LIVE_EVERY) {
            self.read_events(cx);
        }
    }

    /// Shows event `i` (wrapping around), selected, the cursor at its
    /// start.
    pub(super) fn go_to_event(&mut self, i: usize, cx: &mut Context<Self>) {
        let n = self.events.len();
        if n == 0 {
            return;
        }
        let i = i % n;
        let e = self.events[i];
        self.event_at = Some(i);
        let length = ((e.end - e.start) * 3.0).max(10.0);
        let middle = (e.start + e.end) / 2.0;
        self.set_window((middle - length / 2.0, middle + length / 2.0), cx);
        self.cursor = Some(e.start);
        self.selection = (e.end > e.start).then_some((e.start, e.end));
        cx.notify();
    }

    /// The next event of `kind` after the cursor (from the start after
    /// the last).
    fn next_of(&mut self, kind: EventKind, cx: &mut Context<Self>) {
        let after = self.cursor.unwrap_or(f64::NEG_INFINITY);
        let of: Vec<usize> = (0..self.events.len())
            .filter(|&i| self.events[i].kind == kind)
            .collect();
        let next = of
            .iter()
            .copied()
            .find(|&i| self.events[i].start > after + 1e-6)
            .or(of.first().copied());
        if let Some(i) = next {
            self.go_to_event(i, cx);
        }
    }

    /// Back, next, which event, then each kind with its count (a click
    /// goes to the next of that kind). `None` without events.
    pub(super) fn events_bar(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.events.is_empty() {
            return None;
        }
        let colors = lt.colors;
        let n = self.events.len();
        let at = self.event_at;
        let dot = |c: Hsla| div().size(px(8.)).rounded_full().bg(c);
        let label = match at {
            Some(i) => {
                let e = self.events[i];
                h_flex()
                    .gap(px(6.))
                    .child(dot(event_color(e.kind, &colors)))
                    .child(e.kind.label())
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_color(colors.muted)
                            .child(format!("{} · {} of {n}", clock(e.start, true), i + 1)),
                    )
            }
            None => h_flex().text_color(colors.muted).child(if n == 1 {
                "1 event in this log".to_string()
            } else {
                format!("{n} events in this log")
            }),
        };
        let kinds = EventKind::ALL.into_iter().filter_map(|kind| {
            let count = self.events.iter().filter(|e| e.kind == kind).count();
            (count > 0).then(|| {
                div()
                    .id(SharedString::from(format!("log-event-{kind:?}")))
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.raised))
                    .child(dot(event_color(kind, &colors)))
                    .child(kind.label())
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_color(colors.muted)
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.next_of(kind, cx)))
            })
        });
        Some(
            h_flex()
                .gap(px(4.))
                .text_size(lt.text(text::CONTROL))
                .child(
                    icon_button("event-back", IconName::ChevronLeft, "The event before").on_click(
                        cx.listener(move |this, _, _, cx| {
                            let i = this.event_at.map_or(n - 1, |i| i + n - 1);
                            this.go_to_event(i, cx)
                        }),
                    ),
                )
                .child(
                    icon_button("event-next", IconName::ChevronRight, "The next event").on_click(
                        cx.listener(move |this, _, _, cx| {
                            let i = this.event_at.map_or(0, |i| i + 1);
                            this.go_to_event(i, cx)
                        }),
                    ),
                )
                .child(div().min_w(px(200.)).pl(px(4.)).child(label))
                .child(div().flex_1())
                .children(kinds)
                .into_any_element(),
        )
    }
}
