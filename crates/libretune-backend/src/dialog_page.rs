//! An INI dialog made ready to draw: nested panels resolved, conditions
//! evaluated against the tune, each field's control and value read.
//!
//! A front end gets one [`DialogPage`] and draws it; it reads the page
//! again after each write, so siblings whose conditions changed follow.

use crate::constant_values::{collect_scalar_constant_values, read_constant_from_cache_or_tune};
use crate::ini_meta::{gauge_expr_context, gauge_info, GaugeInfo};
use crate::table_internals::ValueFormat;
use crate::{Backend, BackendResult};
use libretune_core::ini::expression::{evaluate, evaluate_display_string, Parser, StringContext};
use libretune_core::ini::{DataType, DialogComponent, DialogDefinition, EcuDefinition, Shape};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Panels inside panels go this deep at most (an INI can loop).
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DialogPage {
    pub name: String,
    pub title: String,
    /// A help link from the dialog's `topicHelp`.
    pub topic_help: Option<String>,
    pub body: Panel,
    /// The constants the page's lights read, with their values (the live
    /// channels come from the stream).
    pub constants: HashMap<String, f64>,
}

/// A dialog or a panel inside one.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Panel {
    pub name: String,
    /// Shown when it says more than the name.
    pub title: Option<String>,
    /// `West` / `East` / … as the INI places it.
    pub position: Option<String>,
    /// The INI puts it beside its neighbours (`West` / `East`, a `Center`
    /// between them, anything in an `xAxis` dialog) rather than under them.
    pub beside: bool,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum Item {
    Text {
        text: String,
        style: TextStyle,
    },
    Field(Field),
    Panel(Panel),
    Table {
        name: String,
        title: String,
    },
    Curve {
        name: String,
        title: String,
    },
    /// A live output channel (`runtimeValue`), in the channel's units.
    Live {
        label: String,
        channel: String,
        units: String,
    },
    /// A `settingSelector`: options that each set several constants; the
    /// one the tune matches now, if any (else it reads "Custom").
    Presets {
        label: String,
        options: Vec<Preset>,
        current: Option<usize>,
    },
    /// One light (`indicator`).
    Indicator(Light),
    /// An `indicatorPanel`: lights in `columns` columns.
    Lights {
        columns: u8,
        lights: Vec<Light>,
    },
    /// A `readoutPanel`: live values in `columns` columns.
    Readouts {
        columns: u8,
        readouts: Vec<Readout>,
    },
    Command {
        label: String,
        command: String,
        enabled: bool,
    },
    /// rusEFI's CAN wideband controller, live ([`wideband`]): drawn
    /// beside the `canReWidebandNewTools` panel.
    Wideband,
    /// A gauge of the INI's `[GaugeConfigurations]`, its range and limits
    /// worked out for the tune.
    Gauge(GaugeInfo),
    /// A `liveGraph`: channels drawn over the last seconds. No title when
    /// the INI only calls it "Graph".
    Graph {
        name: String,
        title: Option<String>,
        lines: Vec<GraphLine>,
    },
    /// Something this page doesn't draw (a port editor, a name the INI
    /// doesn't define…), by kind and name.
    Other {
        what: String,
        name: String,
    },
}

/// The live readings of rusEFI's CAN wideband controller, shown beside its
/// tools panel.
pub mod wideband {
    /// The panel it goes with.
    pub const PANEL: &str = "canReWidebandNewTools";

    /// (channel, label, units, digits), in the order shown.
    pub const READINGS: [(&str, &str, &str, u8); 6] = [
        ("lambda", "λ", "", 2),
        ("wb1tempC", "Sensor temp", "°C", 0),
        ("wb1esr", "ESR", "Ω", 0),
        ("wb1heaterDuty", "Heater", "%", 0),
        ("wb1pumpDuty", "Pump", "%", 0),
        ("wb1stateCode", "State code", "", 0),
    ];

    /// The channel with the last tools command's state.
    pub const COMMAND: &str = "canReWidebandCmdStatus";

    /// What the last tools command did, from [`COMMAND`].
    pub fn command(code: Option<f64>) -> Option<&'static str> {
        match code?.round() as i64 {
            0 => Some("Idle"),
            1 => Some("Done"),
            2 => Some("Writing…"),
            3 => Some("Failed"),
            _ => None,
        }
    }

    /// Which Bosch LSU sensor the controller is set for, judged from the
    /// heater's ESR target once the sensor is hot: 4.9 regulates near
    /// 300 Ω, 4.2 near 80–100 Ω.
    pub fn sensor(esr: Option<f64>, temp_c: Option<f64>) -> &'static str {
        let (Some(esr), Some(temp)) = (esr, temp_c) else {
            return "—";
        };
        if temp < 500.0 {
            "sensor cold"
        } else if (180.0..=450.0).contains(&esr) {
            "LSU 4.9"
        } else if (40.0..160.0).contains(&esr) {
            "LSU 4.2"
        } else {
            "?"
        }
    }

    /// The channels the panel reads.
    pub fn channels() -> impl Iterator<Item = &'static str> {
        READINGS.iter().map(|r| r.0).chain([COMMAND])
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Preset {
    pub label: String,
    /// (constant, value) pairs it writes.
    pub assignments: Vec<(String, f64)>,
}

impl Backend {
    /// Write a preset's constants, in order; stop at the first that can't be
    /// written. One that only the ECU missed doesn't stop it.
    pub async fn apply_preset(&self, assignments: Vec<(String, f64)>) -> BackendResult<()> {
        let mut all = crate::ecu_write::Together::default();
        for (name, value) in assignments {
            all.step(self.update_constant(name, value).await)?;
        }
        Ok(all.done(self).await?)
    }
}

/// An on/off light: lit while `expression` (over live channels and the
/// page's constants) holds.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Light {
    pub expression: String,
    pub off: String,
    pub on: String,
    pub off_tone: Tone,
    pub on_tone: Tone,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Readout {
    pub channel: String,
    pub title: String,
    pub units: String,
    pub digits: u8,
}

/// One channel on a `liveGraph`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GraphLine {
    pub channel: String,
    pub label: String,
    pub units: String,
}

/// What an INI colour means on a light, in the theme's terms.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Ok,
    Warn,
    Danger,
    Accent,
}

impl Tone {
    /// An INI colour name (`red`, `green`, …) as a tone; `fallback` when
    /// none is given or the colour says nothing (white, black, grey).
    pub fn of(color: Option<&str>, fallback: Tone) -> Tone {
        match color.map(|c| c.trim().to_ascii_lowercase()).as_deref() {
            Some("red") | Some("darkred") | Some("magenta") => Tone::Danger,
            Some("green") | Some("darkgreen") | Some("lime") => Tone::Ok,
            Some("yellow") | Some("orange") => Tone::Warn,
            Some("blue") | Some("cyan") | Some("lightblue") => Tone::Accent,
            _ => fallback,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum TextStyle {
    Plain,
    /// `#` before the text.
    Heading,
    /// `!` before the text.
    Note,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Field {
    pub label: String,
    /// The constant.
    pub name: String,
    pub help: Option<String>,
    pub enabled: bool,
    pub power_cycle: bool,
    pub control: Control,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum Control {
    Number {
        value: f64,
        format: ValueFormat,
        slider: bool,
    },
    Text {
        value: String,
    },
    /// A bits constant: the options a user may pick (raw value, label),
    /// and the raw value now.
    Choice {
        options: Vec<(u32, String)>,
        value: u32,
    },
    /// On when the value is non-zero (zero, with `flip`); writes 1 or 0
    /// (0 or 1).
    Check {
        on: bool,
        flip: bool,
    },
    /// A value to show, not edit (`displayOnlyField`).
    Shown {
        text: String,
    },
    /// An array constant (no editor yet).
    Array {
        count: usize,
    },
}

/// What a page's conditions and labels are evaluated against.
trait Judge {
    fn holds(&mut self, condition: &str) -> bool;
    fn display(&mut self, text: &str) -> String;
}

/// The first pass: records every expression, says yes to all (so every
/// branch is walked) and changes no text.
#[derive(Default)]
struct Names(HashSet<String>);

impl Judge for Names {
    fn holds(&mut self, condition: &str) -> bool {
        self.0
            .extend(crate::string_context::referenced_identifiers(condition));
        true
    }
    fn display(&mut self, text: &str) -> String {
        if text.contains('{') {
            self.0
                .extend(crate::string_context::referenced_identifiers(text));
        }
        text.to_string()
    }
}

/// The real pass, against the tune's values. An expression that fails to
/// evaluate counts as true: shown and enabled.
struct Tune<'a> {
    values: &'a HashMap<String, f64>,
    strings: &'a StringContext,
}

impl Judge for Tune<'_> {
    fn holds(&mut self, condition: &str) -> bool {
        let Ok(expr) = Parser::new(condition).parse() else {
            return true;
        };
        evaluate(&expr, self.values, Some(self.strings))
            .map(|v| v.as_bool())
            .unwrap_or(true)
    }
    fn display(&mut self, text: &str) -> String {
        if text.contains('{') {
            evaluate_display_string(text, self.values, Some(self.strings))
        } else {
            text.to_string()
        }
    }
}

/// The tune's values, for reading each field.
struct Values<'a> {
    def: &'a EcuDefinition,
    tune: Option<&'a libretune_core::tune::TuneFile>,
    cache: Option<&'a libretune_core::tune::TuneCache>,
}

impl Values<'_> {
    fn number(&self, name: &str) -> f64 {
        self.def
            .constants
            .get(name)
            .map(|c| {
                read_constant_from_cache_or_tune(
                    name,
                    c,
                    self.def.endianness,
                    self.tune,
                    self.cache,
                )
            })
            .unwrap_or(0.0)
    }
}

/// `#` and `!` before a label mark a heading and a note.
fn styled(text: &str) -> (String, TextStyle) {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix('#') {
        (rest.trim().to_string(), TextStyle::Heading)
    } else if let Some(rest) = t.strip_prefix('!') {
        (rest.trim().to_string(), TextStyle::Note)
    } else {
        (t.to_string(), TextStyle::Plain)
    }
}

/// The options of a bits constant a user may pick: INVALID ones left out
/// (unless that leaves none), quotes stripped, an empty label shown as
/// "Not Assigned".
pub fn choices(bit_options: &[String]) -> Vec<(u32, String)> {
    let clean = |s: &String| s.trim().trim_matches('"').trim().to_string();
    let all: Vec<(u32, String)> = bit_options
        .iter()
        .enumerate()
        .map(|(i, s)| (i as u32, clean(s)))
        .collect();
    let valid: Vec<(u32, String)> = all
        .iter()
        .filter(|(_, s)| !s.eq_ignore_ascii_case("INVALID"))
        .cloned()
        .collect();
    let picked = if valid.is_empty() { all } else { valid };
    picked
        .into_iter()
        .map(|(i, s)| {
            (
                i,
                if s.is_empty() {
                    "Not Assigned".into()
                } else {
                    s
                },
            )
        })
        .collect()
}

/// Two options that only say off and on (false/true, No/Yes, Off/On,
/// Disabled/Enabled), at 0 and 1: a switch says that better than a list.
pub fn is_on_off(options: &[(u32, String)]) -> bool {
    const PAIRS: [(&str, &str); 4] = [
        ("false", "true"),
        ("no", "yes"),
        ("off", "on"),
        ("disabled", "enabled"),
    ];
    match options {
        [(0, off), (1, on)] => PAIRS
            .iter()
            .any(|(a, b)| off.eq_ignore_ascii_case(a) && on.eq_ignore_ascii_case(b)),
        _ => false,
    }
}

struct Walk<'a, J: Judge> {
    def: &'a EcuDefinition,
    judge: J,
    values: Option<Values<'a>>,
    /// String fields, read after the locks are let go.
    strings: Vec<String>,
    /// The lights' expressions, for the constants they read.
    expressions: Vec<String>,
    /// What gauges' ranges are worked out in, made for the first gauge.
    gauge_context: Option<HashMap<String, f64>>,
}

impl<J: Judge> Walk<'_, J> {
    fn dialog(&self, name: &str) -> Option<DialogDefinition> {
        self.def
            .dialogs
            .get(name)
            .cloned()
            .or_else(|| self.def.std_panel_definition(name))
    }

    fn panel(
        &mut self,
        dialog: &DialogDefinition,
        position: Option<String>,
        depth: usize,
    ) -> Panel {
        let in_row = dialog
            .layout_hint
            .as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case("xAxis"));
        let side = |p: &str| p.eq_ignore_ascii_case("West") || p.eq_ignore_ascii_case("East");
        let has_sides = dialog
            .components
            .iter()
            .any(|c| matches!(c, DialogComponent::Panel { position: Some(p), .. } if side(p)));
        let mut items = Vec::new();
        for component in &dialog.components {
            let Some(item) = self.item(component, depth) else {
                continue;
            };
            let beside = match component {
                DialogComponent::Panel { position, .. } => {
                    in_row
                        || position.as_deref().is_some_and(|p| {
                            side(p) || (has_sides && p.eq_ignore_ascii_case("Center"))
                        })
                }
                _ => false,
            };
            items.push(match item {
                Item::Panel(panel) => Item::Panel(Panel { beside, ..panel }),
                // A table (a curve, lights…) named straight in the row gets
                // a panel of its own, to stand in it.
                item if beside && !matches!(item, Item::Other { .. }) => Item::Panel(Panel {
                    name: String::new(),
                    title: None,
                    position: None,
                    beside,
                    items: vec![item],
                }),
                item => item,
            });
        }
        if dialog.name.eq_ignore_ascii_case(wideband::PANEL) {
            items.push(Item::Wideband);
        }
        let title = self.judge.display(&dialog.title);
        Panel {
            name: dialog.name.clone(),
            title: (!title.trim().is_empty() && title != dialog.name).then_some(title),
            position,
            beside: false,
            items,
        }
    }

    fn shown(&mut self, visibility: &Option<String>) -> bool {
        visibility.as_deref().is_none_or(|c| self.judge.holds(c))
    }

    fn item(&mut self, component: &DialogComponent, depth: usize) -> Option<Item> {
        use DialogComponent as C;
        match component {
            C::Label { text } => {
                let (text, style) = styled(&self.judge.display(text));
                Some(Item::Text { text, style })
            }
            C::Panel {
                name,
                position,
                enabled_condition,
                visibility_condition,
            } => {
                if !self.shown(visibility_condition) || !self.shown(enabled_condition) {
                    return None;
                }
                // A panel whose content is all hidden (Speeduino's staging
                // table, shown in one mode only) would draw an empty frame.
                match self.named_panel(name, position.clone(), depth) {
                    Item::Panel(panel) if panel.items.is_empty() => None,
                    item => Some(item),
                }
            }
            C::Field {
                label,
                name,
                visibility_condition,
                enabled_condition,
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                self.field(label, name, enabled_condition, Kind::Field)
            }
            C::Checkbox {
                label,
                name,
                flip_value,
                visibility_condition,
                enabled_condition,
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                self.field(label, name, enabled_condition, Kind::Check(*flip_value))
            }
            C::Slider {
                label,
                name,
                visibility_condition,
                enabled_condition,
                ..
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                self.field(label, name, enabled_condition, Kind::Slider)
            }
            C::DisplayOnlyField {
                label,
                name,
                visibility_condition,
                enabled_condition,
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                match name.as_deref().filter(|n| *n != "blankfield") {
                    Some(name) => self.field(label, name, enabled_condition, Kind::Shown),
                    None => {
                        let (text, style) = styled(&self.judge.display(label));
                        Some(Item::Text { text, style })
                    }
                }
            }
            C::SettingSelector {
                label,
                options,
                visibility_condition,
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                let options: Vec<Preset> = options
                    .iter()
                    .map(|o| Preset {
                        label: self.judge.display(&o.label),
                        assignments: o
                            .assignments
                            .iter()
                            .map(|a| (a.name.clone(), a.value))
                            .collect(),
                    })
                    .collect();
                let current = self.values.as_ref().and_then(|v| {
                    options.iter().position(|o| {
                        !o.assignments.is_empty()
                            && o.assignments.iter().all(|(name, want)| {
                                let now = v.number(name);
                                (now - want).abs() <= 1e-6 * want.abs().max(1.0)
                            })
                    })
                });
                Some(Item::Presets {
                    label: self.judge.display(label),
                    options,
                    current,
                })
            }
            C::RuntimeValue {
                label,
                name,
                visibility_condition,
            } => {
                if !self.shown(visibility_condition) {
                    return None;
                }
                Some(Item::Live {
                    label: self.judge.display(label),
                    channel: name.clone(),
                    units: self
                        .def
                        .output_channels
                        .get(name)
                        .map(|c| c.units.clone())
                        .unwrap_or_default(),
                })
            }
            C::LiveGraph {
                name,
                title,
                channels,
                ..
            } => {
                let title = self.judge.display(title);
                let title = title.trim();
                Some(Item::Graph {
                    name: name.clone(),
                    title: (!title.is_empty() && !title.eq_ignore_ascii_case("graph"))
                        .then(|| title.to_string()),
                    lines: channels.iter().filter_map(|c| self.graph_line(c)).collect(),
                })
            }
            C::Table { name } => Some(self.named_panel(name, None, depth)),
            C::Indicator {
                expression,
                label_off,
                label_on,
            } => {
                self.expressions.push(expression.clone());
                Some(Item::Indicator(Light {
                    expression: expression.clone(),
                    off: self.judge.display(label_off),
                    on: self.judge.display(label_on),
                    off_tone: Tone::Plain,
                    on_tone: Tone::Ok,
                }))
            }
            C::CommandButton {
                label,
                command,
                enabled_condition,
                ..
            } => {
                let enabled = self.shown(enabled_condition);
                Some(Item::Command {
                    label: self.judge.display(label),
                    command: command.clone(),
                    enabled,
                })
            }
            C::Gauge { name, .. } => Some(self.gauge(name)),
        }
    }

    fn gauge(&mut self, name: &str) -> Item {
        let Some(gauge) = self.def.gauges.get(name) else {
            return Item::Other {
                what: "missing gauge".into(),
                name: name.into(),
            };
        };
        let title = self.judge.display(&gauge.title);
        let units = self.judge.display(&gauge.units);
        let context = match (&self.gauge_context, &self.values) {
            (None, Some(v)) => self
                .gauge_context
                .insert(gauge_expr_context(v.def, v.tune, v.cache)),
            // The first pass has no values, and keeps nothing it makes.
            _ => self.gauge_context.get_or_insert_default(),
        };
        Item::Gauge(gauge_info(gauge, context, title, units))
    }

    /// A `graphLine`: the channel comes first, a range may follow.
    fn graph_line(&mut self, line: &str) -> Option<GraphLine> {
        let name = line.split(',').next().unwrap_or_default().trim();
        if name.is_empty() {
            return None;
        }
        let channel = self.def.output_channels.get(name);
        let label = channel
            .and_then(|c| c.label.clone())
            .filter(|l| !l.trim().is_empty());
        let units = channel.map(|c| c.units.clone()).unwrap_or_default();
        Some(GraphLine {
            channel: name.to_string(),
            label: label.map_or_else(|| name.to_string(), |l| self.judge.display(&l)),
            units: self.judge.display(&units),
        })
    }

    /// A panel by name: a dialog (or `std_*` panel), a table, a curve, or
    /// something not drawn yet.
    fn named_panel(&mut self, name: &str, position: Option<String>, depth: usize) -> Item {
        if let Some(panel) = self.def.indicator_panels.get(name) {
            let lights = panel
                .indicators
                .iter()
                .map(|i| {
                    self.expressions.push(i.expression.clone());
                    Light {
                        expression: i.expression.clone(),
                        off: self.judge.display(&i.label_off),
                        on: self.judge.display(&i.label_on),
                        off_tone: Tone::of(i.color_off_bg.as_deref(), Tone::Plain),
                        on_tone: Tone::of(i.color_on_bg.as_deref(), Tone::Ok),
                    }
                })
                .collect();
            return Item::Lights {
                columns: panel.columns,
                lights,
            };
        }
        if let Some(panel) = self.def.readout_panels.get(name) {
            return Item::Readouts {
                columns: panel.columns,
                readouts: panel
                    .readouts
                    .iter()
                    .map(|r| Readout {
                        channel: r.channel.clone(),
                        title: self.judge.display(&r.title),
                        units: self.judge.display(&r.units),
                        digits: r.digits,
                    })
                    .collect(),
            };
        }
        if let Some(dialog) = self.dialog(name) {
            if depth >= MAX_DEPTH {
                return Item::Other {
                    what: "panel nested too deep".into(),
                    name: name.into(),
                };
            }
            return Item::Panel(self.panel(&dialog, position, depth + 1));
        }
        if let Some(table) = self.def.get_table_by_name_or_map(name) {
            return Item::Table {
                name: table.name.clone(),
                title: table.title.clone(),
            };
        }
        if let Some(curve) = self.def.curves.get(name) {
            return Item::Curve {
                name: curve.name.clone(),
                title: curve.title.clone(),
            };
        }
        if self.def.port_editors.contains_key(name) || name == "std_port_edit" {
            return Item::Other {
                what: "portEditor".into(),
                name: name.into(),
            };
        }
        Item::Other {
            what: "missing".into(),
            name: name.into(),
        }
    }

    fn field(
        &mut self,
        label: &str,
        name: &str,
        enabled_condition: &Option<String>,
        kind: Kind,
    ) -> Option<Item> {
        let def = self.def;
        let Some(constant) = def.constants.get(name) else {
            // A label row: a name the INI doesn't define.
            let (text, style) = styled(&self.judge.display(label));
            return Some(Item::Text { text, style });
        };
        let enabled = match enabled_condition {
            Some(c) => self.judge.holds(c),
            None => constant
                .visibility_condition
                .as_deref()
                .is_none_or(|c| self.judge.holds(c)),
        };
        let label = self.judge.display(label);
        let units = self.judge.display(&constant.units);
        let number = |w: &Self| w.values.as_ref().map(|v| v.number(name)).unwrap_or(0.0);
        let control = match (&constant.data_type, &constant.shape, kind) {
            (DataType::String, _, _) => {
                self.strings.push(name.to_string());
                Control::Text {
                    value: String::new(),
                }
            }
            (_, Shape::Scalar, Kind::Check(flip)) => Control::Check {
                on: (number(self) != 0.0) != flip,
                flip,
            },
            (DataType::Bits, _, Kind::Shown) => {
                let raw = number(self) as usize;
                Control::Shown {
                    text: constant
                        .bit_options
                        .get(raw)
                        .map(|s| s.trim().trim_matches('"').to_string())
                        .unwrap_or_else(|| raw.to_string()),
                }
            }
            (DataType::Bits, _, _) => {
                let options = choices(&constant.bit_options);
                let value = number(self) as u32;
                if is_on_off(&options) {
                    Control::Check {
                        on: value == 1,
                        flip: false,
                    }
                } else {
                    Control::Choice { options, value }
                }
            }
            (_, Shape::Scalar, Kind::Shown) => Control::Shown {
                text: format!(
                    "{}{}",
                    libretune_core::table_grid::format_value(number(self), constant.digits),
                    if units.is_empty() {
                        String::new()
                    } else {
                        format!(" {units}")
                    }
                ),
            },
            (_, Shape::Scalar, kind) => Control::Number {
                value: number(self),
                format: ValueFormat {
                    units,
                    ..ValueFormat::of(constant)
                },
                slider: matches!(kind, Kind::Slider),
            },
            (_, shape, _) => Control::Array {
                count: shape.element_count(),
            },
        };
        Some(Item::Field(Field {
            label,
            name: name.to_string(),
            help: constant.help.clone(),
            enabled,
            power_cycle: def.requires_power_cycle.iter().any(|n| n == name),
            control,
        }))
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Field,
    Check(bool),
    Slider,
    Shown,
}

impl Backend {
    /// The dialog `name` (or a `std_*` panel) ready to draw.
    pub async fn dialog_page(&self, name: String) -> BackendResult<DialogPage> {
        // First pass: which names the page's expressions use.
        let names = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let mut walk = Walk {
                def,
                judge: Names::default(),
                values: None,
                strings: Vec::new(),
                expressions: Vec::new(),
                gauge_context: None,
            };
            let dialog = walk
                .dialog(&name)
                .ok_or_else(|| format!("Dialog {name} not found"))?;
            walk.panel(&dialog, None, 0);
            walk.judge.0
        };
        let strings =
            crate::string_context::build_string_context_filtered(self, Some(&names)).await;

        let (mut page, wanted) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let cache = self.tune_cache.lock().await;
            let tune = self.current_tune.lock().await;
            let values = collect_scalar_constant_values(def, tune.as_ref(), cache.as_ref());
            let mut walk = Walk {
                def,
                judge: Tune {
                    values: &values,
                    strings: &strings,
                },
                values: Some(Values {
                    def,
                    tune: tune.as_ref(),
                    cache: cache.as_ref(),
                }),
                strings: Vec::new(),
                expressions: Vec::new(),
                gauge_context: None,
            };
            let dialog = walk
                .dialog(&name)
                .ok_or_else(|| format!("Dialog {name} not found"))?;
            let body = walk.panel(&dialog, None, 0);
            let title = walk.judge.display(&dialog.title);
            let constants = walk
                .expressions
                .iter()
                .flat_map(|e| crate::string_context::referenced_identifiers(e))
                .filter(|n| def.constants.contains_key(n))
                .filter_map(|n| values.get(&n).map(|v| (n, *v)))
                .collect();
            (
                DialogPage {
                    name: dialog.name.clone(),
                    title: if title.trim().is_empty() {
                        dialog.name.clone()
                    } else {
                        title
                    },
                    topic_help: dialog.topic_help.clone(),
                    body,
                    constants,
                },
                walk.strings,
            )
        };
        let mut read = HashMap::new();
        for name in wanted {
            let value = self
                .get_constant_string_value(name.clone())
                .await
                .unwrap_or_default();
            read.insert(name, value);
        }
        if !read.is_empty() {
            fill_strings(&mut page.body, &read);
        }
        Ok(page)
    }
}

fn fill_strings(panel: &mut Panel, read: &HashMap<String, String>) {
    for item in &mut panel.items {
        match item {
            Item::Panel(p) => fill_strings(p, read),
            Item::Field(Field {
                name,
                control: Control::Text { value },
                ..
            }) => {
                if let Some(v) = read.get(name) {
                    *value = v.clone();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod wideband_tests {
    use super::wideband::{channels, command, sensor};

    #[test]
    fn the_wideband_panel_reads_its_state() {
        assert_eq!(command(Some(1.2)), Some("Done"));
        assert_eq!(command(Some(3.0)), Some("Failed"));
        assert_eq!(command(Some(9.0)), None);
        assert_eq!(command(None), None);
        assert_eq!(sensor(Some(300.0), Some(780.0)), "LSU 4.9");
        assert_eq!(sensor(Some(90.0), Some(780.0)), "LSU 4.2");
        assert_eq!(sensor(Some(300.0), Some(200.0)), "sensor cold");
        assert_eq!(sensor(Some(1000.0), Some(780.0)), "?");
        assert_eq!(sensor(None, Some(780.0)), "—");
        assert_eq!(channels().count(), 7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIALOG_INI: &str = r##"
[MegaTune]
signature = "dialog test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
mode = bits, U08, 0, [0:1], "Off", "INVALID", "On", ""
level = scalar, U08, 1, "ms", 0.1, 0, 0, 25.5, 1
hidden = scalar, U08, 2, "ms", 1, 0, 0, 255, 0
greyed = scalar, U08, 3, "ms", 1, 0, 0, 255, 0
bins = array, U08, 4, [2], "rpm", 1, 0, 0, 255, 0
cells = array, U08, 8, [2x2], "%", 1, 0, 0, 255, 0

[UserDefined]
dialog = inner, "Inner settings"
    field = "Greyed when off", greyed, { mode == 2 }

dialog = presets, "Presets"
    settingSelector = "Common setups"
        settingOption = "Zero", level=0, greyed=0
        settingOption = "Some", level=1.5, greyed=3

dialog = meters, "Meters"
    gauge = levelGauge, West
    gauge = goneGauge
    liveGraph = meters_1, "Graph", South
        graphLine = speed
        graphLine = unknown, "x", 0, 100
    liveGraph = meters_2, "Speeds", South

dialog = row, "Row", xAxis
    field = "Level", level
    panel = inner
    panel = levelTbl

dialog = border, "Border"
    panel = presets, North
    panel = inner, West
    panel = levelTbl, Center

dialog = onlyWhenOn, ""
    field = "Shown when on", greyed, { mode == 2 }, {}

dialog = outer, "Outer"
    field = "#Heading"
    field = "Mode", mode
    field = "Level", level
    field = "Hidden when off", hidden, { mode == 2 }, {}
    panel = inner, West
    panel = gone, East, {}, { mode == 2 }
    panel = onlyWhenOn, South

[TableEditor]
table = levelTbl, levelMap, "Levels", 1
    xBins = bins, speed
    yBins = bins, speed
    zBins = cells

[GaugeConfigurations]
levelGauge = speed, "Speed", "rpm", 0, { level * 100 }, 10, 20, { level * 80 }, 900, 1, 1

[OutputChannels]
ochBlockSize = 4
speed = scalar, U16, 0, "rpm", 1, 0
"##;

    #[tokio::test]
    async fn panels_the_ini_puts_in_a_row_stand_beside_each_other() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = Backend::new(crate::testing::RecordingHost::new());
        let def = crate::test_fixtures::parse(DIALOG_INI);
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        cache.load_page(def.constants["mode"].page, vec![0; 16]);
        *session.tune_cache.lock().await = Some(cache);
        *session.definition.lock().await = Some(def);
        let shape = |page: DialogPage| -> Vec<String> {
            page.body
                .items
                .iter()
                .map(|i| match i {
                    Item::Panel(p) => format!(
                        "{}{}{}",
                        if p.beside { "beside " } else { "" },
                        p.name,
                        if matches!(p.items[..], [Item::Table { .. }]) {
                            "table"
                        } else {
                            ""
                        }
                    ),
                    Item::Field(f) => f.name.clone(),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        let row = session.dialog_page("row".into()).await.unwrap();
        assert_eq!(shape(row), ["level", "beside inner", "beside table"]);
        let border = session.dialog_page("border".into()).await.unwrap();
        assert_eq!(
            shape(border),
            ["presets", "beside inner", "beside table"],
            "the centre joins the row its sides make"
        );
    }

    #[tokio::test]
    async fn gauges_and_graphs_come_ready_to_draw() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = Backend::new(crate::testing::RecordingHost::new());
        let def = crate::test_fixtures::parse(DIALOG_INI);
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        // level (offset 1) is 50 × 0.1 = 5.
        let mut bytes = vec![0; 16];
        bytes[1] = 50;
        cache.load_page(def.constants["mode"].page, bytes);
        *session.tune_cache.lock().await = Some(cache);
        *session.definition.lock().await = Some(def);
        let page = session.dialog_page("meters".into()).await.unwrap();
        let [Item::Gauge(gauge), Item::Other { what, name }, Item::Graph { title, lines, .. }, Item::Graph { title: named, .. }] =
            &page.body.items[..]
        else {
            panic!("{:?}", page.body.items)
        };
        assert_eq!((gauge.channel.as_str(), gauge.lo), ("speed", 0.));
        assert_eq!((gauge.hi, gauge.high_warning), (500., 400.), "from level");
        assert_eq!(
            (what.as_str(), name.as_str()),
            ("missing gauge", "goneGauge")
        );
        assert_eq!(*title, None, "\"Graph\" says nothing");
        assert_eq!(named.as_deref(), Some("Speeds"));
        let lines: Vec<_> = lines
            .iter()
            .map(|l| (l.channel.as_str(), l.units.as_str()))
            .collect();
        assert_eq!(lines, [("speed", "rpm"), ("unknown", "")]);
    }

    #[test]
    fn choices_leave_out_invalid_and_name_empty_ones() {
        let opts: Vec<String> = ["\"Off\"", "INVALID", "On", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            choices(&opts),
            vec![
                (0, "Off".into()),
                (2, "On".into()),
                (3, "Not Assigned".into())
            ]
        );
    }

    #[tokio::test]
    async fn a_preset_reads_as_picked_while_the_tune_matches_it() {
        let session = Backend::new(crate::testing::RecordingHost::new());
        let def = crate::test_fixtures::parse(DIALOG_INI);
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        cache.load_page(def.constants["mode"].page, vec![0; 16]);
        *session.tune_cache.lock().await = Some(cache);
        *session.definition.lock().await = Some(def);
        let current = |page: DialogPage| match &page.body.items[0] {
            Item::Presets { current, .. } => *current,
            other => panic!("{other:?}"),
        };
        let page = session.dialog_page("presets".into()).await.unwrap();
        assert_eq!(current(page), Some(0), "all zero");
        let Item::Presets { options, .. } = &session
            .dialog_page("presets".into())
            .await
            .unwrap()
            .body
            .items[0]
        else {
            unreachable!()
        };
        session
            .apply_preset(options[1].assignments.clone())
            .await
            .unwrap();
        let page = session.dialog_page("presets".into()).await.unwrap();
        assert_eq!(current(page), Some(1));
        session.update_constant("greyed".into(), 4.0).await.unwrap();
        let page = session.dialog_page("presets".into()).await.unwrap();
        assert_eq!(current(page), None, "Custom");
    }

    #[test]
    fn ini_colours_become_tones() {
        assert_eq!(Tone::of(Some("red"), Tone::Ok), Tone::Danger);
        assert_eq!(Tone::of(Some(" Yellow "), Tone::Ok), Tone::Warn);
        assert_eq!(Tone::of(Some("white"), Tone::Ok), Tone::Ok, "says nothing");
        assert_eq!(Tone::of(None, Tone::Plain), Tone::Plain);
    }

    #[test]
    fn only_plain_off_on_pairs_become_switches() {
        let pair = |a: &str, b: &str| vec![(0, a.to_string()), (1, b.to_string())];
        assert!(is_on_off(&pair("false", "true")));
        assert!(is_on_off(&pair("Off", "On")));
        assert!(!is_on_off(&pair("On", "Off")), "reversed");
        assert!(!is_on_off(&pair("Batch", "Sequential")));
    }

    #[tokio::test]
    async fn a_page_hides_greys_and_nests_by_the_tune() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = Backend::new(crate::testing::RecordingHost::new());
        let def = crate::test_fixtures::parse(DIALOG_INI);
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        cache.load_page(def.constants["mode"].page, vec![0; 16]);
        *session.tune_cache.lock().await = Some(cache);
        *session.definition.lock().await = Some(def);
        let page = session.dialog_page("outer".into()).await.unwrap();
        assert_eq!(page.title, "Outer");
        let items = &page.body.items;
        let labels: Vec<String> = items
            .iter()
            .map(|i| match i {
                Item::Text { text, .. } => format!("text {text}"),
                Item::Field(f) => format!("field {}", f.name),
                Item::Panel(p) => format!("panel {}", p.name),
                other => format!("{other:?}"),
            })
            .collect();
        // mode is 0 (Off): the hidden field and the conditioned panel go,
        // and so does onlyWhenOn, whose one field is hidden: no empty frame.
        assert_eq!(
            labels,
            ["text Heading", "field mode", "field level", "panel inner"]
        );
        let Item::Field(mode) = &items[1] else {
            unreachable!()
        };
        assert!(
            matches!(&mode.control, Control::Choice { value: 0, options } if options.len() == 3)
        );
        let Item::Panel(inner) = &items[3] else {
            unreachable!()
        };
        assert_eq!(inner.title.as_deref(), Some("Inner settings"));
        assert_eq!(inner.position.as_deref(), Some("West"));
        let Item::Field(greyed) = &inner.items[0] else {
            unreachable!()
        };
        assert!(!greyed.enabled);

        session.update_constant("mode".into(), 2.0).await.unwrap();
        let page = session.dialog_page("outer".into()).await.unwrap();
        let names: Vec<_> = page
            .body
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Field(f) => Some(f.name.clone()),
                Item::Other { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            names,
            ["mode", "level", "hidden", "gone"],
            "shown, and a missing panel named"
        );
        assert!(
            page.body.items.iter().any(
                |i| matches!(i, Item::Panel(p) if p.name == "onlyWhenOn" && p.items.len() == 1)
            ),
            "its field shown, the panel is back"
        );
    }
}
