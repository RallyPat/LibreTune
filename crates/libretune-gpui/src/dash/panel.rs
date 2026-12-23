//! The designer's side panel: one card's settings, applied as they are
//! typed. It shows them in the units the card shows (the preferred ones);
//! the dashboard turns them back into the file's units.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, IconName};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::channels::ChannelInfo;
use libretune_backend::ini_meta::GaugeInfo;
use libretune_core::dash::GaugeConfig;

use super::edit::{set_kind, set_tile};
use super::model::{kind_of, series_specs, tile_of, Kind, SeriesSpec, Tile};
use crate::look::Lt;
use crate::status_channels;
use crate::theme::text;
use crate::ui::{button, icon_button, number_field, search_field, segmented, switch, text_field};

/// What the panel tells the dashboard.
pub enum PanelEvent {
    /// The card's settings, as typed so far (one undo step per run of
    /// typing).
    Changed(GaugeConfig),
    /// A setting was picked (kind, size, peak hold): a step of its own.
    Picked(GaugeConfig),
    /// A channel was picked: the dashboard fills in the INI's range for it.
    ChannelPicked(GaugeConfig),
    /// One of the INI's gauges was picked: the card takes its channel,
    /// title, units, range, limits and decimals.
    IniGauge(GaugeInfo, GaugeConfig),
    /// Use the INI's range for the card's channel.
    UseIniRange,
    Delete,
    Close,
}

/// One extra trend line's fields.
struct Line {
    channel: Entity<InputState>,
    label: Entity<InputState>,
    min: Entity<InputState>,
    max: Entity<InputState>,
}

pub struct CardPanel {
    gauge: GaugeConfig,
    channels: Rc<Vec<ChannelInfo>>,
    /// The INI's gauges, offered in the search before the channels.
    ini_gauges: Rc<Vec<GaugeInfo>>,
    title: Entity<InputState>,
    units: Entity<InputState>,
    digits: Entity<InputState>,
    min: Entity<InputState>,
    max: Entity<InputState>,
    low_warning: Entity<InputState>,
    high_warning: Entity<InputState>,
    low_critical: Entity<InputState>,
    high_critical: Entity<InputState>,
    condition: Entity<InputState>,
    search: Entity<InputState>,
    lines: Vec<Line>,
    /// Fields that aren't numbers, by name.
    problems: Vec<&'static str>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for CardPanel {}

fn num(v: f64) -> String {
    // Converted values carry float noise (2.4999999…): six decimals at most.
    let v = (v * 1e6).round() / 1e6;
    if v.fract() == 0. && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn opt(v: Option<f64>) -> String {
    v.map(num).unwrap_or_default()
}

impl CardPanel {
    pub fn new(
        gauge: GaugeConfig,
        channels: Rc<Vec<ChannelInfo>>,
        ini_gauges: Rc<Vec<GaugeInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = Vec::new();
        let mut field = |value: String,
                         placeholder: &'static str,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            });
            subs.push(
                cx.subscribe(&input, |this: &mut Self, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        this.changed(cx);
                    }
                }),
            );
            input
        };
        let g = &gauge;
        let title = field(g.title.clone(), "The channel's name", window, cx);
        let units = field(g.units.clone(), "", window, cx);
        let digits = field(g.value_digits.max(0).to_string(), "", window, cx);
        let min = field(num(g.min), "", window, cx);
        let max = field(num(g.max), "", window, cx);
        let low_warning = field(opt(g.low_warning), "None", window, cx);
        let high_warning = field(opt(g.high_warning), "None", window, cx);
        let low_critical = field(opt(g.low_critical), "None", window, cx);
        let high_critical = field(opt(g.high_critical), "None", window, cx);
        let condition = field(
            g.enabled_condition.clone().unwrap_or_default(),
            "Always",
            window,
            cx,
        );
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a gauge or channel"));
        // Debug runs: LIBRETUNE_DEBUG_DASH_SEARCH="temp" opens with that
        // search (screenshots).
        #[cfg(debug_assertions)]
        if let Ok(query) = std::env::var("LIBRETUNE_DEBUG_DASH_SEARCH") {
            search.update(cx, |s, cx| s.set_value(query, window, cx));
        }
        subs.push(cx.subscribe(&search, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        }));
        let mut this = Self {
            gauge,
            channels,
            ini_gauges,
            title,
            units,
            digits,
            min,
            max,
            low_warning,
            high_warning,
            low_critical,
            high_critical,
            condition,
            search,
            lines: Vec::new(),
            problems: Vec::new(),
            _subs: subs,
        };
        let specs = series_specs(&this.gauge);
        for s in specs {
            this.add_line(s, window, cx);
        }
        this
    }

    fn add_line(&mut self, s: SeriesSpec, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = |value: String, placeholder: &'static str| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            });
            self._subs.push(
                cx.subscribe(&input, |this: &mut Self, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        this.changed(cx);
                    }
                }),
            );
            input
        };
        let line = Line {
            channel: field(s.channel, "Channel"),
            label: field(
                if s.label.is_empty() {
                    String::new()
                } else {
                    s.label
                },
                "Label",
            ),
            min: field(num(s.min), "Min"),
            max: field(num(s.max), "Max"),
        };
        self.lines.push(line);
    }

    /// Show `gauge` in the fields (after the dashboard changed it, e.g.
    /// the INI's range).
    pub fn show(&mut self, gauge: GaugeConfig, window: &mut Window, cx: &mut Context<Self>) {
        let set =
            |input: &Entity<InputState>, v: String, window: &mut Window, cx: &mut Context<Self>| {
                input.update(cx, |i, cx| i.set_value(v, window, cx));
            };
        set(&self.title, gauge.title.clone(), window, cx);
        set(&self.units, gauge.units.clone(), window, cx);
        set(
            &self.digits,
            gauge.value_digits.max(0).to_string(),
            window,
            cx,
        );
        set(&self.min, num(gauge.min), window, cx);
        set(&self.max, num(gauge.max), window, cx);
        set(&self.low_warning, opt(gauge.low_warning), window, cx);
        set(&self.high_warning, opt(gauge.high_warning), window, cx);
        set(&self.low_critical, opt(gauge.low_critical), window, cx);
        set(&self.high_critical, opt(gauge.high_critical), window, cx);
        self.gauge = gauge;
        cx.notify();
    }

    /// The settings from the fields; a field that isn't a number keeps
    /// the last value and is named in the panel.
    fn read(&mut self, cx: &App) -> GaugeConfig {
        let mut g = self.gauge.clone();
        let mut problems = Vec::new();
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let mut number =
            |i: &Entity<InputState>, name: &'static str, was: f64| match text(i).parse::<f64>() {
                Ok(v) if v.is_finite() => v,
                _ => {
                    problems.push(name);
                    was
                }
            };
        g.title = text(&self.title);
        g.units = text(&self.units);
        g.min = number(&self.min, "Min", g.min);
        g.max = number(&self.max, "Max", g.max);
        g.value_digits =
            number(&self.digits, "Decimals", g.value_digits as f64).clamp(0., 6.) as i32;
        let mut limit = |i: &Entity<InputState>, name: &'static str, was: Option<f64>| {
            let t = text(i);
            if t.is_empty() {
                return None;
            }
            match t.parse::<f64>() {
                Ok(v) if v.is_finite() => Some(v),
                _ => {
                    problems.push(name);
                    was
                }
            }
        };
        g.low_warning = limit(&self.low_warning, "Low warning", g.low_warning);
        g.high_warning = limit(&self.high_warning, "High warning", g.high_warning);
        g.low_critical = limit(&self.low_critical, "Low critical", g.low_critical);
        g.high_critical = limit(&self.high_critical, "High critical", g.high_critical);
        let cond = text(&self.condition);
        g.enabled_condition = (!cond.is_empty()).then_some(cond);
        // Trend lines: renumbered from 2, the empty ones dropped.
        g.extra_attrs
            .retain(|k, _| !k.starts_with("lt_series") || k.starts_with("lt_series1_"));
        let mut n = 2;
        for line in &self.lines {
            let channel = text(&line.channel);
            if channel.is_empty() {
                continue;
            }
            let label = text(&line.label);
            let (lo, hi) = (text(&line.min), text(&line.max));
            for (key, value) in [
                ("channel", channel),
                ("label", label),
                ("min", lo),
                ("max", hi),
            ] {
                if !value.is_empty() {
                    g.extra_attrs.insert(format!("lt_series{n}_{key}"), value);
                }
            }
            n += 1;
        }
        self.problems = problems;
        g
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let g = self.read(cx);
        self.gauge = g.clone();
        cx.emit(PanelEvent::Changed(g));
        cx.notify();
    }

    fn set_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let mut g = self.read(cx);
        set_kind(&mut g, kind);
        self.gauge = g.clone();
        cx.emit(PanelEvent::Picked(g));
        cx.notify();
    }

    fn set_tile(&mut self, tile: Tile, cx: &mut Context<Self>) {
        let mut g = self.read(cx);
        set_tile(&mut g, tile);
        self.gauge = g.clone();
        cx.emit(PanelEvent::Picked(g));
        cx.notify();
    }

    fn set_peak(&mut self, on: bool, cx: &mut Context<Self>) {
        let mut g = self.read(cx);
        g.peak_hold = on;
        self.gauge = g.clone();
        cx.emit(PanelEvent::Picked(g));
        cx.notify();
    }

    fn pick_channel(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut g = self.read(cx);
        g.output_channel = name;
        self.search.update(cx, |i, cx| i.set_value("", window, cx));
        self.gauge = g.clone();
        cx.emit(PanelEvent::ChannelPicked(g));
        cx.notify();
    }

    /// New lists to search (a new INI).
    pub fn set_sources(
        &mut self,
        channels: Rc<Vec<ChannelInfo>>,
        ini_gauges: Rc<Vec<GaugeInfo>>,
        cx: &mut Context<Self>,
    ) {
        self.channels = channels;
        self.ini_gauges = ini_gauges;
        cx.notify();
    }

    fn pick_ini_gauge(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.ini_gauges.get(index).cloned() else {
            return;
        };
        let g = self.read(cx);
        self.search.update(cx, |i, cx| i.set_value("", window, cx));
        cx.emit(PanelEvent::IniGauge(info, g));
        cx.notify();
    }

    fn channel_title(&self, name: &str) -> String {
        self.channels
            .iter()
            .find(|c| c.name == name)
            .and_then(|c| c.label.clone())
            .filter(|l| !l.trim().is_empty() && l != name)
            .map(|l| format!("{l} ({name})"))
            .unwrap_or_else(|| name.to_string())
    }
}

impl Render for CardPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let g = &self.gauge;
        let kind = kind_of(g);
        let tile = tile_of(g, kind);
        let entity = cx.entity().downgrade();
        let focused = |i: &Entity<InputState>, window: &Window, cx: &App| {
            i.read(cx).focus_handle(cx).is_focused(window)
        };
        let label = |t: &'static str| {
            div()
                .text_size(lt.text(text::LABEL))
                .text_color(colors.muted)
                .child(t)
        };
        let row = |t: &'static str, control: AnyElement| {
            v_flex().gap(px(5.)).child(label(t)).child(control)
        };
        let num_field = |i: &Entity<InputState>, units: &str, window: &Window, cx: &App| {
            number_field(i, units.to_string(), focused(i, window, cx), &lt).into_any_element()
        };
        let pair = |a: AnyElement, b: AnyElement| {
            h_flex()
                .gap(px(8.))
                .child(div().flex_1().child(a))
                .child(div().flex_1().child(b))
        };

        // Channel: the chosen one, and a search with up to 8 matches.
        let query = self.search.read(cx).value().to_string();
        let matches: Vec<(String, String)> = if query.trim().is_empty() {
            Vec::new()
        } else {
            status_channels::available(&self.channels, &[], &query)
                .into_iter()
                .take(6)
                .map(|c| (c.name.clone(), self.channel_title(&c.name)))
                .collect()
        };
        let gauges = ini_gauge_matches(&self.ini_gauges, &query, 6);
        let current = if g.output_channel.is_empty() {
            "None".to_string()
        } else {
            self.channel_title(&g.output_channel)
        };
        let heading = |t: &'static str| {
            div()
                .pt(px(4.))
                .px(px(8.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(t)
        };
        let prefs = crate::units::Units::get(cx);
        let gauge_rows = gauges.iter().map(|&i| {
            let entity = entity.clone();
            let info = &self.ini_gauges[i];
            let title = if info.title.trim().is_empty() {
                info.name.clone()
            } else {
                info.title.clone()
            };
            h_flex()
                .id(("dash-ini-gauge", i))
                .h(px(30.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(6.))
                .text_size(lt.text(text::BODY))
                .hover(|s| s.bg(colors.raised))
                .child(div().flex_1().min_w_0().truncate().child(title))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(
                            prefs
                                .conversion(&info.units)
                                .filter(|_| !info.units.is_empty())
                                .map(|c| c.units.to_string())
                                .unwrap_or_else(|| info.units.clone()),
                        ),
                )
                .on_click(move |_, window, cx| {
                    let _ = entity.update(cx, |p, cx| p.pick_ini_gauge(i, window, cx));
                })
        });
        let results = v_flex()
            .gap(px(2.))
            .when(!gauges.is_empty(), |c| {
                c.child(heading("The INI's gauges")).children(gauge_rows)
            })
            .when(!matches.is_empty() && !gauges.is_empty(), |c| {
                c.child(heading("Channels"))
            })
            .children(matches.into_iter().enumerate().map(|(i, (name, title))| {
                let entity = entity.clone();
                h_flex()
                    .id(("dash-channel", i))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(lt.text(text::BODY))
                    .hover(|s| s.bg(colors.raised))
                    .child(div().truncate().child(title))
                    .on_click(move |_, window, cx| {
                        let name = name.clone();
                        let _ = entity.update(cx, |p, cx| p.pick_channel(name, window, cx));
                    })
            }));

        let kinds = vec![
            ("Dial", Kind::Dial),
            ("Bar", Kind::Bar),
            ("Number", Kind::Number),
            ("Graph", Kind::Graph),
            ("Trend", Kind::Trend),
        ];
        let tiles = vec![
            ("Small", Tile::Small),
            ("Wide", Tile::Wide),
            ("Large", Tile::Large),
            ("Full", Tile::Full),
        ];
        let on_kind = {
            let entity = entity.clone();
            move |k: Kind, cx: &mut App| {
                let _ = entity.update(cx, |p, cx| p.set_kind(k, cx));
            }
        };
        let on_tile = {
            let entity = entity.clone();
            move |t: Tile, cx: &mut App| {
                let _ = entity.update(cx, |p, cx| p.set_tile(t, cx));
            }
        };
        let peak = {
            let entity = entity.clone();
            switch("dash-peak", g.peak_hold, false, &lt, move |on, _, cx| {
                let _ = entity.update(cx, |p, cx| p.set_peak(on, cx));
            })
        };
        let units = g.units.clone();

        let lines = (kind == Kind::Trend).then(|| {
            let rows = self.lines.iter().enumerate().map(|(i, line)| {
                let entity = entity.clone();
                v_flex()
                    .gap(px(6.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(text_field(
                                &line.channel,
                                focused(&line.channel, window, cx),
                                &lt,
                            )))
                            .child(
                                icon_button(
                                    ("dash-line-remove", i),
                                    IconName::Close,
                                    "Remove line",
                                )
                                .on_click(move |_, _, cx| {
                                    let _ = entity.update(cx, |p, cx| {
                                        p.lines.remove(i);
                                        p.changed(cx);
                                    });
                                }),
                            ),
                    )
                    .child(text_field(
                        &line.label,
                        focused(&line.label, window, cx),
                        &lt,
                    ))
                    .child(pair(
                        num_field(&line.min, "", window, cx),
                        num_field(&line.max, "", window, cx),
                    ))
            });
            let entity = entity.clone();
            v_flex()
                .gap(px(8.))
                .child(label("More lines (each on its own range)"))
                .children(rows)
                .when(self.lines.len() < 11, |c| {
                    c.child(
                        button("dash-line-add", "Add Line").on_click(move |_, window, cx| {
                            let _ = entity.update(cx, |p, cx| {
                                p.add_line(
                                    SeriesSpec {
                                        channel: String::new(),
                                        label: String::new(),
                                        min: 0.,
                                        max: 100.,
                                    },
                                    window,
                                    cx,
                                );
                                cx.notify();
                            });
                        }),
                    )
                })
        });

        let close = {
            let entity = entity.clone();
            icon_button("dash-panel-close", IconName::Close, "Close").on_click(move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(PanelEvent::Close));
            })
        };
        let ini_range = {
            let entity = entity.clone();
            button("dash-ini-range", "Use the INI's Range").on_click(move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(PanelEvent::UseIniRange));
            })
        };
        let delete = {
            let entity = entity.clone();
            button("dash-card-delete", "Delete Card").on_click(move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(PanelEvent::Delete));
            })
        };

        v_flex()
            .id("dash-panel")
            .w(px(340.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scrollbar()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.panel)
            .child(
                h_flex()
                    .px(px(16.))
                    .py(px(10.))
                    .justify_between()
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_size(lt.text(text::SECTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Card"),
                    )
                    .child(close),
            )
            .child(
                v_flex()
                    .p(px(16.))
                    .gap(px(14.))
                    .child(row(
                        "Kind",
                        segmented("dash-kind", kinds, kind, &lt, on_kind).into_any_element(),
                    ))
                    .child(row(
                        "Size",
                        segmented("dash-tile", tiles, tile, &lt, on_tile).into_any_element(),
                    ))
                    .child(row(
                        "Channel",
                        v_flex()
                            .gap(px(6.))
                            .child(div().text_size(lt.text(text::BODY)).child(current))
                            .child(search_field(&self.search, &lt))
                            .child(results)
                            .into_any_element(),
                    ))
                    .child(row(
                        "Title",
                        text_field(&self.title, focused(&self.title, window, cx), &lt)
                            .into_any_element(),
                    ))
                    .child(pair(
                        row(
                            "Units",
                            text_field(&self.units, focused(&self.units, window, cx), &lt)
                                .into_any_element(),
                        )
                        .into_any_element(),
                        row("Decimals", num_field(&self.digits, "", window, cx)).into_any_element(),
                    ))
                    .child(pair(
                        row("Min", num_field(&self.min, &units, window, cx)).into_any_element(),
                        row("Max", num_field(&self.max, &units, window, cx)).into_any_element(),
                    ))
                    .child(ini_range)
                    .child(pair(
                        row(
                            "Low warning",
                            num_field(&self.low_warning, &units, window, cx),
                        )
                        .into_any_element(),
                        row(
                            "High warning",
                            num_field(&self.high_warning, &units, window, cx),
                        )
                        .into_any_element(),
                    ))
                    .child(pair(
                        row(
                            "Low critical",
                            num_field(&self.low_critical, &units, window, cx),
                        )
                        .into_any_element(),
                        row(
                            "High critical",
                            num_field(&self.high_critical, &units, window, cx),
                        )
                        .into_any_element(),
                    ))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_size(lt.text(text::BODY)).child("Hold the peak"))
                            .child(peak),
                    )
                    .child(row(
                        "Show when (an INI expression; empty: always)",
                        text_field(&self.condition, focused(&self.condition, window, cx), &lt)
                            .into_any_element(),
                    ))
                    .children(lines)
                    .when(!self.problems.is_empty(), |c| {
                        c.child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.danger)
                                .child(format!("Not a number: {}", self.problems.join(", "))),
                        )
                    })
                    .child(delete),
            )
    }
}

/// The INI's gauges whose title, name or channel holds `query` (ignoring
/// case), titles first, at most `n`.
fn ini_gauge_matches(gauges: &[GaugeInfo], query: &str, n: usize) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let has = |s: &str| s.to_lowercase().contains(&q);
    let mut by_title: Vec<usize> = (0..gauges.len())
        .filter(|&i| has(&gauges[i].title))
        .collect();
    by_title.sort_by_key(|&i| gauges[i].title.to_lowercase());
    let mut rest: Vec<usize> = (0..gauges.len())
        .filter(|&i| !has(&gauges[i].title) && (has(&gauges[i].name) || has(&gauges[i].channel)))
        .collect();
    rest.sort_by_key(|&i| gauges[i].name.to_lowercase());
    by_title.extend(rest);
    by_title.truncate(n);
    by_title
}

#[cfg(test)]
mod tests {
    use super::{ini_gauge_matches, GaugeInfo};

    fn info(name: &str, channel: &str, title: &str) -> GaugeInfo {
        GaugeInfo {
            name: name.into(),
            channel: channel.into(),
            title: title.into(),
            units: String::new(),
            lo: 0.,
            hi: 100.,
            low_warning: f64::NAN,
            high_warning: f64::NAN,
            low_danger: f64::NAN,
            high_danger: f64::NAN,
            digits: 0,
        }
    }

    #[test]
    fn ini_gauges_match_titles_first() {
        let gauges = [
            info("cltGauge", "coolant", "Coolant Temp"),
            info("tempGauge", "iat", "Air Temp"),
            info("x", "coolantRaw", "Raw sensor"),
        ];
        assert_eq!(ini_gauge_matches(&gauges, "temp", 9), vec![1, 0]);
        assert_eq!(ini_gauge_matches(&gauges, "COOLANT", 9), vec![0, 2]);
        assert_eq!(ini_gauge_matches(&gauges, "coolant", 1), vec![0]);
        assert!(ini_gauge_matches(&gauges, "  ", 9).is_empty());
    }
}
