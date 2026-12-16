//! Window chrome: the title bar's buttons and separators (canvas sizes,
//! 28 px; pages use [`super::button()`]).

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::look::Lt;
use crate::theme::text;

/// A title-bar button (`.bt button`): 28 px, icon and optional label.
/// Disabled ones are dimmed and ignore the pointer. Add `.on_click` to use it.
pub fn bar_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: Option<&'static str>,
    tooltip: impl Into<SharedString>,
    enabled: bool,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    h_flex()
        .id(id)
        .flex_shrink_0()
        .h(px(28.))
        .px(px(if label.is_some() { 10. } else { 7. }))
        .gap(px(6.))
        .rounded(px(6.))
        .text_size(lt.text(text::CONTROL))
        .text_color(colors.text)
        .child(
            Icon::empty()
                .path(icon)
                .size(px(15.))
                .text_color(colors.muted),
        )
        .children(label)
        .tooltip({
            let tooltip = tooltip.into();
            move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)
        })
        .when(enabled, |b| {
            b.cursor_pointer().hover(|s| s.bg(colors.raised))
        })
        .when(!enabled, |b| b.opacity(0.45))
}

/// The thin vertical rule between title-bar button groups.
pub fn bar_separator(lt: &Lt) -> impl IntoElement {
    div()
        .w(px(1.))
        .h(px(18.))
        .mx(px(4.))
        .flex_shrink_0()
        .bg(lt.colors.border)
}
