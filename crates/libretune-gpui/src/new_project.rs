//! File › New Project…: the ECU definition, a name, and optionally a tune
//! to start from. One dialog where the other app has two steps; Generate
//! Base Map comes as its own command.
//!
//! A dialog's builder runs on every frame, so what is typed lives in
//! [`NewProjectForm`]; Create makes the project and the workspace opens it.

use std::path::PathBuf;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::ini_repository::IniEntryResponse;
use libretune_backend::online_ini::OnlineIniEntryResponse;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, menu_row, note, primary_button, select_button};
use crate::workspace::{Opening, Workspace};

pub struct NewProjectForm {
    backend: BackendHandle,
    /// The definitions LibreTune has (its definitions folder); `None`
    /// until listed.
    definitions: Option<Vec<IniEntryResponse>>,
    /// What the firmware projects publish (the backend's cached listing),
    /// to download one from the picker; empty when it can't be had.
    online: Vec<OnlineIniEntryResponse>,
    /// The online definition being downloaded, by name.
    downloading: Option<String>,
    picked: Option<String>,
    name: Entity<InputState>,
    tune: Option<PathBuf>,
    problem: Option<String>,
    /// Create was pressed: waiting for the backend.
    creating: bool,
}

impl NewProjectForm {
    fn new(backend: BackendHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("My engine"));
        name.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe(&name, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.problem.is_some() {
                this.problem = None;
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            backend,
            definitions: None,
            online: Vec::new(),
            downloading: None,
            picked: None,
            name,
            tune: None,
            problem: None,
            creating: false,
        };
        this.list(None, cx);
        this.list_online(cx);
        this
    }

    /// The online listing: the saved one, scanned again only when there is
    /// none or it is old. Without it the picker offers the library alone.
    fn list_online(&mut self, cx: &mut Context<Self>) {
        let listed = self
            .backend
            .run(|b| async move { b.search_online_inis(None).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(list)) = listed.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.online = list.entries;
                cx.notify();
            });
        })
        .detach();
    }

    /// Download an online definition into the library, and pick it.
    fn download(&mut self, entry: OnlineIniEntryResponse, cx: &mut Context<Self>) {
        if self.downloading.is_some() {
            return;
        }
        self.downloading = Some(entry.name.clone());
        self.problem = None;
        cx.notify();
        let fetched = self.backend.run(move |b| async move {
            let path = b
                .download_ini(entry.download_url, entry.name, entry.source)
                .await?;
            // Its library entry, for the id Create takes.
            b.import_ini(path).await
        });
        cx.spawn(async move |this, cx| {
            let result = fetched.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.downloading = None;
                match result {
                    Ok(entry) => this.list(Some(entry.id), cx),
                    Err(e) => {
                        this.problem = Some(format!("Couldn't download it: {e}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// List the definitions again; pick `select` (one just imported), or
    /// the only one there is.
    fn list(&mut self, select: Option<String>, cx: &mut Context<Self>) {
        let listed = self.backend.run(|b| async move {
            // Opened at start; again here in case that failed then.
            if b.list_repository_inis().await.is_err() {
                b.init_ini_repository().await?;
            }
            b.list_repository_inis().await
        });
        cx.spawn(async move |this, cx| {
            let result = listed.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(mut list) => {
                        list.sort_by_key(|d| d.name.to_lowercase());
                        if select.is_some() {
                            this.picked = select;
                        } else if list.len() == 1 {
                            this.picked = Some(list[0].id.clone());
                        }
                        this.definitions = Some(list);
                    }
                    Err(e) => {
                        this.definitions = Some(Vec::new());
                        this.problem = Some(format!("Couldn't list the definitions: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, id: String, cx: &mut Context<Self>) {
        self.picked = Some(id);
        self.problem = None;
        cx.notify();
    }

    /// Import an `.ini` from anywhere into the definitions folder, and pick it.
    fn import_definition(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.display().to_string();
            let imported = backend
                .run(move |b| async move { b.import_ini(path).await })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| match imported {
                Ok(entry) => this.list(Some(entry.id), cx),
                Err(e) => {
                    this.problem = Some(format!("Couldn't import it: {e}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose_tune(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.tune = Some(path);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// What Create would make, or why it can't yet.
    fn checked(&mut self, cx: &mut Context<Self>) -> Option<(String, String, Option<String>)> {
        let name = self.name.read(cx).value().trim().to_string();
        let problem = match (&self.picked, name.is_empty()) {
            (None, _) => Some("Pick the ECU's definition."),
            (_, true) => Some("Give the project a name."),
            _ => None,
        };
        if let Some(p) = problem {
            self.problem = Some(p.into());
            cx.notify();
            return None;
        }
        let tune = self.tune.as_ref().map(|p| p.display().to_string());
        Some((name, self.picked.clone()?, tune))
    }

    fn create(
        &mut self,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.creating {
            return;
        }
        let Some((name, ini, tune)) = self.checked(cx) else {
            return;
        };
        self.creating = true;
        cx.notify();
        let made = self.backend.run(move |b| async move {
            // A project replaces the demo.
            b.set_demo_mode(false).await?;
            b.create_project(name, ini, tune).await
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = made.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.creating = false;
                match result {
                    Ok(info) => {
                        let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                        // Opened from its folder, so the next start reopens it.
                        let _ =
                            workspace.update(cx, |w, cx| w.open(Opening::Project(info.path), cx));
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for NewProjectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let label = |t: &'static str| {
            div()
                .text_size(lt.text(text::LABEL))
                .text_color(colors.muted)
                .child(t)
        };
        let definitions = self.definitions.clone().unwrap_or_default();
        let shown = match (&self.definitions, &self.picked) {
            _ if self.downloading.is_some() => format!(
                "Downloading {}…",
                self.downloading.as_deref().unwrap_or_default()
            ),
            (None, _) => "Listing…".to_string(),
            (Some(_), Some(id)) => definitions
                .iter()
                .find(|d| &d.id == id)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| id.clone()),
            (Some(list), None) if list.is_empty() && self.online.is_empty() => {
                "None yet: import one".into()
            }
            (Some(_), None) => "Pick a definition…".into(),
        };
        let signature = self
            .picked
            .as_ref()
            .and_then(|id| definitions.iter().find(|d| &d.id == id))
            .map(|d| d.signature.clone());
        let this = cx.entity().downgrade();
        let lt2 = lt.clone();
        let online = by_source(&self.online);
        let picker = select_button("new-project-ini", shown)
            .disabled(self.downloading.is_some())
            .dropdown_menu(move |popup, window, cx| {
                // The library first; then, a menu per firmware project, what
                // it publishes, downloaded when picked.
                let mut popup = popup.max_h(px(360.)).scrollable(true);
                if !definitions.is_empty() {
                    popup = popup.label("On this computer");
                }
                popup = definitions.iter().fold(popup, |popup, d| {
                    let (this, id) = (this.clone(), d.id.clone());
                    popup.item(menu_row(d.name.clone(), &lt2).on_click(move |_, _, cx| {
                        let _ = this.update(cx, |f, cx| f.pick(id.clone(), cx));
                    }))
                });
                if online.is_empty() {
                    return popup;
                }
                if !definitions.is_empty() {
                    popup = popup.separator();
                }
                popup = popup.label("Download");
                for (source, entries) in &online {
                    let (this, lt3, entries) = (this.clone(), lt2.clone(), entries.clone());
                    popup = popup.submenu(source.clone(), window, cx, move |menu, _, _| {
                        entries
                            .iter()
                            .fold(menu.max_h(px(360.)).scrollable(true), |menu, entry| {
                                let (this, entry) = (this.clone(), entry.clone());
                                menu.item(menu_row(entry.name.clone(), &lt3).on_click(
                                    move |_, _, cx| {
                                        let entry = entry.clone();
                                        let _ = this.update(cx, |f, cx| f.download(entry, cx));
                                    },
                                ))
                            })
                    });
                }
                popup
            });
        let tune_label = match &self.tune {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => "No tune: it's read from the ECU when you connect".into(),
        };
        v_flex()
            .gap(px(16.))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(label("ECU definition"))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(picker))
                            .child(button("new-project-import", "Import .ini…").on_click(
                                cx.listener(|this, _, _, cx| this.import_definition(cx)),
                            )),
                    )
                    .children(signature.map(|s| {
                        div()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::TINY))
                            .text_color(colors.muted)
                            .child(s)
                    })),
            )
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(label("Project name"))
                    .child(Input::new(&self.name)),
            )
            .child(
                v_flex().gap(px(6.)).child(label("Start from")).child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(lt.text(text::ROW))
                                .child(tune_label),
                        )
                        .when(self.tune.is_some(), |row| {
                            row.child(button("new-project-no-tune", "Clear").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.tune = None;
                                    cx.notify();
                                },
                            )))
                        })
                        .child(
                            button("new-project-tune", "Tune File…")
                                .on_click(cx.listener(|this, _, _, cx| this.choose_tune(cx))),
                        ),
                ),
            )
            .when(
                self.definitions.as_ref().is_some_and(Vec::is_empty),
                |col| {
                    col.child(note(
                        "LibreTune has no ECU definitions yet. Pick one to download from \
                         the list, or import the .ini file that matches your ECU's firmware.",
                        &lt,
                    ))
                },
            )
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

/// The online definitions by firmware project, in the order the projects
/// are best known, each sorted by name.
fn by_source(entries: &[OnlineIniEntryResponse]) -> Vec<(String, Vec<OnlineIniEntryResponse>)> {
    const ORDER: [&str; 4] = ["Speeduino", "rusEFI", "FOME", "epicEFI"];
    let mut groups: Vec<(String, Vec<OnlineIniEntryResponse>)> = Vec::new();
    for entry in entries {
        match groups.iter_mut().find(|(s, _)| *s == entry.source) {
            Some((_, list)) => list.push(entry.clone()),
            None => groups.push((entry.source.clone(), vec![entry.clone()])),
        }
    }
    for (_, list) in &mut groups {
        list.sort_by_key(|e| e.name.to_lowercase());
    }
    let rank = |s: &str| {
        ORDER
            .iter()
            .position(|o| o.eq_ignore_ascii_case(s))
            .unwrap_or(ORDER.len())
    };
    groups.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.cmp(&b.0)));
    groups
}

/// Open the New Project dialog over `window`.
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| NewProjectForm::new(backend, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let (form2, workspace) = (form.clone(), workspace.clone());
        let creating = form.read(cx).creating;
        dialog
            .w(px(520.))
            .title("New Project")
            .child(form.clone())
            .footer(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("new-project-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button(
                            "new-project-create",
                            if creating { "Creating…" } else { "Create" },
                        )
                        .on_click(move |_, window, cx| {
                            let workspace = workspace.clone();
                            form2.update(cx, |f, cx| f.create(workspace, window, cx));
                        }),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::{by_source, OnlineIniEntryResponse};

    fn entry(source: &str, name: &str) -> OnlineIniEntryResponse {
        OnlineIniEntryResponse {
            source: source.into(),
            name: name.into(),
            signature: None,
            download_url: String::new(),
            repo_path: String::new(),
            size: None,
        }
    }

    #[test]
    fn online_definitions_group_by_project_best_known_first() {
        let groups = by_source(&[
            entry("epicEFI", "epicECU_v3.ini"),
            entry("Custom", "mine.ini"),
            entry("rusEFI", "rusefi_proteus_f4.ini"),
            entry("FOME", "fome_proteus_f7.ini"),
            entry("rusEFI", "rusefi_hellen_nb2.ini"),
            entry("Speeduino", "speeduino.ini"),
        ]);
        let shape: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|(s, l)| (s.as_str(), l.iter().map(|e| e.name.as_str()).collect()))
            .collect();
        assert_eq!(
            shape,
            [
                ("Speeduino", vec!["speeduino.ini"]),
                (
                    "rusEFI",
                    vec!["rusefi_hellen_nb2.ini", "rusefi_proteus_f4.ini"]
                ),
                ("FOME", vec!["fome_proteus_f7.ini"]),
                ("epicEFI", vec!["epicECU_v3.ini"]),
                ("Custom", vec!["mine.ini"]),
            ]
        );
    }
}
