//! The panel beside a capture: what it shows, read for the logger's kind.

use super::*;
use gpui_kit::component::checkbox::Checkbox;

impl TriggerView {
    pub(super) fn panel(
        &self,
        logger: &DiagnosticLogger,
        shot: &Shot,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = match Kind::of(logger) {
            Kind::Tooth => self.tooth_panel(shot, lt, cx),
            Kind::Composite => self.composite_panel(shot, lt),
            Kind::Scope => self.scope_panel(shot, lt, cx),
        };
        v_flex()
            .pb(px(16.))
            .child(body)
            .child(saved_note(shot, self.running.is_some(), lt))
    }

    fn tooth_panel(&self, shot: &Shot, lt: &Lt, cx: &App) -> Div {
        let colors = lt.colors;
        let Some(sum) = &shot.tooth else {
            return div();
        };
        let wheel = self.wheel_now(cx);
        let times = &shot.capture.tooth_us;
        let mut out = v_flex()
            .child(heading("This capture", lt))
            .child(row(
                "Engine speed",
                sum.rpm.map_or("–".into(), group),
                "rpm",
                lt,
            ))
            .child(row("Teeth", group(sum.teeth as f64), "", lt))
            .child(row("Mean tooth", group(sum.mean_us), "µs", lt))
            .child(row(
                "Variability",
                format!("{:.1}", sum.variability_pct),
                "%",
                lt,
            ))
            .child(row("Shortest", group(sum.shortest_us), "µs", lt))
            .child(row("Longest", group(sum.longest_us), "µs", lt));
        if let Some(g) = sum.gap_us {
            out = out.child(row("Gap", group(g), "µs", lt));
        }
        if let Some(r) = sum.gap_ratio {
            out = out.child(row("Gap ÷ tooth", format!("{r:.2}"), "×", lt));
        }

        // What the pattern says.
        out = out.child(heading("Pattern checks", lt));
        let want = wheel.map(|w| w.per_rev());
        let wrong = sum.wrong_revs(wheel);
        let gaps_line = match (sum.gaps.len(), sum.usual_per_rev, wheel) {
            (_, _, Some(w)) if w.missing == 0 => {
                (Mark::Plain, "No missing teeth on this wheel".to_string())
            }
            (0, _, _) => (Mark::Warn, "No missing-tooth gap found".to_string()),
            (_, Some(n), _) => (Mark::Good, format!("A gap every {} teeth", group(n as f64))),
            (n, None, _) => (Mark::Plain, format!("{n} gaps")),
        };
        out = out.child(check(gaps_line.0, gaps_line.1, lt));
        if !sum.revs.is_empty() {
            let (tone, text) = match (wrong.len(), want.or(sum.usual_per_rev)) {
                (0, Some(n)) => (
                    Mark::Good,
                    format!("All {} revolutions have {n} teeth", sum.revs.len()),
                ),
                (k, Some(n)) => (
                    Mark::Bad,
                    format!("{k} of {} revolutions don't have {n} teeth", sum.revs.len()),
                ),
                (_, None) => (Mark::Plain, format!("{} revolutions", sum.revs.len())),
            };
            out = out.child(check(tone, text, lt));
        }
        out = out.child(check(
            if sum.odd.is_empty() {
                Mark::Good
            } else {
                Mark::Bad
            },
            match sum.odd.len() {
                0 => "No odd teeth".to_string(),
                1 => "1 tooth far off its neighbours".to_string(),
                n => format!("{n} teeth far off their neighbours"),
            },
            lt,
        ));
        if let (Some(w), Some(usual)) = (wheel, sum.usual_per_rev) {
            if w.per_rev() != usual && !sum.revs.is_empty() {
                out = out.child(div().px(px(16.)).pt(px(8.)).child(crate::ui::note(
                    format!(
                        "Most revolutions have {usual} teeth, not the {} a {} wheel has. \
                             Check Teeth per rev against the wheel fitted.",
                        w.per_rev(),
                        wheel_text(w)
                    ),
                    lt,
                )));
            }
        }

        // The tooth under the cursor.
        let at = shot.cursor.and_then(|x| plot::tooth_at(&shot.capture, x));
        out = out.child(heading("Under the cursor", lt));
        match at {
            None => out.child(
                div()
                    .px(px(16.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child("Point at a tooth to read it."),
            ),
            Some(i) => {
                let place = sum.places.get(i).copied().flatten();
                let what = if sum.gaps.binary_search(&i).is_ok() {
                    Some(("the gap", Tone::Warn))
                } else if sum.odd.binary_search(&i).is_ok() {
                    Some(("odd", Tone::Danger))
                } else {
                    None
                };
                let title = match place {
                    Some(p) => format!("Tooth {} of rev {}", p.tooth + 1, p.rev),
                    None => format!("Tooth {} (before the first gap)", group(i as f64 + 1.0)),
                };
                out.child(
                    h_flex()
                        .px(px(16.))
                        .pb(px(4.))
                        .gap(px(8.))
                        .text_size(lt.text(text::ROW))
                        .child(title)
                        .children(what.map(|(w, tone)| tag(w, tone, lt))),
                )
                .child(row("Time", group(times[i]), "µs", lt))
                .child(row(
                    "Off its neighbours",
                    sum.off_neighbours(times, i)
                        .map_or("–".into(), |o| format!("{:+.0}", o * 100.0)),
                    "%",
                    lt,
                ))
                .child(row(
                    "Speed it gives",
                    sum.tooth_rpm(times, i, wheel).map_or("–".into(), group),
                    "rpm",
                    lt,
                ))
            }
        }
    }

    fn composite_panel(&self, shot: &Shot, lt: &Lt) -> Div {
        let c = &shot.capture;
        let at = shot.cursor.and_then(|x| c.index_at(x));
        let mut out = v_flex().child(heading("Under the cursor", lt));
        for lane in c.lanes.iter().filter(|l| l.flag) {
            let v = at.and_then(|i| lane.values.get(i)).map_or("–", |v| {
                if *v >= 0.5 {
                    "high"
                } else {
                    "low"
                }
            });
            out = out.child(row(&lane.label, v.to_string(), "", lt));
        }
        if let Some(i) = at {
            out = out.child(row("Time", format!("{:.3}", c.x[i]), "ms", lt));
        }
        let Some(sum) = &shot.composite else {
            return out;
        };
        let rate = (sum.duration_ms > 0.0).then_some(c.x.len() as f64 / (sum.duration_ms / 1000.0));
        out = out
            .child(heading("This capture", lt))
            .child(if sum.duration_ms >= 1000.0 {
                row(
                    "Length",
                    format!("{:.2}", sum.duration_ms / 1000.0),
                    "s",
                    lt,
                )
            } else {
                row("Length", format!("{:.1}", sum.duration_ms), "ms", lt)
            })
            .child(row("Records", group(c.x.len() as f64), "", lt))
            .child(row("Record rate", rate.map_or("–".into(), group), "/s", lt))
            .child(row("Crank edges", group(sum.primary_edges as f64), "", lt))
            .child(row(
                "Crank edges per cam pulse",
                sum.primary_per_secondary
                    .map_or("–".into(), |n| n.to_string()),
                "",
                lt,
            ));
        out = out.child(heading("Pattern checks", lt));
        if c.lane("sync").is_some() {
            out = out.child(match sum.sync_at_ms {
                Some(t) => check(Mark::Good, format!("Sync found at {t:.1} ms"), lt),
                None => check(Mark::Bad, "Sync never found".into(), lt),
            });
            out = match (sum.sync_at_ms, sum.sync_lost) {
                (None, 0) => out,
                (Some(_), 0) => out.child(check(Mark::Good, "Sync never lost after".into(), lt)),
                (_, 1) => out.child(check(Mark::Bad, "Sync lost once".into(), lt)),
                (_, n) => out.child(check(Mark::Bad, format!("Sync lost {n} times"), lt)),
            };
        }
        if c.lane("secLevel").is_some() && sum.primary_per_secondary.is_none() {
            out = out.child(check(Mark::Warn, "No cam pulses seen".into(), lt));
        }
        out.children(order_checks(c, lt))
    }

    fn scope_panel(&self, shot: &Shot, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let c = &shot.capture;
        let at = shot.cursor.and_then(|x| c.index_at(x));
        let mut out = v_flex().child(heading("Inputs", lt));
        for (i, lane) in c.lanes.iter().enumerate() {
            let shown = !self.hidden.contains(&lane.name);
            let name = lane.name.clone();
            out = out.child(
                h_flex()
                    .px(px(16.))
                    .py(px(4.))
                    .gap(px(8.))
                    .child(
                        Checkbox::new(SharedString::from(format!("trigger-lane-{i}")))
                            .checked(shown)
                            .label(lane.label.clone())
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                if *on {
                                    this.hidden.remove(&name);
                                } else {
                                    this.hidden.insert(name.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(px(12.))
                            .h(px(3.))
                            .rounded(px(2.))
                            .bg(colors.series[i % colors.series.len()]),
                    ),
            );
        }
        out = out.child(heading("Under the cursor", lt));
        for lane in c.lanes.iter().filter(|l| !self.hidden.contains(&l.name)) {
            let v = at
                .and_then(|i| lane.values.get(i))
                .map_or("–".into(), |v| format!("{v:.2}"));
            out = out.child(row(&lane.label, v, &units(lane), lt));
        }
        out = out.child(heading("Over the capture", lt));
        for lane in c.lanes.iter().filter(|l| !self.hidden.contains(&l.name)) {
            let (lo, hi) = lane.range().unwrap_or((0.0, 0.0));
            out = out
                .child(row(
                    &format!("{} peak to peak", lane.label),
                    format!("{:.2}", hi - lo),
                    &units(lane),
                    lt,
                ))
                .child(row(
                    "lowest · highest",
                    format!("{lo:.2} · {hi:.2}"),
                    &units(lane),
                    lt,
                ));
        }
        out
    }
}

fn units(lane: &libretune_core::diagnostics::capture::Lane) -> String {
    match lane.units.as_str() {
        "v" => "V".into(),
        u if u.eq_ignore_ascii_case("flag") => String::new(),
        u => u.to_string(),
    }
}

/// How the ECU's times came: out of order, or past its clock's top.
fn order_checks(c: &Capture, lt: &Lt) -> Vec<Div> {
    let mut out = Vec::new();
    if c.out_of_order > 0 {
        out.push(check(
            Mark::Warn,
            match c.out_of_order {
                1 => "1 record came before earlier ones: drawn in time order".into(),
                n => format!(
                    "{} records came before earlier ones: drawn in time order",
                    group(n as f64)
                ),
            },
            lt,
        ));
    }
    if c.wrapped > 0 {
        out.push(check(
            Mark::Plain,
            "The ECU's clock started again from 0 during the capture".into(),
            lt,
        ));
    }
    out
}

/// A panel heading (`.t-section`).
fn heading(title: &str, lt: &Lt) -> Div {
    div()
        .px(px(16.))
        .pt(px(16.))
        .pb(px(6.))
        .text_size(lt.text(text::SECTION))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_string())
}

/// A reading: the label, then the value and its units on the right.
fn row(label: &str, value: String, unit: &str, lt: &Lt) -> Div {
    let colors = lt.colors;
    h_flex()
        .px(px(16.))
        .h(px(26.))
        .gap(px(8.))
        .text_size(lt.text(text::ROW))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(colors.muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .font_family(text::NUM_FONT)
                .text_color(colors.text)
                .child(value),
        )
        .child(
            div()
                .w(px(30.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.faint)
                .child(unit.to_string()),
        )
}

/// How a pattern check came out.
#[derive(Clone, Copy)]
enum Mark {
    Good,
    Warn,
    Bad,
    Plain,
}

/// A pattern check: a coloured dot and what it found.
fn check(tone: Mark, text: String, lt: &Lt) -> Div {
    let colors = lt.colors;
    let color = match tone {
        Mark::Good => colors.ok,
        Mark::Warn => colors.warn,
        Mark::Bad => colors.danger,
        Mark::Plain => colors.faint,
    };
    h_flex()
        .w_full()
        .px(px(16.))
        .py(px(4.))
        .gap(px(10.))
        .items_start()
        .text_size(lt.text(text::ROW))
        .child(div().pt(px(6.)).child(crate::ui::dot(color)))
        .child(div().flex_1().min_w_0().child(text))
}

/// Where the capture is kept.
fn saved_note(shot: &Shot, running: bool, lt: &Lt) -> impl IntoElement {
    let text = match (&shot.path, running) {
        (_, true) => "Saved to the project's logs when the capture ends.".to_string(),
        (Some(p), false) => format!(
            "Saved as {} in the project's logs, under diagnostics.",
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        ),
        (None, false) => "Saving…".to_string(),
    };
    div()
        .px(px(16.))
        .pt(px(18.))
        .child(crate::ui::note(text, lt))
}
