//! The user manual's tab (Help › User Manual): the pages in `docs/src`
//! (an mdBook, read into the binary), as the "Manual"
//! board has it. The contents on the left (mdBook's `SUMMARY.md`, grouped
//! by its parts; resizes, hides, searches every page), the page in the
//! middle (Markdown, cut at its `##` headings so a link with `#anchor`
//! scrolls there), "On this page" and Open in browser on the right; Back,
//! Home, Previous / Next. Links to other pages open them here, web links
//! in the browser.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::base::text::{TextView, TextViewStyle};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::hotkeys;
use libretune_core::manual::{
    neighbours, page_order, page_sections, parse_summary, resolve_file, resolve_link,
    search_manual, section_of, ManualGroup, ManualHit, ManualLink, ManualSection,
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::keys;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, icon_path_button, search_field, side_edge, SideColumn, SideDrag, SideFold,
};

/// The manual's files.
#[derive(RustEmbed)]
#[folder = "../../docs/src/"]
struct ManualFiles;

/// The manual's pages on the web, for Open in browser.
const ONLINE: &str = "https://github.com/RallyPat/LibreTune/blob/main/docs/src";

/// Around the shortcuts in a page: in the file the ones the app comes with
/// (for reading it on the web), in the app the user's own.
const SHORTCUTS_HERE: (&str, &str) = ("<!-- shortcuts -->", "<!-- /shortcuts -->");

/// The first page (Home).
const HOME: &str = "introduction";

/// The contents column's width when the tab first opens.
const TOC_WIDTH: f32 = 260.0;

/// How the tab was left (`ViewState.manual`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedManual {
    pub page: String,
    /// The section at the top of the page.
    pub section: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub search: String,
    pub side: SideColumn,
}

impl Default for SavedManual {
    fn default() -> Self {
        Self {
            page: HOME.into(),
            section: 0,
            search: String::new(),
            side: SideColumn {
                width: TOC_WIDTH,
                ..SideColumn::default()
            },
        }
    }
}

fn read(path: &str) -> Option<String> {
    ManualFiles::get(path).map(|f| String::from_utf8_lossy(&f.data).into_owned())
}

/// The page at `path` (without `.md`), its shortcut list filled in.
fn read_page(path: &str, cx: &App) -> Option<String> {
    let md = read(&format!("{path}.md"))?;
    let table = || shortcuts_md(&keys::custom(cx), &[cx.platform_info().os]);
    Some(with_shortcuts(md, table))
}

/// `md` with `table` in place of its shortcuts, if it lists them.
fn with_shortcuts(md: String, table: impl Fn() -> String) -> String {
    let (open, close) = SHORTCUTS_HERE;
    match (md.split_once(open), md.split_once(close)) {
        (Some((before, _)), Some((_, after))) => format!("{before}{}{after}", table()),
        _ => md,
    }
}

/// The page's address on the web.
fn online(page: &str) -> String {
    format!("{ONLINE}/{page}.md")
}

/// Every shortcut with its keys now, a table a group, a column for each of
/// `systems`.
fn shortcuts_md(custom: &HashMap<String, String>, systems: &[OperatingSystem]) -> String {
    let mut md = String::new();
    let heads = match systems {
        [_] => "Keys".to_string(),
        many => many
            .iter()
            .map(|os| match os {
                OperatingSystem::Mac => "macOS",
                _ => "Windows and Linux",
            })
            .collect::<Vec<_>>()
            .join(" | "),
    };
    let rule = "------|".repeat(systems.len() + 1);
    for group in [
        hotkeys::Group::General,
        hotkeys::Group::View,
        hotkeys::Group::TabsAndPanes,
        hotkeys::Group::TableEditing,
    ] {
        md += &format!("## {}\n\n| {heads} | Does |\n|{rule}\n", group.label());
        for s in keys::in_group(group) {
            md.push('|');
            for os in systems {
                let shown: Vec<_> = hotkeys::keys(s, custom)
                    .iter()
                    .map(|k| {
                        keys::display(k, *os)
                            .replace('\\', "\\\\")
                            .replace('*', "\\*")
                    })
                    .collect();
                let shown = match shown.is_empty() {
                    true => "Not set".to_string(),
                    false => shown.join(" or "),
                };
                md += &format!(" {shown} |");
            }
            md += &format!(" {} |\n", s.label);
        }
        md.push('\n');
    }
    md
}

pub struct ManualView {
    groups: Vec<ManualGroup>,
    /// Page path → (its group's title, its own title).
    titles: HashMap<String, (Option<String>, String)>,
    page: String,
    sections: Vec<ManualSection>,
    /// Pages left by following links, for Back.
    back: Vec<(String, usize)>,
    scroll: ScrollHandle,
    /// Every page's (path, title, text), read at the first search.
    corpus: Option<Vec<(String, String, String)>>,
    hits: Vec<ManualHit>,
    search: Option<Entity<InputState>>,
    query: String,
    side: SideColumn,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    /// A jump was asked for: draw once more after it lands, for "On this
    /// page" to mark where it went.
    jumped: bool,
    _subs: Vec<Subscription>,
}

impl ManualView {
    pub fn new(saved: Option<SavedManual>, cx: &mut Context<Self>) -> Self {
        let saved = saved.unwrap_or_default();
        let groups = read("SUMMARY.md")
            .map(|s| parse_summary(&s))
            .unwrap_or_default();
        let mut titles = HashMap::new();
        for g in &groups {
            for e in &g.entries {
                titles
                    .entry(e.path.clone())
                    .or_insert((g.title.clone(), e.title.clone()));
            }
        }
        let mut view = Self {
            groups,
            titles,
            page: String::new(),
            sections: Vec::new(),
            back: Vec::new(),
            scroll: ScrollHandle::new(),
            corpus: None,
            hits: Vec::new(),
            search: None,
            query: saved.search.clone(),
            side: saved.side,
            side_drag: None,
            side_fold: SideFold::default(),
            jumped: true,
            _subs: Vec::new(),
        };
        // A page since taken out of the manual: start at Home.
        if view.titles.contains_key(&saved.page) {
            view.load(&saved.page, cx);
            view.scroll.scroll_to_top_of_item(saved.section);
        } else {
            view.load(HOME, cx);
        }
        if !view.query.is_empty() {
            view.find(cx);
        }
        view
    }

    pub fn saved_state(&self) -> SavedManual {
        SavedManual {
            page: self.page.clone(),
            section: self.scroll.top_item(),
            search: self.query.clone(),
            side: self.side,
        }
    }

    fn load(&mut self, page: &str, cx: &App) {
        self.page = page.to_string();
        self.sections = read_page(page, cx)
            .map(|md| page_sections(&md))
            .unwrap_or_default();
    }

    /// Open `page` at the heading `anchor`, remembering where we were.
    pub fn open(&mut self, page: &str, anchor: Option<&str>, cx: &mut Context<Self>) {
        if page != self.page {
            self.back.push((self.page.clone(), self.scroll.top_item()));
            self.load(page, cx);
        }
        let at = anchor
            .and_then(|a| section_of(&self.sections, a))
            .unwrap_or(0);
        self.scroll.scroll_to_top_of_item(at);
        self.jumped = true;
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some((page, at)) = self.back.pop() {
            self.load(&page, cx);
            self.scroll.scroll_to_top_of_item(at);
            self.jumped = true;
            cx.notify();
        }
    }

    fn follow(&mut self, href: &str, cx: &mut Context<Self>) {
        match resolve_link(&self.page, href) {
            Some(ManualLink::Page { path, anchor }) => self.open(&path, anchor.as_deref(), cx),
            Some(ManualLink::Web(url)) => cx.open_url(&url),
            None => {}
        }
    }

    fn find(&mut self, cx: &App) {
        let corpus = self.corpus.get_or_insert_with(|| {
            let order: Vec<(String, String)> = page_order(&self.groups)
                .iter()
                .map(|e| (e.path.clone(), e.title.clone()))
                .collect();
            order
                .into_iter()
                .filter_map(|(path, title)| read_page(&path, cx).map(|text| (path, title, text)))
                .collect()
        });
        self.hits = search_manual(corpus, &self.query, 40);
    }

    fn make_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            return;
        }
        let query = self.query.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search the manual")
                .default_value(query)
        });
        self._subs.push(
            cx.subscribe_in(&input, window, |this, input, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    this.query = input.read(cx).value().trim().to_string();
                    this.find(cx);
                    cx.notify();
                }
            }),
        );
        self.search = Some(input);
    }

    fn toggle_side(&mut self, cx: &mut Context<Self>) {
        crate::ui::fold_side(
            &mut self.side,
            &mut self.side_fold,
            |v: &mut Self| &mut v.side_fold,
            cx,
        );
    }

    fn contents(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let row = |id: (&'static str, usize), title: String, depth: usize, on: bool| {
            div()
                .id(id)
                .ml(px(depth as f32 * 14.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .text_size(lt.text(text::ROW))
                .truncate()
                .cursor_pointer()
                .when(on, |r| {
                    r.bg(colors.accent_tint)
                        .text_color(colors.accent)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |r| r.hover(|r| r.bg(colors.raised)))
                .child(title)
        };
        let mut list = v_flex().px(px(10.)).pb(px(14.));
        if !self.query.is_empty() {
            if self.hits.is_empty() {
                list = list.child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child("No page has that."),
                );
            }
            for (i, hit) in self.hits.iter().enumerate() {
                let path = hit.path.clone();
                list = list.child(
                    v_flex()
                        .id(("manual-hit", i))
                        .px(px(10.))
                        .py(px(7.))
                        .gap(px(2.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(hit.path == self.page, |r| r.bg(colors.accent_tint))
                        .hover(|r| r.bg(colors.raised))
                        .on_click(cx.listener(move |this, _, _, cx| this.open(&path, None, cx)))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child(hit.title.clone()),
                        )
                        .when(!hit.snippet.is_empty(), |r| {
                            r.child(
                                div()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .line_clamp(2)
                                    .child(hit.snippet.clone()),
                            )
                        }),
                );
            }
        } else {
            let mut n = 0;
            for g in &self.groups {
                if let Some(t) = &g.title {
                    list = list.child(
                        div()
                            .px(px(10.))
                            .pt(px(14.))
                            .pb(px(4.))
                            .text_size(lt.text(text::TINY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.faint)
                            .child(t.clone()),
                    );
                } else if n > 0 {
                    list = list.child(div().h(px(10.)));
                }
                for e in &g.entries {
                    let path = e.path.clone();
                    list = list.child(
                        row(
                            ("manual-toc", n),
                            e.title.clone(),
                            e.depth,
                            e.path == self.page,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.open(&path, None, cx))),
                    );
                    n += 1;
                }
            }
        }
        v_flex()
            .size_full()
            .bg(colors.panel)
            .border_r_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .p(px(10.))
                    .gap(px(4.))
                    .children(
                        self.search
                            .as_ref()
                            .map(|s| div().flex_1().child(search_field(s, lt))),
                    )
                    .child(
                        icon_path_button("manual-hide", icon::SIDEBAR_LEFT, "Hide the contents")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                    ),
            )
            .child(
                div()
                    .id("manual-toc-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(list),
            )
    }

    /// The theme's Markdown look with the manual's heading sizes and the
    /// links in the accent.
    fn markdown_style(lt: &Lt, cx: &App) -> TextViewStyle {
        let (h1, h2, h3) = (lt.text(26.0), lt.text(18.0), lt.text(text::TITLE));
        TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))
            .with_link(lt.colors.accent)
            .with_heading(move |level| {
                let mut s = StyleRefinement::default();
                s.text.font_size = Some(
                    match level {
                        1 => h1,
                        2 => h2,
                        _ => h3,
                    }
                    .into(),
                );
                s
            })
    }

    fn article(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let style = Self::markdown_style(lt, cx);
        let me = cx.entity().downgrade();
        let page = self.page.clone();
        let sections = self.sections.iter().enumerate().map(|(i, s)| {
            let me = me.clone();
            let at = page.clone();
            div()
                .max_w(px(760.))
                .when(s.heading.is_some(), |d| d.pt(px(18.)))
                .pb(px(4.))
                .child(
                    TextView::markdown(
                        SharedString::from(format!("manual-{}-{i}", self.page)),
                        s.markdown.clone(),
                    )
                    .style(style.clone())
                    .selectable(true)
                    .text_size(lt.text(text::BODY + 1.0))
                    .on_link_click(move |href, _, _, cx| {
                        let href = href.to_string();
                        let _ = me.update(cx, |this, cx| this.follow(&href, cx));
                    })
                    .image_source(move |uri| picture(&at, uri)),
                )
        });
        let (prev, next) = neighbours(&self.groups, &self.page);
        let step = |id: &'static str,
                    label: &'static str,
                    e: Option<&libretune_core::manual::ManualEntry>,
                    right: bool| {
            e.map(|e| {
                let path = e.path.clone();
                v_flex()
                    .id(id)
                    .flex_1()
                    .px(px(14.))
                    .py(px(10.))
                    .gap(px(2.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(colors.border)
                    .cursor_pointer()
                    .hover(|r| r.bg(colors.raised))
                    .when(right, |r| r.items_end())
                    .on_click(cx.listener(move |this, _, _, cx| this.open(&path, None, cx)))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.accent)
                            .child(e.title.clone()),
                    )
            })
        };
        let footer = h_flex()
            .max_w(px(760.))
            .mt(px(24.))
            .mb(px(40.))
            .gap(px(12.))
            .children(step("manual-prev", "Previous", prev, false))
            .when(prev.is_none(), |r| r.child(div().flex_1()))
            .children(step("manual-next", "Next", next, true))
            .when(next.is_none(), |r| r.child(div().flex_1()));
        let body = if self.sections.is_empty() {
            div()
                .max_w(px(760.))
                .py(px(40.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(lt.text(text::TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("This page isn't in the manual"),
                )
                .child(
                    div()
                        .text_size(lt.text(text::BODY))
                        .text_color(colors.muted)
                        .child(format!(
                            "“{}” wasn't found. Home has the contents.",
                            self.page
                        )),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .id("manual-article")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(48.))
            .pt(px(8.))
            .children(sections)
            .child(body)
            .child(footer)
    }

    fn on_this_page(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let top = self.scroll.top_item();
        let headings: Vec<_> = self
            .sections
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.heading.clone().map(|h| (i, h)))
            .collect();
        let current = headings
            .iter()
            .rev()
            .find(|(i, _)| *i <= top)
            .map(|(i, _)| *i);
        v_flex()
            .w(px(220.))
            .flex_shrink_0()
            .h_full()
            .pt(px(28.))
            .px(px(16.))
            .gap(px(7.))
            .when(!headings.is_empty(), |c| {
                c.child(
                    div()
                        .mb(px(2.))
                        .text_size(lt.text(text::TINY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.faint)
                        .child("ON THIS PAGE"),
                )
            })
            .children(headings.into_iter().map(|(i, h)| {
                let on = current == Some(i);
                div()
                    .id(("manual-on-page", i))
                    .text_size(lt.text(text::CONTROL))
                    .text_color(if on { colors.accent } else { colors.muted })
                    .cursor_pointer()
                    .hover(|r| r.text_color(colors.text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scroll.scroll_to_top_of_item(i);
                        this.jumped = true;
                        cx.notify();
                    }))
                    .child(h)
            }))
            .child(
                div().mt(px(14.)).child(
                    button("manual-online", "Open in browser")
                        .icon(Icon::empty().path(icon::EXTERNAL))
                        .on_click(cx.listener(|this, _, _, cx| cx.open_url(&online(&this.page)))),
                ),
            )
    }
}

/// Searching for the screenshots (`LIBRETUNE_DEBUG_OPEN=Manual?lambda`),
/// before the search field is made.
#[cfg(debug_assertions)]
impl ManualView {
    pub fn debug_search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_string();
        self.find(cx);
        cx.notify();
    }
}

/// A picture in the page at `page`, from the manual's files; one on the web
/// is left to the loader.
fn picture(page: &str, uri: &SharedUri) -> ImageSource {
    let Some(path) = resolve_file(page, uri) else {
        return ImageSource::from(uri.clone());
    };
    let format = match path.rsplit('.').next().map(|e| e.to_ascii_lowercase()) {
        Some(e) if e == "png" => Some(ImageFormat::Png),
        Some(e) if e == "jpg" || e == "jpeg" => Some(ImageFormat::Jpeg),
        Some(e) if e == "gif" => Some(ImageFormat::Gif),
        Some(e) if e == "svg" => Some(ImageFormat::Svg),
        Some(e) if e == "webp" => Some(ImageFormat::Webp),
        _ => None,
    };
    match (format, ManualFiles::get(&path)) {
        (Some(format), Some(file)) => {
            ImageSource::Image(Arc::new(Image::from_bytes(format, file.data.into_owned())))
        }
        _ => ImageSource::Resource(Resource::Embedded(format!("manual/{path}").into())),
    }
}

impl Render for ManualView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_search(window, cx);
        if std::mem::take(&mut self.jumped) {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let (group, title) = self
            .titles
            .get(&self.page)
            .cloned()
            .unwrap_or((None, self.page.clone()));
        let crumb = match group {
            Some(g) => format!("{g} › {title}"),
            None => title,
        };
        let bar = h_flex()
            .h(px(44.))
            .flex_shrink_0()
            .px(px(40.))
            .gap(px(4.))
            .when(!self.side.open, |b| {
                b.child(
                    icon_path_button("manual-show", icon::SIDEBAR_LEFT, "Show the contents")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                )
            })
            .child(
                icon_path_button("manual-back", icon::BACK, "Back")
                    .when(self.back.is_empty(), |b| b.disabled(true))
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(
                icon_path_button("manual-home", icon::HOME, "Home").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.open(HOME, None, cx);
                    },
                )),
            )
            .child(
                div()
                    .ml(px(8.))
                    .truncate()
                    .text_size(lt.text(text::CAPTION))
                    .text_color(colors.faint)
                    .child(crumb),
            );
        let center = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.article(&lt, cx)));
        let side = self.side_fold.drawn(&self.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.side.width))
                .h_full()
                .flex_shrink_0()
                .child(div().absolute().inset_0().child(self.contents(&lt, cx)))
                .child(
                    side_edge(
                        "manual-side-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.side.width = TOC_WIDTH;
                                cx.notify();
                            });
                        },
                    )
                    .right(px(-2.)),
                );
            self.side_fold
                .wrap_left("manual-side-reveal", self.side.width, column)
        });
        div()
            .id("manual-page")
            .relative()
            .size_full()
            .bg(colors.bg)
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.side.width = drag.width_at_left(e.position.x);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.side_drag = None;
                            cx.notify();
                        }),
                    )
            })
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .children(side)
                    .child(center)
                    .child(self.on_this_page(&lt, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use gpui_kit::OperatingSystem;
    use libretune_core::hotkeys::SHORTCUTS;
    use libretune_core::manual::{
        page_order, page_sections, parse_summary, resolve_file, resolve_link, section_of,
        ManualLink,
    };

    use super::{
        online, read, shortcuts_md, with_shortcuts, ManualFiles, SavedManual, HOME, SHORTCUTS_HERE,
    };
    use crate::settings_model::Section;

    /// Every page in the contents: its path and text.
    fn pages() -> Vec<(String, String)> {
        let groups = parse_summary(&read("SUMMARY.md").expect("SUMMARY.md"));
        page_order(&groups)
            .iter()
            .map(|e| {
                let text = read(&format!("{}.md", e.path));
                (
                    e.path.clone(),
                    text.unwrap_or_else(|| panic!("no page {}", e.path)),
                )
            })
            .collect()
    }

    /// What stands between `open` and `close`, everywhere in `text`.
    fn between<'a>(text: &'a str, open: &str, close: &str) -> Vec<&'a str> {
        text.split(open)
            .skip(1)
            .filter_map(|rest| rest.split(close).next())
            .collect()
    }

    #[test]
    fn the_contents_and_the_files_agree() {
        let pages = pages();
        assert!(pages.len() > 30, "{}", pages.len());
        assert_eq!(pages[0].0, HOME);
        for file in ManualFiles::iter().filter(|f| f.ends_with(".md") && f != "SUMMARY.md") {
            let path = file.trim_end_matches(".md");
            assert!(
                pages.iter().any(|(p, _)| p == path),
                "{file} isn't in the contents"
            );
        }
    }

    #[test]
    fn every_link_and_picture_leads_somewhere() {
        for (page, text) in pages() {
            for href in between(&text, "](", ")") {
                if href.ends_with(".png") {
                    let file = resolve_file(&page, href).unwrap_or_default();
                    assert!(ManualFiles::get(&file).is_some(), "{page}: {href}");
                    continue;
                }
                match resolve_link(&page, href) {
                    Some(ManualLink::Web(_)) => {}
                    Some(ManualLink::Page { path, anchor }) => {
                        let target = read(&format!("{path}.md"));
                        let target = target.unwrap_or_else(|| panic!("{page}: {href}"));
                        if let Some(a) = anchor {
                            assert!(
                                section_of(&page_sections(&target), &a).is_some(),
                                "{page}: {href}"
                            );
                        }
                    }
                    None => panic!("{page}: {href}"),
                }
            }
        }
    }

    /// `**File › New Project…**` has to be in the File menu, and
    /// `**Settings › Units**` a section of the settings.
    #[test]
    fn the_menus_named_are_the_apps() {
        let menus = crate::i18n::english_menus();
        let mut seen = 0;
        for (page, text) in pages() {
            for bold in text.split("**").skip(1).step_by(2) {
                let Some((menu, item)) = bold.split_once(" › ") else {
                    continue;
                };
                if menu == "⋯" {
                    continue;
                }
                seen += 1;
                let known = if menu == "Settings" {
                    Section::ALL.iter().any(|s| s.label() == item)
                } else {
                    menus.iter().any(|(m, i)| m == menu && i == item)
                };
                assert!(known, "{page}: {bold}");
            }
        }
        assert!(seen > 40, "{seen}");
    }

    #[test]
    fn the_shortcuts_page_lists_every_shortcut_with_its_keys_now() {
        let page = read("reference/shortcuts.md").unwrap();
        let custom = HashMap::from([("app.burn".to_string(), "f9".to_string())]);
        let md = with_shortcuts(page, || shortcuts_md(&custom, &[OperatingSystem::Linux]));
        assert!(!md.contains("macOS |"), "the file's own table is replaced");
        assert!(md.contains("## In every table and curve"), "the rest stays");
        for s in SHORTCUTS {
            assert!(md.contains(&format!("| {} |", s.label)), "{}", s.label);
        }
        assert!(md.contains("| F9 | Burn to ECU |"), "{md}");
    }

    /// The page as read on the web has the keys the app comes with. They
    /// differ a little by system, so each system's tests check its column.
    #[test]
    fn the_shortcuts_page_on_the_web_is_up_to_date() {
        let page = read("reference/shortcuts.md").unwrap();
        let written = between(&page, SHORTCUTS_HERE.0, SHORTCUTS_HERE.1)[0].trim();
        let systems = [OperatingSystem::Linux, OperatingSystem::Mac];
        let now = shortcuts_md(&HashMap::new(), &systems);
        let column = if cfg!(target_os = "macos") { 2 } else { 1 };
        let cells = |md: &str| -> Vec<(String, String)> {
            let rows = md.trim().lines().map(|l| {
                let cells: Vec<_> = l.split(" |").map(|c| c.trim_matches(['|', ' '])).collect();
                match cells.len() {
                    0..=3 => (l.to_string(), String::new()),
                    _ => (cells[column - 1].to_string(), cells[2].to_string()),
                }
            });
            rows.collect()
        };
        assert!(
            cells(written) == cells(&now),
            "put this in docs/src/reference/shortcuts.md, keeping the other system's column:\n{now}"
        );
    }

    #[test]
    fn a_page_has_an_address_on_the_web() {
        assert_eq!(
            online("tuning/tables"),
            "https://github.com/RallyPat/LibreTune/blob/main/docs/src/tuning/tables.md"
        );
    }

    #[test]
    fn the_tab_keeps_its_page_and_place() {
        let saved = SavedManual {
            page: "autotune/autotune".into(),
            section: 3,
            search: "lambda".into(),
            ..Default::default()
        };
        let back: SavedManual =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
    }
}
