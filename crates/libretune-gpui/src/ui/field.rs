//! Inputs: the search field, the number field and segmented choices.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;

use super::motion::{fade_text, sliding, Axis};
use crate::assets::icon;
use crate::theme::Colors;
use gpui_kit::*;

use crate::look::Lt;
use crate::theme::text;

/// A filter box (`.search`): a 36 px field with a search icon. Hand it the
/// input's state; subscribe to its changes where it is made.
pub fn search_field(state: &Entity<InputState>, lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    h_flex()
        .w_full()
        .h(px(36.))
        .pl(px(12.))
        .pr(px(4.))
        .gap(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(colors.border_strong)
        .bg(colors.bg)
        .text_size(lt.text(text::BODY))
        .child(
            Icon::empty()
                .path(icon::SEARCH)
                .size(px(15.))
                .text_color(colors.faint),
        )
        .child(
            Input::new(state)
                .appearance(false)
                .cleanable(true)
                .h(px(34.))
                .flex_1(),
        )
}

/// A number field on a page (`.field`, 32 px to sit with page buttons):
/// the value in the number font, its `units` after it, an accent ring while
/// `focused`. Hand it the input's state; subscribe to it where it is made.
pub fn number_field(
    state: &Entity<InputState>,
    units: impl Into<SharedString>,
    focused: bool,
    lt: &Lt,
) -> Div {
    boxed_field(state, units, focused, true, lt)
}

/// A text field on a page (`.field`): the number field's box with the UI
/// font, for names and expressions.
pub fn text_field(state: &Entity<InputState>, focused: bool, lt: &Lt) -> Div {
    boxed_field(state, "", focused, false, lt)
}

/// The height of a field on a page: text and number fields and the
/// dropdowns beside them line up.
pub const FIELD_H: f32 = 32.;

fn boxed_field(
    state: &Entity<InputState>,
    units: impl Into<SharedString>,
    focused: bool,
    numeric: bool,
    lt: &Lt,
) -> Div {
    let colors = lt.colors;
    let units: SharedString = units.into();
    h_flex()
        .h(px(FIELD_H))
        .pl(px(10.))
        .pr(px(10.))
        .gap(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(if focused {
            colors.accent
        } else {
            colors.border_strong
        })
        .when(focused, |field| {
            field.shadow(vec![BoxShadow {
                color: colors.accent_tint,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(3.),
                inset: false,
            }])
        })
        .bg(colors.bg)
        .child(
            Input::new(state)
                .appearance(false)
                .h_full()
                .px_0()
                .flex_1()
                .font_family(if numeric {
                    text::NUM_FONT
                } else {
                    text::UI_FONT
                })
                .text_size(lt.text(text::CONTROL))
                .font_weight(if numeric {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(colors.text),
        )
        .when(!units.is_empty(), |field| {
            field.child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(units),
            )
        })
}

/// A segmented choice (`.seg`): the current option sits raised on the
/// track. Picking another slides the raised piece over to it, resizing on
/// the way, while the two labels trade colour.
pub fn segmented<T: Copy + PartialEq + 'static, L: Into<SharedString>>(
    id: &'static str,
    choices: Vec<(L, T)>,
    current: T,
    lt: &Lt,
    on_pick: impl Fn(T, &mut App) + 'static,
) -> Segmented<T> {
    Segmented {
        id,
        choices: choices.into_iter().map(|(l, v)| (l.into(), v)).collect(),
        current,
        colors: lt.colors,
        size: lt.text(text::CONTROL),
        on_pick: Rc::new(on_pick),
        icons: Vec::new(),
    }
}

impl<T: Copy + PartialEq + 'static> Segmented<T> {
    /// An icon before each choice's label, in the choices' order: for
    /// switches between views or modes (Grid | 3D), not for units or
    /// Off | On, where the words say it better.
    pub fn icons(mut self, icons: &[&'static str]) -> Self {
        self.icons = icons.to_vec();
        self
    }
}

#[derive(IntoElement)]
pub struct Segmented<T: Copy + PartialEq + 'static> {
    id: &'static str,
    choices: Vec<(SharedString, T)>,
    current: T,
    colors: Colors,
    size: Pixels,
    on_pick: OnPick<T>,
    icons: Vec<&'static str>,
}

type OnPick<T> = Rc<dyn Fn(T, &mut App)>;

/// The track's inner padding; the raised piece is placed from it.
const PAD: f32 = 2.;
const SEGMENT_H: f32 = 26.;

impl<T: Copy + PartialEq + 'static> RenderOnce for Segmented<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Segmented {
            id,
            choices,
            current,
            colors,
            size,
            on_pick,
            icons,
        } = self;
        let picked = choices.iter().position(|(_, v)| *v == current);
        let slide = sliding(id, Axis::Horizontal, picked, choices.len(), window, cx);
        let measured = slide.measured();
        let measure = slide.measure();
        let piece = slide.piece(
            div()
                .top(px(PAD))
                .h(px(SEGMENT_H))
                .rounded(px(5.))
                .bg(colors.panel)
                .border_1()
                .border_color(colors.border_strong),
            PAD,
        );

        let segments = choices.into_iter().enumerate().map(|(i, (label, value))| {
            let on = picked == Some(i);
            let pick = on_pick.clone();
            // The icon takes the label's colour, fading with it.
            let label = h_flex()
                .gap(px(6.))
                .when_some(icons.get(i).copied(), |l, path| {
                    l.child(Icon::empty().path(path).size(px(14.)))
                })
                .child(label);
            let segment = h_flex()
                .id((id, i))
                .h(px(SEGMENT_H))
                .px(px(10.))
                .rounded(px(5.))
                .text_size(size)
                .cursor_pointer()
                // A border either way, so a segment's width doesn't change
                // when it is picked.
                .border_1()
                .border_color(transparent_black())
                .when(on && !measured, |s| {
                    s.bg(colors.panel).border_color(colors.border_strong)
                })
                .text_color(if on { colors.text } else { colors.muted })
                .when(!on, |s| s.hover(|h| h.text_color(colors.text)))
                .on_click(move |_, _, cx| pick(value, cx));
            // The labels the piece leaves and reaches trade colour with it.
            if slide.involves(i) {
                let (a, b) = if on {
                    (colors.muted, colors.text)
                } else {
                    (colors.text, colors.muted)
                };
                segment
                    .child(fade_text(&slide, &format!("label-{i}"), label, a, b))
                    .into_any_element()
            } else {
                segment.child(label).into_any_element()
            }
        });
        let segments: Vec<AnyElement> = segments.collect();

        div()
            .relative()
            .flex_shrink_0()
            .p(px(PAD))
            .rounded(px(7.))
            .bg(colors.raised)
            // Seen on the page background too (see `note`).
            .border_1()
            .border_color(colors.border)
            .children(piece)
            .child(
                h_flex()
                    .gap(px(2.))
                    .on_children_prepainted(measure)
                    .children(segments),
            )
    }
}

/// An on/off switch (`.switch`): 34 × 20, the accent when on. Clicking it
/// calls `on_toggle` with the new state, unless `disabled`.
pub fn switch(
    id: impl Into<ElementId>,
    on: bool,
    disabled: bool,
    lt: &Lt,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colors = lt.colors;
    div()
        .id(id)
        .relative()
        .w(px(34.))
        .h(px(20.))
        .flex_shrink_0()
        .rounded(px(10.))
        .when(on, |s| s.bg(colors.accent))
        .when(!on, |s| {
            s.bg(colors.raised)
                .border_1()
                .border_color(colors.border_strong)
        })
        .when(disabled, |s| s.opacity(0.45))
        .when(!disabled, |s| {
            s.cursor_pointer()
                .on_click(move |_, window, cx| on_toggle(!on, window, cx))
        })
        .child(
            div()
                .absolute()
                .top(px(if on { 2. } else { 1. }))
                .left(px(if on { 16. } else { 1. }))
                .size(px(16.))
                .rounded_full()
                .bg(if on { colors.knob } else { gpui_kit::white() })
                .shadow_sm(),
        )
}

/// A drop-down's face (`.select`): the picked option and a caret. Give it
/// the options with `.dropdown_menu(...)`.
pub fn select_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> gpui_kit::component::button::Button {
    gpui_kit::component::button::Button::new(id)
        .outline()
        .label(label)
        .dropdown_caret(true)
        .w_full()
        .h(px(FIELD_H))
        .justify_between()
}

/// A slider with its value beside it (`.slider` and the value in the
/// number font): gpui-kit's slider on `state`, then `value` and `units`.
pub fn slider_field(
    state: &Entity<gpui_kit::component::slider::SliderState>,
    value: impl Into<SharedString>,
    units: impl Into<SharedString>,
    disabled: bool,
    lt: &Lt,
) -> Div {
    let units: SharedString = units.into();
    h_flex()
        .w_full()
        .gap(px(10.))
        .child(
            div().flex_1().min_w(px(60.)).child(
                gpui_kit::component::slider::Slider::new(state)
                    .horizontal()
                    .disabled(disabled),
            ),
        )
        .child(
            div()
                .flex_shrink_0()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::CONTROL))
                .child(value.into()),
        )
        .when(!units.is_empty(), |f| {
            f.child(
                div()
                    .flex_shrink_0()
                    .text_size(lt.text(text::SMALL))
                    .text_color(lt.colors.muted)
                    .child(units),
            )
        })
}

/// One of a few choices, each explained (`.choice`): a radio dot, a title
/// and a line saying what picking it means. Give it `.on_click`.
pub fn choice_row(
    id: impl Into<ElementId>,
    checked: bool,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    h_flex()
        .id(id)
        .w_full()
        .items_start()
        .gap(px(10.))
        .px(px(16.))
        .py(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(colors.raised))
        .child(
            div()
                .mt(px(2.))
                .size(px(16.))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(if checked {
                    colors.accent
                } else {
                    colors.border_strong
                })
                .when(checked, |d| d.bg(colors.accent))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| {
                    d.child(div().size(px(6.)).rounded_full().bg(colors.knob))
                }),
        )
        .child(
            v_flex()
                .gap(px(2.))
                .min_w_0()
                .child(
                    div()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::MEDIUM)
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
