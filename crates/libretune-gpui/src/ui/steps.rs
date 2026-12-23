//! Steps in order: the guide's list, the Connect wizard's rail.

use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::icon;
use crate::look::Lt;
use crate::theme::text;

/// Where a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    Done,
    /// The one being done.
    Now,
    Todo,
    Skipped,
}

/// A step's round mark (`.mk`): a check when done, else its number, filled
/// with the accent for the one being done.
pub fn step_mark(number: usize, mark: StepMark, lt: &Lt) -> Div {
    let colors = lt.colors;
    let round = div()
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(text::NUM_FONT)
        .text_size(lt.text(text::CAPTION))
        .font_weight(FontWeight::SEMIBOLD);
    let sign =
        |path: &'static str, color: Hsla| Icon::empty().path(path).size(px(14.)).text_color(color);
    match mark {
        StepMark::Done => round.bg(colors.ok_tint).child(sign(icon::CHECK, colors.ok)),
        StepMark::Now => round
            .bg(colors.accent)
            .text_color(colors.on_accent)
            .child(number.to_string()),
        StepMark::Todo => round
            .border_1()
            .border_color(colors.border_strong)
            .text_color(colors.faint)
            .child(number.to_string()),
        StepMark::Skipped => round
            .border_1()
            .border_color(colors.border)
            .child(sign(icon::SKIP, colors.faint)),
    }
}

/// A step in a list (`.gs`): its mark, name, a line under it, and what
/// stands at the end (how long it takes). `picked` is the one shown beside
/// the list.
#[allow(clippy::too_many_arguments)]
pub fn step_row(
    id: impl Into<ElementId>,
    number: usize,
    mark: StepMark,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    end: Option<AnyElement>,
    picked: bool,
    lt: &Lt,
) -> Stateful<Div> {
    let colors = lt.colors;
    let quiet = matches!(mark, StepMark::Todo | StepMark::Skipped) && !picked;
    let detail: SharedString = detail.into();
    h_flex()
        .id(id)
        .w_full()
        .gap(px(12.))
        .px(px(16.))
        .py(px(11.))
        .cursor_pointer()
        .when(picked, |r| r.bg(colors.accent_tint))
        .when(!picked, |r| r.hover(move |r| r.bg(colors.raised)))
        .child(step_mark(number, mark, lt))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(lt.text(text::SECTION))
                        .font_weight(if quiet {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(if quiet { colors.muted } else { colors.text })
                        .child(title.into()),
                )
                .when(!detail.is_empty(), |c| {
                    c.child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(detail),
                    )
                }),
        )
        .children(end)
}

/// How far along, as a small ring (`.ring`): the status bar's guide chip.
pub fn progress_ring(fraction: f32, size: f32, lt: &Lt) -> impl IntoElement {
    let (track, fill) = (lt.colors.border_strong, lt.colors.accent);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mid = bounds.center();
            let r = f32::from(bounds.size.width) / 2. - 1.;
            let arc = |to: f32, color: Hsla, window: &mut Window| {
                let mut path = PathBuilder::stroke(px(2.));
                // Short chords: round at this size.
                let steps = 48;
                for i in 0..=((steps as f32 * to).round() as usize) {
                    let a = std::f32::consts::TAU * i as f32 / steps as f32;
                    let p = point(mid.x + px(r * a.sin()), mid.y - px(r * a.cos()));
                    if i == 0 {
                        path.move_to(p);
                    } else {
                        path.line_to(p);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            arc(1., track, window);
            if fraction > 0. {
                arc(fraction.clamp(0., 1.), fill, window);
            }
        },
    )
    .size(px(size))
    .flex_none()
}
