//! The ECU's tune differs from the project's (after a connect reads it):
//! what differs, dialog by dialog, and which one to keep.
//!
//! Only the changed settings are listed, the project's value beside the
//! ECU's: easier to read than two copies of each dialog. Until the user
//! picks, the app shows the project's tune and the ECU runs its own.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::collections::HashMap;

use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::ecu_write;
use libretune_backend::table_internals::TableData;
use libretune_backend::tune_mismatch_view::{TuneMismatchDialogIndexEntry, TuneMismatchDialogView};

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, note, primary_button};
use crate::workspace::Workspace;

/// One setting that differs.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffRow {
    pub label: String,
    pub project: String,
    pub ecu: String,
}

/// The changed settings of one dialog, labelled as the dialog labels them.
/// A table or curve is one row ("12 cells differ"), however many of its
/// arrays changed.
pub fn differences(view: &TuneMismatchDialogView) -> Vec<DiffRow> {
    let labels = field_labels(&view.definition.components);
    let mut rows = Vec::new();
    let mut grids = std::collections::BTreeSet::new();
    for name in &view.changed_names {
        let label = labels
            .get(name)
            .cloned()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| name.clone());
        let scalar = view.project_strings.contains_key(name)
            || view.ecu_strings.contains_key(name)
            || view.project_numbers.contains_key(name)
            || view.ecu_numbers.contains_key(name);
        if scalar {
            rows.push(DiffRow {
                label,
                project: shown(name, &view.project_strings, &view.project_numbers),
                ecu: shown(name, &view.ecu_strings, &view.ecu_numbers),
            });
        } else if let Some(t) = view.project_tables.get(name) {
            grids.insert(t.name.clone());
        } else if let Some(c) = view.project_curves.get(name) {
            grids.insert(c.name.clone());
        } else {
            // A table's values or bins on their own.
            let project = match view.array_differences.get(name) {
                Some(1) => "1 value differs".to_string(),
                Some(n) => format!("{n} values differ"),
                None => "values differ".to_string(),
            };
            rows.push(DiffRow {
                label,
                project,
                ecu: String::new(),
            });
        }
    }
    for name in &grids {
        let row = if let (Some(p), Some(e)) =
            (view.project_tables.get(name), view.ecu_tables.get(name))
        {
            let n = differing_cells(p, e);
            (n > 0).then(|| DiffRow {
                label: titled(&p.title, name),
                project: format!("{n} {} differ", if n == 1 { "cell" } else { "cells" }),
                ecu: String::new(),
            })
        } else if let (Some(p), Some(e)) =
            (view.project_curves.get(name), view.ecu_curves.get(name))
        {
            let n = differing(&p.x_bins, &e.x_bins) + differing(&p.y_bins, &e.y_bins);
            (n > 0).then(|| DiffRow {
                label: titled(&p.title, name),
                project: format!("{n} {} differ", if n == 1 { "point" } else { "points" }),
                ecu: String::new(),
            })
        } else {
            None
        };
        rows.extend(row);
    }
    rows
}

fn titled(title: &str, name: &str) -> String {
    if title.trim().is_empty() {
        name.to_string()
    } else {
        title.trim().to_string()
    }
}

fn differing(a: &[f64], b: &[f64]) -> usize {
    a.iter().zip(b).filter(|(x, y)| !close(**x, **y)).count() + a.len().abs_diff(b.len())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

fn differing_cells(a: &TableData, b: &TableData) -> usize {
    let cells = a
        .z_values
        .iter()
        .flatten()
        .zip(b.z_values.iter().flatten())
        .filter(|(x, y)| !close(**x, **y))
        .count();
    let bins = a
        .x_bins
        .iter()
        .zip(&b.x_bins)
        .chain(a.y_bins.iter().zip(&b.y_bins))
        .filter(|(x, y)| !close(**x, **y))
        .count();
    cells + bins
}

/// A value as text: a string constant's text, else the number with no
/// more decimals than it needs (up to 4).
fn shown(name: &str, strings: &HashMap<String, String>, numbers: &HashMap<String, f64>) -> String {
    if let Some(s) = strings.get(name) {
        return s.clone();
    }
    match numbers.get(name) {
        Some(v) => {
            let text = format!("{v:.4}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            if text == "-0" { "0" } else { text }.to_string()
        }
        None => "—".into(),
    }
}

/// Every labelled field in a dialog's components: constant name → label.
fn field_labels(components: &[libretune_core::ini::DialogComponent]) -> HashMap<String, String> {
    let mut labels = HashMap::new();
    for c in components {
        // Fields, checkboxes, sliders… all carry a label and a name.
        if let Ok(serde_json::Value::Object(o)) = serde_json::to_value(c) {
            if let (Some(serde_json::Value::String(name)), Some(serde_json::Value::String(label))) =
                (o.get("name"), o.get("label"))
            {
                let label = label.trim().trim_end_matches(':').trim();
                if !label.is_empty() {
                    labels
                        .entry(name.clone())
                        .or_insert_with(|| label.to_string());
                }
            }
        }
    }
    labels
}

pub struct TuneDiff {
    backend: BackendHandle,
    /// What the sidebar calls each dialog and table, for entries the
    /// definition gives no title.
    labels: HashMap<String, String>,
    index: Option<Vec<TuneMismatchDialogIndexEntry>>,
    picked: usize,
    rows: Option<Vec<DiffRow>>,
    problem: Option<String>,
    /// A choice is being applied.
    applying: bool,
}

impl TuneDiff {
    fn new(
        backend: BackendHandle,
        labels: HashMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = Self {
            backend,
            labels,
            index: None,
            picked: 0,
            rows: None,
            problem: None,
            applying: false,
        };
        let listed = this
            .backend
            .run(|b| async move { b.get_tune_mismatch_dialog_index().await });
        cx.spawn(async move |this, cx| {
            let result = listed.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(index) => {
                        this.index = Some(index);
                        this.pick(0, cx);
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        this
    }

    fn pick(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.index.as_ref().and_then(|x| x.get(i)) else {
            self.rows = Some(Vec::new());
            return;
        };
        self.picked = i;
        self.rows = None;
        let name = entry.name.clone();
        let view = self
            .backend
            .run(move |b| async move { b.get_tune_mismatch_dialog_view(name).await });
        cx.spawn(async move |this, cx| {
            let result = view.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if this.picked == i {
                    match result {
                        Ok(v) => this.rows = Some(differences(&v)),
                        Err(e) => this.problem = Some(e),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Keep the ECU's tune (`ecu`) or write the project's to it.
    fn apply(
        &mut self,
        ecu: bool,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        self.applying = true;
        self.problem = None;
        cx.notify();
        let done = self.backend.run(move |b| async move {
            if ecu {
                b.use_ecu_tune().await
            } else {
                b.use_project_tune().await
            }
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.applying = false;
                match result {
                    Ok(()) => {
                        let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                        let _ = workspace.update(cx, |w, cx| w.tune_diff_settled(ecu, cx));
                    }
                    Err(e) if ecu_write::sent_but_not_burned(&e) => {
                        let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                        let _ = workspace.update(cx, |w, cx| w.sent_but_not_burned(e, cx));
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for TuneDiff {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let index = self.index.clone().unwrap_or_default();
        let list = v_flex()
            .id("tune-diff-list")
            .w(px(220.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scrollbar()
            .gap(px(2.))
            .children(index.iter().enumerate().map(|(i, e)| {
                let on = i == self.picked;
                h_flex()
                    .id(("tune-diff-entry", i))
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(lt.text(text::ROW))
                    .when(on, |r| r.bg(colors.accent_tint).text_color(colors.accent))
                    .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx)))
                    .child(div().flex_1().min_w_0().truncate().child(titled(
                        &e.title,
                        self.labels.get(&e.name).unwrap_or(&e.name),
                    )))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::TINY))
                            .text_color(colors.muted)
                            .child(e.changed_count.to_string()),
                    )
            }));
        let head = |t: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .text_size(lt.text(text::LABEL))
                .text_color(colors.muted)
                .child(t)
        };
        let rows = self.rows.clone();
        let table = v_flex()
            .id("tune-diff-rows")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scrollbar()
            .child(
                h_flex()
                    .px(px(12.))
                    .py(px(6.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(head("Setting"))
                    .child(head("This project"))
                    .child(head("The ECU")),
            )
            .children(rows.iter().flatten().enumerate().map(|(i, r)| {
                let value = |t: &str| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::CONTROL))
                        .child(t.to_string())
                };
                h_flex()
                    .px(px(12.))
                    .py(px(7.))
                    .gap(px(12.))
                    .when(i % 2 == 1, |r| r.bg(colors.raised))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(lt.text(text::ROW))
                            .child(r.label.clone()),
                    )
                    .child(value(&r.project))
                    .child(value(&r.ecu).text_color(colors.warn))
            }))
            .when(rows.is_none(), |t| {
                t.child(div().p(px(12.)).text_color(colors.muted).child("Reading…"))
            });
        v_flex()
            .gap(px(12.))
            .child(note(
                "The ECU runs a tune that differs from this project's. LibreTune shows the \
                 project's until you pick. Use the ECU's: the project takes the ECU's \
                 tune. Use the project's: LibreTune writes it to the ECU and burns it.",
                &lt,
            ))
            .child(
                h_flex().h(px(360.)).gap(px(12.)).child(list).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(colors.border)
                        .overflow_hidden()
                        .child(table),
                ),
            )
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

/// Show the difference report over `window`.
pub fn open(
    backend: BackendHandle,
    labels: HashMap<String, String>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| TuneDiff::new(backend, labels, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let applying = view.read(cx).applying;
        let (v1, v2, w1, w2) = (
            view.clone(),
            view.clone(),
            workspace.clone(),
            workspace.clone(),
        );
        dialog
            .w(px(860.))
            .title("The ECU's tune is different")
            .child(view.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        button("tune-diff-later", "Decide Later")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("tune-diff-ecu")
                            .outline()
                            .label(if applying {
                                "Working…"
                            } else {
                                "Use the ECU's"
                            })
                            .on_click(move |_, window, cx| {
                                let w = w1.clone();
                                v1.update(cx, |v, cx| v.apply(true, w, window, cx));
                            }),
                    )
                    .child(
                        primary_button("tune-diff-project", "Use the Project's").on_click(
                            move |_, window, cx| {
                                let w = w2.clone();
                                v2.update(cx, |v, cx| v.apply(false, w, window, cx));
                            },
                        ),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::{differences, DiffRow};
    use libretune_backend::tune_mismatch_view::TuneMismatchDialogView;
    use libretune_core::ini::{DialogComponent, DialogDefinition};
    use std::collections::HashMap;

    #[test]
    fn changed_settings_read_with_their_dialog_labels() {
        let view = TuneMismatchDialogView {
            name: "engine".into(),
            title: "Engine".into(),
            definition: DialogDefinition {
                name: "engine".into(),
                title: "Engine".into(),
                components: vec![DialogComponent::Field {
                    label: "Displacement:".into(),
                    name: "displacement".into(),
                    visibility_condition: None,
                    enabled_condition: None,
                }],
                layout_hint: None,
                topic_help: None,
            },
            changed_names: vec![
                "displacement".into(),
                "nCylinders".into(),
                "ecuName".into(),
                "veTable".into(),
            ],
            project_numbers: HashMap::from([
                ("displacement".into(), 1.8),
                ("nCylinders".into(), 4.0),
            ]),
            ecu_numbers: HashMap::from([
                ("displacement".into(), 1.6000000001),
                ("nCylinders".into(), 6.0),
            ]),
            project_strings: HashMap::from([("ecuName".into(), "track".into())]),
            ecu_strings: HashMap::from([("ecuName".into(), "street".into())]),
            project_tables: HashMap::new(),
            ecu_tables: HashMap::new(),
            project_curves: HashMap::new(),
            ecu_curves: HashMap::new(),
            array_differences: HashMap::from([("veTable".into(), 12)]),
        };
        let row = |label: &str, project: &str, ecu: &str| DiffRow {
            label: label.into(),
            project: project.into(),
            ecu: ecu.into(),
        };
        assert_eq!(
            differences(&view),
            vec![
                row("Displacement", "1.8", "1.6"),
                row("nCylinders", "4", "6"),
                row("ecuName", "track", "street"),
                row("veTable", "12 values differ", ""),
            ]
        );
    }
}
