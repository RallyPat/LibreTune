//! Data views: the filter chip, a data table's header and cells, and a
//! small graph of how values spread.

use gpui_kit::component::{h_flex, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::pen::Pen;
use crate::look::Lt;
use crate::theme::text;

/// A filter condition that turns on and off (`.chip.page`): its name and,
/// fainter, what it means ("ΔTPS < 2 %/0.2 s"). `missing` says why it
/// can't be used (greyed, the reason on hover).
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    on: bool,
    missing: Option<SharedString>,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    let usable = missing.is_none();
    let detail: SharedString = detail.into();
    h_flex()
        .id(id)
        .flex_shrink_0()
        .h(px(30.))
        .px(px(12.))
        .gap(px(7.))
        .rounded_full()
        .border_1()
        .text_size(lt.text(text::CONTROL))
        .whitespace_nowrap()
        .map(|c| {
            if on && usable {
                c.bg(colors.accent_tint)
                    .border_color(gpui_kit::transparent_black())
                    .text_color(colors.text)
            } else {
                c.border_color(colors.border_strong).text_color(if usable {
                    colors.muted
                } else {
                    colors.faint
                })
            }
        })
        .when(usable, |c| {
            c.cursor_pointer().hover(|s| s.bg(colors.raised))
        })
        .when(!usable, |c| c.opacity(0.6))
        .when(on && usable, |c| {
            c.child(
                Icon::new(IconName::Check)
                    .size(px(13.))
                    .text_color(colors.accent),
            )
        })
        .child(label.into())
        .when(!detail.is_empty(), |c| {
            c.child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .font_family(text::NUM_FONT)
                    .child(detail),
            )
        })
        .when_some(missing, |c, why| {
            c.tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(why.clone()).build(window, cx)
            })
        })
}

/// A data table's column heading (`.dt th`): numbers' columns are aligned
/// right; the sorted column says which way, and a click sorts by it.
pub fn data_head(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    right: bool,
    sorted: Option<bool>,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    let arrow = match sorted {
        Some(true) => " ↑",
        Some(false) => " ↓",
        None => "",
    };
    let label: SharedString = label.into();
    h_flex()
        .id(id)
        .h_full()
        .px(px(10.))
        .when(right, |d| d.justify_end())
        .text_size(lt.text(text::SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if sorted.is_some() {
            colors.text
        } else {
            colors.muted
        })
        .cursor_pointer()
        .hover(|s| s.text_color(colors.text))
        .whitespace_nowrap()
        .child(format!("{label}{arrow}"))
}

/// A number in a data table (`.dt td.num`): monospace, aligned right.
pub fn data_number(text_: impl Into<SharedString>, lt: &Lt) -> Div {
    h_flex()
        .h_full()
        .px(px(10.))
        .justify_end()
        .font_family(text::NUM_FONT)
        .text_size(lt.text(text::ROW))
        .whitespace_nowrap()
        .child(text_.into())
}

/// How values spread (`.spread`): bars, one per step, as tall as their
/// count, in `color`.
pub fn spread_bars(counts: Vec<u32>, color: Hsla, height: f32) -> impl IntoElement {
    let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let fill = color.to_rgb();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let n = counts.len().max(1) as f32;
            let step = w / n;
            let mut pen = Pen::new(bounds, window, cx);
            for (i, c) in counts.iter().enumerate() {
                if *c == 0 {
                    continue;
                }
                // Any count shows at least a sliver.
                let bh = (h * *c as f32 / most).max(1.5);
                pen.fill_rect(
                    i as f32 * step + 0.5,
                    h - bh,
                    (step - 1.0).max(1.0),
                    bh,
                    fill,
                );
            }
        },
    )
    .h(px(height))
}

/// What a view is tied to for now (`.linkchip`): an accent-tinted pill,
/// its label, a muted number after it (a time, "1 of 7"), then the
/// buttons the caller adds (step, stop).
pub fn link_chip(label: impl Into<SharedString>, detail: Option<String>, lt: &Lt) -> Div {
    let colors = lt.colors;
    h_flex()
        .h(px(30.))
        .pl(px(12.))
        .pr(px(4.))
        .gap(px(6.))
        .rounded(px(15.))
        .bg(colors.accent_tint)
        .text_size(lt.text(text::CONTROL))
        .child(label.into())
        .when_some(detail, |c, d| {
            c.child(
                div()
                    .font_family(text::NUM_FONT)
                    .text_color(colors.muted)
                    .child(d),
            )
        })
}

/// A number that sums something up (`.stat`): a label, the number large in
/// the numbers' font, and a line under it saying what it's of.
pub fn stat_tile(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    lt: &Lt,
) -> Div {
    use gpui_kit::component::v_flex;
    let colors = lt.colors;
    let hint: SharedString = hint.into();
    v_flex()
        .flex_basis(px(150.))
        .flex_grow(1.)
        .flex_shrink(1.)
        .min_w_0()
        .gap(px(6.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.panel)
        .child(
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child(label.into()),
        )
        .child(
            div()
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::NUM_LG))
                .line_height(relative(1.15))
                .child(value.into()),
        )
        .when(!hint.is_empty(), |t| {
            t.child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(hint),
            )
        })
}

/// A live value on a page (`.live`): its name over the number (never
/// animated) and its units.
pub fn live_value(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    units: impl Into<SharedString>,
    lt: &Lt,
) -> Div {
    let units: SharedString = units.into();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(lt.colors.muted)
                .child(label.into()),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(18.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(value.into()),
                )
                .when(!units.is_empty(), |r| {
                    r.child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.muted)
                            .child(units),
                    )
                }),
        )
}

/// A stretch of a [`stretch_strip`]: from and to as fractions of its
/// width, and its colour.
pub type Stretch = (f32, f32, Hsla);

/// A long thin band of coloured stretches (`.strip`), a time line coloured
/// by what happened when, with tick marks above it at `ticks` (fractions of
/// its width) and a line at `cursor`. `height` is the band's; the ticks
/// stand above it.
pub fn stretch_strip(
    stretches: Vec<Stretch>,
    ticks: Vec<f32>,
    cursor: Option<f32>,
    height: f32,
    lt: &Lt,
) -> impl IntoElement {
    use gpui_kit::component::v_flex;
    const TICK: f32 = 7.0;
    let mark = lt.colors.text.to_rgb();
    let ticks = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let w = f32::from(bounds.size.width);
            let mut pen = Pen::new(bounds, window, cx);
            for t in &ticks {
                let x = (t.clamp(0.0, 1.0) * w).round();
                pen.fill_rect(x - 0.5, 0.0, 1.5, TICK, mark);
            }
        },
    )
    .w_full()
    .h(px(TICK));
    let band = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let mut pen = Pen::new(bounds, window, cx);
            for (from, to, color) in &stretches {
                let x = from.clamp(0.0, 1.0) * w;
                let x1 = to.clamp(0.0, 1.0) * w;
                pen.fill_rect(x, 0.0, (x1 - x).max(1.0), h, color.to_rgb());
            }
            if let Some(c) = cursor {
                let x = (c.clamp(0.0, 1.0) * w).round();
                pen.fill_rect(x - 0.75, 0.0, 1.5, h, mark);
            }
        },
    )
    .size_full();
    v_flex().w_full().gap(px(3.)).child(ticks).child(
        div()
            .w_full()
            .h(px(height))
            .rounded(px(4.))
            .overflow_hidden()
            .bg(lt.colors.raised)
            .child(band),
    )
}

/// How far along something is (`.progress`): a thin bar filled to
/// `fraction` (0–1), in the accent when `strong`, else faint.
pub fn progress(fraction: f32, strong: bool, lt: &Lt) -> Div {
    let colors = lt.colors;
    div()
        .relative()
        .h(px(4.))
        .w_full()
        .rounded(px(2.))
        .overflow_hidden()
        .bg(colors.raised)
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(relative(fraction.clamp(0., 1.)))
                .rounded(px(2.))
                .bg(if strong { colors.accent } else { colors.faint }),
        )
}
