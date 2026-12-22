//! Motion: the design system's animations. Five kinds, and only these:
//!
//! - **Slide** ([`sliding`]): a selection indicator moves from the old pick
//!   to the new one, resizing on the way (segmented switches, the Settings
//!   sections, the tab underline). [`PANEL`], ease-out.
//! - **Appear** ([`appear`], [`fade_in`] for overlays, [`list_in`] /
//!   [`list_out`] for list rows): something new fades in, rising a few
//!   pixels (a page or tab's content when it changes, banners, overlays,
//!   drop previews); rows a folder adds cascade in 15 ms apart, rows it
//!   removes fade out before they go. [`FAST`].
//! - **Reveal** ([`reveal`]): a panel opens or closes by growing or
//!   shrinking along one axis, its content clipped, not reflowed (the
//!   sidebar). [`PANEL`].
//! - **Fade** ([`fade_text`], [`ring_in`], [`found`]): a label trades colour
//!   with a moving indicator; a picked card or swatch's ring comes on
//!   ([`PANEL`]); a field found by a search is lit, then fades out
//!   ([`FOUND`]).
//! - **Spin** ([`spinner`]): a ring turns for as long as something is under
//!   way with no end known. [`TURN`] a turn, even.
//!
//! Never animated: live values (gauges, readouts, the status bar: data must
//! not lag), hover (instant), table cells. Toasts animate in gpui-kit.
//! GPUI shows every animation's end state when the system asks to reduce
//! motion. Timings are `lt.css`'s `--t-fast` and `--t-panel`.

use std::time::Duration;

use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::icon;

/// Appearing, and hover-scale feedback (`--t-fast`).
pub const FAST: Duration = Duration::from_millis(120);
/// Things that move or resize: a sliding indicator (`--t-panel`).
pub const PANEL: Duration = Duration::from_millis(180);
/// How long a found field stays lit.
pub const FOUND: Duration = Duration::from_millis(1600);
/// One turn of a [`spinner`].
pub const TURN: Duration = Duration::from_millis(900);
/// How far appearing content rises, in px.
const RISE: f32 = 4.;

/// A one-shot animation over `duration` that settles quickly.
pub fn settle(duration: Duration) -> Animation {
    Animation::new(paced(duration)).with_easing(ease_out_quint())
}

/// `duration` as animations run it: debug builds slow every animation by
/// `LIBRETUNE_DEBUG_SLOW_MOTION=<factor>`, to see one (or screenshot it)
/// mid-way. Use it for timers that wait for an animation to end.
pub fn paced(duration: Duration) -> Duration {
    #[cfg(debug_assertions)]
    {
        static FACTOR: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        let factor = *FACTOR.get_or_init(|| {
            std::env::var("LIBRETUNE_DEBUG_SLOW_MOTION")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|f| f.is_finite() && *f > 0.)
                .unwrap_or(1.)
        });
        duration.mul_f32(factor)
    }
    #[cfg(not(debug_assertions))]
    duration
}

/// `from` to `to` at `t` (0 to 1).
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// A colour between `from` and `to` at `t`.
pub fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    // Greys have no meaningful hue: take the other colour's.
    let h_from = if from.s < 0.01 { to.h } else { from.h };
    let h_to = if to.s < 0.01 { h_from } else { to.h };
    Hsla {
        h: lerp(h_from, h_to, t),
        s: lerp(from.s, to.s, t),
        l: lerp(from.l, to.l, t),
        a: lerp(from.a, to.a, t),
    }
}

/// Fades `el` in, rising [`RISE`] px, each time an element with this `key`
/// appears (a new key restarts it: key a page by what it shows). Moves by
/// offset only, so nothing around it shifts.
pub fn appear<E: Styled + IntoElement + 'static>(
    key: impl Into<SharedString>,
    el: E,
) -> AnimationElement<E> {
    el.with_animation(ElementId::Name(key.into()), settle(FAST), |el, t| {
        el.opacity(t).relative().top(px(RISE * (1. - t)))
    })
}

/// How much later each row of a list starts than the one above it.
const STAGGER: Duration = Duration::from_millis(15);
/// Rows after this many start together, so long lists don't drag.
const STAGGERED: usize = 8;

/// How long rows coming in with [`list_in`] take, staggering included.
pub fn list_in_span() -> Duration {
    paced(FAST + STAGGER * STAGGERED as u32)
}

/// How long rows going out with [`list_out`] take: drop them after this.
pub fn list_out_span() -> Duration {
    paced(FAST)
}

/// A list row coming into view (a folder opening): it fades in rising,
/// `index` rows after the first new one, so the rows cascade down.
/// `id` must be new for each change.
pub fn list_in<E: Styled + IntoElement + 'static>(
    id: ElementId,
    index: usize,
    el: E,
) -> AnimationElement<E> {
    let span = FAST + STAGGER * STAGGERED as u32;
    let delay = (STAGGER * index.min(STAGGERED) as u32).as_secs_f32() / span.as_secs_f32();
    let length = FAST.as_secs_f32() / span.as_secs_f32();
    let ease = ease_out_quint();
    el.with_animation(id, Animation::new(paced(span)), move |el, t| {
        let local = ease(((t - delay) / length).clamp(0., 1.));
        el.opacity(local).relative().top(px(-RISE * (1. - local)))
    })
}

/// A list row going out of view (a folder closing): it fades out, rising
/// a little. The caller keeps it for [`list_out_span`], then drops it.
pub fn list_out<E: Styled + IntoElement + 'static>(id: ElementId, el: E) -> AnimationElement<E> {
    el.with_animation(id, settle(FAST), |el, t| {
        el.opacity(1. - t).relative().top(px(-RISE * t))
    })
}

/// Fades `el` in, without moving it: for overlays and other absolutely
/// placed elements, whose offsets [`appear`] would override.
pub fn fade_in<E: Styled + IntoElement + 'static>(
    key: impl Into<SharedString>,
    el: E,
) -> AnimationElement<E> {
    el.with_animation(ElementId::Name(key.into()), settle(FAST), |el, t| {
        el.opacity(t)
    })
}

/// A selection ring coming on: `el`'s border goes from `from` to `to` each
/// time it appears under `key` (render it with this only while selected).
pub fn ring_in<E: Styled + IntoElement + 'static>(
    key: impl Into<SharedString>,
    el: E,
    from: Hsla,
    to: Hsla,
) -> AnimationElement<E> {
    el.with_animation(ElementId::Name(key.into()), settle(PANEL), move |el, t| {
        el.border_color(mix(from, to, t))
    })
}

/// A panel opening (or closing): `el`, `size` px along `axis`, is shown
/// through a clip that grows from nothing to `size` (or shrinks to nothing).
/// The panel keeps its size inside, so its content doesn't reflow. With
/// `from_end` the clip shows the panel's end (a left sidebar's right edge,
/// the one beside the content), so it slides out to the start; without, it
/// shows its start (a right sidebar slides out to the right).
/// The caller keeps rendering a closing panel for [`PANEL`], then drops it;
/// `id` must be new for each open or close.
pub fn reveal(
    id: ElementId,
    axis: Axis,
    size: f32,
    opening: bool,
    from_end: bool,
    el: impl IntoElement,
) -> AnyElement {
    let clip = match axis {
        Axis::Horizontal => h_flex_clip(),
        Axis::Vertical => div().flex().flex_col().overflow_hidden(),
    }
    .flex_shrink_0()
    .when(from_end, |c| c.justify_end())
    .child(el);
    clip.with_animation(id, settle(PANEL), move |c, t| {
        let shown = size * if opening { t } else { 1. - t };
        match axis {
            Axis::Horizontal => c.w(px(shown)).h_full(),
            Axis::Vertical => c.h(px(shown)).w_full(),
        }
    })
    .into_any_element()
}

fn h_flex_clip() -> Div {
    div().flex().flex_row().overflow_hidden()
}

/// Which way a [`sliding`] indicator moves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Where a row (or column) of items is, and which move is running.
struct SlideState {
    /// Each item's start and length along the axis, from the last frame,
    /// relative to the first item.
    spans: Vec<(f32, f32)>,
    at: usize,
    from: Option<usize>,
    run: u64,
}

/// A selection indicator that slides between items. Make one per render
/// with [`sliding`]; attach [`Sliding::measure`] to the items' container
/// (`on_children_prepainted`, the items its only children) and put
/// [`Sliding::piece`] in a `relative()` ancestor whose content starts where
/// the first item does (plus `inset`).
pub struct Sliding {
    key: SharedString,
    state: WeakEntity<SlideState>,
    axis: Axis,
    spans: Vec<(f32, f32)>,
    at: usize,
    from: Option<usize>,
    run: u64,
    measured: bool,
}

/// The indicator for `count` items, `picked` of them selected, remembered
/// under `key` (unique in the window).
pub fn sliding(
    key: impl Into<SharedString>,
    axis: Axis,
    picked: Option<usize>,
    count: usize,
    window: &mut Window,
    cx: &mut App,
) -> Sliding {
    let key = key.into();
    let state = window.use_keyed_state(
        ElementId::Name(format!("{key}-state").into()),
        cx,
        |_, _| SlideState {
            spans: Vec::new(),
            at: picked.unwrap_or(0),
            from: None,
            run: 0,
        },
    );
    if let Some(p) = picked {
        state.update(cx, |s, _| {
            if s.at != p {
                s.from = Some(s.at);
                s.at = p;
                s.run += 1;
            }
        });
    }
    let s = state.read(cx);
    let measured = picked.is_some() && s.spans.len() == count && s.at < count;
    Sliding {
        key,
        axis,
        spans: s.spans.clone(),
        at: s.at,
        from: s.from.filter(|f| *f < s.spans.len()),
        run: s.run,
        measured,
        state: state.downgrade(),
    }
}

impl Sliding {
    /// Whether the items have been measured: until then the picked item
    /// draws its own selected look, and [`Self::piece`] is `None`.
    pub fn measured(&self) -> bool {
        self.measured
    }

    /// Whether item `i` is the one the indicator is leaving or reaching
    /// in the current move (for [`fade_text`]).
    pub fn involves(&self, i: usize) -> bool {
        self.measured && self.from.is_some() && (i == self.at || self.from == Some(i))
    }

    /// The move's id for animations that follow it.
    pub fn id(&self, part: &str) -> ElementId {
        ElementId::NamedInteger(format!("{}-{part}", self.key).into(), self.run)
    }

    /// Records the items' places; give it to `on_children_prepainted`.
    pub fn measure(&self) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        let axis = self.axis;
        move |bounds, _, cx| {
            let along = |b: &Bounds<Pixels>| match axis {
                Axis::Horizontal => (f32::from(b.origin.x), f32::from(b.size.width)),
                Axis::Vertical => (f32::from(b.origin.y), f32::from(b.size.height)),
            };
            let Some(first) = bounds.first().map(along) else {
                return;
            };
            let spans: Vec<(f32, f32)> = bounds
                .iter()
                .map(|b| {
                    let (start, len) = along(b);
                    (start - first.0, len)
                })
                .collect();
            let _ = state.update(cx, |s, _| {
                if s.spans != spans {
                    s.spans = spans;
                }
            });
        }
    }

    /// The indicator: `el` (styled, sized across the axis by the caller)
    /// placed on the picked item, sliding there from the last one. `inset`
    /// is where the first item starts in the `relative()` ancestor.
    pub fn piece(&self, el: Div, inset: f32) -> Option<AnyElement> {
        if !self.measured {
            return None;
        }
        let to = self.spans[self.at];
        let start = self.from.map_or(to, |f| self.spans[f]);
        let axis = self.axis;
        let place = move |el: Div, t: f32| {
            let (pos, len) = (inset + lerp(start.0, to.0, t), lerp(start.1, to.1, t));
            match axis {
                Axis::Horizontal => el.absolute().left(px(pos)).w(px(len)),
                Axis::Vertical => el.absolute().top(px(pos)).h(px(len)),
            }
        };
        Some(if self.from.is_some() {
            el.with_animation(self.id("piece"), settle(PANEL), place)
                .into_any_element()
        } else {
            place(el, 1.).into_any_element()
        })
    }
}

/// `label` fading from `from` to `to` with a move of `slide` (see
/// [`Sliding::involves`]); `part` names it among the move's animations.
pub fn fade_text(
    slide: &Sliding,
    part: &str,
    label: impl IntoElement + 'static,
    from: Hsla,
    to: Hsla,
) -> AnyElement {
    div()
        .child(label)
        .with_animation(slide.id(part), settle(PANEL), move |el, t| {
            el.text_color(mix(from, to, t))
        })
        .into_any_element()
}

/// A field found by a search, lit: an overlay to put over its row (which
/// must be `relative`), `tint` with a 2 px `ring` round it, both fading out
/// over [`FOUND`]. It takes no clicks and moves nothing. Add it under a new
/// `key` each time the field is found, and leave it out once [`FOUND`] has
/// passed.
pub fn found(key: impl Into<SharedString>, tint: Hsla, ring: Hsla) -> AnimationElement<Div> {
    div()
        .absolute()
        .inset_0()
        .rounded(px(6.))
        .border_2()
        .with_animation(
            ElementId::Name(key.into()),
            Animation::new(paced(FOUND)).with_easing(ease_in_out),
            move |el, t| {
                let left = 1. - t;
                el.bg(tint.opacity(left)).border_color(ring.opacity(left))
            },
        )
}

/// Something under way (`.spinner`): a ring, `size` px across, that turns
/// for as long as it's shown. Only for work the app is doing: a step that
/// waits for the user gets a still mark. `id` keeps the turn going when
/// what's beside it changes.
pub fn spinner(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {
    Icon::empty()
        .path(icon::SPINNER)
        .size(px(size))
        .text_color(color)
        .with_animation(id, Animation::new(paced(TURN)).repeat(), |ring, t| {
            ring.transform(Transformation::rotate(percentage(t)))
        })
}

#[cfg(test)]
mod tests {
    use super::{lerp, mix};
    use gpui_kit::Hsla;

    #[test]
    fn values_and_colours_go_from_start_to_end() {
        assert_eq!(lerp(10., 30., 0.), 10.);
        assert_eq!(lerp(10., 30., 0.5), 20.);
        assert_eq!(lerp(10., 30., 1.), 30.);
        let a = Hsla {
            h: 0.5,
            s: 0.,
            l: 0.2,
            a: 1.,
        };
        let b = Hsla {
            h: 0.6,
            s: 0.5,
            l: 0.8,
            a: 1.,
        };
        assert_eq!(mix(a, b, 1.), b);
        assert_eq!(mix(a, b, 0.).l, 0.2);
    }
}
