//! Buttons on pages (`.btn.page`), built on gpui-kit's `Button`.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, IconName, Selectable as _};
use gpui_kit::*;

use crate::look::Lt;

/// A page button (`.btn.page`, 32 px): what pages use. Keep gpui-kit's
/// `.small()` (24 px, `.btn.sm`) for chrome strips only (the tab strip).
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).outline().label(label)
}

/// A page button with a leading icon by asset path (`.btn.page` with an
/// `.ico` before the label): tool rows such as the table toolbar.
pub fn tool_button(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .outline()
        .icon(Icon::empty().path(icon_path))
        .label(label)
}

/// An outlined button that stays in while `on` (`.btn.on`), e.g. Follow.
/// gpui-kit fills it from the border colour, too heavy where a theme's
/// borders are strong: there it takes the accent's tint.
pub fn held_button(button: Button, on: bool, lt: &Lt) -> Button {
    let button = button.selected(on);
    if on && lt.colors.strong_borders {
        button.bg(lt.colors.accent_tint)
    } else {
        button
    }
}

/// The page's main action (`.btn.primary.page`, 32 px): filled with the
/// accent. One per place at most.
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).primary().label(label)
}

/// An icon-only page button (`.btn.ghost.icon.page`, 32 px square), with a
/// tooltip.
/// An icon button with an icon by asset path (`assets::icon`).
pub fn icon_path_button(
    id: impl Into<ElementId>,
    path: &'static str,
    tooltip: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .icon(Icon::empty().path(path))
        .tooltip(tooltip)
}

pub fn icon_button(id: impl Into<ElementId>, icon: IconName, tooltip: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .icon(Icon::new(icon))
        .tooltip(tooltip)
}

/// A large action on a start page (`.tile`): an icon in an accent tint, a
/// title and a one-line hint, in a 220 px-wide panel that lifts on hover.
/// Rows of them wrap. Greyed out and inert when `enabled` is false.
pub fn tile(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    enabled: bool,
    lt: &crate::look::Lt,
) -> Stateful<Div> {
    tile_card(id, icon_path, title, hint, enabled, !enabled, lt)
}

/// A [`tile`] that isn't one button (`.tile.static`): full strength but
/// without the hover lift when `clickable` is false, so it can hold a
/// button of its own ("Connect…" under a Start that can't start yet).
/// `dim` greys it out.
pub fn tile_card(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    clickable: bool,
    dim: bool,
    lt: &crate::look::Lt,
) -> Stateful<Div> {
    use crate::theme::text;
    use gpui_kit::component::v_flex;
    use gpui_kit::prelude::FluentBuilder as _;
    let colors = lt.colors;
    v_flex()
        .id(id)
        .flex_basis(px(220.))
        .flex_grow(1.)
        .flex_shrink(1.)
        .min_w_0()
        .gap(px(10.))
        .p(px(16.))
        .rounded(px(10.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.panel)
        .when(clickable, |t| {
            t.cursor_pointer()
                .hover(|s| s.border_color(colors.border_strong).bg(colors.raised))
        })
        .when(dim, |t| t.opacity(0.5))
        .child(
            div()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(colors.accent_tint)
                .child(
                    Icon::empty()
                        .path(icon_path)
                        .size(px(16.))
                        .text_color(colors.accent),
                ),
        )
        .child(
            v_flex()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .line_height(relative(1.4))
                        .child(hint.into()),
                ),
        )
}
