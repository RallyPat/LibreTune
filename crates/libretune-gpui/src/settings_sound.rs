//! Settings › Sound alerts: on or off, how loud, and which channels.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::sound_alerts::AlertChannel;
use libretune_core::alerts::{Level, Rule};
use libretune_core::display_units::UnitPrefs;

use crate::assets::icon;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::readouts::shown;
use crate::settings_model::Setting;
use crate::settings_view::{Control, SettingsView};
use crate::theme::text;
use crate::ui::{search_field, section_box, segmented, switch, tool_button};
use crate::units::Units;

/// What the page shows; the saved settings are the backend's.
pub struct SoundAlerts {
    on: bool,
    volume: u32,
    channels: Vec<AlertChannel>,
}

const VOLUMES: [(&str, u32); 3] = [("Quiet", 40), ("Normal", 70), ("Loud", 100)];

/// The choice closest to a volume, which may have been set by hand.
fn nearest(volume: u32) -> u32 {
    VOLUMES
        .iter()
        .map(|(_, v)| *v)
        .min_by_key(|v| v.abs_diff(volume))
        .unwrap_or(volume)
}

/// When a channel sounds: "Warning over 95, danger over 110 °C".
fn limits_text(rule: &Rule, prefs: &UnitPrefs) -> String {
    let l = rule.limits;
    let value = |v: f64| {
        let (value, units) = shown(Some(v), &rule.units, Some(rule.digits), prefs);
        // "95", not "95.00".
        let value = match value.contains('.') {
            true => value
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string(),
            false => value,
        };
        (value, units)
    };
    let level = |name: &str, low: Option<f64>, high: Option<f64>| {
        let sides: Vec<String> = [("under", low), ("over", high)]
            .into_iter()
            .filter_map(|(side, v)| Some(format!("{side} {}", value(v?).0)))
            .collect();
        (!sides.is_empty()).then(|| format!("{name} {}", sides.join(" or ")))
    };
    let mut text = [
        level("warning", l.low_warning, l.high_warning),
        level("danger", l.low_danger, l.high_danger),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let units = value(0.).1;
    if !units.is_empty() {
        text = format!("{text} {units}");
    }
    if rule.kind.needs_load() {
        text.push_str(", under load");
    }
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => text,
    }
}

impl SettingsView {
    pub(crate) fn read_sound(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend(cx) else {
            return;
        };
        let read = backend.run(|b| async move {
            let s = b.load_settings();
            SoundAlerts {
                on: s.sound_alerts_enabled,
                volume: s.sound_alerts_volume,
                channels: b.sound_alert_channels().await,
            }
        });
        cx.spawn(async move |this, cx| {
            if let Ok(sound) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.sound = Some(sound);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_sound(&self, key: &'static str, value: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend(cx) else {
            return;
        };
        let saved = backend.run(move |b| async move { b.update_setting(key.into(), value).await });
        cx.spawn(async move |_, _| {
            if let Ok(Err(e)) = saved.await {
                eprintln!("could not save {key}: {e}");
            }
        })
        .detach();
    }

    /// Play a sound as an alert would, and say why if that can't be done.
    fn test_sound(&self, level: Level, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let volume = self.sound.as_ref().map_or(0, |s| s.volume);
        let played = cx
            .background_executor()
            .spawn(async move { libretune_backend::sound::play(level, volume) });
        cx.spawn(async move |_, cx| {
            if let Err(e) = played.await {
                cx.update(|cx| notify::toast(window, Toast::Error, e, cx));
            }
        })
        .detach();
    }

    pub(crate) fn sound_control(
        &self,
        setting: Setting,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> Control {
        let Some(sound) = &self.sound else {
            return (div().into_any_element(), None);
        };
        let me = cx.entity().downgrade();
        match setting {
            Setting::AlertsOn => (
                segmented(
                    "sound-alerts-on",
                    vec![("Off", false), ("On", true)],
                    sound.on,
                    lt,
                    move |on, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(s) = &mut this.sound {
                                s.on = on;
                            }
                            this.save_sound("sound_alerts_enabled", on.to_string(), cx);
                            cx.notify();
                        });
                    },
                )
                .into_any_element(),
                None,
            ),
            Setting::AlertVolume => {
                let test = |id: &'static str, label: &'static str, level: Level| {
                    tool_button(id, icon::PLAY, label).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.test_sound(level, window.window_handle(), cx)
                        },
                    ))
                };
                let tests = h_flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(test("sound-test-warning", "Test Warning", Level::Warning))
                    .child(test("sound-test-danger", "Test Danger", Level::Danger));
                (
                    segmented(
                        "sound-alerts-volume",
                        VOLUMES.to_vec(),
                        nearest(sound.volume),
                        lt,
                        move |volume, cx| {
                            let _ = me.update(cx, |this, cx| {
                                if let Some(s) = &mut this.sound {
                                    s.volume = volume;
                                }
                                this.save_sound("sound_alerts_volume", volume.to_string(), cx);
                                cx.notify();
                            });
                        },
                    )
                    .into_any_element(),
                    Some(tests.into_any_element()),
                )
            }
            Setting::AlertChannels => self.alert_channels(sound, lt, cx),
            _ => unreachable!("{setting:?} is not shown by sound_control"),
        }
    }

    fn alert_channels(&self, sound: &SoundAlerts, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let colors = lt.colors;
        let muted = |text: String| {
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(colors.muted)
                .child(text)
                .into_any_element()
        };
        if sound.channels.is_empty() {
            return (muted("Open a project or the demo first".into()), None);
        }
        let on = sound.channels.iter().filter(|c| c.on).count();
        let prefs = Units::get(cx);
        let query = self.alert_channel_search.read(cx).value().to_lowercase();
        let query = query.trim();
        let found: Vec<(usize, &AlertChannel)> = sound
            .channels
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.rule.label.to_lowercase().contains(query)
                    || c.rule.channel.to_lowercase().contains(query)
            })
            .collect();
        let none = found.is_empty();
        let rows = found.into_iter().map(|(i, c)| {
            h_flex()
                .id(("alert-channel", i))
                .flex_shrink_0()
                .min_h(px(44.))
                .px(px(10.))
                .py(px(4.))
                .gap(px(12.))
                .rounded(px(6.))
                .hover(|s| s.bg(colors.raised))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(lt.text(text::BODY))
                                .child(c.rule.label.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(limits_text(&c.rule, &prefs)),
                        ),
                )
                .child(switch(("alert-channel-on", i), c.on, false, lt, {
                    let me = cx.entity().downgrade();
                    move |on: bool, _: &mut Window, cx: &mut App| {
                        let _ = me.update(cx, |this, cx| this.set_alert_channel(i, on, cx));
                    }
                }))
        });
        let list = section_box(lt)
            .id("alert-channel-list")
            .max_h(px(420.))
            .overflow_y_scrollbar()
            .p(px(4.))
            .children(rows)
            .when(none, |l| {
                l.child(
                    div()
                        .p(px(10.))
                        .text_color(colors.muted)
                        .child("No channel matches the search."),
                )
            })
            .when(!sound.on, |l| l.opacity(0.6));
        let list = v_flex()
            .gap(px(8.))
            .child(
                div()
                    .max_w(px(360.))
                    .child(search_field(&self.alert_channel_search, lt)),
            )
            .child(list)
            .into_any_element();
        (
            muted(format!("{on} of {}", sound.channels.len())),
            Some(list),
        )
    }

    fn set_alert_channel(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        let Some(c) = self.sound.as_mut().and_then(|s| s.channels.get_mut(i)) else {
            return;
        };
        c.on = on;
        let channel = c.rule.channel.clone();
        cx.notify();
        if let Some(backend) = self.backend(cx) {
            drop(backend.run(move |b| async move { b.set_sound_alert_channel(channel, on).await }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{limits_text, nearest};
    use libretune_core::alerts::{Kind, Limits, Rule};
    use libretune_core::display_units::UnitPrefs;

    fn rule(kind: Kind, units: &str, limits: [Option<f64>; 4]) -> Rule {
        let [low_danger, low_warning, high_warning, high_danger] = limits;
        Rule {
            channel: "x".into(),
            label: "X".into(),
            units: units.into(),
            digits: 0,
            kind,
            limits: Limits {
                low_danger,
                low_warning,
                high_warning,
                high_danger,
            },
            span: 100.,
        }
    }

    #[test]
    fn the_limits_read_as_a_sentence() {
        let m = UnitPrefs::metric();
        let clt = rule(Kind::Coolant, "C", [None, None, Some(95.), Some(110.)]);
        assert_eq!(limits_text(&clt, &m), "Warning over 95, danger over 110 °C");
        let volts = rule(
            Kind::Battery,
            "V",
            [Some(9.), Some(10.), Some(17.), Some(19.)],
        );
        assert_eq!(
            limits_text(&volts, &m),
            "Warning under 10 or over 17, danger under 9 or over 19 V"
        );
        let fine = Rule {
            digits: 2,
            ..clt.clone()
        };
        assert_eq!(limits_text(&fine, &m), limits_text(&clt, &m));
        let lean = rule(Kind::Mixture, "", [None, None, None, Some(16.)]);
        assert_eq!(limits_text(&lean, &m), "Danger over 16, under load");
    }

    #[test]
    fn a_volume_set_by_hand_shows_the_nearest_choice() {
        assert_eq!([0, 50, 60, 100].map(nearest), [40, 40, 70, 100]);
    }
}
