//! Renaming a log: from its row on the Log page, its name above the
//! timeline, or when a recording stops (Settings › Data logging, "Name
//! each log when it stops"). The backend renames the file and its CSV copy;
//! the workspace tells the Log tabs where it went.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, SelectAll};
use gpui_kit::component::{h_flex, v_flex, WindowExt as _};
use gpui_kit::*;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, primary_button, text_field};
use crate::workspace::Workspace;

/// Why the name is asked for: the dialog's title and its Cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Rename… on a log.
    Rename,
    /// A recording just stopped.
    Stopped,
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
    let save = {
        let (name, error) = (name.clone(), error.clone());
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
    let on_enter = save.clone();
    cx.subscribe(&name, move |_, event: &InputEvent, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            let on_enter = on_enter.clone();
            let _ = handle.update(cx, move |_, window, cx| on_enter(window, cx));
        }
    })
    .detach();
    let (title, detail, keep) = match asked {
        Asked::Rename => ("Rename Log", None, "Cancel"),
        Asked::Stopped => (
            "Name This Log",
            Some("Settings › Data logging can stop asking."),
            "Keep Date and Time",
        ),
    };
    window.open_dialog(cx, move |dialog, window, cx| {
        let lt = Lt::get(cx).clone();
        let focused = name.read(cx).focus_handle(cx).is_focused(window);
        let failed = error.read(cx).clone();
        let s2 = save.clone();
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
                    .child(
                        button("log-rename-cancel", keep)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button("log-rename-save", "Rename")
                            .on_click(move |_, window, cx| s2(window, cx)),
                    ),
            )
    });
}
