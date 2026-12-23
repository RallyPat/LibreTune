//! Shortcut keys drawn as keycaps.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::look::Lt;
use crate::theme::text;

/// Keys as keycaps (`.kbd-key.lg`, 26 px), one group per keystroke of a
/// sequence. Takes `keys::caps`.
pub fn keycaps(strokes: &[Vec<String>], lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    h_flex().gap(px(8.)).children(strokes.iter().map(|caps| {
        h_flex().gap(px(4.)).children(caps.iter().map(|cap| {
            div()
                .min_w(px(26.))
                .h(px(26.))
                .px(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_b_2()
                .border_color(colors.border_strong)
                .bg(colors.raised)
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.text)
                .child(cap.clone())
        }))
    }))
}
