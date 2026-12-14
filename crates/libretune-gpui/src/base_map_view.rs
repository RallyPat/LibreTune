//! Tools › Generate Base Map…: a starting tune from a few things about the
//! engine. The backend generates the VE, ignition and AFR tables (over the
//! tune's own bins) and reqFuel, and writes them; that's one entry in the
//! change history, so Undo takes it back.

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::table_internals::ValueFormat;
use libretune_core::table_grid;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::table_view::Shown;
use crate::theme::text;
use crate::ui::{button, note, number_field, primary_button, segmented};

/// The engine, as typed and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Engine {
    pub cylinders: u8,
    pub displacement_cc: f64,
    pub injector_cc: f64,
    pub fuel: &'static str,
    pub aspiration: &'static str,
    pub stroke: &'static str,
    pub injection: &'static str,
    pub ignition: &'static str,
    pub idle_rpm: u16,
    pub redline_rpm: u16,
    /// Absolute kPa, when boosted.
    pub boost_kpa: Option<f64>,
    /// AFR, when given.
    pub wot_afr: Option<f64>,
}

/// The typed text of each field, in the INI's units (boost already above
/// atmosphere in kPa, the WOT target as AFR).
pub struct Typed<'a> {
    pub cylinders: &'a str,
    pub displacement: &'a str,
    pub injector: &'a str,
    pub idle: &'a str,
    pub redline: &'a str,
    /// kPa above atmosphere, when boosted.
    pub boost: Option<&'a str>,
    pub wot: &'a str,
}

fn number(name: &str, text: &str) -> Result<Option<f64>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    table_grid::parse_entry(t)
        .map(Some)
        .map_err(|_| format!("{name}: “{t}” is not a number"))
}

fn within(name: &str, text: &str, lo: f64, hi: f64, unit: &str) -> Result<f64, String> {
    match number(name, text)? {
        Some(v) if (lo..=hi).contains(&v) => Ok(v),
        _ => Err(format!("{name}: enter {lo} to {hi}{unit}")),
    }
}

/// Check what was typed. `boost` and `wot` arrive already converted back
/// to kPa above atmosphere and AFR by the caller.
pub fn check(
    t: &Typed,
    choices: (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ),
    boost_kpa_above: impl Fn(f64) -> f64,
    wot_afr: impl Fn(f64) -> f64,
) -> Result<Engine, String> {
    let (fuel, aspiration, stroke, injection, ignition) = choices;
    let cylinders = within("Cylinders", t.cylinders, 1.0, 16.0, "")?;
    if cylinders.fract() != 0.0 {
        return Err("Cylinders: a whole number".into());
    }
    let displacement_cc = within("Displacement", t.displacement, 50.0, 10000.0, " cc")?;
    let injector_cc = within("Injectors", t.injector, 50.0, 5000.0, " cc/min")?;
    let idle_rpm = within("Idle", t.idle, 300.0, 20000.0, " RPM")?.round() as u16;
    let redline_rpm = within("Redline", t.redline, 300.0, 20000.0, " RPM")?.round() as u16;
    if redline_rpm <= idle_rpm {
        return Err("Redline has to be above idle".into());
    }
    let boost_kpa = match t.boost {
        Some(text) => match number("Boost", text)? {
            Some(v) if v > 0.0 => Some(101.325 + boost_kpa_above(v)),
            Some(_) => return Err("Boost: enter how far above atmosphere".into()),
            None => None,
        },
        None => None,
    };
    let wot = number("WOT target", t.wot)?.map(wot_afr);
    Ok(Engine {
        cylinders: cylinders as u8,
        displacement_cc,
        injector_cc,
        fuel,
        aspiration,
        stroke,
        injection,
        ignition,
        idle_rpm,
        redline_rpm,
        boost_kpa,
        wot_afr: wot,
    })
}

pub struct BaseMapForm {
    backend: BackendHandle,
    window: AnyWindowHandle,
    fuel: &'static str,
    aspiration: &'static str,
    stroke: &'static str,
    injection: &'static str,
    ignition: &'static str,
    cylinders: Entity<InputState>,
    displacement: Entity<InputState>,
    injector: Entity<InputState>,
    idle: Entity<InputState>,
    redline: Entity<InputState>,
    boost: Entity<InputState>,
    wot: Entity<InputState>,
    boost_shown: Shown,
    wot_shown: Shown,
    working: bool,
    problem: Option<String>,
}

impl BaseMapForm {
    fn new(
        backend: BackendHandle,
        handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prefs = crate::units::Units::get(cx);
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
            backend,
            window: handle,
            fuel: "Gasoline",
            aspiration: "NA",
            stroke: "four_stroke",
            injection: "sequential",
            ignition: "wasted_spark",
            cylinders: field("4"),
            displacement: field("2000"),
            injector: field("440"),
            idle: field("800"),
            redline: field("6500"),
            boost: field(""),
            wot: field(""),
            boost_shown: Shown::new(&format("kPa"), &prefs),
            wot_shown: Shown::new(&format("AFR"), &prefs),
            working: false,
            problem: None,
        }
    }

    fn checked(&mut self, cx: &mut Context<Self>) -> Option<Engine> {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let (cyl, disp, inj, idle, red, boost, wot) = (
            text(&self.cylinders),
            text(&self.displacement),
            text(&self.injector),
            text(&self.idle),
            text(&self.redline),
            text(&self.boost),
            text(&self.wot),
        );
        let typed = Typed {
            cylinders: &cyl,
            displacement: &disp,
            injector: &inj,
            idle: &idle,
            redline: &red,
            boost: (self.aspiration != "NA").then_some(boost.as_str()),
            wot: &wot,
        };
        let (b, w) = (self.boost_shown.clone(), self.wot_shown.clone());
        match check(
            &typed,
            (
                self.fuel,
                self.aspiration,
                self.stroke,
                self.injection,
                self.ignition,
            ),
            |v| b.unvalue(v),
            |v| w.unvalue(v),
        ) {
            Ok(engine) => {
                self.problem = None;
                Some(engine)
            }
            Err(p) => {
                self.problem = Some(p);
                cx.notify();
                None
            }
        }
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        let Some(e) = self.checked(cx) else {
            return;
        };
        self.working = true;
        cx.notify();
        let done = self.backend.run(move |b| async move {
            let map = b
                .generate_base_map(
                    e.cylinders,
                    e.displacement_cc,
                    e.injector_cc,
                    e.fuel.into(),
                    e.aspiration.into(),
                    e.stroke.into(),
                    e.injection.into(),
                    e.ignition.into(),
                    e.idle_rpm,
                    e.redline_rpm,
                    e.boost_kpa,
                    e.wot_afr,
                )
                .await?;
            b.apply_base_map(map).await
        });
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let result = done.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.working = false;
                match result.map(|v| applied(&v)) {
                    Ok((written, errors)) if errors.is_empty() && !written.is_empty() => {
                        let _ = window.update(cx, |_, window, cx| window.close_dialog(cx));
                        notify::toast(
                            window,
                            Toast::Success,
                            format!("Wrote {}. Undo takes it back.", written.join(", ")),
                            cx,
                        );
                    }
                    Ok((written, errors)) => {
                        let mut lines = Vec::new();
                        if !written.is_empty() {
                            lines.push(format!("Wrote {}.", written.join(", ")));
                        }
                        lines.extend(errors);
                        this.problem = Some(lines.join(" "));
                    }
                    Err(e) => this.problem = Some(format!("Couldn't generate it: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// What `apply_base_map` wrote, and what it couldn't.
pub fn applied(v: &serde_json::Value) -> (Vec<String>, Vec<String>) {
    let strings = |key: &str| {
        v.get(key)
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    (strings("applied"), strings("errors"))
}

impl Render for BaseMapForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let me = cx.entity().downgrade();
        let pick = move |set: fn(&mut BaseMapForm, &'static str)| {
            let me = me.clone();
            move |v: &'static str, cx: &mut App| {
                let _ = me.update(cx, |f, cx| {
                    set(f, v);
                    cx.notify();
                });
            }
        };
        let row = |label: &'static str, control: AnyElement| {
            h_flex()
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
        let choice = |id: &'static str,
                      options: Vec<(&'static str, &'static str)>,
                      now: &'static str,
                      set: fn(&mut BaseMapForm, &'static str)| {
            segmented(id, options, now, &lt, pick(set)).into_any_element()
        };
        let boosted = self.aspiration != "NA";
        v_flex()
            .id("base-map")
            .max_h(px(520.))
            .overflow_y_scrollbar()
            .gap(px(12.))
            .child(note(
                "Writes the VE, ignition and AFR tables (over their current bins) and reqFuel \
                 from a few things about the engine. One step to undo; burn when you're happy.",
                &lt,
            ))
            .child(row("Cylinders", field(&self.cylinders, "".into(), cx)))
            .child(row(
                "Displacement",
                field(&self.displacement, "cc".into(), cx),
            ))
            .child(row("Injectors", field(&self.injector, "cc/min".into(), cx)))
            .child(row(
                "Fuel",
                choice(
                    "bm-fuel",
                    vec![
                        ("Gasoline", "Gasoline"),
                        ("E85", "E85"),
                        ("E100", "E100"),
                        ("Methanol", "Methanol"),
                        ("LPG", "LPG"),
                    ],
                    self.fuel,
                    |f, v| f.fuel = v,
                ),
            ))
            .child(row(
                "Aspiration",
                choice(
                    "bm-aspiration",
                    vec![
                        ("Natural", "NA"),
                        ("Turbo", "Turbo"),
                        ("Supercharged", "Supercharged"),
                    ],
                    self.aspiration,
                    |f, v| f.aspiration = v,
                ),
            ))
            .child(row(
                "Engine",
                choice(
                    "bm-stroke",
                    vec![("Four-stroke", "four_stroke"), ("Two-stroke", "two_stroke")],
                    self.stroke,
                    |f, v| f.stroke = v,
                ),
            ))
            .child(row(
                "Injection",
                choice(
                    "bm-injection",
                    vec![
                        ("Sequential", "sequential"),
                        ("Batch", "batch"),
                        ("Simultaneous", "simultaneous"),
                        ("Throttle body", "throttle_body"),
                    ],
                    self.injection,
                    |f, v| f.injection = v,
                ),
            ))
            .child(row(
                "Ignition",
                choice(
                    "bm-ignition",
                    vec![
                        ("Wasted spark", "wasted_spark"),
                        ("Coil on plug", "coil_on_plug"),
                        ("Distributor", "distributor"),
                    ],
                    self.ignition,
                    |f, v| f.ignition = v,
                ),
            ))
            .child(row("Idle", field(&self.idle, "RPM".into(), cx)))
            .child(row("Redline", field(&self.redline, "RPM".into(), cx)))
            .when(boosted, |f| {
                let units = self.boost_shown.units.clone();
                f.child(row("Boost above atmosphere", field(&self.boost, units, cx)))
            })
            .child({
                let units = self.wot_shown.units.clone();
                row("WOT target (optional)", field(&self.wot, units, cx))
            })
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .child(p)
            }))
    }
}

/// Tools › Generate Base Map….
pub fn open(backend: BackendHandle, handle: AnyWindowHandle, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| BaseMapForm::new(backend, handle, window, cx));
    // LIBRETUNE_DEBUG_BASE_MAP_WRITE=1: write it as soon as it opens.
    if cfg!(debug_assertions) && std::env::var_os("LIBRETUNE_DEBUG_BASE_MAP_WRITE").is_some() {
        let f = form.clone();
        cx.defer(move |cx| f.update(cx, |f, cx| f.apply(cx)));
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let working = form.read(cx).working;
        let f = form.clone();
        dialog
            .w(px(720.))
            .title("Generate Base Map")
            .child(form.clone())
            .footer(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(
                        button("bm-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button(
                            "bm-apply",
                            if working {
                                "Writing…"
                            } else {
                                "Write to the Tune"
                            },
                        )
                        .disabled(working)
                        .on_click(move |_, _, cx| f.update(cx, |f, cx| f.apply(cx))),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::{applied, check, Typed};

    fn typed<'a>(cylinders: &'a str, idle: &'a str, redline: &'a str) -> Typed<'a> {
        Typed {
            cylinders,
            displacement: "1800",
            injector: "230",
            idle,
            redline,
            boost: None,
            wot: "",
        }
    }

    const CHOICES: (&str, &str, &str, &str, &str) = (
        "Gasoline",
        "NA",
        "four_stroke",
        "sequential",
        "wasted_spark",
    );

    #[test]
    fn an_engine_is_checked_before_anything_is_generated() {
        let e = check(&typed("4", "850", "7000"), CHOICES, |v| v, |v| v).unwrap();
        assert_eq!((e.cylinders, e.idle_rpm, e.redline_rpm), (4, 850, 7000));
        assert_eq!(e.boost_kpa, None);
        assert!(check(&typed("4.5", "850", "7000"), CHOICES, |v| v, |v| v).is_err());
        assert_eq!(
            check(&typed("4", "7000", "850"), CHOICES, |v| v, |v| v).unwrap_err(),
            "Redline has to be above idle"
        );
        assert!(check(&typed("x", "850", "7000"), CHOICES, |v| v, |v| v)
            .unwrap_err()
            .contains("not a number"));
    }

    #[test]
    fn boost_is_typed_above_atmosphere_and_sent_absolute() {
        let mut t = typed("4", "850", "7000");
        t.boost = Some("100");
        let e = check(&t, CHOICES, |v| v, |v| v).unwrap();
        assert_eq!(e.boost_kpa, Some(201.325));
    }

    #[test]
    fn what_was_written_and_what_was_not() {
        let v = serde_json::json!({"applied": ["VE Table", "reqFuel = 9.8 ms"], "errors": ["No AFR table"]});
        assert_eq!(
            applied(&v),
            (
                vec!["VE Table".to_string(), "reqFuel = 9.8 ms".to_string()],
                vec!["No AFR table".to_string()]
            )
        );
    }
}
