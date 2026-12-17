//! A table following a log (`log_link`): its live cell and trail read
//! from the log at the Log tab's cursor instead of from the ECU, a strip
//! saying so, and a picked cell's visits sent back to the Log tab.

use std::path::PathBuf;

use gpui_kit::component::h_flex;
use gpui_kit::component::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::log_lens::log_channel_for;
use libretune_core::datalog::lens::{position_in_log, Binning};
use libretune_core::datalog::view::clock;
use libretune_core::table_grid::bin_label;

use super::TableView;
use crate::log_link::{self, Linked};
use crate::log_timeline::Timeline;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, icon_button, link_chip};

/// The trail behind a log cursor when the trail never fades in Settings.
const ALWAYS_TRAIL_S: f64 = 8.0;

/// The log a table follows: its two axis channels, read once.
pub(super) struct FollowLog {
    path: PathBuf,
    name: String,
    time: Vec<f64>,
    x: Vec<f32>,
    y: Vec<f32>,
    cursor: f64,
    timeline: WeakEntity<Timeline>,
}

impl TableView {
    /// The link changed: follow the log at its cursor, read the log's
    /// axis channels first if it's another log, or go back to the ECU.
    pub(super) fn follow_log(&mut self, cx: &mut Context<Self>) {
        let Some(link) = log_link::linked(cx) else {
            if self.log.take().is_some() {
                self.live = None;
                self.log_trail.clear();
                self.log_note = None;
                cx.notify();
            }
            return;
        };
        match &mut self.log {
            Some(f) if f.path == link.path => {
                f.cursor = link.cursor;
                f.timeline = link.timeline.clone();
                self.place_from_log();
                cx.notify();
            }
            _ => self.read_log(link, cx),
        }
    }

    /// Reads the log's columns for the table's axes.
    fn read_log(&mut self, link: Linked, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        if self.log_reading.as_ref() == Some(&link.path) {
            return;
        }
        let name = |named: &Option<String>, fallback: &str| {
            let n = named.as_deref().unwrap_or(fallback);
            log_channel_for(&link.channels, n).map(|c| c.name.clone())
        };
        let (Some(x), Some(y)) = (
            name(&data.x_output_channel, "rpm"),
            name(&data.y_output_channel, "map"),
        ) else {
            // The log has nothing for an axis: the table stays live.
            return;
        };
        self.log_reading = Some(link.path.clone());
        let (backend, path) = (self.backend.clone(), link.path.clone());
        let names = vec![x.clone(), y.clone()];
        cx.spawn(async move |this, cx| {
            let read = backend
                .run(move |b| async move { b.log_columns(path, names).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.log_reading = None;
                let Ok(Ok(columns)) = read else {
                    return;
                };
                let (Some(xs), Some(ys)) = (columns.column(&x), columns.column(&y)) else {
                    return;
                };
                // The link may have moved on while reading.
                let now = log_link::linked(cx).filter(|l| l.path == link.path);
                let Some(now) = now else {
                    return;
                };
                this.log = Some(FollowLog {
                    path: link.path,
                    name: link.name,
                    x: xs.to_vec(),
                    y: ys.to_vec(),
                    time: columns.time_s.clone(),
                    cursor: now.cursor,
                    timeline: now.timeline,
                });
                this.place_from_log();
                // Debug: LIBRETUNE_DEBUG_TABLE_FIND=col.row finds that
                // cell in the log once the log is read.
                #[cfg(debug_assertions)]
                if let Some((c, r)) =
                    std::env::var("LIBRETUNE_DEBUG_TABLE_FIND")
                        .ok()
                        .and_then(|v| {
                            let (c, r) = v.split_once('.')?;
                            Some((c.parse().ok()?, r.parse().ok()?))
                        })
                {
                    this.find_in_log((c, r), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The live cell and trail at the log's cursor.
    fn place_from_log(&mut self) {
        let (Some(f), Some(data)) = (&self.log, &self.data) else {
            return;
        };
        let span = if self.trail_fade > 0.0 {
            self.trail_fade
        } else {
            ALWAYS_TRAIL_S
        };
        let (live, trail) = position_in_log(
            &f.time,
            &f.x,
            &f.y,
            &data.x_bins,
            &data.y_bins,
            f.cursor,
            span,
        );
        self.live = live;
        self.log_trail = trail;
    }

    /// "Following the log · 00:12.3", stop; with one cell picked, its
    /// visits sent to the Log tab.
    pub(super) fn log_strip(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.log.as_ref()?;
        let single =
            (self.selected && self.selection.count() == 1).then_some(self.selection.anchor);
        Some(
            h_flex()
                .gap(px(10.))
                .text_size(lt.text(text::CONTROL))
                .child(
                    link_chip(
                        format!("Following {}", f.name),
                        Some(clock(f.cursor, true)),
                        lt,
                    )
                    .child(
                        icon_button("table-unfollow-log", IconName::Close, "Back to the ECU")
                            .on_click(cx.listener(|_, _, _, cx| log_link::link(None, cx))),
                    ),
                )
                .when_some(single, |s, cell| {
                    s.child(
                        button("table-find-in-log", "Find This Cell in the Log").on_click(
                            cx.listener(move |this, _, _, cx| this.find_in_log(cell, cx)),
                        ),
                    )
                })
                .into_any_element(),
        )
    }

    /// Marks a cell's visits on the Log tab being followed.
    fn find_in_log(&mut self, (col, row): (usize, usize), cx: &mut Context<Self>) {
        let (Some(f), Some(data)) = (&self.log, &self.data) else {
            return;
        };
        let b = Binning {
            time: &f.time,
            x: &f.x,
            y: &f.y,
            value: &f.x,
            x_bins: &data.x_bins,
            y_bins: &data.y_bins,
            delay_s: 0.0,
            minus: None,
        };
        let visits = b.visits_to(&vec![true; f.time.len()], (col, row));
        let bin = |bins: &[f64], i: usize, digits: u8, unit: &str| {
            let v = bin_label(bins.get(i).copied().unwrap_or(0.0), digits);
            if unit.is_empty() {
                v
            } else {
                format!("{v} {unit}")
            }
        };
        let cell = format!(
            "{} × {}",
            bin(
                &data.x_bins,
                col,
                data.x_format.digits,
                &data.x_format.units
            ),
            bin(
                &data.y_bins,
                row,
                data.y_format.digits,
                &data.y_format.units
            )
        );
        if visits.is_empty() {
            self.log_note = Some(format!("The log never visits {cell}."));
            cx.notify();
            return;
        }
        self.log_note = None;
        let _ = f
            .timeline
            .update(cx, |t, cx| t.show_visits(cell, visits, cx));
    }
}
