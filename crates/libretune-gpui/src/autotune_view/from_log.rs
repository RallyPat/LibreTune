//! The AutoTune tab on a log (M7 step 5): a recorded drive run through
//! AutoTune with the table's own set-up, as if it had been driven with
//! AutoTune watching. A summary first: how many samples, how many used,
//! why the rest were left out, the changes and how they score on samples
//! held back; the strip of where in the log the samples came from (ticks
//! where the picked cell was visited); the grid of proposals. "Review N
//! changes…" opens the review, which takes them as it takes a drive's.
//!
//! The replay is the backend's (`autotune_from_log`); this module shows it.
//! Saved: the log, and whether its changes were being reviewed. Reopened,
//! the log is run again (the same log and set-up give the same changes).

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::*;
use libretune_backend::autotune_log::{LogRun, NO_READING};
use libretune_backend::data_logging::LogFile;
use libretune_core::autotune::replay::CellScore;
use libretune_core::autotune::AutoTuneState;
use libretune_core::datalog::view::{clock as log_clock, sample_at, time_ticks};
use libretune_core::table_grid;

use super::reviewing::{pct_text, Review};
use super::{count, AutoTuneView, Lens};
use crate::assets::icon;
use crate::look::Lt;
use crate::table_view::Shown;
use crate::theme::text;
use crate::ui::{
    button, page_heading, primary_button, section_box, section_header, segmented, stat_tile,
    stretch_strip, Stretch,
};
use crate::units::Units;

/// A log the tab is on.
pub struct FromLog {
    pub path: PathBuf,
    pub name: String,
    /// `None` while it runs.
    pub run: Option<LogRun>,
}

impl FromLog {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self {
            path,
            name,
            run: None,
        }
    }
}

/// A reason's colour on the strip and in its key: the stretches used in the
/// accent, the reasons in the series colours by size, a missing reading
/// grey.
fn reason_color(run: &LogRun, reason: Option<&str>, lt: &Lt) -> Hsla {
    let colors = lt.colors;
    let Some(reason) = reason else {
        return colors.series[0];
    };
    if reason == NO_READING {
        return colors.faint;
    }
    const ORDER: [usize; 5] = [1, 3, 2, 4, 5];
    let at = run
        .left_out
        .iter()
        .filter(|(r, _)| r != NO_READING)
        .position(|(r, _)| r == reason)
        .unwrap_or(0);
    colors.series[ORDER[at % ORDER.len()]]
}

/// A reason in the user's words.
pub fn reason_label(reason: &str) -> &str {
    reason_words(reason)
}

fn reason_words(reason: &str) -> &str {
    if reason == NO_READING {
        "Missing a reading"
    } else {
        AutoTuneState::rejection_label(reason)
    }
}

/// "24 min at 33 a second".
fn length_words(run: &LogRun) -> String {
    let secs = run.seconds.max(0.0);
    let length = if secs >= 90.0 {
        format!("{} min", (secs / 60.0).round() as u64)
    } else {
        format!("{} s", secs.round() as u64)
    };
    if secs > 0.0 {
        let rate = run.samples as f64 / secs;
        format!("{length} at {} a second", (rate.round() as u64).max(1))
    } else {
        length
    }
}

/// The held-back check in a number and a line: "38 % closer" / "to the
/// target; 4 % of cells worse".
pub fn held_back_words(run: &LogRun) -> (String, String) {
    match &run.validation {
        Some(v) if v.gain_pct >= 0.0 => (
            format!("{:.0} % closer", v.gain_pct),
            format!("to the target; {:.0} % of cells worse", v.cells_worse_pct),
        ),
        Some(v) => (
            format!("{:.0} % further", -v.gain_pct),
            "from the target: the changes would make it worse".into(),
        ),
        None => ("—".into(), "Too little steady driving to check".into()),
    }
}

impl AutoTuneView {
    /// Runs AutoTune on the log at `path` once the tables are known.
    pub fn run_log_when_ready(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.tables.is_empty() {
            self.log_soon = Some(path);
        } else {
            self.run_log(path, cx);
        }
    }

    /// Runs AutoTune on the log at `path` with the table picked (and the
    /// second): its proposals replace the last session's.
    pub(super) fn run_log(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(table) = self.table.clone() else {
            return;
        };
        if self.running() || self.starting {
            return;
        }
        if let Some(page) = self.setup_page.take() {
            drop(page);
            self._setup_sub = None;
        }
        // Run again on the same log (its set-up changed, or reopened as
        // left): its review stays open if it was.
        let reviewing = self.log_reviewing && self.log.as_ref().is_none_or(|l| l.path == path);
        self.session_began();
        self.started = None;
        self.log = Some(FromLog::new(path.clone()));
        self.log_reviewing = reviewing;
        self.heat_gen += 1;
        self.problem = None;
        cx.notify();
        let second = self.second.clone();
        let p = path.to_string_lossy().into_owned();
        let ran = self.backend.run(move |b| async move {
            let run = b
                .autotune_from_log(p, table.clone(), second.clone())
                .await?;
            let mut heat = vec![(table.clone(), b.get_autotune_heatmap(Some(table)).await?)];
            if let Some(s) = second {
                heat.push((s.clone(), b.get_autotune_heatmap(Some(s)).await?));
            }
            Ok::<_, libretune_backend::error::BackendError>((run, heat))
        });
        cx.spawn(async move |this, cx| {
            let result = ran.await.and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if this.log.as_ref().map(|l| &l.path) != Some(&path) {
                    return;
                }
                match result {
                    Ok((run, heat)) => {
                        for (table, heat) in heat {
                            this.put_heat(table, heat);
                        }
                        if let Some(log) = &mut this.log {
                            log.run = Some(run);
                        }
                        this.pick_first = true;
                    }
                    Err(e) => {
                        this.log = None;
                        this.log_reviewing = false;
                        this.problem = Some(format!("AutoTune couldn't run on the log: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Back to AutoTune watching the engine: the log's proposals go.
    pub(super) fn close_log(&mut self, cx: &mut Context<Self>) {
        let tables: Vec<String> = self
            .table
            .iter()
            .chain(self.second.iter())
            .cloned()
            .collect();
        self.log = None;
        self.log_reviewing = false;
        self.session_began();
        self.started = None;
        self.heat_gen += 1;
        cx.notify();
        let dropped = self.backend.run(move |b| async move {
            for t in tables {
                b.discard_autotune_proposals(t).await?;
            }
            Ok::<_, libretune_backend::error::BackendError>(())
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = dropped.await.and_then(|r| r.map_err(|e| e.to_string())) {
                let _ = this.update(cx, |this, cx| {
                    this.problem = Some(format!("The log's changes weren't let go: {e}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The folder's logs, for "From a Log…".
    pub(super) fn read_logs(&self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.recent_logs().await });
        cx.spawn(async move |this, cx| {
            if let Ok(logs) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.logs = Rc::new(logs.into_iter().filter(|l| !l.recording).collect());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Any log LibreTune reads, from anywhere.
    fn pick_log_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Run AutoTune".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if libretune_core::datalog::LogFormat::from_extension(&path).is_some() {
                    this.run_log(path, cx);
                } else {
                    this.problem = Some(format!(
                        "{} isn't a log LibreTune reads (.ltlog, .csv, .mlg, .msl or .log).",
                        path.display()
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The heading's "From a Log…": the folder's logs, newest first, and
    /// any file.
    pub(super) fn log_picker(&self, lt: &Lt, cx: &mut Context<Self>) -> Popover {
        let logs = self.logs.clone();
        let this = cx.entity().downgrade();
        let lt = lt.clone();
        let enabled = self.table.is_some() && !self.running() && !self.starting;
        Popover::new("autotune-from-log")
            .anchor(Anchor::TopRight)
            .trigger(
                button("autotune-from-log-button", "From a Log…")
                    .icon(Icon::empty().path(icon::LOG))
                    .disabled(!enabled)
                    .tooltip("Run AutoTune on a recorded drive, with the same settings"),
            )
            .content(move |_, _, cx| {
                let colors = lt.colors;
                let popover = cx.entity();
                let row = |id: ElementId| {
                    h_flex()
                        .id(id)
                        .h(px(32.))
                        .px(px(8.))
                        .gap(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|r| r.bg(colors.raised))
                        .text_size(lt.text(text::CONTROL))
                };
                let list = logs.iter().enumerate().map(|(i, log): (usize, &LogFile)| {
                    let (this, popover) = (this.clone(), popover.clone());
                    let path = log.path.clone();
                    row(("autotune-log-row", i).into())
                        .child(div().flex_1().min_w_0().truncate().child(log.name.clone()))
                        .children(log.length.map(|d| {
                            div()
                                .font_family(text::NUM_FONT)
                                .text_color(colors.muted)
                                .child(log_clock(d.as_secs_f64(), false))
                        }))
                        .on_click(move |_, window, cx| {
                            let path = path.clone();
                            let _ = this.update(cx, |t, cx| t.run_log(path, cx));
                            popover.update(cx, |p, cx| p.dismiss(window, cx));
                        })
                });
                let pick = {
                    let (this, popover) = (this.clone(), popover.clone());
                    row("autotune-log-file".into())
                        .text_color(colors.muted)
                        .child(Icon::empty().path(icon::OPEN).size(px(14.)))
                        .child("Choose a File…")
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |t, cx| t.pick_log_file(cx));
                            popover.update(cx, |p, cx| p.dismiss(window, cx));
                        })
                };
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
                            .child(if logs.is_empty() {
                                "No logs in the project's folder yet"
                            } else {
                                "Run AutoTune on"
                            }),
                    )
                    .child(
                        v_flex()
                            .id("autotune-log-list")
                            .overflow_y_scroll()
                            .children(list),
                    )
                    .child(div().my(px(4.)).h(px(1.)).bg(colors.border))
                    .child(pick)
            })
    }

    /// The log's page heading: what ran on what, and what to do next.
    pub(super) fn log_heading(
        &self,
        log: &FromLog,
        rv: Option<&Review>,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tables = match (&self.table, &self.second) {
            (Some(t), Some(s)) => format!("{} and {}", self.title_of(t), self.title_of(s)),
            (Some(t), None) => self.title_of(t).to_string(),
            _ => String::new(),
        };
        let subtitle = if log.run.is_some() {
            format!(
                "{} · {tables} · the same settings as live AutoTune",
                log.name
            )
        } else {
            format!("Running {} through AutoTune on {tables}…", log.name)
        };
        let path = log.path.clone();
        let changes = rv.map_or(0, |rv| rv.changes.len());
        let review = primary_button(
            "autotune-log-review",
            match changes {
                0 => "No Changes".to_string(),
                1 => "Review 1 Change…".to_string(),
                n => format!("Review {n} Changes…"),
            },
        )
        .disabled(changes == 0)
        .on_click(cx.listener(|this, _, _, cx| {
            this.log_reviewing = true;
            this.lens = Lens::Changes;
            cx.notify();
        }));
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(page_heading(
                "AutoTune from a log",
                subtitle,
                lt,
            )))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("autotune-log-settings", "Settings…")
                            .icon(Icon::empty().path(icon::GENERAL))
                            .disabled(log.run.is_none())
                            .tooltip(
                                "AutoTune's settings for this table; the log runs again with them",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.open_setup(cx))),
                    )
                    .child(
                        button("autotune-log-open", "Open in the Log Tab")
                            .icon(Icon::empty().path(icon::LOG))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let path = path.clone();
                                if let Some(w) = this.workspace.upgrade() {
                                    w.update(cx, |w, cx| w.show_log_file(path, cx));
                                }
                            })),
                    )
                    .child(review)
                    .child(
                        button("autotune-log-close", "Close")
                            .icon(Icon::empty().path(icon::CLOSE))
                            .tooltip("Back to AutoTune watching the engine; the log's changes go")
                            .on_click(cx.listener(|this, _, _, cx| this.close_log(cx))),
                    )
                    .child(self.view_toggles(cx)),
            )
            .into_any_element()
    }

    /// The numbers that sum the run up.
    pub(super) fn log_stats(&self, run: &LogRun, rv: Option<&Review>, lt: &Lt) -> AnyElement {
        let pct = |n: usize| {
            if run.samples == 0 {
                0.0
            } else {
                100.0 * n as f64 / run.samples as f64
            }
        };
        let left_out = run.samples.saturating_sub(run.used);
        let (changing, changing_hint) = match rv {
            Some(rv) => (
                count(rv.summary.count as u64),
                format!(
                    "mean {}, largest {}",
                    pct_text(rv.summary.mean_pct),
                    pct_text(rv.summary.largest_pct)
                ),
            ),
            None => ("0".into(), "nothing worth changing".into()),
        };
        let (held, held_hint) = held_back_words(run);
        h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap(px(10.))
            .child(stat_tile(
                "Samples",
                count(run.samples as u64),
                length_words(run),
                lt,
            ))
            .child(stat_tile(
                "Used",
                count(run.used as u64),
                format!("{:.0} %", pct(run.used)),
                lt,
            ))
            .child(stat_tile(
                "Left out",
                count(left_out as u64),
                if left_out == 0 {
                    "none"
                } else {
                    "why: at the side"
                },
                lt,
            ))
            .child(stat_tile("Cells changing", changing, changing_hint, lt))
            .child(stat_tile(
                "Checked on held-back samples",
                held,
                held_hint,
                lt,
            ))
            .into_any_element()
    }

    /// Where in the log the samples came from: the strip, its times, its
    /// key; ticks where the picked cell was visited.
    pub(super) fn log_strip(&self, run: &LogRun, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let prefs = Units::get(cx);
        let (t0, t1) = (
            run.time_ms.first().copied().unwrap_or(0.0),
            run.time_ms.last().copied().unwrap_or(0.0),
        );
        let span = (t1 - t0).max(1e-9);
        let frac = |t: f64| ((t - t0) / span) as f32;
        let stretches: Vec<Stretch> = run
            .strip
            .iter()
            .map(|s| {
                (
                    s.from as f32,
                    s.to as f32,
                    reason_color(run, s.reason.as_deref(), lt),
                )
            })
            .collect();
        let on_primary = self.shown_table() == Some(&run.table);
        let picked = self.picked.filter(|_| on_primary);
        let ticks: Vec<f32> = picked
            .map(|cell| {
                run.visits(cell)
                    .iter()
                    .map(|(a, b, _)| frac((a + b) / 2.0))
                    .collect()
            })
            .unwrap_or_default();
        let data = self.data.get(&run.table);
        let cell_words = |(c, r): (usize, usize)| -> Option<String> {
            let d = data?;
            let x = Shown::new(&d.x_format, &prefs);
            let y = Shown::new(&d.y_format, &prefs);
            Some(format!(
                "{} {} × {} {}",
                table_grid::bin_label(x.value(*d.x_bins.get(c)?), x.digits),
                x.units,
                table_grid::bin_label(y.value(*d.y_bins.get(r)?), y.digits),
                y.units
            ))
        };
        let header = section_header("Where in the log the samples came from", lt)
            .justify_between()
            .children(picked.and_then(cell_words).map(|at| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(format!("ticks: visits to {at}"))
            }));
        // What the pointer is over.
        let hover = self.strip_hover.and_then(|f| {
            let t = t0 + f as f64 * span;
            let i = sample_at(&run.time_ms, t)?;
            let reason = run
                .strip
                .iter()
                .find(|s| (s.from as f32) <= f && f <= s.to as f32)
                .and_then(|s| s.reason.clone());
            let what = reason.as_deref().map_or("Used", reason_words).to_string();
            let mut words = format!("{} · {what}", log_clock((t - t0) / 1000.0, false));
            let (rpm, load) = (run.rpm.get(i).copied(), run.load.get(i).copied());
            if let (Some(rpm), Some(load)) = (rpm, load) {
                if rpm.is_finite() && load.is_finite() {
                    let units = data.map(|d| d.y_format.units.clone()).unwrap_or_default();
                    words.push_str(&format!(
                        " · {} rpm, {} {units}",
                        count(rpm.round() as u64),
                        load.round()
                    ));
                }
            }
            Some((f, words))
        });
        let me = cx.entity().downgrade();
        let me_leave = me.clone();
        let strip = div()
            .id("autotune-log-strip")
            .relative()
            .w_full()
            .on_mouse_move(move |e: &MouseMoveEvent, _, cx| {
                let _ = me.update(cx, |this, cx| {
                    let Some(b) = this.strip_bounds else { return };
                    let inside = b.contains(&e.position);
                    let f = inside.then(|| {
                        f32::from(e.position.x - b.origin.x) / f32::from(b.size.width).max(1.0)
                    });
                    if f != this.strip_hover {
                        this.strip_hover = f;
                        cx.notify();
                    }
                });
            })
            .on_hover(move |over, _, cx| {
                if !*over {
                    let _ = me_leave.update(cx, |this, cx| {
                        this.strip_hover = None;
                        cx.notify();
                    });
                }
            })
            .child(
                div()
                    .w_full()
                    .on_children_prepainted({
                        let me = cx.entity().downgrade();
                        move |bounds, _, cx| {
                            if let Some(b) = bounds.first() {
                                let b = *b;
                                let _ = me.update(cx, |this, _| this.strip_bounds = Some(b));
                            }
                        }
                    })
                    .child(stretch_strip(
                        stretches,
                        ticks,
                        hover.as_ref().map(|(f, _)| *f),
                        18.0,
                        lt,
                    )),
            )
            .children(hover.map(|(f, words)| {
                // Kept inside the strip at either end.
                let left = relative(f.clamp(0.0, 1.0));
                div().absolute().top(px(-30.)).left(left).child(
                    div()
                        .ml(px(if f > 0.7 { -300.0 } else { 6.0 }))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border_strong)
                        .bg(colors.overlay)
                        .whitespace_nowrap()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .child(words),
                )
            }));
        let (_, at) = time_ticks(0.0, span / 1000.0, 7);
        let times = div()
            .relative()
            .w_full()
            .h(px(16.))
            .children(at.into_iter().map(|s| {
                let f = (s * 1000.0 / span) as f32;
                div()
                    .absolute()
                    .top_0()
                    .left(relative(f.clamp(0.0, 1.0)))
                    .child(
                        div()
                            .ml(px(if f > 0.97 {
                                -36.0
                            } else if f > 0.01 {
                                -14.0
                            } else {
                                0.0
                            }))
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::TINY))
                            .text_color(colors.faint)
                            .child(log_clock(s, false)),
                    )
            }));
        let total = run.samples.max(1) as f64;
        let key_item = |color: Hsla, label: String, n: usize| {
            h_flex()
                .gap(px(6.))
                .text_size(lt.text(text::SMALL))
                .child(div().size(px(10.)).rounded(px(2.)).bg(color))
                .child(label)
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.muted)
                        .child(format!("{:.0} %", 100.0 * n as f64 / total)),
                )
        };
        let key = h_flex()
            .w_full()
            .flex_wrap()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .child(key_item(
                reason_color(run, None, lt),
                "Used".into(),
                run.used,
            ))
            .children(run.left_out.iter().map(|(r, n)| {
                key_item(
                    reason_color(run, Some(r), lt),
                    reason_words(r).to_string(),
                    *n,
                )
            }));
        section_box(lt)
            .child(header)
            .child(
                v_flex()
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(12.))
                    .gap(px(8.))
                    .child(strip)
                    .child(times)
                    .child(key),
            )
            .into_any_element()
    }

    /// The grid's caption row on the log's page: the review's key and the
    /// Changes / Coverage switch.
    pub(super) fn log_legend(
        &self,
        data: &libretune_backend::table_internals::TableData,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let me = cx.entity().downgrade();
        let lens = if self.lens == Lens::Coverage {
            Lens::Coverage
        } else {
            Lens::Changes
        };
        h_flex()
            .w_full()
            .gap(px(12.))
            .items_center()
            .child(
                segmented(
                    "autotune-log-lens",
                    vec![("Changes", Lens::Changes), ("Coverage", Lens::Coverage)],
                    lens,
                    lt,
                    move |lens, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.lens = lens;
                            cx.notify();
                        });
                    },
                )
                .icons(&[icon::CHANGES, icon::COVERAGE]),
            )
            .child(div().flex_1().min_w_0().child(self.review_legend(data, lt)))
            .into_any_element()
    }

    /// What the log says about the picked cell: its visits, the mixture
    /// measured and wanted, and how its change does on held-back samples.
    /// `None` when the cell isn't the log's table's or has no samples.
    pub(super) fn log_cell_rows(
        &self,
        cell: (usize, usize),
        cx: &App,
    ) -> Option<Vec<(String, String)>> {
        let run = self.log.as_ref()?.run.as_ref()?;
        if self.shown_table() != Some(&run.table) {
            return None;
        }
        let prefs = Units::get(cx);
        let afr = |v: f64| {
            let (value, unit) = crate::readouts::shown(Some(v), "AFR", Some(2), &prefs);
            if unit.is_empty() || unit == "AFR" {
                value
            } else {
                format!("{value} {unit}")
            }
        };
        let result = run.result(cell)?;
        let visits = run.visits(cell).len();
        let mut rows = vec![(
            "Samples".to_string(),
            format!(
                "{} in {visits} {}",
                count(result.hits as u64),
                if visits == 1 { "visit" } else { "visits" }
            ),
        )];
        if result.mean_afr > 0.0 {
            rows.push(("Measured AFR".into(), afr(result.mean_afr)));
        }
        if result.target_afr > 0.0 {
            rows.push(("Target AFR".into(), afr(result.target_afr)));
        }
        let score: Option<&CellScore> = run
            .validation
            .as_ref()
            .and_then(|v| v.cells.iter().find(|c| (c.x, c.y) == cell));
        if let Some(s) = score {
            rows.push((
                "On held-back samples".into(),
                format!("{:.2} → {:.2} off", s.before, s.after),
            ));
        }
        Some(rows)
    }

    /// Why the log's samples were left out.
    pub(super) fn log_reasons(&self) -> Option<Vec<(String, u64)>> {
        let run = self.log.as_ref()?.run.as_ref()?;
        Some(
            run.left_out
                .iter()
                .map(|(r, n)| (r.clone(), *n as u64))
                .collect(),
        )
    }

    /// A word on the held-back check, under the reasons.
    pub(super) fn held_back_note(&self, lt: &Lt) -> AnyElement {
        crate::ui::note(
            "A fifth of the samples is held back at a time and used only to check \
             the changes: closer means the new table would have hit the target better \
             on driving it never saw.",
            lt,
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{held_back_words, length_words, reason_words};
    use libretune_backend::autotune_log::LogRun;
    use libretune_core::autotune::replay::ValidationScore;

    fn run(samples: usize, seconds: f64) -> LogRun {
        LogRun {
            path: String::new(),
            table: "ve".into(),
            second: None,
            samples,
            seconds,
            used: 0,
            left_out: Vec::new(),
            validation: None,
            strip: Vec::new(),
            time_ms: Vec::new(),
            cells: Vec::new(),
            rpm: Vec::new(),
            load: Vec::new(),
            results: Vec::new(),
        }
    }

    #[test]
    fn the_words_read_well() {
        assert_eq!(length_words(&run(48_210, 1460.0)), "24 min at 33 a second");
        assert_eq!(length_words(&run(400, 40.0)), "40 s at 10 a second");
        assert_eq!(reason_words("missing a reading"), "Missing a reading");
        assert_eq!(reason_words("clt below min_clt"), "Engine not warm");

        let mut r = run(10, 1.0);
        assert_eq!(held_back_words(&r).0, "—");
        r.validation = Some(ValidationScore {
            gain_pct: 38.2,
            worsened_pct: 3.0,
            scored: 100,
            folds: 5,
            cells: Vec::new(),
            cells_worse_pct: 4.0,
        });
        assert_eq!(
            held_back_words(&r),
            (
                "38 % closer".into(),
                "to the target; 4 % of cells worse".into()
            )
        );
        r.validation.as_mut().unwrap().gain_pct = -12.0;
        assert_eq!(held_back_words(&r).0, "12 % further");
    }
}
