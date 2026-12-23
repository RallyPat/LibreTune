//! The capture drawn: the whole of it in a strip with the window on
//! screen, the lanes for that window, and the time (or sample) axis.

use super::*;
use crate::ui::side_edge;
use libretune_core::datalog::view::{axis_range, axis_ticks, pan_window, trace, zoom_window};

/// The lanes' left axis column and the gap on their right.
pub(super) const AXIS_W: f32 = 56.;
const RIGHT_W: f32 = 16.;
const STRIP_H: f32 = 64.;

/// A bar: x from, x to, value, colour.
type Bar = (f64, f64, f64, Hsla);
/// A line: points, colour, drawn as steps.
type Line = (Vec<(f64, f32)>, Hsla, bool);

/// One lane, ready to paint.
struct LaneDraw {
    /// The header chips: name, value at the cursor, units, colour.
    chips: Vec<(String, String, String, Hsla)>,
    range: (f64, f64),
    /// Top, middle and bottom labels.
    labels: [String; 3],
    /// Its share of the height.
    weight: f32,
    /// A shaded band across (from, to), in the lane's units.
    band: Option<(f64, f64)>,
    /// Bars: x from, x to, value, colour.
    bars: Vec<Bar>,
    /// Lines: points, colour; drawn as steps when the flag is set.
    lines: Vec<Line>,
    /// A level across the lane (a threshold), dimmer.
    level: Option<f64>,
}

impl LaneDraw {
    fn new(range: (f64, f64), weight: f32) -> Self {
        let mid = (range.0 + range.1) / 2.0;
        Self {
            chips: Vec::new(),
            range,
            labels: [axis_label(range.1), axis_label(mid), axis_label(range.0)],
            weight,
            band: None,
            bars: Vec::new(),
            lines: Vec::new(),
            level: None,
        }
    }
}

impl TriggerView {
    pub(super) fn capture_page(
        &self,
        logger: &DiagnosticLogger,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shot) = self.shot() else {
            return div().into_any_element();
        };
        let kind = Kind::of(logger);
        let width = self
            .plot
            .get()
            .map_or(900, |b| f32::from(b.size.width).max(50.0) as usize);
        let lanes = match kind {
            Kind::Tooth => self.tooth_lanes(shot, width, lt, cx),
            Kind::Composite | Kind::Scope => self.field_lanes(shot, kind, width, lt),
        };
        let marks = self.marks(shot, kind);
        let colors = lt.colors;
        let plot = self.plot.clone();
        let window = shot.window;
        let cursor = shot.cursor;
        let count = lanes.len();
        let lanes: Vec<AnyElement> = lanes
            .into_iter()
            .enumerate()
            .map(|(i, lane)| {
                let last = i + 1 == count;
                lane_element(i, lane, window, cursor, &marks, last, plot.clone(), lt)
                    .into_any_element()
            })
            .collect();
        h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.overview_strip(shot, kind, lt, cx))
                    .child(
                        v_flex()
                            .id("trigger-lanes")
                            .flex_1()
                            .min_h_0()
                            .cursor_crosshair()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, e: &MouseDownEvent, _, _| {
                                    if let Some(shot) = this.shot() {
                                        this.press = Some(Press::Lanes {
                                            x: e.position.x,
                                            window: shot.window,
                                        });
                                    }
                                }),
                            )
                            .on_scroll(
                                cx.listener(|this, e: &ScrollEvent, _, cx| this.wheel(e, cx)),
                            )
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                                this.hover(e.position.x, cx)
                            }))
                            .children(lanes),
                    )
                    .child(x_axis(shot, cursor, lt)),
            )
            .when(self.side_fold.drawn(&self.side), |page| {
                let me = cx.entity().downgrade();
                let reset = me.clone();
                page.child(
                    self.side_fold.wrap(
                        "trigger-side-reveal",
                        self.side.width,
                        div()
                            .relative()
                            .w(px(self.side.width))
                            .when(!self.side_fold.moving(), |c| c.max_w(relative(0.6)))
                            .flex_shrink_0()
                            .h_full()
                            .border_l_1()
                            .border_color(colors.border)
                            .bg(colors.panel)
                            .child(
                                div()
                                    .id("trigger-panel")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .child(self.panel(logger, shot, lt, cx)),
                            )
                            .child(side_edge(
                                "trigger-side-edge",
                                matches!(self.press, Some(Press::Side(_))),
                                lt,
                                move |x, _, cx| {
                                    let _ = me.update(cx, |this, cx| {
                                        this.press =
                                            Some(Press::Side(SideDrag::start(x, &this.side)));
                                        cx.notify();
                                    });
                                },
                                move |_, cx| {
                                    let _ = reset.update(cx, |this, cx| {
                                        this.side.width = SideColumn::default().width;
                                        cx.notify();
                                    });
                                },
                            )),
                    ),
                )
            })
            .into_any_element()
    }

    /// A tooth log's lanes: a bar per tooth, then the speed each gives.
    fn tooth_lanes(&self, shot: &Shot, width: usize, lt: &Lt, cx: &App) -> Vec<LaneDraw> {
        let colors = lt.colors;
        let wheel = self.wheel_now(cx);
        let c = &shot.capture;
        let Some(sum) = &shot.tooth else {
            return Vec::new();
        };
        let (t0, t1) = shot.window;
        let times = &c.tooth_us;
        // The teeth on screen, one either side.
        let first = c.x.partition_point(|&x| x < t0);
        let last =
            c.x.partition_point(|&x| x <= t1 + times.last().copied().unwrap_or(0.0) / 1000.0);
        let (first, last) = (first.saturating_sub(1), (last + 1).min(times.len()));
        let colour = |i: usize| {
            if sum.odd.binary_search(&i).is_ok() {
                colors.danger
            } else if sum.gaps.binary_search(&i).is_ok() {
                colors.warn
            } else {
                colors.series[0]
            }
        };
        let rank = |c: Hsla| {
            if c == colors.danger {
                2
            } else if c == colors.warn {
                1
            } else {
                0
            }
        };
        let mut bars: Vec<Bar> = Vec::new();
        let dense = last.saturating_sub(first) > width / 2;
        if dense {
            // Many teeth a pixel: the longest (and the worst) of each column.
            let mut cols: Vec<Option<(f64, Hsla)>> = vec![None; width + 1];
            for i in first..last {
                let mid = c.x[i] - times[i] / 2000.0;
                let col = (((mid - t0) / (t1 - t0)) * width as f64).floor();
                if col < 0.0 || col > width as f64 {
                    continue;
                }
                let slot = &mut cols[col as usize];
                let (v, k) = (times[i], colour(i));
                *slot = Some(match *slot {
                    Some((pv, pk)) => (pv.max(v), if rank(k) > rank(pk) { k } else { pk }),
                    None => (v, k),
                });
            }
            let per = (t1 - t0) / width as f64;
            for (col, slot) in cols.into_iter().enumerate() {
                if let Some((v, k)) = slot {
                    let x0 = t0 + col as f64 * per;
                    bars.push((x0, x0 + per * 0.8, v, k));
                }
            }
        } else {
            for i in first..last {
                let (start, end) = (c.x[i] - times[i] / 1000.0, c.x[i]);
                let pad = (end - start) * 0.15;
                bars.push((start + pad, end - pad, times[i], colour(i)));
            }
        }
        let top = sum.gap_us.unwrap_or(sum.longest_us).max(sum.longest_us);
        let range = axis_range(0.0, top * 1.1);
        let mut teeth = LaneDraw::new((0.0, range.1), 2.0);
        teeth.band = (sum.mean_us > 0.0).then(|| {
            let spread = sum.mean_us * sum.variability_pct / 100.0;
            (sum.mean_us - spread, sum.mean_us + spread)
        });
        teeth.bars = bars;
        let at = shot.cursor.and_then(|x| tooth_at(c, x));
        teeth.chips.push((
            "Tooth time".into(),
            at.map_or("–".into(), |i| group(times[i])),
            "µs".into(),
            colors.series[0],
        ));
        if let Some(g) = sum.gap_us {
            teeth
                .chips
                .push(("Gap".into(), group(g), "µs".into(), colors.warn));
        }

        // The speed each tooth gives, odd teeth left out.
        let mut xs = Vec::new();
        let mut rpms = Vec::new();
        for i in first..last {
            if sum.odd.binary_search(&i).is_ok() {
                continue;
            }
            if let Some(r) = sum.tooth_rpm(times, i, wheel) {
                xs.push(c.x[i] - times[i] / 2000.0);
                rpms.push(r as f32);
            }
        }
        let (lo, hi) = rpms
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &r| {
                (lo.min(f64::from(r)), hi.max(f64::from(r)))
            });
        let speed_range = if lo.is_finite() {
            let pad = ((hi - lo) * 0.15).max(20.0);
            axis_range(lo - pad, hi + pad)
        } else {
            (0.0, 1000.0)
        };
        let mut speed = LaneDraw::new(speed_range, 1.0);
        speed
            .lines
            .push((trace(&xs, &rpms, t0, t1, width), colors.series[2], false));
        speed.chips.push((
            "Speed from each tooth".into(),
            at.and_then(|i| sum.tooth_rpm(times, i, wheel))
                .map_or("–".into(), group),
            "rpm".into(),
            colors.series[2],
        ));
        vec![teeth, speed]
    }

    /// A composite or scope capture: a lane per field not switched off.
    fn field_lanes(&self, shot: &Shot, kind: Kind, width: usize, lt: &Lt) -> Vec<LaneDraw> {
        let colors = lt.colors;
        let c = &shot.capture;
        let (t0, t1) = shot.window;
        let at = shot.cursor.and_then(|x| c.index_at(x));
        c.lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| !self.hidden.contains(&l.name))
            .map(|(i, lane)| {
                let color = colors.series[i % colors.series.len()];
                let values: Vec<f32> = lane.values.iter().map(|&v| v as f32).collect();
                let points = trace(&c.x, &values, t0, t1, width);
                let (range, value) = if lane.flag {
                    let v = at.and_then(|i| lane.values.get(i)).map_or("–".into(), |v| {
                        if *v >= 0.5 { "high" } else { "low" }.to_string()
                    });
                    ((-0.25, 1.25), v)
                } else {
                    let (lo, hi) = lane.range().unwrap_or((0.0, 1.0));
                    let v = at
                        .and_then(|i| lane.values.get(i))
                        .map_or("–".into(), |v| format!("{v:.2}"));
                    (axis_range(lo.min(0.0), hi.max(lo + 1e-6)), v)
                };
                let mut draw = LaneDraw::new(range, 1.0);
                if lane.flag {
                    draw.labels = ["1".into(), String::new(), "0".into()];
                }
                draw.lines
                    .push((points, color, lane.flag || kind == Kind::Composite));
                draw.chips
                    .push((lane.label.clone(), value, units_of(lane), color));
                draw
            })
            .collect()
    }

    /// Strong lines across the lanes, with a label in the last: where each
    /// revolution starts (tooth logs).
    fn marks(&self, shot: &Shot, kind: Kind) -> Vec<(f64, String)> {
        let (t0, t1) = shot.window;
        match (kind, &shot.tooth) {
            (Kind::Tooth, Some(sum)) => {
                let c = &shot.capture;
                let shown: Vec<_> = sum
                    .gaps
                    .iter()
                    .filter_map(|&g| {
                        let x = *c.x.get(g)?;
                        (t0..=t1).contains(&x).then_some((x, g))
                    })
                    .collect();
                // Too many to label: lines only, at a readable spacing.
                if shown.len() > 24 {
                    return Vec::new();
                }
                shown
                    .into_iter()
                    .map(|(x, g)| {
                        let rev = sum
                            .places
                            .get(g + 1)
                            .copied()
                            .flatten()
                            .map(|p| format!("rev {}", p.rev))
                            .unwrap_or_default();
                        (x, rev)
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The whole capture in a strip, the window on screen framed.
    fn overview_strip(
        &self,
        shot: &Shot,
        kind: Kind,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = lt.colors;
        let c = &shot.capture;
        let whole = c.extent();
        let line: Vec<(f64, f32)> = match (kind, &shot.tooth) {
            (Kind::Tooth, Some(sum)) => {
                let wheel = self.wheel_now(cx);
                let (xs, rpm): (Vec<f64>, Vec<f32>) = (0..c.tooth_us.len())
                    .filter(|i| sum.odd.binary_search(i).is_err())
                    .filter_map(|i| Some((c.x[i], sum.tooth_rpm(&c.tooth_us, i, wheel)? as f32)))
                    .unzip();
                trace(&xs, &rpm, whole.0, whole.1, 600)
            }
            _ => match c.lanes.first() {
                // On/off levels: rising edges in each slice, so the strip
                // shows the speed and the gaps over any capture's length.
                Some(l) if l.flag => {
                    // Each slice as a flat step across its width, so the
                    // strip runs end to end.
                    let slices = c.edges_per_slice(&l.name, 240);
                    let half = (whole.1 - whole.0) / slices.len().max(1) as f64 / 2.0;
                    slices
                        .into_iter()
                        .flat_map(|(x, n)| [(x - half, n as f32), (x + half, n as f32)])
                        .collect()
                }
                Some(l) => {
                    let v: Vec<f32> = l.values.iter().map(|&v| v as f32).collect();
                    trace(&c.x, &v, whole.0, whole.1, 600)
                }
                None => Vec::new(),
            },
        };
        let (lo, hi) = line
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.1), hi.max(p.1))
            });
        // Counts rise from 0.
        let counted = kind != Kind::Tooth && c.lanes.first().is_some_and(|l| l.flag);
        let lo = if counted { 0.0 } else { lo };
        let (lo, hi) = if lo.is_finite() && hi > lo {
            let pad = (hi - lo) * 0.1;
            (lo - pad, hi + pad)
        } else {
            (lo - 1.0, lo + 1.0)
        };
        let odd: Vec<f64> = shot
            .tooth
            .as_ref()
            .map(|s| s.odd.iter().filter_map(|&i| c.x.get(i).copied()).collect())
            .unwrap_or_default();
        let win = shot.window;
        let drawn = self.overview.clone();
        let right = self.overview_side(shot, kind, lt, cx);
        h_flex()
            .h(px(STRIP_H))
            .flex_shrink_0()
            .bg(colors.chrome)
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .w(px(AXIS_W))
                    .h_full()
                    .pt(px(8.))
                    .pr(px(6.))
                    .text_size(lt.text(text::CAPTION))
                    .text_color(colors.faint)
                    .text_right()
                    .line_height(relative(1.3))
                    .child("Whole capture"),
            )
            .child(
                div()
                    .id("trigger-overview")
                    .relative()
                    .flex_1()
                    .h_full()
                    .py(px(8.))
                    .mr(px(RIGHT_W))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| this.press_overview(e, cx)),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| drawn.set(Some(bounds)),
                            move |b, _, window, _| {
                                let span = (whole.1 - whole.0).max(1e-9);
                                let x_of = |t: f64| {
                                    b.origin.x + b.size.width * (((t - whole.0) / span) as f32)
                                };
                                let y_of = |v: f32| {
                                    b.origin.y
                                        + b.size.height
                                            * (1.0 - ((v - lo) / (hi - lo))).clamp(0.0, 1.0)
                                };
                                if line.len() > 1 {
                                    let mut area = PathBuilder::fill();
                                    area.move_to(point(x_of(line[0].0), b.bottom()));
                                    for &(t, v) in &line {
                                        area.line_to(point(x_of(t), y_of(v)));
                                    }
                                    area.line_to(point(x_of(line[line.len() - 1].0), b.bottom()));
                                    area.close();
                                    if let Ok(p) = area.build() {
                                        window.paint_path(p, colors.accent_tint);
                                    }
                                    stroke(
                                        window,
                                        line.iter().map(|&(t, v)| point(x_of(t), y_of(v))),
                                        1.0,
                                        colors.muted,
                                    );
                                }
                                for &t in &odd {
                                    let x = x_of(t);
                                    window.paint_quad(fill(
                                        Bounds::from_corners(
                                            point(x - px(1.), b.top() - px(4.)),
                                            point(x + px(1.), b.bottom() + px(4.)),
                                        ),
                                        colors.danger,
                                    ));
                                }
                                let (x0, x1) = (
                                    x_of(win.0.max(whole.0)).clamp(b.left(), b.right()),
                                    x_of(win.1.min(whole.1)).clamp(b.left(), b.right()),
                                );
                                window.paint_quad(quad(
                                    Bounds::from_corners(
                                        point(x0, b.top() - px(2.)),
                                        point(x1.max(x0 + px(3.)), b.bottom() + px(2.)),
                                    ),
                                    px(4.),
                                    colors.accent.opacity(0.08),
                                    px(1.5),
                                    colors.accent,
                                    BorderStyle::Solid,
                                ));
                            },
                        )
                        .size_full(),
                    )
                    .child(self.grip(true, shot, lt, cx))
                    .child(self.grip(false, shot, lt, cx)),
            )
            // Above the side panel, as wide; hidden with it.
            .when(self.side_fold.drawn(&self.side), |strip| {
                strip.child(
                    self.side_fold.wrap(
                        "trigger-strip-reveal",
                        self.side.width,
                        h_flex()
                            .w(px(self.side.width))
                            .when(!self.side_fold.moving(), |c| c.max_w(relative(0.6)))
                            .flex_shrink_0()
                            .h_full()
                            .px(px(12.))
                            .gap(px(8.))
                            .border_l_1()
                            .border_color(colors.border)
                            .child(right),
                    ),
                )
            })
    }

    /// Beside the strip: the odd teeth to step through, or the extent.
    fn overview_side(
        &self,
        shot: &Shot,
        kind: Kind,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = lt.colors;
        let whole = shot.capture.extent();
        let at_whole = (shot.window.1 - shot.window.0) >= (whole.1 - whole.0) - 1e-9;
        let fit = button("trigger-fit", "Whole Capture")
            .disabled(at_whole)
            .on_click(cx.listener(|this, _, _, cx| this.fit(cx)));
        let line = |top: String, bottom: String, dot: Option<Hsla>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .text_size(lt.text(text::SMALL))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .children(dot.map(crate::ui::dot))
                        .child(div().truncate().child(top)),
                )
                .child(
                    div()
                        .text_color(colors.faint)
                        .font_family(text::NUM_FONT)
                        .truncate()
                        .child(bottom),
                )
        };
        match (kind, &shot.tooth) {
            (Kind::Tooth, Some(sum)) if self.running.is_none() => {
                let n = sum.odd.len();
                let shown_revs = {
                    let rev_of = |x: f64| {
                        tooth_at(&shot.capture, x)
                            .and_then(|i| sum.places.get(i).copied().flatten())
                            .map(|p| p.rev)
                    };
                    match (rev_of(shot.window.0), rev_of(shot.window.1)) {
                        (Some(a), Some(b)) => format!("revs {a}–{b} of {}", sum.revs.len()),
                        _ => format!("{} revs", sum.revs.len()),
                    }
                };
                let top = match (n, shot.odd_at) {
                    (0, _) => "No odd teeth".to_string(),
                    (n, Some(i)) => format!("Odd tooth · {} of {n}", i + 1),
                    (1, None) => "1 odd tooth".to_string(),
                    (n, None) => format!("{n} odd teeth"),
                };
                h_flex()
                    .flex_1()
                    .gap(px(8.))
                    .when(n > 0, |r| {
                        r.child(
                            crate::ui::icon_path_button(
                                "trigger-odd-back",
                                icon::CHEVRON_LEFT,
                                "Previous odd tooth",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.step_odd(-1, cx))),
                        )
                        .child(
                            crate::ui::icon_path_button(
                                "trigger-odd-next",
                                icon::CHEVRON_RIGHT,
                                "Next odd tooth",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.step_odd(1, cx))),
                        )
                    })
                    .child(line(top, shown_revs, (n > 0).then_some(colors.danger)))
                    .child(fit)
                    .into_any_element()
            }
            _ => {
                let c = &shot.capture;
                let (top, bottom) = if c.timed {
                    (
                        format!("{} records", group(c.x.len() as f64)),
                        format!("{} shown", span_text(shot.window)),
                    )
                } else {
                    (
                        format!("{} samples", group(c.x.len() as f64)),
                        format!(
                            "{}–{} shown",
                            group(shot.window.0.max(0.0)),
                            group(shot.window.1)
                        ),
                    )
                };
                h_flex()
                    .flex_1()
                    .gap(px(8.))
                    .child(line(top, bottom, None))
                    .child(fit)
                    .into_any_element()
            }
        }
    }

    /// A grip on one end of the strip's window: dragged, it moves that end.
    fn grip(&self, start: bool, shot: &Shot, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let whole = shot.capture.extent();
        let at = if start { shot.window.0 } else { shot.window.1 };
        let share = ((at - whole.0) / (whole.1 - whole.0).max(f64::EPSILON)) as f32;
        crate::ui::window_grip(
            if start {
                "trigger-grip-start"
            } else {
                "trigger-grip-end"
            },
            if start {
                "trigger-grip-start"
            } else {
                "trigger-grip-end"
            },
            share,
            lt,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.press = Some(Press::Grip { start });
            }),
        )
    }

    // ---- moving about ------------------------------------------------------

    pub(super) fn set_window(&mut self, w: (f64, f64), cx: &mut Context<Self>) {
        if let Some(shot) = self.shot_mut() {
            let whole = shot.capture.extent();
            shot.window = libretune_core::datalog::view::keep_inside(w, whole);
            shot.follow = false;
            cx.notify();
        }
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        if let Some(shot) = self.shot_mut() {
            shot.window = shot.capture.extent();
            shot.odd_at = None;
        }
        cx.notify();
    }

    /// Go to the next (or previous) odd tooth: centred, the cursor on it.
    pub(super) fn step_odd(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(shot) = self.shot_mut() else {
            return;
        };
        let Some(sum) = &shot.tooth else {
            return;
        };
        let n = sum.odd.len();
        if n == 0 {
            return;
        }
        let next = match shot.odd_at {
            Some(i) => (i as isize + by).rem_euclid(n as isize) as usize,
            None if by < 0 => n - 1,
            None => 0,
        };
        let i = sum.odd[next];
        let c = &shot.capture;
        let mid = c.x[i] - c.tooth_us[i] / 2000.0;
        let whole = c.extent();
        let mut span = shot.window.1 - shot.window.0;
        if span >= (whole.1 - whole.0) * 0.5 {
            // About three revolutions.
            span = (whole.1 - whole.0) / c.tooth_us.len().max(1) as f64 * 110.0;
        }
        shot.window =
            libretune_core::datalog::view::keep_inside((mid - span / 2.0, mid + span / 2.0), whole);
        shot.cursor = Some(mid);
        shot.odd_at = Some(next);
        shot.follow = false;
        cx.notify();
    }

    fn x_at(&self, x: Pixels) -> Option<f64> {
        let b = self.plot.get()?;
        let shot = self.shot()?;
        let u = f64::from((x - b.origin.x) / b.size.width);
        Some(shot.window.0 + u * (shot.window.1 - shot.window.0))
    }

    fn hover(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.press.is_some() {
            return;
        }
        let at = self.x_at(x);
        if let Some(shot) = self.shot_mut() {
            if shot.cursor != at {
                shot.cursor = at;
                cx.notify();
            }
        }
    }

    fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(16.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let width = self.plot.get().map_or(800.0, |b| f32::from(b.size.width));
        let at = self.x_at(e.position.x);
        let Some(shot) = self.shot() else {
            return;
        };
        let (win, whole) = (shot.window, shot.capture.extent());
        let span = win.1 - win.0;
        let shortest = shortest(&shot.capture);
        let next = if e.modifiers.shift || dx.abs() > dy.abs() {
            let by = if dx.abs() > dy.abs() { dx } else { dy };
            pan_window(win, -f64::from(by / width) * span, whole)
        } else if dy != 0.0 {
            let at = at.unwrap_or((win.0 + win.1) / 2.0);
            zoom_window(win, at, f64::from((-dy / 300.0).exp()), whole, shortest)
        } else {
            return;
        };
        self.set_window(next, cx);
    }

    fn press_overview(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(at) = self.overview_x(e.position.x) else {
            return;
        };
        let Some(shot) = self.shot() else {
            return;
        };
        let (start, end) = shot.window;
        let grab = if (start..=end).contains(&at) {
            at - start
        } else {
            let half = (end - start) / 2.0;
            self.set_window((at - half, at + half), cx);
            half
        };
        self.press = Some(Press::Overview { grab });
    }

    fn overview_x(&self, x: Pixels) -> Option<f64> {
        let b = self.overview.get()?;
        let whole = self.shot()?.capture.extent();
        let u = f64::from((x - b.origin.x) / b.size.width).clamp(0.0, 1.0);
        Some(whole.0 + u * (whole.1 - whole.0))
    }

    pub(super) fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(press) = self.press else {
            return;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            return;
        }
        let grab = match press {
            Press::Side(drag) => {
                self.side.width = drag.width_at(e.position.x);
                cx.notify();
                return;
            }
            Press::Overview { grab } => grab,
            Press::Grip { start } => {
                let (Some(at), Some(shot)) = (self.overview_x(e.position.x), self.shot()) else {
                    return;
                };
                let whole = shot.capture.extent();
                let w = libretune_core::datalog::view::resize_window(
                    shot.window,
                    start,
                    at,
                    whole,
                    shortest(&shot.capture),
                );
                self.set_window(w, cx);
                return;
            }
            Press::Lanes { x, window } => {
                // The capture moves with the pointer.
                let width = self.plot.get().map_or(800.0, |b| f32::from(b.size.width));
                let by = f64::from((e.position.x - x) / px(width)) * (window.1 - window.0);
                if let Some(whole) = self.shot().map(|s| s.capture.extent()) {
                    self.set_window(pan_window(window, -by, whole), cx);
                }
                return;
            }
        };
        let (Some(at), Some(shot)) = (self.overview_x(e.position.x), self.shot()) else {
            return;
        };
        let span = shot.window.1 - shot.window.0;
        self.set_window((at - grab, at - grab + span), cx);
    }
}

/// The shortest window: a 2000th of the capture (edges at high speed are
/// microseconds apart), or a handful of samples.
fn shortest(c: &Capture) -> f64 {
    let whole = c.extent();
    if c.timed {
        ((whole.1 - whole.0) / 2000.0).clamp(0.001, 0.5)
    } else {
        20.0_f64.min(whole.1 - whole.0)
    }
}

/// The tooth under `x` (ms): the one whose time spans it.
pub(super) fn tooth_at(c: &Capture, x: f64) -> Option<usize> {
    let i = c.x.partition_point(|&end| end < x);
    (i < c.x.len()).then_some(i)
}

fn units_of(lane: &libretune_core::diagnostics::capture::Lane) -> String {
    match lane.units.to_ascii_lowercase().as_str() {
        "flag" => String::new(),
        "v" => "V".into(),
        _ => lane.units.clone(),
    }
}

/// How long a window is, said simply: "100 ms", "2.4 s".
fn span_text(w: (f64, f64)) -> String {
    let ms = w.1 - w.0;
    if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn lane_element(
    i: usize,
    lane: LaneDraw,
    window: (f64, f64),
    cursor: Option<f64>,
    marks: &[(f64, String)],
    last: bool,
    plot: Rc<Cell<Option<Bounds<Pixels>>>>,
    lt: &Lt,
) -> impl IntoElement {
    let colors = lt.colors;
    let LaneDraw {
        chips,
        range,
        labels,
        weight,
        band,
        bars,
        lines,
        level,
    } = lane;
    let ticks = axis_ticks(window.0, window.1);
    let mark_x: Vec<f64> = marks.iter().map(|(x, _)| *x).collect();
    let mark_labels: Vec<(f64, String)> = if last { marks.to_vec() } else { Vec::new() };
    let (t0, t1) = window;
    let label_col = v_flex()
        .w(px(AXIS_W))
        .flex_shrink_0()
        .h_full()
        .py(px(6.))
        .pr(px(6.))
        .justify_between()
        .items_end()
        .text_size(lt.text(text::TINY))
        .font_family(text::NUM_FONT)
        .text_color(colors.faint)
        .children(labels.into_iter().map(|l| div().child(l)));
    let chips_row = h_flex()
        .absolute()
        .top(px(6.))
        .left(px(8.))
        .gap(px(6.))
        .children(chips.into_iter().map(|(name, value, unit, color)| {
            h_flex()
                .h(px(22.))
                .px(px(8.))
                .gap(px(6.))
                .rounded(px(6.))
                .bg(colors.chrome)
                .border_1()
                .border_color(colors.border)
                .text_size(lt.text(text::CAPTION))
                .text_color(colors.muted)
                .whitespace_nowrap()
                .child(div().w(px(10.)).h(px(3.)).rounded(px(2.)).bg(color))
                .child(name)
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.text)
                        .child(value),
                )
                .when(!unit.is_empty(), |c| c.child(unit))
        }));
    let labels_row = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(4.))
        .h(px(16.))
        .children(mark_labels.into_iter().map(move |(x, label)| {
            div()
                .absolute()
                .left(relative(((x - t0) / (t1 - t0)) as f32))
                .ml(px(6.))
                .text_size(lt.text(text::TINY))
                .font_family(text::NUM_FONT)
                .text_color(colors.faint)
                .whitespace_nowrap()
                .child(label)
        }));
    h_flex()
        .flex_grow(weight)
        .flex_basis(px(0.))
        .min_h(px(60.))
        .border_b_1()
        .border_color(colors.border)
        .child(label_col)
        .child(
            div()
                .relative()
                .flex_1()
                .h_full()
                .overflow_hidden()
                .bg(colors.panel)
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if i == 0 {
                                plot.set(Some(bounds));
                            }
                        },
                        move |b, _, window, _| {
                            let span = (t1 - t0).max(1e-12);
                            let x_of =
                                |t: f64| b.origin.x + b.size.width * (((t - t0) / span) as f32);
                            let y_of = |v: f64| {
                                b.origin.y
                                    + b.size.height
                                        * (1.0 - ((v - range.0) / (range.1 - range.0)) as f32)
                            };
                            for &t in &ticks {
                                let x = x_of(t);
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(x, b.top()),
                                        point(x + px(1.), b.bottom()),
                                    ),
                                    colors.border,
                                ));
                            }
                            for &t in &mark_x {
                                let x = x_of(t);
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(x, b.top()),
                                        point(x + px(1.), b.bottom()),
                                    ),
                                    colors.border_strong,
                                ));
                            }
                            if let Some((a, z)) = band {
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(b.left(), y_of(z)),
                                        point(b.right(), y_of(a)),
                                    ),
                                    colors.accent_tint,
                                ));
                            }
                            if let Some(v) = level {
                                let y = y_of(v);
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(b.left(), y),
                                        point(b.right(), y + px(1.)),
                                    ),
                                    colors.muted,
                                ));
                            }
                            for &(a, z, v, color) in &bars {
                                let (x0, x1) = (x_of(a), x_of(z));
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(x0, y_of(v)),
                                        point(x1.max(x0 + px(1.)), b.bottom()),
                                    ),
                                    color,
                                ));
                            }
                            for (points, color, step) in &lines {
                                if *step {
                                    let mut path = Vec::with_capacity(points.len() * 2);
                                    for (k, &(t, v)) in points.iter().enumerate() {
                                        if k > 0 {
                                            path.push(point(
                                                x_of(t),
                                                y_of(f64::from(points[k - 1].1)),
                                            ));
                                        }
                                        path.push(point(x_of(t), y_of(f64::from(v))));
                                    }
                                    stroke(window, path.into_iter(), 1.5, *color);
                                } else {
                                    stroke(
                                        window,
                                        points
                                            .iter()
                                            .map(|&(t, v)| point(x_of(t), y_of(f64::from(v)))),
                                        1.5,
                                        *color,
                                    );
                                }
                            }
                            if let Some(t) = cursor.filter(|t| (t0..=t1).contains(t)) {
                                let x = x_of(t);
                                window.paint_quad(fill(
                                    Bounds::from_corners(
                                        point(x, b.top()),
                                        point(x + px(1.5), b.bottom()),
                                    ),
                                    colors.live_ring,
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .child(chips_row)
                .child(labels_row),
        )
        .child(div().w(px(RIGHT_W)).flex_shrink_0())
}

/// The axis under the lanes: the time (or sample) at the ticks, and at
/// the cursor.
fn x_axis(shot: &Shot, cursor: Option<f64>, lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    let (t0, t1) = shot.window;
    let timed = shot.capture.timed;
    let label = move |t: f64| {
        if !timed {
            group(t)
        } else if t1 - t0 < 50.0 {
            format!("{:.2} ms", t)
        } else if t1 - t0 < 2000.0 {
            format!("{:.3} s", t / 1000.0)
        } else {
            format!("{:.1} s", t / 1000.0)
        }
    };
    let at = |t: f64| relative(((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32);
    h_flex()
        .h(px(26.))
        .flex_shrink_0()
        .bg(colors.chrome)
        .child(div().w(px(AXIS_W)).flex_shrink_0())
        .child(
            div()
                .relative()
                .flex_1()
                .h_full()
                .text_size(lt.text(text::TINY))
                .font_family(text::NUM_FONT)
                .text_color(colors.faint)
                .children(axis_ticks(t0, t1).into_iter().map(|t| {
                    div()
                        .absolute()
                        .top(px(6.))
                        .left(at(t))
                        .ml(px(3.))
                        .whitespace_nowrap()
                        .child(label(t))
                }))
                .children(cursor.filter(|t| (t0..=t1).contains(t)).map(|t| {
                    div()
                        .absolute()
                        .top(px(3.))
                        .left(at(t))
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(colors.text)
                        .text_color(colors.bg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .child(label(t))
                })),
        )
        .child(div().w(px(RIGHT_W)).flex_shrink_0())
}

/// An axis end without a needless ".0".
fn axis_label(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.abs() >= 1000.0 {
        group(r)
    } else if r.fract() == 0.0 {
        format!("{r:.0}")
    } else if (r * 10.0).fract() == 0.0 {
        format!("{r:.1}")
    } else {
        format!("{r:.2}")
    }
}

fn stroke(
    window: &mut Window,
    points: impl Iterator<Item = Point<Pixels>>,
    width: f32,
    color: Hsla,
) {
    let mut path = PathBuilder::stroke(px(width));
    let mut any = false;
    for (i, p) in points.enumerate() {
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
            any = true;
        }
    }
    if any {
        if let Ok(p) = path.build() {
            window.paint_path(p, color);
        }
    }
}
