//! File › Import TS Project… and its welcome tile: a project folder from
//! the registered TS app (one with `projectCfg/project.properties`) becomes
//! a LibreTune project. The folder is picked first, then what it holds is
//! shown before anything is copied; the original is left as it was.

use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::*;
use libretune_backend::ts_import::TsImportPreview;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, divided, note, primary_button, section_box};
use crate::workspace::{Opening, Workspace};

/// What the folder holds, one line per thing, as the preview lists it.
pub fn facts(p: &TsImportPreview) -> Vec<(&'static str, String)> {
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    vec![
        ("Project", p.project_name.clone()),
        (
            "Definition",
            p.ini_file.clone().unwrap_or_else(|| "Not named".into()),
        ),
        (
            "Tune",
            if p.has_tune {
                "CurrentTune.msq".into()
            } else {
                "None: the project starts from the definition's defaults".into()
            },
        ),
        (
            "Restore points",
            match p.restore_point_count {
                0 => "None".into(),
                n => plural(n, "restore point", "restore points"),
            },
        ),
        (
            "PC variables",
            if p.has_pc_variables { "Yes" } else { "None" }.into(),
        ),
        (
            "Connection",
            match (&p.connection_port, p.connection_baud) {
                (Some(port), Some(baud)) => format!("{port} at {baud} baud"),
                (Some(port), None) => port.clone(),
                (None, Some(baud)) => format!("{baud} baud"),
                (None, None) => "Not set".into(),
            },
        ),
    ]
}

/// Pick a folder, then show what it holds.
pub fn start(backend: BackendHandle, workspace: WeakEntity<Workspace>, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Import".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await {
            if let Some(path) = paths.into_iter().next() {
                cx.update(|cx| preview(backend, workspace, path.display().to_string(), cx));
            }
        }
    })
    .detach();
}

/// Show what `folder` holds, with Import.
pub fn preview(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    folder: String,
    cx: &mut App,
) {
    let path = folder.clone();
    let read = backend.run(move |b| async move { b.preview_tunerstudio_import(path).await });
    cx.spawn(async move |cx| {
        let result = read.await.and_then(|r| r.map_err(String::from));
        cx.update(|cx| {
            let Some(handle) = workspace
                .upgrade()
                .map(|w| w.read(cx).window_handle())
            else {
                return;
            };
            let _ = handle.update(cx, |_, window, cx| match result {
                Ok(p) => show(backend, workspace, folder, p, window, cx),
                Err(e) => crate::notify::toast(
                    handle,
                    crate::notify::Kind::Error,
                    if e.contains("project.properties") {
                        "That folder isn't a TS project: there's no projectCfg/project.properties in it."
                            .to_string()
                    } else {
                        format!("Couldn't read the project: {e}")
                    },
                    cx,
                ),
            });
        });
    })
    .detach();
}

/// Where the dialog is: reading, or what went wrong.
struct State {
    importing: bool,
    problem: Option<String>,
}

fn show(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    folder: String,
    preview: TsImportPreview,
    window: &mut Window,
    cx: &mut App,
) {
    let state = cx.new(|_| State {
        importing: false,
        problem: None,
    });
    let facts = facts(&preview);
    let name = preview.project_name.clone();
    let handle = window.window_handle();
    // LIBRETUNE_DEBUG_IMPORT_TS_GO=1: press Import as soon as it shows.
    if cfg!(debug_assertions) && std::env::var_os("LIBRETUNE_DEBUG_IMPORT_TS_GO").is_some() {
        let (st, b, w, f, n) = (
            state.clone(),
            backend.clone(),
            workspace.clone(),
            folder.clone(),
            name.clone(),
        );
        cx.defer(move |cx| import(st, b, w, f, n, handle, cx));
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let (importing, problem) = {
            let s = state.read(cx);
            (s.importing, s.problem.clone())
        };
        let (st, backend, workspace, folder, name) = (
            state.clone(),
            backend.clone(),
            workspace.clone(),
            folder.clone(),
            name.clone(),
        );
        dialog
            .w(px(600.))
            .title("Import TS Project")
            .child(
                v_flex()
                    .gap(px(12.))
                    .child(note(
                        "Copied into a new LibreTune project: the definition, the tune, its \
                         restore points and PC variables, and the connection. The folder \
                         itself is left as it was.",
                        &lt,
                    ))
                    .child(section_box(&lt).children(facts.iter().enumerate().map(
                        |(i, (label, value))| {
                            let row = h_flex()
                                .gap(px(12.))
                                .px(px(16.))
                                .py(px(10.))
                                .child(
                                    div()
                                        .w(px(140.))
                                        .flex_shrink_0()
                                        .text_color(colors.muted)
                                        .child(*label),
                                )
                                .child(div().flex_1().min_w_0().child(value.clone()));
                            divided(i, row, &lt)
                        },
                    )))
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .truncate()
                            .child(folder.clone()),
                    )
                    .children(problem.map(|p| {
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.danger)
                            .child(p)
                    })),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("ts-import-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button(
                            "ts-import-go",
                            if importing { "Importing…" } else { "Import" },
                        )
                        .disabled(importing)
                        .on_click(move |_, _, cx| {
                            import(
                                st.clone(),
                                backend.clone(),
                                workspace.clone(),
                                folder.clone(),
                                name.clone(),
                                handle,
                                cx,
                            )
                        }),
                    ),
            )
    });
}

fn import(
    state: Entity<State>,
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    folder: String,
    name: String,
    handle: AnyWindowHandle,
    cx: &mut App,
) {
    if state.read(cx).importing {
        return;
    }
    state.update(cx, |s, cx| {
        s.importing = true;
        s.problem = None;
        cx.notify();
    });
    let made = backend.run(move |b| async move {
        // A project replaces the demo.
        b.set_demo_mode(false).await?;
        b.import_tunerstudio_project(folder).await
    });
    cx.spawn(async move |cx| {
        let result = made.await.and_then(|r| r.map_err(String::from));
        cx.update(|cx| match result {
            Ok(info) => {
                let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                // Opened from its folder, so the next start reopens it.
                let _ = workspace.update(cx, |w, cx| w.open(Opening::Project(info.path), cx));
            }
            Err(e) => state.update(cx, |s, cx| {
                s.importing = false;
                s.problem = Some(if e.contains("already exists") {
                    format!(
                        "There's already a project called “{name}”. Rename or delete it \
                         first."
                    )
                } else {
                    e
                });
                cx.notify();
            }),
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::facts;
    use libretune_backend::ts_import::TsImportPreview;

    #[test]
    fn the_preview_says_what_comes_across() {
        let p = TsImportPreview {
            project_name: "Shop Car".into(),
            ini_file: Some("mainController.ini".into()),
            has_tune: true,
            restore_point_count: 1,
            has_pc_variables: false,
            connection_port: Some("/dev/ttyUSB0".into()),
            connection_baud: Some(115200),
        };
        let f = facts(&p);
        assert_eq!(f[0], ("Project", "Shop Car".to_string()));
        assert_eq!(f[3], ("Restore points", "1 restore point".to_string()));
        assert_eq!(f[4], ("PC variables", "None".to_string()));
        assert_eq!(
            f[5],
            ("Connection", "/dev/ttyUSB0 at 115200 baud".to_string())
        );
        let none = TsImportPreview {
            ini_file: None,
            has_tune: false,
            restore_point_count: 3,
            connection_port: None,
            connection_baud: None,
            ..p
        };
        let f = facts(&none);
        assert_eq!(f[1].1, "Not named");
        assert!(f[2].1.starts_with("None"));
        assert_eq!(f[3].1, "3 restore points");
        assert_eq!(f[5].1, "Not set");
    }
}
