//! Tools › Table Compare: two tables of the same size, cell by cell.
//!
//! Main's dialog listed every table for both sides and refused a pair of
//! different sizes after Compare; here B only offers tables the size of A,
//! and the comparison runs as soon as both are picked. The result is drawn
//! as the table itself (A's axes), each cell showing B − A on the diverging
//! ramp the AutoTune review uses, with main's High (≥ 10 %), Medium (5–10 %)
//! and Low counts above it.

use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::table_compare::{
    same_size, ComparableTable, TableComparisonResult, Variance,
};
use libretune_backend::table_internals::TableData;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    grid_cell, grid_corner, grid_frame, grid_head, grid_row, icon_path_button, menu_row, note,
    page_heading, section_box, select_button, stat_tile, tag, CellLook, Tone,
};

/// How the tab was left (`ViewState.table_compare`): the two tables.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedCompare {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
}

pub struct TableCompareView {
    backend: BackendHandle,
    saved: SavedCompare,
    tables: Vec<ComparableTable>,
    /// Table A as read (its axes label the grid).
    axes: Option<TableData>,
    result: Option<Result<TableComparisonResult, String>>,
}

impl TableCompareView {
    pub fn new(
        backend: BackendHandle,
        saved: Option<SavedCompare>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            backend,
            saved: saved.unwrap_or_default(),
            tables: Vec::new(),
            axes: None,
            result: None,
        };
        view.reload(cx);
        view
    }

    pub fn saved_state(&self) -> SavedCompare {
        self.saved.clone()
    }

    /// Read the tables again (a new INI, or the tune changed), then compare.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { b.comparable_tables().await });
        cx.spawn(async move |this, cx| {
            let tables = read.await.ok().and_then(|r| r.ok()).unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.tables = tables;
                if this.tables.is_empty() {
                    // No definition yet: keep the picks until there is one.
                    cx.notify();
                    return;
                }
                // A table the INI no longer has is let go.
                let known = |n: &Option<String>| {
                    n.as_ref()
                        .is_some_and(|n| this.tables.iter().any(|t| &t.name == n))
                };
                if !known(&this.saved.a) {
                    this.saved.a = None;
                }
                if !known(&this.saved.b) || !this.b_fits() {
                    this.saved.b = None;
                }
                this.compare(cx);
            });
        })
        .detach();
    }

    /// B is the size of A.
    fn b_fits(&self) -> bool {
        match (&self.saved.a, &self.saved.b) {
            (Some(a), Some(b)) => same_size(&self.tables, a).iter().any(|t| &t.name == b),
            _ => true,
        }
    }

    fn pick(&mut self, b_side: bool, name: String, cx: &mut Context<Self>) {
        if b_side {
            self.saved.b = Some(name);
        } else {
            self.saved.a = Some(name);
            if !self.b_fits() {
                self.saved.b = None;
            }
        }
        self.compare(cx);
    }

    fn swap(&mut self, cx: &mut Context<Self>) {
        let s = &mut self.saved;
        std::mem::swap(&mut s.a, &mut s.b);
        self.compare(cx);
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        self.result = None;
        self.axes = None;
        cx.notify();
        let (Some(a), Some(b)) = (self.saved.a.clone(), self.saved.b.clone()) else {
            return;
        };
        let read = self.backend.run(move |be| async move {
            let result = be
                .compare_tables(a.clone(), b)
                .await
                .map_err(|e| e.to_string());
            let axes = be.get_table_data(a).await.ok();
            (result, axes)
        });
        cx.spawn(async move |this, cx| {
            let Ok((result, axes)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.result = Some(result);
                this.axes = axes;
                cx.notify();
            });
        })
        .detach();
    }

    fn title(&self, name: &Option<String>) -> Option<String> {
        let name = name.as_ref()?;
        Some(
            self.tables
                .iter()
                .find(|t| &t.name == name)
                .map_or_else(|| name.clone(), |t| t.title.clone()),
        )
    }

    fn picker(&self, b_side: bool, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let options: Vec<(String, String, String)> = if b_side {
            match &self.saved.a {
                Some(a) => same_size(&self.tables, a)
                    .into_iter()
                    .map(|t| (t.name.clone(), t.title.clone(), size(t)))
                    .collect(),
                None => Vec::new(),
            }
        } else {
            self.tables
                .iter()
                .map(|t| (t.name.clone(), t.title.clone(), size(t)))
                .collect()
        };
        let shown = match (b_side, &self.saved.a, options.is_empty()) {
            (true, None, _) => "Pick table A first".to_string(),
            (true, Some(_), true) => "No other table this size".to_string(),
            _ => self
                .title(if b_side { &self.saved.b } else { &self.saved.a })
                .unwrap_or_else(|| "Choose a table".into()),
        };
        let this = cx.entity().downgrade();
        let lt2 = lt.clone();
        let id = if b_side { "compare-b" } else { "compare-a" };
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(
                div()
                    .text_size(lt.text(text::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(lt.colors.muted)
                    .child(if b_side { "Table B" } else { "Table A" }),
            )
            .child(
                select_button(id, shown)
                    .disabled(options.is_empty())
                    .dropdown_menu(move |popup, _, _| {
                        options
                            .iter()
                            .fold(popup.max_h(px(420.)), |popup, (name, title, size)| {
                                let (this, name) = (this.clone(), name.clone());
                                popup.item(menu_row(format!("{title}  ·  {size}"), &lt2).on_click(
                                    move |_, _, cx| {
                                        let _ = this
                                            .update(cx, |v, cx| v.pick(b_side, name.clone(), cx));
                                    },
                                ))
                            })
                    }),
            )
    }

    fn grid(&self, r: &TableComparisonResult, lt: &Lt) -> impl IntoElement {
        let mut by_cell = vec![None; r.rows * r.cols];
        for d in &r.differences {
            if d.row < r.rows && d.col < r.cols {
                by_cell[d.row * r.cols + d.col] = Some(d);
            }
        }
        let axes = self.axes.as_ref();
        let bin = |bins: Option<&Vec<f64>>, i: usize| {
            bins.and_then(|b| b.get(i))
                .map_or_else(|| i.to_string(), |v| trim(*v))
        };
        let x_name = axes.map_or("", |a| a.x_axis_name.as_str());
        let y_name = axes.map_or("", |a| a.y_axis_name.as_str());
        let steps = lt.colors.div.len();
        let head_w = px(64.);
        let cell_w = px(56.);
        // The highest row on top, as the table editor draws it.
        let rows = (0..r.rows).rev().map(|row| {
            grid_row(lt)
                .child(div().w(head_w).flex_shrink_0().child(grid_head(
                    bin(axes.map(|a| &a.y_bins), row),
                    false,
                    lt,
                )))
                .children((0..r.cols).map(|col| {
                    let d = by_cell[row * r.cols + col];
                    let look = CellLook {
                        change: d
                            .and_then(|d| crate::autotune_view::change_step(d.percent_diff, steps)),
                        ..Default::default()
                    };
                    div().w(cell_w).flex_shrink_0().child(grid_cell(
                        d.map_or_else(|| "·".to_string(), |d| signed(d.diff)),
                        look,
                        lt,
                    ))
                }))
        });
        let x_heads = grid_row(lt)
            .child(
                div()
                    .w(head_w)
                    .flex_shrink_0()
                    .child(grid_corner(x_name, y_name, lt)),
            )
            .children((0..r.cols).map(|col| {
                div().w(cell_w).flex_shrink_0().child(grid_head(
                    bin(axes.map(|a| &a.x_bins), col),
                    false,
                    lt,
                ))
            }));
        div()
            .id("compare-grid")
            .overflow_x_scroll()
            .child(grid_frame(lt).children(rows).child(x_heads))
    }

    fn results(&self, lt: &Lt) -> Option<AnyElement> {
        let colors = lt.colors;
        let r = match self.result.as_ref()? {
            Ok(r) => r,
            Err(e) => {
                return Some(
                    crate::ui::warn_note(format!("Couldn't compare: {e}"), lt).into_any_element(),
                )
            }
        };
        let total = r.rows * r.cols;
        if r.diff_count == 0 {
            return Some(
                note("The two tables are the same, cell for cell.", lt).into_any_element(),
            );
        }
        let count = |v: Variance| {
            r.differences
                .iter()
                .filter(|d| Variance::of(d.percent_diff) == v)
                .count()
        };
        let biggest = r
            .differences
            .iter()
            .max_by(|a, b| a.diff.abs().total_cmp(&b.diff.abs()))
            .map(|d| signed(d.diff))
            .unwrap_or_default();
        Some(
            v_flex()
                .gap(px(16.))
                .child(
                    h_flex()
                        .gap(px(12.))
                        .child(stat_tile(
                            "Cells changed",
                            format!("{} of {total}", r.diff_count),
                            format!(
                                "{:.0} % of the table",
                                r.diff_count as f64 * 100. / total.max(1) as f64
                            ),
                            lt,
                        ))
                        .child(stat_tile(
                            "Biggest change",
                            biggest,
                            "B − A, in the table's units",
                            lt,
                        ))
                        .child(stat_tile(
                            "Average change",
                            trim(r.avg_diff),
                            "Over the cells that changed",
                            lt,
                        )),
                )
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(tag(
                            format!("High ≥ 10 %: {}", count(Variance::High)),
                            Tone::Danger,
                            lt,
                        ))
                        .child(tag(
                            format!("Medium 5–10 %: {}", count(Variance::Medium)),
                            Tone::Warn,
                            lt,
                        ))
                        .child(tag(
                            format!("Low < 5 %: {}", count(Variance::Low)),
                            Tone::Neutral,
                            lt,
                        ))
                        .child(
                            div()
                                .ml_auto()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child("Each cell shows B − A; blue is lower in B, orange higher."),
                        ),
                )
                .child(self.grid(r, lt))
                .into_any_element(),
        )
    }
}

/// Pick A and B for the screenshots (`LIBRETUNE_DEBUG_OPEN=Compare:A+B`).
#[cfg(debug_assertions)]
impl TableCompareView {
    pub fn debug_pick(&mut self, a: String, b: String, cx: &mut Context<Self>) {
        self.saved = SavedCompare {
            a: Some(a),
            b: Some(b),
        };
        self.compare(cx);
    }
}

fn size(t: &ComparableTable) -> String {
    format!("{} × {}", t.cols, t.rows)
}

/// A number with no trailing zeros, up to two places.
fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A change with its sign: "+2.5", "−0.4".
fn signed(v: f64) -> String {
    let t = trim(v.abs());
    if v > 0.0 {
        format!("+{t}")
    } else if v < 0.0 {
        format!("−{t}")
    } else {
        t
    }
}

impl Render for TableCompareView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let pickers = h_flex()
            .gap(px(12.))
            .items_end()
            .child(self.picker(false, &lt, cx))
            .child(
                div().pb(px(2.)).child(
                    icon_path_button("compare-swap", icon::SWAP, "Swap A and B")
                        .disabled(self.saved.a.is_none() || self.saved.b.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.swap(cx))),
                ),
            )
            .child(self.picker(true, &lt, cx));
        div()
            .id("table-compare-page")
            .size_full()
            .overflow_y_scroll()
            .bg(colors.bg)
            .child(
                v_flex()
                    .max_w(px(1200.))
                    .mx_auto()
                    .px(px(28.))
                    .py(px(28.))
                    .gap(px(20.))
                    .child(page_heading(
                        "Table Compare",
                        "Two tables of the same size, cell by cell: how much B differs from A.",
                        &lt,
                    ))
                    .child(section_box(&lt).child(div().p(px(20.)).child(pickers)))
                    .children(self.results(&lt))
                    .when(self.tables.is_empty(), |d| {
                        d.child(note("Open a project to compare its tables.", &lt))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{signed, trim, SavedCompare};

    #[test]
    fn numbers_read_short_and_signed() {
        assert_eq!(trim(2.50), "2.5");
        assert_eq!(trim(3.0), "3");
        assert_eq!(trim(-0.001), "0");
        assert_eq!(signed(1.25), "+1.25");
        assert_eq!(signed(-4.0), "−4");
        let saved = SavedCompare {
            a: Some("veTable1Tbl".into()),
            b: Some("veTable2Tbl".into()),
        };
        let back: SavedCompare =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
    }
}
