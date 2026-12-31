//! The ECU's tune differs from the project's (after a connect reads it):
//! what differs, dialog by dialog, and which one to keep.
//!
//! Only the changed settings are listed, the project's value beside the
//! ECU's: easier to read than two copies of each dialog. Until the user
//! picks, the app shows the project's tune and the ECU runs its own.
//!
//! After a firmware change the project's tune is one for other firmware
//! ([`CarriedOver`]). Then the question is whether to bring it over, and the
//! list also has the settings that can't be.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::collections::HashMap;

use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::carry_over::{CarriedOver, WhyLeft};
use libretune_backend::identify::firmware_name;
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

/// What the dialog says and which choice it recommends.
#[derive(Debug, Clone, PartialEq)]
struct Words {
    title: &'static str,
    note: String,
    /// The label of the button that writes the project's tune.
    project: &'static str,
    /// The project's tune is the choice to make; else the ECU's.
    recommend_project: bool,
    /// Asked before the project's tune is written, when that is risky.
    warning: Option<String>,
}

fn words(carried: Option<&CarriedOver>) -> Words {
    let Some(c) = carried else {
        return Words {
            title: "The ECU's tune is different",
            note: "The ECU runs a tune that differs from this project's. LibreTune shows the \
                   project's until you pick. Use the ECU's: the project takes the ECU's \
                   tune. Use the project's: LibreTune writes it to the ECU and burns it."
                .into(),
            project: "Use the Project's",
            recommend_project: true,
            warning: None,
        };
    };
    let (from, to) = (firmware_name(&c.from), firmware_name(&c.to));
    let kept = "Your old tune is kept in the project's restorePoints folder either way.";
    if c.same_firmware {
        let stay = match c.left.len() {
            0 => String::new(),
            1 => ", except the one under Not Brought Over".into(),
            n => format!(", except the {n} under Not Brought Over"),
        };
        Words {
            title: "Bring your tune over?",
            note: format!(
                "Your tune was made for {from}, and the ECU now runs {to}. LibreTune can move \
                 your settings by name{stay}. Nothing is burned until you press Burn. {kept}"
            ),
            project: "Bring My Tune Over",
            recommend_project: true,
            warning: None,
        }
    } else {
        Words {
            title: "Your tune is for other firmware",
            note: format!(
                "Your tune was made for {from}, and the ECU now runs {to}. The two use some of \
                 the same names for settings that don't work the same way, so start from the \
                 ECU's tune. {kept}"
            ),
            project: "Bring My Tune Over Anyway",
            recommend_project: false,
            warning: Some(format!(
                "It was made for {from}. A setting with the same name can mean something else \
                 in {to}. Check pins, sensors, injectors and ignition before you start the \
                 engine. Nothing is burned until you press Burn."
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picked {
    Dialog(usize),
    /// The settings that aren't brought over.
    Left,
}

/// Which tune was picked, once it is in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    /// The project has the ECU's.
    Ecu,
    /// The ECU has the project's; one from other firmware isn't burned.
    Project { burned: bool },
}

pub struct TuneDiff {
    backend: BackendHandle,
    /// Set when the project's tune was made for other firmware.
    carried: Option<CarriedOver>,
    /// What the sidebar calls each dialog and table, for entries the
    /// definition gives no title.
    labels: HashMap<String, String>,
    index: Option<Vec<TuneMismatchDialogIndexEntry>>,
    picked: Picked,
    rows: Option<Vec<DiffRow>>,
    problem: Option<String>,
    /// A choice is being applied.
    applying: bool,
}

impl TuneDiff {
    fn new(
        backend: BackendHandle,
        carried: Option<CarriedOver>,
        labels: HashMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = Self {
            backend,
            carried,
            labels,
            index: None,
            picked: Picked::Dialog(0),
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
                        #[cfg(debug_assertions)]
                        if std::env::var("LIBRETUNE_DEBUG_TUNE_DIFF").is_ok_and(|p| p == "left") {
                            this.picked = Picked::Left;
                        }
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
            // Nothing differs but what stays behind.
            if self.carried.as_ref().is_some_and(|c| !c.left.is_empty()) {
                self.picked = Picked::Left;
            }
            return;
        };
        self.picked = Picked::Dialog(i);
        self.rows = None;
        let name = entry.name.clone();
        let view = self
            .backend
            .run(move |b| async move { b.get_tune_mismatch_dialog_view(name).await });
        cx.spawn(async move |this, cx| {
            let result = view.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if this.picked == Picked::Dialog(i) {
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
                b.use_ecu_tune().await.map(|()| Settled::Ecu)
            } else {
                let burned = b.use_project_tune().await?;
                Ok(Settled::Project { burned })
            }
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.applying = false;
                match result {
                    Ok(settled) => {
                        let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                        let _ = workspace.update(cx, |w, cx| w.tune_diff_settled(settled, cx));
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Write the project's tune, after the warning if there is one.
    fn use_project(
        &mut self,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(warning) = words(self.carried.as_ref()).warning else {
            return self.apply(false, workspace, window, cx);
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Bring this tune over anyway?",
            Some(&warning),
            &["Bring It Over", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.apply(false, workspace, window, cx)
                });
            }
        })
        .detach();
    }

    /// What the list on the right shows: the rows, and what its two value
    /// columns are called.
    fn shown_rows(&self) -> (Option<Vec<DiffRow>>, [&'static str; 2]) {
        let Some(carried) = &self.carried else {
            return (self.rows.clone(), ["This project", "The ECU"]);
        };
        if self.picked != Picked::Left {
            return (self.rows.clone(), ["Your tune", "The ECU"]);
        }
        let rows = carried.left.iter().map(|l| DiffRow {
            label: l.label.clone(),
            project: match l.why {
                WhyLeft::Changed => "Changed",
                WhyLeft::Gone => "Doesn't exist",
            }
            .into(),
            ecu: match l.why {
                WhyLeft::Changed => "Keeps its value",
                WhyLeft::Gone => "",
            }
            .into(),
        });
        (Some(rows.collect()), ["Why", "The ECU"])
    }
}

impl Render for TuneDiff {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let index = self.index.clone().unwrap_or_default();
        let left = self.carried.as_ref().map_or(0, |c| c.left.len() as u32);
        let mut entries: Vec<_> = index
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let label = titled(&e.title, self.labels.get(&e.name).unwrap_or(&e.name));
                (Picked::Dialog(i), label, e.changed_count)
            })
            .collect();
        if left > 0 && self.index.is_some() {
            entries.push((Picked::Left, "Not Brought Over".to_string(), left));
        }
        let list = v_flex()
            .id("tune-diff-list")
            .w(px(220.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scrollbar()
            .gap(px(2.))
            .children(
                entries
                    .into_iter()
                    .enumerate()
                    .map(|(n, (what, label, count))| {
                        let on = what == self.picked;
                        // Apart from the differences above it.
                        let apart = what == Picked::Left && n > 0;
                        h_flex()
                            .id(("tune-diff-entry", n))
                            .px(px(10.))
                            .py(px(6.))
                            .gap(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(lt.text(text::ROW))
                            .when(apart, |r| r.mt(px(10.)))
                            .when(on, |r| r.bg(colors.accent_tint).text_color(colors.accent))
                            .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                            .on_click(cx.listener(move |this, _, _, cx| match what {
                                Picked::Dialog(i) => this.pick(i, cx),
                                Picked::Left => {
                                    this.picked = Picked::Left;
                                    cx.notify();
                                }
                            }))
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(text::NUM_FONT)
                                    .text_size(lt.text(text::TINY))
                                    .text_color(colors.muted)
                                    .child(count.to_string()),
                            )
                    }),
            );
        let (rows, [project, ecu]) = self.shown_rows();
        let in_words = self.picked == Picked::Left;
        // One row, or the line of column names above them: the setting takes
        // half when the other two columns only say why.
        let columns = move |setting: AnyElement, project: AnyElement, ecu: AnyElement| {
            let cell = |c: AnyElement| div().flex_1().min_w_0().truncate().child(c);
            h_flex()
                .w_full()
                .px(px(12.))
                .gap(px(12.))
                .child(if in_words {
                    cell(setting).flex_basis(relative(0.25))
                } else {
                    cell(setting)
                })
                .child(cell(project))
                .child(cell(ecu))
        };
        let head = columns(
            "Setting".into_any_element(),
            project.into_any_element(),
            ecu.into_any_element(),
        )
        .py(px(6.))
        .border_b_1()
        .border_color(colors.border)
        .text_size(lt.text(text::LABEL))
        .text_color(colors.muted);
        let body = if let Some(rows) = rows {
            let lt = lt.clone();
            let id = match self.picked {
                Picked::Dialog(i) => i,
                Picked::Left => usize::MAX,
            };
            // Between two projects' firmwares hundreds of settings stay behind.
            uniform_list(("tune-diff-rows", id), rows.len(), move |range, _, _| {
                range
                    .map(|i| {
                        let r = &rows[i];
                        let value = |t: &str| {
                            div()
                                .truncate()
                                .when(!in_words, |v| v.font_family(text::NUM_FONT))
                                .text_size(lt.text(text::CONTROL))
                                .child(t.to_string())
                        };
                        columns(
                            r.label.clone().into_any_element(),
                            value(&r.project).into_any_element(),
                            value(&r.ecu)
                                .text_color(if in_words { colors.muted } else { colors.warn })
                                .into_any_element(),
                        )
                        .py(px(7.))
                        .text_size(lt.text(text::ROW))
                        .when(i % 2 == 1, |r| r.bg(colors.raised))
                    })
                    .collect::<Vec<_>>()
            })
            .flex_1()
            .into_any_element()
        } else {
            div()
                .p(px(12.))
                .text_color(colors.muted)
                .child("Reading…")
                .into_any_element()
        };
        let table = v_flex().flex_1().min_w_0().h_full().child(head).child(body);
        v_flex()
            .gap(px(12.))
            .child(note(words(self.carried.as_ref()).note, &lt))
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

/// Show the difference report over `window`. `carried` when the project's
/// tune was made for other firmware than the ECU's.
pub fn open(
    backend: BackendHandle,
    carried: Option<CarriedOver>,
    labels: HashMap<String, String>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let words = words(carried.as_ref());
    let view = cx.new(|cx| TuneDiff::new(backend, carried, labels, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let applying = view.read(cx).applying;
        let (v1, v2, w1, w2) = (
            view.clone(),
            view.clone(),
            workspace.clone(),
            workspace.clone(),
        );
        // The recommended one is last and filled.
        let choice = |id, label, recommended| {
            if recommended {
                primary_button(id, label)
            } else {
                Button::new(id).outline().label(label)
            }
        };
        let ecu = choice(
            "tune-diff-ecu",
            if applying {
                "Working…"
            } else {
                "Use the ECU's"
            },
            !words.recommend_project,
        )
        .on_click(move |_, window, cx| {
            let w = w1.clone();
            v1.update(cx, |v, cx| v.apply(true, w, window, cx));
        });
        let project = choice("tune-diff-project", words.project, words.recommend_project).on_click(
            move |_, window, cx| {
                let w = w2.clone();
                v2.update(cx, |v, cx| v.use_project(w, window, cx));
            },
        );
        let (first, last) = if words.recommend_project {
            (ecu, project)
        } else {
            (project, ecu)
        };
        dialog
            .w(px(860.))
            .title(words.title)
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
                    .child(first)
                    .child(last),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::{differences, words, DiffRow};
    use libretune_backend::carry_over::{CarriedOver, LeftBehind, WhyLeft};
    use libretune_backend::tune_mismatch_view::TuneMismatchDialogView;
    use libretune_core::ini::{DialogComponent, DialogDefinition};
    use std::collections::HashMap;

    fn carried(same_firmware: bool, left: usize) -> CarriedOver {
        CarriedOver {
            from: "rusEFI (FOME) main.2026.05.02.proteus_f7.11".into(),
            to: "rusEFI (FOME) main.2026.06.03.proteus_f7.22".into(),
            same_firmware,
            left: vec![
                LeftBehind {
                    why: WhyLeft::Changed,
                    label: "VE".into(),
                };
                left
            ],
        }
    }

    /// The usual case stays as it was; a newer version recommends the user's
    /// tune, other firmware the ECU's, and warns about the other choice.
    #[test]
    fn the_recommended_choice_depends_on_the_firmware() {
        assert_eq!(words(None).project, "Use the Project's");
        assert!(words(None).recommend_project);

        let newer = words(Some(&carried(true, 3)));
        assert!(newer.recommend_project && newer.warning.is_none());
        assert!(newer.note.contains("FOME 2026.05.02"), "{}", newer.note);
        assert!(newer.note.contains("except the 3 under"), "{}", newer.note);
        assert!(!words(Some(&carried(true, 0))).note.contains("except"));

        let other = words(Some(&carried(false, 3)));
        assert!(!other.recommend_project);
        assert!(other.warning.unwrap().contains("until you press Burn"));
    }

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
