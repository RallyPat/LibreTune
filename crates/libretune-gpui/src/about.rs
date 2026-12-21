//! Settings › About (Help › About LibreTune), at parity with main's About
//! dialog and its update section, placed in Settings as the boards draw it.
//!
//! The update check reads the release feed main's updater uses (backend
//! `check_for_update`, core `updates`). Main's "Install and restart" came
//! from the Tauri updater; this app isn't packaged yet (M11), so a newer
//! version is downloaded from GitHub. A quiet check runs at startup and
//! says so in a toast when there is one.

use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::*;
use libretune_core::updates::{UpdateCheck, RELEASES};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::theme::text;
use crate::ui::{button, primary_button, section_box, section_header, warn_note};

const REPO: &str = "https://github.com/RallyPat/LibreTune";
const DOCS: &str = "https://github.com/RallyPat/LibreTune/tree/main/docs";
const LOGO: &[u8] = include_bytes!("../../libretune-app/src-tauri/icons/128x128@2x.png");

/// Where the update check is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Check {
    #[default]
    NotYet,
    Checking,
    Done(UpdateCheck),
    Failed(String),
}

/// The last update check, for the whole app.
#[derive(Default)]
pub struct Updates(pub Check);

impl Global for Updates {}

fn state(cx: &App) -> Check {
    cx.try_global::<Updates>()
        .map(|u| u.0.clone())
        .unwrap_or_default()
}

/// Check now. `quiet` (the startup check): no news unless there is a newer
/// version, then a toast on `window`.
pub fn check(backend: BackendHandle, quiet: Option<AnyWindowHandle>, cx: &mut App) {
    if state(cx) == Check::Checking {
        return;
    }
    cx.set_global(Updates(Check::Checking));
    cx.refresh_windows();
    let current = env!("CARGO_PKG_VERSION").to_string();
    let run = backend.run(move |b| async move { b.check_for_update(current).await });
    cx.spawn(async move |cx| {
        let found = match run.await {
            Ok(Ok(c)) => Check::Done(c),
            Ok(Err(e)) => Check::Failed(e.to_string()),
            Err(e) => Check::Failed(e.to_string()),
        };
        cx.update(|cx| {
            if let (Some(window), Check::Done(UpdateCheck::Available(r))) = (quiet, &found) {
                notify::toast(
                    window,
                    Toast::Info,
                    format!(
                        "LibreTune {} is available: Help › About LibreTune.",
                        r.version
                    ),
                    cx,
                );
            }
            cx.set_global(Updates(found));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The About page's body.
pub fn page(backend: Option<BackendHandle>, lt: &Lt, cx: &App) -> impl IntoElement {
    let colors = lt.colors;
    let logo = img(ImageSource::Image(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        LOGO.to_vec(),
    ))))
    .size(px(72.));
    let link = |id: &'static str, label: &'static str, url: &'static str| {
        button(id, label)
            .icon(Icon::empty().path(icon::EXTERNAL))
            .on_click(move |_, _, cx| cx.open_url(url))
    };
    let head = h_flex().p(px(20.)).gap(px(18.)).child(logo).child(
        v_flex()
            .flex_1()
            .gap(px(4.))
            .child(
                div()
                    .text_size(lt.text(text::DISPLAY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("LibreTune"),
            )
            .child(
                div()
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(concat!(
                        "Version ",
                        env!("CARGO_PKG_VERSION"),
                        " · build ",
                        env!("LIBRETUNE_BUILD_ID")
                    )),
            )
            .child(div().pt(px(4.)).text_size(lt.text(text::BODY)).child(
                "Open-source ECU tuning software compatible with standard INI \
                             definition files.",
            ))
            .child(
                h_flex()
                    .pt(px(10.))
                    .gap(px(8.))
                    .child(link("about-github", "GitHub", REPO))
                    .child(link("about-docs", "Documentation", DOCS)),
            ),
    );
    let licence = div()
        .px(px(20.))
        .py(px(12.))
        .border_t_1()
        .border_color(colors.border)
        .text_size(lt.text(text::SMALL))
        .text_color(colors.muted)
        .child("Licensed under GPL-3.0-or-later. Icons: Lucide (ISC).");

    let check_state = state(cx);
    let checking = check_state == Check::Checking;
    let check_button = backend.map(|b| {
        button(
            "about-check",
            if checking { "Checking…" } else { "Check now" },
        )
        .icon(Icon::empty().path(icon::REFRESH))
        .disabled(checking)
        .on_click(move |_, _, cx| check(b.clone(), None, cx))
    });
    let said = |s: String, color: Hsla| {
        div()
            .text_size(lt.text(text::BODY))
            .text_color(color)
            .child(s)
    };
    let body: AnyElement = match check_state {
        Check::NotYet => said("Not checked yet.".into(), colors.muted).into_any_element(),
        Check::Checking => said("Asking GitHub…".into(), colors.muted).into_any_element(),
        Check::Failed(e) => warn_note(format!("Couldn't check: {e}"), lt).into_any_element(),
        Check::Done(UpdateCheck::UpToDate { version }) => h_flex()
            .gap(px(8.))
            .child(
                Icon::empty()
                    .path(icon::CHECK)
                    .size(px(15.))
                    .text_color(colors.ok),
            )
            .child(said(
                format!("LibreTune {version} is the newest."),
                colors.text,
            ))
            .into_any_element(),
        Check::Done(UpdateCheck::Available(r)) => v_flex()
            .gap(px(10.))
            .child(
                div()
                    .text_size(lt.text(text::SECTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Version {} is available", r.version)),
            )
            .children(r.notes.map(|n| {
                div()
                    .max_h(px(220.))
                    .p(px(12.))
                    .rounded(px(6.))
                    .bg(colors.bg)
                    .border_1()
                    .border_color(colors.border)
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(n)
            }))
            .child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        primary_button("about-download", "Download from GitHub")
                            .icon(Icon::empty().path(icon::DOWNLOAD))
                            .on_click(|_, _, cx| cx.open_url(RELEASES)),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child("This preview can't install it in place yet."),
                    ),
            )
            .into_any_element(),
    };
    v_flex()
        .gap(px(16.))
        .child(section_box(lt).child(head).child(licence))
        .child(
            section_box(lt)
                .child(
                    section_header("Updates", lt)
                        .children(check_button.map(|b| div().ml_auto().child(b))),
                )
                .child(div().p(px(20.)).child(body)),
        )
}
