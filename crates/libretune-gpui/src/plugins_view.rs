//! The plugins tab (Tools › Plugins…): WASM plugins loaded for this run,
//! as main's panel has them. Add a `.wasm` file (granting it permissions
//! one by one, none ticked to begin with), run one, see what it did, remove
//! it. Plugins aren't kept between runs (the backend holds them in memory).

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::wasm_plugin::{
    plugin_name_of, WasmPluginExecutionResult, WasmPluginInfo, PLUGIN_PERMISSIONS,
};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, icon_path_button, note, primary_button, section_box, section_header, tag, warn_note,
    Tone,
};

/// A file picked, waiting for the user to grant it permissions.
struct Pending {
    path: std::path::PathBuf,
    name: String,
    ticked: Vec<&'static str>,
}

pub struct PluginsView {
    backend: BackendHandle,
    plugins: Vec<WasmPluginInfo>,
    pending: Option<Pending>,
    /// The last run's result, by plugin.
    results: Vec<(String, WasmPluginExecutionResult)>,
    running: Option<String>,
    problem: Option<String>,
    said: Option<String>,
}

/// What the tab tells the workspace.
pub enum PluginsEvent {
    /// A plugin's run wrote settings to the ECU: the tune changed, unburned.
    Wrote,
}

impl EventEmitter<PluginsEvent> for PluginsView {}

impl PluginsView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            backend,
            plugins: Vec::new(),
            pending: None,
            results: Vec::new(),
            running: None,
            problem: None,
            said: None,
        };
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { b.list_wasm_plugins().await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(plugins)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.plugins = plugins;
                this.results
                    .retain(|(n, _)| this.plugins.iter().any(|p| &p.name == n));
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let name = plugin_name_of(&path);
                this.problem = None;
                this.said = None;
                this.pending = Some(Pending {
                    path,
                    name,
                    ticked: Vec::new(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle(&mut self, perm: &'static str, on: bool, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.pending {
            p.ticked.retain(|t| *t != perm);
            if on {
                p.ticked.push(perm);
            }
            cx.notify();
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let approved: Vec<String> = PLUGIN_PERMISSIONS
            .iter()
            .filter(|(id, _, _)| pending.ticked.contains(id))
            .map(|(id, _, _)| id.to_string())
            .collect();
        let path = pending.path;
        let done = self
            .backend
            .run(move |b| async move { b.load_wasm_plugin_file(path, approved).await });
        cx.spawn(async move |this, cx| {
            let result = match done.await {
                Ok(r) => r.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(name) => this.said = Some(format!("Added {name}.")),
                    Err(e) => this.problem = Some(format!("Couldn't add the plugin: {e}")),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn run(&mut self, name: String, cx: &mut Context<Self>) {
        self.running = Some(name.clone());
        self.problem = None;
        self.said = None;
        let which = name.clone();
        let done = self
            .backend
            .run(move |b| async move { b.execute_wasm_plugin(which).await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match done.await {
                Ok(r) => r.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.running = None;
                match result {
                    Ok(r) => {
                        if !r.applied_constants.is_empty() {
                            cx.emit(PluginsEvent::Wrote);
                        }
                        this.results.retain(|(n, _)| n != &name);
                        this.results.push((name, r));
                    }
                    Err(e) => this.problem = Some(format!("{name} didn't run: {e}")),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        let which = name.clone();
        let done = self
            .backend
            .run(move |b| async move { b.unload_wasm_plugin(which).await });
        cx.spawn(async move |this, cx| {
            let result = done.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(())) => this.said = Some(format!("Removed {name}.")),
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn consent(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let pending = self.pending.as_ref()?;
        let colors = lt.colors;
        let rows = PLUGIN_PERMISSIONS
            .iter()
            .enumerate()
            .map(|(i, (id, title, hint))| {
                let on = pending.ticked.contains(id);
                let id: &'static str = id;
                h_flex()
                    .px(px(16.))
                    .py(px(10.))
                    .gap(px(12.))
                    .items_start()
                    .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                    .child(
                        Checkbox::new(("plugin-perm", i))
                            .checked(on)
                            .label(*title)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                this.toggle(id, *checked, cx)
                            })),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(*hint),
                    )
            });
        Some(
            section_box(lt)
                .border_color(colors.accent)
                .child(section_header(
                    format!("Grant permissions to “{}”?", pending.name),
                    lt,
                ))
                .child(
                    div()
                        .px(px(16.))
                        .pt(px(10.))
                        .pb(px(4.))
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .line_height(relative(1.5))
                        .child(
                            "It runs in a sandbox. Tick only what you want to allow: anything \
                             left unticked is refused, whatever the plugin asks for.",
                        ),
                )
                .children(rows)
                .child(
                    h_flex()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .justify_end()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(
                            button("plugin-cancel", "Cancel")
                                .icon(Icon::empty().path(icon::CLOSE))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            primary_button("plugin-load", "Add plugin")
                                .icon(Icon::empty().path(icon::CHECK))
                                .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                        ),
                ),
        )
    }

    fn row(&self, i: usize, p: &WasmPluginInfo, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let granted = if p.permissions.is_empty() {
            "No access to the tune".to_string()
        } else {
            p.permissions
                .iter()
                .map(|id| {
                    PLUGIN_PERMISSIONS
                        .iter()
                        .find(|(x, _, _)| x == id)
                        .map_or(id.as_str(), |(_, t, _)| *t)
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let running = self.running.as_ref() == Some(&p.name);
        let (run_name, remove_name) = (p.name.clone(), p.name.clone());
        let result = self
            .results
            .iter()
            .find(|(n, _)| n == &p.name)
            .map(|(_, r)| result_lines(r));
        h_flex()
            .items_start()
            .gap(px(14.))
            .px(px(20.))
            .py(px(18.))
            .when(i > 0, |r| r.border_t_1().border_color(colors.border))
            .child(
                div()
                    .size(px(44.))
                    .flex_shrink_0()
                    .rounded(px(10.))
                    .bg(colors.raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::empty()
                            .path(icon::PLUGIN)
                            .size(px(20.))
                            .text_color(colors.muted),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(lt.text(text::ROW))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(p.name.clone()),
                            )
                            .child(
                                div()
                                    .font_family(text::NUM_FONT)
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.faint)
                                    .child(p.version.clone()),
                            )
                            .child(tag(
                                p.state.clone(),
                                if p.state == "Ready" {
                                    Tone::Neutral
                                } else {
                                    Tone::Warn
                                },
                                lt,
                            )),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(p.description.clone()),
                    )
                    .child(
                        h_flex()
                            .gap(px(14.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(
                                h_flex()
                                    .gap(px(5.))
                                    .child(Icon::empty().path(icon::LOCK).size(px(12.)))
                                    .child(granted),
                            )
                            .child(match p.exec_count {
                                0 => "Not run yet".to_string(),
                                1 => "Ran once".to_string(),
                                n => format!("Ran {n} times"),
                            }),
                    )
                    .children(result.map(|lines| {
                        v_flex()
                            .mt(px(6.))
                            .px(px(12.))
                            .py(px(8.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(colors.raised)
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::SMALL))
                            .children(lines.into_iter().map(|l| div().child(l)))
                    })),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        button(("plugin-run", i), if running { "Running…" } else { "Run" })
                            .icon(Icon::empty().path(icon::PLAY))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.running.is_none() {
                                    this.run(run_name.clone(), cx)
                                }
                            })),
                    )
                    .child(
                        icon_path_button(("plugin-remove", i), icon::DELETE, "Remove the plugin")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove(remove_name.clone(), cx)
                            })),
                    ),
            )
    }
}

/// What a run did, a line each: its return value, the settings it wrote,
/// the actions it asked for (not run).
fn result_lines(r: &WasmPluginExecutionResult) -> Vec<String> {
    let mut lines = vec![match r.result_code {
        Some(code) => format!("Last run returned {code}"),
        None => "Last run finished".to_string(),
    }];
    for c in &r.applied_constants {
        lines.push(format!("Set {} = {}", c.name, c.value));
    }
    if !r.unapplied_actions.is_empty() {
        lines.push(format!(
            "Asked for {} not run: {}",
            if r.unapplied_actions.len() == 1 {
                "an action".to_string()
            } else {
                format!("{} actions", r.unapplied_actions.len())
            },
            r.unapplied_actions.join(", ")
        ));
    }
    lines
}

impl Render for PluginsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let plugins = self.plugins.clone();
        let rows: Vec<Div> = plugins
            .iter()
            .enumerate()
            .map(|(i, p)| self.row(i, p, &lt, cx))
            .collect();
        let list = if rows.is_empty() {
            section_box(&lt).child(
                v_flex()
                    .items_center()
                    .gap(px(6.))
                    .py(px(36.))
                    .child(
                        Icon::empty()
                            .path(icon::PLUGIN)
                            .size(px(24.))
                            .text_color(colors.faint),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::MEDIUM)
                            .child("No plugins added"),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(
                                "A plugin is a .wasm file. It stays added until LibreTune quits.",
                            ),
                    ),
            )
        } else {
            section_box(&lt).children(rows)
        };
        div()
            .id("plugins-page")
            .size_full()
            .overflow_y_scroll()
            .bg(colors.bg)
            .p(px(28.))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(900.))
                    .mx_auto()
                    .gap(px(18.))
                    .child(
                        h_flex()
                            .items_end()
                            .gap(px(12.))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(lt.text(text::DISPLAY))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Plugins"),
                                    )
                                    .child(
                                        div()
                                            .text_size(lt.text(text::CONTROL))
                                            .text_color(colors.muted)
                                            .child(
                                                "Small add-ons that run inside LibreTune in a \
                                                 sandbox.",
                                            ),
                                    ),
                            )
                            .child(
                                primary_button("plugin-add", "Add a plugin file…")
                                    .icon(Icon::empty().path(icon::ADD))
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_file(cx))),
                            ),
                    )
                    .children(self.problem.clone().map(|p| warn_note(p, &lt)))
                    .children(self.said.clone().map(|s| {
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(s)
                    }))
                    .children(self.consent(&lt, cx))
                    .child(list)
                    .child(note(
                        "A plugin can only use what you grant it, with limits on its time and \
                         memory. It can't burn, reach the network or read your files. Settings \
                         it writes go to the ECU like your own edits, not burned.",
                        &lt,
                    )),
            )
    }
}

/// A made-up plugin for the screenshots (`LIBRETUNE_DEBUG_OPEN=Plugins`,
/// `Plugins:consent` with the consent step open): one built from WAT.
#[cfg(debug_assertions)]
impl PluginsView {
    pub fn debug_seed(&mut self, consent: bool, cx: &mut Context<Self>) {
        // The smallest plugin: `plugin_execute` returning 0, and a memory.
        const WASM: &[u8] = &[
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version
            0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f, // type: () -> i32
            0x03, 0x02, 0x01, 0x00, // one function of it
            0x05, 0x03, 0x01, 0x00, 0x01, // one page of memory
            0x07, 0x1b, 0x02, // two exports
            0x0e, b'p', b'l', b'u', b'g', b'i', b'n', b'_', b'e', b'x', b'e', b'c', b'u', b't',
            b'e', 0x00, 0x00, // "plugin_execute": the function
            0x06, b'm', b'e', b'm', b'o', b'r', b'y', 0x02, 0x00, // "memory"
            0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x00, 0x0b, // body: i32.const 0
        ];
        let dir = std::env::temp_dir().join("libretune-debug-plugins");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("shift_light.wasm");
        let bytes = WASM;
        if std::fs::write(&path, bytes).is_err() {
            return;
        }
        if consent {
            self.pending = Some(Pending {
                name: plugin_name_of(&path),
                path,
                ticked: vec!["SubscribeChannels"],
            });
            cx.notify();
            return;
        }
        let done = self.backend.run(move |b| async move {
            let _ = b
                .load_wasm_plugin_file(path, vec!["SubscribeChannels".into()])
                .await;
            b.execute_wasm_plugin("shift_light".into()).await.ok()
        });
        cx.spawn(async move |this, cx| {
            let ran = done.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if let Some(r) = ran {
                    this.results.push(("shift_light".into(), r));
                }
                this.refresh(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::result_lines;
    use libretune_backend::wasm_plugin::{AppliedConstant, WasmPluginExecutionResult};

    #[test]
    fn a_run_says_what_it_returned_wrote_and_asked_for() {
        let r = WasmPluginExecutionResult {
            exec_count: 1,
            result_code: Some(0),
            applied_constants: vec![AppliedConstant {
                name: "reqFuel".into(),
                value: 9.5,
            }],
            unapplied_actions: vec!["{\"kind\":\"burn\"}".into()],
        };
        assert_eq!(
            result_lines(&r),
            [
                "Last run returned 0",
                "Set reqFuel = 9.5",
                "Asked for an action not run: {\"kind\":\"burn\"}",
            ]
        );
    }
}
