//! The table editor's dialogs: Re-bin (new X and Y bins, the values moved
//! onto them or kept cell for cell).
//!
//! A dialog's builder runs on every frame, so what is typed lives in a form
//! entity the dialog shows; the table view opens the dialog and does what
//! the form says when it is applied.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, Context, Entity, Focusable as _, SharedString, Window};
use libretune_backend::table_internals::{TableData, ValueFormat};
use libretune_core::display_units::UnitPrefs;
use libretune_core::table_grid::{self, BinsError};

use crate::look::Lt;
use crate::table_view::{axis_title, Shown};
use crate::theme::text;
use crate::ui::{button, number_field};

/// One axis of the Re-bin form.
struct Axis {
    title: String,
    format: ValueFormat,
    shown: Shown,
    inputs: Vec<Entity<InputState>>,
    /// Each bin as it was, with the text it was shown as: a bin left as
    /// shown keeps its exact value (shown units round).
    was: Vec<(String, f64)>,
}

pub struct RebinForm {
    x: Axis,
    /// None for a table with one row of values.
    y: Option<Axis>,
    /// Move the values onto the new bins (else each cell keeps its value).
    pub interpolate: bool,
    problem: Option<String>,
}

/// What Re-bin applies: the bins in the INI's units, and whether to move
/// the values.
pub struct Rebin {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub interpolate: bool,
}

impl RebinForm {
    pub fn new(
        data: &TableData,
        prefs: &UnitPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut axis = |name: &str, format: &ValueFormat, bins: &[f64]| {
            let shown = Shown::new(format, prefs);
            let was: Vec<(String, f64)> = bins
                .iter()
                .map(|v| (table_grid::format_value(shown.value(*v), shown.digits), *v))
                .collect();
            let inputs = was
                .iter()
                .map(|(text, _)| {
                    let text = text.clone();
                    cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(text)
                            .validate(|text, _| table_grid::is_entry_prefix(text))
                    })
                })
                .collect();
            Axis {
                title: axis_title(name, &shown.units),
                format: format.clone(),
                shown,
                inputs,
                was,
            }
        };
        let x = axis(&data.x_axis_name, &data.x_format, &data.x_bins);
        let y =
            (data.y_bins.len() > 1).then(|| axis(&data.y_axis_name, &data.y_format, &data.y_bins));
        Self {
            x,
            y,
            interpolate: true,
            problem: None,
        }
    }

    /// Spread an axis's bins evenly between its first and last.
    fn even(&mut self, y: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(axis) = (if y { self.y.as_ref() } else { Some(&self.x) }) else {
            return;
        };
        let read = |i: usize| table_grid::parse_entry(&axis.inputs[i].read(cx).value()).ok();
        let n = axis.inputs.len();
        let (Some(first), Some(last)) = (read(0), n.checked_sub(1).and_then(read)) else {
            self.problem = Some("Type the first and last bins first".into());
            cx.notify();
            return;
        };
        let bins = table_grid::even_bins(first, last, n, axis.shown.digits);
        for (input, v) in axis.inputs.iter().zip(bins) {
            let text = table_grid::format_value(v, axis.shown.digits);
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.problem = None;
        cx.notify();
    }

    /// The bins typed, checked and in the INI's units; or why not (shown in
    /// the form).
    pub fn checked(&mut self, cx: &mut Context<Self>) -> Option<Rebin> {
        let check = |axis: &Axis, cx: &Context<Self>| -> Result<Vec<f64>, String> {
            let typed: Vec<String> = axis
                .inputs
                .iter()
                .map(|i| i.read(cx).value().to_string())
                .collect();
            let refs: Vec<&str> = typed.iter().map(String::as_str).collect();
            let s = &axis.shown;
            let label = |v: f64| table_grid::bin_label(s.value(v), s.digits);
            // Checked as shown: the range converted to the units typed in.
            let (a, b) = (s.value(axis.format.min), s.value(axis.format.max));
            table_grid::check_bins(&refs, a.min(b), a.max(b))
                .map(|_| {
                    // Each bin from its own field: as it was when untouched.
                    let mut raw: Vec<f64> = typed
                        .iter()
                        .zip(&axis.was)
                        .map(|(text, (shown_as, exact))| {
                            if text.trim() == shown_as {
                                *exact
                            } else {
                                s.unvalue(table_grid::parse_entry(text).unwrap_or_default())
                            }
                        })
                        .collect();
                    raw.sort_by(f64::total_cmp);
                    raw
                })
                .map_err(|e| match e {
                    BinsError::NotANumber(i) => {
                        format!("{}: bin {} is not a number", axis.title, i + 1)
                    }
                    BinsError::OutOfRange { index, .. } => format!(
                        "{}: bin {} is outside {} to {}",
                        axis.title,
                        index + 1,
                        label(axis.format.min),
                        label(axis.format.max)
                    ),
                    BinsError::Repeated(v) => format!(
                        "{}: {} is there twice",
                        axis.title,
                        table_grid::bin_label(v, s.digits)
                    ),
                })
        };
        let result = check(&self.x, cx).and_then(|x| {
            let y = match &self.y {
                Some(axis) => check(axis, cx)?,
                None => Vec::new(),
            };
            Ok(Rebin {
                x,
                y,
                interpolate: self.interpolate,
            })
        });
        match result {
            Ok(rebin) => {
                self.problem = None;
                Some(rebin)
            }
            Err(problem) => {
                self.problem = Some(problem);
                cx.notify();
                None
            }
        }
    }
}

impl Render for RebinForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let axis_block = |axis: &Axis, y: bool, window: &Window, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(axis.title.clone()),
                        )
                        .child(
                            button(
                                if y { "rebin-even-y" } else { "rebin-even-x" },
                                "Even spacing",
                            )
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.even(y, window, cx)),
                            ),
                        ),
                )
                .child(div().flex().flex_row().flex_wrap().gap(px(6.)).children(
                    axis.inputs.iter().map(|input| {
                        let focused = input.read(cx).focus_handle(cx).is_focused(window);
                        div().w(px(84.)).child(number_field(
                            input,
                            SharedString::default(),
                            focused,
                            &lt,
                        ))
                    }),
                ))
        };
        let x = axis_block(&self.x, false, window, cx);
        let y = self
            .y
            .as_ref()
            .map(|axis| axis_block(axis, true, window, cx));
        let interpolate = self.interpolate;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(x)
            .children(y)
            .child(
                Checkbox::new("rebin-interpolate")
                    .checked(interpolate)
                    .label("Move the values onto the new bins (else each cell keeps its value)")
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.interpolate = *checked;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("The bins are put in order when applied."),
            )
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

/// What a generated table is seeded for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    Ve,
    Ignition,
    Afr,
}

impl Generator {
    pub fn from_backend(kind: &str) -> Option<Self> {
        match kind {
            "ve" => Some(Self::Ve),
            "ignition" => Some(Self::Ignition),
            "afr" => Some(Self::Afr),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ve => "VE table",
            Self::Ignition => "ignition table",
            Self::Afr => "AFR target table",
        }
    }
}

/// The engine the Generate form describes, as the backend's generator
/// takes it.
#[derive(Debug, Clone)]
pub struct Generate {
    pub fuel: &'static str,
    pub aspiration: &'static str,
    pub stroke: &'static str,
    pub idle_rpm: u16,
    pub redline_rpm: u16,
    /// Absolute kPa, when boosted.
    pub boost_kpa: Option<f64>,
    /// AFR, when given.
    pub wot_afr: Option<f64>,
    pub octane: Option<f64>,
    pub compression: Option<f64>,
    pub chamber: Option<&'static str>,
    pub rebuild_axes: bool,
}

pub struct GenerateForm {
    kind: Generator,
    fuel: &'static str,
    aspiration: &'static str,
    stroke: &'static str,
    chamber: &'static str,
    rebuild_axes: bool,
    idle: Entity<InputState>,
    redline: Entity<InputState>,
    boost: Entity<InputState>,
    wot: Entity<InputState>,
    octane: Entity<InputState>,
    compression: Entity<InputState>,
    /// Boost in the preferred pressure units, the WOT target in the
    /// preferred mixture units.
    boost_shown: Shown,
    wot_shown: Shown,
    problem: Option<String>,
}

impl GenerateForm {
    pub fn new(
        kind: Generator,
        prefs: &UnitPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |text: &str| {
            let text = text.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text)
                    .validate(|text, _| table_grid::is_entry_prefix(text))
            })
        };
        let format = |units: &str| ValueFormat {
            units: units.into(),
            digits: 1,
            ..ValueFormat::default()
        };
        Self {
            kind,
            fuel: "Gasoline",
            aspiration: "NA",
            stroke: "four_stroke",
            chamber: "quench_two_valve",
            rebuild_axes: false,
            idle: field("800"),
            redline: field("6500"),
            boost: field(""),
            wot: field(""),
            octane: field("93"),
            compression: field("10.5"),
            boost_shown: Shown::new(&format("kPa"), prefs),
            wot_shown: Shown::new(&format("AFR"), prefs),
            problem: None,
        }
    }

    fn boosted(&self) -> bool {
        self.aspiration != "NA"
    }

    /// The engine as typed; or why not (shown in the form).
    pub fn checked(&mut self, cx: &mut Context<Self>) -> Option<Generate> {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        let number = |name: &str, input: &Entity<InputState>| -> Result<Option<f64>, String> {
            let t = text(input);
            if t.is_empty() {
                return Ok(None);
            }
            table_grid::parse_entry(&t)
                .map(Some)
                .map_err(|_| format!("{name}: “{t}” is not a number"))
        };
        let result = (|| -> Result<Generate, String> {
            let rpm = |name: &str, input| -> Result<u16, String> {
                match number(name, input)? {
                    Some(v) if (300.0..=20000.0).contains(&v) => Ok(v.round() as u16),
                    Some(_) => Err(format!("{name}: enter 300 to 20000 RPM")),
                    None => Err(format!("{name}: enter an RPM")),
                }
            };
            let idle_rpm = rpm("Idle", &self.idle)?;
            let redline_rpm = rpm("Redline", &self.redline)?;
            if redline_rpm <= idle_rpm {
                return Err("Redline has to be above idle".into());
            }
            let boost_kpa = if self.boosted() {
                match number("Boost", &self.boost)? {
                    Some(v) if v > 0.0 => Some(101.325 + self.boost_shown.unvalue(v)),
                    Some(_) => return Err("Boost: enter how far above atmosphere".into()),
                    None => None,
                }
            } else {
                None
            };
            let wot_afr = match self.kind {
                Generator::Ignition => None,
                _ => number("WOT target", &self.wot)?.map(|v| self.wot_shown.unvalue(v)),
            };
            let (octane, compression, chamber) = match self.kind {
                Generator::Ignition => (
                    number("Octane", &self.octane)?,
                    number("Compression", &self.compression)?,
                    Some(self.chamber),
                ),
                _ => (None, None, None),
            };
            Ok(Generate {
                fuel: self.fuel,
                aspiration: self.aspiration,
                stroke: self.stroke,
                idle_rpm,
                redline_rpm,
                boost_kpa,
                wot_afr,
                octane,
                compression,
                chamber,
                rebuild_axes: self.rebuild_axes,
            })
        })();
        match result {
            Ok(g) => {
                self.problem = None;
                Some(g)
            }
            Err(p) => {
                self.problem = Some(p);
                cx.notify();
                None
            }
        }
    }
}

impl Render for GenerateForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::segmented;
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let me = cx.entity().downgrade();
        let pick = move |set: fn(&mut GenerateForm, &'static str)| {
            let me = me.clone();
            move |v: &'static str, cx: &mut gpui_kit::App| {
                let _ = me.update(cx, |f, cx| {
                    set(f, v);
                    cx.notify();
                });
            }
        };
        let row = |label: &'static str, control: gpui_kit::AnyElement| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(150.))
                        .flex_shrink_0()
                        .text_color(colors.muted)
                        .child(label),
                )
                .child(control)
        };
        let field = |input: &Entity<InputState>, units: SharedString, cx: &mut Context<Self>| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            div()
                .w(px(160.))
                .child(number_field(input, units, focused, &lt))
                .into_any_element()
        };
        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().text_color(colors.muted).child(format!(
                "Seeds the {} from a few things about the engine, over its \
                         current bins. One step to undo; burn when you're happy.",
                self.kind.label()
            )))
            .child(row(
                "Fuel",
                segmented(
                    "gen-fuel",
                    vec![
                        ("Gasoline", "Gasoline"),
                        ("E85", "E85"),
                        ("E100", "E100"),
                        ("Methanol", "Methanol"),
                        ("LPG", "LPG"),
                    ],
                    self.fuel,
                    &lt,
                    pick(|f, v| f.fuel = v),
                )
                .into_any_element(),
            ))
            .child(row(
                "Aspiration",
                segmented(
                    "gen-aspiration",
                    vec![
                        ("Natural", "NA"),
                        ("Turbo", "Turbo"),
                        ("Supercharged", "Supercharged"),
                    ],
                    self.aspiration,
                    &lt,
                    pick(|f, v| f.aspiration = v),
                )
                .into_any_element(),
            ))
            .child(row(
                "Engine",
                segmented(
                    "gen-stroke",
                    vec![("Four-stroke", "four_stroke"), ("Two-stroke", "two_stroke")],
                    self.stroke,
                    &lt,
                    pick(|f, v| f.stroke = v),
                )
                .into_any_element(),
            ))
            .child(row("Idle", field(&self.idle, "RPM".into(), cx)))
            .child(row("Redline", field(&self.redline, "RPM".into(), cx)));
        if self.boosted() {
            let units = self.boost_shown.units.clone();
            form = form.child(row("Boost above atmosphere", field(&self.boost, units, cx)));
        }
        if self.kind == Generator::Ignition {
            form = form
                .child(row(
                    "Combustion chamber",
                    segmented(
                        "gen-chamber",
                        vec![
                            ("Open", "open_chamber"),
                            ("Quench", "quench_two_valve"),
                            ("Swirl, multi-valve", "swirl_multi_valve"),
                        ],
                        self.chamber,
                        &lt,
                        pick(|f, v| f.chamber = v),
                    )
                    .into_any_element(),
                ))
                .child(row("Octane", field(&self.octane, "".into(), cx)))
                .child(row(
                    "Compression",
                    field(&self.compression, ": 1".into(), cx),
                ));
        } else {
            let units = self.wot_shown.units.clone();
            form = form.child(row("WOT target (optional)", field(&self.wot, units, cx)));
        }
        let rebuild = self.rebuild_axes;
        form.child(
            Checkbox::new("gen-rebuild")
                .checked(rebuild)
                .label("Also rebuild the RPM and load bins from idle, redline and boost")
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    this.rebuild_axes = *checked;
                    cx.notify();
                })),
        )
        .children(self.problem.clone().map(|p| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.danger)
                .child(p)
        }))
    }
}

/// Set table size: the columns and rows of a table the INI lets resize,
/// within its limits and cell budget.
pub struct SizeForm {
    info: libretune_core::dynamic_table::TableSizeInfo,
    cols: Entity<InputState>,
    rows: Entity<InputState>,
    problem: Option<String>,
}

impl SizeForm {
    pub fn new(
        dto: &libretune_backend::table_internals::TableSizeInfoDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |n: usize| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(n.to_string())
                    .validate(|text, _| text.chars().all(|c| c.is_ascii_digit()))
            })
        };
        Self {
            cols: field(dto.active_cols),
            rows: field(dto.active_rows),
            info: libretune_core::dynamic_table::TableSizeInfo {
                cols_const: dto.cols_const.clone(),
                rows_const: dto.rows_const.clone(),
                min_cols: dto.min_cols,
                max_cols: dto.max_cols,
                min_rows: dto.min_rows,
                max_rows: dto.max_rows,
                max_elements: dto.max_elements,
                active_cols: dto.active_cols,
                active_rows: dto.active_rows,
            },
            problem: None,
        }
    }

    /// The (columns, rows) typed, if the table can take them.
    pub fn checked(&mut self, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let read = |i: &Entity<InputState>| i.read(cx).value().trim().parse::<usize>().ok();
        let result = match (read(&self.cols), read(&self.rows)) {
            (Some(c), Some(r)) => self.info.allows(c, r).map(|_| (c, r)),
            _ => Err("Enter whole numbers of columns and rows".to_string()),
        };
        match result {
            Ok(size) => Some(size),
            Err(p) => {
                self.problem = Some(p);
                cx.notify();
                None
            }
        }
    }
}

impl Render for SizeForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let i = &self.info;
        let field = |label: &'static str, input: &Entity<InputState>, range: String| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(div().w(px(90.)).text_color(colors.muted).child(label))
                .child(div().w(px(120.)).child(number_field(
                    input,
                    SharedString::default(),
                    focused,
                    &lt,
                )))
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(range),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(field(
                "Columns",
                &self.cols,
                format!("{} to {}", i.min_cols, i.max_cols),
            ))
            .child(field(
                "Rows",
                &self.rows,
                format!("{} to {}", i.min_rows, i.max_rows),
            ))
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(format!(
                        "At most {} cells in all. Tables that share this size change with it. \
                         With an ECU connected, the engine has to be off.",
                        i.max_elements
                    )),
            )
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}
