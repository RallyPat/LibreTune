//! Page structure: headings, sections of rows, setting rows.

use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::look::Lt;
use crate::theme::text;

/// A toolbar above a table or curve: buttons 8 px apart, as tall with an
/// amount field open as with the buttons, so what's below stays put. On a
/// narrow pane they wrap to a second line, pushing it down rather than
/// hiding under it.
pub fn toolbar_row() -> Div {
    div()
        .min_h(px(34.))
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
}

/// A thin upright line between groups of toolbar buttons.
pub fn toolbar_divider(lt: &Lt) -> Div {
    div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(lt.colors.border)
}

/// A page's heading (`h1` 20 px) and one-line subtitle (12.5 px, muted).
pub fn page_heading(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    lt: &Lt,
) -> impl IntoElement {
    v_flex()
        .gap(px(4.))
        .child(
            div()
                .text_size(lt.text(text::DISPLAY))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.2))
                .child(title.into()),
        )
        .child(
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(lt.colors.muted)
                .child(subtitle.into()),
        )
}

/// A heading over a group of rows (`.group-h`, 15 px semibold), with an
/// optional count beside it in a fainter colour.
pub fn group_heading(
    title: impl Into<SharedString>,
    count: Option<usize>,
    lt: &Lt,
) -> impl IntoElement {
    h_flex()
        .gap(px(8.))
        .items_baseline()
        .child(
            div()
                .text_size(lt.text(text::TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(lt.colors.text)
                .child(title.into()),
        )
        .children(count.map(|c| {
            div()
                .text_size(lt.text(text::BODY))
                .text_color(lt.colors.faint)
                .child(c.to_string())
        }))
}

/// A bordered panel holding rows (`.sec`). Give rows after the first a
/// divider with [`divided`].
pub fn section_box(lt: &Lt) -> Div {
    v_flex()
        .w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(lt.colors.border)
        .bg(lt.colors.panel)
        .overflow_hidden()
}

/// A row inside a [`section_box`] (`.sec > .row`): rows after the first get
/// a divider.
pub fn divided(index: usize, row: impl IntoElement, lt: &Lt) -> Div {
    div()
        .when(index > 0, |d| d.border_t_1().border_color(lt.colors.border))
        .child(row)
}

/// A row in a list of things to open (`.lrow`): an icon, a name (`marks`,
/// byte ranges of it, in the accent: what a search matched) and, after it,
/// where the thing is, fainter. `selected` is the row Enter opens.
pub fn list_row(
    id: impl Into<ElementId>,
    icon_path: impl Into<SharedString>,
    title: impl Into<SharedString>,
    marks: Vec<std::ops::Range<usize>>,
    detail: impl Into<SharedString>,
    selected: bool,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    h_flex()
        .id(id)
        .w_full()
        .h(px(36.))
        .px(px(10.))
        .gap(px(10.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(lt.text(text::ROW))
        .when(selected, |r| r.bg(colors.raised))
        .hover(|s| s.bg(colors.raised))
        .child(
            Icon::empty()
                .path(icon_path.into())
                .size(px(15.))
                .flex_shrink_0()
                .text_color(colors.muted),
        )
        .child({
            let mark = HighlightStyle {
                color: Some(colors.accent),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            };
            div().flex_shrink_0().child(
                StyledText::new(title.into()).with_highlights(marks.into_iter().map(|r| (r, mark))),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(colors.faint)
                .child(detail.into()),
        )
}

/// A setting: its name and hint on the left, the control on the right, and
/// optionally something under both (theme previews, the palette). In a
/// narrow window the control wraps under the name instead of being clipped.
pub fn setting_row(
    lt: &Lt,
    title: &'static str,
    hint: &'static str,
    control: impl IntoElement,
    extra: Option<AnyElement>,
) -> impl IntoElement {
    let colors = lt.colors;
    v_flex()
        .w_full()
        .py(px(12.))
        .gap(px(12.))
        .border_b_1()
        .border_color(colors.border)
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .justify_between()
                .gap_x(px(24.))
                .gap_y(px(10.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(200.))
                        .gap(px(2.))
                        .child(div().text_size(lt.text(text::ROW)).child(title))
                        .when(!hint.is_empty(), |c| {
                            c.child(
                                div()
                                    .max_w(px(300.))
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .line_height(relative(1.4))
                                    .child(hint),
                            )
                        }),
                )
                .child(div().flex_shrink_0().child(control)),
        )
        .children(extra)
}

/// A section's title bar (`.sec > header`), 44 px, over its rows.
pub fn section_header(title: impl Into<SharedString>, lt: &Lt) -> impl IntoElement {
    h_flex()
        .w_full()
        .min_h(px(44.))
        .px(px(16.))
        .border_b_1()
        .border_color(lt.colors.border)
        .text_size(lt.text(text::ROW))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

/// A field row in a section (`.fr`): the label on the left, the control in
/// a 200 px column on the right, or just as wide as it is when `compact` (a
/// switch). Where the label's 180 px and the control don't both fit (a
/// narrow pane), the control wraps under the label. `dim` greys out a
/// disabled one (its control too).
pub fn field_row(
    label: impl IntoElement,
    control: impl IntoElement,
    compact: bool,
    dim: bool,
    lt: &Lt,
) -> Div {
    let colors = lt.colors;
    h_flex()
        .w_full()
        .min_h(px(40.))
        .px(px(16.))
        .py(px(2.))
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(px(4.))
        .text_size(lt.text(text::ROW))
        .text_color(if dim { colors.faint } else { colors.text })
        .child(
            div()
                .flex_grow(1.)
                .flex_shrink(1.)
                .flex_basis(px(180.))
                .min_w(px(96.))
                .overflow_hidden()
                .child(label),
        )
        .child(
            div()
                .when(!compact, |c| {
                    c.flex_basis(px(200.)).flex_shrink(1.).min_w(px(120.))
                })
                .when(compact, |c| c.flex_shrink_0())
                .when(dim, |c| c.opacity(0.5))
                .child(control),
        )
}
