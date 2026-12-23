//! Comparing two logs: another log's traces drawn faintly under this
//! one's, in the same colours, its values beside this log's in the side
//! panel. They line up at their starts, or at their first pulls (from
//! the events), so two runs of the same road or dyno pull sit on top of
//! each other. The other log's channels are found by name, else by role
//! (a Speeduino log's `rpm` against a rusEFI log's `RPMValue`).
//!
//! Kept with the Log tab (which log, how they line up); a log since
//! deleted is dropped.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::log_lens::log_channel_for;
use libretune_core::datalog::events::EventKind;
use libretune_core::datalog::view::{sample_at, LogChannel, LogColumns};
use serde::{Deserialize, Serialize};

use super::Timeline;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, icon_button, link_chip, segmented};

/// Where two logs line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LineUp {
    #[default]
    Start,
    FirstPull,
}

/// A compared log, as the Log tab keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedCompare {
    pub path: PathBuf,
    #[serde(default)]
    pub line_up: LineUp,
}

/// The other log.
pub(super) struct Compare {
    pub(super) path: PathBuf,
    name: String,
    channels: Vec<LogChannel>,
    /// Its columns, under this log's channel names.
    data: LogColumns,
    first_pull: Option<f64>,
    pub(super) line_up: LineUp,
}

impl Compare {
    pub(super) fn saved(&self) -> SavedCompare {
        SavedCompare {
            path: self.path.clone(),
            line_up: self.line_up,
        }
    }
}

impl Timeline {
    /// This log's first pull, from its events.
    fn first_pull(&self) -> Option<f64> {
        self.events
            .iter()
            .find(|e| e.kind == EventKind::Pull)
            .map(|e| e.start)
    }

    /// Where the other log's time 0 falls on this log's time: drawn at
    /// `t + offset`.
    pub(super) fn compare_offset(&self) -> f64 {
        let Some(c) = &self.compare else {
            return 0.0;
        };
        let start = |d: &LogColumns| d.time_s.first().copied().unwrap_or(0.0);
        match (c.line_up, self.first_pull(), c.first_pull) {
            (LineUp::FirstPull, Some(a), Some(b)) => a - b,
            _ => start(&self.data) - start(&c.data),
        }
    }

    /// Whether both logs have a pull to line up at.
    fn pulls_both(&self) -> bool {
        self.first_pull().is_some()
            && self
                .compare
                .as_ref()
                .is_some_and(|c| c.first_pull.is_some())
    }

    /// The other log's samples for this log's channel `name`, and its
    /// times shifted onto this log's.
    pub(super) fn compare_column(&self, name: &str) -> Option<(Vec<f64>, &[f32])> {
        let c = self.compare.as_ref()?;
        let col = c.data.column(name)?;
        let off = self.compare_offset();
        Some((c.data.time_s.iter().map(|t| t + off).collect(), col))
    }

    /// The other log's value of `name` at this log's time `t`.
    pub(super) fn compare_value_at(&self, name: &str, t: f64) -> Option<f64> {
        let c = self.compare.as_ref()?;
        let col = c.data.column(name)?;
        let t = t - self.compare_offset();
        let first = *c.data.time_s.first()?;
        let last = *c.data.time_s.last()?;
        if t < first || t > last {
            return None;
        }
        let v = *col.get(sample_at(&c.data.time_s, t)?)?;
        (!v.is_nan()).then_some(v as f64)
    }

    /// The other logs in the folder, for Compare's list.
    pub(super) fn read_other_logs(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.recent_logs().await });
        cx.spawn(async move |this, cx| {
            if let Ok(logs) = read.await {
                let _ = this.update(cx, |this, cx| {
                    let me = this.path.clone();
                    this.other_logs = Rc::new(
                        logs.into_iter()
                            .filter(|l| l.path != me && !l.recording)
                            .collect(),
                    );
                    // A compared log that's gone is dropped.
                    if let Some(saved) = this.compare_wanted.take() {
                        if this.other_logs.iter().any(|l| l.path == saved.path) {
                            this.open_compare(saved.path, saved.line_up, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Compares with the log at `path`: reads its channels, the shown
    /// ones' columns, and its events for its first pull.
    pub(super) fn open_compare(&mut self, path: PathBuf, line_up: LineUp, cx: &mut Context<Self>) {
        let names = self.names();
        let backend = self.backend.clone();
        let p = path.clone();
        let read = self.backend.run(move |b| async move {
            let opened = b.open_log(p.clone()).await?;
            let events = b
                .log_events(p, opened.channels.clone())
                .await
                .unwrap_or_default();
            Ok::<_, String>((opened.channels, events))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok((channels, events))) = read.await else {
                return;
            };
            // This log's names, and what they are in the other log.
            let pairs: Vec<(String, String)> = names
                .iter()
                .filter_map(|n| log_channel_for(&channels, n).map(|c| (n.clone(), c.name.clone())))
                .collect();
            let theirs: Vec<String> = pairs.iter().map(|(_, b)| b.clone()).collect();
            let p = path.clone();
            let cols = backend
                .run(move |b| async move { b.log_columns(p, theirs).await })
                .await;
            let Ok(Ok(cols)) = cols else {
                return;
            };
            let data = LogColumns {
                columns: pairs
                    .iter()
                    .filter_map(|(mine, theirs)| {
                        cols.column(theirs).map(|c| (mine.clone(), c.to_vec()))
                    })
                    .collect(),
                time_s: cols.time_s,
            };
            let _ = this.update(cx, |this, cx| {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                this.compare = Some(Compare {
                    path,
                    name,
                    channels,
                    data,
                    first_pull: events
                        .iter()
                        .find(|e| e.kind == EventKind::Pull)
                        .map(|e| e.start),
                    line_up,
                });
                cx.emit(super::TimelineEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    /// The shown channels changed: the other log's columns follow.
    pub(super) fn reread_compare(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &self.compare {
            let (path, line_up) = (c.path.clone(), c.line_up);
            let have = self
                .names()
                .iter()
                .all(|n| c.data.column(n).is_some() || log_channel_for(&c.channels, n).is_none());
            if !have {
                self.open_compare(path, line_up, cx);
            }
        }
    }

    pub(super) fn close_compare(&mut self, cx: &mut Context<Self>) {
        self.compare = None;
        cx.emit(super::TimelineEvent::Changed);
        cx.notify();
    }

    fn set_line_up(&mut self, line_up: LineUp, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.compare {
            c.line_up = line_up;
            cx.emit(super::TimelineEvent::Changed);
            cx.notify();
        }
    }

    /// The bar's Compare… button: a list of the folder's other logs.
    pub(super) fn compare_button(&self, lt: &Lt, cx: &mut Context<Self>) -> Popover {
        let logs = self.other_logs.clone();
        let current = self.compare.as_ref().map(|c| c.path.clone());
        let this = cx.entity().downgrade();
        let lt = lt.clone();
        Popover::new("log-compare")
            .anchor(Anchor::TopRight)
            .trigger(
                button("log-compare-button", "Compare…")
                    .disabled(logs.is_empty())
                    .tooltip("Draw another log under this one"),
            )
            .content(move |_, _, cx| {
                let colors = lt.colors;
                let popover = cx.entity();
                v_flex()
                    .w(px(340.))
                    .max_h(px(420.))
                    .p(px(6.))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.faint)
                            .child("Compare with"),
                    )
                    .child(
                        v_flex()
                            .id("log-compare-list")
                            .overflow_y_scroll()
                            .children(logs.iter().enumerate().map(|(i, log)| {
                                let (this, popover) = (this.clone(), popover.clone());
                                let path = log.path.clone();
                                let on = current.as_ref() == Some(&log.path);
                                h_flex()
                                    .id(("log-compare-row", i))
                                    .h(px(32.))
                                    .px(px(8.))
                                    .gap(px(8.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .when(on, |r| r.bg(colors.accent_tint))
                                    .hover(|r| r.bg(colors.raised))
                                    .text_size(lt.text(text::CONTROL))
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(log.name.clone()),
                                    )
                                    .children(log.length.map(|d| {
                                        div()
                                            .font_family(text::NUM_FONT)
                                            .text_color(colors.muted)
                                            .child(libretune_core::datalog::view::clock(
                                                d.as_secs_f64(),
                                                false,
                                            ))
                                    }))
                                    .on_click(move |_, window, cx| {
                                        let path = path.clone();
                                        let _ = this.update(cx, |t, cx| {
                                            t.open_compare(path, LineUp::Start, cx)
                                        });
                                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                                    })
                            })),
                    )
            })
    }

    /// "Compared with …", how they line up, and ×. `None` when not
    /// comparing.
    pub(super) fn compare_row(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.compare.as_ref()?;
        let this = cx.entity().downgrade();
        let pulls = self.pulls_both();
        Some(
            h_flex()
                .gap(px(12.))
                .child(
                    link_chip(format!("Compared with {}", c.name), None, lt).child(
                        icon_button("log-compare-close", IconName::Close, "Stop comparing")
                            .on_click(cx.listener(|this, _, _, cx| this.close_compare(cx))),
                    ),
                )
                .when(pulls, |r| {
                    r.child(
                        h_flex()
                            .gap(px(8.))
                            .text_size(lt.text(text::CONTROL))
                            .text_color(lt.colors.muted)
                            .child("Line up at")
                            .child(segmented(
                                "log-compare-line-up",
                                vec![("Start", LineUp::Start), ("First Pull", LineUp::FirstPull)],
                                c.line_up,
                                lt,
                                move |l, cx| {
                                    let _ = this.update(cx, |t, cx| t.set_line_up(l, cx));
                                },
                            )),
                    )
                })
                .into_any_element(),
        )
    }
}
