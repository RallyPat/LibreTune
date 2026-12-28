//! The dyno tab (Tools › Dyno…): runs imported from a dynamometer's CSV,
//! TXT or TSV export, as main's dyno view has them. Power and torque
//! against RPM on two axes with the peaks marked, the runs on the right
//! (resizes, hides), one run drawn firm and another to compare dashed, with
//! the average difference and its curves.

use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::datalog::dyno::{
    difference_chart, dyno_chart, DifferenceChart, DynoComparison, DynoRun, DynoUnits,
};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, held_button, icon_path_button, note, section_box, section_header, segmented,
    series_plot, side_edge, stat_tile, warn_note, Series, SeriesMark, SeriesPlot, SideColumn,
    SideDrag, SideFold,
};

/// Which curves the chart draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    Both,
    Power,
    Torque,
}

/// How the tab was left (`ViewState.dyno`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedDyno {
    /// The files of the runs, in the list's order (read again on opening).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The run drawn firm, and the one compared with it (dashed).
    pub main: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<usize>,
    pub show: Show,
    pub units: DynoUnits,
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

/// The gap between the chart and the runs.
const GAP: f32 = 0.0;

pub struct DynoView {
    backend: BackendHandle,
    saved: SavedDyno,
    runs: Vec<DynoRun>,
    comparison: Option<DynoComparison>,
    problem: Option<String>,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
}

impl DynoView {
    pub fn new(backend: BackendHandle, saved: Option<SavedDyno>, cx: &mut Context<Self>) -> Self {
        let saved = saved.unwrap_or_default();
        let files = saved.files.clone();
        let mut view = Self {
            backend,
            saved,
            runs: Vec::new(),
            comparison: None,
            problem: None,
            side_drag: None,
            side_fold: SideFold::default(),
        };
        view.saved.files.clear();
        view.add_files(files, true, cx);
        view
    }

    pub fn saved_state(&self) -> SavedDyno {
        self.saved.clone()
    }

    /// Read runs from `files` and add them to the list. `restoring`: the
    /// tab's own files coming back, so the picks are kept and a missing
    /// file is only left out.
    fn add_files(&mut self, files: Vec<String>, restoring: bool, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        let read = self.backend.run(move |b| async move {
            let mut out = Vec::new();
            for path in files {
                let name = std::path::Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                out.push((path.clone(), b.load_dyno_run(path, name).await));
            }
            out
        });
        cx.spawn(async move |this, cx| {
            let Ok(read) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let mut failed = Vec::new();
                for (path, run) in read {
                    match run {
                        Ok(run) if !run.is_empty() => {
                            this.saved.files.push(path);
                            this.runs.push(run);
                        }
                        Ok(_) => failed.push(format!("{path}: no rows with RPM")),
                        Err(e) => failed.push(format!("{path}: {e}")),
                    }
                }
                if !restoring {
                    // The newest is the one to look at, against the one before.
                    let n = this.runs.len();
                    if n > 0 {
                        this.saved.main = n - 1;
                        this.saved.against = (n > 1).then(|| n - 2);
                    }
                    if !failed.is_empty() {
                        this.problem = Some(format!("Couldn't read {}", failed.join("; ")));
                    }
                }
                this.fix_picks();
                this.compare(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Keep the picks inside the list.
    fn fix_picks(&mut self) {
        let n = self.runs.len();
        if self.saved.main >= n {
            self.saved.main = n.saturating_sub(1);
        }
        if self
            .saved
            .against
            .is_some_and(|a| a >= n || a == self.saved.main)
        {
            self.saved.against = None;
        }
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        self.comparison = None;
        let (Some(a), Some(b)) = (
            self.saved.against.and_then(|i| self.runs.get(i)).cloned(),
            self.runs.get(self.saved.main).cloned(),
        ) else {
            return;
        };
        // Against the other run: the main one's change from it.
        let read = self
            .backend
            .run(move |be| async move { be.compare_dyno_runs(a, b).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(cmp)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.comparison = Some(cmp);
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let files = paths
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let _ = this.update(cx, |this, cx| {
                this.problem = None;
                this.add_files(files, false, cx);
            });
        })
        .detach();
    }

    fn remove(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.runs.len() {
            return;
        }
        self.runs.remove(i);
        self.saved.files.remove(i);
        let shift = |k: usize| if k > i { k - 1 } else { k };
        if self.saved.main == i {
            self.saved.main = self.runs.len().saturating_sub(1);
        } else {
            self.saved.main = shift(self.saved.main);
        }
        self.saved.against = match self.saved.against {
            Some(a) if a == i => None,
            Some(a) => Some(shift(a)),
            None => None,
        };
        self.fix_picks();
        self.compare(cx);
        cx.notify();
    }

    fn set_main(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.saved.against == Some(i) {
            self.saved.against = Some(self.saved.main);
        }
        self.saved.main = i;
        self.fix_picks();
        self.compare(cx);
        cx.notify();
    }

    fn set_against(&mut self, i: usize, cx: &mut Context<Self>) {
        self.saved.against = if self.saved.against == Some(i) {
            None
        } else {
            Some(i)
        };
        self.fix_picks();
        self.compare(cx);
        cx.notify();
    }

    fn toggle_side(&mut self, cx: &mut Context<Self>) {
        crate::ui::fold_side(
            &mut self.saved.side,
            &mut self.side_fold,
            |v: &mut Self| &mut v.side_fold,
            cx,
        );
    }

    fn chart(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let (pu, tu) = self.saved.units.names();
        let main = &self.runs[self.saved.main];
        let against = self.saved.against.and_then(|i| self.runs.get(i));
        let mut runs = vec![main];
        runs.extend(against);
        let chart = dyno_chart(&runs, self.saved.units);
        let (power_c, torque_c) = (colors.series[0], colors.series[3]);
        let show_p = self.saved.show != Show::Torque;
        let show_t = self.saved.show != Show::Power;
        let mut lines = Vec::new();
        // The compared run first, so the main one lies over it.
        for (k, r) in chart.runs.iter().enumerate().rev() {
            let dashed = k > 0;
            if show_p {
                lines.push(Series {
                    points: r.power.clone(),
                    color: power_c,
                    dashed,
                });
            }
            if show_t {
                lines.push(Series {
                    points: r.torque.clone(),
                    color: torque_c,
                    dashed,
                });
            }
        }
        let mut marks = Vec::new();
        if let Some(r) = chart.runs.first() {
            if let (true, Some((at, v, rpm))) = (show_p, r.power_peak) {
                marks.push(SeriesMark {
                    at,
                    color: power_c,
                    label: format!("{v:.0} {pu} at {rpm:.0} rpm").into(),
                });
            }
            if let (true, Some((at, v, rpm))) = (show_t, r.torque_peak) {
                marks.push(SeriesMark {
                    at,
                    color: torque_c,
                    label: format!("{v:.0} {tu} at {rpm:.0} rpm").into(),
                });
            }
        }
        let ticks = |t: &[(f32, f64)]| -> Vec<(f32, SharedString)> {
            t.iter()
                .map(|(f, v)| (*f, format!("{v:.0}").into()))
                .collect()
        };
        let (left, right) = match self.saved.show {
            Show::Both => (ticks(&chart.power_ticks), ticks(&chart.torque_ticks)),
            Show::Power => (ticks(&chart.power_ticks), Vec::new()),
            Show::Torque => (ticks(&chart.torque_ticks), Vec::new()),
        };
        let key = |color: Hsla, dashed: bool, label: String| {
            h_flex()
                .gap(px(6.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child({
                    let mark = div().w(px(16.)).h(px(0.)).border_t_2().border_color(color);
                    if dashed {
                        mark.border_dashed()
                    } else {
                        mark
                    }
                })
                .child(label)
        };
        let mut header = section_header("", lt).gap(px(14.));
        if show_p {
            header = header.child(key(power_c, false, format!("Power, {}", main.name)));
        }
        if show_t {
            header = header.child(key(torque_c, false, format!("Torque, {}", main.name)));
        }
        if let Some(a) = against {
            header = header.child(key(colors.faint, true, a.name.clone()));
        }
        let axes = match self.saved.show {
            Show::Both => format!("Left: {pu} · right: {tu}"),
            Show::Power => format!("Power in {pu}"),
            Show::Torque => format!("Torque in {tu}"),
        };
        header = header.child(
            div()
                .ml_auto()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(axes),
        );
        let plot = SeriesPlot {
            lines,
            marks,
            x_ticks: ticks(&chart.rpm_ticks),
            y_ticks: left,
            y2_ticks: right,
        };
        section_box(lt)
            .flex_1()
            .min_h(px(260.))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .pt(px(28.))
                    .pb(px(4.))
                    .child(series_plot(plot, lt)),
            )
    }

    fn difference(&self, lt: &Lt) -> Option<impl IntoElement> {
        let cmp = self.comparison.as_ref()?;
        let colors = lt.colors;
        let DifferenceChart {
            power,
            torque,
            rpm_ticks: rpm,
            ticks,
        } = difference_chart(cmp, self.saved.units);
        if rpm.is_empty() {
            return None;
        }
        let mut lines = Vec::new();
        if self.saved.show != Show::Torque {
            lines.push(Series {
                points: power,
                color: colors.series[0],
                dashed: false,
            });
        }
        if self.saved.show != Show::Power {
            lines.push(Series {
                points: torque,
                color: colors.series[3],
                dashed: false,
            });
        }
        let label = |t: &[(f32, f64)]| -> Vec<(f32, SharedString)> {
            t.iter().map(|(f, v)| (*f, signed(*v, 0).into())).collect()
        };
        let plot = SeriesPlot {
            lines,
            marks: Vec::new(),
            x_ticks: label(&rpm)
                .into_iter()
                .map(|(f, _)| f)
                .zip(rpm.iter().map(|(_, r)| format!("{r:.0}").into()))
                .collect(),
            y_ticks: label(&ticks),
            y2_ticks: Vec::new(),
        };
        Some(
            section_box(lt)
                .flex_shrink_0()
                .child(section_header(
                    format!("{} against {}", cmp.run_b.name, cmp.run_a.name),
                    lt,
                ))
                .child(
                    div()
                        .h(px(150.))
                        .px(px(12.))
                        .pt(px(10.))
                        .pb(px(4.))
                        .child(series_plot(plot, lt)),
                ),
        )
    }

    fn tiles(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let units = self.saved.units;
        let (pu, tu) = units.names();
        let main = &self.runs[self.saved.main];
        let peak = |p: Option<(f64, f64)>, conv: &dyn Fn(f64) -> f64, unit: &str| match p {
            Some((v, at)) => (format!("{:.0} {unit}", conv(v)), format!("at {at:.0} rpm")),
            None => ("—".into(), "not in the file".into()),
        };
        let (p, p_at) = peak(main.peak_hp, &|v| units.power(v), pu);
        let (t, t_at) = peak(main.peak_torque, &|v| units.torque(v), tu);
        let range = main
            .rpm_range()
            .map(|(a, b)| format!("{a:.0}–{b:.0}"))
            .unwrap_or_else(|| "—".into());
        let mut row = h_flex()
            .gap(px(12.))
            .child(stat_tile("Peak power", p, p_at, lt).flex_1())
            .child(stat_tile("Peak torque", t, t_at, lt).flex_1())
            .child(stat_tile("RPM", range, format!("{} points", main.len()), lt).flex_1());
        if let Some(cmp) = &self.comparison {
            let (value, hint) = match (cmp.total_hp_change, cmp.total_torque_change) {
                (Some(dp), _) => (
                    format!("{} {pu}", signed(units.power(dp), 1)),
                    match cmp.total_torque_change {
                        Some(dt) => format!("{} {tu} on average", signed(units.torque(dt), 1)),
                        None => "on average".into(),
                    },
                ),
                (None, Some(dt)) => (
                    format!("{} {tu}", signed(units.torque(dt), 1)),
                    "on average".into(),
                ),
                (None, None) => ("—".into(), "no overlapping RPM".into()),
            };
            let up = cmp
                .total_hp_change
                .or(cmp.total_torque_change)
                .unwrap_or(0.0);
            row = row.child(
                stat_tile(format!("Against {}", cmp.run_a.name), value, hint, lt)
                    .flex_1()
                    .text_color(if up > 0.0 {
                        colors.ok
                    } else if up < 0.0 {
                        colors.danger
                    } else {
                        colors.text
                    }),
            );
        }
        row
    }

    fn list(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let rows = self.runs.iter().enumerate().map(|(i, r)| {
            let main = i == self.saved.main;
            let against = self.saved.against == Some(i);
            let range = r
                .rpm_range()
                .map(|(a, b)| format!("{a:.0}–{b:.0} rpm"))
                .unwrap_or_default();
            let peak = r
                .peak_hp
                .map(|(v, _)| {
                    let (pu, _) = self.saved.units.names();
                    format!(" · {:.0} {pu}", self.saved.units.power(v))
                })
                .unwrap_or_default();
            h_flex()
                .id(("dyno-run", i))
                .px(px(14.))
                .py(px(10.))
                .gap(px(8.))
                .border_b_1()
                .border_color(colors.border)
                .cursor_pointer()
                .when(main, |r| r.bg(colors.accent_tint))
                .when(!main, |r| r.hover(|r| r.bg(colors.raised)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_main(i, cx)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child(r.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .child(format!("{range}{peak}")),
                        ),
                )
                .when(!main, |row| {
                    row.child(
                        button(
                            ("dyno-against", i),
                            if against { "Compared" } else { "Compare" },
                        )
                        .icon(Icon::empty().path(icon::COMPARE))
                        .map(|b| held_button(b, against, lt))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_against(i, cx)
                        })),
                    )
                })
                .child(
                    icon_path_button(("dyno-remove", i), icon::CLOSE, "Remove the run").on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove(i, cx)
                        }),
                    ),
                )
        });
        v_flex()
            .size_full()
            .bg(colors.panel)
            .border_l_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .h(px(46.))
                    .flex_shrink_0()
                    .pl(px(14.))
                    .pr(px(8.))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex_1()
                            .text_size(lt.text(text::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Runs"),
                    )
                    .child(
                        icon_path_button("dyno-add-side", icon::ADD, "Add runs from files…")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                    .child(
                        icon_path_button("dyno-hide", icon::SIDEBAR_RIGHT, "Hide the runs")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                    ),
            )
            .child(
                div()
                    .id("dyno-runs")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .child(div().p(px(14.)).child(note(
                        "Click a run to draw it; Compare draws another dashed, with the \
                         difference below.",
                        lt,
                    ))),
            )
    }
}

/// A number with its sign, a true minus.
fn signed(v: f64, digits: usize) -> String {
    let s = format!("{:.*}", digits, v.abs());
    if s.trim_start_matches(['0', '.']).is_empty() {
        s
    } else if v > 0.0 {
        format!("+{s}")
    } else {
        format!("−{s}")
    }
}

impl Render for DynoView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let units = segmented(
            "dyno-units",
            vec![
                ("hp · lb·ft", DynoUnits::HpLbFt),
                ("kW · Nm", DynoUnits::KwNm),
            ],
            self.saved.units,
            &lt,
            move |u, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.saved.units = u;
                    cx.notify();
                });
            },
        );
        let this = cx.entity().downgrade();
        let show = segmented(
            "dyno-show",
            vec![
                ("Both", Show::Both),
                ("Power", Show::Power),
                ("Torque", Show::Torque),
            ],
            self.saved.show,
            &lt,
            move |s, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.saved.show = s;
                    cx.notify();
                });
            },
        );
        let subtitle = match self.runs.get(self.saved.main) {
            Some(r) => match r.source_file.as_deref().map(std::path::Path::new) {
                Some(f) => format!(
                    "From {}",
                    f.file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_default()
                ),
                None => r.name.clone(),
            },
            None => "Runs from a dynamometer's export: CSV, TXT or TSV.".into(),
        };
        let mut main = v_flex()
            .size_full()
            .gap(px(14.))
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(lt.text(text::DISPLAY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Dyno"),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(lt.text(text::CONTROL))
                                    .text_color(colors.muted)
                                    .child(subtitle),
                            ),
                    )
                    .when(!self.runs.is_empty(), |h| h.child(show).child(units))
                    .when(!self.saved.side.open, |h| {
                        h.child(
                            icon_path_button(
                                "dyno-show-runs",
                                icon::SIDEBAR_RIGHT,
                                "Show the runs",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                        )
                    }),
            )
            .children(self.problem.clone().map(|p| warn_note(p, &lt)));
        if self.runs.is_empty() {
            main = main.child(
                section_box(&lt).child(
                    v_flex()
                        .items_center()
                        .gap(px(8.))
                        .py(px(48.))
                        .child(
                            Icon::empty()
                                .path(icon::DYNO)
                                .size(px(28.))
                                .text_color(colors.faint),
                        )
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child("No runs yet"),
                        )
                        .child(
                            div()
                                .max_w(px(460.))
                                .text_center()
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child(
                                    "Add a dynamometer's export: a CSV, TXT or TSV file with an \
                                     RPM column and power and/or torque columns. One that names no \
                                     unit is read as hp and lb·ft.",
                                ),
                        )
                        .child(
                            div().mt(px(8.)).child(
                                button("dyno-add", "Add runs…")
                                    .icon(Icon::empty().path(icon::ADD))
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                            ),
                        ),
                ),
            );
        } else {
            main = main
                .child(self.tiles(&lt))
                .child(self.chart(&lt))
                .children(self.difference(&lt));
        }
        let side = (!self.runs.is_empty() && self.side_fold.drawn(&self.saved.side)).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.saved.side.width + GAP))
                .h_full()
                .flex_shrink_0()
                .child(div().absolute().inset_0().child(self.list(&lt, cx)))
                .child(
                    side_edge(
                        "dyno-side-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.saved.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.saved.side.width = SideColumn::default().width;
                                cx.notify();
                            });
                        },
                    )
                    .left(px(-2.)),
                );
            self.side_fold
                .wrap("dyno-side-reveal", self.saved.side.width + GAP, column)
        });
        div()
            .id("dyno-page")
            .relative()
            .size_full()
            .bg(colors.bg)
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.saved.side.width = drag.width_at(e.position.x);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.side_drag = None;
                            cx.notify();
                        }),
                    )
            })
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(24.))
                            .py(px(20.))
                            .child(main),
                    )
                    .children(side),
            )
    }
}

/// Made-up runs for the screenshots (`LIBRETUNE_DEBUG_OPEN=Dyno`): two
/// pulls written as CSV files and added, the second compared with the first.
#[cfg(debug_assertions)]
impl DynoView {
    pub fn debug_seed(&mut self, cx: &mut Context<Self>) {
        let dir = std::env::temp_dir().join("libretune-debug-dyno");
        let _ = std::fs::create_dir_all(&dir);
        let mut files = Vec::new();
        for (name, gain) in [("Baseline", 1.0), ("New timing", 1.04)] {
            let mut csv = String::from("RPM,HP,Torque\n");
            let mut rpm = 2000.0;
            while rpm <= 7000.0 {
                let x = (rpm - 2000.0) / 5000.0;
                let torque = gain
                    * (95.0 + 45.0 * (std::f64::consts::PI * (x * 0.95)).sin()
                        - if x > 0.92 { 60.0 * (x - 0.92) } else { 0.0 });
                let hp = torque * rpm / 5252.0;
                csv += &format!("{rpm:.0},{hp:.1},{torque:.1}\n");
                rpm += 50.0;
            }
            let path = dir.join(format!("{name}.csv"));
            if std::fs::write(&path, csv).is_ok() {
                files.push(path.to_string_lossy().into_owned());
            }
        }
        self.runs.clear();
        self.saved.files.clear();
        self.add_files(files, false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{signed, SavedDyno, Show};
    use libretune_core::datalog::dyno::DynoUnits;

    #[test]
    fn differences_carry_their_sign_and_zero_none() {
        assert_eq!(signed(3.25, 1), "+3.2");
        assert_eq!(signed(-1.0, 0), "−1");
        assert_eq!(signed(0.0, 1), "0.0");
        assert_eq!(signed(-0.01, 1), "0.0");
    }

    #[test]
    fn the_tab_keeps_its_runs_and_picks() {
        let saved = SavedDyno {
            files: vec!["/a.csv".into(), "/b.csv".into()],
            main: 1,
            against: Some(0),
            show: Show::Power,
            units: DynoUnits::KwNm,
            ..Default::default()
        };
        let back: SavedDyno =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
    }
}
