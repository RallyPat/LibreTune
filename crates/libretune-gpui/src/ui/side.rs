//! A page's side column (`.side`): the panel beside the main content
//! (AutoTune's cards, the Trigger and CAN bus panels). Its left edge drags
//! to resize it (a double-click puts the width back), and a toggle hides it
//! for the whole pane. Open and width are kept with the tab.
//!
//! The view holds a [`SideColumn`] (saved) and, while its edge is dragged,
//! a [`SideDrag`]; the page's root follows the pointer with
//! [`SideDrag::width_at`] (the pointer may leave the edge). Showing and
//! hiding slide like the tune sidebar ([`motion::reveal`]): [`SideFold`]
//! tracks the slide, and [`fold_side`] starts one.

use gpui_kit::component::button::Button;
use gpui_kit::component::Selectable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::look::Lt;
use crate::ui::motion;

/// The width a side column starts at.
pub const SIDE_DEFAULT: f32 = 340.0;
/// The narrowest and widest a drag makes it.
pub const SIDE_MIN: f32 = 260.0;
pub const SIDE_MAX: f32 = 720.0;

/// A side column: shown or hidden, and how wide.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideColumn {
    pub open: bool,
    pub width: f32,
}

impl Default for SideColumn {
    fn default() -> Self {
        Self {
            open: true,
            width: SIDE_DEFAULT,
        }
    }
}

impl SideColumn {
    /// As saved, with the width kept to what a drag allows.
    pub fn restored(self) -> Self {
        Self {
            width: if self.width.is_finite() {
                self.width.clamp(SIDE_MIN, SIDE_MAX)
            } else {
                SIDE_DEFAULT
            },
            ..self
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A drag on a side column's edge: where the pointer and the width began.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideDrag {
    x: Pixels,
    width: f32,
}

impl SideDrag {
    pub fn start(x: Pixels, side: &SideColumn) -> Self {
        Self {
            x,
            width: side.width,
        }
    }

    /// The width with the pointer at `x`: the column is on the right, so
    /// moving left widens it.
    pub fn width_at(&self, x: Pixels) -> f32 {
        (self.width + f32::from(self.x - x)).clamp(SIDE_MIN, SIDE_MAX)
    }

    /// [`SideDrag::width_at`] for a column on the left (the Lua tab's
    /// reference): moving right widens it.
    pub fn width_at_left(&self, x: Pixels) -> f32 {
        (self.width + f32::from(x - self.x)).clamp(SIDE_MIN, SIDE_MAX)
    }
}

/// A side column sliding in or out: drawn while it closes, through a
/// clip that grows or shrinks, as the tune sidebar does.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SideFold {
    /// (opening, run) while it slides.
    motion: Option<(bool, usize)>,
    run: usize,
}

impl SideFold {
    /// Whether to draw the column: shown, or still sliding away.
    pub fn drawn(&self, side: &SideColumn) -> bool {
        self.shown(side.open)
    }

    /// [`SideFold::drawn`] for a column that keeps whether it is `open`
    /// itself (the Log timeline's panel).
    pub fn shown(&self, open: bool) -> bool {
        open || matches!(self.motion, Some((false, _)))
    }

    /// Whether it is sliding (a narrow pane's limit on its width waits).
    pub fn moving(&self) -> bool {
        self.motion.is_some()
    }

    /// `column` (as wide as `width`), in a clip that slides while it
    /// moves. `id` names the column.
    pub fn wrap(&self, id: &'static str, width: f32, column: impl IntoElement) -> AnyElement {
        // On the right: it slides out to the right.
        self.wrap_on(id, width, false, column)
    }

    /// [`SideFold::wrap`] for a column on the left: it slides out to the
    /// left.
    pub fn wrap_left(&self, id: &'static str, width: f32, column: impl IntoElement) -> AnyElement {
        self.wrap_on(id, width, true, column)
    }

    fn wrap_on(
        &self,
        id: &'static str,
        width: f32,
        left: bool,
        column: impl IntoElement,
    ) -> AnyElement {
        match self.motion {
            Some((opening, run)) => motion::reveal(
                ElementId::NamedInteger(id.into(), run as u64),
                motion::Axis::Horizontal,
                width,
                opening,
                left,
                column,
            ),
            None => column.into_any_element(),
        }
    }
}

/// Show or hide `V`'s side column, sliding; `fold` finds the view's
/// [`SideFold`] again when the slide ends.
pub fn fold_side<V: 'static>(
    side: &mut SideColumn,
    this: &mut SideFold,
    fold: fn(&mut V) -> &mut SideFold,
    cx: &mut Context<V>,
) {
    side.open = !side.open;
    slide_side(this, side.open, fold, cx);
}

/// Slide a side column in (`opening`) or out; for a column whose open
/// state lives elsewhere ([`fold_side`] flips a [`SideColumn`]'s).
pub fn slide_side<V: 'static>(
    this: &mut SideFold,
    opening: bool,
    fold: fn(&mut V) -> &mut SideFold,
    cx: &mut Context<V>,
) {
    this.run += 1;
    let run = this.run;
    this.motion = Some((opening, run));
    cx.notify();
    cx.spawn(async move |view, cx| {
        cx.background_executor()
            .timer(motion::paced(motion::PANEL))
            .await;
        let _ = view.update(cx, |v, cx| {
            let f = fold(v);
            if f.motion.is_some_and(|(_, r)| r == run) {
                f.motion = None;
                cx.notify();
            }
        });
    })
    .detach();
}

/// The column's left edge, laid over it: press to drag (`on_press` gets
/// the pointer's x), double-click to put the width back.
pub fn side_edge(
    id: impl Into<ElementId>,
    dragging: bool,
    lt: &Lt,
    on_press: impl Fn(Pixels, &mut Window, &mut App) + 'static,
    on_reset: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let grip = lt.colors.accent.opacity(0.5);
    div()
        .id(id)
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(5.))
        .cursor(CursorStyle::ResizeLeftRight)
        .hover(move |s| s.bg(grip))
        .when(dragging, move |d| d.bg(grip))
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            on_press(e.position.x, window, cx);
        })
        .on_click(move |e: &ClickEvent, window, cx| {
            if e.click_count() >= 2 {
                on_reset(window, cx);
            }
        })
}

/// The button that shows or hides the column (the toolbar's or heading's
/// last), lit while it shows.
pub fn side_toggle(id: impl Into<ElementId>, open: bool) -> Button {
    crate::ui::icon_path_button(
        id,
        icon::SIDEBAR_RIGHT,
        if open {
            "Hide the side panel"
        } else {
            "Show the side panel"
        },
    )
    .selected(open)
}

/// A toolbar button showing or hiding the slice under a grid (its row and
/// column as lines), selected while it shows.
pub fn slice_toggle(id: impl Into<ElementId>, open: bool) -> Button {
    crate::ui::icon_path_button(
        id,
        icon::SLICE,
        if open {
            "Hide the slice"
        } else {
            "Show the slice: the cell's row and column as lines"
        },
    )
    .selected(open)
}

#[cfg(test)]
mod tests {
    use super::{SideColumn, SideDrag, SideFold, SIDE_DEFAULT, SIDE_MAX, SIDE_MIN};

    #[test]
    fn a_closing_column_is_drawn_until_it_has_slid_away() {
        let shut = SideColumn {
            open: false,
            ..SideColumn::default()
        };
        let still = SideFold::default();
        assert!(still.drawn(&SideColumn::default()));
        assert!(!still.drawn(&shut));
        assert!(!still.moving());
        let closing = SideFold {
            motion: Some((false, 1)),
            run: 1,
        };
        assert!(closing.drawn(&shut), "still sliding out");
        assert!(closing.moving());
    }
    use gpui_kit::px;

    #[test]
    fn dragging_left_widens_it_within_limits() {
        let side = SideColumn::default();
        let drag = SideDrag::start(px(800.), &side);
        assert_eq!(drag.width_at(px(760.)), SIDE_DEFAULT + 40.);
        assert_eq!(drag.width_at(px(860.)), SIDE_DEFAULT - 60.);
        assert_eq!(drag.width_at(px(0.)), SIDE_MAX);
        assert_eq!(drag.width_at(px(2000.)), SIDE_MIN);
    }

    #[test]
    fn a_saved_column_comes_back_within_limits() {
        let odd = SideColumn {
            open: false,
            width: 5000.,
        };
        assert_eq!(odd.restored().width, SIDE_MAX);
        assert!(!odd.restored().open);
        let json = serde_json::to_string(&SideColumn::default()).unwrap();
        assert_eq!(
            serde_json::from_str::<SideColumn>(&json).unwrap(),
            SideColumn::default()
        );
        assert_eq!(
            serde_json::from_str::<SideColumn>("{}").unwrap(),
            SideColumn::default()
        );
    }
}
