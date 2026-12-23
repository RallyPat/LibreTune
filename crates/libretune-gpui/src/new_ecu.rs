//! File › New Project… (⌘N): a project for the ECU that's plugged in. The
//! first step is the Connect form; Detect reads the ECU's signature over a
//! connection of its own and finds the definition for it (the library, then
//! the firmware's published one, then the online list, then a file). The
//! second step names the project; Create and Connect makes it, opens it and
//! connects the way the first step said.
//!
//! "Start Without an ECU" hands over to the definition-first New Project
//! dialog (`new_project.rs`).

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::*;
use libretune_backend::identify::{DefinitionSearch, FoundIn};
use libretune_backend::online_ini::OnlineIniEntryResponse;

use crate::bridge::BackendHandle;
use crate::connect::{ConnectForm, ConnectRequest, LinkPrefs, Start, Via};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, divided, note, primary_button, section_box, text_field};
use crate::workspace::{Opening, Workspace};

/// The definition the project will use.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub id: String,
    pub name: String,
    /// Where it came from, as the dialog says it.
    pub from: String,
}

/// What [`DefinitionSearch`] found, as the dialog says it.
pub fn picked(search: &DefinitionSearch) -> Option<Picked> {
    let f = search.found.as_ref()?;
    let from = match &f.found_in {
        FoundIn::Library { exact: true } => "In your INI library".to_string(),
        FoundIn::Library { exact: false } => {
            format!("In your INI library, a close match ({})", f.signature)
        }
        FoundIn::Published { url } => format!("Downloaded from {}", host_of(url)),
    };
    Some(Picked {
        id: f.id.clone(),
        name: f.name.clone(),
        from,
    })
}

/// Why the firmware's published definition didn't come, in plain words.
pub fn published_failed(url: &str, why: &str) -> String {
    if why.contains("404") {
        format!("{} has no definition for this build.", host_of(url))
    } else {
        format!(
            "Couldn't download its definition from {}: {why}",
            host_of(url)
        )
    }
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
}

/// A name to start from: the firmware's, as its signature spells it
/// ("speeduino 202501" → "Speeduino", "rusEFI master…" → "rusEFI").
pub fn default_name(signature: &str) -> String {
    let first = signature.split([' ', '.']).next().unwrap_or_default();
    if first.chars().all(|c| !c.is_uppercase()) {
        let mut chars = first.chars();
        chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect())
            .unwrap_or_else(|| "My ECU".into())
    } else {
        first.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Link,
    Found,
}

pub struct NewEcu {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    window: AnyWindowHandle,
    form: Entity<ConnectForm>,
    name: Entity<InputState>,
    stage: Stage,
    detecting: bool,
    req: Option<(ConnectRequest, LinkPrefs)>,
    signature: Option<String>,
    /// `None` while looking.
    search: Option<DefinitionSearch>,
    picked: Option<Picked>,
    /// An online candidate or a file being fetched.
    fetching: Option<String>,
    creating: bool,
    problem: Option<String>,
}

impl NewEcu {
    fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = cx.new(|cx| ConnectForm::new(backend.clone(), start, window, cx));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        cx.subscribe(&name, |this: &mut Self, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) && this.problem.is_some() && !this.creating {
                this.problem = None;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        Self {
            backend,
            workspace,
            window: window.window_handle(),
            form,
            name,
            stage: Stage::Link,
            detecting: false,
            req: None,
            signature: None,
            search: None,
            picked: None,
            fetching: None,
            creating: false,
            problem: None,
        }
    }

    fn detect(&mut self, cx: &mut Context<Self>) {
        if self.detecting {
            return;
        }
        let Some((req, link)) = self.form.update(cx, |f, cx| {
            let req = f.request(cx)?;
            let link = f.link(&req);
            Some((req, link))
        }) else {
            return;
        };
        self.detecting = true;
        self.problem = None;
        cx.notify();
        let r = req.clone();
        let read = self.backend.run(move |b| async move {
            let tcp = r.via == Via::Tcp;
            let config = libretune_backend::connect_to_ecu::connection_config(
                if tcp { String::new() } else { r.port },
                r.baud,
                Some(r.timeout_ms),
                Some(r.packet_mode),
                Some(if tcp { "tcp" } else { "serial" }.into()),
                tcp.then_some(r.host),
                tcp.then_some(r.tcp_port),
            );
            b.read_ecu_signature(config).await
        });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r.map_err(String::from));
            let _ = this.update_in(cx, |this, window, cx| {
                this.detecting = false;
                match result {
                    Ok(signature) => {
                        let name = default_name(&signature);
                        this.name.update(cx, |i, cx| i.set_value(name, window, cx));
                        this.req = Some((req, link));
                        this.stage = Stage::Found;
                        this.find(signature, cx);
                    }
                    Err(e) => this.problem = Some(crate::workspace::connect_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn find(&mut self, signature: String, cx: &mut Context<Self>) {
        self.signature = Some(signature.clone());
        self.search = None;
        self.picked = None;
        let found = self
            .backend
            .run(move |b| async move { b.find_definition(signature).await });
        cx.spawn(async move |this, cx| {
            let result = found.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(search) => {
                        this.picked = picked(&search);
                        this.search = Some(search);
                    }
                    Err(e) => {
                        this.search = Some(DefinitionSearch::default());
                        this.problem = Some(format!("Couldn't look for its definition: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Download an online candidate into the library and use it.
    fn download(&mut self, entry: OnlineIniEntryResponse, cx: &mut Context<Self>) {
        if self.fetching.is_some() {
            return;
        }
        self.fetching = Some(entry.download_url.clone());
        self.problem = None;
        cx.notify();
        let e = entry.clone();
        let fetched = self.backend.run(move |b| async move {
            let path = b.download_ini(e.download_url, e.name, e.source).await?;
            b.import_ini(path).await
        });
        cx.spawn(async move |this, cx| {
            let result = fetched.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.fetching = None;
                match result {
                    Ok(ini) => {
                        this.picked = Some(Picked {
                            id: ini.id,
                            name: ini.name,
                            from: format!("Downloaded from {}", host_of(&entry.download_url)),
                        })
                    }
                    Err(e) => this.problem = Some(format!("Couldn't download it: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Choose an .ini file, import it into the library and use it.
    fn choose_file(&mut self, cx: &mut Context<Self>) {
        if self.fetching.is_some() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.use_file(path, cx));
        })
        .detach();
    }

    /// Import `path` into the library and use it.
    fn use_file(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let shown = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.fetching = Some("file".into());
                this.problem = None;
                cx.notify();
            });
            let p = path.display().to_string();
            let result = backend
                .run(move |b| async move { b.import_ini(p).await })
                .await
                .and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.fetching = None;
                match result {
                    Ok(ini) => {
                        this.picked = Some(Picked {
                            id: ini.id,
                            name: ini.name,
                            from: format!("Imported from {shown}"),
                        })
                    }
                    Err(e) => this.problem = Some(format!("Couldn't use that file: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        let (Some(picked), Some((req, link))) = (self.picked.clone(), self.req.clone()) else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.problem = Some("Name the project.".into());
            cx.notify();
            return;
        }
        self.creating = true;
        self.problem = None;
        cx.notify();
        let made = self.backend.run(move |b| async move {
            // A project replaces the demo.
            b.set_demo_mode(false).await?;
            b.create_project(name, picked.id, None).await
        });
        let (workspace, window) = (self.workspace.clone(), self.window);
        cx.spawn(async move |this, cx| {
            let result = made.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.creating = false;
                match result {
                    Ok(info) => {
                        let _ = window.update(cx, |_, window, cx| window.close_dialog(cx));
                        let _ = workspace.update(cx, |w, cx| {
                            w.connect_once_open(req, link);
                            w.open(Opening::Project(info.path), cx)
                        });
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.stage = Stage::Link;
        self.problem = None;
        cx.notify();
    }

    fn found_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let muted = |t: String| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(t)
        };
        let label = |t: &'static str| {
            div()
                .w(px(120.))
                .flex_shrink_0()
                .text_color(colors.muted)
                .child(t)
        };
        let mut rows: Vec<AnyElement> = vec![h_flex()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .child(label("ECU"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(text::NUM_FONT)
                    .child(self.signature.clone().unwrap_or_default()),
            )
            .into_any_element()];
        let definition: AnyElement = match (&self.search, &self.picked) {
            (None, _) => muted("Looking for its definition…".into()).into_any_element(),
            (_, Some(p)) => v_flex()
                .gap(px(2.))
                .child(p.name.clone())
                .child(muted(p.from.clone()))
                .into_any_element(),
            (Some(s), None) if !s.online.is_empty() => {
                muted("Not found: download one below, or choose a file.".into()).into_any_element()
            }
            (Some(_), None) => {
                muted("Not found: choose a definition file.".into()).into_any_element()
            }
        };
        rows.push(
            h_flex()
                .items_start()
                .gap(px(12.))
                .px(px(16.))
                .py(px(10.))
                .child(label("Definition"))
                .child(div().flex_1().min_w_0().child(definition))
                .into_any_element(),
        );
        let focused = self.name.read(cx).focus_handle(cx).is_focused(window);
        rows.push(
            h_flex()
                .gap(px(12.))
                .px(px(16.))
                .py(px(8.))
                .child(label("Project name"))
                .child(div().flex_1().child(text_field(&self.name, focused, &lt)))
                .into_any_element(),
        );
        let mut out = v_flex().gap(px(12.)).child(
            section_box(&lt).children(
                rows.into_iter()
                    .enumerate()
                    .map(|(i, r)| divided(i, r, &lt)),
            ),
        );
        // Nothing found: what was tried, the online candidates, a file.
        if let Some(search) = self.search.as_ref().filter(|_| self.picked.is_none()) {
            if let Some((url, why)) = &search.published_failed {
                out = out.child(muted(published_failed(url, why)));
            }
            if !search.online.is_empty() {
                let busy = self.fetching.clone();
                out = out.child(
                    section_box(&lt)
                        .id("new-ecu-online")
                        .max_h(px(220.))
                        .overflow_y_scrollbar()
                        .children(search.online.iter().take(8).enumerate().map(|(i, e)| {
                            let entry = e.clone();
                            let downloading = busy.as_deref() == Some(e.download_url.as_str());
                            let row = h_flex()
                                .gap(px(12.))
                                .px(px(16.))
                                .py(px(8.))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().child(e.name.clone()))
                                        .child(muted(format!(
                                            "{} · {}",
                                            e.source,
                                            e.signature.clone().unwrap_or_default()
                                        ))),
                                )
                                .child(
                                    button(
                                        SharedString::from(format!("new-ecu-use-{i}")),
                                        if downloading {
                                            "Downloading…"
                                        } else {
                                            "Download & Use"
                                        },
                                    )
                                    .disabled(busy.is_some())
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| this.download(entry.clone(), cx),
                                    )),
                                );
                            divided(i, row, &lt)
                        })),
                );
            }
            out = out.child(
                h_flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .child(muted("Or use a definition file you have.".into())),
                    )
                    .child(
                        button("new-ecu-file", "Choose .ini…")
                            .disabled(self.fetching.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
                    ),
            );
        }
        out.into_any_element()
    }
}

impl Render for NewEcu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let body = match self.stage {
            Stage::Link => v_flex()
                .gap(px(12.))
                .child(note(
                    "Plug the ECU in and power it: LibreTune reads what firmware it runs and \
                     finds the definition for it.",
                    &lt,
                ))
                .child(self.form.clone())
                .into_any_element(),
            Stage::Found => self.found_view(window, cx),
        };
        v_flex()
            .gap(px(12.))
            .child(body)
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(lt.colors.danger)
                    .line_height(relative(1.4))
                    .child(p)
            }))
    }
}

/// File › New Project…: open the wizard over `window`.
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    start: Start,
    window: &mut Window,
    cx: &mut App,
) {
    let wizard = cx.new(|cx| NewEcu::new(backend.clone(), workspace.clone(), start, window, cx));
    #[cfg(debug_assertions)]
    debug(&wizard, window, cx);
    window.open_dialog(cx, move |dialog, _, cx| {
        let w = wizard.read(cx);
        let (stage, detecting, creating) = (w.stage, w.detecting, w.creating);
        let ready = w.picked.is_some() && w.fetching.is_none();
        let (wz, wz2, wz3) = (wizard.clone(), wizard.clone(), wizard.clone());
        let (backend, workspace) = (backend.clone(), workspace.clone());
        let lead: AnyElement = match stage {
            Stage::Link => button("new-ecu-offline", "Start Without an ECU")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let (backend, workspace) = (backend.clone(), workspace.clone());
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            crate::new_project::open(backend, workspace, window, cx)
                        });
                    });
                })
                .into_any_element(),
            Stage::Found => button("new-ecu-back", "Back")
                .disabled(creating)
                .on_click(move |_, _, cx| wz3.update(cx, |w, cx| w.back(cx)))
                .into_any_element(),
        };
        let go = match stage {
            Stage::Link => primary_button(
                "new-ecu-detect",
                if detecting {
                    "Detecting…"
                } else {
                    "Detect ECU"
                },
            )
            .disabled(detecting)
            .on_click(move |_, _, cx| wz.update(cx, |w, cx| w.detect(cx))),
            Stage::Found => primary_button(
                "new-ecu-create",
                if creating {
                    "Creating…"
                } else {
                    "Create and Connect"
                },
            )
            .disabled(!ready || creating)
            .on_click(move |_, _, cx| wz2.update(cx, |w, cx| w.create(cx))),
        };
        dialog
            .w(px(600.))
            .title(match stage {
                Stage::Link => "New Project: Connect the ECU",
                Stage::Found => "New Project: Found the ECU",
            })
            .child(wizard.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(lead)
                    .child(div().flex_1())
                    .child(
                        button("new-ecu-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(go),
            )
    });
}

/// Debug: `LIBRETUNE_DEBUG_NEW_ECU=tcp:<host>:<port>` fills in the TCP
/// address and presses Detect; `LIBRETUNE_DEBUG_NEW_ECU_INI=<file>` uses that
/// file when no definition is found (as Choose .ini… does), and
/// `LIBRETUNE_DEBUG_NEW_ECU_CREATE=1` then presses Create and Connect.
#[cfg(debug_assertions)]
fn debug(wizard: &Entity<NewEcu>, window: &mut Window, cx: &mut App) {
    let Some((host, port)) = std::env::var("LIBRETUNE_DEBUG_NEW_ECU").ok().and_then(|v| {
        let (h, p) = v.strip_prefix("tcp:")?.rsplit_once(':')?;
        Some((h.to_string(), p.parse::<u16>().ok()?))
    }) else {
        return;
    };
    let form = wizard.read(cx).form.clone();
    form.update(cx, |f, cx| f.use_tcp(&host, port, window, cx));
    wizard.update(cx, |w, cx| w.detect(cx));
    let file = std::env::var("LIBRETUNE_DEBUG_NEW_ECU_INI").ok();
    let create = std::env::var_os("LIBRETUNE_DEBUG_NEW_ECU_CREATE").is_some();
    let mut file = file.map(std::path::PathBuf::from);
    cx.observe(wizard, move |w, cx| {
        let r = w.read(cx);
        if r.stage != Stage::Found || r.search.is_none() || r.fetching.is_some() || r.creating {
            return;
        }
        if r.picked.is_none() {
            if let Some(path) = file.take() {
                w.update(cx, |w, cx| w.use_file(path, cx));
            }
        } else if create {
            w.update(cx, |w, cx| w.create(cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{default_name, host_of, picked};
    use libretune_backend::identify::{DefinitionSearch, FoundDefinition, FoundIn};

    #[test]
    fn the_project_is_named_after_the_firmware() {
        assert_eq!(default_name("speeduino 202501"), "Speeduino");
        assert_eq!(default_name("rusEFI master.2026.08.17.mre_f4.1"), "rusEFI");
        assert_eq!(default_name("MS3 Format 0566.07"), "MS3");
        assert_eq!(default_name(""), "My ECU");
    }

    #[test]
    fn where_the_definition_came_from_is_said() {
        let found = |found_in| DefinitionSearch {
            found: Some(FoundDefinition {
                id: "id".into(),
                name: "speeduino.ini".into(),
                signature: "speeduino 202501".into(),
                found_in,
            }),
            ..Default::default()
        };
        assert_eq!(
            picked(&found(FoundIn::Library { exact: true }))
                .unwrap()
                .from,
            "In your INI library"
        );
        assert!(picked(&found(FoundIn::Library { exact: false }))
            .unwrap()
            .from
            .contains("close match"));
        assert_eq!(
            picked(&found(FoundIn::Published {
                url: "https://rusefi.com/online/ini/x.ini".into()
            }))
            .unwrap()
            .from,
            "Downloaded from rusefi.com"
        );
        assert_eq!(picked(&DefinitionSearch::default()), None);
        assert_eq!(host_of("not a url"), "not a url");
        assert_eq!(
            super::published_failed(
                "https://rusefi.com/online/ini/a.ini",
                "Download failed: 404 Not Found"
            ),
            "rusefi.com has no definition for this build."
        );
    }
}
