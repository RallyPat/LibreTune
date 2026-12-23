//! Calibrate AFR Sensor (`std_ms2geno2`): map the wideband controller's
//! 0–5 V output to AFR and write the 1024-point curve to the ECU's
//! calibration space (Speeduino; separate from the tune pages).
//!
//! The curve comes from one of the INI's wideband presets, or from two
//! (volts, AFR) points; a reference correction (one point: offset; two:
//! gain and offset) can go over it. The backend evaluates all of that
//! (`preview_afr_calibration`), so the plotted curve is exactly the one
//! Write sends. The choices are kept in `afr_calibration.json` once
//! written.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::sensor_calibration::{AfrCurve, AfrPreset, CalibrationWriteResult};
use libretune_core::table_grid;
use serde::{Deserialize, Serialize};

use crate::bridge::BackendHandle;
use crate::look::{AppData, Lt};
use crate::theme::text;
use crate::ui::{
    curve_plot, field_row, menu_row, note, number_field, page_heading, primary_button, section_box,
    section_header, segmented, select_button, PlotData,
};

/// What was last written, to start from next time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// The preset's label; `None` for the two-point line or before anything
    /// was written.
    pub preset: Option<String>,
    /// The two-point line was the one written.
    pub line_picked: bool,
    /// Point 1 volts and AFR, point 2 volts and AFR.
    pub line: Option<[f64; 4]>,
    pub correction: Correction,
    /// Measured and expected AFR, for one or two points.
    pub reference: [f64; 4],
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            preset: None,
            line_picked: false,
            line: None,
            correction: Correction::Off,
            reference: [14.2, 14.7, 19.0, 18.25],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Correction {
    #[default]
    Off,
    One,
    Two,
}

fn path(app_data: &Path) -> PathBuf {
    app_data.join("afr_calibration.json")
}

pub fn load(app_data: &Path) -> Saved {
    std::fs::read_to_string(path(app_data))
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub fn save(saved: &Saved, app_data: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(app_data)?;
    let json = serde_json::to_string_pretty(saved).expect("always serializes");
    std::fs::write(path(app_data), json)
}

/// Fields: the two-point line's four, then the reference's four.
const LINE: [&str; 4] = [
    "Point 1 voltage",
    "Point 1 AFR",
    "Point 2 voltage",
    "Point 2 AFR",
];

pub struct AfrCalView {
    backend: BackendHandle,
    saved: Saved,
    presets: Vec<AfrPreset>,
    /// What the INI calls the two-point line ("Custom Linear WB").
    line_label: String,
    /// The preset in use; `None` for the two-point line.
    preset: Option<String>,
    correction: Correction,
    /// Made at the first draw: the line's 4 fields, then the reference's 4.
    inputs: Vec<Entity<InputState>>,
    _subs: Vec<Subscription>,
    curve: Option<AfrCurve>,
    /// Bumped by each preview, so an older answer arriving late is dropped.
    asked: u64,
    loaded: bool,
    problem: Option<String>,
    result: Option<CalibrationWriteResult>,
    writing: bool,
}

impl AfrCalView {
    pub fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let saved = cx
            .try_global::<AppData>()
            .map(|AppData(dir)| load(dir))
            .unwrap_or_default();
        let mut view = Self {
            backend,
            preset: saved.preset.clone(),
            correction: saved.correction,
            saved,
            presets: Vec::new(),
            line_label: "Custom Linear WB".into(),
            inputs: Vec::new(),
            _subs: Vec::new(),
            curve: None,
            asked: 0,
            loaded: false,
            problem: None,
            result: None,
            writing: false,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            b.list_calibration_presets()
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let presets = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.loaded = true;
                match presets {
                    Ok(p) => {
                        if let Some(g) = p
                            .afr_presets
                            .iter()
                            .find(|x| x.generator.as_deref() == Some("linearGenerator"))
                        {
                            this.line_label = g.label.clone();
                        }
                        if this.saved.line.is_none() {
                            if let Some((x_lo, x_hi, y_lo, y_hi)) = p.linear_defaults {
                                this.saved.line = Some([x_lo, y_lo, x_hi, y_hi]);
                            }
                        }
                        // A remembered preset this INI doesn't have (or can't
                        // use) must not stay picked: it would write another curve.
                        let usable = |label: &str| {
                            p.afr_presets.iter().any(|x| x.label == label && x.usable)
                        };
                        if !this.preset.as_deref().is_none_or(usable) {
                            this.preset = None;
                        }
                        if !this.saved.line_picked && this.preset.is_none() {
                            this.preset = p
                                .afr_presets
                                .iter()
                                .find(|x| x.usable && x.generator.is_none())
                                .map(|x| x.label.clone());
                        }
                        this.presets = p.afr_presets;
                    }
                    Err(e) => {
                        this.preset = None;
                        this.problem =
                            Some(format!("Couldn't read the INI's wideband presets: {e}"));
                    }
                }
                this.preview(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.inputs.is_empty() || !self.loaded {
            return;
        }
        let line = self.saved.line.unwrap_or([0.0, 10.0, 5.0, 20.0]);
        let values = line.into_iter().chain(self.saved.reference);
        for value in values {
            let text = table_grid::format_value(value, 2);
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            self._subs
                .push(cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.preview(cx);
                    }
                }));
            self.inputs.push(input);
        }
        self.preview(cx);
    }

    /// The numbers in the fields; `None` while one isn't a number.
    fn numbers(&self, from: usize, cx: &App) -> Option<[f64; 4]> {
        let mut out = [0.0; 4];
        for (i, slot) in out.iter_mut().enumerate() {
            let input = self.inputs.get(from + i)?;
            *slot = table_grid::parse_entry(input.read(cx).value().trim()).ok()?;
        }
        Some(out)
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        if !self.loaded {
            return;
        }
        self.result = None;
        let preset = self.preset.clone();
        let line = match &preset {
            None if self.inputs.is_empty() => return,
            None => match self.numbers(0, cx) {
                Some([v1, a1, v2, a2]) => Some(((v1, a1), (v2, a2))),
                None => {
                    self.curve = None;
                    self.problem = Some("Enter the two points as numbers.".into());
                    cx.notify();
                    return;
                }
            },
            Some(_) => None,
        };
        let correction = match self.correction {
            Correction::Off => None,
            mode => match self.numbers(4, cx) {
                Some([m1, e1, m2, e2]) => Some(if mode == Correction::One {
                    vec![(m1, e1)]
                } else {
                    vec![(m1, e1), (m2, e2)]
                }),
                None if self.inputs.is_empty() => None,
                None => {
                    self.curve = None;
                    self.problem = Some("Enter the reference values as numbers.".into());
                    cx.notify();
                    return;
                }
            },
        };
        self.asked += 1;
        let asked = self.asked;
        let read = self.backend.run(move |b| async move {
            b.preview_afr_calibration(preset, line, correction)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let curve = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.asked != asked {
                    return;
                }
                match curve {
                    Ok(c) => {
                        this.curve = Some(c);
                        this.problem = None;
                    }
                    Err(e) => {
                        this.curve = None;
                        this.problem = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, preset: Option<String>, cx: &mut Context<Self>) {
        self.preset = preset;
        self.preview(cx);
        cx.notify();
    }

    fn set_correction(&mut self, correction: Correction, cx: &mut Context<Self>) {
        self.correction = correction;
        self.preview(cx);
        cx.notify();
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(curve) = &self.curve else {
            return;
        };
        let saved = Saved {
            preset: self.preset.clone(),
            line_picked: self.preset.is_none(),
            line: self.numbers(0, cx).or(self.saved.line),
            correction: self.correction,
            reference: self.numbers(4, cx).unwrap_or(self.saved.reference),
        };
        if let Some(AppData(dir)) = cx.try_global::<AppData>() {
            if let Err(e) = save(&saved, dir) {
                eprintln!("could not save the AFR calibration choices: {e}");
            }
        }
        self.saved = saved;
        let (afr, transfer) = (curve.afr.clone(), curve.transfer_function.clone());
        self.writing = true;
        self.problem = None;
        self.result = None;
        let written = self.backend.run(move |b| async move {
            b.write_afr_calibration(afr, Some(transfer))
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

    fn input(&self, i: usize, units: &str, window: &Window, cx: &App, lt: &Lt) -> AnyElement {
        match self.inputs.get(i) {
            Some(input) => {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                number_field(input, units.to_string(), focused, lt).into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn plot(&self, lt: &Lt) -> AnyElement {
        let Some(curve) = &self.curve else {
            return div().into_any_element();
        };
        const AFR: (f64, f64) = (5.0, 26.0);
        let fy = |afr: f64| (((afr - AFR.0) / (AFR.1 - AFR.0)).clamp(0.0, 1.0)) as f32;
        let points: Vec<(f32, f32)> = curve
            .preview
            .iter()
            .map(|&(volts, afr)| ((volts / 5.0) as f32, fy(afr)))
            .collect();
        let data = PlotData {
            selected: vec![false; points.len()],
            points,
            x_ticks: (0..=5)
                .map(|v| (v as f32 / 5.0, SharedString::from(format!("{v} V"))))
                .collect(),
            y_ticks: [10.0, 15.0, 20.0, 25.0]
                .into_iter()
                .map(|a| (fy(a), SharedString::from(format!("{a:.0}"))))
                .collect(),
            live: None,
            live_color: None,
        };
        div()
            .h(px(220.))
            .child(curve_plot(data, Rc::new(Cell::new(None)), lt))
            .into_any_element()
    }
}

impl Render for AfrCalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let small = |s: String, color: Hsla| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(color)
                .child(s)
        };

        // The preset picker: the INI's presets, then the two-point line.
        let shown = match &self.preset {
            Some(p) => p.clone(),
            None => format!("{}…", self.line_label),
        };
        let presets: Vec<(String, bool)> = self
            .presets
            .iter()
            .filter(|p| p.generator.is_none())
            .map(|p| (p.label.clone(), p.usable))
            .collect();
        let this = cx.entity().downgrade();
        let (lt2, line_label) = (lt.clone(), self.line_label.clone());
        let picker = select_button("afr-preset", shown).dropdown_menu(move |popup, _, _| {
            let popup = presets
                .iter()
                .fold(popup.max_h(px(360.)), |popup, (label, usable)| {
                    let (this, label) = (this.clone(), label.clone());
                    let text = if *usable {
                        label.clone()
                    } else {
                        format!("{label} (unavailable)")
                    };
                    let row = menu_row(text, &lt2);
                    if *usable {
                        popup.item(row.on_click(move |_, _, cx| {
                            let _ = this.update(cx, |v, cx| v.pick(Some(label.clone()), cx));
                        }))
                    } else {
                        popup.item(row.disabled(true))
                    }
                });
            let this = this.clone();
            popup
                .separator()
                .item(
                    menu_row(format!("{line_label}…"), &lt2).on_click(move |_, _, cx| {
                        let _ = this.update(cx, |v, cx| v.pick(None, cx));
                    }),
                )
        });

        let this = cx.entity().downgrade();
        let correction = segmented(
            "afr-correction",
            vec![
                ("Off", Correction::Off),
                ("One point", Correction::One),
                ("Two points", Correction::Two),
            ],
            self.correction,
            &lt,
            move |c, cx| {
                let _ = this.update(cx, |v, cx| v.set_correction(c, cx));
            },
        );

        let row = |label: String, control: AnyElement| field_row(label, control, false, false, &lt);
        let mut source = v_flex()
            .py(px(4.))
            .child(row("Wideband controller".into(), picker.into_any_element()));
        if self.preset.is_none() {
            for (i, label) in LINE.iter().enumerate() {
                let units = if i % 2 == 0 { "V" } else { "AFR" };
                source = source.child(row(
                    label.to_string(),
                    self.input(i, units, window, cx, &lt),
                ));
            }
        }
        // Compact: the three choices keep their width.
        let mut reference = v_flex().py(px(4.)).child(field_row(
            "Correct against a reference",
            correction,
            true,
            false,
            &lt,
        ));
        if self.correction != Correction::Off {
            let two = self.correction == Correction::Two;
            let names = if two {
                [
                    "Point 1 measured (ECU)",
                    "Point 1 expected (reference)",
                    "Point 2 measured (ECU)",
                    "Point 2 expected (reference)",
                ]
            } else {
                ["Measured (ECU)", "Expected (reference)", "", ""]
            };
            for (i, label) in names.iter().enumerate().take(if two { 4 } else { 2 }) {
                reference = reference.child(row(
                    label.to_string(),
                    self.input(4 + i, "AFR", window, cx, &lt),
                ));
            }
        }

        let ends = self.curve.as_ref().map(|c| {
            format!(
                "0 V → {} · 2.5 V → {} · 5 V → {}",
                table_grid::format_value(c.afr[0], 2),
                table_grid::format_value(c.afr[512], 2),
                table_grid::format_value(c.afr[1023], 2)
            )
        });
        let clips = self.curve.as_ref().is_some_and(|c| c.clips);

        let body = v_flex()
            .gap(px(16.))
            .child(section_box(&lt).child(source))
            .child(section_box(&lt).child(reference))
            .child(
                section_box(&lt).child(
                    v_flex()
                        .p(px(16.))
                        .gap(px(10.))
                        .child(section_header("Preview", &lt))
                        .child(self.plot(&lt))
                        .children(ends.map(|e| {
                            div()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(e)
                        })),
                ),
            )
            .when(clips, |b| {
                b.child(small(
                    "This curve leaves the 0–25.5 AFR the ECU can store; its ends will be flat."
                        .into(),
                    colors.warn,
                ))
            })
            .child(small(
                "Write with the engine off. Over the CRC protocol the ECU's copy is read back and \
                 checked; over the legacy protocol it isn't, so check a logged AFR afterwards."
                    .into(),
                colors.muted,
            ))
            .child(
                h_flex().child(
                    primary_button(
                        "afr-write",
                        if self.writing {
                            "Writing…"
                        } else {
                            "Write Calibration"
                        },
                    )
                    .disabled(self.writing || self.curve.is_none())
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
            .id("afr-cal-page")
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
                        "Calibrate AFR Sensor",
                        "Maps the wideband controller's 0–5 V output to AFR for the ECU's O2 input. \
                         It goes to the ECU's calibration space, not the tune.",
                        &lt,
                    ))
                    .when(self.loaded && self.presets.is_empty() && self.problem.is_none(), |c| {
                        c.child(note(
                            "This ECU definition lists no wideband presets; use the two-point line.",
                            &lt,
                        ))
                    })
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's own `test` macro would come with it.
    use super::{load, path, save, Correction, Saved};

    #[test]
    fn the_choices_round_trip_and_default() {
        let dir = std::env::temp_dir().join(format!("lt-afrcal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), Saved::default());
        let saved = Saved {
            preset: Some("14Point7".into()),
            line_picked: false,
            line: Some([0.0, 9.0, 5.0, 19.0]),
            correction: Correction::Two,
            reference: [1.0, 2.0, 3.0, 4.0],
        };
        save(&saved, &dir).unwrap();
        assert_eq!(load(&dir), saved);
        std::fs::write(path(&dir), "{not json").unwrap();
        assert_eq!(load(&dir), Saved::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
