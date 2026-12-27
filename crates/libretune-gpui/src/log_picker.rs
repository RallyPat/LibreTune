//! The "From a Log…" list AutoTune's tabs share: the project's logs, newest
//! first, and any file.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::*;
use libretune_backend::data_logging::LogFile;
use libretune_core::datalog::view::clock;

use crate::assets::icon;
use crate::look::Lt;
use crate::theme::text;

/// `trigger` opening the list of `logs` under `heading`; `on_log` gets the
/// one picked, `on_file` is for picking a file.
pub fn log_popover(
    id: &'static str,
    trigger: component::button::Button,
    logs: Rc<Vec<LogFile>>,
    heading: &'static str,
    lt: &Lt,
    on_log: impl Fn(PathBuf, &mut App) + 'static,
    on_file: impl Fn(&mut App) + 'static,
) -> Popover {
    let lt = lt.clone();
    let (on_log, on_file) = (Rc::new(on_log), Rc::new(on_file));
    Popover::new(id)
        .anchor(Anchor::TopRight)
        .trigger(trigger)
        .content(move |_, _, cx| {
            let colors = lt.colors;
            let popover = cx.entity();
            let row = |row_id: ElementId| {
                h_flex()
                    .id(row_id)
                    .h(px(32.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|r| r.bg(colors.raised))
                    .text_size(lt.text(text::CONTROL))
            };
            let list = logs.iter().enumerate().map(|(i, log): (usize, &LogFile)| {
                let (on_log, popover) = (on_log.clone(), popover.clone());
                let path = log.path.clone();
                row((id, i).into())
                    .child(div().flex_1().min_w_0().truncate().child(log.name.clone()))
                    .children(log.length.map(|d| {
                        div()
                            .font_family(text::NUM_FONT)
                            .text_color(colors.muted)
                            .child(clock(d.as_secs_f64(), false))
                    }))
                    .on_click(move |_, window, cx| {
                        on_log(path.clone(), cx);
                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                    })
            });
            let pick = {
                let (on_file, popover) = (on_file.clone(), popover.clone());
                row("log-picker-file".into())
                    .text_color(colors.muted)
                    .child(Icon::empty().path(icon::OPEN).size(px(14.)))
                    .child("Choose a File…")
                    .on_click(move |_, window, cx| {
                        on_file(cx);
                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                    })
            };
            v_flex()
                .w(px(340.))
                .max_h(px(420.))
                .p(px(6.))
                .child(
                    div()
                        .px(px(8.))
                        .py(px(6.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(if logs.is_empty() {
                            "No logs in the project's folder yet"
                        } else {
                            heading
                        }),
                )
                .child(
                    v_flex()
                        .id("log-picker-list")
                        .overflow_y_scroll()
                        .children(list),
                )
                .child(div().my(px(4.)).h(px(1.)).bg(colors.border))
                .child(pick)
        })
}

/// What is wrong with a file picked as a log, if it isn't one.
pub fn not_a_log(path: &Path) -> Option<String> {
    libretune_core::datalog::LogFormat::from_extension(path)
        .is_none()
        .then(|| {
            format!(
                "{} isn't a log LibreTune reads (.ltlog, .csv, .mlg, .msl or .log).",
                path.display()
            )
        })
}
