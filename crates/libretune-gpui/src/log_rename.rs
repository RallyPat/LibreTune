//! Renaming a log: from its row on the Log page, its name above the
//! timeline, or when a recording stops (Settings › Data logging, "Name
//! each log when it stops"), where it can also be thrown away. The backend
//! renames or deletes the file and its CSV copy;
//! the workspace tells the Log tabs where it went.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, SelectAll};
use gpui_kit::component::{h_flex, v_flex, WindowExt as _};
use gpui_kit::*;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, primary_button, text_field, tool_button};
use crate::workspace::Workspace;

/// Why the name is asked for: it decides the dialog's words, and whether the
/// log can be thrown away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Rename… on a log.
    Rename,
    /// A recording just stopped.
    Stopped,
}

/// Delete the log that was just recorded, once the user is sure.
fn discard(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    log: PathBuf,
    error: Entity<Option<String>>,
    window: &mut Window,
    cx: &mut App,
) {
    let answer = window.prompt(
        PromptLevel::Warning,
        "Discard this log?",
        Some("It is deleted for good: it doesn't go to the Trash."),
        &["Discard", "Cancel"],
        cx,
    );
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        if answer.await != Ok(0) {
            return;
        }
        let path = log.clone();
        let done = backend.run(move |b| async move { b.discard_log(path).await });
        let result = done.await.and_then(|r| r.map_err(String::from));
        let _ = handle.update(cx, |_, window, cx| match result {
            Ok(()) => {
                window.close_dialog(cx);
                let _ = workspace.update(cx, |w, cx| w.log_discarded(&log, cx));
            }
            Err(e) => {
                error.update(cx, |error, _| *error = Some(e));
                window.refresh();
            }
        });
    })
    .detach();
}

/// Ask for a new name for the log at `path`, then rename it.
pub fn ask(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    path: PathBuf,
    asked: Asked,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = window.window_handle();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Track day, 3rd gear pulls")
            .default_value(stem)
    });
    name.update(cx, |input, cx| input.focus(window, cx));
    // The old name selected, so typing replaces it.
    window.defer(cx, |window, cx| {
        window.dispatch_action(Box::new(SelectAll), cx)
    });
    let error: Entity<Option<String>> = cx.new(|_| None);
    let log = path.clone();
    let save = {
        let (name, error) = (name.clone(), error.clone());
        let (backend, workspace) = (backend.clone(), workspace.clone());
        move |window: &mut Window, cx: &mut App| {
            let text = name.read(cx).value().to_string();
            let from = path.clone();
            let done = backend.run({
                let from = from.clone();
                move |b| async move { b.rename_log(from, text).await }
            });
            let (workspace, error) = (workspace.clone(), error.clone());
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                let result = done.await.and_then(|r| r.map_err(String::from));
                let _ = handle.update(cx, |_, window, cx| match result {
                    Ok(to) => {
                        window.close_dialog(cx);
                        if to != from {
                            let _ = workspace.update(cx, |w, cx| w.log_renamed(&from, &to, cx));
                        }
                    }
                    Err(e) => {
                        error.update(cx, |error, _| *error = Some(e));
                        window.refresh();
                    }
                });
            })
            .detach();
        }
    };
    let save = Rc::new(save);
    let discard = Rc::new({
        let (log, error) = (log, error.clone());
        move |window: &mut Window, cx: &mut App| {
            discard(
                backend.clone(),
                workspace.clone(),
                log.clone(),
                error.clone(),
                window,
                cx,
            )
        }
    });
    let on_enter = save.clone();
    cx.subscribe(&name, move |_, event: &InputEvent, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            let on_enter = on_enter.clone();
            let _ = handle.update(cx, move |_, window, cx| on_enter(window, cx));
        }
    })
    .detach();
    let stopped = asked == Asked::Stopped;
    let (title, yes) = if stopped {
        ("Save This Log?", "Save")
    } else {
        ("Rename Log", "Rename")
    };
    // Closing the dialog throws nothing away.
    let detail = stopped.then_some(
        "It is kept under its date and time if you close this. Settings › Data logging can stop \
         asking.",
    );
    window.open_dialog(cx, move |dialog, window, cx| {
        let lt = Lt::get(cx).clone();
        let focused = name.read(cx).focus_handle(cx).is_focused(window);
        let failed = error.read(cx).clone();
        let (save, discard) = (save.clone(), discard.clone());
        let no = if stopped {
            tool_button("log-rename-discard", icon::DELETE, "Discard…")
                .on_click(move |_, window, cx| discard(window, cx))
        } else {
            button("log-rename-cancel", "Cancel").on_click(|_, window, cx| window.close_dialog(cx))
        };
        dialog
            .w(px(440.))
            .title(title)
            .child(
                v_flex()
                    .gap(px(10.))
                    .child(text_field(&name, focused, &lt))
                    .children(failed.map(|e| {
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(lt.colors.danger)
                            .child(e)
                    }))
                    .children(detail.map(|d| {
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.faint)
                            .child(d)
                    })),
            )
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(no)
                    .child(
                        primary_button("log-rename-save", yes)
                            .on_click(move |_, window, cx| save(window, cx)),
                    ),
            )
    });
}
