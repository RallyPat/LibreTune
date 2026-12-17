//! The Scatter lens: one channel against another over the samples that
//! pass the filter, each sample a dot, coloured by a third channel if one
//! is picked. Starts as RPM against MAP coloured by AFR (or lambda), as
//! far as the log has them.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::log_lens::log_channel_for;
use libretune_core::datalog::lens::scatter_samples;
use libretune_core::datalog::view::{axis_range, axis_ticks, LogChannel, LogColumns};

use super::filter::thousands;
use super::pick::{channel_picker, OnPick};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::pen::{alpha, Align, Base, Font, Pen};

/// The most dots drawn; more samples are thinned evenly over the log.
const MOST_DOTS: usize = 20_000;
/// The plot's margins: the value labels' column, the time labels' row.
const LEFT: f32 = 60.0;
const BOTTOM: f32 = 40.0;
const TOP: f32 = 16.0;
const RIGHT: f32 = 20.0;
/// A dot's size.
const DOT: f32 = 5.0;
/// The heat scale's steps left out of the dots' colours (too dark).
const DARKEST: usize = 2;

pub struct ScatterLens {
    /// The channels on the X and Y axes and the colour, by name.
    pub x: Option<String>,
    pub y: Option<String>,
    pub color: Option<String>,
    data: Option<Arc<LogColumns>>,
    pass: Option<Arc<Vec<bool>>>,
    /// The channels that change, to pick from; every channel's unit.
    moving: Rc<Vec<LogChannel>>,
    units: HashMap<String, String>,
    /// The dots: x, y and the colour's share of its range (NaN: none).
    dots: Rc<Vec<(f32, f32, f32)>>,
    /// Samples that pass with both values (more than the dots, when
    /// thinned).
    total: usize,
    x_range: (f64, f64),
    y_range: (f64, f64),
    color_range: Option<(f64, f64)>,
    search: Entity<InputState>,
    generation: u64,
}

/// The axes or colour changed: worth saving.
pub struct ScatterChanged;
impl EventEmitter<ScatterChanged> for ScatterLens {}

impl ScatterLens {
    pub fn new(
        picked: Option<(String, String, Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let (x, y, color) = match picked {
            Some((x, y, c)) => (Some(x), Some(y), c),
            None => (None, None, None),
        };
        Self {
            x,
            y,
            color,
            data: None,
            pass: None,
            moving: Rc::default(),
            units: HashMap::new(),
            dots: Rc::default(),
            total: 0,
            x_range: (0.0, 1.0),
            y_range: (0.0, 1.0),
            color_range: None,
            search,
            generation: 0,
        }
    }

    /// The log and the samples that pass. The first time, it picks the
    /// axes it starts with and finds the channels that change.
    pub fn set(
        &mut self,
        data: Arc<LogColumns>,
        pass: Arc<Vec<bool>>,
        channels: Vec<LogChannel>,
        cx: &mut Context<Self>,
    ) {
        let first = self.data.is_none();
        self.data = Some(data.clone());
        self.pass = Some(pass);
        if first {
            self.units = channels
                .iter()
                .map(|c| (c.name.clone(), c.unit.clone()))
                .collect();
            let has = |n: &Option<String>| {
                n.as_ref()
                    .is_some_and(|n| channels.iter().any(|c| &c.name == n))
            };
            // Kept picks the log doesn't have go; the defaults fill in.
            if !has(&self.x) || !has(&self.y) {
                // The roles' channels that move (a dead wideband would
                // colour every dot the same).
                let name = |role: &str| {
                    log_channel_for(&channels, role)
                        .filter(|c| data.column(&c.name).is_some_and(varies))
                        .map(|c| c.name.clone())
                };
                self.x = name("rpm");
                self.y = name("map");
                self.color = name("afr").or_else(|| name("lambda"));
            }
            if !has(&self.color) {
                self.color = None;
            }
            self.generation += 1;
            let generation = self.generation;
            let task = cx.background_executor().spawn(async move {
                channels
                    .into_iter()
                    .filter(|c| {
                        data.column(&c.name).is_some_and(|v| {
                            let mut seen = v.iter().filter(|x| !x.is_nan());
                            seen.next().is_some_and(|first| seen.any(|x| x != first))
                        })
                    })
                    .collect::<Vec<_>>()
            });
            cx.spawn(async move |this, cx| {
                let moving = task.await;
                let _ = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.moving = Rc::new(moving);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.plot();
        cx.notify();
    }

    /// The dots for the axes and colour picked.
    fn plot(&mut self) {
        self.dots = Rc::default();
        self.total = 0;
        self.color_range = None;
        let (Some(data), Some(pass)) = (&self.data, &self.pass) else {
            return;
        };
        let (Some(x), Some(y)) = (
            self.x.as_deref().and_then(|n| data.column(n)),
            self.y.as_deref().and_then(|n| data.column(n)),
        ) else {
            return;
        };
        let (picked, total) = scatter_samples(x, y, pass, MOST_DOTS);
        self.total = total;
        let range = |v: &mut dyn Iterator<Item = f32>| {
            v.filter(|x| !x.is_nan())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x as f64), hi.max(x as f64))
                })
        };
        let (xl, xh) = range(&mut picked.iter().map(|&i| x[i]));
        let (yl, yh) = range(&mut picked.iter().map(|&i| y[i]));
        self.x_range = axis_range(xl, xh);
        self.y_range = axis_range(yl, yh);
        let color = self.color.as_deref().and_then(|n| data.column(n));
        if let Some(c) = color {
            let (lo, hi) = range(&mut picked.iter().map(|&i| c[i]));
            if lo.is_finite() {
                self.color_range = Some((lo, hi));
            }
        }
        let (clo, chi) = self.color_range.unwrap_or((0.0, 1.0));
        self.dots = Rc::new(
            picked
                .iter()
                .map(|&i| {
                    let t = match color {
                        Some(c) if chi > clo => ((c[i] as f64 - clo) / (chi - clo)) as f32,
                        Some(_) => 0.5,
                        None => f32::NAN,
                    };
                    (x[i], y[i], t)
                })
                .collect(),
        );
    }

    fn pick(&mut self, which: u8, channel: Option<LogChannel>, cx: &mut Context<Self>) {
        let name = channel.map(|c| c.name);
        match which {
            0 => self.x = name.or(self.x.take()),
            1 => self.y = name.or(self.y.take()),
            _ => self.color = name,
        }
        self.plot();
        cx.emit(ScatterChanged);
        cx.notify();
    }

    /// A channel's name with its unit: "MAPValue (kPa)".
    fn titled(&self, name: Option<&str>) -> String {
        match name {
            Some(n) => match self.units.get(n).filter(|u| !u.is_empty()) {
                Some(u) => format!("{n} ({u})"),
                None => n.to_string(),
            },
            None => String::new(),
        }
    }
}

impl Render for ScatterLens {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let on = |which: u8| -> OnPick {
            let this = this.clone();
            Rc::new(move |c, _, cx| {
                let _ = this.update(cx, |s, cx| s.pick(which, c, cx));
            })
        };
        let pickers = [
            ("scatter-x", "X", self.x.clone(), None, on(0)),
            ("scatter-y", "Y", self.y.clone(), None, on(1)),
            (
                "scatter-c",
                "Colour",
                self.color.clone(),
                Some("None"),
                on(2),
            ),
        ];
        let count = if self.total > self.dots.len() {
            format!(
                "{} of {} samples drawn",
                thousands(self.dots.len()),
                thousands(self.total)
            )
        } else {
            format!("{} samples", thousands(self.total))
        };
        let legend = self.color_range.map(|(lo, hi)| {
            // A narrow range needs the decimals to tell its ends apart.
            let digits = if hi - lo < 2.0 { 2 } else { 1 };
            let num = move |v: f64| {
                div()
                    .font_family(text::NUM_FONT)
                    .child(format!("{v:.digits$}"))
            };
            h_flex()
                .gap(px(6.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(num(lo))
                .child(
                    h_flex().children(
                        colors.heat[DARKEST..]
                            .iter()
                            .map(|c| div().w(px(16.)).h(px(10.)).bg(*c)),
                    ),
                )
                .child(num(hi))
        });
        let controls = h_flex()
            .flex_shrink_0()
            .px(px(20.))
            .py(px(12.))
            .gap(px(10.))
            .children(
                pickers
                    .into_iter()
                    .map(|(id, what, current, none, on_pick)| {
                        channel_picker(
                            id,
                            what,
                            current.as_deref(),
                            self.moving.clone(),
                            &self.search,
                            none,
                            on_pick,
                            &lt,
                        )
                    }),
            )
            .children(legend)
            .child(div().flex_1())
            .child(
                div()
                    .text_color(colors.muted)
                    .font_family(text::NUM_FONT)
                    .child(count),
            );
        let empty = self.dots.is_empty();
        let (xr, yr) = (self.x_range, self.y_range);
        let painted = self.dots.clone();
        let heat = colors.heat;
        let (grid, label, accent) = (colors.border, colors.muted, colors.accent);
        let x_title = self.titled(self.x.as_deref());
        let y_title = self.titled(self.y.as_deref());
        let size = f32::from(lt.text(text::SMALL));
        let plot = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                let (pw, ph) = ((w - LEFT - RIGHT).max(1.0), (h - TOP - BOTTOM).max(1.0));
                let sx = |v: f64| LEFT + ((v - xr.0) / (xr.1 - xr.0)) as f32 * pw;
                let sy = |v: f64| TOP + ph - ((v - yr.0) / (yr.1 - yr.0)) as f32 * ph;
                let mut pen = Pen::new(bounds, window, cx);
                let (grid, label) = (grid.to_rgb(), label.to_rgb());
                for t in axis_ticks(xr.0, xr.1) {
                    let x = sx(t);
                    pen.line(x, TOP, x, TOP + ph, 1.0, grid);
                    pen.text(
                        &tick(t),
                        x,
                        TOP + ph + 6.0,
                        size,
                        label,
                        Align::Center,
                        Base::Top,
                        Font::PLAIN,
                    );
                }
                for t in axis_ticks(yr.0, yr.1) {
                    let y = sy(t);
                    pen.line(LEFT, y, LEFT + pw, y, 1.0, grid);
                    pen.text(
                        &tick(t),
                        LEFT - 8.0,
                        y,
                        size,
                        label,
                        Align::Right,
                        Base::Middle,
                        Font::PLAIN,
                    );
                }
                pen.text(
                    &x_title,
                    LEFT + pw,
                    h - 2.0,
                    size,
                    label,
                    Align::Right,
                    Base::Bottom,
                    Font::PLAIN,
                );
                pen.text(
                    &y_title,
                    LEFT + 2.0,
                    TOP - 2.0,
                    size,
                    label,
                    Align::Left,
                    Base::Bottom,
                    Font::PLAIN,
                );
                // The heat scale's darkest steps are close to the
                // background: dots use the rest.
                let ramp = &heat[DARKEST..];
                for (x, y, t) in painted.iter() {
                    let fill = if t.is_nan() {
                        alpha(accent.to_rgb(), 0.7)
                    } else {
                        let k = (t.clamp(0.0, 1.0) * (ramp.len() - 1) as f32).round() as usize;
                        alpha(ramp[k].to_rgb(), 0.9)
                    };
                    let (dx, dy) = (sx(*x as f64), sy(*y as f64));
                    pen.round_rect(dx - DOT / 2.0, dy - DOT / 2.0, DOT, DOT, DOT / 2.0, fill);
                }
            },
        )
        .size_full();
        v_flex()
            .size_full()
            .text_size(lt.text(text::ROW))
            .child(controls)
            .child(div().flex_1().min_h_0().px(px(20.)).pb(px(20.)).map(|d| {
                if empty {
                    d.text_color(colors.muted)
                        .child(if self.x.is_none() || self.y.is_none() {
                            "Pick a channel for each axis."
                        } else {
                            "No sample passes the filter with both values."
                        })
                } else {
                    d.child(plot)
                }
            }))
    }
}

/// Whether a channel takes more than one value.
fn varies(v: &[f32]) -> bool {
    let mut seen = v.iter().filter(|x| !x.is_nan());
    seen.next().is_some_and(|first| seen.any(|x| x != first))
}

/// An axis label: no needless decimals.
fn tick(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn axis_labels_drop_needless_decimals() {
        assert_eq!(super::tick(2000.0), "2000");
        assert_eq!(super::tick(12.5), "12.5");
        assert_eq!(super::tick(0.25), "0.25");
        assert_eq!(super::tick(-0.0), "0");
    }
}
