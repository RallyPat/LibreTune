//! The lenses' shared part (PLAN "Logging: one Log tab, four lenses"):
//! the switch between them, the whole log read once a lens needs it, and
//! the filter bar, whose samples-that-pass every lens uses.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::datalog::lens::{passing, STEADY_MAX_PCT, STEADY_WINDOW_S};

use super::{Lens, Timeline, TimelineEvent};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{chip, text_field};

/// How long typing in the filter waits before the samples are sorted again.
const TYPING: Duration = Duration::from_millis(350);

impl Timeline {
    /// Shows another lens; the first one that needs every channel reads
    /// them (a recording, each time: it has grown).
    pub(super) fn set_lens(&mut self, lens: Lens, cx: &mut Context<Self>) {
        if self.lens == lens {
            return;
        }
        self.lens = lens;
        if lens != Lens::Timeline && (self.all.is_none() || self.recording) {
            self.read_all(cx);
        }
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    /// Reads every channel of the log, then sorts its samples by the filter.
    pub(super) fn read_all(&mut self, cx: &mut Context<Self>) {
        if self.reading_all {
            return;
        }
        self.reading_all = true;
        let (backend, path) = (self.backend.clone(), self.path.clone());
        let names: Vec<String> = self.channels.iter().map(|c| c.name.clone()).collect();
        cx.spawn(async move |this, cx| {
            let read = backend
                .run(move |b| async move { b.log_columns(path, names).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.reading_all = false;
                match read {
                    Ok(Ok(data)) => {
                        this.all = Some(Arc::new(data));
                        this.apply_filter(cx);
                    }
                    Ok(Err(e)) => this.lens_error = Some(e.to_string()),
                    Err(e) => this.lens_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Sorts the samples by the filter (away from the UI thread), then
    /// hands them to the lenses.
    pub(super) fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let Some(all) = self.all.clone() else {
            return;
        };
        let filter = self.offer.filter(&self.filter);
        self.filter_gen += 1;
        let generation = self.filter_gen;
        let task = cx
            .background_executor()
            .spawn(async move { passing(&filter, &all) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.filter_gen != generation {
                    return;
                }
                match result {
                    Ok(pass) => {
                        this.pass = Some(Arc::new(pass));
                        this.filter_error = None;
                        this.lenses_changed(cx);
                    }
                    Err(e) => this.filter_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The lenses take the samples that pass now.
    fn lenses_changed(&mut self, cx: &mut Context<Self>) {
        let (Some(all), Some(pass)) = (self.all.clone(), self.pass.clone()) else {
            return;
        };
        if let Some(stats) = &self.stats {
            let channels = self.channels.clone();
            let (all, pass) = (all.clone(), pass.clone());
            stats.update(cx, |s, cx| s.set(all, pass, channels, cx));
        }
        if let Some(scatter) = &self.scatter {
            let channels = self.channels.clone();
            let (all, pass) = (all.clone(), pass.clone());
            scatter.update(cx, |s, cx| s.set(all, pass, channels, cx));
        }
        if let Some(table) = &self.table {
            let channels = self.channels.clone();
            table.update(cx, |s, cx| s.set(all, pass, channels, cx));
        }
    }

    /// Turns a condition on or off.
    fn toggle(&mut self, which: u8, cx: &mut Context<Self>) {
        match which {
            0 => self.filter.steady = !self.filter.steady,
            1 => self.filter.warm = !self.filter.warm,
            _ => self.filter.no_fuel_cut = !self.filter.no_fuel_cut,
        }
        self.apply_filter(cx);
        cx.emit(TimelineEvent::Changed);
        cx.notify();
    }

    /// The filter's text field (made once: it needs the window), holding
    /// the expression the tab was left with.
    pub(super) fn filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter_input.is_some() {
            return;
        }
        let expr = self.filter.expr.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Filter, e.g. rpm > 2000 && tps > 30")
                .default_value(expr)
        });
        cx.subscribe(&input, |this, input, e: &InputEvent, cx| {
            if !matches!(e, InputEvent::Change) {
                return;
            }
            this.filter.expr = input.read(cx).value().to_string();
            this.typing += 1;
            let typing = this.typing;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TYPING).await;
                let _ = this.update(cx, |this, cx| {
                    if this.typing == typing {
                        this.apply_filter(cx);
                        cx.emit(TimelineEvent::Changed);
                    }
                });
            })
            .detach();
        })
        .detach();
        self.filter_input = Some(input);
    }

    /// The filter bar: the conditions, the expression, and how many
    /// samples pass.
    pub(super) fn filter_bar(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let offer = &self.offer;
        let warm = match &offer.warm {
            Some((_, above)) if *above > 100.0 => format!("> {above:.0} °F"),
            _ => "> 70 °C".to_string(),
        };
        let conditions = [
            (
                "Steady throttle",
                format!("ΔTPS < {STEADY_MAX_PCT:.0} %/{STEADY_WINDOW_S} s"),
                self.filter.steady,
                offer
                    .steady
                    .is_none()
                    .then_some("This log has no throttle channel."),
            ),
            (
                "Warm",
                warm,
                self.filter.warm,
                offer
                    .warm
                    .is_none()
                    .then_some("This log has no coolant channel."),
            ),
            (
                "No fuel cut",
                String::new(),
                self.filter.no_fuel_cut,
                offer
                    .fuel_cut
                    .is_none()
                    .then_some("This log has no fuel cut flag."),
            ),
        ];
        let count = match (&self.filter_error, &self.pass) {
            (Some(e), _) => div().text_color(colors.danger).truncate().child(e.clone()),
            (None, Some(pass)) => {
                let passed = pass.iter().filter(|p| **p).count();
                div()
                    .text_color(colors.muted)
                    .font_family(text::NUM_FONT)
                    .whitespace_nowrap()
                    .child(format!(
                        "{} of {} samples pass",
                        thousands(passed),
                        thousands(pass.len())
                    ))
            }
            (None, None) => div(),
        };
        h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(8.))
            .bg(colors.panel)
            .border_b_1()
            .border_color(colors.border)
            .text_size(lt.text(text::CONTROL))
            .children(conditions.into_iter().enumerate().map(
                |(i, (label, detail, on, missing))| {
                    let usable = missing.is_none();
                    chip(
                        ("log-filter", i),
                        label,
                        detail,
                        on,
                        missing.map(SharedString::from),
                        lt,
                    )
                    .when(usable, |c| {
                        c.on_click(cx.listener(move |this, _, _, cx| this.toggle(i as u8, cx)))
                    })
                },
            ))
            .when_some(self.filter_input.as_ref(), |bar, input| {
                bar.child(
                    div()
                        .w(px(300.))
                        .flex_shrink_0()
                        .child(text_field(input, false, lt)),
                )
            })
            .child(div().flex_1().min_w_0().flex().justify_end().child(count))
    }
}

/// A count with thin spaces between thousands: 12 345.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(super::thousands(7), "7");
        assert_eq!(super::thousands(1234), "1\u{202F}234");
        assert_eq!(super::thousands(1234567), "1\u{202F}234\u{202F}567");
    }
}
