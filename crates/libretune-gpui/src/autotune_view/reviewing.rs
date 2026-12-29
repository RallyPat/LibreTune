//! The AutoTune tab's review (M7 step 3): once a session stops with
//! changes, the tab shows them for taking. Each change is accepted (written
//! now) or rejected one by one, or all at once; the grid shows the changes,
//! the samples behind them, or the values before; the changes can be
//! smoothed first. Locked cells are left alone by AutoTune from then on.
//!
//! What a change is, smoothing, and taking changes are core's and the
//! backend's (`autotune::review`, `accept_autotune_changes`); this module
//! only shows them and keeps which were turned down.

use std::collections::HashMap;

use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::autotune_misc::AutoTuneHeatEntry;
use libretune_backend::ecu_write;
use libretune_backend::table_internals::TableData;
use libretune_core::autotune::review::{self, Proposal, Summary};
use libretune_core::table_grid;
use serde::{Deserialize, Serialize};

use super::{AutoTuneView, FEW};
use crate::assets::icon;
use crate::look::Lt;
use crate::table_prefs::TablePrefs;
use crate::table_view::Shown;
use crate::theme::text;
use crate::ui::{
    button, held_button, icon_button, icon_path_button, keep_cell_in_view, note, page_heading,
    primary_button, section_box, section_header, segmented, tag, Tone,
};
use crate::units::Units;

/// What the grid shows in the review.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lens {
    /// The values AutoTune proposes, coloured by the change.
    #[default]
    Changes,
    /// How many samples each cell has.
    Coverage,
    /// The values before.
    Before,
}

impl Lens {
    pub fn is_changes(&self) -> bool {
        *self == Lens::Changes
    }
}

/// A change's place in the review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// To be taken with the rest.
    Pending,
    Rejected,
    /// Locked: AutoTune leaves the cell alone.
    Locked,
}

/// The shown table's review, worked out once per frame.
pub struct Review {
    pub table: String,
    /// Each cell's proposal as the review takes it (smoothed when asked).
    pub proposals: HashMap<(usize, usize), Proposal>,
    /// The changes, largest first.
    pub changes: Vec<Proposal>,
    pub summary: Summary,
}

impl Review {
    pub fn choice(&self, view: &AutoTuneView, cell: (usize, usize)) -> Choice {
        if view.locked_on(&self.table).contains(&cell) {
            Choice::Locked
        } else if view
            .rejected
            .get(&self.table)
            .is_some_and(|r| r.contains(&cell))
        {
            Choice::Rejected
        } else {
            Choice::Pending
        }
    }

    /// The changes to take: neither rejected nor locked.
    pub fn pending(&self, view: &AutoTuneView) -> Vec<(usize, usize)> {
        self.changes
            .iter()
            .map(Proposal::cell)
            .filter(|c| self.choice(view, *c) == Choice::Pending)
            .collect()
    }
}

pub fn proposal_of(e: &AutoTuneHeatEntry) -> Proposal {
    Proposal {
        x: e.cell_x,
        y: e.cell_y,
        before: e.beginning_value,
        after: e.recommended_value,
        hits: e.hit_count,
        weight: e.hit_weighting,
    }
}

/// The smallest move worth calling a change: half the step the table
/// shows (one with 1 digit: 0.05).
pub fn shown_step(digits: usize) -> f64 {
    0.5 / 10f64.powi(digits.min(9) as i32)
}

/// A cell's place on the coverage ramp (0 thin … 1 well covered), by its
/// samples: full at four times "too few".
pub fn coverage(hits: u32) -> Option<f32> {
    // On the middle of the first colour (one sample) to that of the last.
    (hits > 0).then(|| ((hits as f32 / (FEW as f32 * 4.0)).min(1.0) * 7. + 0.5) / 8.)
}

/// "+4.8 %", "−2.0 %"; the space doesn't break, so a wrapping line
/// keeps the "%" with its number.
pub fn pct_text(pct: f64) -> String {
    let sign = if pct < 0.0 { '−' } else { '+' };
    format!("{sign}{:.1}\u{a0}%", pct.abs())
}

/// "Accept 40 changes".
pub fn accept_label(n: usize) -> String {
    match n {
        1 => "Accept 1 Change".into(),
        n => format!("Accept {n} Changes"),
    }
}

impl AutoTuneView {
    pub(super) fn locked_on(&self, table: &str) -> &std::collections::HashSet<(usize, usize)> {
        static NONE: std::sync::OnceLock<std::collections::HashSet<(usize, usize)>> =
            std::sync::OnceLock::new();
        self.locked
            .get(table)
            .unwrap_or_else(|| NONE.get_or_init(Default::default))
    }

    /// The shown table's review: `None` while a session runs or when it
    /// has no changes.
    pub(super) fn review(&self, cx: &App) -> Option<Review> {
        if self.running() || self.starting {
            return None;
        }
        let table = self.shown_table()?.clone();
        let data = self.data.get(&table)?;
        let heat = self.heat.get(&table)?;
        let all: Vec<Proposal> = heat
            .values()
            .filter(|e| e.hit_count > 0)
            .map(proposal_of)
            .collect();
        let all = if self.smoothed {
            review::smooth(&all)
        } else {
            all
        };
        let digits = Shown::new(&data.z_format, &Units::get(cx)).digits;
        let changes = review::changes(&all, shown_step(digits as usize));
        if changes.is_empty() {
            return None;
        }
        let summary = review::summary(&changes);
        Some(Review {
            table,
            proposals: all.into_iter().map(|p| (p.cell(), p)).collect(),
            changes,
            summary,
        })
    }

    fn reject(&mut self, cell: (usize, usize), on: bool, cx: &mut Context<Self>) {
        let Some(table) = self.shown_table().cloned() else {
            return;
        };
        let set = self.rejected.entry(table).or_default();
        if on {
            set.insert(cell);
        } else {
            set.remove(&cell);
        }
        self.picked = Some(cell);
        cx.notify();
    }

    fn reject_all(&mut self, cells: Vec<(usize, usize)>, cx: &mut Context<Self>) {
        let Some(table) = self.shown_table().cloned() else {
            return;
        };
        self.rejected.entry(table).or_default().extend(cells);
        cx.notify();
    }

    /// Locks or unlocks `cell` of the shown table: kept with the table's
    /// set-up, and the running session's.
    pub(super) fn lock(&mut self, cell: (usize, usize), on: bool, cx: &mut Context<Self>) {
        let Some(table) = self.shown_table().cloned() else {
            return;
        };
        let set = self.locked.entry(table.clone()).or_default();
        if on {
            set.insert(cell);
        } else {
            set.remove(&cell);
        }
        let cells: Vec<(usize, usize)> = set.iter().copied().collect();
        self.picked = Some(cell);
        cx.notify();
        let saved = self
            .backend
            .run(move |b| async move { b.set_autotune_locks(table, cells).await });
        cx.spawn(async move |this, cx| {
            if let Err(e) = saved.await.and_then(|r| r.map_err(|e| e.to_string())) {
                let _ = this.update(cx, |this, cx| {
                    this.problem = Some(format!("The lock wasn't kept: {e}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Takes `cells`' changes into the shown table (one step of the change
    /// history); `finish` lets the rest go, ending the review.
    fn accept(&mut self, cells: Vec<(usize, usize)>, finish: bool, cx: &mut Context<Self>) {
        let Some(table) = self.shown_table().cloned() else {
            return;
        };
        if self.accepting {
            return;
        }
        self.accepting = true;
        self.problem = None;
        cx.notify();
        let smoothed = self.smoothed;
        let name = table.clone();
        let taken = self.backend.run(move |b| async move {
            let taken = if cells.is_empty() {
                Ok(0)
            } else {
                match b
                    .accept_autotune_changes(name.clone(), cells, smoothed)
                    .await
                    .map_err(|e| e.to_string())
                {
                    // Taken into the tune, but not on the ECU.
                    Err(e) if ecu_write::kept(&e) => Err(e),
                    taken => Ok(taken?),
                }
            };
            if finish {
                b.discard_autotune_proposals(name.clone()).await?;
            }
            let heat = b.get_autotune_heatmap(Some(name)).await?;
            Ok::<_, libretune_backend::error::BackendError>((taken, heat))
        });
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let result = taken.await.and_then(|r| r.map_err(|e| e.to_string()));
            let wrote = matches!(&result, Ok((taken, _)) if *taken != Ok(0));
            let _ = this.update(cx, |this, cx| {
                this.accepting = false;
                match result {
                    Ok((taken, heat)) => {
                        this.problem = taken.err();
                        if finish {
                            this.rejected.remove(&table);
                            // The log's review is over too.
                            this.log = None;
                            this.log_reviewing = false;
                        }
                        this.put_heat(table, heat);
                        this.read_tables(cx);
                    }
                    Err(e) => this.problem = Some(format!("The changes weren't taken: {e}")),
                }
                cx.notify();
            });
            if wrote {
                let _ = workspace.update(cx, |w, cx| w.autotune_wrote(cx));
            }
        })
        .detach();
    }

    /// Picks `cell` and scrolls the grid to it.
    pub(super) fn show_cell(&mut self, cell: (usize, usize), cx: &mut Context<Self>) {
        self.picked = Some(cell);
        if let Some(data) = self.shown_table().and_then(|t| self.data.get(t)) {
            let rows = data.z_values.len().min(data.y_bins.len());
            let cols = data
                .z_values
                .first()
                .map_or(0, Vec::len)
                .min(data.x_bins.len());
            if cols > 0 && rows > 0 {
                let (c, r) = (cell.0.min(cols - 1), cell.1.min(rows - 1));
                let shown = if TablePrefs::get(cx).zero_at_bottom {
                    rows - 1 - r
                } else {
                    r
                };
                keep_cell_in_view(
                    &self.scroll,
                    (c, shown),
                    (cols, rows),
                    self.cell_w(cols),
                    Lt::get(cx).metrics.row,
                );
            }
        }
        cx.notify();
    }

    /// The change before or after the picked one.
    fn step_change(&mut self, rv: &Review, forward: bool, cx: &mut Context<Self>) {
        let n = rv.changes.len();
        if n == 0 {
            return;
        }
        let at = self
            .picked
            .and_then(|p| rv.changes.iter().position(|c| c.cell() == p));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.show_cell(rv.changes[next].cell(), cx);
        self.list_scroll.scroll_to_item(next);
    }

    pub(super) fn review_heading(
        &self,
        rv: &Review,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = format!("Review changes to {}", self.title_of(&rv.table));
        let s = rv.summary;
        let mut parts = Vec::new();
        if let Some(log) = &self.log {
            parts.push(format!("From {}", log.name));
        } else if let Some(d) = self.drove {
            let min = (d.as_secs() + 30) / 60;
            parts.push(if min < 1 {
                "From under a minute of driving".to_string()
            } else {
                format!("From {min} min of driving")
            });
        }
        parts.push(format!(
            "{} {} change, mean {}, largest {}",
            s.count,
            if s.count == 1 { "cell" } else { "cells" },
            pct_text(s.mean_pct),
            pct_text(s.largest_pct)
        ));
        let (mut rejected, mut locked) = (0, 0);
        for c in &rv.changes {
            match rv.choice(self, c.cell()) {
                Choice::Rejected => rejected += 1,
                Choice::Locked => locked += 1,
                Choice::Pending => {}
            }
        }
        if rejected > 0 {
            parts.push(format!("{rejected} rejected"));
        }
        if locked > 0 {
            parts.push(format!("{locked} locked"));
        }
        let me = cx.entity().downgrade();
        let lens = segmented(
            "autotune-lens",
            vec![
                ("Changes", Lens::Changes),
                ("Coverage", Lens::Coverage),
                ("Before", Lens::Before),
            ],
            self.lens,
            lt,
            move |lens, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.lens = lens;
                    cx.notify();
                });
            },
        )
        .icons(&[icon::CHANGES, icon::COVERAGE, icon::BEFORE]);
        let smooth = held_button(
            button("autotune-smooth", "Smooth the Changes").icon(Icon::empty().path(icon::SMOOTH)),
            self.smoothed,
            lt,
        )
        .tooltip(if self.smoothed {
            "Smoothed: each change evened with its neighbours'. Click to take them as measured."
        } else {
            "Even each change with its neighbours', weighted by their samples"
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.smoothed = !this.smoothed;
            cx.notify();
        }));
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(page_heading(title, parts.join(" · "), lt)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(12.))
                    .when(self.log.is_some(), |row| {
                        row.child(
                            button("autotune-log-summary", "Log Summary")
                                .icon(Icon::empty().path(icon::BACK))
                                .tooltip("Back to what the log showed")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.log_reviewing = false;
                                    if this.lens == Lens::Before {
                                        this.lens = Lens::Changes;
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(lens)
                    .child(smooth)
                    .child(self.view_toggles(cx)),
            )
            .into_any_element()
    }

    /// The grid's caption and key in the review.
    pub(super) fn review_legend(&self, data: &TableData, lt: &Lt) -> AnyElement {
        let colors = lt.colors;
        let units = if data.z_format.units.is_empty() {
            String::new()
        } else {
            format!(", {}", data.z_format.units)
        };
        let num = |s: String| {
            div()
                .font_family(text::NUM_FONT)
                .text_color(colors.faint)
                .child(s)
        };
        let ramp = |ramp: &[Hsla]| {
            h_flex()
                .rounded(px(3.))
                .overflow_hidden()
                .children(ramp.iter().map(|c| div().w(px(18.)).h(px(10.)).bg(*c)))
        };
        let row = h_flex()
            .w_full()
            .gap(px(12.))
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted);
        match self.lens {
            Lens::Changes => row
                .child(format!("Proposed values{units} · struck through: rejected"))
                .child(div().flex_1())
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(num(format!("−{:.0} %", super::SCALE_PCT)))
                        .child(ramp(&colors.div))
                        .child(num(format!("+{:.0} %", super::SCALE_PCT))),
                )
                .child(format!("Hatched: under {FEW} samples")),
            Lens::Coverage => row
                .child("Samples in each cell")
                .child(div().flex_1())
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(num("1".into()))
                        .child(ramp(&colors.heat))
                        .child(num(format!("{}+", FEW * 4))),
                )
                .child(format!("Hatched: under {FEW}")),
            Lens::Before => row.child(format!("The values before the session{units}")),
        }
        .into_any_element()
    }

    /// The changes, one by one, and taking them.
    pub(super) fn changes_card(&self, rv: &Review, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let Some(data) = self.data.get(&rv.table) else {
            return div().into_any_element();
        };
        let prefs = Units::get(cx);
        let x = Shown::new(&data.x_format, &prefs);
        let y = Shown::new(&data.y_format, &prefs);
        let z = Shown::new(&data.z_format, &prefs);
        let n = rv.changes.len();
        let at = self
            .picked
            .and_then(|p| rv.changes.iter().position(|c| c.cell() == p));
        let nav = {
            let back = icon_path_button(
                "autotune-change-prev",
                icon::CHEVRON_LEFT,
                "Previous change",
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(rv) = this.review(cx) {
                    this.step_change(&rv, false, cx);
                }
            }));
            let next = icon_path_button("autotune-change-next", icon::CHEVRON_RIGHT, "Next change")
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(rv) = this.review(cx) {
                        this.step_change(&rv, true, cx);
                    }
                }));
            h_flex()
                .items_center()
                .gap(px(2.))
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .font_family(text::NUM_FONT)
                .child(back)
                .child(match at {
                    Some(i) => format!("{} of {n}", i + 1),
                    None => format!("{n}"),
                })
                .child(next)
        };
        let header = section_header(
            if n == 1 {
                "1 change".to_string()
            } else {
                format!("{n} changes")
            },
            lt,
        )
        .justify_between()
        .child(nav);
        let value = |v: f64| table_grid::format_value(z.value(v), z.digits);
        let rows = rv.changes.iter().enumerate().map(|(i, p)| {
            let cell = p.cell();
            let choice = rv.choice(self, cell);
            let picked = self.picked == Some(cell);
            let label = format!(
                "{} × {}",
                table_grid::bin_label(
                    x.value(data.x_bins.get(p.x).copied().unwrap_or(0.0)),
                    x.digits
                ),
                table_grid::bin_label(
                    y.value(data.y_bins.get(p.y).copied().unwrap_or(0.0)),
                    y.digits
                ),
            );
            let pct = p.pct();
            let actions = match choice {
                Choice::Pending => h_flex()
                    .gap(px(2.))
                    .child(
                        icon_path_button(("autotune-reject", i), icon::MULTIPLY, "Reject")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.reject(cell, true, cx);
                            })),
                    )
                    .child(
                        icon_button(
                            ("autotune-accept", i),
                            IconName::Check,
                            "Accept: write this cell now",
                        )
                        .disabled(self.accepting)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.picked = Some(cell);
                            this.accept(vec![cell], false, cx);
                        })),
                    ),
                Choice::Rejected => h_flex()
                    .gap(px(2.))
                    .child(
                        icon_path_button(
                            ("autotune-lock", i),
                            icon::LOCK,
                            "Lock: AutoTune leaves this cell alone from now on",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.lock(cell, true, cx);
                        })),
                    )
                    .child(
                        icon_path_button(("autotune-restore", i), icon::UNDO, "Keep this change")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.reject(cell, false, cx);
                            })),
                    ),
                Choice::Locked => h_flex().gap(px(2.)).child(
                    icon_path_button(("autotune-unlock", i), icon::UNLOCK, "Unlock").on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.lock(cell, false, cx);
                        }),
                    ),
                ),
            };
            let muted = choice != Choice::Pending;
            let mark = match choice {
                Choice::Pending => tag(
                    pct_text(pct),
                    if pct >= 0.0 { Tone::Warn } else { Tone::Accent },
                    lt,
                )
                .into_any_element(),
                Choice::Rejected => caption("Rejected", lt),
                Choice::Locked => caption("Locked", lt),
            };
            // Two lines, so a narrow column still fits it: the cell and
            // its mark, then from what to what; the buttons beside both.
            h_flex()
                .id(("autotune-change", i))
                .w_full()
                .py(px(8.))
                .px(px(16.))
                .gap(px(8.))
                .items_center()
                .border_b_1()
                .border_color(colors.border)
                .text_size(lt.text(text::CONTROL))
                .cursor_pointer()
                .when(picked, |r| r.bg(colors.accent_tint))
                .when(!picked, |r| r.hover(|h| h.bg(colors.raised)))
                .on_click(cx.listener(move |this, _, _, cx| this.show_cell(cell, cx)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .font_family(text::NUM_FONT)
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .items_center()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .when(muted, |d| d.text_color(colors.muted))
                                        .child(label),
                                )
                                .child(div().flex_shrink_0().child(mark)),
                        )
                        .child(
                            h_flex()
                                .gap(px(4.))
                                .text_color(colors.muted)
                                .child(format!("{} →", value(p.before)))
                                .child(
                                    div()
                                        .text_color(if muted { colors.faint } else { colors.text })
                                        .when(muted, |d| d.line_through())
                                        .child(value(p.after)),
                                ),
                        ),
                )
                .child(div().flex_shrink_0().child(actions))
        });
        let list = div()
            .id("autotune-changes")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .child(v_flex().children(rows));
        let pending = rv.pending(self);
        let connected = self.connected(cx);
        let words = if connected {
            "Accepting writes the cells to the ECU's memory, one step you can undo. \
             Burn keeps them after the ignition goes off."
        } else {
            "Accepting writes the cells to the tune, one step you can undo. Connected, \
             they go to the ECU when it is synced."
        };
        let all_turned_down = pending.is_empty();
        let primary = if all_turned_down {
            primary_button("autotune-done", "Done")
                .icon(Icon::new(IconName::Check))
                .disabled(self.accepting)
                .tooltip("None to take: let the proposals go")
                .on_click(cx.listener(|this, _, _, cx| this.accept(Vec::new(), true, cx)))
        } else {
            let cells = pending.clone();
            primary_button(
                "autotune-accept-all",
                if self.accepting {
                    "Writing…".to_string()
                } else {
                    accept_label(pending.len())
                },
            )
            .icon(Icon::new(IconName::Check))
            .disabled(self.accepting)
            .on_click(cx.listener(move |this, _, _, cx| this.accept(cells.clone(), true, cx)))
        };
        let reject_all = {
            let cells = pending.clone();
            button("autotune-reject-all", "Reject All")
                .icon(Icon::empty().path(icon::MULTIPLY))
                .disabled(all_turned_down || self.accepting)
                .on_click(cx.listener(move |this, _, _, cx| this.reject_all(cells.clone(), cx)))
        };
        let footer = v_flex()
            .p(px(16.))
            .gap(px(12.))
            .border_t_1()
            .border_color(colors.border)
            .child(note(words, lt))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(reject_all.w_full()))
                    .child(div().flex_1().child(primary.w_full())),
            );
        section_box(lt)
            .h_full()
            .min_h_0()
            .child(header)
            .child(list)
            .child(footer)
            .into_any_element()
    }
}

fn caption(s: &'static str, lt: &Lt) -> AnyElement {
    div()
        .text_size(lt.text(text::SMALL))
        .text_color(lt.colors.faint)
        .child(s)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{accept_label, coverage, pct_text, shown_step};

    #[test]
    fn a_change_is_one_the_table_shows() {
        assert!((shown_step(1) - 0.05).abs() < 1e-12);
        assert!((shown_step(0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn coverage_fills_up_at_four_times_too_few() {
        let band = |hits| coverage(hits).map(|t| (t * 8.) as usize);
        assert_eq!(band(0), None);
        assert_eq!(band(1), Some(0));
        assert_eq!(band(8), Some(1));
        assert_eq!(band(40), Some(4));
        assert_eq!(band(80), Some(7));
        assert_eq!(band(500), Some(7));
    }

    #[test]
    fn the_words_read_well() {
        assert_eq!(pct_text(4.84), "+4.8\u{a0}%");
        assert_eq!(pct_text(-2.0), "−2.0\u{a0}%");
        assert_eq!(accept_label(1), "Accept 1 Change");
        assert_eq!(accept_label(40), "Accept 40 Changes");
    }
}
