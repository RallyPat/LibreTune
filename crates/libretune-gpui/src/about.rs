//! Settings › About (Help › About LibreTune), at parity with main's About
//! dialog and its update section, placed in Settings as the boards draw it.
//!
//! The update check reads the newest release's feed (backend
//! `check_for_update`, core `updates`). A copy that can be replaced in place
//! gets "Update and restart" (`Workspace::install_update`); a .deb or a build
//! from source gets a link to the download.
//!
//! A quiet check runs at startup. A newer version is offered in a bar under
//! the title bar ([`banner`]), which stays until it is answered; after Later,
//! the status bar keeps a reminder ([`put_off`]). With "Install updates
//! automatically" on (off to begin with) the file is fetched in the
//! background, the bar says so, and quitting installs it.

use std::sync::Arc;

use gpui_kit::component::text::TextView;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::update_install::{can_install, installed, ReadyUpdate};
use libretune_core::updates::{Release, UpdateCheck};

use crate::app_menus::{InstallUpdate, LaterUpdate};
use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, primary_button, progress, section_box, section_header, segmented, setting_row,
    warn_note,
};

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

/// How far installing is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Install {
    #[default]
    No,
    Downloading {
        /// How much is here, 0 to 1.
        done: f32,
        /// By itself ("Install updates automatically"), not asked for.
        background: bool,
    },
    /// Downloaded in the background; waits for a restart or for quitting.
    Ready,
    /// Asking about unburned changes, then replacing this copy.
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

/// The update that is [`Install::Ready`].
#[derive(Default)]
struct Staged(Option<Arc<ReadyUpdate>>);

impl Global for Staged {}

/// Settings › "Install updates automatically".
#[derive(Default)]
pub struct Auto(pub bool);

impl Global for Auto {}

/// The version answered with Later. Not saved: the next start asks again.
#[derive(Default)]
struct PutOff(Option<String>);

impl Global for PutOff {}

pub fn auto(cx: &App) -> bool {
    cx.try_global::<Auto>().is_some_and(|a| a.0)
}

/// Read the setting at start.
pub fn load_auto(backend: &BackendHandle, cx: &mut App) {
    let read = backend.run(|b| async move { b.load_settings().auto_update });
    cx.spawn(async move |cx| {
        if let Ok(on) = read.await {
            cx.update(|cx| cx.set_global(Auto(on)));
        }
    })
    .detach();
}

pub fn staged(cx: &App) -> Option<Arc<ReadyUpdate>> {
    cx.try_global::<Staged>().and_then(|s| s.0.clone())
}

/// Downloaded in the background: keep it for a restart or for quitting.
pub fn stage(update: Arc<ReadyUpdate>, cx: &mut App) {
    cx.set_global(Staged(Some(update)));
    set_install(Install::Ready, cx);
}

/// Back to where the update can be asked for again.
pub fn stand_by(cx: &mut App) {
    let state = staged(cx).map_or(Install::No, |_| Install::Ready);
    set_install(state, cx);
}

pub fn later(cx: &mut App) {
    let version = available(cx).map(|r| r.version);
    cx.set_global(PutOff(version));
    cx.refresh_windows();
}

/// Bring the bar back (the status bar's reminder).
pub fn ask_again(cx: &mut App) {
    cx.set_global(PutOff(None));
    cx.refresh_windows();
}

/// What the bar under the title bar says.
#[derive(Debug, Clone, PartialEq)]
enum Prompt {
    /// `here`: this copy can update itself.
    Offer {
        here: bool,
    },
    Downloading(f32),
    /// `on_quit`: quitting installs it.
    Ready {
        on_quit: bool,
    },
    Restarting,
    Failed(String),
}

/// The bar's prompt for a newer version, or `None`: put off, or still being
/// fetched by itself.
fn prompt(install: Install, put_off: bool, here: bool, on_quit: bool) -> Option<Prompt> {
    if put_off {
        return None;
    }
    Some(match install {
        Install::No => Prompt::Offer { here },
        Install::Downloading {
            background: true, ..
        } => return None,
        Install::Downloading { done, .. } => Prompt::Downloading(done),
        Install::Ready => Prompt::Ready { on_quit },
        Install::Restarting => Prompt::Restarting,
        Install::Failed(e) => Prompt::Failed(e),
    })
}

fn is_put_off(release: &Release, cx: &App) -> bool {
    cx.try_global::<PutOff>()
        .is_some_and(|p| p.0.as_ref() == Some(&release.version))
}

/// The newer version answered with Later, for the status bar's reminder.
pub fn put_off(cx: &App) -> Option<Release> {
    available(cx).filter(|r| is_put_off(r, cx))
}

/// The bar under the title bar while a newer version waits for an answer.
/// Nothing but the user closes it.
pub fn banner(lt: &Lt, cx: &App) -> Option<AnyElement> {
    let release = available(cx)?;
    let quiet = staged(cx).is_some_and(|s| s.installs_quietly());
    let prompt = prompt(
        install_state(cx),
        is_put_off(&release, cx),
        can_install(&release),
        auto(cx) && quiet,
    )?;
    let colors = lt.colors;
    let title = release.title();
    let said = match &prompt {
        Prompt::Offer { .. } => format!(
            "{title} is available. You have {}.",
            env!("LIBRETUNE_VERSION")
        ),
        Prompt::Downloading(f) => format!("Downloading the update… {:.0}%", f * 100.),
        Prompt::Ready { on_quit: true } => {
            format!("{title} is downloaded. It installs when you quit.")
        }
        Prompt::Ready { on_quit: false } => {
            format!("{title} is downloaded. Restart to install it.")
        }
        Prompt::Restarting => "LibreTune restarts to finish the update.".into(),
        Prompt::Failed(e) => format!("The update didn't work. {e}"),
    };
    let page = release.page();
    let main = |label: &'static str, path: &'static str| {
        primary_button("update-now", label)
            .icon(Icon::empty().path(path))
            .on_click(|_, _, cx| cx.dispatch_action(&InstallUpdate))
    };
    let act = match &prompt {
        Prompt::Offer { here: true } => Some(main("Update and restart", icon::DOWNLOAD)),
        Prompt::Offer { here: false } => Some(
            primary_button("update-get", "Download")
                .icon(Icon::empty().path(icon::EXTERNAL))
                .on_click(move |_, _, cx| cx.open_url(page)),
        ),
        Prompt::Ready { .. } => Some(main("Restart now", icon::REFRESH)),
        Prompt::Failed(_) => Some(main("Try again", icon::REFRESH)),
        Prompt::Downloading(_) | Prompt::Restarting => None,
    };
    let failed = matches!(prompt, Prompt::Failed(_));
    Some(
        h_flex()
            .id("update-banner")
            .flex_shrink_0()
            .w_full()
            .flex_wrap()
            .gap(px(10.))
            .px(px(16.))
            .py(px(8.))
            // The same with and without buttons.
            .min_h(px(43.))
            .bg(if failed {
                colors.warn_tint
            } else {
                colors.accent_tint
            })
            .border_b_1()
            .border_color(colors.border)
            .text_size(lt.text(text::CONTROL))
            .child(
                Icon::empty()
                    .path(icon::DOWNLOAD)
                    .size(px(16.))
                    .text_color(if failed { colors.warn } else { colors.accent }),
            )
            .child(div().flex_1().min_w(px(220.)).child(said))
            .when_some(
                match prompt {
                    Prompt::Downloading(f) => Some(f),
                    _ => None,
                },
                |bar, f| bar.child(div().w(px(220.)).child(progress(f, true, lt))),
            )
            .when_some(act, |bar, act| {
                bar.child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            button("update-news", "What's new")
                                .icon(Icon::empty().path(icon::INFO))
                                .on_click(|_, _, cx| cx.dispatch_action(&crate::app_menus::About)),
                        )
                        .child(
                            button("update-later", "Later")
                                .icon(Icon::empty().path(icon::DELAY_TEST))
                                .on_click(|_, _, cx| cx.dispatch_action(&LaterUpdate)),
                        )
                        .child(act),
                )
            })
            .into_any_element(),
    )
}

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

/// Check now. A newer version shows in the bar ([`banner`]); anything else
/// only here on the page.
pub fn check(backend: BackendHandle, cx: &mut App) {
    let installing = matches!(
        install_state(cx),
        Install::Downloading { .. } | Install::Restarting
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
            // An even newer one than the one waiting: that one is dropped.
            if let Check::Done(UpdateCheck::Available(r)) = &found {
                if staged(cx).is_some_and(|s| s.version() != r.version) {
                    cx.set_global(Staged(None));
                    set_install(Install::No, cx);
                }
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
    let busy = matches!(install, Install::Downloading { .. } | Install::Restarting);
    let check_button = backend.clone().map(|b| {
        button(
            "about-check",
            if checking { "Checking…" } else { "Check now" },
        )
        .icon(Icon::empty().path(icon::REFRESH))
        .disabled(checking || busy)
        .on_click(move |_, _, cx| check(b.clone(), cx))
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
                    .child(format!("{} is available", r.title())),
            )
            .children(r.notes.clone().map(|n| {
                div()
                    .id("about-notes")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .p(px(12.))
                    .rounded(px(6.))
                    .bg(colors.bg)
                    .border_1()
                    .border_color(colors.border)
                    .child(
                        TextView::markdown("about-notes-text", n)
                            .selectable(true)
                            .text_size(lt.text(text::CONTROL)),
                    )
            }))
            .child(if can_install(&r) {
                in_place(&install, r.page(), auto(cx), lt)
            } else {
                h_flex()
                    .gap(px(10.))
                    .child(
                        primary_button("about-download", "Download from GitHub")
                            .icon(Icon::empty().path(icon::DOWNLOAD))
                            .on_click(move |_, _, cx| cx.open_url(r.page())),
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
                .child(div().p(px(20.)).child(body))
                .child(
                    div()
                        .px(px(20.))
                        .pt(px(6.))
                        // The row's own line falls on the box's edge.
                        .mb(px(-1.))
                        .border_t_1()
                        .border_color(colors.border)
                        .child(setting_row(
                            lt,
                            AUTO_TITLE,
                            AUTO_HINT,
                            auto_control(backend, lt, cx),
                            None,
                        )),
                ),
        )
}

pub const AUTO_TITLE: &str = "Install updates automatically";
pub const AUTO_HINT: &str = "Fetches a new version in the background and installs it when you \
                             quit. Off only offers it. Either way you are told.";

/// The setting's Off / On, here and in the settings search.
pub fn auto_control(backend: Option<BackendHandle>, lt: &Lt, cx: &App) -> AnyElement {
    if installed().is_none() {
        return div()
            .text_size(lt.text(text::SMALL))
            .text_color(lt.colors.muted)
            .child("Not for this copy: it is updated by downloading.")
            .into_any_element();
    }
    segmented(
        "auto-update",
        vec![("Off", false), ("On", true)],
        auto(cx),
        lt,
        move |on, cx| {
            cx.set_global(Auto(on));
            cx.refresh_windows();
            if let Some(b) = &backend {
                let saved = b.run(move |b| async move {
                    b.update_setting("auto_update".into(), on.to_string()).await
                });
                cx.spawn(async move |_| {
                    let _ = saved.await;
                })
                .detach();
            }
        },
    )
    .into_any_element()
}

/// The newer version's buttons where it can be installed in place.
fn in_place(install: &Install, page: &'static str, auto: bool, lt: &Lt) -> AnyElement {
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
                    .on_click(move |_, _, cx| cx.open_url(page)),
            )
    };
    match install {
        Install::No => buttons("Update and restart").into_any_element(),
        Install::Downloading { done, .. } => v_flex()
            .gap(px(8.))
            .child(said(format!("Downloading… {:.0}%", done * 100.)))
            .child(progress(*done, true, lt))
            .into_any_element(),
        Install::Ready => v_flex()
            .gap(px(10.))
            .child(said(
                if auto {
                    "Downloaded. It installs when you quit, or now:"
                } else {
                    "Downloaded, ready to install."
                }
                .into(),
            ))
            .child(buttons("Restart now"))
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

#[cfg(test)]
mod tests {
    use super::{prompt, Install, Prompt};

    #[test]
    fn a_newer_version_is_asked_about_until_it_is_answered() {
        let ask = |install, put_off| prompt(install, put_off, true, true);
        assert_eq!(ask(Install::No, false), Some(Prompt::Offer { here: true }));
        assert_eq!(ask(Install::No, true), None);
        let getting = |background| Install::Downloading {
            done: 0.5,
            background,
        };
        assert_eq!(ask(getting(false), false), Some(Prompt::Downloading(0.5)));
        // Fetched by itself: asked about once it is here.
        assert_eq!(ask(getting(true), false), None);
        assert_eq!(
            ask(Install::Ready, false),
            Some(Prompt::Ready { on_quit: true })
        );
        assert_eq!(
            ask(Install::Failed("No network".into()), false),
            Some(Prompt::Failed("No network".into()))
        );
    }
}
