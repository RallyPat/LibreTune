//! A table cell's visits marked on the timeline (the Table lens's "Show
//! the visits in the timeline"): bands on the lanes and the overview, and
//! a chip in the bar that steps from one visit to the next.

use gpui_kit::component::{h_flex, IconName};
use gpui_kit::*;

use super::{Lens, Timeline, TimelineEvent};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::icon_button;

/// The least time shown around a visit, so a short one has context.
const AROUND_S: f64 = 10.0;

impl Timeline {
    /// Marks a cell's visits and shows the first on the timeline.
    pub(super) fn show_visits(
        &mut self,
        cell: String,
        visits: Vec<(f64, f64)>,
        cx: &mut Context<Self>,
    ) {
        if visits.is_empty() {
            return;
        }
        self.visits = Some((cell, visits, 0));
        self.set_lens(Lens::Timeline, cx);
        self.go_to_visit(0, cx);
    }

    /// Shows visit `i` (wrapping round), in the middle of the window.
    pub(super) fn go_to_visit(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, visits, at)) = &mut self.visits else {
            return;
        };
        let i = i % visits.len();
        *at = i;
        let (a, z) = visits[i];
        let length = (self.window.1 - self.window.0)
            .max(AROUND_S)
            .max((z - a) * 3.0);
        let middle = (a + z) / 2.0;
        self.set_window((middle - length / 2.0, middle + length / 2.0), cx);
    }

    /// The bar's chip: which cell, which visit, back, next, clear.
    pub(super) fn visits_chip(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (cell, visits, at) = self.visits.as_ref()?;
        let colors = lt.colors;
        let n = visits.len();
        let at = *at;
        Some(
            h_flex()
                .h(px(30.))
                .pl(px(12.))
                .pr(px(4.))
                .gap(px(6.))
                .rounded(px(15.))
                .bg(colors.accent_tint)
                .text_size(lt.text(text::CONTROL))
                .child(cell.clone())
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.muted)
                        .child(format!("{} of {n}", at + 1)),
                )
                .child(
                    icon_button("visit-back", IconName::ChevronLeft, "The visit before").on_click(
                        cx.listener(move |this, _, _, cx| this.go_to_visit(at + n - 1, cx)),
                    ),
                )
                .child(
                    icon_button("visit-next", IconName::ChevronRight, "The next visit")
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to_visit(at + 1, cx))),
                )
                .child(
                    icon_button("visit-clear", IconName::Close, "Clear the marks").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.visits = None;
                            cx.emit(TimelineEvent::Changed);
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element(),
        )
    }

    /// The marked visits, for the lanes and the overview to draw.
    pub(super) fn visit_spans(&self) -> Vec<(f64, f64)> {
        self.visits
            .as_ref()
            .map(|(_, v, _)| v.clone())
            .unwrap_or_default()
    }
}
