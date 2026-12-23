//! The ECU runs firmware the project's definition isn't for (found on
//! connect): pick a definition that fits, find one online, or go on anyway.
//!
//! The connect waits on the answer. A new definition is copied into the
//! project; the connect then starts again under it (the link's protocol is
//! set by the definition at the handshake).

use futures::channel::oneshot;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::online_ini::OnlineIniEntryResponse;
use libretune_backend::types::{MatchingIniInfo, SignatureMatchType, SignatureMismatchInfo};

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, note, primary_button, tag, Tone};

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    /// Close the link (also what closing the dialog means).
    Disconnect,
    /// Read the tune with the project's definition as it is.
    Continue,
    /// The project now has another definition: connect again.
    Switched,
}

/// The definition to offer first: the first exact match, else the first.
pub fn first_pick(matches: &[MatchingIniInfo]) -> Option<usize> {
    matches
        .iter()
        .position(|m| m.match_type == SignatureMatchType::Exact)
        .or((!matches.is_empty()).then_some(0))
}

enum Online {
    Searching,
    Found(Vec<OnlineIniEntryResponse>),
    Failed(String),
}

pub struct IniMismatch {
    backend: BackendHandle,
    info: SignatureMismatchInfo,
    picked: Option<usize>,
    online: Option<Online>,
    /// What is under way ("Switching…"), if anything.
    working: Option<&'static str>,
    /// Where the ECU's tune was backed up.
    backed_up: Option<String>,
    problem: Option<String>,
    answer: Option<oneshot::Sender<Choice>>,
}

impl IniMismatch {
    fn answer(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tx) = self.answer.take() {
            let _ = tx.send(choice);
        }
        window.close_dialog(cx);
    }

    fn start(&mut self, what: &'static str, cx: &mut Context<Self>) -> bool {
        if self.working.is_some() {
            return false;
        }
        self.working = Some(what);
        self.problem = None;
        cx.notify();
        true
    }

    /// Give the project the definition at `path` (importing it into the
    /// library first when `import`), then answer `Switched`.
    fn switch(&mut self, path: String, import: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.start("Switching…", cx) {
            return;
        }
        let done = self.backend.run(move |b| async move {
            if import {
                b.import_ini(path.clone()).await?;
            }
            b.update_project_ini(path, false).await
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.working = None;
                    match result {
                        Ok(()) => this.answer(Choice::Switched, window, cx),
                        Err(e) => {
                            this.problem = Some(format!("Couldn't use that definition: {e}"));
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn use_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.picked.and_then(|i| self.info.matching_inis.get(i)) else {
            return;
        };
        let path = m.path.clone();
        self.switch(path, false, window, cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use".into()),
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
                    this.switch(path.display().to_string(), true, window, cx)
                });
            });
        })
        .detach();
    }

    fn search_online(&mut self, cx: &mut Context<Self>) {
        if matches!(self.online, Some(Online::Searching)) {
            return;
        }
        self.online = Some(Online::Searching);
        cx.notify();
        let signature = self.info.ecu_signature.clone();
        let found = self
            .backend
            .run(move |b| async move { b.search_online_inis(Some(signature)).await });
        cx.spawn(async move |this, cx| {
            let result = found.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.online = Some(match result {
                    Ok(list) => Online::Found(list.entries),
                    Err(e) => Online::Failed(e),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn download(
        &mut self,
        entry: OnlineIniEntryResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.start("Downloading…", cx) {
            return;
        }
        let got = self.backend.run(move |b| async move {
            b.download_ini(entry.download_url, entry.name, entry.source)
                .await
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = got.await.and_then(|r| r.map_err(String::from));
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.working = None;
                    match result {
                        Ok(path) => this.switch(path, false, window, cx),
                        Err(e) => {
                            this.problem = Some(format!("Couldn't download it: {e}"));
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn back_up(&mut self, cx: &mut Context<Self>) {
        if !self.start("Backing up…", cx) {
            return;
        }
        let saved = self
            .backend
            .run(|b| async move { b.backup_ecu_tune().await });
        cx.spawn(async move |this, cx| {
            let result = saved.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.working = None;
                match result {
                    Ok(path) => this.backed_up = Some(path),
                    Err(e) => this.problem = Some(format!("Couldn't back up the ECU's tune: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_online(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let muted = |t: String| {
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child(t)
        };
        match &self.online {
            None => div().into_any_element(),
            Some(Online::Searching) => {
                muted("Searching the firmware projects' definitions…".into()).into_any_element()
            }
            Some(Online::Failed(e)) => h_flex()
                .gap(px(10.))
                .child(muted(format!("The search failed: {e}")).flex_1().min_w_0())
                .child(
                    button("ini-online-retry", "Try Again")
                        .on_click(cx.listener(|this, _, _, cx| this.search_online(cx))),
                )
                .into_any_element(),
            Some(Online::Found(list)) if list.is_empty() => {
                muted("No definition online fits this ECU.".into()).into_any_element()
            }
            Some(Online::Found(list)) => v_flex()
                .gap(px(4.))
                .children(list.iter().enumerate().map(|(i, e)| {
                    let entry = e.clone();
                    h_flex()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(colors.raised)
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
                                        .child(format!(
                                            "{} · {}",
                                            e.source,
                                            e.signature.clone().unwrap_or_default()
                                        )),
                                ),
                        )
                        .child(button(("ini-online-get", i), "Download and Use").on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.download(entry.clone(), window, cx)
                            }),
                        ))
                }))
                .into_any_element(),
        }
    }
}

impl Render for IniMismatch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let signature = |label: &'static str, value: String| {
            h_flex()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(170.))
                        .flex_shrink_0()
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::CONTROL))
                        .child(value),
                )
        };
        let matches = self.info.matching_inis.clone();
        let list = if matches.is_empty() {
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child("None of your definitions fit this ECU. Browse for one or search online.")
                .into_any_element()
        } else {
            v_flex()
                .gap(px(2.))
                .children(matches.iter().enumerate().map(|(i, m)| {
                    let on = self.picked == Some(i);
                    let (badge, tone) = if m.match_type == SignatureMatchType::Exact {
                        ("Exact", Tone::Accent)
                    } else {
                        ("Close", Tone::Warn)
                    };
                    h_flex()
                        .id(("ini-match", i))
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(on, |r| r.bg(colors.accent_tint))
                        .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.picked = Some(i);
                            cx.notify();
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(lt.text(text::ROW))
                                        .when(on, |d| d.text_color(colors.accent))
                                        .child(m.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(text::NUM_FONT)
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(colors.muted)
                                        .child(m.signature.clone()),
                                ),
                        )
                        .child(tag(badge, tone, &lt))
                }))
                .into_any_element()
        };
        let busy = self.working.is_some();
        v_flex()
            .gap(px(14.))
            .child(note(
                "The ECU's firmware isn't the one this project's definition describes. \
                 Read with the wrong definition, its settings would show wrong values, \
                 and writing them could damage the tune. Pick a definition that fits.",
                &lt,
            ))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(signature("The ECU", self.info.ecu_signature.clone()))
                    .child(signature(
                        "The project's definition",
                        self.info.ini_signature.clone(),
                    )),
            )
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(lt.text(text::LABEL))
                            .text_color(colors.muted)
                            .child("Definitions that fit this ECU"),
                    )
                    .child(list),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("ini-browse", "Browse…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    )
                    .child(
                        button("ini-online", "Search Online")
                            .disabled(busy || matches!(self.online, Some(Online::Searching)))
                            .on_click(cx.listener(|this, _, _, cx| this.search_online(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        button("ini-backup", "Back Up the ECU's Tune")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.back_up(cx))),
                    ),
            )
            .child(self.render_online(&lt, cx))
            .children(self.backed_up.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(format!("Saved the ECU's tune to {p}"))
            }))
            .children(self.working.map(|w| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(w)
            }))
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

/// Ask over `window`; the answer comes through the receiver (a dropped
/// sender, when the dialog closes otherwise, means `Disconnect`).
pub fn open(
    backend: BackendHandle,
    info: SignatureMismatchInfo,
    window: &mut Window,
    cx: &mut App,
) -> oneshot::Receiver<Choice> {
    let (tx, rx) = oneshot::channel();
    let picked = first_pick(&info.matching_inis);
    let view = cx.new(|_| IniMismatch {
        backend,
        info,
        picked,
        online: None,
        working: None,
        backed_up: None,
        problem: None,
        answer: Some(tx),
    });
    // Nothing in the library fits: look online straight away.
    if view.read(cx).info.matching_inis.is_empty() {
        view.update(cx, |v, cx| v.search_online(cx));
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = view.read(cx);
        let busy = state.working.is_some();
        let can_use = state.picked.is_some() && !busy;
        let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
        dialog
            .w(px(640.))
            .title("This ECU runs different firmware")
            .child(view.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        button("ini-disconnect", "Disconnect").on_click(move |_, window, cx| {
                            v1.update(cx, |v, cx| v.answer(Choice::Disconnect, window, cx))
                        }),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("ini-continue")
                            .outline()
                            .label("Continue Anyway")
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                v2.update(cx, |v, cx| v.answer(Choice::Continue, window, cx))
                            }),
                    )
                    .child(
                        primary_button("ini-use", "Use Selected")
                            .disabled(!can_use)
                            .on_click(move |_, window, cx| {
                                v3.update(cx, |v, cx| v.use_picked(window, cx))
                            }),
                    ),
            )
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::first_pick;
    use libretune_backend::types::{MatchingIniInfo, SignatureMatchType};

    fn ini(name: &str, match_type: SignatureMatchType) -> MatchingIniInfo {
        MatchingIniInfo {
            id: name.into(),
            path: format!("{name}.ini"),
            name: name.into(),
            signature: name.into(),
            match_type,
        }
    }

    #[test]
    fn an_exact_match_is_offered_first() {
        use SignatureMatchType::*;
        assert_eq!(first_pick(&[]), None);
        assert_eq!(first_pick(&[ini("a", Partial), ini("b", Exact)]), Some(1));
        assert_eq!(first_pick(&[ini("a", Partial), ini("b", Partial)]), Some(0));
    }
}
