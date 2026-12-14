//! File › Search for INI Online…: the definitions the firmware projects
//! publish (Speeduino, rusEFI, epicEFI, FOME), to download into the library
//! and, with a project open, to use.
//!
//! The listing comes from the backend's cache (a full scan only when it is
//! missing or old); Refresh scans now.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::online_ini::OnlineIniEntryResponse;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, note, search_field};
use crate::workspace::Workspace;

/// The entries whose name, source or signature hold `query` (any case).
pub fn filtered<'a>(
    entries: &'a [OnlineIniEntryResponse],
    query: &str,
) -> Vec<(usize, &'a OnlineIniEntryResponse)> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            q.is_empty()
                || e.name.to_lowercase().contains(&q)
                || e.source.to_lowercase().contains(&q)
                || e.signature
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
        })
        .collect()
}

pub struct OnlineInis {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    /// A project is open: a download is also used.
    project: bool,
    filter: Entity<InputState>,
    entries: Option<Vec<OnlineIniEntryResponse>>,
    last_updated: Option<String>,
    loading: bool,
    /// What is under way ("Downloading…"), if anything.
    working: Option<String>,
    /// The last thing that went well, or a warning (stale listing).
    notice: Option<String>,
    problem: Option<String>,
}

impl OnlineInis {
    fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        project: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter by name, source or signature")
        });
        cx.subscribe(&filter, |_: &mut Self, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            backend,
            workspace,
            project,
            filter,
            entries: None,
            last_updated: None,
            loading: false,
            working: None,
            notice: None,
            problem: None,
        };
        this.load(false, cx);
        this
    }

    /// Read the listing (`refresh`: scan the sources now).
    fn load(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.problem = None;
        self.notice = None;
        cx.notify();
        let listed = self.backend.run(move |b| async move {
            if refresh {
                b.refresh_online_inis().await
            } else {
                b.search_online_inis(None).await
            }
        });
        cx.spawn(async move |this, cx| {
            let result = listed.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(list) => {
                        if refresh && !list.refreshed {
                            this.notice =
                                Some("The refresh failed: this is the saved listing.".into());
                        }
                        this.entries = Some(list.entries);
                        this.last_updated = list.last_updated;
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start(&mut self, what: &str, cx: &mut Context<Self>) -> bool {
        if self.working.is_some() {
            return false;
        }
        self.working = Some(what.to_string());
        self.problem = None;
        self.notice = None;
        cx.notify();
        true
    }

    /// Download `entry` into the library; with a project open, use it.
    fn download(&mut self, entry: OnlineIniEntryResponse, cx: &mut Context<Self>) {
        if !self.start(&format!("Downloading {}…", entry.name), cx) {
            return;
        }
        let project = self.project;
        let label = format!("{} ({})", entry.name, entry.source);
        let done = self.backend.run(move |b| async move {
            let path = b
                .download_ini(entry.download_url, entry.name, entry.source)
                .await?;
            if project {
                b.update_project_ini(path, false).await?;
            }
            Ok::<_, libretune_backend::BackendError>(())
        });
        self.finish(done, label, cx);
    }

    /// An INI from this computer: into the library and, with a project
    /// open, used.
    fn use_local(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if !this.start("Importing…", cx) {
                    return;
                }
                let project = this.project;
                let source = path.display().to_string();
                let done = this.backend.run(move |b| async move {
                    let entry = b.import_ini(source).await?;
                    if project {
                        b.update_project_ini(entry.path, false).await?;
                    }
                    Ok::<_, libretune_backend::BackendError>(())
                });
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                this.finish(done, label, cx);
            });
        })
        .detach();
    }

    fn finish(
        &mut self,
        done: impl std::future::Future<
                Output = Result<Result<(), libretune_backend::BackendError>, String>,
            > + 'static,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let project = self.project;
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let ok = result.is_ok();
            let _ = this.update(cx, |this, cx| {
                this.working = None;
                match result {
                    Ok(()) if project => {
                        this.notice = Some(format!("The project now uses {label}."))
                    }
                    Ok(()) => this.notice = Some(format!("Added {label} to your definitions.")),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
            if ok {
                let _ = workspace.update(cx, |w, cx| {
                    w.note_definitions_changed(cx);
                    if project {
                        w.definition_switched(cx);
                    }
                });
            }
        })
        .detach();
    }
}

impl Render for OnlineInis {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let busy = self.working.is_some();
        let query = self.filter.read(cx).value().to_string();
        let entries = self.entries.clone().unwrap_or_default();
        let shown = filtered(&entries, &query);
        let action = if self.project {
            "Download and Use"
        } else {
            "Download"
        };
        let muted = |t: String| {
            div()
                .p(px(12.))
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child(t)
        };
        let rows = v_flex()
            .id("online-inis")
            .h(px(320.))
            .overflow_y_scrollbar()
            .gap(px(2.))
            .when(self.entries.is_none() && self.loading, |l| {
                l.child(muted(
                    "Reading the listing (the first time scans every source)…".into(),
                ))
            })
            .when(self.entries.is_some() && shown.is_empty(), |l| {
                l.child(muted(if entries.is_empty() {
                    "The listing is empty.".into()
                } else {
                    format!("Nothing matches “{}”.", query.trim())
                }))
            })
            .children(shown.into_iter().map(|(i, e)| {
                let entry = e.clone();
                h_flex()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .hover(|s| s.bg(colors.raised))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(lt.text(text::ROW))
                                    .child(e.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(match &e.signature {
                                        Some(s) => format!("{} · {s}", e.source),
                                        None => e.source.clone(),
                                    }),
                            ),
                    )
                    .child(
                        button(("online-ini-get", i), action)
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.download(entry.clone(), cx)),
                            ),
                    )
            }));
        let updated = match &self.last_updated {
            Some(at) => format!(
                "Listing updated {}",
                crate::welcome::ago(at, chrono::Utc::now())
            ),
            None => "Not saved yet: the first look scans every source.".into(),
        };
        v_flex()
            .gap(px(12.))
            .child(note(
                if self.project {
                    "Definitions the firmware projects publish (Speeduino, rusEFI, epicEFI, \
                     FOME). One you download goes into your definitions and the project uses \
                     it. Firmware not listed here? Use a file you have."
                } else {
                    "Definitions the firmware projects publish (Speeduino, rusEFI, epicEFI, \
                     FOME). One you download goes into your definitions, for new projects. \
                     Firmware not listed here? Add a file you have."
                },
                &lt,
            ))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(search_field(&self.filter, &lt)))
                    .child(
                        button(
                            "online-ini-local",
                            if self.project {
                                "Use Local File…"
                            } else {
                                "Add Local File…"
                            },
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.use_local(cx))),
                    )
                    .child(
                        button(
                            "online-ini-refresh",
                            if self.loading && self.entries.is_some() {
                                "Refreshing…"
                            } else {
                                "Refresh"
                            },
                        )
                        .disabled(self.loading || busy)
                        .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
                    ),
            )
            .child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(colors.border)
                    .p(px(4.))
                    .child(rows),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(updated)
                    .child(div().flex_1())
                    .children(self.working.clone()),
            )
            .children(self.notice.clone().map(|n| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.text)
                    .child(n)
            }))
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    project: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| OnlineInis::new(backend, workspace, project, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(680.))
            .title("Search for INI Online")
            .child(view.clone())
            .footer(
                h_flex().w_full().justify_end().child(
                    button("online-ini-close", "Close")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::filtered;
    use libretune_backend::online_ini::OnlineIniEntryResponse;

    fn entry(source: &str, name: &str, signature: Option<&str>) -> OnlineIniEntryResponse {
        OnlineIniEntryResponse {
            source: source.into(),
            name: name.into(),
            signature: signature.map(String::from),
            download_url: String::new(),
            repo_path: String::new(),
            size: None,
        }
    }

    #[test]
    fn the_filter_reads_name_source_and_signature() {
        let all = [
            entry("Speeduino", "speeduino.ini", Some("speeduino 202501")),
            entry("rusEFI", "proteus_f4.ini", Some("rusEFI 2025.06")),
            entry("FOME", "fome.ini", None),
        ];
        let names = |q: &str| -> Vec<&str> {
            filtered(&all, q)
                .into_iter()
                .map(|(_, e)| e.name.as_str())
                .collect()
        };
        assert_eq!(names("  ").len(), 3);
        assert_eq!(names("RUSEFI"), ["proteus_f4.ini"]);
        assert_eq!(names("202501"), ["speeduino.ini"]);
        assert_eq!(names("fome"), ["fome.ini"]);
        assert!(names("nothing").is_empty());
    }
}
