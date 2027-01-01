//! An INI dialog in a tab: its panels as sections of field rows.
//!
//! What the page shows is the backend's [`DialogPage`]: nested panels
//! resolved, conditions evaluated, values read. A field is written when it
//! is left or Enter is pressed (numbers kept within their range), a choice
//! or a switch at once; the page is read again after each write, so fields
//! whose conditions changed follow. How its parts fill the pane is worked
//! out in [`crate::dialog_layout`].

use std::collections::{HashMap, VecDeque};

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::dialog_page::{
    wideband, Control, DialogPage, Field, GraphLine, Item, Light, Panel, TextStyle,
    Tone as LightTone,
};
use libretune_backend::ecu_write;
use libretune_backend::ini_meta::GaugeInfo;
use libretune_core::display_units::UnitPrefs;
use libretune_core::ini::expression::{evaluate, identifiers, Expr, Parser};
use libretune_core::table_grid;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::curve_view::{CurveEvent, CurveView};
use crate::dialog_layout::{self, Block, Column, Reading, Row, GAP};
use crate::look::Lt;
use crate::menu_tree::Kind;
use crate::table_view::{Shown, TableEvent, TableView};
use crate::theme::text;
use crate::ui::{
    button, field_row, menu_row, number_field, page_heading, section_box, section_header,
    select_button, switch, tool_button,
};
use crate::units::Units;

pub enum DialogEvent {
    /// A field was written.
    Written,
    /// Open a table or curve the dialog names: its kind, name and title.
    Open(Kind, String, String),
    /// A table or curve shown in the page wrote new values: its kind and
    /// name (other copies read again).
    EmbedWritten(Kind, String),
}

impl EventEmitter<DialogEvent> for DialogView {}

pub struct DialogView {
    /// Its scroll offset, kept with the app's state.
    scroll: crate::view_state::KeptScroll,
    backend: BackendHandle,
    target: String,
    /// What the menu calls it: the heading when the INI gives no title.
    label: String,
    page: Option<DialogPage>,
    /// The page couldn't be read.
    error: Option<String>,
    /// The last write was refused, or a value was kept in range.
    problem: Option<String>,
    notice: Option<String>,
    /// The command being sent, and which send it is.
    running: Option<(String, u64)>,
    sends: u64,
    /// "Always Allow" was chosen on the command warning (a setting).
    commands_allowed: bool,
    /// Number and text fields' inputs, by constant.
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
    /// Sliders, by constant, and their values (as shown) to set at the
    /// next draw.
    sliders: HashMap<String, (Entity<SliderState>, Subscription)>,
    stale_sliders: HashMap<String, f32>,
    /// Text for an input at the next draw: its field was read again.
    stale: HashMap<String, String>,
    loads: u64,
    /// The live channels the page shows or its lights read, and their
    /// values now.
    watch: std::collections::HashSet<String>,
    live: HashMap<String, f64>,
    /// Each light's expression, parsed once (None if it doesn't parse).
    exprs: HashMap<String, Option<Expr>>,
    /// What the live parts show, to redraw only when that changes.
    shown_live: Vec<String>,
    /// The pane's size when last drawn, to lay the page out in.
    room: Size<Pixels>,
    /// The height its tables leave for the rest of the page.
    around_tables: f32,
    /// The last values of the channels on its live graphs, oldest first.
    history: HashMap<String, VecDeque<f64>>,
    #[cfg(debug_assertions)]
    debug_op: Option<String>,
    /// The project, for the tables' saved view settings.
    project_key: Option<String>,
    /// Tables and curves drawn in the page, by name.
    tables: HashMap<String, (Entity<TableView>, Subscription)>,
    /// The cells the assistant proposes, every table's, for the tables
    /// inside the page.
    proposed: Vec<(String, usize, usize, Option<bool>)>,
    /// How its tables and curves were left, for them to take when made.
    parts: std::collections::BTreeMap<String, crate::view_state::ViewState>,
    curves: HashMap<String, (Entity<CurveView>, Subscription)>,
    #[cfg(debug_assertions)]
    debug_ask: Option<String>,
    /// A field a search went to: the page scrolls to it and lights it.
    found: Option<FoundField>,
    /// Each find, counted, so a field found again lights again.
    finds: u64,
}

/// A field a search went to ([`DialogView::reveal`]).
struct FoundField {
    /// Its constant.
    name: String,
    run: u64,
    /// When it was first drawn lit (None: not drawn yet).
    lit: Option<std::time::Instant>,
    /// Where its row was last drawn, to scroll to.
    bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The page has been scrolled to it.
    scrolled: bool,
    /// Frames drawn while waiting for its row.
    waited: u8,
}

impl DialogView {
    /// Show field `name` (a constant on the page): scroll to it and light
    /// it, as a search that found it asks. A field the page doesn't show
    /// now is left; the page stays where it is.
    pub fn reveal(&mut self, name: String, cx: &mut Context<Self>) {
        self.finds += 1;
        self.found = Some(FoundField {
            name,
            run: self.finds,
            lit: None,
            bounds: Default::default(),
            scrolled: false,
            waited: 0,
        });
        cx.notify();
    }

    /// Scrolls to the found field once its row has been drawn, putting it
    /// a third of the way down; gives up after a second without it.
    fn scroll_to_found(&mut self, window: &mut Window) {
        let Some(found) = self.found.as_mut() else {
            return;
        };
        if found.scrolled {
            if found
                .lit
                .is_some_and(|t| t.elapsed() > crate::ui::motion::paced(crate::ui::motion::FOUND))
            {
                self.found = None;
            }
            return;
        }
        let Some(row) = found.bounds.get() else {
            found.waited += 1;
            if (self.page.is_some() && found.waited > 60) || found.waited > 240 {
                self.found = None;
            } else {
                window.request_animation_frame();
            }
            return;
        };
        let handle = self.scroll.handle();
        let view = handle.bounds();
        let offset = handle.offset();
        let max = handle.max_offset();
        let aim = view.origin.y + view.size.height / 3.;
        let y = (offset.y - (row.origin.y - aim)).min(px(0.)).max(-max.y);
        handle.set_offset(point(offset.x, y));
        found.scrolled = true;
        window.request_animation_frame();
    }

    /// The assistant's review changed: the tables inside mark its cells.
    pub fn set_proposed(
        &mut self,
        marks: Vec<(String, usize, usize, Option<bool>)>,
        cx: &mut Context<Self>,
    ) {
        if marks == self.proposed {
            return;
        }
        self.proposed = marks;
        for (view, _) in self.tables.values() {
            let marks = self.proposed.clone();
            view.update(cx, |v, cx| v.set_proposed(marks, cx));
        }
    }

    pub fn new(
        backend: BackendHandle,
        target: String,
        label: String,
        project_key: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            scroll: Default::default(),
            found: None,
            finds: 0,
            project_key,
            tables: HashMap::new(),
            proposed: Vec::new(),
            parts: Default::default(),
            curves: HashMap::new(),
            backend,
            target,
            label,
            page: None,
            error: None,
            problem: None,
            notice: None,
            inputs: HashMap::new(),
            stale: HashMap::new(),
            sliders: HashMap::new(),
            stale_sliders: HashMap::new(),
            loads: 0,
            running: None,
            sends: 0,
            commands_allowed: false,
            watch: Default::default(),
            live: HashMap::new(),
            exprs: HashMap::new(),
            shown_live: Vec::new(),
            room: Size::default(),
            around_tables: 0.,
            history: HashMap::new(),
            #[cfg(debug_assertions)]
            debug_op: std::env::var("LIBRETUNE_DEBUG_DIALOG_OP").ok(),
            #[cfg(debug_assertions)]
            debug_ask: None,
        };
        cx.observe_global::<Units>(|this, cx| {
            // Shown values follow the units.
            if let Some(page) = &this.page {
                this.stale = texts(page, cx);
            }
            cx.notify();
        })
        .detach();
        view.load(cx);
        let read = view
            .backend
            .run(|b| async move { b.get_settings().await.ok() });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(settings)) = read.await {
                let _ = this.update(cx, |this, _| {
                    this.commands_allowed = settings.controller_commands_allowed
                });
            }
        })
        .detach();
        view
    }

    /// A command button: send at once if commands are allowed, else warn
    /// first (Cancel / Send Once / Always Allow).
    fn ask_to_send(
        &mut self,
        command: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::WindowExt as _;
        if self.commands_allowed {
            self.send(command, label, cx);
            return;
        }
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let lt = Lt::get(cx).clone();
            let (once, always) = (this.clone(), this.clone());
            let (c1, l1, c2, l2) = (command.clone(), label.clone(), command.clone(), label.clone());
            dialog
                .w(px(480.))
                .title(format!("Send “{label}” to the ECU?"))
                .child(
                    v_flex()
                        .gap(px(10.))
                        .text_size(lt.text(text::BODY))
                        .child("This button sends a raw command straight to the ECU. It bypasses the tune's memory sync and may:")
                        .child(
                            v_flex()
                                .pl(px(12.))
                                .gap(px(2.))
                                .text_color(lt.colors.muted)
                                .child("• leave the tune out of step with the ECU")
                                .child("• switch outputs on (injectors, coils…)")
                                .child("• change how the ECU behaves"),
                        )
                        .child("Send it only if you know what it does."),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(px(8.))
                        .child(button("cmd-cancel", "Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(button("cmd-once", "Send Once").on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let _ = once.update(cx, |v, cx| v.send(c1.clone(), l1.clone(), cx));
                        }))
                        .child(Button::new("cmd-always").danger().label("Always Allow").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = always.update(cx, |v, cx| {
                                    v.allow_commands(cx);
                                    v.send(c2.clone(), l2.clone(), cx)
                                });
                            },
                        )),
                )
        });
    }

    fn allow_commands(&mut self, cx: &mut Context<Self>) {
        self.commands_allowed = true;
        let saved = self.backend.run(|b| async move {
            b.update_setting("controller_commands_allowed".into(), "true".into())
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |_, _| {
            let _ = saved.await;
        })
        .detach();
    }

    /// Send a controller command; give up waiting after 20 s.
    fn send(&mut self, command: String, label: String, cx: &mut Context<Self>) {
        self.sends += 1;
        let send = self.sends;
        self.running = Some((command.clone(), send));
        self.problem = None;
        self.notice = None;
        cx.notify();
        let sent = self.backend.run(move |b| async move {
            b.execute_controller_command(command)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = sent.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this.running.as_ref().is_some_and(|(_, s)| *s == send) {
                    this.running = None;
                    match result {
                        Ok(()) => this.notice = Some(format!("Sent “{label}”")),
                        Err(e) => this.problem = Some(format!("Couldn't send “{label}”: {e}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(20))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.running.as_ref().is_some_and(|(_, s)| *s == send) {
                    this.running = None;
                    this.problem = Some("The ECU didn't answer within 20 s".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Read the page from the backend.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.loads += 1;
        let this_load = self.loads;
        let target = self.target.clone();
        let read = self
            .backend
            .run(|b| async move { b.dialog_page(target).await.map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if this_load != this.loads {
                    return;
                }
                match result {
                    Ok(page) => {
                        this.stale = texts(&page, cx);
                        this.stale_sliders = slider_values(&page, cx);
                        this.watch_live(&page);
                        this.embed(&page, cx);
                        this.page = Some(page);
                        this.error = None;
                        #[cfg(debug_assertions)]
                        this.run_debug_ops(cx);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Note which live channels the page uses, and parse its lights.
    fn watch_live(&mut self, page: &DialogPage) {
        self.watch.clear();
        self.exprs.clear();
        let mut lights = Vec::new();
        let mut graphed = Vec::new();
        each_item(&page.body, &mut |item| match item {
            Item::Live { channel, .. } => {
                self.watch.insert(channel.clone());
            }
            Item::Readouts { readouts, .. } => {
                self.watch
                    .extend(readouts.iter().map(|r| r.channel.clone()));
            }
            Item::Gauge(gauge) => {
                self.watch.insert(gauge.channel.clone());
            }
            Item::Graph { lines, .. } => graphed.extend(lines.iter().map(|l| l.channel.clone())),
            Item::Indicator(light) => lights.push(light.expression.clone()),
            Item::Lights { lights: l, .. } => lights.extend(l.iter().map(|l| l.expression.clone())),
            Item::Wideband => self.watch.extend(wideband::channels().map(String::from)),
            _ => {}
        });
        self.watch.extend(graphed.iter().cloned());
        self.history.retain(|name, _| graphed.contains(name));
        for name in graphed {
            self.history.entry(name).or_default();
        }
        for expression in lights {
            self.watch.extend(
                identifiers(&expression)
                    .into_iter()
                    .filter(|n| !page.constants.contains_key(n)),
            );
            let parsed = Parser::new(&expression).parse().ok();
            self.exprs.insert(expression, parsed);
        }
    }

    /// Make (or read again) the tables and curves the page shows.
    fn embed(&mut self, page: &DialogPage, cx: &mut Context<Self>) {
        let (mut tables, mut curves) = (Vec::new(), Vec::new());
        each_item(&page.body, &mut |item| match item {
            Item::Table { name, .. } => tables.push(name.clone()),
            Item::Curve { name, .. } => curves.push(name.clone()),
            _ => {}
        });
        self.tables.retain(|name, _| tables.contains(name));
        self.curves.retain(|name, _| curves.contains(name));
        for name in tables {
            if let Some((view, _)) = self.tables.get(&name) {
                view.update(cx, |v, cx| v.load(cx));
                continue;
            }
            let (backend, project) = (self.backend.clone(), self.project_key.clone());
            let saved = self.parts.remove(&format!("table:{name}"));
            let proposed = self.proposed.clone();
            let view = cx.new(|cx| {
                let mut view = TableView::new(backend, name.clone(), project, cx).in_dialog();
                if let Some(saved) = saved {
                    view.restore_view(saved);
                }
                view.set_proposed(proposed, cx);
                view
            });
            let from = name.clone();
            let sub = cx.subscribe(&view, move |_, _, event: &TableEvent, cx| {
                if matches!(event, TableEvent::Written) {
                    cx.emit(DialogEvent::EmbedWritten(Kind::Table, from.clone()));
                }
            });
            self.tables.insert(name, (view, sub));
        }
        for name in curves {
            if let Some((view, _)) = self.curves.get(&name) {
                view.update(cx, |v, cx| v.load(cx));
                continue;
            }
            let backend = self.backend.clone();
            let saved = self.parts.remove(&format!("curve:{name}"));
            let view = cx.new(|cx| {
                let mut view = CurveView::new(backend, name.clone(), cx).in_dialog();
                view.restore_view(saved.unwrap_or_default());
                view
            });
            let from = name.clone();
            let sub = cx.subscribe(&view, move |_, _, event: &CurveEvent, cx| {
                if matches!(event, CurveEvent::Written) {
                    cx.emit(DialogEvent::EmbedWritten(Kind::Curve, from.clone()));
                }
            });
            self.curves.insert(name, (view, sub));
        }
    }

    /// Another copy of table or curve `name` wrote: the page's copy reads
    /// again.
    pub fn embed_written(&mut self, kind: Kind, name: &str, cx: &mut Context<Self>) {
        match kind {
            Kind::Table => {
                if let Some((view, _)) = self.tables.get(name) {
                    view.update(cx, |v, cx| v.load(cx));
                }
            }
            Kind::Curve => {
                if let Some((view, _)) = self.curves.get(name) {
                    view.update(cx, |v, cx| v.load(cx));
                }
            }
            _ => {}
        }
    }

    /// The wideband controller's readings as shown, then its command's state
    /// and the sensor type.
    fn wideband_texts(&self, prefs: &UnitPrefs) -> Vec<String> {
        let get = |c: &str| self.live.get(c).copied();
        let mut out: Vec<String> = wideband::READINGS
            .iter()
            .map(|(channel, _, units, digits)| {
                crate::readouts::shown(get(channel), units, Some(*digits), prefs).0
            })
            .collect();
        out.push(
            wideband::command(get(wideband::COMMAND))
                .unwrap_or("No data")
                .to_string(),
        );
        out.push(wideband::sensor(get("wb1esr"), get("wb1tempC")).to_string());
        out
    }

    /// rusEFI's CAN wideband, live: a tile per reading, the last command's
    /// state, and the sensor type its heater suggests.
    fn wideband(&self, lt: &Lt, cx: &App) -> AnyElement {
        let colors = lt.colors;
        let prefs = Units::get(cx);
        let texts = self.wideband_texts(&prefs);
        let tile = |label: &str, value: String, units: String| {
            v_flex()
                .min_w(px(if label.len() > 12 { 180. } else { 110. }))
                .flex_1()
                .gap(px(2.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(colors.raised)
                .child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(label.to_string()),
                )
                .child(
                    h_flex()
                        .gap(px(4.))
                        .items_baseline()
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .child(value),
                        )
                        .when(!units.is_empty(), |r| {
                            r.child(
                                div()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .child(units),
                            )
                        }),
                )
        };
        let state = texts[wideband::READINGS.len()].clone();
        let tone = match state.as_str() {
            "Done" => colors.ok,
            "Writing…" => colors.warn,
            "Failed" => colors.danger,
            _ => colors.muted,
        };
        v_flex()
            .px(px(16.))
            .py(px(10.))
            .gap(px(10.))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Wideband, live"),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(tone)
                            .child(crate::ui::dot(tone))
                            .child(state),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(wideband::READINGS.iter().zip(&texts).map(
                        |((_, label, units, _), value)| {
                            let units = prefs
                                .conversion(units)
                                .map_or_else(|| units.to_string(), |c| c.units.to_string());
                            tile(label, value.clone(), units)
                        },
                    ))
                    .child(tile(
                        "Configured as (from ESR)",
                        texts[wideband::READINGS.len() + 1].clone(),
                        String::new(),
                    )),
            )
            .into_any_element()
    }

    /// New live values: redraw only if what the page shows changed.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        for (view, _) in self.tables.values() {
            view.update(cx, |v, cx| v.set_live(values, cx));
        }
        for (view, _) in self.curves.values() {
            view.update(cx, |v, cx| v.set_live(values, cx));
        }
        if self.watch.is_empty() {
            return;
        }
        for name in &self.watch {
            match values.get(name) {
                Some(v) => self.live.insert(name.clone(), *v),
                None => self.live.remove(name),
            };
        }
        let mut moved = false;
        for (name, past) in &mut self.history {
            if let Some(v) = values.get(name) {
                if past.len() == crate::dash::HISTORY {
                    past.pop_front();
                }
                past.push_back(*v);
                moved = true;
            }
        }
        let shown = self.live_texts(cx);
        if moved || shown != self.shown_live {
            self.shown_live = shown;
            cx.notify();
        }
    }

    /// The INI's gauges, in as many columns as fit.
    fn gauges(&self, gauges: &[&GaugeInfo], lt: &Lt, cx: &App) -> AnyElement {
        let prefs = Units::get(cx);
        let shown = gauges
            .iter()
            .map(|g| crate::dash::ini_gauge(g, self.live.get(&g.channel).copied(), &prefs, lt))
            .collect();
        div()
            .px(px(16.))
            .py(px(6.))
            .child(in_columns(shown, gauges.len().min(4), GAUGE_MIN_W, 20.))
            .into_any_element()
    }

    /// A `liveGraph`: its channels' last values, each on its own range.
    fn graph(&self, title: Option<&str>, lines: &[GraphLine], lt: &Lt, cx: &App) -> AnyElement {
        let prefs = Units::get(cx);
        let lines: Vec<crate::ui::TrendLine> = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let (value, units) = crate::readouts::shown(
                    self.live.get(&line.channel).copied(),
                    &line.units,
                    None,
                    &prefs,
                );
                crate::ui::TrendLine {
                    label: line.label.clone().into(),
                    value: format!("{value} {units}").trim().to_string().into(),
                    color: lt.colors.series[i % lt.colors.series.len()],
                    points: self
                        .history
                        .get(&line.channel)
                        .map(on_own_range)
                        .unwrap_or_default(),
                }
            })
            .collect();
        div()
            .px(px(16.))
            .py(px(6.))
            .child(div().h(px(170.)).child(crate::ui::trend_plain(
                title.map(|t| t.to_string().into()),
                &lines,
                lt,
            )))
            .into_any_element()
    }

    /// Every live value and light as shown, in page order.
    fn live_texts(&self, cx: &App) -> Vec<String> {
        let Some(page) = &self.page else {
            return Vec::new();
        };
        let prefs = Units::get(cx);
        let mut out = Vec::new();
        each_item(&page.body, &mut |item| match item {
            Item::Live { channel, units, .. } => out.push(
                crate::readouts::shown(self.live.get(channel).copied(), units, None, &prefs).0,
            ),
            Item::Readouts { readouts, .. } => out.extend(readouts.iter().map(|r| {
                crate::readouts::shown(
                    self.live.get(&r.channel).copied(),
                    &r.units,
                    Some(r.digits),
                    &prefs,
                )
                .0
            })),
            Item::Gauge(g) => out.push(
                crate::readouts::shown(
                    self.live.get(&g.channel).copied(),
                    &g.units,
                    Some(g.digits),
                    &prefs,
                )
                .0,
            ),
            Item::Indicator(l) => out.push(self.lit(l).to_string()),
            Item::Lights { lights, .. } => {
                out.extend(lights.iter().map(|l| self.lit(l).to_string()))
            }
            Item::Wideband => out.extend(self.wideband_texts(&prefs)),
            _ => {}
        });
        out
    }

    /// Whether a light is lit now (unlit while its channels aren't known).
    fn lit(&self, light: &Light) -> bool {
        let Some(Some(expr)) = self.exprs.get(&light.expression) else {
            return false;
        };
        let mut context = self
            .page
            .as_ref()
            .map(|p| p.constants.clone())
            .unwrap_or_default();
        context.extend(self.live.iter().map(|(k, v)| (k.clone(), *v)));
        evaluate(expr, &context, None).is_ok_and(|v| v.as_bool())
    }

    fn light(&self, light: &Light, lt: &Lt) -> Div {
        let c = lt.colors;
        let lit = self.lit(light);
        let tone = if lit { light.on_tone } else { light.off_tone };
        let fill = match tone {
            LightTone::Plain if !lit => None,
            LightTone::Plain | LightTone::Ok => Some((c.ok, c.ok_tint)),
            LightTone::Warn => Some((c.warn, c.warn_tint)),
            LightTone::Danger => Some((c.danger, c.danger_tint)),
            LightTone::Accent => Some((c.accent, c.accent_tint)),
        };
        crate::ui::light(
            if lit {
                light.on.clone()
            } else {
                light.off.clone()
            },
            fill,
            lt,
        )
    }

    fn field(&self, name: &str) -> Option<&Field> {
        fn find<'a>(panel: &'a Panel, name: &str) -> Option<&'a Field> {
            panel.items.iter().find_map(|item| match item {
                Item::Field(f) if f.name == name => Some(f),
                Item::Panel(p) => find(p, name),
                _ => None,
            })
        }
        find(&self.page.as_ref()?.body, name)
    }

    /// Make inputs for new number and text fields, and put read values in
    /// those not being typed in; the same for sliders.
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (name, value) in std::mem::take(&mut self.stale_sliders) {
            if let Some((state, _)) = self.sliders.get(&name) {
                state.update(cx, |s, cx| s.set_value(value, window, cx));
                continue;
            }
            let Some(Field {
                control: Control::Number { format, .. },
                ..
            }) = self.field(&name).cloned()
            else {
                continue;
            };
            let s = Shown::new(&format, &Units::get(cx));
            let (a, b) = (s.value(format.min) as f32, s.value(format.max) as f32);
            let step = 10f32.powi(-(s.digits as i32));
            let state = cx.new(|_| {
                SliderState::new()
                    .min(a.min(b))
                    .max(a.max(b))
                    .step(step)
                    .default_value(value)
            });
            let field = name.clone();
            let events = cx.subscribe(
                &state,
                move |this, _, event: &SliderEvent, cx| match event {
                    SliderEvent::Change(_) => cx.notify(),
                    SliderEvent::Release(v) => {
                        let shown = v.start() as f64;
                        let Some(Field {
                            control: Control::Number { format, .. },
                            ..
                        }) = this.field(&field).cloned()
                        else {
                            return;
                        };
                        let s = Shown::new(&format, &Units::get(cx));
                        let value = s
                            .unvalue(shown)
                            .clamp(format.min.min(format.max), format.max.max(format.min));
                        this.write(field.clone(), value, cx);
                    }
                },
            );
            self.sliders.insert(name, (state, events));
        }
        for (name, text) in std::mem::take(&mut self.stale) {
            if let Some((input, _)) = self.inputs.get(&name) {
                if !input.read(cx).focus_handle(cx).is_focused(window) {
                    input.update(cx, |i, cx| i.set_value(text, window, cx));
                }
                continue;
            }
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let field = name.clone();
            let events = cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.commit(&field, window, cx);
                        cx.notify();
                    }
                    InputEvent::Focus => {}
                    InputEvent::Change => {}
                },
            );
            self.inputs.insert(name, (input, events));
        }
    }

    /// Write what was typed in a field, if it changed.
    fn commit(&mut self, name: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let (Some(field), Some((input, _))) = (self.field(name).cloned(), self.inputs.get(name))
        else {
            return;
        };
        let typed = input.read(cx).value().trim().to_string();
        match &field.control {
            Control::Text { value } if *value != typed => {
                self.write_text(name.to_string(), typed, cx)
            }
            Control::Number { value, format, .. } => {
                let s = Shown::new(format, &Units::get(cx));
                let Ok(shown) = table_grid::parse_entry(&typed) else {
                    self.problem = Some(format!("“{typed}” is not a number"));
                    self.stale.insert(
                        name.to_string(),
                        table_grid::format_value(s.value(*value), s.digits),
                    );
                    cx.notify();
                    return;
                };
                let wanted = s.unvalue(shown);
                let kept = wanted.clamp(format.min.min(format.max), format.max.max(format.min));
                let label = |v: f64| table_grid::bin_label(s.value(v), s.digits);
                if kept != wanted {
                    self.notice = Some(format!(
                        "{} kept within {} to {}{}",
                        field.label,
                        label(format.min),
                        label(format.max),
                        if s.units.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", s.units)
                        }
                    ));
                }
                // Unchanged as shown: no write (leaving a field isn't an edit).
                if table_grid::format_value(s.value(kept), s.digits)
                    == table_grid::format_value(s.value(*value), s.digits)
                {
                    self.stale.insert(
                        name.to_string(),
                        table_grid::format_value(s.value(*value), s.digits),
                    );
                    cx.notify();
                    return;
                }
                self.write(name.to_string(), kept, cx);
            }
            _ => {}
        }
    }

    fn write(&mut self, name: String, value: f64, cx: &mut Context<Self>) {
        self.problem = None;
        let written = self.backend.run(move |b| async move {
            b.update_constant(name, value)
                .await
                .map_err(|e| e.to_string())
        });
        self.after_write(written, cx);
    }

    fn apply_preset(&mut self, assignments: Vec<(String, f64)>, cx: &mut Context<Self>) {
        self.problem = None;
        let written = self.backend.run(move |b| async move {
            b.apply_preset(assignments).await.map_err(|e| e.to_string())
        });
        self.after_write(written, cx);
    }

    fn write_text(&mut self, name: String, value: String, cx: &mut Context<Self>) {
        self.problem = None;
        let written = self.backend.run(move |b| async move {
            b.update_constant_string(name, value)
                .await
                .map_err(|e| e.to_string())
        });
        self.after_write(written, cx);
    }

    fn after_write(
        &mut self,
        written: impl std::future::Future<Output = Result<Result<(), String>, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = written.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => cx.emit(DialogEvent::Written),
                    // In the tune, but not on the ECU.
                    Err(e) if ecu_write::kept(&e) => {
                        this.problem = Some(e);
                        cx.emit(DialogEvent::Written);
                    }
                    Err(e) => this.problem = Some(format!("Couldn't write it: {e}")),
                }
                this.load(cx);
            });
        })
        .detach();
    }

    /// A panel's parts at this width ([`dialog_layout`]). The page's own
    /// (`depth` 0) are cards; further in they are drawn flat.
    fn panel(
        &self,
        panel: &Panel,
        depth: usize,
        width: f32,
        lt: &Lt,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        // A card's border takes a pixel on each side.
        let inner = if depth == 0 { width - 2. } else { width };
        let mut parts: Vec<AnyElement> = Vec::new();
        let mut loose: Vec<AnyElement> = Vec::new();
        for block in dialog_layout::blocks(panel, width) {
            let drawn = match block {
                Block::Panel(child) => self.child_panel(child, depth + 1, width, lt, window, cx),
                Block::Columns(columns) => self.columns(&columns, depth + 1, lt, window, cx),
                part => {
                    loose.push(self.part(&part, inner, lt, window, cx));
                    continue;
                }
            };
            if depth == 0 && !loose.is_empty() {
                parts.push(self.card(None, std::mem::take(&mut loose), lt));
            }
            parts.append(&mut loose);
            parts.push(drawn);
        }
        if depth == 0 && !loose.is_empty() {
            parts.push(self.card(None, std::mem::take(&mut loose), lt));
        }
        parts.append(&mut loose);
        v_flex()
            .w_full()
            .gap(px(if depth == 0 { GAP } else { 8. }))
            .children(parts)
            .into_any_element()
    }

    /// Panels beside each other, each column's one under another.
    fn columns(
        &self,
        columns: &[Column],
        depth: usize,
        lt: &Lt,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .items_start()
            .gap(px(GAP))
            .children(columns.iter().map(|column| {
                v_flex()
                    .flex_basis(px(column.width))
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .min_w_0()
                    .gap(px(GAP))
                    .children(
                        column
                            .panels
                            .iter()
                            .map(|p| self.child_panel(p, depth, column.width, lt, window, cx)),
                    )
            }))
            .into_any_element()
    }

    /// One part of a panel that isn't a panel itself.
    fn part(
        &self,
        block: &Block,
        width: f32,
        lt: &Lt,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        match block {
            Block::Rows(columns) => h_flex()
                .w_full()
                .items_stretch()
                .children(columns.iter().enumerate().map(|(i, rows)| {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        // A lone column's controls stay near their labels.
                        .when(columns.len() == 1, |c| {
                            c.max_w(px(dialog_layout::FIELD_MAX))
                        })
                        .when(i > 0, |c| c.border_l_1().border_color(lt.colors.border))
                        .children(rows.iter().map(|row| match row {
                            Row::Item(item) => self.item(item, lt, window, cx),
                            Row::Pin(field, test) => self.pin_row(field, *test, lt, cx),
                        }))
                }))
                .into_any_element(),
            Block::Commands(commands) => self.commands(commands, cx),
            Block::Gauges(gauges) => self.gauges(gauges, lt, cx),
            Block::Readouts(columns, run) => {
                let prefs = Units::get(cx);
                let values = run
                    .iter()
                    .map(|reading| {
                        let (label, channel, units, digits) = match reading {
                            Reading::Live(Item::Live {
                                label,
                                channel,
                                units,
                            }) => (label, channel, units, None),
                            Reading::Readout(r) if r.title.is_empty() => {
                                (&r.channel, &r.channel, &r.units, Some(r.digits))
                            }
                            Reading::Readout(r) => (&r.title, &r.channel, &r.units, Some(r.digits)),
                            Reading::Live(_) => return div().into_any_element(),
                        };
                        let (value, units) = crate::readouts::shown(
                            self.live.get(channel).copied(),
                            units,
                            digits,
                            &prefs,
                        );
                        crate::ui::live_value(label.clone(), value, units, lt).into_any_element()
                    })
                    .collect();
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .child(in_columns(
                        values,
                        run.len().min(*columns),
                        READOUT_MIN_W,
                        16.,
                    ))
                    .into_any_element()
            }
            Block::Lights(columns, lights) => div()
                .px(px(16.))
                .py(px(6.))
                .child(in_columns(
                    lights
                        .iter()
                        .map(|l| self.light(l, lt).into_any_element())
                        .collect(),
                    lights.len().min(*columns),
                    LIGHT_MIN_W,
                    6.,
                ))
                .into_any_element(),
            Block::Wide(item) => self.item(item, lt, window, cx),
            // Drawn by `panel`.
            Block::Panel(p) => self.child_panel(p, 2, width, lt, window, cx),
            Block::Columns(c) => self.columns(c, 2, lt, window, cx),
        }
    }

    /// A panel inside the page: a titled section at the first level, a
    /// sub-heading and its rows further in.
    fn child_panel(
        &self,
        panel: &Panel,
        depth: usize,
        width: f32,
        lt: &Lt,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if depth == 1 {
            let body = self.panel(panel, depth, width - 2., lt, window, cx);
            self.card(panel.title.clone(), vec![body], lt)
        } else {
            let body = self.panel(panel, depth, width, lt, window, cx);
            v_flex()
                .w_full()
                .when_some(panel.title.clone(), |c, title| {
                    c.child(
                        div()
                            .px(px(16.))
                            .pt(px(10.))
                            .pb(px(4.))
                            .text_size(lt.text(text::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(lt.colors.muted)
                            .child(title),
                    )
                })
                .child(body)
                .into_any_element()
        }
    }

    /// The button that sends an INI command, named for what it does. `of`
    /// is what it acts on, for the warning, where its name doesn't say.
    fn command_button(
        &self,
        label: &str,
        command: &str,
        enabled: bool,
        of: Option<&str>,
        cx: &Context<Self>,
    ) -> Button {
        let running = self.running.as_ref().is_some_and(|(c, _)| c == command);
        let asked = match of {
            Some(of) => format!("{label}: {of}"),
            None => label.to_string(),
        };
        let command = command.to_string();
        button(
            SharedString::from(format!("cmd-{command}")),
            if running {
                "Sending…".to_string()
            } else {
                label.to_string()
            },
        )
        .disabled(!enabled || self.running.is_some())
        .on_click(cx.listener(move |this, _, window, cx| {
            this.ask_to_send(command.clone(), asked.clone(), window, cx)
        }))
    }

    /// Command buttons: one or two as wide as their names, more (a bench
    /// test's) as a grid.
    fn commands(&self, commands: &[&Item], cx: &Context<Self>) -> AnyElement {
        let few = commands.len() < 3;
        let buttons = commands.iter().filter_map(|item| {
            let Item::Command {
                label,
                command,
                enabled,
            } = item
            else {
                return None;
            };
            let button = self.command_button(label, command, *enabled, None, cx);
            Some(if few {
                button
                    .icon(Icon::empty().path(icon::SEND))
                    .into_any_element()
            } else {
                div()
                    .flex_grow(1.)
                    .flex_basis(px(160.))
                    .min_w(px(120.))
                    .max_w(px(320.))
                    .child(button.w_full())
                    .into_any_element()
            })
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .children(buttons)
            .into_any_element()
    }

    /// An output or input: its name, the pin it is on, and its test.
    fn pin_row(
        &self,
        field: &Field,
        test: Option<&Item>,
        lt: &Lt,
        cx: &Context<Self>,
    ) -> AnyElement {
        let pin = match &field.control {
            Control::Shown { text } => text.clone(),
            _ => String::new(),
        };
        let test = match test {
            Some(Item::Command {
                label,
                command,
                enabled,
            }) => Some(
                self.command_button(label, command, *enabled, Some(&field.label), cx)
                    .icon(Icon::empty().path(icon::PLAY)),
            ),
            _ => None,
        };
        let unused = pin.trim().is_empty() || pin.trim().eq_ignore_ascii_case("NONE");
        let label = self.field_label(field, lt);
        self.found_row(
            &field.name,
            h_flex()
                .w_full()
                .min_h(px(lt.metrics.field_row + 4.))
                .px(px(16.))
                .gap(px(12.))
                .text_size(lt.text(text::ROW))
                .when(!field.enabled, |r| r.text_color(lt.colors.faint))
                .child(div().flex_1().min_w_0().child(label))
                .child(
                    div()
                        .flex_basis(px(164.))
                        .flex_shrink(1.)
                        .min_w(px(90.))
                        .font_family(text::NUM_FONT)
                        .when(unused, |p| p.text_color(lt.colors.faint))
                        .child(pin),
                )
                .children(test.map(|t| div().flex_shrink_0().child(t))),
            lt,
        )
    }

    fn card(&self, title: Option<String>, rows: Vec<AnyElement>, lt: &Lt) -> AnyElement {
        section_box(lt)
            .when_some(title, |c, t| c.child(section_header(t, lt)))
            .child(v_flex().w_full().py(px(4.)).children(rows))
            .into_any_element()
    }

    fn item(&self, item: &Item, lt: &Lt, window: &Window, cx: &Context<Self>) -> AnyElement {
        let colors = lt.colors;
        match item {
            // `field = ""`: the INI's spacer, a small gap.
            Item::Text { text, .. } if text.trim().is_empty() => div().h(px(4.)).into_any_element(),
            Item::Text { text, style } => {
                // A link in the text opens the browser.
                if let Some(url) = text
                    .split_whitespace()
                    .find(|w| w.starts_with("http://") || w.starts_with("https://"))
                {
                    let url = url.trim_end_matches(['.', ',', ')', ';']).to_string();
                    let (before, after) =
                        text.split_once(url.as_str()).unwrap_or((text.as_str(), ""));
                    let id = SharedString::from(format!("link-{url}"));
                    return h_flex()
                        .px(px(16.))
                        .py(px(6.))
                        .flex_wrap()
                        .text_size(lt.text(text::ROW))
                        .text_color(colors.muted)
                        .child(before.to_string())
                        .child(
                            div()
                                .id(id)
                                .text_color(colors.accent)
                                .cursor_pointer()
                                .hover(|d| d.underline())
                                .child(url.clone())
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .child(after.to_string())
                        .into_any_element();
                }
                let line = div().px(px(16.)).py(px(6.)).line_height(relative(1.45));
                match style {
                    TextStyle::Heading => line
                        .pt(px(12.))
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text.clone()),
                    TextStyle::Note => line
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(text.clone()),
                    TextStyle::Plain => line
                        .text_size(lt.text(text::ROW))
                        .text_color(colors.muted)
                        .child(text.clone()),
                }
                .into_any_element()
            }
            Item::Field(field) => self.field_row(field, lt, window, cx),
            Item::Table { name, title } | Item::Curve { name, title } => {
                let kind = if matches!(item, Item::Table { .. }) {
                    Kind::Table
                } else {
                    Kind::Curve
                };
                let (name, title) = (name.clone(), title.clone());
                let shown = if title.is_empty() {
                    name.clone()
                } else {
                    title.clone()
                };
                // The editor itself, at a fixed height, with a way to give it
                // a tab of its own.
                let editor: Option<AnyView> = match kind {
                    Kind::Table => self.tables.get(&name).map(|(v, _)| v.clone().into()),
                    _ => self.curves.get(&name).map(|(v, _)| v.clone().into()),
                };
                let mode = self
                    .tables
                    .get(&name)
                    .filter(|_| kind == Kind::Table)
                    .map(|(v, _)| crate::table_view::mode_switch(v, lt, cx));
                // A table is as tall as its rows want, within what the rest
                // of the page leaves. Where that is too little for the whole
                // table but the pane is not, it gets its whole height and the
                // page scrolls.
                let height = match self.tables.get(&name) {
                    Some((v, _)) if kind == Kind::Table => {
                        let room = f32::from(self.room.height) - AROUND_TABLE - self.around_tables;
                        let whole = v.read(cx).whole_height(lt);
                        if whole > room && whole <= f32::from(self.room.height) - TABLE_TITLE {
                            whole
                        } else {
                            v.read(cx).wanted_height(lt).min(room).max(460.)
                        }
                    }
                    _ => 440.,
                };
                let table = self
                    .tables
                    .get(&name)
                    .filter(|_| kind == Kind::Table)
                    .map(|(v, _)| v.downgrade());
                let open = tool_button(
                    SharedString::from(format!("open-{name}")),
                    icon::EXTERNAL,
                    "Open in a Tab",
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(DialogEvent::Open(kind, name.clone(), title.clone()))
                }));
                v_flex()
                    .px(px(16.))
                    .py(px(10.))
                    .gap(px(10.))
                    .child(
                        h_flex()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(lt.text(text::ROW))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(shown),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap(px(8.))
                                    .children(mode)
                                    .child(open),
                            ),
                    )
                    .children(editor.map(|e| {
                        div().h(px(height)).child(e).when_some(table, |d, table| {
                            d.on_children_prepainted(move |bounds, _, cx| {
                                if let Some(b) = bounds.first() {
                                    let h = f32::from(b.size.height);
                                    let _ = table.update(cx, |t, cx| t.set_height(h, cx));
                                }
                            })
                        })
                    }))
                    .into_any_element()
            }
            Item::Presets {
                label,
                options,
                current,
            } => {
                let shown = current
                    .and_then(|i| options.get(i))
                    .map_or_else(|| "Custom".to_string(), |o| o.label.clone());
                let options = options.clone();
                let this = cx.entity().downgrade();
                let lt2 = lt.clone();
                field_row(
                    label.clone(),
                    select_button(SharedString::from(format!("preset-{label}")), shown)
                        .dropdown_menu(move |popup, _, _| {
                            options.iter().fold(popup.max_h(px(360.)), |popup, option| {
                                let (this, assignments) =
                                    (this.clone(), option.assignments.clone());
                                popup.item(menu_row(option.label.clone(), &lt2).on_click(
                                    move |_, _, cx| {
                                        let _ = this.update(cx, |v, cx| {
                                            v.apply_preset(assignments.clone(), cx)
                                        });
                                    },
                                ))
                            })
                        }),
                    false,
                    false,
                    lt,
                )
                .into_any_element()
            }
            Item::Wideband => self.wideband(lt, cx),
            Item::Graph { title, lines, .. } => self.graph(title.as_deref(), lines, lt, cx),
            Item::Other { what, name } => div()
                .px(px(16.))
                .py(px(6.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.faint)
                .child(match what.as_str() {
                    "missing" => format!("Panel “{name}” isn't in this INI"),
                    "missing gauge" => format!("Gauge “{name}” isn't in this INI"),
                    _ => format!("{name} ({what}) can't be shown here"),
                })
                .into_any_element(),
            // Parts of their own (`part`), never a row.
            Item::Live { .. }
            | Item::Readouts { .. }
            | Item::Indicator(_)
            | Item::Lights { .. }
            | Item::Command { .. }
            | Item::Gauge(_)
            | Item::Panel(_) => div().into_any_element(),
        }
    }

    fn field_row(&self, field: &Field, lt: &Lt, window: &Window, cx: &Context<Self>) -> AnyElement {
        let name = field.name.clone();
        let dim = !field.enabled;
        let compact = matches!(field.control, Control::Check { .. });
        let control: AnyElement = match &field.control {
            Control::Number {
                format,
                slider: true,
                ..
            } => match self.sliders.get(&name) {
                Some((state, _)) => {
                    let s = Shown::new(format, &Units::get(cx));
                    let now = state.read(cx).value().start() as f64;
                    crate::ui::slider_field(
                        state,
                        table_grid::format_value(now, s.digits),
                        s.units.clone(),
                        dim,
                        lt,
                    )
                    .into_any_element()
                }
                None => div().into_any_element(),
            },
            Control::Number { format, .. } => match self.inputs.get(&name) {
                Some((input, _)) => {
                    let focused = input.read(cx).focus_handle(cx).is_focused(window);
                    let s = Shown::new(format, &Units::get(cx));
                    number_field(input, s.units.clone(), focused, lt)
                        .when(dim, |f| f.occlude())
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
            Control::Text { .. } => match self.inputs.get(&name) {
                Some((input, _)) => {
                    let focused = input.read(cx).focus_handle(cx).is_focused(window);
                    number_field(input, "", focused, lt).into_any_element()
                }
                None => div().into_any_element(),
            },
            Control::Choice { options, value } => {
                let label = options
                    .iter()
                    .find(|(raw, _)| raw == value)
                    .or_else(|| options.first())
                    .map(|(_, l)| l.clone())
                    .unwrap_or_else(|| value.to_string());
                let options = options.clone();
                let this = cx.entity().downgrade();
                let lt2 = lt.clone();
                let field_name = name.clone();
                select_button(SharedString::from(format!("choice-{name}")), label)
                    .disabled(dim)
                    .dropdown_menu(move |popup, _, _| {
                        options
                            .iter()
                            .fold(popup.max_h(px(360.)), |popup, (raw, label)| {
                                let (this, raw, field_name) =
                                    (this.clone(), *raw, field_name.clone());
                                popup.item(menu_row(label.clone(), &lt2).on_click(
                                    move |_, _, cx| {
                                        let _ = this.update(cx, |v, cx| {
                                            v.write(field_name.clone(), raw as f64, cx)
                                        });
                                    },
                                ))
                            })
                    })
                    .into_any_element()
            }
            Control::Check { on, flip } => {
                let (flip, this, field_name) = (*flip, cx.entity().downgrade(), name.clone());
                div()
                    .child(switch(
                        SharedString::from(format!("check-{name}")),
                        *on,
                        dim,
                        lt,
                        move |now, _, cx| {
                            let value = if now != flip { 1.0 } else { 0.0 };
                            let _ = this.update(cx, |v, cx| v.write(field_name.clone(), value, cx));
                        },
                    ))
                    .into_any_element()
            }
            Control::Shown { text } => div()
                .text_align(TextAlign::Right)
                .font_family(text::NUM_FONT)
                .child(text.clone())
                .into_any_element(),
            Control::Array { count } => div()
                .text_align(TextAlign::Right)
                .text_color(lt.colors.faint)
                .text_size(lt.text(text::SMALL))
                .child(format!("{count} values"))
                .into_any_element(),
        };
        self.found_row(
            &name,
            field_row(self.field_label(field, lt), control, compact, dim, lt),
            lt,
        )
    }

    /// A field's name, its help's "?" (hover shows the help) and a mark when
    /// changing it needs a power cycle.
    fn field_label(&self, field: &Field, lt: &Lt) -> AnyElement {
        let name = &field.name;
        let help = field
            .help
            .as_ref()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty());
        let mark = |id: String, path: &'static str, color: Hsla, tip: SharedString| {
            div()
                .id(SharedString::from(id))
                .flex_shrink_0()
                .child(Icon::empty().path(path).size(px(14.)).text_color(color))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        };
        h_flex()
            .gap(px(6.))
            .child(div().min_w_0().child(field.label.clone()))
            .children(help.map(|h| {
                mark(
                    format!("help-{name}"),
                    icon::HELP,
                    lt.colors.faint,
                    h.into(),
                )
            }))
            .when(field.power_cycle, |l| {
                l.child(mark(
                    format!("power-{name}"),
                    icon::POWER,
                    lt.colors.warn,
                    "Needs a power cycle".into(),
                ))
            })
            .into_any_element()
    }

    /// A field's row, lit when a search went to it.
    fn found_row(&self, name: &str, content: Div, lt: &Lt) -> AnyElement {
        let row = div()
            .id(SharedString::from(format!("row-{name}")))
            .relative()
            .rounded(px(6.))
            .child(content);
        match self.found.as_ref().filter(|f| f.name == name) {
            Some(found) => {
                let bounds = found.bounds.clone();
                let lit = found.scrolled
                    && found.lit.is_none_or(|t| {
                        t.elapsed() < crate::ui::motion::paced(crate::ui::motion::FOUND)
                    });
                row.child(
                    canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                .when(lit, |row| {
                    row.child(crate::ui::motion::found(
                        format!("found-{name}-{}", found.run),
                        lt.colors.accent_tint,
                        lt.colors.accent,
                    ))
                })
                .into_any_element()
            }
            None => row.into_any_element(),
        }
    }

    #[cfg(debug_assertions)]
    fn run_debug_ops(&mut self, cx: &mut Context<Self>) {
        // `set:<constant>,<value>` writes once, then prints the page.
        let Some(op) = self.debug_op.take() else {
            if let Some(page) = &self.page {
                eprintln!("[dialog] {}", summary(&page.body));
            }
            return;
        };
        if let Some(command) = op.strip_prefix("ask:") {
            // Opened at the next draw, where there is a window.
            self.debug_ask = Some(command.to_string());
            cx.notify();
        }
        if let Some((name, value)) = op.strip_prefix("set:").and_then(|s| s.split_once(',')) {
            if let Ok(v) = value.parse::<f64>() {
                self.write(name.to_string(), v, cx);
            }
        }
    }
}

/// The page in one line, for debug runs.
#[cfg(debug_assertions)]
fn summary(panel: &Panel) -> String {
    panel
        .items
        .iter()
        .map(|item| match item {
            Item::Field(f) => format!(
                "{}{}={}",
                f.name,
                if f.enabled { "" } else { "(off)" },
                match &f.control {
                    Control::Number { value, .. } => value.to_string(),
                    Control::Choice { value, .. } => format!("#{value}"),
                    Control::Check { on, .. } => on.to_string(),
                    Control::Text { value } => format!("{value:?}"),
                    Control::Shown { text } => text.clone(),
                    Control::Array { count } => format!("[{count}]"),
                }
            ),
            Item::Panel(p) => format!("{}[{}]", p.name, summary(p)),
            Item::Text { text, .. } => format!("'{text}'"),
            other => format!("{other:?}").chars().take(40).collect(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every item of a panel and the panels inside it.
fn each_item(panel: &Panel, f: &mut impl FnMut(&Item)) {
    for item in &panel.items {
        match item {
            Item::Panel(p) => each_item(p, f),
            other => f(other),
        }
    }
}

/// Recent values as fractions of the range they covered; a steady line
/// runs through the middle.
fn on_own_range(past: &VecDeque<f64>) -> Vec<f32> {
    let (lo, hi) = past
        .iter()
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    let span = hi - lo;
    past.iter()
        .filter(|v| v.is_finite())
        .map(|v| {
            if span > f64::EPSILON {
                (0.05 + 0.9 * (v - lo) / span) as f32
            } else {
                0.5
            }
        })
        .collect()
}

/// The heading, the card's edges and the title row over a table.
const AROUND_TABLE: f32 = 176.;
/// The title row alone.
const TABLE_TITLE: f32 = 60.;
/// The narrowest a light, a live value or a gauge still reads well in.
const LIGHT_MIN_W: f32 = 132.;
const READOUT_MIN_W: f32 = 132.;
const GAUGE_MIN_W: f32 = 200.;

/// Elements in `columns` equal columns, filled row by row; in fewer where
/// they would be narrower than `min_w`, as in a page's side panel.
fn in_columns(items: Vec<AnyElement>, columns: usize, min_w: f32, gap: f32) -> AnyElement {
    let cell = move || {
        div()
            .flex_grow(1.)
            .flex_shrink(1.)
            .flex_basis(relative(1. / columns as f32))
            .min_w(px(min_w))
    };
    // Empty cells after the last keep a short last row in its columns.
    let fill = (columns > 1 && items.len() > 1).then_some(columns - 1);
    div()
        .w_full()
        .child(
            // Each cell carries half the gap on every side.
            div()
                .flex()
                .flex_wrap()
                .m(px(-gap / 2.))
                .children(items.into_iter().map(|e| cell().p(px(gap / 2.)).child(e)))
                .children((0..fill.unwrap_or(0)).map(|_| cell().h(px(0.)))),
        )
        .into_any_element()
}

/// Each slider's value as shown.
fn slider_values(page: &DialogPage, cx: &App) -> HashMap<String, f32> {
    let units = Units::get(cx);
    let mut out = HashMap::new();
    each_item(&page.body, &mut |item| {
        if let Item::Field(Field {
            name,
            control:
                Control::Number {
                    value,
                    format,
                    slider: true,
                },
            ..
        }) = item
        {
            out.insert(
                name.clone(),
                Shown::new(format, &units).value(*value) as f32,
            );
        }
    });
    out
}

/// Each number and text field's value as shown.
fn texts(page: &DialogPage, cx: &App) -> HashMap<String, String> {
    fn walk(
        panel: &Panel,
        units: &libretune_core::display_units::UnitPrefs,
        out: &mut HashMap<String, String>,
    ) {
        for item in &panel.items {
            match item {
                Item::Panel(p) => walk(p, units, out),
                Item::Field(f) => match &f.control {
                    Control::Number {
                        value,
                        format,
                        slider: false,
                    } => {
                        let s = Shown::new(format, units);
                        out.insert(
                            f.name.clone(),
                            table_grid::format_value(s.value(*value), s.digits),
                        );
                    }
                    Control::Text { value } => {
                        out.insert(f.name.clone(), value.clone());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let mut out = HashMap::new();
    walk(&page.body, &Units::get(cx), &mut out);
    out
}

impl Render for DialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(window, cx);
        self.scroll.apply(window);
        self.scroll_to_found(window);
        if let Some(found) = self
            .found
            .as_mut()
            .filter(|f| f.scrolled && f.lit.is_none())
        {
            found.lit = Some(std::time::Instant::now());
            // Drawn plainly again once the light has faded.
            let wait = crate::ui::motion::paced(crate::ui::motion::FOUND);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        #[cfg(debug_assertions)]
        if let Some(command) = self.debug_ask.take() {
            self.ask_to_send(command.clone(), command, window, cx);
        }
        let lt = Lt::get(cx).clone();
        let Some(page) = &self.page else {
            return v_flex()
                .size_full()
                .gap(px(12.))
                .child(page_heading(
                    self.label.clone(),
                    match &self.error {
                        Some(e) => format!("Couldn't read this dialog: {e}"),
                        None => "Loading…".to_string(),
                    },
                    &lt,
                ))
                .into_any_element();
        };
        // A web link opens the browser; a [Help] topic name, its tab.
        let help = page.topic_help.clone().filter(|h| !h.trim().is_empty());
        let message = self
            .problem
            .clone()
            .map(|p| (p, lt.colors.danger))
            .or_else(|| self.notice.clone().map(|n| (n, lt.colors.muted)));
        let mut power_cycle = false;
        each_item(&page.body, &mut |item| {
            power_cycle |= matches!(item, Item::Field(f) if f.power_cycle)
        });
        let room = if self.room.width > px(0.) {
            f32::from(self.room.width)
        } else {
            960.
        };
        let width = dialog_layout::page_width(&page.body, room);
        self.around_tables = dialog_layout::around_tables(&page.body, width);
        let column = v_flex()
            .w_full()
            // As wide as its settings fill, or the whole pane with a table;
            // centred.
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(width))
                    .gap(px(16.))
                    .pb(px(24.))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_start()
                            .gap(px(12.))
                            .child(div().flex_1().min_w_0().child(page_heading(
                                if page.title == page.name {
                                    self.label.clone()
                                } else {
                                    page.title.clone()
                                },
                                "Changes go to the ECU as you make them; Burn keeps them.",
                                &lt,
                            )))
                            .when(power_cycle, |row| {
                                row.child(
                                    h_flex()
                                        .h(px(32.))
                                        .flex_shrink_0()
                                        .gap(px(6.))
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(lt.colors.muted)
                                        .child(
                                            Icon::empty()
                                                .path(icon::POWER)
                                                .size(px(14.))
                                                .text_color(lt.colors.warn),
                                        )
                                        .child("Needs a power cycle"),
                                )
                            })
                            .when_some(help, |row, url| {
                                row.child(button("dialog-help", "Help").on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        if url.starts_with("http://") || url.starts_with("https://")
                                        {
                                            cx.open_url(&url)
                                        } else {
                                            cx.emit(DialogEvent::Open(
                                                Kind::Help,
                                                url.clone(),
                                                String::new(),
                                            ))
                                        }
                                    },
                                )))
                            }),
                    )
                    .child(self.panel(&page.body, 0, width, &lt, window, cx))
                    .children(message.map(|(m, color)| {
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(color)
                            .child(m)
                    })),
            );
        crate::view_state::scroll_y("dialog-page", &self.scroll, column)
            .size_full()
            // How much there is to lay it out in.
            .on_children_prepainted({
                let this = cx.entity().downgrade();
                move |bounds, _, cx| {
                    let Some(size) = bounds.first().map(|b| b.size) else {
                        return;
                    };
                    let _ = this.update(cx, |this, cx| {
                        let moved = (this.room.width - size.width).abs() > px(0.5)
                            || (this.room.height - size.height).abs() > px(0.5);
                        if moved {
                            this.room = size;
                            cx.notify();
                        }
                    });
                }
            })
            .into_any_element()
    }
}

impl DialogView {
    /// How it is now, to save, with the tables and curves on it (PLAN
    /// "The app reopens as it was left").
    pub fn view_state(&self, cx: &App) -> crate::view_state::ViewState {
        let mut parts = std::collections::BTreeMap::new();
        for (name, (view, _)) in &self.tables {
            parts.insert(format!("table:{name}"), view.read(cx).view_state());
        }
        for (name, (view, _)) in &self.curves {
            parts.insert(format!("curve:{name}"), view.read(cx).view_state());
        }
        parts.retain(|_, s| *s != Default::default());
        crate::view_state::ViewState {
            scroll: self.scroll.saved(),
            parts,
            ..Default::default()
        }
    }

    /// Back to how it was left; its tables and curves take theirs when
    /// they are made.
    pub fn restore_view(&mut self, state: crate::view_state::ViewState) {
        self.scroll.restore(state.scroll);
        self.parts = state.parts;
    }
}

#[cfg(test)]
mod tests {
    use super::on_own_range;

    #[test]
    fn a_graph_line_fills_its_own_range() {
        let line = |v: &[f64]| on_own_range(&v.iter().copied().collect());
        assert_eq!(line(&[800., 900., 1000.]), [0.05, 0.5, 0.95]);
        assert_eq!(line(&[7., 7.]), [0.5, 0.5], "steady: the middle");
        assert_eq!(line(&[1., f64::NAN, 3.]), [0.05, 0.95], "gaps left out");
        assert!(line(&[]).is_empty());
    }
}
