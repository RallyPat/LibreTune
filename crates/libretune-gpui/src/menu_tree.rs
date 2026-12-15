//! The sidebar tree, built from the INI's `[Menu]` section.
//!
//! The INI's menus live only here (not in the menu bar): each top-level INI
//! menu becomes a group, its entries the rows under it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use libretune_core::ini::{Menu, MenuItem};

/// What a row opens; decides its icon and the tab it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// A top-level INI menu or a submenu: a folder.
    Group,
    Dialog,
    Table,
    Curve,
    /// A built-in feature (`std_realtime`, `std_ms3Rtc`, ...).
    Builtin,
    Help,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Unique in the tree and stable while the INI is unchanged.
    pub id: String,
    pub label: String,
    pub kind: Kind,
    /// The INI name it opens (empty for groups).
    pub target: String,
    /// Greyed out (the INI's enable condition is false).
    pub enabled: bool,
    pub children: Vec<Node>,
}

/// The tree for `menus`. Hidden entries (visibility condition false) and
/// separators are left out; groups left empty are dropped. `curves` names the
/// INI's curves, which the parser files under the same kind as tables.
pub fn build(menus: &[Menu], curves: &HashSet<String>) -> Vec<Node> {
    menus
        .iter()
        .enumerate()
        .filter_map(|(i, menu)| {
            let id = format!("m{i}");
            let children = items(&menu.items, &id, curves);
            let label = if menu.title.trim().is_empty() {
                &menu.name
            } else {
                &menu.title
            };
            (!children.is_empty()).then(|| Node {
                label: clean_label(label),
                kind: Kind::Group,
                target: String::new(),
                enabled: true,
                children,
                id,
            })
        })
        .collect()
}

fn items(list: &[MenuItem], parent: &str, curves: &HashSet<String>) -> Vec<Node> {
    list.iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let id = format!("{parent}/{i}");
            let (label, target, kind, visible, enabled, children) = match item {
                MenuItem::Separator => return None,
                MenuItem::SubMenu {
                    label,
                    items: sub,
                    visible,
                    enabled,
                    ..
                } => {
                    let children = items(sub, &id, curves);
                    if children.is_empty() {
                        return None;
                    }
                    (label, "", Kind::Group, *visible, *enabled, children)
                }
                MenuItem::Dialog {
                    label,
                    target,
                    visible,
                    enabled,
                    ..
                } => (
                    label,
                    target.as_str(),
                    Kind::Dialog,
                    *visible,
                    *enabled,
                    Vec::new(),
                ),
                MenuItem::Table {
                    label,
                    target,
                    visible,
                    enabled,
                    ..
                } => {
                    let kind = if curves.contains(target) {
                        Kind::Curve
                    } else {
                        Kind::Table
                    };
                    (label, target.as_str(), kind, *visible, *enabled, Vec::new())
                }
                MenuItem::Std {
                    label,
                    target,
                    visible,
                    enabled,
                    ..
                } => (
                    label,
                    target.as_str(),
                    Kind::Builtin,
                    *visible,
                    *enabled,
                    Vec::new(),
                ),
                MenuItem::Help {
                    label,
                    target,
                    visible,
                    enabled,
                    ..
                } => (
                    label,
                    target.as_str(),
                    Kind::Help,
                    *visible,
                    *enabled,
                    Vec::new(),
                ),
            };
            if !visible {
                return None;
            }
            let label = clean_label(label);
            Some(Node {
                label: if label.is_empty() {
                    target.to_string()
                } else {
                    label
                },
                kind,
                target: target.to_string(),
                enabled,
                children,
                id,
            })
        })
        .collect()
}

/// An INI label without its access-key marker (`&Fuel` → `Fuel`; `&&` is a
/// literal `&`) and surrounding whitespace.
pub fn clean_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Every row that opens something, depth first, for lookups by id.
pub fn find<'a>(nodes: &'a [Node], id: &str) -> Option<&'a Node> {
    nodes.iter().find_map(|n| {
        if n.id == id {
            Some(n)
        } else {
            find(&n.children, id)
        }
    })
}

/// The rows the sidebar shows, in order, when the folders in `open` are
/// open: what opening or closing folders adds or removes (for animating
/// just those rows).
pub fn visible_rows(nodes: &[Node], open: &std::collections::BTreeSet<String>) -> Vec<String> {
    fn walk(nodes: &[Node], open: &std::collections::BTreeSet<String>, out: &mut Vec<String>) {
        for n in nodes {
            out.push(n.id.clone());
            if n.kind == Kind::Group && open.contains(&n.id) {
                walk(&n.children, open, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, open, &mut out);
    out
}

/// The ids of every folder (group) in the tree.
pub fn folder_ids(nodes: &[Node]) -> std::collections::BTreeSet<String> {
    fn walk(nodes: &[Node], out: &mut std::collections::BTreeSet<String>) {
        for n in nodes.iter().filter(|n| n.kind == Kind::Group) {
            out.insert(n.id.clone());
            walk(&n.children, out);
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(nodes, &mut out);
    out
}

/// The first item that opens `target` (an INI dialog, table or curve name).
pub fn find_target<'a>(nodes: &'a [Node], target: &str) -> Option<&'a Node> {
    nodes.iter().find_map(|n| {
        if n.kind != Kind::Group && n.target == target {
            Some(n)
        } else {
            find_target(&n.children, target)
        }
    })
}

/// What the sidebar calls each thing it opens: INI name → label (the
/// first entry wins when two open the same thing).
pub fn target_labels(nodes: &[Node]) -> HashMap<String, String> {
    fn walk(nodes: &[Node], out: &mut HashMap<String, String>) {
        for n in nodes {
            if n.kind != Kind::Group && !n.target.is_empty() {
                out.entry(n.target.clone())
                    .or_insert_with(|| n.label.clone());
            }
            walk(&n.children, out);
        }
    }
    let mut out = HashMap::new();
    walk(nodes, &mut out);
    out
}

/// What the sidebar shows for a search.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    /// The matching rows, with the groups that lead to them.
    pub nodes: Vec<Node>,
    /// How many rows (not groups) are shown.
    pub rows: usize,
    /// Rows found by something inside them, not their own name: row id →
    /// the field (or axis, panel, ...) that matched.
    pub inside: HashMap<String, String>,
}

/// The rows matching `query` (case-insensitive): in the label, the INI name,
/// or, through `index` (INI name → the words inside it: field labels and
/// names, axes, panels; the backend's `get_searchable_index`), in what the
/// row opens. A group whose own label matches keeps all its rows. An empty
/// query keeps everything.
pub fn search(nodes: &[Node], query: &str, index: &HashMap<String, Vec<String>>) -> Found {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Found {
            nodes: nodes.to_vec(),
            ..Found::default()
        };
    }
    fn rows(node: &Node) -> usize {
        match node.kind {
            Kind::Group => node.children.iter().map(rows).sum(),
            _ => 1,
        }
    }
    fn keep(
        node: &Node,
        query: &str,
        index: &HashMap<String, Vec<String>>,
        found: &mut Found,
    ) -> Option<Node> {
        let named =
            node.label.to_lowercase().contains(query) || node.target.to_lowercase().contains(query);
        if named {
            found.rows += rows(node);
            return Some(node.clone());
        }
        if node.kind != Kind::Group {
            let term = index
                .get(&node.target)?
                .iter()
                .find(|term| !term.trim().is_empty() && term.to_lowercase().contains(query))?;
            found.rows += 1;
            found
                .inside
                .insert(node.id.clone(), term.trim().to_string());
            return Some(node.clone());
        }
        let children: Vec<Node> = node
            .children
            .iter()
            .filter_map(|c| keep(c, query, index, found))
            .collect();
        (!children.is_empty()).then(|| Node {
            children,
            ..node.clone()
        })
    }
    let mut found = Found::default();
    found.nodes = nodes
        .iter()
        .filter_map(|n| keep(n, &query, index, &mut found))
        .collect();
    found
}

/// Where `query` occurs in `text`, ignoring case, as byte ranges of `text`
/// (for highlighting). None when lower-casing changes the text's length,
/// which a few non-English letters do.
pub fn match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = query.trim().to_lowercase();
    let lower = text.to_lowercase();
    if query.is_empty() || lower.len() != text.len() {
        return Vec::new();
    }
    lower
        .match_indices(&query)
        .map(|(start, hit)| start..start + hit.len())
        .collect()
}

/// The first row that opens something, depth first (Enter in the search
/// opens it).
pub fn first_row(nodes: &[Node]) -> Option<&Node> {
    nodes.iter().find_map(|n| match n.kind {
        Kind::Group => first_row(&n.children),
        _ => Some(n),
    })
}

/// The ids from the top down to the first node labelled `label`.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn path_to_label(nodes: &[Node], label: &str) -> Option<Vec<String>> {
    nodes.iter().find_map(|n| {
        if n.label == label {
            return Some(vec![n.id.clone()]);
        }
        path_to_label(&n.children, label).map(|mut rest| {
            rest.insert(0, n.id.clone());
            rest
        })
    })
}

/// Every row (not group) of `nodes`, in order, with the labels of the
/// groups that lead to it: a flat list, for the new tab's search results.
pub fn rows_with_paths(nodes: &[Node]) -> Vec<(Vec<String>, &Node)> {
    fn walk<'a>(nodes: &'a [Node], path: &mut Vec<String>, out: &mut Vec<(Vec<String>, &'a Node)>) {
        for node in nodes {
            if node.kind == Kind::Group {
                path.push(node.label.clone());
                walk(&node.children, path, out);
                path.pop();
            } else {
                out.push((path.clone(), node));
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, &mut Vec::new(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::{
        build, clean_label, find, first_row, folder_ids, match_ranges, path_to_label,
        rows_with_paths, search, visible_rows, Kind,
    };
    use libretune_core::ini::{Menu, MenuItem};
    use std::collections::BTreeSet;
    use std::collections::{HashMap, HashSet};

    fn filter(tree: &[super::Node], query: &str) -> Vec<super::Node> {
        search(tree, query, &HashMap::new()).nodes
    }

    fn dialog(label: &str, target: &str) -> MenuItem {
        MenuItem::Dialog {
            label: label.into(),
            target: target.into(),
            visibility_condition: None,
            enabled_condition: None,
            visible: true,
            enabled: true,
        }
    }

    fn table(label: &str, target: &str) -> MenuItem {
        MenuItem::Table {
            label: label.into(),
            target: target.into(),
            visibility_condition: None,
            enabled_condition: None,
            visible: true,
            enabled: true,
        }
    }

    fn menu(title: &str, items: Vec<MenuItem>) -> Menu {
        Menu {
            name: title.to_lowercase(),
            title: title.into(),
            items,
        }
    }

    #[test]
    fn menus_become_groups_and_entries_get_their_kind() {
        let curves = HashSet::from(["cltCurve".to_string()]);
        let menus = vec![menu(
            "&Fuel",
            vec![
                table("&VE Table", "veTable1Map"),
                table("Warmup", "cltCurve"),
                MenuItem::Separator,
                dialog("Injector &Settings", "injectorDialog"),
                MenuItem::Std {
                    label: "Realtime".into(),
                    target: "std_realtime".into(),
                    visibility_condition: None,
                    enabled_condition: None,
                    visible: true,
                    enabled: true,
                },
            ],
        )];
        let tree = build(&menus, &curves);
        assert_eq!(tree.len(), 1);
        assert_eq!(
            (tree[0].label.as_str(), tree[0].kind),
            ("Fuel", Kind::Group)
        );
        let rows: Vec<_> = tree[0]
            .children
            .iter()
            .map(|n| (n.label.as_str(), n.kind, n.target.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("VE Table", Kind::Table, "veTable1Map"),
                ("Warmup", Kind::Curve, "cltCurve"),
                ("Injector Settings", Kind::Dialog, "injectorDialog"),
                ("Realtime", Kind::Builtin, "std_realtime"),
            ]
        );
    }

    #[test]
    fn rows_come_flat_with_the_groups_that_lead_to_them() {
        let menus = vec![
            menu(
                "Fuel",
                vec![
                    table("VE", "ve"),
                    MenuItem::SubMenu {
                        label: "More".into(),
                        items: vec![dialog("Inj", "inj")],
                        visibility_condition: None,
                        enabled_condition: None,
                        visible: true,
                        enabled: true,
                    },
                ],
            ),
            menu("Spark", vec![table("Advance", "adv")]),
        ];
        let tree = build(&menus, &HashSet::new());
        let rows: Vec<_> = rows_with_paths(&tree)
            .into_iter()
            .map(|(path, n)| (path.join(" › "), n.target.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Fuel".to_string(), "ve".to_string()),
                ("Fuel › More".to_string(), "inj".to_string()),
                ("Spark".to_string(), "adv".to_string()),
            ]
        );
    }

    #[test]
    fn visible_rows_follow_the_open_folders() {
        let menus = vec![
            menu(
                "Fuel",
                vec![
                    table("VE", "ve"),
                    MenuItem::SubMenu {
                        label: "More".into(),
                        items: vec![dialog("Inj", "inj")],
                        visibility_condition: None,
                        enabled_condition: None,
                        visible: true,
                        enabled: true,
                    },
                ],
            ),
            menu("Spark", vec![table("Adv", "adv")]),
        ];
        let tree = build(&menus, &HashSet::new());
        let labels = |open: &BTreeSet<String>| -> Vec<String> {
            visible_rows(&tree, open)
                .iter()
                .map(|id| find(&tree, id).unwrap().label.clone())
                .collect()
        };
        assert_eq!(labels(&BTreeSet::new()), ["Fuel", "Spark"]);
        let fuel = BTreeSet::from([tree[0].id.clone()]);
        assert_eq!(labels(&fuel), ["Fuel", "VE", "More", "Spark"]);
        // A closed parent hides an open child folder's rows.
        let all = folder_ids(&tree);
        assert_eq!(labels(&all), ["Fuel", "VE", "More", "Inj", "Spark", "Adv"]);
        let only_more: BTreeSet<String> = all.difference(&fuel).cloned().collect();
        let only_more: BTreeSet<String> = only_more
            .into_iter()
            .filter(|id| *id != tree[1].id)
            .collect();
        assert_eq!(labels(&only_more), ["Fuel", "Spark"]);
    }

    #[test]
    fn hidden_entries_and_empty_groups_are_left_out_disabled_ones_kept() {
        let hidden = MenuItem::Dialog {
            label: "Hidden".into(),
            target: "h".into(),
            visibility_condition: Some("{ x }".into()),
            enabled_condition: None,
            visible: false,
            enabled: true,
        };
        let disabled = MenuItem::Dialog {
            label: "Greyed".into(),
            target: "g".into(),
            visibility_condition: None,
            enabled_condition: Some("{ y }".into()),
            visible: true,
            enabled: false,
        };
        let empty_sub = MenuItem::SubMenu {
            label: "Empty".into(),
            items: vec![hidden.clone()],
            visibility_condition: None,
            enabled_condition: None,
            visible: true,
            enabled: true,
        };
        let sub = MenuItem::SubMenu {
            label: "More".into(),
            items: vec![disabled],
            visibility_condition: None,
            enabled_condition: None,
            visible: true,
            enabled: true,
        };
        let menus = vec![
            menu("A", vec![hidden, empty_sub, sub]),
            menu("Nothing", vec![MenuItem::Separator]),
        ];
        let tree = build(&menus, &HashSet::new());
        assert_eq!(tree.len(), 1, "a menu with nothing visible is dropped");
        let more = &tree[0].children;
        assert_eq!(more.len(), 1);
        assert_eq!(
            (more[0].label.as_str(), more[0].kind),
            ("More", Kind::Group)
        );
        assert!(!more[0].children[0].enabled);
        assert_eq!(
            find(&tree, &more[0].children[0].id).unwrap().label,
            "Greyed"
        );
        assert!(find(&tree, "nope").is_none());
        assert_eq!(
            path_to_label(&tree, "Greyed").unwrap(),
            ["m0", "m0/2", "m0/2/0"]
        );
        assert!(path_to_label(&tree, "nope").is_none());
    }

    #[test]
    fn filtering_keeps_matches_and_the_groups_leading_to_them() {
        let tree = build(
            &[
                menu(
                    "Fuel",
                    vec![
                        table("VE Table", "veTable1Map"),
                        dialog("Injectors", "injDlg"),
                    ],
                ),
                menu("Ignition", vec![table("Spark Table", "sparkMap")]),
            ],
            &HashSet::new(),
        );
        let labels = |nodes: &[super::Node]| -> Vec<String> {
            nodes
                .iter()
                .flat_map(|n| {
                    std::iter::once(n.label.clone())
                        .chain(n.children.iter().map(|c| c.label.clone()))
                })
                .collect()
        };
        assert_eq!(labels(&filter(&tree, "ve tab")), ["Fuel", "VE Table"]);
        assert_eq!(
            labels(&filter(&tree, "TABLE")),
            ["Fuel", "VE Table", "Ignition", "Spark Table"]
        );
        assert_eq!(
            labels(&filter(&tree, "injdlg")),
            ["Fuel", "Injectors"],
            "matches the INI name too"
        );
        assert_eq!(
            labels(&filter(&tree, "ignition")),
            ["Ignition", "Spark Table"],
            "a matching group keeps its rows"
        );
        assert!(filter(&tree, "nothing like it").is_empty());
        assert_eq!(filter(&tree, "  "), tree);
    }

    #[test]
    fn searching_finds_rows_by_the_fields_inside_them() {
        let tree = build(
            &[
                menu(
                    "Fuel",
                    vec![
                        table("VE Table", "veTable1Map"),
                        dialog("Injectors", "injDlg"),
                    ],
                ),
                menu("Ignition", vec![table("Spark Table", "sparkMap")]),
            ],
            &HashSet::new(),
        );
        let index: HashMap<String, Vec<String>> = [
            (
                "injDlg",
                vec!["", "Injector Flow", "reqFuel", "Required fuel"],
            ),
            ("sparkMap", vec!["Spark Table", "rpmBins"]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.into_iter().map(String::from).collect()))
        .collect();

        let found = search(&tree, "REQ", &index);
        assert_eq!(found.rows, 1);
        let injectors = &found.nodes[0].children[0];
        assert_eq!(injectors.label, "Injectors");
        assert_eq!(
            found.inside[&injectors.id], "reqFuel",
            "the first matching field"
        );

        let found = search(&tree, "table", &index);
        assert_eq!(found.rows, 2);
        assert!(found.inside.is_empty(), "their own names matched");

        let found = search(&tree, "ignition", &index);
        assert_eq!(found.rows, 1, "a matching group counts its rows");
        assert_eq!(first_row(&found.nodes).unwrap().label, "Spark Table");

        let none = search(&tree, "boost", &index);
        assert_eq!((none.rows, none.nodes.len()), (0, 0));
        assert!(first_row(&none.nodes).is_none());
    }

    #[test]
    fn matches_are_found_for_highlighting_ignoring_case() {
        assert_eq!(match_ranges("VE Table", "ta"), vec![3..5]);
        assert_eq!(match_ranges("Table table", "TABLE"), [0..5, 6..11]);
        assert_eq!(match_ranges("Zündung", "dung"), vec![4..8]);
        assert!(match_ranges("VE Table", " ").is_empty());
        assert!(
            match_ranges("İ", "i").is_empty(),
            "lower-casing changed its length"
        );
    }

    #[test]
    fn ids_are_unique_even_for_the_same_target() {
        let tree = build(
            &[menu("A", vec![dialog("One", "d"), dialog("Two", "d")])],
            &HashSet::new(),
        );
        assert_ne!(tree[0].children[0].id, tree[0].children[1].id);
    }

    #[test]
    fn labels_lose_their_access_key_marker() {
        assert_eq!(clean_label("&Fuel"), "Fuel");
        assert_eq!(clean_label(" Accel && Decel "), "Accel & Decel");
        assert_eq!(clean_label("Plain"), "Plain");
        let untitled = build(
            &[menu("A", vec![dialog("  ", "fallbackTarget")])],
            &HashSet::new(),
        );
        assert_eq!(untitled[0].children[0].label, "fallbackTarget");
    }
}
