//! Calibrate Temperature Sensors (`std_ms2gentherm`): fit an NTC
//! thermistor's curve and write it as the coolant or intake-air sensor's
//! 32-point calibration (Speeduino's calibration space).
//!
//! The points (temperature, resistance) come from one of the INI's
//! thermistor options or are typed in from a datasheet, three or more; the
//! bias resistor is the divider's other half. The backend fits them
//! (`thermistor_preview`: Steinhart–Hart through the coldest, middle and
//! hottest, each point's error) and samples the fit at the ADC bins this
//! connection uses, which is the curve Write sends. One page instead of
//! React's three-step wizard: points, fit and preview are all visible.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, IconName};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::sensor_calibration::{
    CalibrationWriteResult, ThermPreset, ThermistorPreview,
};
use libretune_core::display_units::Conversion;
use libretune_core::table_grid;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, curve_plot, field_row, icon_button, menu_row, number_field, page_heading,
    primary_button, section_box, section_header, segmented, select_button, PlotData,
};
use crate::units::Units;

/// Points to start from when the INI has no thermistor options: a generic
/// NTC (roughly 2.5 kΩ at 20 °C).
const START: [(f64, f64); 3] = [(-40.0, 100_000.0), (20.0, 2_500.0), (100.0, 200.0)];
const START_BIAS: f64 = 2490.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sensor {
    Coolant,
    Air,
}

struct Row {
    temp: Entity<InputState>,
    ohms: Entity<InputState>,
    _subs: [Subscription; 2],
}

pub struct TempCalView {
    backend: BackendHandle,
    sensor: Sensor,
    presets: Vec<ThermPreset>,
    /// The INI option in use; `None` once points are typed.
    preset: Option<usize>,
    rows: Vec<Row>,
    bias: Option<(Entity<InputState>, Subscription)>,
    /// Points and bias resistor to put in the fields at the next draw, in °C
    /// and Ω.
    refill: Option<(Vec<(f64, f64)>, f64)>,
    /// Set while the fields are filled, so their change events don't count
    /// as typing.
    filling: bool,
    preview: Option<ThermistorPreview>,
    asked: u64,
    problem: Option<String>,
    result: Option<CalibrationWriteResult>,
    writing: bool,
    exported: Option<String>,
}

impl TempCalView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let view = Self {
            backend,
            sensor: Sensor::Coolant,
            presets: Vec::new(),
            preset: None,
            rows: Vec::new(),
            bias: None,
            refill: None,
            filling: false,
            preview: None,
            asked: 0,
            problem: None,
            result: None,
            writing: false,
            exported: None,
        };
        let read = view.backend.run(|b| async move {
            b.list_calibration_presets()
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let presets = read.await.and_then(|r| r).map(|p| p.therm_presets);
            let _ = this.update(cx, |this, cx| {
                this.presets = presets.unwrap_or_default();
                match this.presets.first() {
                    Some(p) => {
                        this.preset = Some(0);
                        this.refill = Some((p.points.clone(), p.bias_resistor));
                    }
                    None => this.refill = Some((START.to_vec(), START_BIAS)),
                }
                cx.notify();
            });
        })
        .detach();
        view
    }

    /// The preferred temperature unit, from °C.
    fn temp_units(cx: &App) -> Option<Conversion> {
        Units::get(cx).conversion("°C")
    }

    fn temp_label(cx: &App) -> &'static str {
        Self::temp_units(cx).map_or("°C", |c| c.units)
    }

    fn input(
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let sub = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && !this.filling {
                // Typed points are no longer the INI option's.
                this.preset = None;
                this.refresh(cx);
            }
        });
        (input, sub)
    }

    fn row(temp_c: f64, ohms: f64, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let shown = Self::temp_units(cx).map_or(temp_c, |c| c.apply(temp_c));
        let (temp, a) = Self::input(table_grid::format_value(shown, 1), window, cx);
        let (ohms, b) = Self::input(table_grid::format_value(ohms, 0), window, cx);
        Row {
            temp,
            ohms,
            _subs: [a, b],
        }
    }

    /// Put waiting points in the fields; needs the window.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((points, bias)) = self.refill.take() else {
            return;
        };
        self.filling = true;
        self.rows = points
            .iter()
            .map(|&(t, r)| Self::row(t, r, window, cx))
            .collect();
        let text = table_grid::format_value(bias, 0);
        match &self.bias {
            Some((input, _)) => input.update(cx, |i, cx| i.set_value(text, window, cx)),
            None => {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                let sub = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && !this.filling {
                        this.preset = None;
                        this.refresh(cx);
                    }
                });
                self.bias = Some((input, sub));
            }
        }
        self.filling = false;
        self.refresh(cx);
    }

    /// The points in the fields, in °C and Ω, and the bias resistor.
    fn read(&self, cx: &App) -> Result<(Vec<(f64, f64)>, f64), String> {
        let conv = Self::temp_units(cx);
        let num = |i: &Entity<InputState>| table_grid::parse_entry(i.read(cx).value().trim()).ok();
        let mut points = Vec::new();
        for (n, row) in self.rows.iter().enumerate() {
            let (Some(t), Some(r)) = (num(&row.temp), num(&row.ohms)) else {
                return Err(format!("Point {} isn't a number.", n + 1));
            };
            points.push((conv.map_or(t, |c| c.unapply(t)), r));
        }
        let bias = self
            .bias
            .as_ref()
            .and_then(|(i, _)| num(i))
            .ok_or("The bias resistor isn't a number.")?;
        Ok((points, bias))
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.result = None;
        self.exported = None;
        let (points, bias) = match self.read(cx) {
            Ok(r) => r,
            Err(e) => {
                self.preview = None;
                self.problem = Some(e);
                cx.notify();
                return;
            }
        };
        if points.len() < 3 {
            self.preview = None;
            self.problem = Some("Enter at least three points.".into());
            cx.notify();
            return;
        }
        self.asked += 1;
        let asked = self.asked;
        let read = self.backend.run(move |b| async move {
            b.thermistor_preview(bias, points)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let preview = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.asked != asked {
                    return;
                }
                match preview {
                    Ok(p) => {
                        this.preview = Some(p);
                        this.problem = None;
                    }
                    Err(e) => {
                        this.preview = None;
                        this.problem = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, preset: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.presets.get(preset) {
            self.preset = Some(preset);
            self.refill = Some((p.points.clone(), p.bias_resistor));
            cx.notify();
        }
    }

    fn add_point(&mut self, cx: &mut Context<Self>) {
        // Keep what's typed; the new point goes at the end.
        let (mut points, bias) = self.read(cx).unwrap_or((Vec::new(), START_BIAS));
        if points.len() != self.rows.len() {
            return;
        }
        points.push((25.0, 2_000.0));
        self.preset = None;
        self.refill = Some((points, bias));
        cx.notify();
    }

    fn remove_point(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.rows.len() {
            self.rows.remove(i);
            self.preset = None;
            self.refresh(cx);
        }
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.preview else {
            return;
        };
        let temps: Vec<f64> = p.curve.iter().map(|r| r.3).collect();
        let sensor = match self.sensor {
            Sensor::Coolant => "clt",
            Sensor::Air => "iat",
        }
        .to_string();
        self.writing = true;
        self.problem = None;
        self.result = None;
        let written = self.backend.run(move |b| async move {
            b.write_temperature_calibration(sensor, temps)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                match result {
                    Ok(r) => this.result = Some(r),
                    Err(e) => this.problem = Some(format!("Couldn't write the calibration: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Save the 32-point curve as CSV, where the user picks.
    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.preview else {
            return;
        };
        let mut csv = String::from("adc,volts,resistance_ohms,temperature_c\n");
        for &(adc, volts, ohms, temp) in &p.curve {
            csv.push_str(&format!("{adc},{volts:.3},{ohms:.1},{temp:.2}\n"));
        }
        let folder = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&folder, Some("thermistor-curve.csv"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let said = match std::fs::write(&path, csv) {
                Ok(()) => format!("Saved {}.", path.display()),
                Err(e) => format!("Couldn't save the curve: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.exported = Some(said);
                cx.notify();
            });
        })
        .detach();
    }

    fn field(
        &self,
        input: &Entity<InputState>,
        units: &str,
        window: &Window,
        cx: &App,
        lt: &Lt,
    ) -> AnyElement {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        number_field(input, units.to_string(), focused, lt).into_any_element()
    }

    fn plot(&self, cx: &App, lt: &Lt) -> AnyElement {
        let Some(p) = &self.preview else {
            return div().into_any_element();
        };
        let conv = Self::temp_units(cx);
        let shown = |c: f64| conv.map_or(c, |k| k.apply(c));
        // The sensible span of an engine sensor; the rails run off it.
        let (lo, hi) = (shown(-40.0), shown(150.0));
        let fy = |c: f64| (((shown(c) - lo) / (hi - lo)).clamp(0.0, 1.0)) as f32;
        let points: Vec<(f32, f32)> = p
            .curve
            .iter()
            .map(|&(adc, _, _, t)| (adc as f32 / 1023.0, fy(t)))
            .collect();
        let step = if (hi - lo) > 250.0 { 50.0 } else { 25.0 };
        let mut y_ticks = Vec::new();
        let mut v = (lo / step).ceil() * step;
        while v <= hi {
            y_ticks.push((
                ((v - lo) / (hi - lo)) as f32,
                SharedString::from(format!("{v:.0}")),
            ));
            v += step;
        }
        let data = PlotData {
            selected: vec![false; points.len()],
            points,
            x_ticks: (0..=4)
                .map(|i| {
                    let adc = i * 256;
                    (adc as f32 / 1023.0, SharedString::from(format!("{adc}")))
                })
                .collect(),
            y_ticks,
            live: None,
            live_color: None,
        };
        div()
            .h(px(220.))
            .child(curve_plot(data, Rc::new(Cell::new(None)), lt))
            .into_any_element()
    }
}

impl Render for TempCalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fill(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let unit = Self::temp_label(cx);
        let conv = Self::temp_units(cx);
        let small = |s: String, color: Hsla| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(color)
                .child(s)
        };

        let this = cx.entity().downgrade();
        let sensor = segmented(
            "temp-sensor",
            vec![("Coolant", Sensor::Coolant), ("Intake air", Sensor::Air)],
            self.sensor,
            &lt,
            move |s, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.sensor = s;
                    v.result = None;
                    cx.notify();
                });
            },
        );

        let shown = match self.preset.and_then(|i| self.presets.get(i)) {
            Some(p) => p.name.clone(),
            None => "Typed points".to_string(),
        };
        let names: Vec<String> = self.presets.iter().map(|p| p.name.clone()).collect();
        let this = cx.entity().downgrade();
        let lt2 = lt.clone();
        let picker = select_button("therm-preset", shown)
            .disabled(names.is_empty())
            .dropdown_menu(move |popup, _, _| {
                names
                    .iter()
                    .enumerate()
                    .fold(popup.max_h(px(360.)), |popup, (i, name)| {
                        let this = this.clone();
                        popup.item(menu_row(name.clone(), &lt2).on_click(move |_, _, cx| {
                            let _ = this.update(cx, |v, cx| v.pick(i, cx));
                        }))
                    })
            });

        let setup = v_flex()
            .py(px(4.))
            .child(field_row("Sensor", sensor, true, false, &lt))
            .child(field_row("Thermistor", picker, false, false, &lt))
            .children(self.bias.as_ref().map(|(input, _)| {
                field_row(
                    "Bias resistor",
                    self.field(input, "Ω", window, cx, &lt),
                    false,
                    false,
                    &lt,
                )
            }));

        // Each point: temperature, resistance, the fit's error there.
        let errors = self.preview.as_ref().map(|p| p.errors.clone());
        let can_remove = self.rows.len() > 3;
        let mut points = v_flex()
            .p(px(16.))
            .gap(px(8.))
            .child(section_header("Points", &lt));
        for (i, row) in self.rows.iter().enumerate() {
            let error = errors.as_ref().and_then(|e| e.get(i)).map(|e| {
                // A difference: scale only.
                let e = conv.map_or(*e, |c| c.apply(*e) - c.apply(0.0));
                format!(
                    "fit {}{} {unit}",
                    if e >= 0.0 { "+" } else { "" },
                    table_grid::format_value(e, 1)
                )
            });
            points = points.child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .child(self.field(&row.temp, unit, window, cx, &lt)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(self.field(&row.ohms, "Ω", window, cx, &lt)),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .children(error),
                    )
                    .child(
                        icon_button(("therm-remove", i), IconName::Close, "Remove this point")
                            .disabled(!can_remove)
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_point(i, cx))),
                    ),
            );
        }
        points = points.child(
            h_flex().child(
                button("therm-add", "Add Point")
                    .on_click(cx.listener(|this, _, _, cx| this.add_point(cx))),
            ),
        );

        let fit = self.preview.as_ref().map(|p| {
            let mean = conv.map_or(p.mean_error, |c| c.apply(p.mean_error) - c.apply(0.0));
            format!(
                "Steinhart–Hart A {:.6e} · B {:.6e} · C {:.6e} · mean error {} {unit}. \
                 Fitted through the coldest, middle and hottest points; {} ADC bins{}.",
                p.a,
                p.b,
                p.c,
                table_grid::format_value(mean, 2),
                p.curve.len(),
                if p.connected {
                    if p.modern_protocol {
                        " (CRC protocol)"
                    } else {
                        " (legacy protocol)"
                    }
                } else {
                    " (legacy protocol until connected)"
                }
            )
        });

        let body = v_flex()
            .gap(px(16.))
            .child(section_box(&lt).child(setup))
            .child(section_box(&lt).child(points))
            .child(
                section_box(&lt).child(
                    v_flex()
                        .p(px(16.))
                        .gap(px(10.))
                        .child(section_header("Curve", &lt))
                        .child(self.plot(cx, &lt))
                        .children(fit.map(|f| small(f, colors.muted)))
                        .child(
                            h_flex().child(
                                button("therm-export", "Export CSV…")
                                    .disabled(self.preview.is_none())
                                    .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                            ),
                        )
                        .children(self.exported.clone().map(|e| small(e, colors.muted))),
                ),
            )
            .child(small(
                "Write with the engine off. Over the CRC protocol the ECU's copy is read back and \
                 checked; over the legacy protocol it isn't, so check the gauge reads sensibly."
                    .into(),
                colors.muted,
            ))
            .child(
                h_flex().child(
                    primary_button(
                        "therm-write",
                        if self.writing {
                            "Writing…"
                        } else {
                            "Write Calibration"
                        },
                    )
                    .disabled(self.writing || self.preview.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.write(cx))),
                ),
            )
            .children(self.problem.clone().map(|p| small(p, colors.danger)))
            .children(self.result.as_ref().map(|r| {
                if r.verified {
                    small(
                        format!(
                            "Written and checked by reading it back{}.",
                            r.transfer_function
                                .as_ref()
                                .map(|t| format!(": {t}"))
                                .unwrap_or_default()
                        ),
                        colors.ok,
                    )
                } else {
                    small(
                        format!(
                            "Written, but not checked. {}",
                            r.verify_note.clone().unwrap_or_default()
                        ),
                        colors.warn,
                    )
                }
            }));

        v_flex()
            .id("temp-cal-page")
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
                    .child(page_heading(
                        "Calibrate Temperature Sensors",
                        "Fits an NTC thermistor's curve from three or more datasheet points and \
                         writes it to the ECU's calibration space, not the tune.",
                        &lt,
                    ))
                    .child(body),
            )
    }
}
