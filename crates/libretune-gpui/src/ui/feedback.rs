//! Small signals: notes, tags, status dots.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::assets::icon;
use crate::look::Lt;
use crate::theme::text;
use gpui_kit::prelude::FluentBuilder as _;

/// A quiet information box (`.note`). With a hairline edge (as the design's
/// `.slider` has): by day `raised` is lighter than the page background, so
/// the fill alone vanishes there.
pub fn note(body: impl Into<SharedString>, lt: &Lt) -> impl IntoElement {
    h_flex()
        .items_start()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(8.))
        .bg(lt.colors.raised)
        .border_1()
        .border_color(lt.colors.border)
        .text_size(lt.text(text::CONTROL))
        .text_color(lt.colors.muted)
        .line_height(relative(1.5))
        .child(mark(icon::INFO, lt.colors.faint, lt))
        .child(div().flex_1().min_w_0().child(body.into()))
}

/// A note's mark (`.note > svg`): 14 px, level with the first line.
fn mark(path: &'static str, color: Hsla, lt: &Lt) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .h(lt.text(text::CONTROL) * 1.5)
        .flex()
        .items_center()
        .child(
            gpui_kit::component::Icon::empty()
                .path(path)
                .size(px(14.))
                .text_color(color),
        )
}

/// A note that asks for attention (`.note.warn`): the warn tint, full
/// strength text, and room after it for buttons, which wrap under the text
/// in a narrow pane.
pub fn warn_note(body: impl Into<SharedString>, lt: &Lt) -> Div {
    h_flex()
        .flex_wrap()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(8.))
        .bg(lt.colors.warn_tint)
        .text_size(lt.text(text::CONTROL))
        .line_height(relative(1.5))
        .child(mark(icon::ALERT, lt.colors.warn, lt))
        .child(div().flex_1().min_w(px(240.)).child(body.into()))
}

/// A tag's colour (`.tag`, `.tag.accent`, `.tag.warn`, `.tag.danger`).
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub enum Tone {
    Neutral,
    Accent,
    Warn,
    Danger,
}

/// A tag beside a title (`.tag.lg`): "Changed", "Works in M2".
pub fn tag(text: impl Into<SharedString>, tone: Tone, lt: &Lt) -> impl IntoElement {
    let c = lt.colors;
    let (bg, fg) = match tone {
        Tone::Neutral => (c.raised, c.muted),
        Tone::Accent => (c.accent_tint, c.accent),
        Tone::Warn => (c.warn_tint, c.warn),
        Tone::Danger => (c.danger_tint, c.danger),
    };
    div()
        .flex_shrink_0()
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(bg)
        .text_color(fg)
        .text_size(lt.text(text::SMALL))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// A status pill (`.pill`, 26 px): a dot in `color` and its label, in a
/// rounded outline, as the title bar's connection state. `small` makes it
/// 20 px (`.pill.sm`), for the status bar. An empty label leaves the dot
/// alone.
pub fn pill(color: Hsla, label: impl Into<SharedString>, small: bool, lt: &Lt) -> Div {
    let c = lt.colors;
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(if small { 6. } else { 8. }))
        .h(px(if small { 20. } else { 26. }))
        .px(px(if small { 8. } else { 10. }))
        .rounded_full()
        .border_1()
        .border_color(c.border)
        .text_size(lt.text(text::SMALL))
        .whitespace_nowrap()
        .child(dot(color))
        .when(!label.is_empty(), |p| p.child(label))
}

/// A status dot (`7 px`).
pub fn dot(color: Hsla) -> impl IntoElement {
    div().size(px(7.)).flex_shrink_0().rounded_full().bg(color)
}

/// An on/off light (`.light`): a tile with a dot and its label. Lit, it
/// takes `fill` (text, background); unlit, it is raised and muted.
pub fn light(label: impl Into<SharedString>, fill: Option<(Hsla, Hsla)>, lt: &Lt) -> Div {
    let c = lt.colors;
    let (fg, bg) = fill.unwrap_or((c.muted, c.raised));
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(30.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(6.))
        .bg(bg)
        .text_color(fg)
        .text_size(lt.text(text::SMALL))
        .child(
            div()
                .size(px(7.))
                .flex_shrink_0()
                .rounded_full()
                .bg(if fill.is_some() { fg } else { c.faint }),
        )
        .child(div().min_w(px(0.)).child(label.into()))
}

/// A tab's busy badge (`.tab .busy`): a dot saying, on hover, what the tab
/// is doing out of sight (AutoTune watching, a recording, a capture).
pub fn busy_badge(id: impl Into<ElementId>, what: &'static str, lt: &Lt) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .child(dot(lt.colors.danger))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(what).build(window, cx)
        })
}

/// Numbered steps (`.steps`): each a number in a ring, a title and a line;
/// the step `at` filled with the accent, the others quiet. For how a
/// process goes, so where it is and what comes next shows. `action` puts a
/// button at the end of one step's row.
pub fn steps(
    items: &[(&'static str, &'static str)],
    at: usize,
    mut action: Option<(usize, AnyElement)>,
    lt: &Lt,
) -> impl IntoElement {
    let colors = lt.colors;
    gpui_kit::component::v_flex().children(items.iter().enumerate().map(|(i, (title, body))| {
        let here = i == at;
        let act = action
            .take_if(|(step, _)| *step == i)
            .map(|(_, el)| div().flex_shrink_0().child(el));
        h_flex()
            .items_start()
            .gap(px(10.))
            .py(px(5.))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(20.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(lt.text(text::SMALL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(here, |d| d.bg(colors.accent).text_color(colors.on_accent))
                    .when(!here, |d| {
                        d.border_1()
                            .border_color(colors.border_strong)
                            .text_color(colors.muted)
                    })
                    .child((i + 1).to_string()),
            )
            .child(
                gpui_kit::component::v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if here { colors.text } else { colors.muted })
                            .child(*title),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .line_height(relative(1.45))
                            .child(*body),
                    ),
            )
            .children(act)
    }))
}
