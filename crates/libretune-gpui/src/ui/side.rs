//! A page's side column (`.side`): the panel beside the main content
//! (AutoTune's cards, the Trigger and CAN bus panels). Its left edge drags
//! to resize it (a double-click puts the width back), and a toggle hides it
//! for the whole pane. Open and width are kept with the tab.
//!
//! The view holds a [`SideColumn`] (saved) and, while its edge is dragged,
//! a [`SideDrag`]; the page's root follows the pointer with
//! [`SideDrag::width_at`] (the pointer may leave the edge).

use gpui_kit::component::button::Button;
use gpui_kit::component::Selectable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::look::Lt;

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

#[cfg(test)]
mod tests {
    use super::{SideColumn, SideDrag, SIDE_DEFAULT, SIDE_MAX, SIDE_MIN};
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
