//! File › Load Tune… and Export Tune…, and what loading can bring up: the
//! migration report (the tune was saved with another version of the
//! definition) and the load audit (what the definition or tune couldn't be
//! read as written).
//!
//! A load replaces the project's tune, so the tune before it goes into the
//! project's restore points first. With an ECU connected, LibreTune then
//! asks whether to send the loaded tune to it.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::load_audit::{LoadIssue, Severity};
use libretune_core::tune::migration::MigrationReport;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::theme::text;
use crate::ui::{button, divided, group_heading, note, primary_button, section_box, tag, Tone};
use crate::welcome::ago;
use crate::workspace::Workspace;

/// A tune file Load Tune offers: another project's tune, or a loose file
/// in the projects folder.
#[derive(Debug, Clone, PartialEq)]
pub struct TuneEntry {
    pub path: String,
    /// The project it belongs to, if it's in a project folder.
    pub project: Option<String>,
    pub file: String,
}

/// The files to offer, from `list_tune_files`: not the open project's own.
pub fn entries(paths: &[String], projects: &Path, open: Option<&Path>) -> Vec<TuneEntry> {
    paths
        .iter()
        .filter(|p| open.is_none_or(|o| !Path::new(p).starts_with(o)))
        .map(|p| {
            let path = Path::new(p);
            let parent = path.parent();
            let project = parent
                .filter(|d| *d != projects)
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            TuneEntry {
                path: p.clone(),
                project,
                file: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

pub struct LoadTune {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    /// (entry, when it last changed), once listed.
    files: Option<Vec<(TuneEntry, Option<SystemTime>)>>,
    picked: Option<usize>,
    working: bool,
    problem: Option<String>,
}

impl LoadTune {
    fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        open: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let listed = backend.run(|b| async move {
            let paths = b.list_tune_files().await?;
            Ok::<_, libretune_backend::BackendError>((paths, b.projects_dir()))
        });
        cx.spawn(async move |this, cx| {
            let result = listed.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((paths, projects)) => {
                        let mut files: Vec<_> = entries(&paths, &projects, open.as_deref())
                            .into_iter()
                            .map(|e| {
                                let modified =
                                    std::fs::metadata(&e.path).and_then(|m| m.modified()).ok();
                                (e, modified)
                            })
                            .collect();
                        // Latest first.
                        files.sort_by_key(|f| std::cmp::Reverse(f.1));
                        this.files = Some(files);
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            backend,
            workspace,
            files: None,
            picked: None,
            working: false,
            problem: None,
        }
    }

    fn load_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self
            .picked
            .and_then(|i| self.files.as_ref()?.get(i))
            .map(|(e, _)| e.path.clone())
        else {
            return;
        };
        self.load(entry, window, cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load".into()),
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.load(path.display().to_string(), window, cx)
                });
            });
        })
        .detach();
    }

    fn load(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.working = true;
        self.problem = None;
        cx.notify();
        let done = load(&self.backend, path.clone());
        let workspace = self.workspace.clone();
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = done.await;
            let _ = handle.update(cx, |_, window, cx| match result {
                Ok(()) => {
                    window.close_dialog(cx);
                    let _ = workspace.update(cx, |w, cx| w.tune_file_loaded(&path, cx));
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.working = false;
                        this.problem = Some(e);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }
}

/// Load `path` as the project's tune: what changed since the last
/// autosave is saved, the tune as it was goes into a restore point, then
/// the file is applied.
fn load(
    backend: &BackendHandle,
    path: String,
) -> impl std::future::Future<Output = Result<(), String>> + 'static {
    let done = backend.run(move |b| async move {
        b.autosave_tune().await?;
        // A brand-new project has no tune to keep.
        let _ = b.create_restore_point().await;
        b.load_tune(path).await?;
        Ok::<_, libretune_backend::BackendError>(())
    });
    async move { done.await.and_then(|r| r.map_err(String::from)) }
}

/// Debug builds: [`load`] for `LIBRETUNE_DEBUG_LOAD_TUNE`.
#[cfg(debug_assertions)]
pub fn debug_load(
    backend: &BackendHandle,
    path: String,
) -> impl std::future::Future<Output = Result<(), String>> + 'static {
    load(backend, path)
}

impl Render for LoadTune {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let now = chrono::Utc::now();
        let list = match &self.files {
            None => div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child("Looking for tunes…")
                .into_any_element(),
            Some(files) if files.is_empty() => note(
                "No other projects have a tune yet. Choose a tune file (.msq or .json) from \
                 anywhere.",
                &lt,
            )
            .into_any_element(),
            Some(files) => section_box(&lt)
                .id("load-tune-list")
                .max_h(px(320.))
                .overflow_y_scrollbar()
                .children(files.iter().enumerate().map(|(i, (e, modified))| {
                    let on = self.picked == Some(i);
                    let title = e.project.clone().unwrap_or_else(|| e.file.clone());
                    let detail = match (&e.project, modified) {
                        (Some(_), Some(m)) => format!(
                            "{} · {}",
                            e.file,
                            ago(&chrono::DateTime::<chrono::Utc>::from(*m).to_rfc3339(), now)
                        ),
                        (Some(_), None) => e.file.clone(),
                        (None, Some(m)) => {
                            ago(&chrono::DateTime::<chrono::Utc>::from(*m).to_rfc3339(), now)
                        }
                        (None, None) => String::new(),
                    };
                    let row = v_flex()
                        .id(("load-tune", i))
                        .px(px(16.))
                        .py(px(8.))
                        .gap(px(2.))
                        .cursor_pointer()
                        .when(on, |r| r.bg(colors.accent_tint))
                        .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.picked = Some(i);
                            cx.notify();
                            if event.click_count() >= 2 {
                                this.load_picked(window, cx);
                            }
                        }))
                        .child(
                            div()
                                .truncate()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .when(on, |d| d.text_color(colors.accent))
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(detail),
                        );
                    divided(i, row, &lt)
                }))
                .into_any_element(),
        };
        v_flex()
            .gap(px(12.))
            .child(note(
                "The loaded tune replaces this project's. The tune it has now is kept in the \
                 project's restore points.",
                &lt,
            ))
            .child(group_heading(
                "Other projects' tunes",
                self.files.as_ref().map(Vec::len),
                &lt,
            ))
            .child(list)
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(format!("Couldn't load it: {p}"))
            }))
    }
}

/// File › Load Tune….
pub fn open_load(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    open: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| LoadTune::new(backend, workspace, open, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = view.read(cx);
        let busy = state.working;
        let can_load = state.picked.is_some() && !busy;
        let (v1, v2) = (view.clone(), view.clone());
        dialog
            .w(px(560.))
            .title("Load Tune")
            .child(view.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        button("load-browse", "Choose File…")
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                v1.update(cx, |v, cx| v.browse(window, cx))
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        button("load-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button("load-go", if busy { "Loading…" } else { "Load" })
                            .disabled(!can_load)
                            .on_click(move |_, window, cx| {
                                v2.update(cx, |v, cx| v.load_picked(window, cx))
                            }),
                    ),
            )
    });
}

/// File › Export Tune…: a copy of the tune as it is now, to share or keep.
pub fn export(
    backend: BackendHandle,
    window: AnyWindowHandle,
    folder: PathBuf,
    name: String,
    cx: &mut App,
) {
    let picked = cx.prompt_for_new_path(&folder, Some(&format!("{name}.msq")));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(path))) = picked.await else {
            return;
        };
        let target = path.display().to_string();
        let written = backend
            .run(move |b| async move { b.export_tune(target).await })
            .await
            .and_then(|r| r.map_err(String::from));
        let (kind, message) = match written {
            Ok(p) => (
                Toast::Success,
                format!(
                    "Exported the tune to {}",
                    Path::new(&p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(p)
                ),
            ),
            Err(e) => (Toast::Error, format!("Couldn't export the tune: {e}")),
        };
        cx.update(|cx| notify::toast(window, kind, message, cx));
    })
    .detach();
}

/// How many of a section the migration report lists before "and N more".
const LISTED: usize = 20;

/// The sections of a migration report worth showing: (heading, what it
/// means, lines).
pub fn migration_sections(r: &MigrationReport) -> Vec<(&'static str, &'static str, Vec<String>)> {
    let described = |c: &[libretune_core::tune::migration::ConstantChange]| {
        c.iter()
            .map(|c| format!("{}: {}", c.name, c.change_description))
            .collect::<Vec<_>>()
    };
    [
        (
            "Changed type or size",
            "Read as well as they could be; check them.",
            described(&r.type_changed),
        ),
        (
            "Changed scale or offset",
            "The same stored numbers can mean other values now; check them.",
            described(&r.scale_changed),
        ),
        (
            "Not in this definition",
            "Left out.",
            r.missing_in_ini.clone(),
        ),
        (
            "New in this definition",
            "Keep the values they had.",
            r.missing_in_tune.clone(),
        ),
        (
            "Moved",
            "Found by name, nothing to do.",
            described(&r.location_changed),
        ),
    ]
    .into_iter()
    .filter(|(_, _, lines)| !lines.is_empty())
    .collect()
}

/// After a load: the tune was saved with another version of the
/// definition.
pub fn show_migration(report: MigrationReport, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let tone = match report.severity.as_str() {
            "high" | "medium" => Tone::Warn,
            _ => Tone::Neutral,
        };
        let severity = match report.severity.as_str() {
            "high" => "Needs a careful look",
            "medium" => "Worth a look",
            "low" => "Small differences",
            _ => "No differences that matter",
        };
        let sections = migration_sections(&report);
        dialog
            .w(px(620.))
            .title("The tune is from another version of the definition")
            .child(
                v_flex()
                    .id("migration")
                    .max_h(px(460.))
                    .overflow_y_scrollbar()
                    .gap(px(14.))
                    .child(
                        h_flex().gap(px(10.)).child(tag(severity, tone, &lt)).child(
                            div()
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child("It was loaded; these settings may not read as before."),
                        ),
                    )
                    .children(sections.into_iter().map(|(heading, hint, lines)| {
                        let more = lines.len().saturating_sub(LISTED);
                        v_flex()
                            .gap(px(6.))
                            .child(group_heading(heading, Some(lines.len()), &lt))
                            .child(
                                div()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(hint),
                            )
                            .children(lines.into_iter().take(LISTED).map(|l| {
                                div()
                                    .font_family(text::NUM_FONT)
                                    .text_size(lt.text(text::SMALL))
                                    .child(l)
                            }))
                            .when(more > 0, |s| {
                                s.child(
                                    div()
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(colors.faint)
                                        .child(format!("and {more} more")),
                                )
                            })
                    })),
            )
            .footer(
                h_flex().w_full().justify_end().child(
                    primary_button("migration-ok", "OK")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

/// "Loaded with N problems": the list, with where in the INI each came
/// from.
pub fn show_audit(issues: Vec<LoadIssue>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        // As tall as the window allows, so more of a long list shows.
        let list_h = (f32::from(window.viewport_size().height) - 300.).max(240.);
        let report = audit_text(&issues);
        let count = issues.len();
        dialog
            .w(px(680.))
            .title("What didn't load as written")
            .child(
                v_flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(
                                "The definition and tune loaded; these parts were left out or \
                                 read differently.",
                            ),
                    )
                    .child(
                        section_box(&lt)
                            .id("audit-list")
                            .max_h(px(list_h))
                            .overflow_y_scrollbar()
                            .children(issues.iter().enumerate().map(|(i, issue)| {
                                let (label, tone) = match issue.severity {
                                    Severity::Error => ("Error", Tone::Warn),
                                    Severity::Warning => ("Warning", Tone::Neutral),
                                };
                                let row = h_flex()
                                    .items_start()
                                    .gap(px(12.))
                                    .px(px(16.))
                                    .py(px(10.))
                                    .child(tag(label, tone, &lt))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(lt.text(text::CONTROL))
                                                    .child(issue.message.clone()),
                                            )
                                            .children(issue.location.as_ref().map(|l| {
                                                div()
                                                    .font_family(text::NUM_FONT)
                                                    .text_size(lt.text(text::SMALL))
                                                    .text_color(colors.muted)
                                                    .child(format!(
                                                        "{}:{}  {}",
                                                        l.file,
                                                        l.line,
                                                        shown_line(&l.text)
                                                    ))
                                            })),
                                    );
                                divided(i, row, &lt)
                            })),
                    ),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(
                        button("audit-copy", "Copy All").on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(report.clone()));
                            let what = if count == 1 { "item" } else { "items" };
                            notify::toast(
                                window.window_handle(),
                                Toast::Success,
                                format!("Copied {count} {what} to the clipboard."),
                                cx,
                            );
                        }),
                    )
                    .child(
                        primary_button("audit-ok", "Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

/// An INI line for reading: runs of spaces and tabs (column alignment in
/// the file) become one space, so a long line wraps instead of running off.
fn shown_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The audit as plain text for the clipboard, each line as written in the
/// file, for pasting into a bug report.
fn audit_text(issues: &[LoadIssue]) -> String {
    let mut out = String::new();
    for issue in issues {
        let label = match issue.severity {
            Severity::Error => "Error",
            Severity::Warning => "Warning",
        };
        out.push_str(&format!("{label}: {}\n", issue.message));
        if let Some(l) = &issue.location {
            out.push_str(&format!("    {}:{}  {}\n", l.file, l.line, l.text));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{audit_text, entries, migration_sections, shown_line, TuneEntry};
    use libretune_core::load_audit::{LoadIssue, Severity, SourceLocation};
    use libretune_core::tune::migration::MigrationReport;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_audit_copies_as_written_and_shows_lines_that_wrap() {
        let line = "pinLayout\t= bits,   U08,      15, [0:7], \"INVALID\", \"A\"";
        let issues = vec![
            LoadIssue {
                severity: Severity::Warning,
                message: "bits constant pinLayout has 2 options".into(),
                location: Some(SourceLocation {
                    file: "definition.ini".into(),
                    line: 256,
                    text: line.into(),
                }),
            },
            LoadIssue {
                severity: Severity::Error,
                message: "no [Constants] section".into(),
                location: None,
            },
        ];
        assert_eq!(
            audit_text(&issues),
            format!(
                "Warning: bits constant pinLayout has 2 options\n    definition.ini:256  {line}\n\
                 Error: no [Constants] section\n"
            )
        );
        assert_eq!(
            shown_line(line),
            "pinLayout = bits, U08, 15, [0:7], \"INVALID\", \"A\""
        );
    }

    #[test]
    fn other_projects_tunes_are_offered_by_project() {
        let projects = PathBuf::from("projects");
        let path = |parts: &[&str]| {
            let mut p = projects.clone();
            for part in parts {
                p.push(part);
            }
            p.display().to_string()
        };
        let all = vec![
            path(&["Track Car", "CurrentTune.msq"]),
            path(&["Road Car", "CurrentTune.msq"]),
            path(&["loose.msq"]),
        ];
        let open = projects.join("Track Car");
        let found = entries(&all, &projects, Some(&open));
        assert_eq!(
            found,
            [
                TuneEntry {
                    path: path(&["Road Car", "CurrentTune.msq"]),
                    project: Some("Road Car".into()),
                    file: "CurrentTune.msq".into(),
                },
                TuneEntry {
                    path: path(&["loose.msq"]),
                    project: None,
                    file: "loose.msq".into(),
                },
            ]
        );
        assert_eq!(entries(&all, Path::new("projects"), None).len(), 3);
    }

    #[test]
    fn a_migration_report_shows_only_what_it_has() {
        let mut report = MigrationReport::empty();
        assert!(migration_sections(&report).is_empty());
        report.missing_in_ini = vec!["oldThing".into()];
        let sections = migration_sections(&report);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].0, "Not in this definition");
        assert_eq!(sections[0].2, ["oldThing"]);
    }
}
