//! Toasts and the error details dialog, built on gpui-kit's notifications
//! and dialogs (both drawn by the window's root, above everything else).
//!
//! Toasts sit bottom right, above the status bar, and stack. Click or ×
//! dismisses one; it hides by itself after 5 s (the kit's), or after the
//! time given to [`toast_for`].

use gpui_kit::component::scroll::ScrollableElement as _;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{h_flex, v_flex, Icon, IconName, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{div, px, relative, Anchor, AnyWindowHandle, App, ClipboardItem, SharedString};

use crate::look::Lt;
use crate::theme::text;

/// What a toast is about; it sets the icon and its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

impl Kind {
    /// The kit's icon for this kind, in its colour.
    fn icon(self, cx: &App) -> Icon {
        let theme = Theme::global(cx);
        match self {
            Kind::Info => Icon::new(IconName::Info).text_color(theme.info),
            Kind::Success => Icon::new(IconName::CircleCheck).text_color(theme.success),
            Kind::Warning => Icon::new(IconName::TriangleAlert).text_color(theme.warning),
            Kind::Error => Icon::new(IconName::CircleX).text_color(theme.danger),
        }
    }
}

/// A toast's icon and message, centred on each other. The kit pins its own
/// type icon 18 px from the top while the message centres in the toast, so
/// beside an action button (a taller toast) the two no longer lined up.
fn note(kind: Kind, message: impl Into<SharedString>) -> Notification {
    let message: SharedString = message.into();
    Notification::new().content(move |_, _, cx| {
        h_flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_shrink_0().child(kind.icon(cx)))
            .child(div().flex_1().min_w_0().text_sm().child(message.clone()))
            .into_any_element()
    })
}

/// Where toasts go and how wide they are: bottom right, clear of the status
/// bar, 360 px (the design's `.toast`). Called whenever the theme is set.
pub fn place_toasts(cx: &mut App) {
    Theme::update(cx, |theme| {
        let n = &mut theme.notification;
        n.placement = Anchor::BottomRight;
        n.width = px(360.);
        n.margins.right = px(16.);
        n.margins.bottom = px(28. + 12.);
    });
}

/// Shows a toast in `window`, hiding after 5 s.
pub fn toast(window: AnyWindowHandle, kind: Kind, message: impl Into<SharedString>, cx: &mut App) {
    push(window, note(kind, message), cx);
}

/// A toast with one action button; it stays until dismissed or the
/// button is pressed, which closes it and runs `on_action`.
pub fn toast_with_action(
    window: AnyWindowHandle,
    kind: Kind,
    message: impl Into<SharedString>,
    label: &'static str,
    on_action: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    let on_action = std::rc::Rc::new(on_action);
    let note = note(kind, message).action(move |_, _, cx| {
        let on_action = on_action.clone();
        let me = cx.entity().downgrade();
        gpui_kit::component::button::Button::new("toast-action")
            .label(label)
            .on_click(move |_, window, cx| {
                on_action(cx);
                let _ = me.update(cx, |n, cx| n.dismiss(window, cx));
            })
    });
    push(window, note, cx);
}

/// Shows a toast that stays for `stay` (for messages that need reading).
/// Only the debug hooks use it so far.
#[cfg(debug_assertions)]
pub fn toast_for(
    window: AnyWindowHandle,
    kind: Kind,
    message: impl Into<SharedString>,
    stay: std::time::Duration,
    cx: &mut App,
) {
    struct Timed;
    let key: SharedString = format!("{:?}", SystemTime::now()).into();
    let note = note(kind, message)
        .id1::<Timed>(key.clone())
        .autohide(false);
    push(window, note, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(stay).await;
        let _ = window.update(cx, |_, window, cx| {
            window.remove_notification1::<Timed>(key, cx)
        });
    })
    .detach();
}

fn push(window: AnyWindowHandle, note: Notification, cx: &mut App) {
    // The window may be mid-update (a toast from a click handler): push
    // once that's over.
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| window.push_notification(note, cx));
    });
}

/// The error details dialog: what went wrong, the details in a scrollable
/// box with "Copy for Bug Report", and Close. Esc and the backdrop close it.
pub fn error_dialog(
    window: AnyWindowHandle,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    details: Option<String>,
    cx: &mut App,
) {
    let title: SharedString = title.into();
    let message: SharedString = message.into();
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            window.open_dialog(cx, move |dialog, _, cx| {
                let lt = Lt::get(cx).clone();
                let colors = lt.colors;
                let report = bug_report(&title, &message, details.as_deref(), SystemTime::now());
                let details_box = details.clone().map(|details| {
                    v_flex()
                        .gap(px(6.))
                        .child(
                            h_flex()
                                .justify_between()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child("Error details")
                                .child(
                                    Button::new("copy-report")
                                        .ghost()
                                        .icon(Icon::new(IconName::Copy))
                                        .label("Copy for Bug Report")
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                report.clone(),
                                            ));
                                            toast(
                                                window.window_handle(),
                                                Kind::Success,
                                                "Copied the error report",
                                                cx,
                                            );
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("error-details")
                                .max_h(px(220.))
                                .overflow_y_scrollbar()
                                .p(px(10.))
                                .rounded(px(6.))
                                .bg(colors.raised)
                                .border_1()
                                .border_color(colors.border)
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .child(details),
                        )
                });
                dialog
                    .w(px(520.))
                    .title(
                        h_flex()
                            .gap(px(8.))
                            .child(Icon::new(IconName::TriangleAlert).text_color(colors.danger))
                            .child(title.clone()),
                    )
                    .child(
                        v_flex()
                            .gap(px(14.))
                            .line_height(relative(1.5))
                            .child(message.clone())
                            .when_some(details_box, |d, details| {
                                d.child(details).child(
                                    div()
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(colors.muted)
                                        .child(
                                            "If this keeps happening, please file a bug report \
                                             with the details above.",
                                        ),
                                )
                            }),
                    )
                    .footer(
                        h_flex().w_full().justify_end().child(
                            Button::new("close-error")
                                .label("Close")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    )
            });
        });
    });
}

/// The text "Copy for Bug Report" puts on the clipboard: the error, then
/// when, the app version and build, and the platform.
pub fn bug_report(title: &str, message: &str, details: Option<&str>, at: SystemTime) -> String {
    let rule = "========================";
    let details = details
        .map(|d| format!("\nDetails:\n{d}\n"))
        .unwrap_or_default();
    let secs = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "LibreTune Error Report\n{rule}\nTitle: {title}\nMessage: {message}\n{details}{rule}\n\
         Date: {date}\nVersion: {version} (build {build})\nPlatform: {os} {arch}\n",
        date = iso_utc(secs),
        version = env!("LIBRETUNE_VERSION"),
        build = env!("LIBRETUNE_BUILD_ID"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
    )
}

/// `secs` since 1970 as `2026-12-11T13:20:05Z` (the civil-from-days
/// algorithm, so no date library is needed for one timestamp).
fn iso_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_print_as_iso_utc() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        // A leap day, and the turn of a century that is a leap year.
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_765_459_205), "2025-12-11T13:20:05Z");
        assert_eq!(iso_utc(1_798_761_599), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn the_bug_report_has_the_error_and_where_it_happened() {
        let at = UNIX_EPOCH + std::time::Duration::from_secs(951_782_400);
        let report = bug_report(
            "Could not start",
            "The port is busy",
            Some("os error 16"),
            at,
        );
        assert!(report.starts_with("LibreTune Error Report\n"));
        assert!(report.contains("Title: Could not start\nMessage: The port is busy\n"));
        assert!(report.contains("\nDetails:\nos error 16\n"));
        assert!(report.contains("Date: 2000-02-29T00:00:00Z\n"));
        assert!(report.contains(&format!("Platform: {}", std::env::consts::OS)));
        assert!(!bug_report("t", "m", None, at).contains("Details:"));
    }
}
