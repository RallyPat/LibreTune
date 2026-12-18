//! The open tabs of one pane: what is open, which is active, and what
//! closing does. [`crate::panes`] arranges several of these side by side.

use serde::{Deserialize, Serialize};

use crate::menu_tree::Kind;

/// What a tab shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Content {
    /// The live view (front-page gauges until M4's dashboard). Always open.
    Dashboard,
    /// Something from the sidebar: an INI dialog, table, curve, ...
    Ini { kind: Kind, target: String },
    /// A tool from the Tools menu, by its id in `libretune_core::tools_menu`.
    Tool { id: String },
    /// The app's and the project's settings. One at most; comes back on
    /// launch, at the section it was left on.
    Settings,
    /// An empty tab (⌘T, or + in the tab strip): a search for something to
    /// open in it. One per pane; comes back on launch (its search empty).
    NewTab,
    /// Data logging (M6): recording, and the project's logs. Duplicated,
    /// each copy opens its own log.
    Log,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub content: Content,
    pub title: String,
    /// Pinned tabs sit first in their strip, and only their menu closes
    /// them (not ×, a middle click, ⌘W or Close Other Tabs).
    #[serde(default)]
    pub pinned: bool,
    /// 0 for the first tab of its content; a duplicate gets the next
    /// number, so each copy keeps its own view.
    #[serde(default)]
    pub copy: u32,
}

impl Tab {
    pub fn new(content: Content, title: impl Into<String>) -> Self {
        Self {
            content,
            title: title.into(),
            pinned: false,
            copy: 0,
        }
    }

    /// Whether a second copy is any use: a table, to see it twice (grid
    /// and 3D, or two parts of it), or the Log, for two logs side by side.
    pub fn duplicable(&self) -> bool {
        matches!(
            self.content,
            Content::Ini {
                kind: crate::menu_tree::Kind::Table,
                ..
            } | Content::Log
        )
    }

    /// Which tab this is, among copies of the same content.
    pub fn key(&self) -> (&Content, u32) {
        (&self.content, self.copy)
    }

    /// The title shown: a copy's carries its number.
    pub fn label(&self) -> String {
        if self.copy == 0 {
            self.title.clone()
        } else {
            format!("{} ({})", self.title, self.copy + 1)
        }
    }
}

/// One pane's tab strip. The first pane starts with the dashboard; a pane
/// made by splitting may be empty until something is opened or dropped in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    tabs: Vec<Tab>,
    active: usize,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            tabs: vec![Tab::new(Content::Dashboard, "Dashboard")],
            active: 0,
        }
    }
}

impl Tabs {
    pub fn empty() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
        }
    }

    pub fn all(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn position(&self, content: &Content) -> Option<usize> {
        self.tabs.iter().position(|t| &t.content == content)
    }

    /// Show `content`: switch to its tab if one is open, else open one after
    /// the active tab.
    pub fn open(&mut self, content: Content, title: impl Into<String>) {
        if let Some(i) = self.position(&content) {
            self.active = i;
            return;
        }
        let at = if self.tabs.is_empty() {
            0
        } else {
            self.active + 1
        };
        self.insert(at, Tab::new(content, title));
    }

    pub fn activate(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
        }
    }

    /// Close tab `index`; any tab closes, the dashboard too (the title
    /// bar's Dashboard opens it again). Closing the active tab activates
    /// its right neighbour, or its left one at the end. Returns whether a
    /// tab closed.
    pub fn close(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.remove(index);
        true
    }

    /// Take tab `index` out, to put it in another pane.
    pub fn take(&mut self, index: usize) -> Option<Tab> {
        (index < self.tabs.len()).then(|| self.remove(index))
    }

    /// Put `tab` in at `index` (past the end: last), within the pinned
    /// tabs if it is pinned and after them if not, and make it active.
    pub fn insert(&mut self, index: usize, tab: Tab) {
        let pinned = self.pinned_count();
        let at = if tab.pinned {
            index.min(pinned)
        } else {
            index.clamp(pinned, self.tabs.len())
        };
        self.tabs.insert(at, tab);
        self.active = at;
    }

    /// How many tabs are pinned (they come first).
    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    /// Pin or unpin tab `index`: it moves to the end of the pinned tabs,
    /// or to the start of the others. The active tab stays active.
    pub fn set_pinned(&mut self, index: usize, pinned: bool) {
        if self.tabs.get(index).is_none_or(|t| t.pinned == pinned) {
            return;
        }
        self.keeping_active(|tabs| {
            let mut tab = tabs.remove(index);
            tab.pinned = pinned;
            let at = tabs.iter().take_while(|t| t.pinned).count();
            tabs.insert(at, tab);
        });
    }

    /// Whether tab `index` can move one place left (`forward` false) or
    /// right: not past the end, nor across the pinned tabs' edge.
    pub fn can_shift(&self, index: usize, forward: bool) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let next = if forward {
            index.checked_add(1)
        } else {
            index.checked_sub(1)
        };
        next.and_then(|j| self.tabs.get(j))
            .is_some_and(|other| other.pinned == tab.pinned)
    }

    /// Move tab `index` one place left or right, if it can. The active tab
    /// stays active.
    pub fn shift(&mut self, index: usize, forward: bool) -> bool {
        if !self.can_shift(index, forward) {
            return false;
        }
        let other = if forward { index + 1 } else { index - 1 };
        self.keeping_active(|tabs| tabs.swap(index, other));
        true
    }

    /// Whether Close Other Tabs would close anything.
    pub fn can_close_others(&self, keep: usize) -> bool {
        self.tabs
            .iter()
            .enumerate()
            .any(|(i, t)| i != keep && !t.pinned)
    }

    /// Close every tab but `keep` that isn't pinned; `keep`
    /// becomes active. Returns whether a tab closed.
    #[cfg(test)]
    pub fn close_others(&mut self, keep: usize) -> bool {
        !self.close_others_taking(keep).is_empty()
    }

    /// [`Tabs::close_others`], giving back the tabs closed with the places
    /// they had.
    pub fn close_others_taking(&mut self, keep: usize) -> Vec<(usize, Tab)> {
        if keep >= self.tabs.len() || !self.can_close_others(keep) {
            return Vec::new();
        }
        let kept = self.tabs[keep].clone();
        let mut closed = Vec::new();
        let mut i = 0;
        self.tabs.retain(|t| {
            let stay = i == keep || t.pinned;
            if !stay {
                closed.push((i, t.clone()));
            }
            i += 1;
            stay
        });
        self.active = self
            .tabs
            .iter()
            .position(|t| t.key() == kept.key())
            .unwrap_or(0);
        closed
    }

    /// Put a copy of tab `index` (numbered `copy`) right after it, unpinned,
    /// and make it active.
    pub fn duplicate(&mut self, index: usize, copy: u32) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let mut twin = tab.clone();
        twin.pinned = false;
        twin.copy = copy;
        self.insert(index + 1, twin);
    }

    /// Change the tabs' order with `change`, keeping the active tab active.
    fn keeping_active(&mut self, change: impl FnOnce(&mut Vec<Tab>)) {
        let active = self.active().map(|t| (t.content.clone(), t.copy));
        change(&mut self.tabs);
        self.active = active
            .and_then(|(c, n)| self.tabs.iter().position(|t| t.key() == (&c, n)))
            .unwrap_or(0);
    }

    /// Remove tab `index`; if it was active, its right neighbour (or its left
    /// one at the end) becomes active.
    fn remove(&mut self, index: usize) -> Tab {
        let tab = self.tabs.remove(index);
        if index < self.active || self.active >= self.tabs.len() {
            self.active = self
                .active
                .saturating_sub(1)
                .min(self.tabs.len().saturating_sub(1));
        }
        tab
    }

    /// Activate the next tab (`forward`) or the previous one, wrapping.
    pub fn cycle(&mut self, forward: bool) {
        let n = self.tabs.len();
        if n == 0 {
            return;
        }
        self.active = if forward {
            (self.active + 1) % n
        } else {
            (self.active + n - 1) % n
        };
    }

    /// Move tab `from` into slot `to` (as dragging it onto the tab at `to`
    /// does; `to` past the end moves it last), kept on its side of the
    /// pinned tabs' edge. The active tab stays active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let Some(tab) = self.tabs.get(from) else {
            return;
        };
        let pinned = self.pinned_count();
        let to = if tab.pinned {
            to.min(pinned - 1)
        } else {
            to.clamp(pinned, self.tabs.len() - 1)
        };
        if from == to {
            return;
        }
        self.keeping_active(|tabs| {
            let tab = tabs.remove(from);
            tabs.insert(to, tab);
        });
    }

    /// Where the tab `key` is.
    pub fn index_of(&self, key: (&Content, u32)) -> Option<usize> {
        self.tabs.iter().position(|t| t.key() == key)
    }

    /// Keep the tabs `keep` says to, with the title it gives (a restored
    /// layout's INI items may be gone or renamed). The active tab stays
    /// active if it is kept.
    pub fn retain_retitle(&mut self, mut keep: impl FnMut(&Tab) -> Option<String>) {
        self.keeping_active(|tabs| {
            *tabs = std::mem::take(tabs)
                .into_iter()
                .filter_map(|mut t| {
                    t.title = keep(&t)?;
                    Some(t)
                })
                .collect();
        });
    }

    /// A loaded layout brought back in shape: pinned tabs first, the
    /// active index in range.
    pub(crate) fn repair(&mut self) {
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.keeping_active(|tabs| tabs.sort_by_key(|t| !t.pinned));
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, Tabs};
    use crate::menu_tree::Kind;

    fn ini(target: &str) -> Content {
        Content::Ini {
            kind: Kind::Dialog,
            target: target.into(),
        }
    }

    fn titles(tabs: &Tabs) -> Vec<&str> {
        tabs.all().iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn opening_adds_after_the_active_tab_or_switches_to_an_open_one() {
        let mut tabs = Tabs::default();
        tabs.open(ini("a"), "A");
        tabs.open(ini("b"), "B");
        tabs.activate(1);
        tabs.open(ini("c"), "C");
        assert_eq!(titles(&tabs), ["Dashboard", "A", "C", "B"]);
        assert_eq!(tabs.active().unwrap().title, "C");
        tabs.open(ini("b"), "B again");
        assert_eq!(
            titles(&tabs),
            ["Dashboard", "A", "C", "B"],
            "not opened twice"
        );
        assert_eq!(tabs.active_index(), 3);
    }

    #[test]
    fn the_dashboard_closes_like_any_tab() {
        let mut tabs = Tabs::default();
        assert!(!tabs.close(7));
        assert!(tabs.close(tabs.active_index()));
        assert!(tabs.is_empty() && tabs.active().is_none());
    }

    #[test]
    fn closing_picks_a_neighbour() {
        let mut tabs = Tabs::default();
        for t in ["a", "b", "c"] {
            tabs.open(ini(t), t.to_uppercase());
        }
        tabs.activate(2);
        assert!(tabs.close(tabs.active_index()));
        assert_eq!(tabs.active().unwrap().title, "C", "right neighbour");
        assert!(tabs.close(tabs.active_index()));
        assert_eq!(tabs.active().unwrap().title, "A", "left one at the end");
        tabs.open(ini("x"), "X");
        tabs.activate(2);
        assert!(tabs.close(1));
        assert_eq!(
            tabs.active().unwrap().title,
            "X",
            "closing a tab left of the active one keeps it active"
        );
    }

    #[test]
    fn cycling_wraps_both_ways() {
        let mut tabs = Tabs::default();
        tabs.open(ini("a"), "A");
        tabs.cycle(true);
        assert_eq!(tabs.active_index(), 0);
        tabs.cycle(false);
        assert_eq!(tabs.active_index(), 1);
        tabs.activate(99);
        assert_eq!(tabs.active_index(), 1, "out of range is ignored");
    }

    #[test]
    fn dragging_a_tab_takes_the_target_slot_and_keeps_the_active_tab() {
        let mut tabs = Tabs::default();
        for t in ["a", "b", "c"] {
            tabs.open(ini(t), t.to_uppercase());
        }
        tabs.activate(1);
        tabs.move_tab(1, 3);
        assert_eq!(
            titles(&tabs),
            ["Dashboard", "B", "C", "A"],
            "rightwards: after the target"
        );
        assert_eq!(tabs.active().unwrap().title, "A");
        tabs.move_tab(3, 0);
        assert_eq!(
            titles(&tabs),
            ["A", "Dashboard", "B", "C"],
            "leftwards: before the target"
        );
        assert_eq!(tabs.active_index(), 0);
        tabs.move_tab(0, 99);
        assert_eq!(
            titles(&tabs),
            ["Dashboard", "B", "C", "A"],
            "past the end: last"
        );
        tabs.move_tab(9, 0);
        tabs.move_tab(2, 2);
        assert_eq!(
            titles(&tabs),
            ["Dashboard", "B", "C", "A"],
            "out of range or in place: nothing"
        );
        assert_eq!(tabs.active().unwrap().title, "A");
    }

    #[test]
    fn a_tab_taken_out_and_put_back_is_active_and_an_empty_strip_is_safe() {
        let mut tabs = Tabs::default();
        tabs.open(ini("a"), "A");
        let a = tabs.take(1).unwrap();
        assert_eq!(titles(&tabs), ["Dashboard"]);
        assert!(tabs.take(5).is_none());
        let dash = tabs.take(0).unwrap();
        assert!(tabs.is_empty() && tabs.active().is_none());
        tabs.cycle(true);
        assert!(!tabs.close(tabs.active_index()));
        tabs.insert(9, a);
        tabs.insert(0, dash);
        assert_eq!(titles(&tabs), ["Dashboard", "A"]);
        assert_eq!(tabs.active_index(), 0);
        let mut empty = Tabs::empty();
        empty.open(ini("b"), "B");
        assert_eq!(empty.active().unwrap().title, "B");
    }

    #[test]
    fn retaining_drops_and_renames_tabs_and_keeps_the_active_one() {
        let mut tabs = Tabs::default();
        tabs.open(ini("a"), "A");
        tabs.open(ini("keep"), "Keep");
        tabs.open(ini("b"), "B");
        tabs.activate(2);
        let keep = |t: &super::Tab| match &t.content {
            Content::Ini { target, .. } if target != "keep" => None,
            _ => Some(t.title.clone()),
        };
        tabs.retain_retitle(keep);
        assert_eq!(titles(&tabs), ["Dashboard", "Keep"]);
        assert_eq!(tabs.active().unwrap().title, "Keep");
        tabs.open(ini("c"), "C");
        tabs.retain_retitle(keep);
        assert_eq!(tabs.active().unwrap().title, "Dashboard");
        tabs.retain_retitle(|t| Some(t.title.to_uppercase()));
        assert_eq!(titles(&tabs), ["DASHBOARD", "KEEP"]);
    }

    #[test]
    fn pinned_tabs_stay_first_and_keep_to_their_side() {
        let mut tabs = Tabs::default();
        for n in ["A", "B", "C"] {
            tabs.open(ini(n), n);
        }
        tabs.activate(1);
        tabs.set_pinned(3, true);
        assert_eq!(titles(&tabs), ["C", "Dashboard", "A", "B"], "pinned: first");
        assert_eq!(tabs.active().unwrap().title, "A", "the active tab stays");
        tabs.set_pinned(3, true);
        assert_eq!(
            titles(&tabs),
            ["C", "B", "Dashboard", "A"],
            "after the pinned ones"
        );
        assert_eq!(tabs.pinned_count(), 2);

        // Dragging, opening and inserting keep to each side of the edge.
        tabs.move_tab(3, 0);
        assert_eq!(titles(&tabs), ["C", "B", "A", "Dashboard"]);
        tabs.move_tab(0, 9);
        assert_eq!(titles(&tabs), ["B", "C", "A", "Dashboard"]);
        tabs.activate(0);
        tabs.open(ini("d"), "D");
        assert_eq!(titles(&tabs), ["B", "C", "D", "A", "Dashboard"]);

        tabs.set_pinned(1, false);
        assert_eq!(
            titles(&tabs),
            ["B", "C", "D", "A", "Dashboard"],
            "first unpinned"
        );
        assert_eq!(tabs.pinned_count(), 1);
    }

    #[test]
    fn moving_left_and_right_stops_at_the_ends_and_the_pinned_edge() {
        let mut tabs = Tabs::default();
        for n in ["A", "B"] {
            tabs.open(ini(n), n);
        }
        // Dashboard, A, B, with A pinned: A, Dashboard, B.
        tabs.set_pinned(1, true);
        assert!(!tabs.can_shift(0, false) && !tabs.can_shift(0, true));
        assert!(!tabs.can_shift(1, false), "not across the pinned edge");
        assert!(!tabs.can_shift(2, true), "not past the end");
        assert!(tabs.shift(1, true));
        assert_eq!(titles(&tabs), ["A", "B", "Dashboard"]);
        assert!(tabs.shift(2, false));
        assert_eq!(titles(&tabs), ["A", "Dashboard", "B"]);
        assert!(!tabs.shift(9, true));
    }

    #[test]
    fn closing_the_others_spares_the_pinned_tabs() {
        let mut tabs = Tabs::default();
        for n in ["A", "B", "C", "D"] {
            tabs.open(ini(n), n);
        }
        tabs.set_pinned(4, true);
        // D, Dashboard, A, B, C
        assert!(tabs.close_others(3));
        assert_eq!(titles(&tabs), ["D", "B"]);
        assert_eq!(tabs.active().unwrap().title, "B");
        assert!(!tabs.can_close_others(1), "nothing left to close");
        assert!(!tabs.close_others(1));
    }

    #[test]
    fn tables_and_the_log_can_be_duplicated_and_nothing_else() {
        assert!(crate::tabs::Tab::new(Content::Log, "Log").duplicable());
        for content in [Content::Dashboard, Content::Settings, Content::NewTab] {
            assert!(!crate::tabs::Tab::new(content, "x").duplicable());
        }
    }

    #[test]
    fn a_duplicate_comes_right_after_with_its_own_number_and_unpinned() {
        let mut tabs = Tabs::default();
        tabs.open(ini("a"), "A");
        tabs.set_pinned(1, true);
        tabs.open(ini("b"), "B");
        // A (pinned), B (opened after the active A), Dashboard
        tabs.duplicate(0, 1);
        assert_eq!(titles(&tabs), ["A", "A", "B", "Dashboard"]);
        let twin = tabs.active().unwrap();
        assert_eq!((twin.copy, twin.pinned), (1, false));
        assert_eq!(twin.label(), "A (2)");
        assert_eq!(tabs.all()[0].label(), "A");
        // Each copy is its own tab: moving one keeps the other active.
        tabs.move_tab(1, 3);
        assert_eq!(tabs.active().unwrap().copy, 1);
        assert_eq!(tabs.active_index(), 3);
    }

    #[test]
    fn an_older_layout_without_pins_or_copies_loads() {
        let json = r#"{"tabs":[{"content":"Dashboard","title":"Dashboard"}],"active":0}"#;
        let tabs: Tabs = serde_json::from_str(json).unwrap();
        assert!(!tabs.all()[0].pinned);
        assert_eq!(tabs.all()[0].copy, 0);
    }
}
