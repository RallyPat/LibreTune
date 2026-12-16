//! Rows for the floating menus (`.pop` / `.mi` in `lt.css`): the ⋯ menus,
//! right-click menus and pickers. The kit draws the menu itself (its
//! surface, the highlight, separators, keys, submenus); these are the rows
//! inside it, at the app's text size, since the kit's own rows follow the
//! window's rem, which is small here.
//!
//! A row is a label with, as it needs them, an icon before it and one thing
//! after it: a shortcut, a hint ("sync") or a count. A destructive row
//! (Delete…) is red and goes last, after a separator.

use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{h_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Tone;
use crate::look::Lt;
use crate::theme::text;

/// Row height (`.mi`).
const ROW: f32 = 28.;
/// Space from the menu's edge to a row's text (`.mi` padding).
const INSET: f32 = 8.;

/// What a row shows after its label, at the right edge.
#[derive(Clone)]
enum Trail {
    Key(SharedString),
    Hint(SharedString),
    Count(SharedString, Tone),
}

/// A menu row being built: `menu_item("Duplicate", lt).icon(icon::DUPLICATE)`,
/// then `.into_item()` and the kit's `.disabled(…)` / `.on_click(…)`.
#[must_use]
pub struct MenuItem {
    label: SharedString,
    icon: Option<SharedString>,
    trail: Option<Trail>,
    danger: bool,
    disabled: bool,
    lt: Lt,
}

/// A menu row (`.mi`): `label` at the body size.
pub fn menu_item(label: impl Into<SharedString>, lt: &Lt) -> MenuItem {
    MenuItem {
        label: label.into(),
        icon: None,
        trail: None,
        danger: false,
        disabled: false,
        lt: lt.clone(),
    }
}

impl MenuItem {
    /// A 14 px icon before the label (`assets::icon`). Only the rows that
    /// make or copy something have one; the others start at the edge.
    pub fn icon(mut self, path: impl Into<SharedString>) -> Self {
        self.icon = Some(path.into());
        self
    }

    /// The row's shortcut, faint, at the right (`.mi kbd`).
    pub fn key(mut self, key: Option<String>) -> Self {
        if let Some(key) = key {
            self.trail = Some(Trail::Key(key.into()));
        }
        self
    }

    /// A word at the right saying what the row does to the file ("sync").
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.trail = Some(Trail::Hint(hint.into()));
        self
    }

    /// A count at the right (`.tag`), e.g. how many gauges need a look.
    #[allow(dead_code)]
    pub fn count(mut self, count: impl Into<SharedString>, tone: Tone) -> Self {
        self.trail = Some(Trail::Count(count.into(), tone));
        self
    }

    /// A row that deletes or resets: red, unless disabled.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Greyed and not clickable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The kit's menu item, for `PopupMenu::item`.
    pub fn into_item(self) -> PopupMenuItem {
        let MenuItem {
            label,
            icon,
            trail,
            danger,
            disabled,
            lt,
        } = self;
        let c = lt.colors;
        let size = lt.text(text::BODY);
        let small = lt.text(text::SMALL);
        let caption = lt.text(text::CAPTION);
        // The kit pads its rows by half a rem; the rest is ours.
        let inset = px((INSET - lt.look.body_px() / 2.).max(0.));
        let label_color = if disabled {
            Some(c.faint)
        } else if danger {
            Some(c.danger)
        } else {
            None
        };
        let icon_color = label_color.unwrap_or(c.muted);
        PopupMenuItem::element(move |_, _| {
            h_flex()
                .h(px(ROW))
                .px(inset)
                .gap(px(8.))
                .w_full()
                .text_size(size)
                .when_some(label_color, |row, color| row.text_color(color))
                .when_some(icon.clone(), |row, path| {
                    row.child(
                        Icon::empty()
                            .path(path)
                            .size(px(14.))
                            .flex_shrink_0()
                            .text_color(icon_color),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                .when_some(trail.clone(), |row, trail| {
                    row.child(match trail {
                        Trail::Key(key) => div()
                            .flex_shrink_0()
                            .pl(px(16.))
                            .text_size(small)
                            .text_color(c.faint)
                            .child(key),
                        Trail::Hint(hint) => div()
                            .flex_shrink_0()
                            .pl(px(16.))
                            .text_size(small)
                            .text_color(c.faint)
                            .child(hint),
                        Trail::Count(count, tone) => {
                            let (bg, fg) = match tone {
                                Tone::Neutral => (c.raised, c.muted),
                                Tone::Accent => (c.accent_tint, c.accent),
                                Tone::Warn => (c.warn_tint, c.warn),
                                Tone::Danger => (c.danger_tint, c.danger),
                            };
                            div()
                                .flex_shrink_0()
                                .ml(px(16.))
                                .h(px(20.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .rounded(px(5.))
                                .bg(bg)
                                .text_color(fg)
                                .text_size(caption)
                                .font_weight(FontWeight::MEDIUM)
                                .font_family(text::NUM_FONT)
                                .child(count)
                        }
                    })
                })
        })
        .disabled(disabled)
    }
}

/// A plain menu row.
pub fn menu_row(label: impl Into<SharedString>, lt: &Lt) -> PopupMenuItem {
    menu_item(label, lt).into_item()
}

/// A menu row with its shortcut, if it has one, at the right.
pub fn menu_row_keyed(
    label: impl Into<SharedString>,
    key: Option<String>,
    lt: &Lt,
) -> PopupMenuItem {
    menu_item(label, lt).key(key).into_item()
}

/// What a menu is about (`.menu-head`), muted, not a command: the cell a
/// table's menu acts on. In the number font, as it is mostly numbers.
pub fn menu_heading(label: impl Into<SharedString>, lt: &Lt) -> PopupMenuItem {
    let label: SharedString = label.into();
    let size = lt.text(text::SMALL);
    let muted = lt.colors.muted;
    let inset = px((INSET - lt.look.body_px() / 2.).max(0.));
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .h(px(26.))
            .px(inset)
            .text_size(size)
            .text_color(muted)
            .font_family(text::NUM_FONT)
            .child(label.clone())
    })
    .disabled(true)
}

/// A group's name over its rows (`.mgroup`): small, bold, faint.
pub fn menu_group(label: impl Into<SharedString>, lt: &Lt) -> PopupMenuItem {
    let label: SharedString = label.into();
    let size = lt.text(text::CAPTION);
    let faint = lt.colors.faint;
    let inset = px((INSET - lt.look.body_px() / 2.).max(0.));
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .h(px(22.))
            .pt(px(4.))
            .px(inset)
            .text_size(size)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(faint)
            .child(label.clone())
    })
    .disabled(true)
}
