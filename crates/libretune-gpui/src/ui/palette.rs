//! The pieces of "find anything" (the command palette, ⌘K,
//! `Palette.dc.html`): its floating frame, group headings, result rows and
//! the key hints in its footer.

use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::look::Lt;
use crate::theme::text;

/// How wide the palette is (`.pick`), and how far below the window's top.
pub const PICK_WIDTH: f32 = 820.;
pub const PICK_TOP: f32 = 96.;

/// The palette's frame (`.pick`): the overlay colour, 12 px corners and a
/// deep shadow, holding the search, the results and the footer.
pub fn pick_frame(lt: &Lt) -> Div {
    let colors = lt.colors;
    v_flex()
        .w(px(PICK_WIDTH))
        .max_w_full()
        .rounded(px(12.))
        .overflow_hidden()
        .bg(colors.overlay)
        .border_1()
        .border_color(colors.border_strong)
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.4),
            offset: point(px(0.), px(30.)),
            blur_radius: px(80.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// A group's heading in the results (`.pick-group`): "Fields", "Tables".
pub fn pick_group(label: impl Into<SharedString>, lt: &Lt) -> Div {
    div()
        .px(px(18.))
        .pt(px(10.))
        .pb(px(4.))
        .text_size(lt.text(text::TINY))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(lt.colors.faint)
        .child(label.into())
}

/// A result (`.pick-row`, 40 px): its icon, its title with the letters the
/// search matched in bold and underlined, and where it is on the right.
/// The selected row is filled with the accent. One switched off by the
/// tune is faint.
#[allow(clippy::too_many_arguments)]
pub fn pick_row(
    id: impl Into<ElementId>,
    icon_path: impl Into<SharedString>,
    title: impl Into<SharedString>,
    marks: Vec<std::ops::Range<usize>>,
    detail: impl Into<SharedString>,
    selected: bool,
    off: bool,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    let mark = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            color: None,
            wavy: false,
        }),
        ..Default::default()
    };
    let (fg, quiet) = if selected {
        (colors.on_accent, colors.on_accent.opacity(0.85))
    } else if off {
        (colors.faint, colors.faint)
    } else {
        (colors.text, colors.faint)
    };
    h_flex()
        .id(id)
        .mx(px(6.))
        .h(px(40.))
        .px(px(12.))
        .gap(px(10.))
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(lt.text(text::ROW))
        .text_color(fg)
        .when(selected, |r| r.bg(colors.accent))
        .when(!selected, |r| r.hover(|s| s.bg(colors.raised)))
        .child(
            Icon::empty()
                .path(icon_path.into())
                .size(px(15.))
                .flex_shrink_0()
                .text_color(quiet),
        )
        .child(div().flex_1().min_w_0().truncate().child(
            StyledText::new(title.into()).with_highlights(marks.into_iter().map(|r| (r, mark))),
        ))
        .child(
            div()
                .flex_shrink_0()
                .max_w(px(320.))
                .truncate()
                .text_size(lt.text(text::SMALL))
                .text_color(quiet)
                .child(detail.into()),
        )
}

/// A key and what it does, for the palette's footer (`.key-hint`): small
/// keycaps, then the words.
pub fn key_hint(caps: &[&str], label: impl Into<SharedString>, lt: &Lt) -> Div {
    let colors = lt.colors;
    h_flex()
        .gap(px(6.))
        .text_size(lt.text(text::SMALL))
        .text_color(colors.muted)
        .children(caps.iter().map(|cap| {
            div()
                .min_w(px(20.))
                .h(px(20.))
                .px(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_b_2()
                .border_color(colors.border_strong)
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::TINY))
                .child(cap.to_string())
        }))
        .child(label.into())
}
