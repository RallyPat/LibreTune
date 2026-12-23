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
use libretune_core::datalog::events::{EventKind, LogEvent};
use libretune_core::datalog::ltlog::LogMarker;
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
        EventKind::Marker => colors.ok,
    }
}

impl Timeline {
    /// Finds the log's events (again).
    pub(super) fn read_events(&mut self, cx: &mut Context<Self>) {
        self.events_read = Some(Instant::now());
        let (path, channels) = (self.path.clone(), self.channels.clone());
        let read = self.backend.run(move |b| async move {
            let events = b.log_events(path.clone(), channels).await;
            let markers = b.log_markers(path).await.unwrap_or_default();
            events.map(|e| (e, markers))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok((mut events, markers))) = read.await {
                // The markers among them, a moment each, by time.
                events.extend(markers.iter().map(|m| LogEvent {
                    kind: EventKind::Marker,
                    start: m.time.as_secs_f64(),
                    end: m.time.as_secs_f64(),
                }));
                events.sort_by(|a, b| a.start.total_cmp(&b.start));
                let _ = this.update(cx, |this, cx| {
                    this.markers = Rc::new(markers);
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

    /// A marker just put in the recording shown: on at once, not at the
    /// next reading.
    pub fn marker_added(&mut self, marker: LogMarker, cx: &mut Context<Self>) {
        let t = marker.time.as_secs_f64();
        let mut events = (*self.events).clone();
        let at = events.partition_point(|e| e.start <= t);
        events.insert(
            at,
            LogEvent {
                kind: EventKind::Marker,
                start: t,
                end: t,
            },
        );
        self.event_at = self.event_at.map(|i| if i >= at { i + 1 } else { i });
        self.events = Rc::new(events);
        let mut markers = (*self.markers).clone();
        markers.push(marker);
        self.markers = Rc::new(markers);
        cx.notify();
    }

    /// A marker event's text.
    pub(super) fn marker_text(&self, t: f64) -> Option<&str> {
        self.markers
            .iter()
            .find(|m| (m.time.as_secs_f64() - t).abs() < 1e-6)
            .map(|m| m.text.as_str())
    }

    /// The markers within `t0..t1`, for the lanes: (time, text).
    pub(super) fn markers_in(&self, t0: f64, t1: f64) -> Vec<(f64, SharedString)> {
        self.markers
            .iter()
            .map(|m| (m.time.as_secs_f64(), SharedString::from(m.text.clone())))
            .filter(|(t, _)| *t >= t0 && *t <= t1)
            .collect()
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
                let name = match e.kind {
                    EventKind::Marker => self.marker_text(e.start).unwrap_or("Marker").to_string(),
                    kind => kind.label().to_string(),
                };
                h_flex()
                    .gap(px(6.))
                    .child(dot(event_color(e.kind, &colors)))
                    .child(div().max_w(px(220.)).truncate().child(name))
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
                    .child(match kind {
                        EventKind::Marker => "Markers",
                        kind => kind.label(),
                    })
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
