//! The bar for sound alerts, over the status bar: each alert that is on with
//! its live value, and Mute. It sits at the bottom so that nothing being
//! worked on moves when one starts.

use gpui_kit::component::h_flex;
use gpui_kit::*;
use libretune_core::alerts::{Alert, Level, Side};
use libretune_core::display_units::UnitPrefs;

use crate::app_menus::MuteAlerts;
use crate::assets::icon;
use crate::look::Lt;
use crate::readouts::shown;
use crate::theme::text;
use crate::ui::tool_button;

/// "over 95" or "under 35 kPa".
fn limit_text(a: &Alert, prefs: &UnitPrefs) -> String {
    let (limit, units) = shown(Some(a.limit), &a.units, Some(a.digits), prefs);
    let side = match a.side {
        Side::High => "over",
        Side::Low => "under",
    };
    format!("{side} {limit} {units}").trim_end().to_string()
}

pub fn alert_bar(
    alerts: &[Alert],
    value: impl Fn(&str) -> Option<f64>,
    prefs: &UnitPrefs,
    lt: &Lt,
    cx: &App,
) -> AnyElement {
    let colors = lt.colors;
    // The worst is first.
    let Some(worst) = alerts.first() else {
        return div().into_any_element();
    };
    let look = |level| match level {
        Level::Danger => (colors.danger, colors.danger_tint),
        Level::Warning => (colors.warn, colors.warn_tint),
    };
    let (edge, fill) = look(worst.level);
    let muted = alerts.iter().all(|a| a.muted);
    let each = alerts.iter().map(|a| {
        let (now, units) = shown(
            value(&a.channel).or(Some(a.value)),
            &a.units,
            Some(a.digits),
            prefs,
        );
        h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .gap(px(10.))
            .child(
                gpui_kit::component::Icon::empty()
                    .path(icon::WARNING)
                    .size(px(18.))
                    .text_color(look(a.level).0),
            )
            .child(div().font_weight(FontWeight::MEDIUM).child(a.label.clone()))
            .child(
                h_flex()
                    .items_baseline()
                    .gap(px(4.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look(a.level).0)
                    .child(
                        div()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::BODY) * 1.35)
                            .line_height(relative(1.))
                            .child(now),
                    )
                    .child(div().line_height(relative(1.)).child(units)),
            )
            .child(div().text_color(colors.muted).child(limit_text(a, prefs)))
    });
    h_flex()
        .id("alert-bar")
        .flex_shrink_0()
        .w_full()
        .px(px(16.))
        .gap(px(16.))
        .bg(colors.bg)
        .border_t_2()
        .border_color(edge)
        .text_size(lt.text(text::BODY))
        .text_color(colors.text)
        .relative()
        .child(div().absolute().inset_0().bg(fill))
        .child(
            // Alerts that don't fit wrap out of sight; the worst stay.
            h_flex()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(48.))
                .flex_wrap()
                .overflow_hidden()
                .content_start()
                .gap_x(px(28.))
                .children(each),
        )
        .child(if muted {
            h_flex()
                .relative()
                .flex_shrink_0()
                .gap(px(8.))
                .text_color(colors.muted)
                .child(
                    gpui_kit::component::Icon::empty()
                        .path(icon::MUTED)
                        .size(px(16.)),
                )
                .child("Muted")
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_shrink_0()
                .child(
                    tool_button("alert-mute", icon::MUTED, "Mute")
                        .tooltip(crate::keys::tip(
                            "Quiet until it's over or gets worse",
                            "alerts.mute",
                            cx,
                        ))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(MuteAlerts), cx)),
                )
                .into_any_element()
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::limit_text;
    use libretune_core::alerts::{Alert, Level, Side};
    use libretune_core::display_units::UnitPrefs;

    #[test]
    fn the_limit_reads_in_the_users_units() {
        let alert = Alert {
            channel: "coolant".into(),
            label: "Coolant".into(),
            units: "C".into(),
            digits: 0,
            level: Level::Warning,
            side: Side::High,
            limit: 95.,
            value: 97.,
            muted: false,
        };
        assert_eq!(limit_text(&alert, &UnitPrefs::metric()), "over 95 °C");
        assert_eq!(limit_text(&alert, &UnitPrefs::imperial()), "over 203 °F");
    }
}
