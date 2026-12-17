//! A channel picked from a log, for the lenses: a button naming the
//! channel that opens a searchable list of the log's channels.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::datalog::view::{matching_channels, LogChannel, LogColumns};

use crate::look::Lt;
use crate::theme::text;

/// The most channels a list shows; typing narrows the rest down.
const LISTED: usize = 200;

/// What was picked: a channel, or one of the rows put before them.
#[derive(Debug, Clone)]
pub enum Picked {
    Channel(LogChannel),
    First(usize),
}

/// What picking does.
pub type OnPick = Rc<dyn Fn(Picked, &mut Window, &mut App)>;

/// Rows before the channels ("None", "AFR − target"): each label, and
/// whether it is the one picked now.
pub type Firsts = Vec<(String, bool)>;

/// A button "`label` ▾" opening the log's channels to pick from, `current`
/// marked, after the `firsts` rows.
#[allow(clippy::too_many_arguments)]
pub fn channel_picker(
    id: impl Into<ElementId>,
    label: String,
    current: Option<&str>,
    channels: Rc<Vec<LogChannel>>,
    search: &Entity<InputState>,
    firsts: Firsts,
    on_pick: OnPick,
    lt: &Lt,
) -> Popover {
    let id: ElementId = id.into();
    let trigger = Button::new(id.clone())
        .outline()
        .label(label)
        .dropdown_caret(true);
    let (search, lt, current) = (search.clone(), lt.clone(), current.map(str::to_string));
    Popover::new(SharedString::from(format!("{id}-list")))
        .anchor(Anchor::TopLeft)
        .trigger(trigger)
        .content(move |_, _, cx| {
            rows(
                &channels,
                &search,
                current.as_deref(),
                &firsts,
                on_pick.clone(),
                &lt,
                cx,
            )
        })
}

/// The channels that take more than one value (a flat one plots or bins
/// as nothing), for the pickers. Slow on a big log: off the UI thread.
pub fn moving_channels(data: &LogColumns, channels: Vec<LogChannel>) -> Vec<LogChannel> {
    channels
        .into_iter()
        .filter(|c| data.column(&c.name).is_some_and(varies))
        .collect()
}

/// Whether a channel takes more than one value.
pub fn varies(v: &[f32]) -> bool {
    let mut seen = v.iter().filter(|x| !x.is_nan());
    seen.next().is_some_and(|first| seen.any(|x| x != first))
}

fn rows(
    channels: &[LogChannel],
    search: &Entity<InputState>,
    current: Option<&str>,
    firsts: &Firsts,
    on_pick: OnPick,
    lt: &Lt,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let colors = lt.colors;
    let query = search.read(cx).value().to_string();
    let all = matching_channels(channels, &query);
    let count = all.len();
    let popover = cx.entity();
    let row = |id: ElementId, picked: Picked| {
        let (on_pick, popover) = (on_pick.clone(), popover.clone());
        h_flex()
            .id(id)
            .h(px(30.))
            .px(px(8.))
            .gap(px(8.))
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|s| s.bg(colors.raised))
            .on_click(move |_, window, cx| {
                on_pick(picked.clone(), window, cx);
                popover.update(cx, |p, cx| p.dismiss(window, cx));
            })
    };
    v_flex()
        .w(px(320.))
        .gap(px(6.))
        .text_size(lt.text(text::CONTROL))
        .child(crate::ui::search_field(search, lt))
        .children(firsts.iter().enumerate().map(|(i, (label, on))| {
            row(ElementId::from(("pick-first", i)), Picked::First(i))
                .when(*on, |r| r.bg(colors.accent_tint))
                .child(label.clone())
        }))
        .child(
            v_flex()
                .id("lens-pick-rows")
                .max_h(px(340.))
                .overflow_y_scrollbar()
                .children(all.into_iter().take(LISTED).enumerate().map(|(i, c)| {
                    row(ElementId::from(("pick-row", i)), Picked::Channel(c.clone()))
                        .when(current == Some(c.name.as_str()), |r| {
                            r.bg(colors.accent_tint)
                        })
                        .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .child(c.unit.clone()),
                        )
                })),
        )
        .when(count > LISTED, |c| {
            c.child(
                div()
                    .px(px(8.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(format!(
                        "{} more: type to narrow them down.",
                        count - LISTED
                    )),
            )
        })
        .when(count == 0, |c| {
            c.child(
                div()
                    .px(px(8.))
                    .text_color(colors.muted)
                    .child("No channel in this log matches."),
            )
        })
        .into_any_element()
}
