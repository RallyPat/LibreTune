//! Tools › Calibrate Throttle Sensor: capture the raw TPS reading with the
//! throttle closed and wide open, and write them to the INI's TPS min/max
//! constants.
//!
//! With the ignition on and the engine off, the page shows the live raw
//! value and the range swept so far; Capture copies the live value into a
//! field (which can also be typed in). Save checks closed < WOT, a sane
//! span and the INI's range in the backend, which writes both constants as
//! a field edit would (Burn keeps them).

use gpui_kit::component::scroll::ScrollableElement as _;
use std::collections::HashMap;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::tps_calibration::TpsCalibrationInfo;
use libretune_core::table_grid;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, field_row, note, number_field, page_heading, primary_button, section_box};

pub enum TpsEvent {
    Written,
}

impl EventEmitter<TpsEvent> for TpsView {}

pub struct TpsView {
    backend: BackendHandle,
    info: Option<Result<TpsCalibrationInfo, String>>,
    closed: Option<Entity<InputState>>,
    wot: Option<Entity<InputState>>,
    _subs: Vec<Subscription>,
    /// The raw reading now, and the lowest and highest seen.
    raw: Option<f64>,
    swept: Option<(f64, f64)>,
    problem: Option<String>,
    notice: Option<String>,
    saving: bool,
}

impl TpsView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            backend,
            info: None,
            closed: None,
            wot: None,
            _subs: Vec::new(),
            raw: None,
            swept: None,
            problem: None,
            notice: None,
            saving: false,
        };
        view.load(cx);
        view
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            b.get_tps_calibration_info()
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let info = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.info = Some(info);
                // New inputs are made at the next draw, with the stored values.
                this.closed = None;
                this.wot = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The live stream: follow the raw TPS channel.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let Some(Ok(info)) = &self.info else {
            return;
        };
        let Some(channel) = &info.adc_channel else {
            return;
        };
        let raw = values.get(channel).copied();
        if let Some(v) = raw {
            self.swept = Some(match self.swept {
                Some((lo, hi)) => (lo.min(v), hi.max(v)),
                None => (v, v),
            });
        }
        if raw.map(f64::round) != self.raw.map(f64::round) {
            self.raw = raw;
            cx.notify();
        }
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(info)) = &self.info else {
            return;
        };
        if self.closed.is_some() {
            return;
        }
        let text = |v: Option<f64>| {
            v.map(|v| table_grid::format_value(v, 0))
                .unwrap_or_default()
        };
        let (min, max) = (text(info.current_min), text(info.current_max));
        let closed = cx.new(|cx| InputState::new(window, cx).default_value(min));
        let wot = cx.new(|cx| InputState::new(window, cx).default_value(max));
        for input in [&closed, &wot] {
            self._subs
                .push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.problem = None;
                        this.notice = None;
                        cx.notify();
                    }
                }));
        }
        self.closed = Some(closed);
        self.wot = Some(wot);
    }

    fn capture(&mut self, wot: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(raw), Some(input)) = (self.raw, if wot { &self.wot } else { &self.closed })
        else {
            return;
        };
        let text = table_grid::format_value(raw, 0);
        input.update(cx, |i, cx| i.set_value(text, window, cx));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(info)) = &self.info else {
            return;
        };
        let (Some(min_c), Some(max_c), Some(closed), Some(wot)) = (
            info.min_constant.clone(),
            info.max_constant.clone(),
            &self.closed,
            &self.wot,
        ) else {
            return;
        };
        let read = |i: &Entity<InputState>| table_grid::parse_entry(i.read(cx).value().trim()).ok();
        let (Some(lo), Some(hi)) = (read(closed), read(wot)) else {
            self.problem = Some("Enter both values as numbers.".into());
            cx.notify();
            return;
        };
        self.saving = true;
        self.problem = None;
        let written = self.backend.run(move |b| async move {
            b.write_tps_calibration(min_c, lo, max_c, hi)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        this.notice = Some(format!(
                            "Saved: closed {} and wide open {}. Burn to keep them.",
                            table_grid::format_value(lo, 0),
                            table_grid::format_value(hi, 0)
                        ));
                        cx.emit(TpsEvent::Written);
                        this.load(cx);
                    }
                    Err(e) => {
                        if libretune_backend::ecu_write::kept(&e) {
                            cx.emit(TpsEvent::Written);
                            this.load(cx);
                        }
                        this.problem = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn value_field(
        &self,
        input: &Option<Entity<InputState>>,
        units: &str,
        window: &Window,
        cx: &App,
        lt: &Lt,
    ) -> AnyElement {
        match input {
            Some(input) => {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                number_field(input, units.to_string(), focused, lt).into_any_element()
            }
            None => div().into_any_element(),
        }
    }
}

impl Render for TpsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        let lt = Lt::get(cx).clone();
        let heading = page_heading(
            "Calibrate Throttle Sensor",
            "Ignition on, engine off. Capture the raw reading with the throttle closed, then wide open.",
            &lt,
        );
        let body: AnyElement = match &self.info {
            None => div().into_any_element(),
            Some(Err(e)) => note(format!("Couldn't read the TPS settings: {e}"), &lt).into_any_element(),
            Some(Ok(info)) if info.min_constant.is_none() || info.max_constant.is_none() => note(
                "This ECU definition has no TPS minimum and maximum to write, so there is nothing to calibrate here.",
                &lt,
            )
            .into_any_element(),
            Some(Ok(info)) => {
                let units = info.units.clone().unwrap_or_default();
                let live = info.adc_channel.is_some();
                let raw_text = self.raw.map_or_else(|| "—".into(), |v| table_grid::format_value(v, 0));
                let capture = |id: &'static str, wot: bool| {
                    button(id, "Capture")
                        .disabled(self.raw.is_none())
                        .on_click(cx.listener(move |this, _, window, cx| this.capture(wot, window, cx)))
                };
                let row = |label: &str, input: &Option<Entity<InputState>>, id: &'static str, wot: bool| {
                    field_row(
                        label.to_string(),
                        h_flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(self.value_field(input, &units, window, cx, &lt)))
                            .when(live, |r| r.child(capture(id, wot))),
                        false,
                        false,
                        &lt)
                };
                let stored = |v: Option<f64>| v.map_or_else(|| "—".to_string(), |v| table_grid::format_value(v, 0));
                v_flex()
                    .gap(px(16.))
                    .child(
                        section_box(&lt).child(
                            v_flex()
                                .py(px(4.))
                                .when(live, |c| {
                                    c.child(field_row(
                                        "Raw reading now",
                                        h_flex()
                                            .gap(px(6.))
                                            .items_baseline()
                                            .child(div().font_family(text::NUM_FONT).font_weight(FontWeight::MEDIUM).child(raw_text))
                                            .child(div().text_size(lt.text(text::SMALL)).text_color(lt.colors.muted).child(units.clone())),
                                        true,
                                        false,
                                        &lt))
                                    .child(field_row(
                                        "Swept so far",
                                        div().font_family(text::NUM_FONT).child(match self.swept {
                                            Some((lo, hi)) => format!(
                                                "{} – {}",
                                                table_grid::format_value(lo, 0),
                                                table_grid::format_value(hi, 0)
                                            ),
                                            None => "—".into(),
                                        }),
                                        true,
                                        false,
                                        &lt))
                                })
                                .child(row("Throttle closed", &self.closed, "tps-cap-closed", false))
                                .child(row("Throttle wide open", &self.wot, "tps-cap-wot", true)),
                        ),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.muted)
                            .child(format!(
                                "Stored now: closed {}, wide open {} ({} and {} in the INI). Allowed {} to {}.{}",
                                stored(info.current_min),
                                stored(info.current_max),
                                info.min_constant.clone().unwrap_or_default(),
                                info.max_constant.clone().unwrap_or_default(),
                                table_grid::format_value(info.min_allowed, 0),
                                table_grid::format_value(info.max_allowed, 0),
                                if live { "" } else { " This ECU definition has no raw TPS channel, so type the values." },
                            )),
                    )
                    .child(
                        h_flex().child(
                            primary_button("tps-save", if self.saving { "Saving…" } else { "Save" })
                                .disabled(self.saving)
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        ),
                    )
                    .children(self.problem.clone().map(|p| {
                        div().text_size(lt.text(text::SMALL)).text_color(lt.colors.danger).child(p)
                    }))
                    .children(self.notice.clone().map(|n| {
                        div().text_size(lt.text(text::SMALL)).text_color(lt.colors.muted).child(n)
                    }))
                    .into_any_element()
            }
        };
        v_flex()
            .id("tps-page")
            .size_full()
            // A wide pane centres the column; tables, curves and the
            // dashboard keep the full width.
            .items_center()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(720.))
                    .gap(px(16.))
                    .pb(px(24.))
                    .child(heading)
                    .child(body),
            )
    }
}
