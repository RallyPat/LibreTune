//! Tools › Tune File Diff…: what differs between two tunes, and taking
//! settings from one into the open tune.
//!
//! At parity with main's dialog (filters, search, sort, severity colours,
//! a 200-row cap, picking rows to merge), with two changes. A is the open
//! tune as it is now unless a file is chosen for it: main compared two
//! files on disk, so after "Merge" the merged rows stayed listed (the merge
//! changes the open tune, not file A). And a merge is one entry in the
//! change history, with an offer to write it to a connected ECU, as Load
//! Tune does.

use std::collections::BTreeSet;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::tune::{show_value, DiffFilter, DiffSort, Severity, TuneDiff, TuneDifference};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, icon_path_button, note, page_heading, primary_button, search_field, section_box,
    segmented, stat_tile, warn_note,
};

/// The most rows listed at once (main's cap); search narrows the rest.
const SHOWN: usize = 200;

/// How the tab was left (`ViewState.file_diff`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedDiff {
    /// A tune file for A; none: the open tune.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    pub filter: DiffFilter,
    pub sort: DiffSort,
    pub descending: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub search: String,
}

pub enum FileDiffEvent {
    /// Settings were taken from a file into the open tune.
    Merged { count: usize, file: String },
}

impl EventEmitter<FileDiffEvent> for FileDiffView {}

pub struct FileDiffView {
    backend: BackendHandle,
    saved: SavedDiff,
    diff: Option<Result<TuneDiff, String>>,
    reading: bool,
    picked: BTreeSet<String>,
    merging: bool,
    search: Option<Entity<InputState>>,
    _subs: Vec<Subscription>,
}

impl FileDiffView {
    pub fn new(backend: BackendHandle, saved: Option<SavedDiff>, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            backend,
            saved: saved.unwrap_or_default(),
            diff: None,
            reading: false,
            picked: BTreeSet::new(),
            merging: false,
            search: None,
            _subs: Vec::new(),
        };
        view.compare(cx);
        view
    }

    pub fn saved_state(&self) -> SavedDiff {
        self.saved.clone()
    }

    /// The open tune changed (an edit, an undo, another merge): compare again
    /// when A is the open tune.
    pub fn tune_changed(&mut self, cx: &mut Context<Self>) {
        if self.saved.a.is_none() && !self.reading {
            self.compare(cx);
        }
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.saved.b.clone() else {
            self.diff = None;
            cx.notify();
            return;
        };
        let a = self.saved.a.clone();
        self.reading = true;
        cx.notify();
        let read = self.backend.run(move |be| async move {
            match a {
                Some(a) => be.compare_tune_files(a, b).await,
                None => be.compare_open_tune_with(b).await,
            }
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let diff = read.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                if let Ok(d) = &diff {
                    this.picked
                        .retain(|n| d.differences.iter().any(|x| &x.name == n));
                }
                this.diff = Some(diff);
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_file(&mut self, b_side: bool, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Compare".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.first().map(|p| p.to_string_lossy().into_owned()) else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if b_side {
                    this.saved.b = Some(path);
                } else {
                    this.saved.a = Some(path);
                }
                this.picked.clear();
                this.compare(cx);
            });
        })
        .detach();
    }

    fn merge(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.saved.b.clone() else {
            return;
        };
        if self.picked.is_empty() || self.saved.a.is_some() {
            return;
        }
        let names: Vec<String> = self.picked.iter().cloned().collect();
        self.merging = true;
        cx.notify();
        let run = self.backend.run({
            let file = file.clone();
            move |be| async move { be.merge_from_tune(file, names).await }
        });
        cx.spawn(async move |this, cx| {
            let merged = run
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.merging = false;
                match merged {
                    Ok(count) => {
                        this.picked.clear();
                        cx.emit(FileDiffEvent::Merged {
                            count,
                            file: name_of(&file),
                        });
                        this.compare(cx);
                    }
                    Err(e) => this.diff = Some(Err(format!("The merge failed: {e}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn make_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            return;
        }
        let value = self.saved.search.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search settings…")
                .default_value(value)
        });
        self._subs.push(
            cx.subscribe_in(&input, window, |this, input, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    this.saved.search = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        );
        self.search = Some(input);
    }

    fn file_row(&self, b_side: bool, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let path = if b_side { &self.saved.b } else { &self.saved.a };
        let shown = match (b_side, path) {
            (_, Some(p)) => p.clone(),
            (false, None) => "The open tune, as it is now".into(),
            (true, None) => "No file chosen".into(),
        };
        h_flex()
            .gap(px(10.))
            .child(
                div()
                    .w(px(18.))
                    .text_size(lt.text(text::SECTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.muted)
                    .child(if b_side { "B" } else { "A" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.bg)
                    .text_size(lt.text(text::SMALL))
                    .when(path.is_some(), |d| d.font_family(text::NUM_FONT))
                    .text_color(if path.is_some() || !b_side {
                        colors.text
                    } else {
                        colors.faint
                    })
                    .child(div().truncate().child(shown)),
            )
            .when(!b_side && path.is_some(), |r| {
                r.child(
                    button("diff-a-open", "Use the open tune").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.saved.a = None;
                            this.compare(cx);
                        },
                    )),
                )
            })
            .child(
                button(if b_side { "diff-b" } else { "diff-a" }, "Choose…")
                    .icon(Icon::empty().path(icon::FOLDER))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_file(b_side, cx))),
            )
    }

    fn row(&self, d: &TuneDifference, mergeable: bool, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let severity = d.severity();
        let tint = match severity {
            Severity::High => colors.danger,
            Severity::Medium => colors.warn,
            Severity::Added => colors.ok,
            Severity::Removed => colors.danger,
            _ => colors.faint,
        };
        let change = match (d.numeric_diff, d.list_change(), severity) {
            (Some(n), _, _) => {
                let pct = d
                    .percent_diff
                    .map(|p| format!("  ({}{:.1} %)", if p > 0. { "+" } else { "" }, p))
                    .unwrap_or_default();
                format!("{}{n:.2}{pct}", if n > 0. { "+" } else { "" })
            }
            (_, Some((n, of, big)), _) => {
                format!(
                    "{n} of {of}, up to {}{big:.1}",
                    if big > 0. { "+" } else { "" }
                )
            }
            (_, _, Severity::Added) => "Only in B".into(),
            (_, _, Severity::Removed) => "Only in A".into(),
            _ => "Changed".into(),
        };
        let can_take = mergeable && d.value_b.is_some();
        let checked = self.picked.contains(&d.name);
        let name = d.name.clone();
        let mono = |s: String, color: Hsla| {
            div()
                .w(px(170.))
                .flex_shrink_0()
                .truncate()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::SMALL))
                .text_color(color)
                .child(s)
        };
        h_flex()
            .px(px(16.))
            .h(px(36.))
            .gap(px(12.))
            .border_t_1()
            .border_color(colors.border)
            .child(div().w(px(3.)).h(px(18.)).rounded(px(2.)).bg(tint))
            .child(div().w(px(18.)).when(mergeable, |d| {
                d.child(
                    Checkbox::new(SharedString::from(format!("take-{name}")))
                        .checked(checked)
                        .disabled(!can_take || self.merging)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.picked.insert(name.clone());
                            } else {
                                this.picked.remove(&name);
                            }
                            cx.notify();
                        })),
                )
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(lt.text(text::ROW))
                    .font_weight(FontWeight::MEDIUM)
                    .child(d.name.clone()),
            )
            .child(mono(show_value(d.value_a.as_ref()), colors.muted))
            .child(mono(show_value(d.value_b.as_ref()), colors.text))
            .child(mono(change, tint).w(px(200.)))
    }

    fn results(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = lt.colors;
        let diff = match self.diff.as_ref()? {
            Ok(d) => d,
            Err(e) => return Some(warn_note(e.clone(), lt).into_any_element()),
        };
        let tiles = h_flex()
            .gap(px(12.))
            .child(stat_tile(
                "Signature",
                if diff.signature_match {
                    "Same"
                } else {
                    "Differs"
                },
                if diff.signature_match {
                    diff.signature_a.clone()
                } else {
                    format!("{} · {}", diff.signature_a, diff.signature_b)
                },
                lt,
            ))
            .child(stat_tile(
                "Differences",
                diff.differences.len().to_string(),
                "Settings that differ",
                lt,
            ))
            .child(stat_tile(
                "Settings in A",
                diff.total_constants_a.to_string(),
                if self.saved.a.is_some() {
                    "In the file"
                } else {
                    "In the open tune"
                },
                lt,
            ))
            .child(stat_tile(
                "Settings in B",
                diff.total_constants_b.to_string(),
                "In the file",
                lt,
            ));
        if diff.differences.is_empty() {
            return Some(
                v_flex()
                    .gap(px(16.))
                    .child(tiles)
                    .child(note("The two tunes are the same.", lt))
                    .into_any_element(),
            );
        }
        let s = &self.saved;
        let listed = diff.listed(s.filter, &s.search, s.sort, !s.descending);
        let mergeable = s.a.is_none();
        let this = cx.entity().downgrade();
        let filter = segmented(
            "diff-filter",
            vec![
                ("All", DiffFilter::All),
                ("Numbers", DiffFilter::Scalar),
                ("Only in B", DiffFilter::Added),
                ("Only in A", DiffFilter::Removed),
            ],
            s.filter,
            lt,
            move |f, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.saved.filter = f;
                    cx.notify();
                });
            },
        );
        let this = cx.entity().downgrade();
        let sort = segmented(
            "diff-sort",
            vec![
                ("Name", DiffSort::Name),
                ("Change", DiffSort::Change),
                ("%", DiffSort::Percent),
            ],
            s.sort,
            lt,
            move |by, cx| {
                let _ = this.update(cx, |v, cx| {
                    // Picking the same order again turns it round.
                    if v.saved.sort == by {
                        v.saved.descending = !v.saved.descending;
                    } else {
                        v.saved.sort = by;
                        v.saved.descending = by != DiffSort::Name;
                    }
                    cx.notify();
                });
            },
        );
        let toolbar = h_flex()
            .px(px(16.))
            .py(px(12.))
            .gap(px(12.))
            .child(filter)
            .children(
                self.search
                    .as_ref()
                    .map(|s| div().w(px(240.)).child(search_field(s, lt))),
            )
            .child(div().flex_1())
            .child(sort)
            .child(
                icon_path_button(
                    "diff-direction",
                    icon::LINK,
                    if s.descending {
                        "Largest first: turn round"
                    } else {
                        "Smallest first: turn round"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.saved.descending = !this.saved.descending;
                    cx.notify();
                })),
            );
        let head = h_flex()
            .px(px(16.))
            .h(px(30.))
            .gap(px(12.))
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.raised)
            .text_size(lt.text(text::CAPTION))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.muted)
            .child(div().w(px(3.)))
            .child(div().w(px(18.)))
            .child(div().flex_1().child("Setting"))
            .child(div().w(px(170.)).child("A"))
            .child(div().w(px(170.)).child("B"))
            .child(div().w(px(200.)).child("Change"));
        let more = listed.len().saturating_sub(SHOWN);
        let rows: Vec<Div> = listed
            .iter()
            .take(SHOWN)
            .map(|d| self.row(d, mergeable, lt, cx))
            .collect();
        let picked = self.picked.len();
        let footer = h_flex()
            .px(px(16.))
            .py(px(12.))
            .gap(px(12.))
            .border_t_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex_1()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.muted)
                    .child(if !mergeable {
                        "To take settings from B, compare B with the open tune (A).".to_string()
                    } else if more > 0 {
                        format!("{SHOWN} of {} shown: search to narrow them.", listed.len())
                    } else if picked == 0 {
                        "Tick the settings to take from B into the open tune.".to_string()
                    } else {
                        format!("{picked} ticked.")
                    }),
            )
            .when(mergeable, |f| {
                f.child(
                    primary_button(
                        "diff-merge",
                        if picked == 0 {
                            "Take from B".to_string()
                        } else {
                            format!("Take {picked} from B")
                        },
                    )
                    .icon(Icon::empty().path(icon::DOWNLOAD))
                    .disabled(picked == 0 || self.merging)
                    .on_click(cx.listener(|this, _, _, cx| this.merge(cx))),
                )
            });
        Some(
            v_flex()
                .gap(px(16.))
                .child(tiles)
                .child(
                    section_box(lt)
                        .child(toolbar)
                        .child(head)
                        .children(rows)
                        .when(listed.is_empty(), |b| {
                            b.child(
                                div()
                                    .px(px(16.))
                                    .py(px(14.))
                                    .border_t_1()
                                    .border_color(colors.border)
                                    .text_size(lt.text(text::BODY))
                                    .text_color(colors.muted)
                                    .child("Nothing matches."),
                            )
                        })
                        .child(footer),
                )
                .into_any_element(),
        )
    }
}

fn name_of(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

impl Render for FileDiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_search(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let files = v_flex()
            .p(px(20.))
            .gap(px(10.))
            .child(self.file_row(false, &lt, cx))
            .child(self.file_row(true, &lt, cx));
        div()
            .id("file-diff-page")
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
                        "Tune File Diff",
                        "What differs between two tunes. Tick settings to take them from B into \
                         the open tune.",
                        &lt,
                    ))
                    .child(section_box(&lt).child(files))
                    .when(self.saved.b.is_none(), |d| {
                        d.child(note(
                            "Choose a tune file for B: another project's, a backup, or one \
                             someone sent you.",
                            &lt,
                        ))
                    })
                    .when(self.reading && self.diff.is_none(), |d| {
                        d.child(note("Comparing…", &lt))
                    })
                    .children(self.results(&lt, cx)),
            )
    }
}

/// A made-up comparison for the screenshots (`LIBRETUNE_DEBUG_OPEN=Diff`).
#[cfg(debug_assertions)]
impl FileDiffView {
    pub fn debug_seed(&mut self, cx: &mut Context<Self>) {
        use libretune_core::tune::{TuneFile, TuneValue};
        let mut a = TuneFile::new("speeduino 202501");
        let mut b = TuneFile::new("speeduino 202501");
        let both = |a: &mut TuneFile, b: &mut TuneFile, n: &str, x: TuneValue, y: TuneValue| {
            a.constants.insert(n.into(), x);
            b.constants.insert(n.into(), y);
        };
        use TuneValue::{Array, Scalar, String as Word};
        both(&mut a, &mut b, "reqFuel", Scalar(8.4), Scalar(9.6));
        both(&mut a, &mut b, "crankRPM", Scalar(400.0), Scalar(420.0));
        both(&mut a, &mut b, "dwellRun", Scalar(3.0), Scalar(3.05));
        both(&mut a, &mut b, "injOpen", Scalar(1.0), Scalar(0.95));
        both(
            &mut a,
            &mut b,
            "algorithm",
            Word("Speed Density".into()),
            Word("Alpha-N".into()),
        );
        both(
            &mut a,
            &mut b,
            "veTable",
            Array((0..256).map(|i| 40.0 + (i % 16) as f64 * 3.0).collect()),
            Array(
                (0..256)
                    .map(|i| 40.0 + (i % 16) as f64 * 3.0 + if i % 7 == 0 { 2.5 } else { 0.0 })
                    .collect(),
            ),
        );
        both(
            &mut a,
            &mut b,
            "taeRates",
            Array(vec![70.0, 60.0, 50.0, 40.0]),
            Array(vec![80.0, 60.0, 50.0, 45.0]),
        );
        a.constants.insert("flexEnabled".into(), Word("Off".into()));
        b.constants.insert("launchHiRPM".into(), Scalar(4200.0));
        for n in ["nCylinders", "stoich", "engineType"] {
            both(&mut a, &mut b, n, Scalar(4.0), Scalar(4.0));
        }
        self.saved.b = Some("/Users/me/Tunes/track-day-2026-11.msq".into());
        self.saved.sort = DiffSort::Percent;
        self.saved.descending = true;
        self.picked = ["reqFuel".to_string(), "veTable".to_string()].into();
        self.diff = Some(Ok(TuneDiff::compare(&a, &b)));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{name_of, SavedDiff};
    use libretune_core::tune::{DiffFilter, DiffSort};

    #[test]
    fn the_tab_keeps_its_files_and_how_it_lists() {
        let saved = SavedDiff {
            a: None,
            b: Some("/t/b.msq".into()),
            filter: DiffFilter::Added,
            sort: DiffSort::Percent,
            descending: true,
            search: "fuel".into(),
        };
        let back: SavedDiff =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
        assert_eq!(name_of("/t/b.msq"), "b.msq");
    }
}
