//! Managing dashboard files: the name prompt for New, Duplicate and Rename,
//! and what the dashboards list looks like in the header's menu.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{v_flex, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::dash_layout::DashFileInfo;

use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, primary_button};

/// What a name prompt does with the name.
type OnName = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Ask for a name in a small dialog; `on_ok` gets it trimmed, never empty.
pub fn ask_name(
    title: &str,
    initial: &str,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()));
    input.update(cx, |input, cx| {
        input.select_all(window, cx);
        input.focus(window, cx);
    });
    let on_ok: OnName = Rc::new(on_ok);
    let submit = {
        let (input, on_ok) = (input.clone(), on_ok.clone());
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let name = input.read(cx).value().trim().to_string();
            if name.is_empty() {
                return;
            }
            window.close_dialog(cx);
            on_ok(name, window, cx);
        })
    };
    {
        let submit = submit.clone();
        window
            .subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    submit(window, cx);
                }
            })
            .detach();
    }
    let lt = Lt::get(cx).clone();
    let title = title.to_string();
    window.open_dialog(cx, move |dialog, _, _| {
        let submit = submit.clone();
        dialog
            .w(px(420.))
            .title(title.clone())
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(lt.text(text::LABEL))
                            .text_color(lt.colors.muted)
                            .child("Name"),
                    )
                    .child(Input::new(&input)),
            )
            .footer(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("dash-name-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button("dash-name-ok", ok)
                            .on_click(move |_, window, cx| submit(window, cx)),
                    ),
            )
    });
}

/// The dashboards in the header's menu: LibreTune's own first, then TS
/// files, each group by name.
pub fn groups(list: &[DashFileInfo]) -> Vec<(&'static str, Vec<&DashFileInfo>)> {
    let mut own: Vec<&DashFileInfo> = list.iter().filter(|d| d.category == "LibreTune").collect();
    let mut ts: Vec<&DashFileInfo> = list.iter().filter(|d| d.category != "LibreTune").collect();
    let by_name =
        |a: &&DashFileInfo, b: &&DashFileInfo| a.name.to_lowercase().cmp(&b.name.to_lowercase());
    own.sort_by(by_name);
    ts.sort_by(by_name);
    [("LibreTune", own), ("Imported from TS", ts)]
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::groups;
    use libretune_backend::dash_layout::DashFileInfo;

    fn info(name: &str, category: &str) -> DashFileInfo {
        DashFileInfo {
            name: name.into(),
            path: format!("/d/{name}"),
            category: category.into(),
        }
    }

    #[test]
    fn own_dashboards_come_first_by_name() {
        let list = vec![
            info("z.dash", "Legacy (TunerStudio)"),
            info("Tuning.ltdash.xml", "LibreTune"),
            info("one.gauge", "Legacy Gauges"),
            info("basic.ltdash.xml", "LibreTune"),
        ];
        let g = groups(&list);
        let names: Vec<Vec<&str>> = g
            .iter()
            .map(|(_, l)| l.iter().map(|d| d.name.as_str()).collect())
            .collect();
        assert_eq!(g[0].0, "LibreTune");
        assert_eq!(
            names,
            [
                vec!["basic.ltdash.xml", "Tuning.ltdash.xml"],
                vec!["one.gauge", "z.dash"]
            ]
        );
        assert!(groups(&list[..1]).iter().all(|(n, _)| *n != "LibreTune"));
    }
}
