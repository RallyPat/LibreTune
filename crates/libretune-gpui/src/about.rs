//! Settings › About (Help › About LibreTune), at parity with main's About
//! dialog and its update section, placed in Settings as the boards draw it.
//!
//! The update check reads the newest release's feed (backend
//! `check_for_update`, core `updates`). A copy that can be replaced in place
//! gets "Install and restart" (`Workspace::install_update`); a .deb, a
//! portable .exe or a build from source gets a link to the download. A quiet
//! check runs at startup and says so in a toast when there is a newer one.

use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::*;
use libretune_backend::update_install::can_install;
use libretune_core::updates::{Release, UpdateCheck, RELEASES};

use crate::app_menus::InstallUpdate;
use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::notify::{self, Kind as Toast};
use crate::theme::text;
use crate::ui::{button, primary_button, progress, section_box, section_header, warn_note};

const REPO: &str = "https://github.com/RallyPat/LibreTune";
const DOCS: &str = "https://github.com/RallyPat/LibreTune/tree/main/docs";
const LOGO: &[u8] = include_bytes!("../app-icon/128x128@2x.png");

/// Where the update check is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Check {
    #[default]
    NotYet,
    Checking,
    Done(UpdateCheck),
    Failed(String),
}

/// How far "Install and restart" is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Install {
    #[default]
    No,
    /// How much is here, 0 to 1.
    Downloading(f32),
    /// Downloaded; asking about unburned changes, then replacing this copy.
    Restarting,
    Failed(String),
}

/// The last update check, for the whole app.
#[derive(Default)]
pub struct Updates(pub Check);

impl Global for Updates {}

/// The update being installed, for the whole app.
#[derive(Default)]
struct Installing(Install);

impl Global for Installing {}

fn state(cx: &App) -> Check {
    cx.try_global::<Updates>()
        .map(|u| u.0.clone())
        .unwrap_or_default()
}

pub fn install_state(cx: &App) -> Install {
    cx.try_global::<Installing>()
        .map(|i| i.0.clone())
        .unwrap_or_default()
}

pub fn set_install(state: Install, cx: &mut App) {
    cx.set_global(Installing(state));
    cx.refresh_windows();
}

/// The newer release the last check found.
pub fn available(cx: &App) -> Option<Release> {
    match state(cx) {
        Check::Done(UpdateCheck::Available(r)) => Some(r),
        _ => None,
    }
}

/// Check now. `quiet` (the startup check): no news unless there is a newer
/// version, then a toast on `window`.
pub fn check(backend: BackendHandle, quiet: Option<AnyWindowHandle>, cx: &mut App) {
    let installing = matches!(
        install_state(cx),
        Install::Downloading(_) | Install::Restarting
    );
    if state(cx) == Check::Checking || installing {
        return;
    }
    cx.set_global(Updates(Check::Checking));
    cx.refresh_windows();
    let current = env!("LIBRETUNE_VERSION").to_string();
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
                        env!("LIBRETUNE_VERSION"),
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
    let install = install_state(cx);
    let busy = matches!(install, Install::Downloading(_) | Install::Restarting);
    let check_button = backend.map(|b| {
        button(
            "about-check",
            if checking { "Checking…" } else { "Check now" },
        )
        .icon(Icon::empty().path(icon::REFRESH))
        .disabled(checking || busy)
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
            .children(r.notes.clone().map(|n| {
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
            .child(if can_install(&r) {
                in_place(&install, lt)
            } else {
                h_flex()
                    .gap(px(10.))
                    .child(
                        primary_button("about-download", "Download from GitHub")
                            .icon(Icon::empty().path(icon::DOWNLOAD))
                            .on_click(|_, _, cx| cx.open_url(RELEASES)),
                    )
                    .into_any_element()
            })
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

/// The newer version's buttons where it can be installed in place.
fn in_place(install: &Install, lt: &Lt) -> AnyElement {
    let colors = lt.colors;
    let said = |s: String| {
        div()
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(s)
    };
    let buttons = |label: &'static str| {
        h_flex()
            .gap(px(10.))
            .child(
                primary_button("about-install", label)
                    .icon(Icon::empty().path(icon::DOWNLOAD))
                    .on_click(|_, _, cx| cx.dispatch_action(&InstallUpdate)),
            )
            .child(
                button("about-release", "See it on GitHub")
                    .icon(Icon::empty().path(icon::EXTERNAL))
                    .on_click(|_, _, cx| cx.open_url(RELEASES)),
            )
    };
    match install {
        Install::No => buttons("Install and restart").into_any_element(),
        Install::Downloading(f) => v_flex()
            .gap(px(8.))
            .child(said(format!("Downloading… {:.0}%", f * 100.)))
            .child(progress(*f, true, lt))
            .into_any_element(),
        Install::Restarting => {
            said("Downloaded. LibreTune restarts to finish.".into()).into_any_element()
        }
        Install::Failed(e) => v_flex()
            .gap(px(10.))
            .child(warn_note(e.clone(), lt))
            .child(buttons("Try again"))
            .into_any_element(),
    }
}
