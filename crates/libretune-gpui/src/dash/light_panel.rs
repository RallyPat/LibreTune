//! The designer's side panel for a light (an indicator): its channel, its
//! labels on and off, and how it shows when on. Applied as typed.

use gpui_kit::component::scroll::ScrollableElement as _;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, IconName};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::channels::ChannelInfo;
use libretune_core::dash::{IndicatorConfig, TsColor};

use crate::look::Lt;
use crate::status_channels;
use crate::theme::text;
use crate::ui::{self, button, icon_button, search_field, segmented, text_field};

pub enum LightEvent {
    /// The labels as typed so far (one undo step per run of typing).
    Changed(IndicatorConfig),
    /// A channel or colour was picked: a step of its own.
    Picked(IndicatorConfig),
    Delete,
    Close,
}

pub struct LightPanel {
    indicator: IndicatorConfig,
    channels: Rc<Vec<ChannelInfo>>,
    on_text: Entity<InputState>,
    off_text: Entity<InputState>,
    search: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<LightEvent> for LightPanel {}

/// The on colour written for each level; [`super::light_level`] reads
/// them back (as it reads the colours TS dashboards use).
pub fn level_color(level: ui::Level) -> TsColor {
    let (red, green, blue) = match level {
        ui::Level::Normal => (0, 200, 80),
        ui::Level::Warn => (255, 170, 0),
        ui::Level::Danger => (230, 40, 40),
    };
    TsColor {
        alpha: 255,
        red,
        green,
        blue,
    }
}

impl LightPanel {
    pub fn new(
        indicator: IndicatorConfig,
        channels: Rc<Vec<ChannelInfo>>,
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
                        let i = this.read(cx);
                        this.indicator = i.clone();
                        cx.emit(LightEvent::Changed(i));
                        cx.notify();
                    }
                }),
            );
            input
        };
        let on_text = field(indicator.on_text.clone(), "The channel's name", window, cx);
        let off_text = field(indicator.off_text.clone(), "As when on", window, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        subs.push(cx.subscribe(&search, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        }));
        Self {
            indicator,
            channels,
            on_text,
            off_text,
            search,
            _subs: subs,
        }
    }

    /// New channels to search (a new INI).
    pub fn set_channels(&mut self, channels: Rc<Vec<ChannelInfo>>, cx: &mut Context<Self>) {
        self.channels = channels;
        cx.notify();
    }

    fn read(&self, cx: &App) -> IndicatorConfig {
        let mut i = self.indicator.clone();
        i.on_text = self.on_text.read(cx).value().trim().to_string();
        i.off_text = self.off_text.read(cx).value().trim().to_string();
        i
    }

    fn pick(&mut self, edit: impl FnOnce(&mut IndicatorConfig), cx: &mut Context<Self>) {
        let mut i = self.read(cx);
        edit(&mut i);
        self.indicator = i.clone();
        cx.emit(LightEvent::Picked(i));
        cx.notify();
    }
}

impl Render for LightPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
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

        let query = self.search.read(cx).value().to_string();
        let matches: Vec<String> = if query.trim().is_empty() {
            Vec::new()
        } else {
            status_channels::available(&self.channels, &[], &query)
                .into_iter()
                .take(8)
                .map(|c| c.name.clone())
                .collect()
        };
        let results = v_flex()
            .gap(px(2.))
            .children(matches.into_iter().enumerate().map(|(n, name)| {
                let entity = entity.clone();
                h_flex()
                    .id(("dash-light-channel", n))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(lt.text(text::BODY))
                    .hover(|s| s.bg(colors.raised))
                    .child(div().truncate().child(name.clone()))
                    .on_click(move |_, window, cx| {
                        let name = name.clone();
                        let _ = entity.update(cx, |p, cx| {
                            p.search.update(cx, |s, cx| s.set_value("", window, cx));
                            p.pick(|i| i.output_channel = name, cx);
                        });
                    })
            }));
        let current = if self.indicator.output_channel.is_empty() {
            "None".to_string()
        } else {
            self.indicator.output_channel.clone()
        };
        let level = super::light_level(&self.indicator.on_background_color);
        let levels = vec![
            ("Plain", ui::Level::Normal),
            ("Warning", ui::Level::Warn),
            ("Fault", ui::Level::Danger),
        ];
        let on_level = {
            let entity = entity.clone();
            move |l: ui::Level, cx: &mut App| {
                let _ = entity.update(cx, |p, cx| {
                    p.pick(|i| i.on_background_color = level_color(l), cx)
                });
            }
        };
        let close = {
            let entity = entity.clone();
            icon_button("dash-light-close", IconName::Close, "Close").on_click(move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(LightEvent::Close));
            })
        };
        let delete = {
            let entity = entity.clone();
            button("dash-light-delete", "Delete Light").on_click(move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(LightEvent::Delete));
            })
        };

        v_flex()
            .id("dash-light-panel")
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
                            .child("Light"),
                    )
                    .child(close),
            )
            .child(
                v_flex()
                    .p(px(16.))
                    .gap(px(14.))
                    .child(row(
                        "Channel (on when not zero)",
                        v_flex()
                            .gap(px(6.))
                            .child(div().text_size(lt.text(text::BODY)).child(current))
                            .child(search_field(&self.search, &lt))
                            .child(results)
                            .into_any_element(),
                    ))
                    .child(row(
                        "Label when on",
                        text_field(&self.on_text, focused(&self.on_text, window, cx), &lt)
                            .into_any_element(),
                    ))
                    .child(row(
                        "Label when off",
                        text_field(&self.off_text, focused(&self.off_text, window, cx), &lt)
                            .into_any_element(),
                    ))
                    .child(row(
                        "When on",
                        segmented("dash-light-level", levels, level, &lt, on_level)
                            .into_any_element(),
                    ))
                    .child(delete),
            )
    }
}
