//! The editor area as tiled panes (issue #424): one pane by default; a tab
//! dropped on a pane's edge splits it, and each pane keeps its own tabs.
//! Panes never overlap, a pane left without tabs closes (unless it is the
//! last one), and the layout is saved per project.
//!
//! The arrangement is a binary tree: a leaf is a pane, a split puts two
//! subtrees side by side or one above the other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tabs::{Content, Tab, Tabs};

pub type PaneId = u32;

/// The smallest share of a split either side can be dragged down to.
pub const MIN_RATIO: f32 = 0.15;

/// How a split arranges its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// Where a tab dropped on a pane goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// Into the pane, as its last tab.
    Center,
    /// Into a new pane on that side.
    Edge(Edge),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn axis(self) -> Axis {
        match self {
            Edge::Left | Edge::Right => Axis::Row,
            Edge::Top | Edge::Bottom => Axis::Column,
        }
    }

    /// Whether the new pane goes before the one it splits.
    fn before(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }
}

/// The drop zone at a point in a pane, given as fractions (0–1) of its width
/// and height: the outer quarter on each side is that edge, the rest is the
/// centre. Near a corner, the closer edge wins.
pub fn drop_zone(x: f32, y: f32) -> Zone {
    const EDGE: f32 = 0.25;
    let edges = [
        (x, Edge::Left),
        (1.0 - x, Edge::Right),
        (y, Edge::Top),
        (1.0 - y, Edge::Bottom),
    ];
    let (distance, edge) = edges
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("four edges");
    if distance < EDGE {
        Zone::Edge(edge)
    } else {
        Zone::Center
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Pane(PaneId),
    Split {
        axis: Axis,
        /// The first side's share, between [`MIN_RATIO`] and 1 − that.
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Pane(id) => out.push(*id),
            Node::Split { first, second, .. } => {
                first.leaves(out);
                second.leaves(out);
            }
        }
    }

    /// Replace pane `id` with `with(id)`. Returns whether it was found.
    fn replace(&mut self, id: PaneId, with: &mut Option<Node>) -> bool {
        match self {
            Node::Pane(p) if *p == id => {
                *self = with.take().expect("replaced once");
                true
            }
            Node::Pane(_) => false,
            Node::Split { first, second, .. } => {
                first.replace(id, with) || second.replace(id, with)
            }
        }
    }

    /// Take pane `id` out; its split's other side takes the split's place.
    fn remove(&mut self, id: PaneId) -> bool {
        let Node::Split { first, second, .. } = self else {
            return false;
        };
        if **first == Node::Pane(id) {
            *self = std::mem::replace(second.as_mut(), Node::Pane(0));
            return true;
        }
        if **second == Node::Pane(id) {
            *self = std::mem::replace(first.as_mut(), Node::Pane(0));
            return true;
        }
        first.remove(id) || second.remove(id)
    }

    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (
                Some((&second, rest)),
                Node::Split {
                    first, second: s, ..
                },
            ) => {
                if second {
                    s.at_mut(rest)
                } else {
                    first.at_mut(rest)
                }
            }
            (Some(_), Node::Pane(_)) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panes {
    root: Node,
    panes: BTreeMap<PaneId, Tabs>,
    focused: PaneId,
    next_id: PaneId,
    /// Tabs closed, the last last, for ⌘⇧T (kept with the layout, as
    /// Chrome reopens tabs closed before a restart).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    closed: Vec<ClosedTab>,
    /// Tabs popped out into windows of their own (#424), kept with the
    /// layout so they come back in their windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    popped: Vec<PoppedTab>,
    /// Something [`Panes::open`] was asked for that is in a window of its
    /// own: that window is to come forward. Not saved.
    #[serde(skip)]
    raise: Option<(Content, u32)>,
    /// Where windows of tabs since docked or closed were, so popping the
    /// same thing out again puts it back there; the last few.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    places: Vec<PoppedTab>,
}

/// A tab in a window of its own, and where that window was last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoppedTab {
    pub tab: Tab,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<crate::layout::SavedWindow>,
}

impl PoppedTab {
    /// What tells it apart: its content and copy.
    pub fn key(&self) -> (Content, u32) {
        (self.tab.content.clone(), self.tab.copy)
    }
}

/// A closed tab and where it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClosedTab {
    pane: PaneId,
    index: usize,
    tab: Tab,
}

/// How many closed tabs ⌘⇧T can bring back.
const CLOSED_KEPT: usize = 25;

impl Default for Panes {
    /// One pane with the dashboard.
    fn default() -> Self {
        Self {
            root: Node::Pane(0),
            panes: BTreeMap::from([(0, Tabs::default())]),
            focused: 0,
            next_id: 1,
            closed: Vec::new(),
            popped: Vec::new(),
            raise: None,
            places: Vec::new(),
        }
    }
}

impl Panes {
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// The panes, left to right and top to bottom.
    pub fn order(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.leaves(&mut out);
        out
    }

    pub fn count(&self) -> usize {
        self.panes.len()
    }

    pub fn tabs(&self, pane: PaneId) -> Option<&Tabs> {
        self.panes.get(&pane)
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    pub fn focused_tabs(&self) -> &Tabs {
        &self.panes[&self.focused]
    }

    fn focused_tabs_mut(&mut self) -> &mut Tabs {
        self.panes
            .get_mut(&self.focused)
            .expect("the focused pane exists")
    }

    /// What the focused pane shows.
    pub fn active_content(&self) -> Option<&Content> {
        self.focused_tabs().active().map(|t| &t.content)
    }

    pub fn focus(&mut self, pane: PaneId) {
        if self.panes.contains_key(&pane) {
            self.focused = pane;
        }
    }

    /// Focus the next pane (`forward`) or the previous one, wrapping.
    pub fn focus_next(&mut self, forward: bool) {
        let order = self.order();
        let i = order.iter().position(|p| *p == self.focused).unwrap_or(0);
        let n = order.len();
        self.focused = order[if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        }];
    }

    pub fn find(&self, content: &Content) -> Option<(PaneId, usize)> {
        self.panes
            .iter()
            .find_map(|(id, tabs)| tabs.position(content).map(|i| (*id, i)))
    }

    /// Show `content`: if a pane has it open, focus that pane and its tab;
    /// else open it in the focused pane.
    pub fn open(&mut self, content: Content, title: impl Into<String>) {
        if let Some(popped) = self.popped.iter().find(|p| p.tab.content == content) {
            self.raise = Some(popped.key());
            return;
        }
        if let Some((pane, index)) = self.find(&content) {
            self.focused = pane;
            self.panes.get_mut(&pane).expect("found").activate(index);
            return;
        }
        self.focused_tabs_mut().open(content, title);
    }

    /// Show `content` beside the focused pane (the palette's ⌘↵): in a new
    /// pane on its right, focused. If a pane has it open already, that
    /// pane and tab are focused instead, as [`Panes::open`] does.
    pub fn open_beside(&mut self, content: Content, title: impl Into<String>) {
        if self.find(&content).is_some() || self.popped.iter().any(|p| p.tab.content == content) {
            self.open(content, title);
            return;
        }
        let mut tabs = Tabs::empty();
        tabs.open(content, title);
        self.add_pane(self.focused, Edge::Right, tabs);
    }

    /// ⌘T: a new tab at the end of the focused pane's tabs; the pane's own
    /// new tab if it has one already.
    pub fn open_new_tab(&mut self) {
        let tabs = self.focused_tabs_mut();
        match tabs.position(&Content::NewTab) {
            Some(index) => tabs.activate(index),
            None => tabs.insert(tabs.len(), Tab::new(Content::NewTab, "New Tab")),
        }
    }

    /// The focused pane's new tab, if it's the one showing.
    pub fn active_new_tab(&self) -> Option<(PaneId, usize)> {
        let tabs = self.focused_tabs();
        (tabs.active().map(|t| &t.content) == Some(&Content::NewTab))
            .then(|| (self.focused, tabs.active_index()))
    }

    /// What was picked on the focused pane's new tab, put in its place as
    /// a fresh copy — when it can have copies ([`Tab::duplicable`]) and is
    /// open already, in any pane. False otherwise (open nowhere, or one
    /// copy only), for the usual open to open it or go to it.
    pub fn fill_new_tab(&mut self, content: Content, title: impl Into<String>) -> bool {
        let Some((pane, index)) = self.active_new_tab() else {
            return false;
        };
        let tab = Tab::new(content, title);
        if !tab.duplicable() {
            return false;
        }
        let Some(last) = self
            .every_tab()
            .filter(|t| t.content == tab.content)
            .map(|t| t.copy)
            .max()
        else {
            return false;
        };
        let copy = last + 1;
        let tabs = self.panes.get_mut(&pane).expect("the focused pane");
        tabs.take(index);
        tabs.insert(index, Tab { copy, ..tab });
        true
    }

    pub fn activate(&mut self, pane: PaneId, index: usize) {
        if let Some(tabs) = self.panes.get_mut(&pane) {
            tabs.activate(index);
            self.focused = pane;
        }
    }

    /// Close a tab; a pane left empty closes too (unless it is the last).
    pub fn close(&mut self, pane: PaneId, index: usize) -> bool {
        let Some(tab) = self
            .panes
            .get(&pane)
            .and_then(|t| t.all().get(index))
            .cloned()
        else {
            return false;
        };
        let closed = self
            .panes
            .get_mut(&pane)
            .is_some_and(|tabs| tabs.close(index));
        if closed {
            self.remember_closed(pane, vec![(index, tab)]);
            self.close_if_empty(pane);
        }
        closed
    }

    /// Keep closed tabs for ⌘⇧T; an empty New Tab isn't worth it.
    fn remember_closed(&mut self, pane: PaneId, tabs: Vec<(usize, Tab)>) {
        // Backwards, so reopening several in turn puts each back in place.
        self.closed.extend(
            tabs.into_iter()
                .rev()
                .filter(|(_, t)| t.content != Content::NewTab)
                .map(|(index, tab)| ClosedTab { pane, index, tab }),
        );
        let over = self.closed.len().saturating_sub(CLOSED_KEPT);
        self.closed.drain(..over);
    }

    /// ⌘⇧T: open the last closed tab again where it was (its pane gone:
    /// in the focused one), or show it if it is open again already.
    /// Returns whether a tab was opened or shown.
    pub fn reopen(&mut self) -> bool {
        let Some(closed) = self.closed.pop() else {
            return false;
        };
        let key = (&closed.tab.content, closed.tab.copy);
        let open = self
            .panes
            .iter()
            .find_map(|(id, tabs)| tabs.index_of(key).map(|i| (*id, i)));
        if let Some((pane, index)) = open {
            self.activate(pane, index);
            return true;
        }
        let pane = if self.panes.contains_key(&closed.pane) {
            closed.pane
        } else {
            self.focused
        };
        let tabs = self.panes.get_mut(&pane).expect("an open pane");
        // One empty New Tab a pane: it makes way.
        if let Some(i) = tabs.position(&Content::NewTab) {
            tabs.close(i);
        }
        tabs.insert(closed.index, closed.tab);
        self.focused = pane;
        true
    }

    /// ⌘W: close the focused pane's active tab, or the pane itself when it
    /// is empty. Never closes the last pane, the dashboard or a pinned tab.
    pub fn close_active(&mut self) -> bool {
        let pane = self.focused;
        let tabs = self.focused_tabs();
        if tabs.is_empty() {
            return self.close_if_empty(pane);
        }
        if tabs.active().is_some_and(|t| t.pinned) {
            return false;
        }
        let index = tabs.active_index();
        self.close(pane, index)
    }

    /// Close Other Tabs: every tab of `pane` but `keep` that can close and
    /// isn't pinned.
    pub fn close_others(&mut self, pane: PaneId, keep: usize) -> bool {
        let closed = self
            .panes
            .get_mut(&pane)
            .map(|tabs| tabs.close_others_taking(keep))
            .unwrap_or_default();
        if closed.is_empty() {
            return false;
        }
        self.remember_closed(pane, closed);
        self.focused = pane;
        true
    }

    pub fn set_pinned(&mut self, pane: PaneId, index: usize, pinned: bool) {
        if let Some(tabs) = self.panes.get_mut(&pane) {
            tabs.set_pinned(index, pinned);
        }
    }

    /// Move a tab one place left or right in its strip.
    pub fn shift(&mut self, pane: PaneId, index: usize, forward: bool) -> bool {
        self.panes
            .get_mut(&pane)
            .is_some_and(|tabs| tabs.shift(index, forward))
    }

    /// Open a second copy of a tab right after it (the window offers it
    /// only where that is any use: [`Tab::duplicable`]); the copy is
    /// active and its pane focused.
    pub fn duplicate(&mut self, pane: PaneId, index: usize) -> bool {
        let Some(tab) = self.panes.get(&pane).and_then(|tabs| tabs.all().get(index)) else {
            return false;
        };
        let copy = self
            .every_tab()
            .filter(|t| t.content == tab.content)
            .map(|t| t.copy)
            .max()
            .unwrap_or(0)
            + 1;
        self.panes
            .get_mut(&pane)
            .expect("checked")
            .duplicate(index, copy);
        self.focused = pane;
        true
    }

    pub fn cycle(&mut self, forward: bool) {
        self.focused_tabs_mut().cycle(forward);
    }

    /// Move a tab to slot `to` of pane `to_pane` (past the end: last), as a
    /// drop on a tab or a tab strip does. The tab stays active and its new
    /// pane is focused; a pane left empty closes.
    pub fn move_tab(&mut self, from: (PaneId, usize), to_pane: PaneId, to: usize) {
        if !self.panes.contains_key(&to_pane) {
            return;
        }
        if from.0 == to_pane {
            let tabs = self.panes.get_mut(&to_pane).expect("checked");
            if let Some(moved) = tabs.all().get(from.1).map(|t| (t.content.clone(), t.copy)) {
                tabs.move_tab(from.1, to);
                if let Some(i) = tabs.index_of((&moved.0, moved.1)) {
                    tabs.activate(i);
                }
                self.focused = to_pane;
            }
            return;
        }
        let Some(tab) = self.take(from) else {
            return;
        };
        self.panes
            .get_mut(&to_pane)
            .expect("checked")
            .insert(to, tab);
        self.focused = to_pane;
        self.close_if_empty(from.0);
    }

    /// Move a tab into a new pane on `edge` of pane `target`. Nothing
    /// happens when that would leave the target empty (its only tab).
    pub fn split(&mut self, from: (PaneId, usize), target: PaneId, edge: Edge) -> bool {
        if !self.panes.contains_key(&target) || (from.0 == target && self.panes[&target].len() < 2)
        {
            return false;
        }
        let Some(tab) = self.take(from) else {
            return false;
        };
        let mut tabs = Tabs::empty();
        tabs.insert(0, tab);
        self.add_pane(target, edge, tabs);
        self.close_if_empty(from.0);
        true
    }

    /// Keyboard split: the active tab moves into a new pane on `edge`; with
    /// one tab or none, the new pane starts empty. The new pane is focused.
    pub fn split_active(&mut self, edge: Edge) {
        let pane = self.focused;
        let tabs = self.focused_tabs();
        if tabs.len() >= 2 {
            self.split((pane, tabs.active_index()), pane, edge);
        } else if !tabs.is_empty() {
            self.add_pane(pane, edge, Tabs::empty());
        }
    }

    /// Move the focused pane's active tab to the next (or previous) pane;
    /// with one pane, into a new pane on the right.
    pub fn move_active_to_next(&mut self, forward: bool) {
        let pane = self.focused;
        let Some(index) =
            (!self.focused_tabs().is_empty()).then(|| self.focused_tabs().active_index())
        else {
            return;
        };
        if self.count() == 1 {
            self.split((pane, index), pane, Edge::Right);
            return;
        }
        let order = self.order();
        let i = order.iter().position(|p| *p == pane).unwrap_or(0);
        let n = order.len();
        let to = order[if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        }];
        self.move_tab((pane, index), to, usize::MAX);
    }

    /// Back to one pane: every tab, in pane order, with the focused pane's
    /// active tab still active.
    pub fn merge_all(&mut self) {
        let active = self
            .focused_tabs()
            .active()
            .map(|t| (t.content.clone(), t.copy));
        let mut merged = Tabs::empty();
        for pane in self.order() {
            let tabs = self.panes.get_mut(&pane).expect("in the tree");
            while let Some(tab) = tabs.take(0) {
                merged.insert(usize::MAX, tab);
            }
        }
        merged.repair();
        if let Some(i) = active.and_then(|(c, n)| merged.index_of((&c, n))) {
            merged.activate(i);
        }
        let id = self.next_id;
        *self = Self {
            root: Node::Pane(id),
            panes: BTreeMap::from([(id, merged)]),
            focused: id,
            next_id: id + 1,
            // Their panes are gone: they come back in this one.
            closed: std::mem::take(&mut self.closed),
            // Windows of their own stay so.
            popped: std::mem::take(&mut self.popped),
            raise: None,
            places: std::mem::take(&mut self.places),
        };
    }

    /// Set the share of the split at `path` (from the root: `false` = first
    /// side, `true` = second side).
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Some(Node::Split { ratio: r, .. }) = self.root.at_mut(path) {
            *r = clamp_ratio(ratio);
        }
    }

    /// Keep the tabs `keep` says to, with the titles it gives, in every pane
    /// (for a restored layout or a new INI); panes left empty close.
    pub fn retain_retitle(&mut self, mut keep: impl FnMut(&Tab) -> Option<String>) {
        for tabs in self.panes.values_mut() {
            tabs.retain_retitle(&mut keep);
        }
        self.popped.retain_mut(|p| match keep(&p.tab) {
            Some(title) => {
                p.tab.title = title;
                true
            }
            None => false,
        });
        for pane in self.order() {
            self.close_if_empty(pane);
        }
    }

    /// Every tab, in panes or in windows of their own.
    fn every_tab(&self) -> impl Iterator<Item = &Tab> {
        self.panes
            .values()
            .flat_map(|tabs| tabs.all())
            .chain(self.popped.iter().map(|p| &p.tab))
    }

    /// Whether `content` is open, in a pane or a window of its own.
    pub fn is_open(&self, content: &Content) -> bool {
        self.find(content).is_some() || self.popped.iter().any(|p| &p.tab.content == content)
    }

    /// The tabs in windows of their own.
    pub fn popped(&self) -> &[PoppedTab] {
        &self.popped
    }

    /// Put a tab in a window of its own: out of its pane (which closes if
    /// left empty, unless it is the last), where that window was last if
    /// this tab had one before. False if there's no such tab.
    pub fn pop_out(&mut self, pane: PaneId, index: usize) -> bool {
        // A new tab is only somewhere to pick from.
        let poppable = self
            .panes
            .get(&pane)
            .and_then(|tabs| tabs.all().get(index))
            .is_some_and(|t| t.content != Content::NewTab);
        let Some(tab) = poppable.then(|| self.take((pane, index))).flatten() else {
            return false;
        };
        let window = self
            .places
            .iter()
            .position(|p| p.tab.content == tab.content)
            .map(|i| self.places.remove(i))
            .and_then(|p| p.window);
        self.popped.push(PoppedTab { tab, window });
        self.close_if_empty(pane);
        true
    }

    /// Back from its own window into the focused pane, last and active.
    pub fn dock(&mut self, key: &(Content, u32)) -> bool {
        let Some(i) = self.popped.iter().position(|p| &p.key() == key) else {
            return false;
        };
        let popped = self.popped.remove(i);
        let tab = popped.tab.clone();
        self.keep_place(popped);
        let tabs = self.focused_tabs_mut();
        let at = tabs.len();
        tabs.insert(at, tab);
        tabs.activate(at);
        true
    }

    /// Its window closed: the tab goes, and ⌘⇧T brings it back in the
    /// focused pane.
    pub fn close_popped(&mut self, key: &(Content, u32)) -> bool {
        let Some(i) = self.popped.iter().position(|p| &p.key() == key) else {
            return false;
        };
        let popped = self.popped.remove(i);
        let tab = popped.tab.clone();
        self.keep_place(popped);
        let index = self.focused_tabs().len();
        self.remember_closed(self.focused, vec![(index, tab)]);
        true
    }

    /// Remember where a docked or closed tab's window was.
    fn keep_place(&mut self, popped: PoppedTab) {
        if popped.window.is_none() {
            return;
        }
        self.places.retain(|p| p.tab.content != popped.tab.content);
        self.places.push(popped);
        let over = self.places.len().saturating_sub(CLOSED_KEPT);
        self.places.drain(..over);
    }

    /// Where a popped tab's window is now (moved or resized).
    pub fn set_popped_window(
        &mut self,
        key: &(Content, u32),
        window: crate::layout::SavedWindow,
    ) -> bool {
        match self.popped.iter_mut().find(|p| &p.key() == key) {
            Some(p) if p.window != Some(window) => {
                p.window = Some(window);
                true
            }
            _ => false,
        }
    }

    /// A popped tab asked for by [`Panes::open`], whose window is to come
    /// forward; once.
    pub fn take_raise(&mut self) -> Option<(Content, u32)> {
        self.raise.take()
    }

    fn take(&mut self, (pane, index): (PaneId, usize)) -> Option<Tab> {
        self.panes.get_mut(&pane)?.take(index)
    }

    fn add_pane(&mut self, target: PaneId, edge: Edge, tabs: Tabs) {
        let id = self.next_id;
        self.next_id += 1;
        self.panes.insert(id, tabs);
        let (first, second) = if edge.before() {
            (Node::Pane(id), Node::Pane(target))
        } else {
            (Node::Pane(target), Node::Pane(id))
        };
        let mut with = Some(Node::Split {
            axis: edge.axis(),
            ratio: 0.5,
            first: Box::new(first),
            second: Box::new(second),
        });
        self.root.replace(target, &mut with);
        self.focused = id;
    }

    /// Close `pane` if it has no tabs and is not the last pane. The pane
    /// before it (or the first) takes the focus if it had it.
    fn close_if_empty(&mut self, pane: PaneId) -> bool {
        if self.count() < 2 || !self.panes.get(&pane).is_some_and(Tabs::is_empty) {
            return false;
        }
        let order = self.order();
        let i = order.iter().position(|p| *p == pane).unwrap_or(0);
        self.root.remove(pane);
        self.panes.remove(&pane);
        if self.focused == pane {
            let order = self.order();
            self.focused = order[i.saturating_sub(1).min(order.len() - 1)];
        }
        true
    }

    /// A loaded layout made consistent: every pane in the tree has tabs and
    /// every set of tabs a pane, no content is open twice (a closed
    /// dashboard stays closed), ratios are in range and the focus is on a pane.
    fn repair(mut self) -> Self {
        let order = self.order();
        let mut seen = std::collections::HashSet::new();
        let mut unique =
            order.len() == order.iter().collect::<std::collections::HashSet<_>>().len();
        for pane in &order {
            unique &= self.panes.contains_key(pane);
        }
        if !unique || order.is_empty() {
            return Self::default();
        }
        self.panes.retain(|id, _| order.contains(id));
        for pane in &order {
            let tabs = self.panes.get_mut(pane).expect("checked");
            // A duplicated tab is the same content under another copy number:
            // only the same content and copy twice is a stray repeat.
            tabs.retain_retitle(|t| {
                seen.insert((t.content.clone(), t.copy))
                    .then(|| t.title.clone())
            });
            tabs.repair();
        }
        self.popped
            .retain(|p| seen.insert((p.tab.content.clone(), p.tab.copy)));
        for pane in order {
            self.close_if_empty(pane);
        }
        fn fix_ratios(node: &mut Node) {
            if let Node::Split {
                ratio,
                first,
                second,
                ..
            } = node
            {
                *ratio = clamp_ratio(*ratio);
                fix_ratios(first);
                fix_ratios(second);
            }
        }
        fix_ratios(&mut self.root);
        if !self.panes.contains_key(&self.focused) {
            self.focused = self.order()[0];
        }
        self.next_id = self
            .next_id
            .max(self.panes.keys().max().map_or(0, |m| m + 1));
        self
    }

    /// Where a project's layout is kept: `panes/<key>.json` in the app's
    /// data folder.
    pub fn path(app_data: &Path, project_key: &str) -> PathBuf {
        crate::layout::project_file(app_data, "panes", project_key)
    }

    /// The saved layout, made consistent, or one pane when there is none or
    /// it can't be read.
    pub fn load(app_data: &Path, project_key: &str) -> Self {
        std::fs::read_to_string(Self::path(app_data, project_key))
            .ok()
            .and_then(|json| Self::parse(&json))
            .unwrap_or_default()
    }

    /// A saved layout, repaired (PLAN "The app reopens as it was left":
    /// Settings and new tabs come back too, one of each).
    fn parse(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok().map(Self::repair)
    }

    pub fn save(&self, app_data: &Path, project_key: &str) -> std::io::Result<()> {
        let path = Self::path(app_data, project_key);
        std::fs::create_dir_all(path.parent().expect("in a folder"))?;
        let json = serde_json::to_string_pretty(self).expect("panes always serialize");
        std::fs::write(path, json)
    }
}

fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_nan() {
        0.5
    } else {
        ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_tree::Kind;

    fn ini(target: &str) -> Content {
        Content::Ini {
            kind: Kind::Table,
            target: target.into(),
        }
    }

    /// Each pane's tab titles, in pane order; `*` marks the focused pane.
    fn shape(panes: &Panes) -> Vec<String> {
        panes
            .order()
            .into_iter()
            .map(|id| {
                let titles: Vec<_> = panes
                    .tabs(id)
                    .unwrap()
                    .all()
                    .iter()
                    .map(|t| t.title.as_str())
                    .collect();
                let mark = if id == panes.focused() { "*" } else { "" };
                format!("{mark}{}", titles.join(","))
            })
            .collect()
    }

    fn with_tabs(names: &[&str]) -> Panes {
        let mut panes = Panes::default();
        for n in names {
            panes.open(ini(n), *n);
        }
        panes
    }

    #[test]
    fn a_new_tab_takes_a_copy_of_what_is_open_already() {
        let mut panes = with_tabs(&["VE"]);
        // VE moves to a pane of its own, on the right; a new tab on the
        // left takes a copy of it, in its place.
        assert!(panes.split((0, 1), 0, Edge::Right));
        panes.activate(0, 0);
        panes.open_new_tab();
        assert!(panes.fill_new_tab(ini("VE"), "VE"));
        let active = panes.focused_tabs().active().unwrap().clone();
        assert_eq!((active.content, active.copy), (ini("VE"), 1));
        assert_eq!(panes.focused(), 0);
        assert!(panes.active_new_tab().is_none());
        // In this pane already: a third copy, here too.
        panes.open_new_tab();
        assert!(panes.fill_new_tab(ini("VE"), "VE"));
        assert_eq!(panes.focused_tabs().active().unwrap().copy, 2);
        // Open nowhere, or not something with copies: the usual open.
        assert!(!panes.fill_new_tab(ini("AFR"), "AFR"));
        assert!(!panes.fill_new_tab(Content::Dashboard, "Dashboard"));
    }

    #[test]
    fn opening_beside_makes_a_pane_on_the_right_unless_it_is_open() {
        let mut panes = with_tabs(&["VE"]);
        let before = shape(&panes);
        panes.open_beside(ini("AFR"), "AFR");
        assert_eq!(
            shape(&panes),
            [
                before[0].trim_start_matches('*').to_string(),
                "*AFR".to_string()
            ]
        );
        // Open already: its pane is focused, nothing splits.
        panes.focus(panes.order()[0]);
        panes.open_beside(ini("AFR"), "AFR");
        assert_eq!(panes.count(), 2);
        assert_eq!(panes.focused(), panes.order()[1]);
    }

    #[test]
    fn drop_zones_are_the_outer_quarters_and_the_centre() {
        assert_eq!(drop_zone(0.5, 0.5), Zone::Center);
        assert_eq!(drop_zone(0.1, 0.5), Zone::Edge(Edge::Left));
        assert_eq!(drop_zone(0.9, 0.4), Zone::Edge(Edge::Right));
        assert_eq!(drop_zone(0.4, 0.05), Zone::Edge(Edge::Top));
        assert_eq!(drop_zone(0.6, 0.8), Zone::Edge(Edge::Bottom));
        assert_eq!(
            drop_zone(0.05, 0.1),
            Zone::Edge(Edge::Left),
            "corner: the closer edge"
        );
        assert_eq!(drop_zone(0.26, 0.74), Zone::Center);
    }

    #[test]
    fn dropping_a_tab_on_an_edge_splits_and_the_last_tab_out_closes_the_pane() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        assert!(panes.split((0, 2), 0, Edge::Right));
        assert_eq!(shape(&panes), ["Dashboard,VE", "*AFR"]);
        let right = panes.focused();
        assert!(panes.split((0, 0), right, Edge::Bottom));
        assert_eq!(shape(&panes), ["VE", "AFR", "*Dashboard"]);
        assert!(matches!(
            panes.root(),
            Node::Split {
                axis: Axis::Row,
                ..
            }
        ));
        // Dragging the last tab of a pane into another closes the pane.
        let bottom = panes.focused();
        panes.move_tab((bottom, 0), 0, 0);
        assert_eq!(shape(&panes), ["*Dashboard,VE", "AFR"]);
        assert!(
            !panes.split((right, 0), right, Edge::Left),
            "a pane's only tab can't split it"
        );
        assert_eq!(panes.count(), 2);
    }

    #[test]
    fn opening_finds_the_pane_that_has_it_and_new_things_go_to_the_focused_pane() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.split((0, 2), 0, Edge::Right);
        panes.focus(0);
        panes.open(ini("AFR"), "AFR");
        assert_eq!(shape(&panes), ["Dashboard,VE", "*AFR"], "focus moved to it");
        panes.open(ini("Spark"), "Spark");
        assert_eq!(shape(&panes), ["Dashboard,VE", "*AFR,Spark"]);
        assert_eq!(panes.active_content(), Some(&ini("Spark")));
    }

    #[test]
    fn command_w_closes_tabs_then_the_empty_pane_but_never_the_last_pane() {
        let mut panes = with_tabs(&["VE"]);
        panes.split_active(Edge::Right);
        assert_eq!(shape(&panes), ["Dashboard", "*VE"]);
        assert!(panes.close_active());
        assert_eq!(shape(&panes), ["*Dashboard"], "the emptied pane closed");
        panes.split_active(Edge::Bottom);
        assert_eq!(
            shape(&panes),
            ["Dashboard", "*"],
            "one tab: the new pane is empty"
        );
        assert!(panes.close_active());
        assert_eq!(shape(&panes), ["*Dashboard"]);
        assert!(panes.close_active(), "the dashboard closes too");
        assert_eq!(shape(&panes), ["*"]);
        assert!(!panes.close_active(), "never the last pane");
    }

    #[test]
    fn keyboard_moves_and_focus_cycle_through_panes() {
        let mut panes = with_tabs(&["VE", "AFR", "Spark"]);
        panes.move_active_to_next(true);
        assert_eq!(
            shape(&panes),
            ["Dashboard,VE,AFR", "*Spark"],
            "one pane: split right"
        );
        panes.focus(0);
        panes.move_active_to_next(true);
        assert_eq!(shape(&panes), ["Dashboard,VE", "*Spark,AFR"]);
        panes.move_active_to_next(false);
        assert_eq!(shape(&panes), ["*Dashboard,VE,AFR", "Spark"], "backwards");
        panes.focus_next(true);
        assert_eq!(shape(&panes), ["Dashboard,VE,AFR", "*Spark"]);
        panes.focus_next(true);
        assert_eq!(panes.focused(), panes.order()[0], "wraps");
        panes.cycle(false);
        assert_eq!(panes.active_content(), Some(&ini("VE")));
    }

    #[test]
    fn reordering_within_a_pane_keeps_the_moved_tab_active() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.move_tab((0, 2), 0, 0);
        assert_eq!(shape(&panes), ["*AFR,Dashboard,VE"]);
        assert_eq!(panes.active_content(), Some(&ini("AFR")));
    }

    #[test]
    fn merging_puts_every_tab_back_in_one_pane() {
        let mut panes = with_tabs(&["VE", "AFR", "Spark"]);
        panes.split((0, 1), 0, Edge::Left);
        panes.split((0, 2), 0, Edge::Bottom);
        panes.focus(0);
        panes.activate(0, 0);
        panes.merge_all();
        assert_eq!(shape(&panes), ["*VE,Dashboard,AFR,Spark"]);
        assert_eq!(panes.active_content(), Some(&Content::Dashboard));
        assert_eq!(panes.count(), 1);
    }

    #[test]
    fn ratios_stay_in_range_and_paths_find_nested_splits() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.split((0, 1), 0, Edge::Right);
        let right = panes.focused();
        panes.split((0, 1), right, Edge::Bottom);
        panes.set_ratio(&[], 0.02);
        panes.set_ratio(&[true], 0.7);
        panes.set_ratio(&[false, true], 0.3); // a pane, not a split: ignored
        let Node::Split { ratio, second, .. } = panes.root() else {
            panic!()
        };
        assert_eq!(*ratio, MIN_RATIO);
        let Node::Split { ratio, axis, .. } = second.as_ref() else {
            panic!()
        };
        assert_eq!((*ratio, *axis), (0.7, Axis::Column));
    }

    #[test]
    fn a_layout_with_settings_in_every_pane_keeps_one() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.split((0, 2), 0, Edge::Right);
        let mut json: serde_json::Value = serde_json::to_value(&panes).unwrap();
        // An active Settings tab in each pane, as a hand-edited file could
        // have.
        for tabs in json["panes"].as_object_mut().unwrap().values_mut() {
            let list = tabs["tabs"].as_array_mut().unwrap();
            list.push(serde_json::json!({ "content": "Settings", "title": "Settings" }));
            tabs["active"] = serde_json::json!(list.len() - 1);
        }
        let loaded = Panes::parse(&json.to_string()).expect("still loads");
        let settings = loaded
            .order()
            .into_iter()
            .flat_map(|p| loaded.tabs(p).unwrap().all().to_vec())
            .filter(|t| t.content == Content::Settings)
            .count();
        assert_eq!(settings, 1);
        assert!(loaded.find(&ini("VE")).is_some() && loaded.find(&ini("AFR")).is_some());
    }

    #[test]
    fn a_new_tab_opens_last_and_once_per_pane() {
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.open(ini("VE"), "VE");
        panes.open_new_tab();
        let titles: Vec<_> = panes
            .focused_tabs()
            .all()
            .iter()
            .map(|t| t.title.clone())
            .collect();
        assert_eq!(titles.last().map(String::as_str), Some("New Tab"));
        assert_eq!(panes.focused_tabs().active_index(), titles.len() - 1);
        // A second ⌘T brings the same one forward.
        panes.open(ini("VE"), "VE");
        panes.open_new_tab();
        assert_eq!(panes.focused_tabs().len(), titles.len());
        assert_eq!(panes.active_content(), Some(&Content::NewTab));
    }

    #[test]
    fn settings_opens_once_and_comes_back_with_the_layout() {
        let mut panes = with_tabs(&["VE"]);
        let before = shape(&panes);
        panes.open(Content::Settings, "Settings");
        panes.open(ini("AFR"), "AFR");
        panes.open(Content::Settings, "Settings");
        // The second open brought the one Settings tab forward.
        assert_eq!(panes.active_content(), Some(&Content::Settings));
        let json = serde_json::to_string(&panes).unwrap();
        let loaded = Panes::parse(&json).expect("loads");
        assert!(loaded.find(&Content::Settings).is_some());
        assert!(loaded.find(&ini("AFR")).is_some());
        assert_eq!(shape(&loaded), shape(&panes));
        assert_ne!(shape(&loaded), before);
    }

    #[test]
    fn a_new_ini_closes_its_tabs_and_their_panes() {
        let mut panes = with_tabs(&["VE", "AFR", "Keep"]);
        panes.split((0, 1), 0, Edge::Right);
        panes.retain_retitle(|t| match &t.content {
            Content::Ini { target, .. } if target != "Keep" => None,
            _ => Some(t.title.clone()),
        });
        assert_eq!(shape(&panes), ["*Dashboard,Keep"]);
    }

    #[test]
    fn a_saved_layout_comes_back_and_a_broken_one_is_repaired() {
        let dir = std::env::temp_dir().join(format!("lt-panes-{}", std::process::id()));
        let mut panes = with_tabs(&["VE", "AFR"]);
        panes.split((0, 2), 0, Edge::Right);
        panes.set_ratio(&[], 0.6);
        // A duplicated tab comes back too: it is not a stray repeat.
        assert!(panes.duplicate(0, 1));
        panes.save(&dir, "demo/ecu").unwrap();
        assert!(Panes::path(&dir, "demo/ecu").ends_with("demo_ecu.json"));
        assert_eq!(Panes::load(&dir, "demo/ecu"), panes);
        assert_eq!(
            shape(&Panes::load(&dir, "demo/ecu")),
            ["*Dashboard,VE,VE", "AFR"]
        );
        assert_eq!(Panes::load(&dir, "other"), Panes::default());

        // Tabs open twice, a missing dashboard (left closed), an empty
        // pane, a bad ratio, a focus on no pane.
        let mut a = Tabs::empty();
        a.open(ini("VE"), "VE");
        let mut b = Tabs::empty();
        b.open(ini("VE"), "VE twice");
        let broken = Panes {
            root: Node::Split {
                axis: Axis::Row,
                ratio: 7.0,
                first: Box::new(Node::Pane(3)),
                second: Box::new(Node::Split {
                    axis: Axis::Column,
                    ratio: f32::NAN,
                    first: Box::new(Node::Pane(4)),
                    second: Box::new(Node::Pane(5)),
                }),
            },
            panes: BTreeMap::from([(3, a), (4, b), (5, Tabs::empty()), (9, Tabs::default())]),
            focused: 42,
            next_id: 0,
            closed: Vec::new(),
            popped: Vec::new(),
            raise: None,
            places: Vec::new(),
        };
        let fixed = broken.repair();
        assert_eq!(shape(&fixed), ["*VE"]);
        let mut next = fixed.clone();
        next.open(ini("AFR"), "AFR");
        next.split((3, 1), 3, Edge::Right);
        assert!(
            next.focused() != 3 && next.count() == 2,
            "a new pane gets a fresh id"
        );

        let same_pane_twice = Panes {
            root: Node::Split {
                axis: Axis::Row,
                ratio: 0.5,
                first: Box::new(Node::Pane(1)),
                second: Box::new(Node::Pane(1)),
            },
            panes: BTreeMap::from([(1, Tabs::default())]),
            focused: 1,
            next_id: 2,
            closed: Vec::new(),
            popped: Vec::new(),
            raise: None,
            places: Vec::new(),
        };
        assert_eq!(same_pane_twice.repair(), Panes::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn restoring_drops_gone_items_and_renames_the_rest() {
        let mut panes = with_tabs(&["VE", "Old"]);
        panes.split((0, 2), 0, Edge::Right);
        panes.retain_retitle(|t| match &t.content {
            Content::Ini { target, .. } if target == "Old" => None,
            Content::Ini { .. } => Some("VE Table".into()),
            _ => Some(t.title.clone()),
        });
        assert_eq!(shape(&panes), ["*Dashboard,VE Table"]);
        // A closed dashboard isn't brought back.
        let mut closed = with_tabs(&["VE"]);
        closed.close(closed.focused(), 0);
        let closed = closed.repair();
        assert_eq!(shape(&closed), ["*VE"]);
    }

    #[test]
    fn duplicates_are_numbered_across_panes_and_only_for_tables() {
        let mut panes = with_tabs(&["VE"]);
        assert!(panes.duplicate(0, 1));
        assert!(panes.split((0, 2), 0, Edge::Right));
        let right = panes.focused();
        assert!(panes.duplicate(right, 0));
        let copies: Vec<u32> = panes
            .order()
            .into_iter()
            .flat_map(|p| panes.tabs(p).unwrap().all().to_vec())
            .filter(|t| t.title == "VE")
            .map(|t| t.copy)
            .collect();
        assert_eq!(copies, [0, 1, 2]);
        // Opening from the sidebar goes to the first copy.
        panes.open(ini("VE"), "VE");
        assert_eq!(panes.focused_tabs().active().unwrap().copy, 0);
    }

    #[test]
    fn command_w_leaves_a_pinned_tab_and_close_others_focuses_its_pane() {
        let mut panes = with_tabs(&["A", "B"]);
        panes.set_pinned(0, 2, true);
        panes.activate(0, 0);
        assert_eq!(panes.focused_tabs().active().unwrap().title, "B");
        assert!(!panes.close_active(), "pinned");
        assert!(panes.close(0, 0), "its menu still closes it");
        assert_eq!(shape(&panes), ["*Dashboard,A"]);

        let mut panes = with_tabs(&["A", "B", "C"]);
        assert!(panes.split((0, 3), 0, Edge::Right));
        assert!(panes.close_others(0, 1));
        assert_eq!(shape(&panes), ["*A", "C"]);
    }

    #[test]
    fn dragging_within_a_strip_keeps_the_dragged_tab_active_even_when_clamped() {
        let mut panes = with_tabs(&["A", "B"]);
        panes.set_pinned(0, 1, true);
        // A (pinned), Dashboard, B: dropping B on A stops after A.
        panes.move_tab((0, 2), 0, 0);
        let tabs = panes.focused_tabs();
        assert_eq!(tabs.active().unwrap().title, "B");
        assert_eq!(tabs.active_index(), 1);
    }

    #[test]
    fn closed_tabs_reopen_where_they_were() {
        let names = |p: &Panes| -> Vec<String> {
            p.focused_tabs()
                .all()
                .iter()
                .map(|t| t.title.clone())
                .collect()
        };
        let mut panes = Panes::default();
        panes.close(0, 0);
        for n in ["A", "B", "C", "D"] {
            panes.open(ini(n), n);
        }
        panes.closed.clear();
        assert!(!panes.reopen(), "nothing closed yet");
        panes.close(0, 1);
        assert_eq!(names(&panes), ["A", "C", "D"]);
        assert!(panes.reopen());
        assert_eq!(names(&panes), ["A", "B", "C", "D"]);
        assert_eq!(panes.focused_tabs().active_index(), 1, "reopened and shown");

        // Several at once come back one by one, each in its place.
        assert!(panes.close_others(0, 1));
        assert_eq!(names(&panes), ["B"]);
        for _ in 0..3 {
            assert!(panes.reopen());
        }
        assert_eq!(names(&panes), ["A", "B", "C", "D"]);

        // Kept with the layout.
        panes.close(0, 3);
        let json = serde_json::to_string(&panes).unwrap();
        let mut back: Panes = serde_json::from_str(&json).unwrap();
        assert!(back.reopen());
        assert_eq!(names(&back), ["A", "B", "C", "D"]);
    }

    #[test]
    fn a_tab_pops_out_comes_forward_when_opened_and_docks_back() {
        let names = |p: &Panes| -> Vec<String> {
            p.focused_tabs()
                .all()
                .iter()
                .map(|t| t.title.clone())
                .collect()
        };
        let mut panes = Panes::default();
        panes.close(0, 0);
        panes.open(ini("A"), "A");
        panes.open(ini("B"), "B");
        assert!(panes.pop_out(0, 1));
        assert_eq!(names(&panes), ["A"]);
        assert_eq!(panes.popped().len(), 1);
        let key = panes.popped()[0].key();

        // Opening it again brings its window forward, not a second tab.
        panes.open(ini("B"), "B");
        assert_eq!(names(&panes), ["A"]);
        assert_eq!(panes.take_raise(), Some(key.clone()));
        assert_eq!(panes.take_raise(), None, "once");

        // Kept with the layout, with where its window is.
        let place = crate::layout::SavedWindow {
            x: 10.0,
            y: 20.0,
            width: 500.0,
            height: 400.0,
            state: Default::default(),
        };
        assert!(panes.set_popped_window(&key, place));
        let json = serde_json::to_string(&panes).unwrap();
        let mut back = Panes::parse(&json).unwrap();
        assert_eq!(back.popped(), panes.popped());

        // Docked: last and active in the focused pane; popped again, its
        // window goes back where it was.
        assert!(back.dock(&key));
        assert_eq!(names(&back), ["A", "B"]);
        assert_eq!(back.focused_tabs().active_index(), 1);
        assert!(back.pop_out(0, 1));
        assert_eq!(back.popped()[0].window, Some(place));

        // Its window closed: the tab goes, and ⌘⇧T reopens it in a pane.
        assert!(back.close_popped(&key));
        assert!(back.popped().is_empty());
        assert!(back.reopen());
        assert_eq!(names(&back), ["A", "B"]);

        // The last tab of the last pane can pop out: the pane stays, empty.
        let mut one = Panes::default();
        one.close(0, 0);
        one.open(ini("A"), "A");
        assert!(one.pop_out(0, 0));
        assert_eq!(one.count(), 1);
        assert!(one.focused_tabs().is_empty());
    }
}
