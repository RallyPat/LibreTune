//! Settings › ECU definitions: the INI library (import, search online,
//! remove) and the folders an INI's `#include` lines are looked up in.
//!
//! A project keeps its own copy of its definition (`projectCfg/`), so taking
//! one out of the library never breaks a project.

use std::path::Path;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::ini_repository::IniEntryResponse;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, divided, group_heading, icon_path_button, note, section_box, tag, Tone};
use crate::workspace::Workspace;

pub struct Definitions {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    /// The workspace's count of library changes this list last loaded at.
    seen: u64,
    /// The library, once read.
    entries: Option<Vec<IniEntryResponse>>,
    /// The include folders, as saved.
    folders: Vec<String>,
    /// Include folders found on this computer and not yet added, after
    /// "Look for Folders".
    found: Option<Vec<String>>,
    /// The definition whose Remove was clicked once: the row asks first.
    confirm: Option<String>,
    working: bool,
    problem: Option<String>,
}

impl Definitions {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let seen = workspace
            .upgrade()
            .map_or(0, |w| w.read(cx).definitions_changes());
        // A definition downloaded from Search Online (opened from here or
        // the File menu) shows up without leaving Settings.
        if let Some(w) = workspace.upgrade() {
            cx.observe(&w, |this, w, cx| {
                let now = w.read(cx).definitions_changes();
                if now != this.seen {
                    this.seen = now;
                    this.load(cx);
                }
            })
            .detach();
        }
        let mut this = Self {
            backend,
            workspace,
            seen,
            entries: None,
            folders: Vec::new(),
            found: None,
            confirm: None,
            working: false,
            problem: None,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let entries = b.list_repository_inis().await?;
            let folders = b.get_settings().await?.ini_include_dirs;
            Ok::<_, libretune_backend::BackendError>((entries, folders))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((mut entries, folders)) => {
                        entries.sort_by_key(|e| e.name.to_lowercase());
                        this.entries = Some(entries);
                        this.folders = folders;
                    }
                    Err(e) => this.problem = Some(format!("Couldn't read your definitions: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// INI files from this computer, into the library.
    pub fn import(&mut self, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Ok(done) = this.update(cx, |this, cx| {
                this.working = true;
                this.problem = None;
                cx.notify();
                let sources: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                this.backend.run(move |b| async move {
                    let mut failed = Vec::new();
                    for source in sources {
                        if let Err(e) = b.import_ini(source.clone()).await {
                            let name = Path::new(&source)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or(source);
                            failed.push(format!("{name}: {e}"));
                        }
                    }
                    failed
                })
            }) else {
                return;
            };
            let failed = done.await.unwrap_or_else(|e| vec![e]);
            let _ = this.update(cx, |this, cx| {
                this.working = false;
                if !failed.is_empty() {
                    this.problem = Some(format!("Couldn't import {}", failed.join("; ")));
                }
                this.changed(cx);
            });
        })
        .detach();
    }

    /// Remove asks once in the row; the second click removes.
    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        if self.confirm.as_deref() != Some(id.as_str()) {
            self.confirm = Some(id);
            cx.notify();
            return;
        }
        self.confirm = None;
        let done = self
            .backend
            .run(move |b| async move { b.remove_ini(id).await });
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.problem = Some(format!("Couldn't remove it: {e}"));
                }
                this.changed(cx);
            });
        })
        .detach();
    }

    /// Tell the workspace the library changed (other lists reload), and
    /// reload this one.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let bumped = self
            .workspace
            .update(cx, |w, cx| w.note_definitions_changed(cx))
            .ok();
        match bumped {
            // The observer reloads.
            Some(()) => {}
            None => self.load(cx),
        }
    }

    pub fn search_online(&mut self, cx: &mut Context<Self>) {
        let _ = self.workspace.update(cx, |w, cx| w.search_ini_online(cx));
    }

    pub fn add_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let mut folders = this.folders.clone();
                for p in paths {
                    add_folder(&mut folders, &p.display().to_string());
                }
                this.save_folders(folders, cx);
            });
        })
        .detach();
    }

    /// Include folders of other tuning software found in the usual places.
    pub fn look_for_folders(&mut self, cx: &mut Context<Self>) {
        let found = self
            .backend
            .run(|b| async move { b.detect_ts_include_dirs().await });
        cx.spawn(async move |this, cx| {
            let result = found.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(found) => this.found = Some(found),
                    Err(e) => this.problem = Some(format!("Couldn't look for folders: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_folders(&mut self, folders: Vec<String>, cx: &mut Context<Self>) {
        self.folders = folders.clone();
        cx.notify();
        let saved = self.backend.run(move |b| async move {
            b.update_setting("ini_include_dirs".into(), folders.join("\n"))
                .await
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = saved.await.and_then(|r| r.map_err(String::from)) {
                let _ = this.update(cx, |this, cx| {
                    this.problem = Some(format!("Couldn't save the folders: {e}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The library: one row per definition, name and signature.
    pub fn library(&mut self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let Some(entries) = self.entries.clone() else {
            return div().into_any_element();
        };
        let problem = self.problem.clone().map(|p| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.danger)
                .child(p)
        });
        if entries.is_empty() {
            return v_flex()
                .gap(px(8.))
                .children(problem)
                .child(note(
                    "No definitions yet. Import the INI file for your ECU's firmware, or search \
                     online for it. New projects pick from these.",
                    lt,
                ))
                .into_any_element();
        }
        let rows = entries.iter().enumerate().map(|(i, e)| {
            let confirming = self.confirm.as_deref() == Some(e.id.as_str());
            let id = e.id.clone();
            let keep = e.id.clone();
            let row = h_flex()
                .id(("ini-row", i))
                .group("ini-row")
                .w_full()
                .min_h(px(52.))
                .px(px(16.))
                .gap(px(12.))
                .child(
                    Icon::empty()
                        .path(icon::DEFINITIONS)
                        .size(px(16.))
                        .text_color(colors.muted),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(e.name.clone()),
                        )
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::TINY))
                                .text_color(colors.muted)
                                .truncate()
                                .child(second_line(e)),
                        ),
                );
            let row = if confirming {
                row.child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.danger)
                        .child("Remove from your definitions?"),
                )
                .child(button(("ini-keep", i), "Cancel").on_click(cx.listener(
                    move |this, _, _, cx| {
                        if this.confirm.as_deref() == Some(keep.as_str()) {
                            this.confirm = None;
                            cx.notify();
                        }
                    },
                )))
                .child(
                    Button::new(("ini-remove-yes", i))
                        .danger()
                        .label("Remove")
                        .on_click(cx.listener(move |this, _, _, cx| this.remove(id.clone(), cx))),
                )
            } else {
                row.child(
                    div()
                        .invisible()
                        .group_hover("ini-row", |s| s.visible())
                        .child(
                            icon_path_button(("ini-remove", i), icon::DELETE, "Remove").on_click(
                                cx.listener(move |this, _, _, cx| this.remove(id.clone(), cx)),
                            ),
                        ),
                )
            };
            divided(i, row, lt)
        });
        v_flex()
            .gap(px(8.))
            .children(problem)
            .child(section_box(lt).children(rows))
            .into_any_element()
    }

    /// The include folders, and any found by "Look for Folders".
    pub fn include_folders(&mut self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let folders = self.folders.clone();
        let path_text = |path: &str| {
            div()
                .flex_1()
                .min_w_0()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::SMALL))
                .truncate()
                .child(path.to_string())
        };
        let folder_icon = || {
            Icon::empty()
                .path(icon::FOLDER)
                .size(px(16.))
                .text_color(colors.muted)
        };
        let list = (!folders.is_empty()).then(|| {
            section_box(lt).children(folders.iter().enumerate().map(|(i, f)| {
                let missing = !Path::new(f).is_dir();
                let row = h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .px(px(16.))
                    .gap(px(12.))
                    .child(folder_icon())
                    .child(path_text(f))
                    .when(missing, |r| r.child(tag("Not found", Tone::Warn, lt)))
                    .child(
                        icon_path_button(("include-remove", i), icon::DELETE, "Remove").on_click(
                            cx.listener(move |this, _, _, cx| {
                                let mut folders = this.folders.clone();
                                if i < folders.len() {
                                    folders.remove(i);
                                    this.save_folders(folders, cx);
                                }
                            }),
                        ),
                    );
                divided(i, row, lt)
            }))
        });
        let found = self.found.as_ref().map(|found| {
            let fresh = not_added(found, &folders);
            if fresh.is_empty() {
                let said = if found.is_empty() {
                    "No include folders found in the usual places."
                } else {
                    "Every folder found is already added."
                };
                return note(said, lt).into_any_element();
            }
            v_flex()
                .gap(px(8.))
                .child(group_heading(
                    "Found on this computer",
                    Some(fresh.len()),
                    lt,
                ))
                .child(
                    section_box(lt).children(fresh.into_iter().enumerate().map(|(i, f)| {
                        let add = f.clone();
                        let row = h_flex()
                            .w_full()
                            .min_h(px(44.))
                            .px(px(16.))
                            .gap(px(12.))
                            .child(folder_icon())
                            .child(path_text(&f))
                            .child(button(("include-add", i), "Add").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let mut folders = this.folders.clone();
                                    add_folder(&mut folders, &add);
                                    this.save_folders(folders, cx);
                                },
                            )));
                        divided(i, row, lt)
                    })),
                )
                .into_any_element()
        });
        if list.is_none() && found.is_none() {
            return div().into_any_element();
        }
        v_flex()
            .gap(px(12.))
            .children(list)
            .children(found)
            .into_any_element()
    }

    pub fn working(&self) -> bool {
        self.working
    }
}

/// Under a definition's name: its signature, or its file name when the
/// name already is the signature.
fn second_line(e: &IniEntryResponse) -> String {
    if e.signature.trim() != e.name.trim() {
        return e.signature.clone();
    }
    Path::new(&e.path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Add `path` to `folders` unless it's there already (ignoring a trailing
/// separator). Returns whether it was added.
fn add_folder(folders: &mut Vec<String>, path: &str) -> bool {
    let path = path.trim();
    if path.is_empty() || folders.iter().any(|f| same_folder(f, path)) {
        return false;
    }
    folders.push(path.to_string());
    true
}

/// The found folders not yet in `folders`.
fn not_added(found: &[String], folders: &[String]) -> Vec<String> {
    found
        .iter()
        .filter(|f| !folders.iter().any(|g| same_folder(f, g)))
        .cloned()
        .collect()
}

fn same_folder(a: &str, b: &str) -> bool {
    let trim = |s: &str| s.trim().trim_end_matches(['/', '\\']).to_string();
    trim(a) == trim(b)
}

#[cfg(test)]
mod tests {
    use super::{add_folder, not_added, second_line, IniEntryResponse};

    #[test]
    fn the_second_line_never_repeats_the_name() {
        let entry = |name: &str, signature: &str| IniEntryResponse {
            id: "x".into(),
            name: name.into(),
            signature: signature.into(),
            path: "/lib/speeduino_2025.ini".into(),
        };
        assert_eq!(
            second_line(&entry("Speeduino", "speeduino 202501")),
            "speeduino 202501"
        );
        assert_eq!(
            second_line(&entry("speeduino 202501", "speeduino 202501")),
            "speeduino_2025.ini"
        );
    }

    #[test]
    fn a_folder_is_added_once() {
        let mut folders = vec!["/a/inc".to_string()];
        assert!(!add_folder(&mut folders, "/a/inc/"));
        assert!(!add_folder(&mut folders, "  "));
        assert!(add_folder(&mut folders, r"C:\b\inc"));
        assert!(!add_folder(&mut folders, r"C:\b\inc\"));
        assert_eq!(folders, ["/a/inc", r"C:\b\inc"]);
    }

    #[test]
    fn found_folders_already_added_are_left_out() {
        let found = ["/a/inc/".to_string(), "/b/inc".to_string()];
        assert_eq!(not_added(&found, &["/a/inc".to_string()]), ["/b/inc"]);
    }
}
