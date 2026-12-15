//! What a new tab shows (⌘T, or + in the tab strip): a search across
//! everything that opens in a tab, and what was opened lately. Picking one
//! opens it in place of the new tab.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::icon;
use crate::look::Lt;
use crate::menu_tree::{self, Kind, Node};
use crate::tabs::Content;
use crate::theme::text;
use crate::ui::{list_row, page_heading, search_field};
use crate::workspace::Workspace;

/// The most rows shown for a search.
const MAX_ROWS: usize = 40;

/// What a row opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// A sidebar row, by its id in the tree.
    Node(String),
    /// A Tools menu tool, by its id.
    Tool(&'static str),
    Settings,
    /// Something opened earlier, as it was.
    Again(Content, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub icon: SharedString,
    pub title: String,
    /// Where it is (the sidebar's groups), or what it is.
    pub detail: String,
    pub pick: Pick,
}

/// The rows for `query`. With none: what was opened lately (`recent`,
/// newest first). Otherwise the sidebar's rows whose name matches, then
/// those matching by something inside them, then tools and Settings.
pub fn rows(
    nodes: &[Node],
    index: &std::collections::HashMap<String, Vec<String>>,
    recent: &[(Content, String, SharedString)],
    tools: &[(&'static str, &'static str)],
    query: &str,
    icon_for: impl Fn(&Node) -> SharedString,
) -> Vec<Row> {
    let query = query.trim();
    if query.is_empty() {
        return recent
            .iter()
            .map(|(content, title, icon)| Row {
                icon: icon.clone(),
                title: title.clone(),
                detail: "Opened lately".into(),
                pick: Pick::Again(content.clone(), title.clone()),
            })
            .collect();
    }
    let found = menu_tree::search(nodes, query, index);
    let mut matched = menu_tree::rows_with_paths(&found.nodes);
    // Named rows first; the sort keeps the sidebar's order within each.
    matched.sort_by_key(|(_, node)| found.inside.contains_key(&node.id));
    let mut out: Vec<Row> = matched
        .into_iter()
        .filter(|(_, node)| node.enabled && node.kind != Kind::Group)
        .map(|(path, node)| {
            let mut detail = path.join(" › ");
            if let Some(term) = found.inside.get(&node.id) {
                detail = format!("{detail} · has “{term}”");
            }
            Row {
                icon: icon_for(node),
                title: node.label.clone(),
                detail,
                pick: Pick::Node(node.id.clone()),
            }
        })
        .collect();
    let lower = query.to_lowercase();
    out.extend(
        tools
            .iter()
            .filter(|(_, label)| label.to_lowercase().contains(&lower))
            .map(|(id, label)| Row {
                icon: icon::TOOL.into(),
                title: label.trim_end_matches('…').to_string(),
                detail: "Tools".into(),
                pick: Pick::Tool(id),
            }),
    );
    if "settings".contains(&lower) || lower.contains("setting") {
        out.push(Row {
            icon: icon::GENERAL.into(),
            title: "Settings".into(),
            detail: "The app's and the project's".into(),
            pick: Pick::Settings,
        });
    }
    out.truncate(MAX_ROWS);
    out
}

pub struct NewTabView {
    workspace: WeakEntity<Workspace>,
    search: Entity<InputState>,
    /// The row Enter opens.
    selected: usize,
}

impl NewTabView {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a table, dialog or tool"));
        cx.subscribe(
            &search,
            |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.open_selected(cx),
                _ => {}
            },
        )
        .detach();
        Self {
            workspace,
            search,
            selected: 0,
        }
    }

    /// Into the search, cleared: each new tab starts empty.
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    }

    /// Debug builds: start with `query` in the search, for screenshots.
    #[cfg(debug_assertions)]
    pub fn debug_search(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(query.to_string(), window, cx));
        cx.notify();
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        let query = self.search.read(cx).value().to_string();
        self.workspace
            .upgrade()
            .map(|w| w.read(cx).new_tab_rows(&query))
            .unwrap_or_default()
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.rows(cx).into_iter().nth(self.selected) else {
            return;
        };
        self.open(row.pick, cx);
    }

    fn open(&mut self, pick: Pick, cx: &mut Context<Self>) {
        let _ = self
            .workspace
            .update(cx, |w, cx| w.open_from_new_tab(pick, cx));
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.rows(cx).len();
        if count == 0 {
            return;
        }
        self.selected = if down {
            (self.selected + 1).min(count - 1)
        } else {
            self.selected.saturating_sub(1)
        };
        cx.notify();
    }
}

impl Render for NewTabView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let rows = self.rows(cx);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let caption = if searching {
            match rows.len() {
                0 => "Nothing matches".to_string(),
                1 => "1 result".to_string(),
                n => format!("{n} results"),
            }
        } else if rows.is_empty() {
            "Nothing opened yet in this project".to_string()
        } else {
            "Opened lately".to_string()
        };
        let list = rows.into_iter().enumerate().map(|(i, row)| {
            let pick = row.pick.clone();
            let detail = if searching { row.detail } else { String::new() };
            list_row(
                ("new-tab-row", i),
                row.icon,
                row.title,
                detail,
                i == selected,
                &lt,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open(pick.clone(), cx)))
        });
        div()
            .id("new-tab")
            .size_full()
            .bg(lt.colors.bg)
            // Arrows move through the results while typing.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "down" => this.step(true, cx),
                    "up" => this.step(false, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(640.))
                    .mx_auto()
                    .px(px(20.))
                    .pt(px(48.))
                    .pb(px(24.))
                    .gap(px(14.))
                    .child(page_heading(
                        "New Tab",
                        "Open a table, dialog or tool here.",
                        &lt,
                    ))
                    .child(search_field(&self.search, &lt))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.muted)
                            .child(caption),
                    )
                    .child(v_flex().gap(px(2.)).children(list)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_tree, rows, Content, Node, Pick, SharedString};
    use libretune_core::ini::{Menu, MenuItem};
    use std::collections::{HashMap, HashSet};

    fn tree() -> Vec<Node> {
        let table = |label: &str, target: &str| MenuItem::Table {
            label: label.into(),
            target: target.into(),
            visibility_condition: None,
            enabled_condition: None,
            visible: true,
            enabled: true,
        };
        menu_tree::build(
            &[Menu {
                name: "fuel".into(),
                title: "Fuel".into(),
                items: vec![
                    table("VE Table", "veTable1Tbl"),
                    table("AFR Table", "afrTable1Tbl"),
                ],
            }],
            &HashSet::new(),
        )
    }

    fn icon_for(_: &Node) -> SharedString {
        "icons/table.svg".into()
    }

    #[test]
    fn with_no_query_it_is_what_was_opened_lately() {
        let recent = vec![(Content::Dashboard, "Dashboard".to_string(), "i".into())];
        let rows = rows(&tree(), &HashMap::new(), &recent, &[], "  ", icon_for);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].pick,
            Pick::Again(Content::Dashboard, "Dashboard".into())
        );
    }

    #[test]
    fn a_query_finds_rows_by_name_or_inside_then_tools_and_settings() {
        let index = HashMap::from([("afrTable1Tbl".to_string(), vec!["Lambda".to_string()])]);
        let tools = [("datalog", "Data Log…"), ("tooth_logger", "Tooth Logger")];
        let by_name = rows(&tree(), &index, &[], &tools, "ve", icon_for);
        assert_eq!(by_name[0].title, "VE Table");
        assert_eq!(by_name[0].detail, "Fuel");
        let inside = rows(&tree(), &index, &[], &tools, "lambda", icon_for);
        assert_eq!(inside[0].title, "AFR Table");
        assert_eq!(inside[0].detail, "Fuel · has “Lambda”");
        // A row named for the query comes before one that only has it inside.
        let index = HashMap::from([("veTable1Tbl".to_string(), vec!["AFR target".to_string()])]);
        let ranked = rows(&tree(), &index, &[], &[], "afr", icon_for);
        assert_eq!(
            ranked.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["AFR Table", "VE Table"]
        );
        let tool = rows(&tree(), &index, &[], &tools, "log", icon_for);
        assert_eq!(
            tool.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["Data Log", "Tooth Logger"]
        );
        let settings = rows(&tree(), &index, &[], &tools, "Sett", icon_for);
        assert_eq!(settings.last().map(|r| &r.pick), Some(&Pick::Settings));
    }
}
