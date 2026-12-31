//! Find anything: the command palette (⌘K, the title bar's search;
//! `Palette.dc.html`, PLAN "Command palette and the search index").
//!
//! One search over everything the app can go to or do: the INI's dialogs,
//! tables and curves and every field in them, the live channels (the
//! backend's `search_index`), the app's commands (its menus, with their
//! shortcuts) and Settings' topics. Results come in groups, the group with
//! the best match first; ranking is core's `find_anything`, and what was
//! picked lately comes first, also with nothing typed.
//!
//! Enter goes there: a field opens its dialog scrolled to it and lit, a
//! table or dialog opens, a command runs, a channel goes into (or out of)
//! the status bar, a setting opens its Settings section. ⌘Enter (Ctrl+Enter
//! on Windows and Linux) opens it
//! beside the focused pane. Tab narrows the search to one group; `>`
//! before the words searches commands only.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::search_index::{FindKind, Findable};
use libretune_core::find_anything::{self, Candidate, Hit};

use crate::assets::icon;
use crate::look::Lt;
use crate::settings_model::{self, Section};
use crate::theme::text;
use crate::ui::{key_hint, pick_frame, pick_group, pick_row, tag, Tone, PICK_TOP};
use crate::workspace::Workspace;

/// Results shown per group when searching everything; one group, more.
const PER_GROUP: usize = 5;
const PER_SCOPE: usize = 60;
/// The most things picked lately that are remembered.
pub const KEEP_RECENT: usize = 12;

/// What a result is, as the palette groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Fields,
    Tables,
    Dialogs,
    Channels,
    Commands,
    Settings,
}

impl Group {
    /// The groups Tab steps through, after "Everything".
    pub const ALL: [Group; 6] = [
        Group::Fields,
        Group::Tables,
        Group::Dialogs,
        Group::Channels,
        Group::Commands,
        Group::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Fields => "Fields",
            Group::Tables => "Tables",
            Group::Dialogs => "Dialogs",
            Group::Channels => "Live channels",
            Group::Commands => "Commands",
            Group::Settings => "Settings",
        }
    }

    /// One of them, for the side panel's heading.
    fn one(self) -> &'static str {
        match self {
            Group::Fields => "Field",
            Group::Tables => "Table",
            Group::Dialogs => "Dialog",
            Group::Channels => "Live channel",
            Group::Commands => "Command",
            Group::Settings => "Setting",
        }
    }
}

/// Where a result goes.
pub enum Go {
    /// Something in the INI: open it (a field, its dialog at the field); a
    /// channel goes into or out of the status bar.
    Ini(Box<Findable>),
    /// A menu command.
    Command(Box<dyn Action>),
    /// A Settings section.
    Setting(Section),
}

/// One thing the palette can find.
pub struct Entry {
    /// Stable while the INI and the app are the same: remembers it as
    /// picked lately.
    pub key: String,
    pub group: Group,
    pub icon: SharedString,
    pub title: String,
    /// Where it is ("Idle › Closed-loop idle", "View › Panes").
    pub place: String,
    pub names: Vec<String>,
    pub words: Vec<String>,
    /// A command's keys, as this platform shows them.
    pub shortcut: Option<String>,
    /// Why it can't be used now.
    pub off: Option<String>,
    /// More about it: a field's help, a setting's hint.
    pub about: Option<String>,
    pub go: Go,
}

impl Entry {
    /// Something from the backend's index.
    pub fn from_findable(f: Findable) -> Self {
        let group = match f.kind {
            FindKind::Field => Group::Fields,
            FindKind::Table | FindKind::Curve => Group::Tables,
            FindKind::Dialog | FindKind::Builtin | FindKind::Help => Group::Dialogs,
            FindKind::Channel => Group::Channels,
        };
        let icon = match f.kind {
            FindKind::Field => icon::FIELD,
            FindKind::Table => icon::TABLE,
            FindKind::Curve => icon::CURVE,
            FindKind::Dialog => icon::DIALOG,
            FindKind::Builtin => icon::GAUGE,
            FindKind::Help => icon::HELP,
            FindKind::Channel => icon::GAUGE,
        };
        let key = format!(
            "{:?}:{}:{}",
            f.kind,
            f.target,
            f.field.as_deref().unwrap_or("")
        );
        let off = if f.hidden {
            Some(match &f.off {
                Some(c) => format!("Hidden now: needs {c}"),
                None => "Hidden now by another setting".to_string(),
            })
        } else {
            f.off.as_ref().map(|c| format!("Switched off: needs {c}"))
        };
        Self {
            key,
            group,
            icon: icon.into(),
            title: f.label.clone(),
            place: f.place.join(" › "),
            names: f.names.clone(),
            words: f.words.clone(),
            shortcut: None,
            off,
            about: f.help.clone(),
            go: Go::Ini(Box::new(f)),
        }
    }
}

/// The app's commands, from its menus: each with its menu path and keys,
/// and off when it can't run now. Edit's text commands are left out (they
/// act on the field being typed in).
pub fn commands(window: &Window, cx: &App) -> Vec<Entry> {
    let os = cx.platform_info().os;
    let tools = cx
        .try_global::<crate::app_menus::ToolsMenu>()
        .map(|t| t.0.clone())
        .unwrap_or_default();
    let recording = crate::app_menus::recording(cx);
    let menus = crate::app_menus::menus(os, &tools, recording, crate::i18n::language(cx));
    let mut out = Vec::new();
    for menu in &menus {
        walk(&menu.items, &clean(&menu.name), window, cx, &mut out);
    }
    out
}

fn walk(items: &[MenuItem], place: &str, window: &Window, cx: &App, out: &mut Vec<Entry>) {
    for item in items {
        match item {
            MenuItem::Submenu(menu) => {
                let inner = format!("{place} › {}", clean(&menu.name));
                walk(&menu.items, &inner, window, cx, out);
            }
            MenuItem::Action {
                name,
                action,
                os_action,
                disabled,
                ..
            } => {
                if os_action.is_some() {
                    continue;
                }
                let title = clean(name);
                let keys = window
                    .highest_precedence_binding_for_action(action.as_ref())
                    .map(|b| {
                        b.keystrokes()
                            .iter()
                            .map(|k| k.display(cx.platform_info().os).to_string())
                            .collect::<Vec<_>>()
                            .join(" ")
                    });
                let available = !*disabled && window.is_action_available(action.as_ref(), cx);
                out.push(Entry {
                    key: format!("cmd:{place}:{title}"),
                    group: Group::Commands,
                    icon: icon::COMMAND.into(),
                    title,
                    place: place.to_string(),
                    names: vec![action.name().to_string()],
                    words: Vec::new(),
                    shortcut: keys,
                    off: (!available).then(|| "Not available now".to_string()),
                    about: None,
                    go: Go::Command(action.boxed_clone()),
                });
            }
            MenuItem::Separator | MenuItem::SystemMenu(_) => {}
        }
    }
}

/// Settings' topics that are in the app now, by their section.
pub fn settings() -> Vec<Entry> {
    Section::ALL
        .iter()
        .flat_map(|s| settings_model::topics(*s))
        .map(|t| Entry {
            key: format!("set:{}:{}", t.section.label(), t.title),
            group: Group::Settings,
            icon: icon::GENERAL.into(),
            title: t.title.to_string(),
            place: format!("Settings › {}", t.section.label()),
            names: Vec::new(),
            words: t
                .keywords
                .split_whitespace()
                .map(str::to_string)
                .chain([t.hint.to_string()])
                .collect(),
            shortcut: None,
            off: None,
            about: Some(t.hint.to_string()),
            go: Go::Setting(t.section),
        })
        .collect()
}

/// A menu label without its `&` access key.
fn clean(label: &str) -> String {
    crate::menu_tree::clean_label(label)
}

/// A line of the results.
enum Row {
    Heading(&'static str),
    Hit(Rc<Entry>, Hit),
}

pub enum PaletteEvent {
    /// Go to an entry; `beside`: in a new pane beside the focused one.
    Go(Rc<Entry>, bool),
    Close,
}

impl EventEmitter<PaletteEvent> for Palette {}

pub struct Palette {
    workspace: WeakEntity<Workspace>,
    input: Entity<InputState>,
    entries: Vec<Rc<Entry>>,
    /// Keys of what was picked lately, latest first.
    recent: Vec<String>,
    /// Searching one group (Tab), or everything.
    scope: Option<Group>,
    rows: Vec<Row>,
    /// Rows that are results, by their place in `rows`.
    picks: Vec<usize>,
    /// The result Enter goes to, by its place in `picks`.
    selected: usize,
    total: usize,
    list: ScrollHandle,
    _input: Subscription,
}

impl Palette {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        recent: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search fields, tables, channels and commands")
        });
        let sub = cx.subscribe(
            &input,
            |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    this.refresh(cx);
                }
                InputEvent::PressEnter { secondary, .. } => this.go(*secondary, cx),
                _ => {}
            },
        );
        Self {
            workspace,
            input,
            entries: Vec::new(),
            recent,
            scope: None,
            rows: Vec::new(),
            picks: Vec::new(),
            selected: 0,
            total: 0,
            list: ScrollHandle::new(),
            _input: sub,
        }
    }

    /// What it searches. Kept when it's opened again, with what was typed.
    pub fn set_entries(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.entries = entries.into_iter().map(Rc::new).collect();
        self.refresh(cx);
    }

    /// Into the search, its text selected so typing replaces it.
    pub fn start(&mut self, query: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| {
            if let Some(q) = query {
                s.set_value(q.to_string(), window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.refresh(cx);
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// `key` was picked: it comes first next time.
    fn note(&mut self, key: &str) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_string());
        self.recent.truncate(KEEP_RECENT);
    }

    fn query(&self, cx: &App) -> (String, Option<Group>) {
        let typed = self.input.read(cx).value().to_string();
        match typed.trim_start().strip_prefix('>') {
            Some(rest) => (rest.to_string(), Some(Group::Commands)),
            None => (typed, self.scope),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (query, scope) = self.query(cx);
        let entries: Vec<&Rc<Entry>> = self
            .entries
            .iter()
            .filter(|e| scope.is_none_or(|s| e.group == s))
            .collect();
        let candidates: Vec<Candidate> = entries
            .iter()
            .map(|e| Candidate {
                title: &e.title,
                group: &e.place,
                names: &e.names,
                words: &e.words,
                recent: self.recent.iter().position(|k| *k == e.key),
            })
            .collect();
        let hits = find_anything::rank(&query, &candidates);
        self.rows.clear();
        self.picks.clear();
        if query.trim().is_empty() {
            self.total = hits.len();
            if !hits.is_empty() {
                self.rows.push(Row::Heading("Recent"));
            }
            for hit in hits {
                self.picks.push(self.rows.len());
                self.rows.push(Row::Hit(entries[hit.index].clone(), hit));
            }
        } else {
            let per = if scope.is_some() {
                PER_SCOPE
            } else {
                PER_GROUP
            };
            let (groups, total) = find_anything::grouped(hits, |i| entries[i].group, per);
            self.total = total;
            for (group, hits) in groups {
                self.rows.push(Row::Heading(group.label()));
                for hit in hits {
                    self.picks.push(self.rows.len());
                    self.rows.push(Row::Hit(entries[hit.index].clone(), hit));
                }
            }
        }
        self.selected = self.selected.min(self.picks.len().saturating_sub(1));
        cx.notify();
    }

    fn picked(&self) -> Option<&Rc<Entry>> {
        match self.rows.get(*self.picks.get(self.selected)?)? {
            Row::Hit(entry, _) => Some(entry),
            Row::Heading(_) => None,
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.picks.is_empty() {
            return;
        }
        let last = self.picks.len() as isize - 1;
        self.selected = (self.selected as isize + by).clamp(0, last) as usize;
        self.list.scroll_to_item(self.picks[self.selected]);
        cx.notify();
    }

    /// Tab: the next group to search (or back to everything).
    fn next_scope(&mut self, back: bool, cx: &mut Context<Self>) {
        let order: Vec<Option<Group>> = std::iter::once(None)
            .chain(Group::ALL.iter().copied().map(Some))
            .collect();
        let at = order.iter().position(|g| *g == self.scope).unwrap_or(0);
        let n = order.len();
        self.scope = order[if back { (at + n - 1) % n } else { (at + 1) % n }];
        self.selected = 0;
        self.refresh(cx);
    }

    fn go(&mut self, beside: bool, cx: &mut Context<Self>) {
        let Some(entry) = self.picked().cloned() else {
            return;
        };
        self.note(&entry.key);
        cx.emit(PaletteEvent::Go(entry, beside));
    }

    fn go_to(&mut self, pick: usize, beside: bool, cx: &mut Context<Self>) {
        self.selected = pick;
        self.go(beside, cx);
    }

    /// The side panel: what the picked result is and what Enter does.
    fn aside(&self, entry: &Entry, lt: &Lt, cx: &App) -> impl IntoElement {
        let colors = lt.colors;
        let workspace = self.workspace.upgrade();
        let (value, enter) = match &entry.go {
            Go::Ini(f) => match f.kind {
                FindKind::Field => (
                    f.value.clone().map(|v| (v, f.units.clone())),
                    "↵ opens the dialog at this field".to_string(),
                ),
                FindKind::Channel => {
                    let (text, shown) = workspace.as_ref().map_or_else(
                        || (String::new(), false),
                        |w| {
                            let w = w.read(cx);
                            (w.live_text(&f.target, cx), w.in_status_bar(&f.target))
                        },
                    );
                    (
                        Some((text, String::new())),
                        if shown {
                            "↵ takes it out of the status bar".to_string()
                        } else {
                            "↵ adds it to the status bar".to_string()
                        },
                    )
                }
                FindKind::Table | FindKind::Curve => (None, "↵ opens it in a tab".to_string()),
                _ => (None, "↵ opens it".to_string()),
            },
            Go::Command(_) => (None, "↵ runs it".to_string()),
            Go::Setting(section) => (None, format!("↵ opens Settings › {}", section.label())),
        };
        v_flex()
            .w(px(290.))
            .flex_shrink_0()
            .border_l_1()
            .border_color(colors.border)
            .p(px(16.))
            .gap(px(10.))
            .child(
                div()
                    .text_size(lt.text(text::TINY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.faint)
                    .child(entry.group.one().to_uppercase()),
            )
            .child(
                div()
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(entry.title.clone()),
            )
            .when(!entry.place.is_empty(), |c| {
                c.child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(entry.place.clone()),
                )
            })
            .when_some(value.filter(|(v, _)| !v.is_empty()), |c, (v, units)| {
                c.child(
                    h_flex()
                        .h(px(32.))
                        .px(px(10.))
                        .justify_between()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.bg)
                        .child(div().font_family(text::NUM_FONT).child(v))
                        .child(div().text_color(colors.muted).child(units)),
                )
            })
            .when_some(entry.shortcut.clone(), |c, keys| {
                c.child(
                    div()
                        .font_family(text::NUM_FONT)
                        .text_color(colors.muted)
                        .child(keys),
                )
            })
            .when_some(entry.off.clone(), |c, off| {
                c.child(h_flex().child(tag(off, Tone::Warn, lt)))
            })
            .when_some(entry.about.clone(), |c, about| {
                c.child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .line_height(relative(1.5))
                        .child(about),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(enter),
            )
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let (query, scope) = self.query(cx);
        let searching = !query.trim().is_empty();
        let selected_row = self.picks.get(self.selected).copied();
        let rows = self.rows.iter().enumerate().map(|(i, row)| match row {
            Row::Heading(label) => pick_group(*label, &lt).into_any_element(),
            Row::Hit(entry, hit) => {
                let pick = self.picks.iter().position(|p| *p == i).unwrap_or(0);
                let detail = match (&entry.go, &hit.via) {
                    (Go::Ini(f), _) if f.kind == FindKind::Channel => self
                        .workspace
                        .upgrade()
                        .map(|w| w.read(cx).live_text(&f.target, cx))
                        .unwrap_or_default(),
                    (_, Some(via)) if searching => format!("{} · “{via}”", entry.place),
                    _ => entry.place.clone(),
                };
                pick_row(
                    ("pick", i),
                    entry.icon.clone(),
                    entry.title.clone(),
                    hit.marks.clone(),
                    detail,
                    selected_row == Some(i),
                    entry.off.is_some(),
                    &lt,
                )
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.go_to(pick, e.modifiers().secondary(cx), cx)
                }))
                .into_any_element()
            }
        });
        let empty = self.rows.is_empty().then(|| {
            div()
                .px(px(18.))
                .py(px(16.))
                .text_color(colors.muted)
                .child(if searching {
                    format!("Nothing matches “{}”.", query.trim())
                } else {
                    "Type to search fields, tables, channels, commands and settings.".to_string()
                })
        });
        let count = if searching {
            format!("{} of {} results", self.picks.len(), fmt_count(self.total))
        } else {
            format!("{} things to search", fmt_count(self.entries.len()))
        };
        let aside = self.picked().map(|e| self.aside(e, &lt, cx));
        let secondary = if cx.platform_info().os == OperatingSystem::Mac {
            "⌘"
        } else {
            "Ctrl"
        };
        let opens_in_tab = self.picked().is_some_and(|e| match &e.go {
            Go::Ini(f) => f.kind != FindKind::Channel,
            _ => false,
        });
        div()
            .id("palette-layer")
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .pt(px(PICK_TOP))
            .px(px(20.))
            .bg(colors.bg.opacity(0.45))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Close)),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let shift = event.keystroke.modifiers.shift;
                match event.keystroke.key.as_str() {
                    "down" => this.step(1, cx),
                    "up" => this.step(-1, cx),
                    "pagedown" => this.step(8, cx),
                    "pageup" => this.step(-8, cx),
                    "tab" => this.next_scope(shift, cx),
                    "escape" => cx.emit(PaletteEvent::Close),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                pick_frame(&lt)
                    .id("palette")
                    .max_h(px(620.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .h(px(54.))
                            .flex_shrink_0()
                            .px(px(18.))
                            .gap(px(10.))
                            .border_b_1()
                            .border_color(colors.border)
                            .child(
                                Icon::empty()
                                    .path(icon::SEARCH)
                                    .size(px(18.))
                                    .text_color(colors.muted),
                            )
                            .child(
                                Input::new(&self.input)
                                    .appearance(false)
                                    .text_size(lt.text(text::TITLE))
                                    .flex_1(),
                            )
                            .child(
                                div()
                                    .id("palette-scope")
                                    .flex_shrink_0()
                                    .h(px(24.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(12.))
                                    .border_1()
                                    .border_color(colors.border_strong)
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(colors.raised))
                                    .child(scope.map_or("Everything", Group::label))
                                    .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                                        this.next_scope(e.modifiers().shift, cx)
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .items_stretch()
                            .child(
                                div()
                                    .id("palette-results")
                                    .flex_1()
                                    .min_w_0()
                                    .min_h(px(120.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.list)
                                    .pb(px(8.))
                                    .children(rows)
                                    .children(empty),
                            )
                            .children(aside),
                    )
                    .child(
                        h_flex()
                            .h(px(40.))
                            .flex_shrink_0()
                            .px(px(18.))
                            .gap(px(18.))
                            .border_t_1()
                            .border_color(colors.border)
                            .bg(colors.chrome)
                            .child(key_hint(&["↑", "↓"], "Move", &lt))
                            .child(key_hint(&["↵"], "Open", &lt))
                            .when(opens_in_tab, |f| {
                                f.child(key_hint(&[secondary, "↵"], "Open beside", &lt))
                            })
                            .child(key_hint(&["tab"], "Narrow", &lt))
                            .child(
                                div()
                                    .ml_auto()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.faint)
                                    .child(count),
                            )
                            .child(key_hint(&["esc"], "Close", &lt)),
                    ),
            )
    }
}

/// A count with thin spaces between thousands, as the board shows it.
fn fmt_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fmt_count, settings, Entry, Group};
    use libretune_backend::search_index::{FindKind, Findable};

    #[test]
    fn counts_get_thin_spaces_between_thousands() {
        assert_eq!(fmt_count(7), "7");
        assert_eq!(fmt_count(1284), "1\u{202f}284");
        assert_eq!(fmt_count(1_000_000), "1\u{202f}000\u{202f}000");
    }

    #[test]
    fn settings_topics_that_exist_are_entries_in_their_section() {
        let all = settings();
        assert!(!all.is_empty());
        assert!(all.iter().all(|e| e.group == Group::Settings));
        assert!(all.iter().all(|e| e.place.starts_with("Settings › ")));
    }

    #[test]
    fn a_hidden_or_switched_off_field_says_why() {
        let field = |off: Option<&str>, hidden: bool| Findable {
            kind: FindKind::Field,
            label: "Target RPM".into(),
            place: vec!["Idle".into(), "Closed-loop idle".into()],
            names: vec!["idleRpm".into()],
            words: Vec::new(),
            target: "idleSettings".into(),
            field: Some("idleRpm".into()),
            units: "rpm".into(),
            help: None,
            value: Some("850".into()),
            off: off.map(str::to_string),
            hidden,
        };
        let on = Entry::from_findable(field(None, false));
        assert_eq!(on.group, Group::Fields);
        assert_eq!(on.place, "Idle › Closed-loop idle");
        assert!(on.off.is_none());
        assert_eq!(
            Entry::from_findable(field(Some("idleMode == 2"), false))
                .off
                .as_deref(),
            Some("Switched off: needs idleMode == 2")
        );
        assert_eq!(
            Entry::from_findable(field(Some("idleMode == 2"), true))
                .off
                .as_deref(),
            Some("Hidden now: needs idleMode == 2")
        );
    }
}
