//! The welcome screen, shown with no project open: start a project, open
//! one, or try the demo ECU, and the projects worked on lately.
//!
//! It takes the place of the sidebar and the panes (as Settings does) and
//! says what was picked through [`WelcomeEvent`]; the workspace opens it.

use chrono::{DateTime, Utc};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::project_listing::ProjectInfoResponse;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, group_heading, note, page_heading, section_box, tile};

/// How many projects the list shows.
const RECENT: usize = 8;

/// What the user picked on the welcome screen.
#[derive(Debug, Clone, PartialEq)]
pub enum WelcomeEvent {
    /// Open the project in this folder.
    Open(String),
    NewProject,
    /// Pick a project folder from anywhere.
    OpenFolder,
    /// A project folder from the registered TS app.
    ImportTs,
    Demo,
}

impl EventEmitter<WelcomeEvent> for WelcomeView {}

pub struct WelcomeView {
    backend: BackendHandle,
    /// Newest first; `None` until listed.
    projects: Option<Vec<ProjectInfoResponse>>,
    /// The project whose Delete was pressed once: the second press deletes.
    confirm_delete: Option<String>,
    problem: Option<String>,
    /// A project is being opened: the tiles and rows wait.
    busy: bool,
}

impl WelcomeView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            backend,
            projects: None,
            confirm_delete: None,
            problem: None,
            busy: false,
        };
        this.refresh(cx);
        this
    }

    /// List the projects again (after one is made, deleted or closed).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let listed = self.backend.run(|b| async move { b.list_projects().await });
        cx.spawn(async move |this, cx| {
            let result = listed.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(projects) => {
                        this.projects = Some(projects);
                        this.problem = None;
                    }
                    Err(e) => {
                        this.projects = Some(Vec::new());
                        this.problem = Some(format!("Couldn't list the projects: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opening something: the screen stops taking clicks until it's done.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    fn pick(&mut self, event: WelcomeEvent, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.confirm_delete = None;
        cx.emit(event);
    }

    fn delete(&mut self, name: String, cx: &mut Context<Self>) {
        if self.confirm_delete.as_deref() != Some(name.as_str()) {
            self.confirm_delete = Some(name);
            cx.notify();
            return;
        }
        self.confirm_delete = None;
        let deleted = self
            .backend
            .run(move |b| async move { b.delete_project(name).await });
        cx.spawn(async move |this, cx| {
            let result = deleted.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.problem = Some(format!("Couldn't delete the project: {e}"));
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn project_row(
        &self,
        index: usize,
        p: &ProjectInfoResponse,
        now: DateTime<Utc>,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = lt.colors;
        let confirming = self.confirm_delete.as_deref() == Some(p.name.as_str());
        let path = p.path.clone();
        let name = p.name.clone();
        let row = h_flex()
            .id(("welcome-project", index))
            .group("welcome-row")
            .w_full()
            .min_h(px(52.))
            .px(px(16.))
            .gap(px(12.))
            .when(index > 0, |r| r.border_t_1().border_color(colors.border))
            .when(!confirming, |r| {
                r.cursor_pointer()
                    .hover(|s| s.bg(colors.raised))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick(WelcomeEvent::Open(path.clone()), cx)
                    }))
            })
            .child(
                Icon::empty()
                    .path(icon::FOLDER)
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
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::TINY))
                            .text_color(colors.muted)
                            .truncate()
                            .child(p.signature.clone()),
                    ),
            );
        if confirming {
            let keep = name.clone();
            return row
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.danger)
                        .child("Delete it and all its files?"),
                )
                .child(
                    button(("welcome-keep", index), "Cancel").on_click(cx.listener(
                        move |this, _, _, cx| {
                            if this.confirm_delete.as_deref() == Some(keep.as_str()) {
                                this.confirm_delete = None;
                                cx.notify();
                            }
                        },
                    )),
                )
                .child(
                    gpui_kit::component::button::Button::new(("welcome-delete-yes", index))
                        .danger()
                        .label("Delete")
                        .on_click(cx.listener(move |this, _, _, cx| this.delete(name.clone(), cx))),
                )
                .into_any_element();
        }
        row.child(
            div()
                .flex_shrink_0()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.faint)
                .child(ago(&p.modified, now)),
        )
        .child(
            div()
                .invisible()
                .group_hover("welcome-row", |s| s.visible())
                .child(
                    crate::ui::icon_path_button(
                        ("welcome-delete", index),
                        icon::DELETE,
                        "Delete project",
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.delete(name.clone(), cx)
                    })),
                ),
        )
        .into_any_element()
    }
}

impl Render for WelcomeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let now = Utc::now();
        let busy = self.busy;
        let tiles = [
            (
                "welcome-new",
                icon::NEW_PROJECT,
                "New Project",
                "Connect the ECU, or start without one.",
                WelcomeEvent::NewProject,
            ),
            (
                "welcome-open",
                icon::OPEN,
                "Open Project…",
                "A project folder from anywhere.",
                WelcomeEvent::OpenFolder,
            ),
            (
                "welcome-import",
                icon::IMPORT,
                "Import TS Project…",
                "Bring over a project from the TS app.",
                WelcomeEvent::ImportTs,
            ),
            (
                "welcome-demo",
                icon::DEMO,
                "Demo ECU",
                "A simulated engine to try things on.",
                WelcomeEvent::Demo,
            ),
        ];
        let projects: Vec<ProjectInfoResponse> = self
            .projects
            .iter()
            .flatten()
            .take(RECENT)
            .cloned()
            .collect();
        let count = self.projects.as_ref().map(Vec::len);
        let list = match &self.projects {
            None => None,
            Some(all) if all.is_empty() => Some(
                note(
                    "No projects yet. Start one with New Project, or try the demo ECU first.",
                    &lt,
                )
                .into_any_element(),
            ),
            Some(_) => Some(
                section_box(&lt)
                    .children(
                        projects
                            .iter()
                            .enumerate()
                            .map(|(i, p)| self.project_row(i, p, now, &lt, cx)),
                    )
                    .into_any_element(),
            ),
        };
        div()
            .id("welcome")
            .size_full()
            .overflow_y_scrollbar()
            .bg(lt.colors.bg)
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(760.))
                    .mx_auto()
                    .px(px(32.))
                    .pt(px(56.))
                    .pb(px(40.))
                    .gap(px(28.))
                    .child(page_heading(
                        "Welcome to LibreTune",
                        "Open a project, start a new one, or try the demo ECU.",
                        &lt,
                    ))
                    .child({
                        // Two by two, so none is left alone on a row.
                        let mut tiles = tiles.into_iter().map(|(id, path, title, hint, event)| {
                            tile(id, path, title, hint, !busy, &lt).on_click(
                                cx.listener(move |this, _, _, cx| this.pick(event.clone(), cx)),
                            )
                        });
                        let mut rows = v_flex().w_full().gap(px(12.));
                        while let Some(first) = tiles.next() {
                            rows = rows.child(
                                h_flex()
                                    .w_full()
                                    .items_stretch()
                                    .gap(px(12.))
                                    .child(first)
                                    .children(tiles.next()),
                            );
                        }
                        rows
                    })
                    .children(self.problem.clone().map(|p| {
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.danger)
                            .child(p)
                    }))
                    .child(
                        v_flex()
                            .gap(px(12.))
                            .child(group_heading("Recent Projects", count, &lt))
                            .children(list),
                    ),
            )
    }
}

/// When a project was last changed, as a person would say it: "just now",
/// "5 minutes ago", "yesterday", "3 days ago", then the date.
pub fn ago(modified: &str, now: DateTime<Utc>) -> String {
    let Ok(then) = DateTime::parse_from_rfc3339(modified) else {
        return String::new();
    };
    let then = then.with_timezone(&Utc);
    let secs = (now - then).num_seconds().max(0);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    match secs {
        0..60 => "just now".into(),
        60..3600 => plural(secs / 60, "minute"),
        3600..86_400 => plural(secs / 3600, "hour"),
        86_400..172_800 => "yesterday".into(),
        _ if secs < 7 * 86_400 => plural(secs / 86_400, "day"),
        _ => then.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::ago;
    use chrono::{DateTime, Utc};

    #[test]
    fn times_read_as_a_person_would_say_them() {
        let now: DateTime<Utc> = "2026-12-12T12:00:00Z".parse().unwrap();
        let at = |t: &str| ago(t, now);
        assert_eq!(at("2026-12-12T11:59:30Z"), "just now");
        assert_eq!(at("2026-12-12T11:59:00Z"), "1 minute ago");
        assert_eq!(at("2026-12-12T11:15:00+00:00"), "45 minutes ago");
        assert_eq!(at("2026-12-12T09:00:00Z"), "3 hours ago");
        assert_eq!(at("2026-12-11T10:00:00Z"), "yesterday");
        assert_eq!(at("2026-12-08T12:00:00Z"), "4 days ago");
        assert_eq!(at("2026-03-01T12:00:00Z"), "1 Mar 2026");
        // A clock that's ahead, or a date that won't parse.
        assert_eq!(at("2026-12-12T13:00:00Z"), "just now");
        assert_eq!(at("not a date"), "");
    }
}
