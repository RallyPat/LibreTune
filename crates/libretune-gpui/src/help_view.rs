//! An INI help topic in a tab: its text, and its web help when it has one.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::ini_dialogs::HelpPage;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, page_heading};

pub struct HelpView {
    /// Its scroll offset, kept with the app's state.
    scroll: crate::view_state::KeptScroll,
    backend: BackendHandle,
    target: String,
    label: String,
    page: Option<Result<HelpPage, String>>,
}

impl HelpView {
    pub fn new(
        backend: BackendHandle,
        target: String,
        label: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            scroll: Default::default(),
            backend,
            target,
            label,
            page: None,
        };
        view.load(cx);
        view
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        let read = self
            .backend
            .run(|b| async move { b.help_page(target).await.map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let page = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.page = Some(page);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for HelpView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scroll.apply(window);
        let lt = Lt::get(cx).clone();
        let (title, body): (String, AnyElement) = match &self.page {
            None => (self.label.clone(), div().into_any_element()),
            Some(Err(e)) => (
                self.label.clone(),
                div()
                    .text_color(lt.colors.muted)
                    .child(format!("Couldn't read this help topic: {e}"))
                    .into_any_element(),
            ),
            Some(Ok(page)) => {
                // Lines in paragraphs, an empty line between.
                let mut paragraphs: Vec<Vec<String>> = vec![Vec::new()];
                for line in &page.lines {
                    if line.is_empty() {
                        paragraphs.push(Vec::new());
                    } else if let Some(last) = paragraphs.last_mut() {
                        last.push(line.clone());
                    }
                }
                let url = page.web_url.clone();
                (
                    if page.title.trim().is_empty() {
                        self.label.clone()
                    } else {
                        page.title.clone()
                    },
                    v_flex()
                        .gap(px(14.))
                        .children(paragraphs.into_iter().filter(|p| !p.is_empty()).map(|p| {
                            v_flex()
                                .gap(px(2.))
                                .text_size(lt.text(text::BODY))
                                .line_height(relative(1.55))
                                .children(p)
                        }))
                        .when(page.lines.is_empty() && url.is_none(), |c| {
                            c.child(
                                div()
                                    .text_color(lt.colors.muted)
                                    .child("This topic has no text."),
                            )
                        })
                        .when_some(url, |c, url| {
                            c.child(
                                div().child(
                                    button("help-web", "Open Web Help")
                                        .on_click(move |_, _, cx| cx.open_url(&url)),
                                ),
                            )
                        })
                        .into_any_element(),
                )
            }
        };
        crate::view_state::scroll_y(
            "help-page",
            &self.scroll,
            // A wide pane centres the column; tables, curves and the
            // dashboard keep the full width.
            v_flex().w_full().items_center().child(
                v_flex()
                    .w_full()
                    .max_w(px(720.))
                    .gap(px(18.))
                    .pb(px(24.))
                    .child(page_heading(title, "Help from the ECU definition", &lt))
                    .child(body),
            ),
        )
        .size_full()
    }
}

impl HelpView {
    /// How it is now, to save (PLAN "The app reopens as it was left").
    pub fn view_state(&self) -> crate::view_state::ViewState {
        crate::view_state::ViewState {
            scroll: self.scroll.saved(),
            ..Default::default()
        }
    }

    /// Back to how it was left.
    pub fn restore_view(&mut self, state: crate::view_state::ViewState) {
        self.scroll.restore(state.scroll);
    }
}
