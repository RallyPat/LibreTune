//! What a new tab shows (⌘T, or + in the tab strip): a search across
//! everything that opens in a tab, and what was opened lately. Picking one
//! opens it in place of the new tab.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;

use std::ops::Range;

use libretune_core::fuzzy;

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
    /// The title's letters the search matched, to highlight.
    pub marks: Vec<Range<usize>>,
    /// Where it is (the sidebar's groups), or what it is.
    pub detail: String,
    pub pick: Pick,
}

/// The rows for `query`. With none: what was opened lately (`recent`,
/// newest first). Otherwise a fuzzy search, best first: the sidebar's rows,
/// tools and Settings by name (their letters in order, see
/// `libretune_core::fuzzy`), or by their group and name ("fuel ve"), or by
/// their INI name; after those, rows found by something inside them.
/// A Tools menu tool as the search knows it: its id and menu label, the
/// tab it opens (and other names it goes by, for the search), and its
/// icon.
#[derive(Clone, Copy, Debug)]
pub struct ToolRow {
    pub id: &'static str,
    pub label: &'static str,
    pub tab: Option<&'static str>,
    pub also: &'static str,
    pub icon: &'static str,
}

pub fn rows(
    nodes: &[Node],
    index: &std::collections::HashMap<String, Vec<String>>,
    recent: &[(Content, String, SharedString)],
    tools: &[ToolRow],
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
                marks: Vec::new(),
                detail: "Opened lately".into(),
                pick: Pick::Again(content.clone(), title.clone()),
            })
            .collect();
    }
    // (score, row): named matches, ranked.
    let mut named: Vec<(i32, Row)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (path, node) in menu_tree::rows_with_paths(nodes) {
        if !node.enabled || node.kind == Kind::Group {
            continue;
        }
        let detail = path.join(" › ");
        if let Some((score, marks)) = rank(query, &node.label, &detail, Some(&node.target)) {
            // An INI help topic (or a dialog in the INI's Help menu) is
            // seldom what's wanted: after the rest.
            let help = node.kind == Kind::Help
                || path.first().is_some_and(|g| g.eq_ignore_ascii_case("help"));
            let score = if help { score - 40 } else { score };
            seen.insert(node.id.clone());
            named.push((
                score,
                Row {
                    icon: icon_for(node),
                    title: node.label.clone(),
                    marks,
                    detail,
                    pick: Pick::Node(node.id.clone()),
                },
            ));
        }
    }
    for t in tools {
        let title = t.label.trim_end_matches('…');
        // Found by the tab it opens and its other names too.
        let names = format!("{} {}", t.tab.unwrap_or(""), t.also);
        let names = Some(names.trim()).filter(|n| !n.is_empty());
        if let Some((score, marks)) = rank(query, title, "Tools", names) {
            let detail = match t.tab {
                Some(tab) if !tab.eq_ignore_ascii_case(title) => {
                    format!("Tools · opens the {tab} tab")
                }
                _ => "Tools".to_string(),
            };
            named.push((
                score,
                Row {
                    icon: t.icon.into(),
                    title: title.to_string(),
                    marks,
                    detail,
                    pick: Pick::Tool(t.id),
                },
            ));
        }
    }
    // The dashboard closes like any tab: it can be found again here.
    if let Some((score, marks)) = rank(query, "Dashboard", "", None) {
        named.push((
            score,
            Row {
                icon: icon::DASHBOARD.into(),
                title: "Dashboard".into(),
                marks,
                detail: "Gauges".into(),
                pick: Pick::Again(Content::Dashboard, "Dashboard".into()),
            },
        ));
    }
    if let Some((score, marks)) = rank(query, "Settings", "", None) {
        named.push((
            score,
            Row {
                icon: icon::GENERAL.into(),
                title: "Settings".into(),
                marks,
                detail: "The app's and the project's".into(),
                pick: Pick::Settings,
            },
        ));
    }
    // Best first; equal scores keep the sidebar's order.
    named.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let mut out: Vec<Row> = named.into_iter().map(|(_, row)| row).collect();
    // Then rows with the query in a field, axis or panel inside them.
    let found = menu_tree::search(nodes, query, index);
    for (path, node) in menu_tree::rows_with_paths(&found.nodes) {
        let Some(term) = found.inside.get(&node.id) else {
            continue;
        };
        if !node.enabled || seen.contains(&node.id) {
            continue;
        }
        out.push(Row {
            icon: icon_for(node),
            title: node.label.clone(),
            marks: Vec::new(),
            detail: format!("{} · has “{term}”", path.join(" › ")),
            pick: Pick::Node(node.id.clone()),
        });
    }
    out.truncate(MAX_ROWS);
    out
}

/// How well `query` finds `title`: by the title alone, else by its group
/// and title together ("fuel ve"), else by its INI name, each worth less.
/// The marks are the title's matched letters.
fn rank(
    query: &str,
    title: &str,
    group: &str,
    ini_name: Option<&str>,
) -> Option<(i32, Vec<Range<usize>>)> {
    // Shorter titles first among equals, as a file finder does.
    let short = |score: i32| score - title.chars().count() as i32 / 4;
    if let Some(m) = fuzzy::find(query, title) {
        return Some((short(m.score), m.ranges));
    }
    if !group.is_empty() {
        let joined = format!("{group} {title}");
        let offset = group.len() + 1;
        if let Some(m) = fuzzy::find(query, &joined) {
            let marks = m
                .ranges
                .into_iter()
                .filter(|r| r.start >= offset)
                .map(|r| r.start - offset..r.end - offset)
                .collect();
            return Some((short(m.score) - 20, marks));
        }
    }
    let m = fuzzy::find(query, ini_name?)?;
    Some((short(m.score) - 40, Vec::new()))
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
                row.marks,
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
    use super::{icon, menu_tree, rows, Content, Node, Pick, SharedString, ToolRow};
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
    fn a_query_finds_rows_fuzzily_best_first_then_inside_matches() {
        let index = HashMap::from([("afrTable1Tbl".to_string(), vec!["Lambda".to_string()])]);
        let tool = |id, label, tab, also| ToolRow {
            id,
            label,
            tab,
            also,
            icon: icon::TOOL,
        };
        let tools = [
            tool("datalog", "Data Log…", None, ""),
            tool("tooth_logger", "Tooth Logger", Some("Trigger"), ""),
            tool(
                "output_channels",
                "Data Link",
                Some("Data link"),
                "Output Channel Status",
            ),
        ];
        let titles = |q: &str| -> Vec<String> {
            rows(&tree(), &index, &[], &tools, q, icon_for)
                .into_iter()
                .map(|r| r.title)
                .collect()
        };
        // Letters in order, not together.
        assert_eq!(titles("vetb"), ["VE Table"]);
        assert_eq!(titles("aft")[0], "AFR Table");
        // By group and name.
        let by_group = rows(&tree(), &index, &[], &tools, "fuel ve", icon_for);
        assert_eq!(by_group[0].title, "VE Table");
        assert_eq!(by_group[0].marks, vec![0..2]);
        // By INI name.
        assert_eq!(titles("afrtable1"), ["AFR Table"]);
        // Inside: after the named ones, saying what matched.
        let inside = rows(&tree(), &index, &[], &tools, "lambda", icon_for);
        assert_eq!(inside[0].title, "AFR Table");
        assert_eq!(inside[0].detail, "Fuel · has “Lambda”");
        // Tools and Settings, by name, by the tab a tool opens, and by a
        // tool's other names.
        assert_eq!(titles("toothl"), ["Tooth Logger"]);
        assert_eq!(titles("trigger"), ["Tooth Logger"]);
        assert_eq!(titles("data link"), ["Data Link"]);
        assert_eq!(titles("output channel"), ["Data Link"]);
        let tooth = rows(&tree(), &index, &[], &tools, "toothl", icon_for);
        assert_eq!(tooth[0].detail, "Tools · opens the Trigger tab");
        let settings = rows(&tree(), &index, &[], &tools, "sett", icon_for);
        assert_eq!(settings[0].pick, Pick::Settings);
        let dash = rows(&tree(), &index, &[], &tools, "dash", icon_for);
        assert_eq!(
            dash[0].pick,
            Pick::Again(Content::Dashboard, "Dashboard".into())
        );
        // The matched letters are marked.
        let marked = rows(&tree(), &index, &[], &tools, "vetab", icon_for);
        assert_eq!(marked[0].marks, [0..2, 3..6]);
    }
}
