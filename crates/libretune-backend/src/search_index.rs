//! Everything in the INI a search can go to (the command palette, ⌘K, and
//! the sidebar's search): what the menus open, every field of their
//! dialogs, the tables and curves drawn inside dialogs, and the live
//! channels. Each [`Findable`] says what it is, where it is, the names and
//! words it can be found by, and how to go there.
//!
//! The INI's conditions are checked against the tune each time the index
//! is read, so something switched off says so, with the condition. The
//! app's own commands and settings are added by the front end, which owns
//! them.

use crate::constant_values::collect_scalar_constant_values;
use crate::{Backend, BackendResult};
use libretune_core::ini::expression::{evaluate, evaluate_display_string, Parser, StringContext};
use libretune_core::ini::{DataType, DialogComponent, EcuDefinition, MenuItem, Shape};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Panels inside panels go this deep at most (an INI can loop).
const MAX_DEPTH: usize = 8;

/// What a findable thing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum FindKind {
    Dialog,
    Table,
    Curve,
    /// A built-in page (`std_realtime`, ...).
    Builtin,
    Help,
    /// A constant in a dialog.
    Field,
    /// A live output channel.
    Channel,
}

/// One thing a search can find.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Findable {
    pub kind: FindKind,
    /// What it's called, as the app shows it.
    pub label: String,
    /// Where it is: the menu path, from the top menu to the entry that
    /// opens it ("Fuel", "VE Table"). Empty for channels.
    pub place: Vec<String>,
    /// The INI names it goes by.
    pub names: Vec<String>,
    /// Other words: units, help, the dialog's own title.
    pub words: Vec<String>,
    /// What to open: the menu entry's target (a dialog, table, curve, page
    /// or help topic), or the channel's name.
    pub target: String,
    /// A field: its constant, to show in the dialog `target` opens.
    pub field: Option<String>,
    pub units: String,
    pub help: Option<String>,
    /// A field's value now, as the dialog shows it.
    pub value: Option<String>,
    /// Switched off by the tune: the condition that isn't met.
    pub off: Option<String>,
    /// Hidden by the tune (the dialog doesn't show it now).
    pub hidden: bool,
}

impl Findable {
    fn new(kind: FindKind, label: String, place: Vec<String>, target: &str) -> Self {
        Self {
            kind,
            label,
            place,
            names: Vec::new(),
            words: Vec::new(),
            target: target.to_string(),
            field: None,
            units: String::new(),
            help: None,
            value: None,
            off: None,
            hidden: false,
        }
    }
}

/// A menu label without its `&` access key.
fn clean(label: &str) -> String {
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

/// A condition as it reads in the INI, without its braces.
fn shown_condition(condition: &str) -> String {
    condition
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .to_string()
}

struct Index<'a> {
    def: &'a EcuDefinition,
    values: &'a HashMap<String, f64>,
    strings: &'a StringContext,
    curves: HashSet<&'a str>,
    out: Vec<Findable>,
    /// Fields, tables and curves already in, so each is listed once, at
    /// the first place it's found.
    seen: HashSet<(FindKind, String)>,
}

impl Index<'_> {
    /// A condition that fails to evaluate counts as met.
    fn holds(&self, condition: &Option<String>) -> bool {
        let Some(c) = condition.as_deref() else {
            return true;
        };
        let Ok(expr) = Parser::new(c).parse() else {
            return true;
        };
        evaluate(&expr, self.values, Some(self.strings))
            .map(|v| v.as_bool())
            .unwrap_or(true)
    }

    /// The first unmet condition of `conditions`, as the INI writes it.
    fn unmet(&self, conditions: &[&Option<String>]) -> Option<String> {
        conditions
            .iter()
            .find(|c| !self.holds(c))
            .and_then(|c| c.as_deref())
            .map(shown_condition)
    }

    fn display(&self, text: &str) -> String {
        if text.contains('{') {
            evaluate_display_string(text, self.values, Some(self.strings))
        } else {
            text.to_string()
        }
    }

    fn table_kind(&self, name: &str) -> FindKind {
        if self.curves.contains(name) {
            FindKind::Curve
        } else {
            FindKind::Table
        }
    }

    fn menu(&mut self, items: &[MenuItem], place: &[String]) {
        for item in items {
            let (label, target, kind, visibility, enabled) = match item {
                MenuItem::Separator => continue,
                MenuItem::SubMenu {
                    label,
                    items,
                    visibility_condition,
                    ..
                } => {
                    if self.holds(visibility_condition) {
                        let mut inner = place.to_vec();
                        inner.push(clean(label));
                        self.menu(items, &inner);
                    }
                    continue;
                }
                MenuItem::Dialog {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => (
                    label,
                    target,
                    FindKind::Dialog,
                    visibility_condition,
                    enabled_condition,
                ),
                MenuItem::Table {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => (
                    label,
                    target,
                    self.table_kind(target),
                    visibility_condition,
                    enabled_condition,
                ),
                MenuItem::Std {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => (
                    label,
                    target,
                    FindKind::Builtin,
                    visibility_condition,
                    enabled_condition,
                ),
                MenuItem::Help {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => (
                    label,
                    target,
                    FindKind::Help,
                    visibility_condition,
                    enabled_condition,
                ),
            };
            // The sidebar leaves hidden entries out; so does the search.
            if !self.holds(visibility) {
                continue;
            }
            let label = clean(label);
            let off = self.unmet(&[enabled]);
            let mut entry = Findable::new(kind, label.clone(), place.to_vec(), target);
            entry.names.push(target.clone());
            entry.off = off.clone();
            match kind {
                FindKind::Table => {
                    if let Some(t) = self.def.tables.get(target.as_str()) {
                        entry.names.extend(t.map_name.iter().cloned());
                        if t.title != label {
                            entry.words.push(t.title.clone());
                        }
                    }
                    self.seen.insert((kind, target.clone()));
                }
                FindKind::Curve => {
                    if let Some(c) = self.def.curves.get(target.as_str()) {
                        if c.title != label {
                            entry.words.push(c.title.clone());
                        }
                    }
                    self.seen.insert((kind, target.clone()));
                }
                FindKind::Help => {
                    if let Some(h) = self.def.help_topics.get(target.as_str()) {
                        entry.words.push(h.title.clone());
                    }
                }
                _ => {}
            }
            let dialog = (kind == FindKind::Dialog)
                .then(|| {
                    self.def
                        .dialogs
                        .get(target.as_str())
                        .cloned()
                        .or_else(|| self.def.std_panel_definition(target))
                })
                .flatten();
            if let Some(d) = &dialog {
                let title = self.display(&d.title);
                if !title.trim().is_empty() && title != label {
                    entry.words.push(title);
                }
            }
            self.out.push(entry);
            if let Some(d) = dialog {
                let mut inner = place.to_vec();
                inner.push(label);
                let mut visited = HashSet::new();
                self.dialog(&d, target, &inner, off, false, &mut visited, 0);
            }
        }
    }

    /// The fields (and tables and curves) of dialog `d`, opened from the
    /// menu entry `target` at `place`. `off` and `hidden` come from the
    /// panels around it.
    #[allow(clippy::too_many_arguments)]
    fn dialog(
        &mut self,
        d: &libretune_core::ini::DialogDefinition,
        target: &str,
        place: &[String],
        off: Option<String>,
        hidden: bool,
        visited: &mut HashSet<String>,
        depth: usize,
    ) {
        if depth > MAX_DEPTH || !visited.insert(d.name.clone()) {
            return;
        }
        use DialogComponent as C;
        for component in &d.components {
            let (label, name, visibility, enabled) = match component {
                C::Field {
                    label,
                    name,
                    visibility_condition,
                    enabled_condition,
                }
                | C::Checkbox {
                    label,
                    name,
                    visibility_condition,
                    enabled_condition,
                    ..
                }
                | C::Slider {
                    label,
                    name,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => (label, name, visibility_condition, enabled_condition),
                C::DisplayOnlyField {
                    label,
                    name: Some(name),
                    visibility_condition,
                    enabled_condition,
                } => (label, name, visibility_condition, enabled_condition),
                C::Panel {
                    name,
                    enabled_condition,
                    visibility_condition,
                    ..
                } => {
                    let Some(inner) = self
                        .def
                        .dialogs
                        .get(name.as_str())
                        .cloned()
                        .or_else(|| self.def.std_panel_definition(name))
                    else {
                        continue;
                    };
                    let hidden = hidden || !self.holds(visibility_condition);
                    let off = off.clone().or_else(|| self.unmet(&[enabled_condition]));
                    self.dialog(&inner, target, place, off, hidden, visited, depth + 1);
                    continue;
                }
                C::Table { name } => {
                    let kind = self.table_kind(name);
                    if self.seen.insert((kind, name.clone())) {
                        let title = match kind {
                            FindKind::Curve => self.def.curves.get(name.as_str()).map(|c| &c.title),
                            _ => self.def.tables.get(name.as_str()).map(|t| &t.title),
                        };
                        let label = title
                            .filter(|t| !t.trim().is_empty())
                            .map_or_else(|| name.clone(), |t| self.display(t));
                        // It opens in a tab of its own; the place says which
                        // dialog shows it.
                        let mut entry = Findable::new(kind, label, place.to_vec(), name);
                        entry.names.push(name.clone());
                        entry.off = off.clone();
                        entry.hidden = hidden;
                        self.out.push(entry);
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(constant) = self.def.constants.get(name.as_str()) else {
                continue;
            };
            if !self.seen.insert((FindKind::Field, name.clone())) {
                continue;
            }
            let shown = self.display(label);
            let shown = shown.trim().trim_start_matches(['#', '!']).trim();
            let label = if !shown.is_empty() {
                shown.to_string()
            } else {
                constant
                    .label
                    .clone()
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| name.clone())
            };
            let enabled = if enabled.is_some() {
                enabled
            } else {
                &constant.visibility_condition
            };
            let mut entry = Findable::new(FindKind::Field, label, place.to_vec(), target);
            entry.field = Some(name.clone());
            entry.names.push(name.clone());
            entry.units = self.display(&constant.units);
            entry.help = constant.help.clone().filter(|h| !h.trim().is_empty());
            entry.words.extend(
                [entry.units.clone()]
                    .into_iter()
                    .chain(entry.help.clone())
                    .filter(|w| !w.trim().is_empty()),
            );
            entry.value = self.value(name, constant);
            entry.off = off.clone().or_else(|| self.unmet(&[enabled]));
            entry.hidden = hidden || !self.holds(visibility);
            self.out.push(entry);
        }
    }

    /// A scalar's value as the dialog shows it: an option's name for a
    /// bits constant, else the number with its units.
    fn value(&self, name: &str, c: &libretune_core::ini::Constant) -> Option<String> {
        if !matches!(c.shape, Shape::Scalar) || matches!(c.data_type, DataType::String) {
            return None;
        }
        let v = *self.values.get(name)?;
        if matches!(c.data_type, DataType::Bits) {
            return c
                .bit_options
                .get(v as usize)
                .map(|s| s.trim().trim_matches('"').to_string());
        }
        Some(libretune_core::table_grid::format_value(v, c.digits))
    }

    fn channels(&mut self) {
        let logged: HashMap<&str, &str> = self
            .def
            .datalog_entries
            .iter()
            .map(|e| (e.channel.as_str(), e.label.as_str()))
            .collect();
        let gauges: HashMap<&str, &str> = self
            .def
            .gauges
            .values()
            .map(|g| (g.channel.as_str(), g.title.as_str()))
            .collect();
        let mut list: Vec<Findable> = self
            .def
            .output_channels
            .iter()
            .map(|(name, ch)| {
                let label = logged
                    .get(name.as_str())
                    .map(|l| l.trim().to_string())
                    .or_else(|| ch.label.clone())
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| name.clone());
                let mut entry = Findable::new(FindKind::Channel, label, Vec::new(), name);
                entry.names.push(name.clone());
                entry.units = self.display(&ch.units);
                entry.words.extend(
                    gauges
                        .get(name.as_str())
                        .map(|t| t.to_string())
                        .into_iter()
                        .chain([entry.units.clone()])
                        .filter(|w| !w.trim().is_empty()),
                );
                entry
            })
            .collect();
        list.sort_by_key(|a| a.label.to_lowercase());
        self.out.extend(list);
    }
}

impl Backend {
    /// Everything in the loaded INI a search can go to, with its
    /// conditions checked against the tune now: the menus' entries in menu
    /// order, each dialog followed by its fields, then the live channels.
    pub async fn search_index(&self) -> BackendResult<Vec<Findable>> {
        let strings = crate::string_context::build_string_context(self).await;
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let values = {
            let cache = self.tune_cache.lock().await;
            let tune = self.current_tune.lock().await;
            collect_scalar_constant_values(def, tune.as_ref(), cache.as_ref())
        };
        let mut index = Index {
            def,
            values: &values,
            strings: &strings,
            curves: def.curves.keys().map(String::as_str).collect(),
            out: Vec::new(),
            seen: HashSet::new(),
        };
        for menu in &def.menus {
            let title = if menu.title.trim().is_empty() {
                &menu.name
            } else {
                &menu.title
            };
            index.menu(&menu.items, &[clean(title)]);
        }
        index.channels();
        Ok(index.out)
    }
}

/// For the sidebar's search: each menu entry's target and the words inside
/// it (its fields' labels and constants, the dialog's own title), so a row
/// is found by what it holds.
pub fn words_by_target(index: &[Findable]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for f in index {
        match f.kind {
            FindKind::Field => out
                .entry(f.target.clone())
                .or_default()
                .extend([f.label.clone()].into_iter().chain(f.names.iter().cloned())),
            FindKind::Dialog | FindKind::Table | FindKind::Curve => out
                .entry(f.target.clone())
                .or_default()
                .extend(f.words.iter().cloned()),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{words_by_target, FindKind, Findable};
    use crate::Backend;

    const INI: &str = r##"
[MegaTune]
signature = "search test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
mode = bits, U08, 0, [0:1], "Off", "INVALID", "On", ""
level = scalar, U08, 1, "ms", 0.1, 0, 0, 25.5, 1
hidden = scalar, U08, 2, "ms", 1, 0, 0, 255, 0
greyed = scalar, U08, 3, "kPa", 1, 0, 0, 255, 0

[SettingContextHelp]
level = "How long the pump primes"

[Menu]
menuDialog = main
    menu = "&Fuel"
        subMenu = outer, "&Outer settings"
        subMenu = std_separator
        subMenu = secret, "Secret", 0, { mode == 2 }
        subMenu = outer, "Gone", { mode == 2 }, {}

[UserDefined]
dialog = inner, "Inner settings"
    field = "Greyed when off", greyed, { mode == 2 }

dialog = secret, "Secret"
    field = "Mode again", mode

dialog = outer, "Outer"
    field = "#Heading"
    field = "Mode", mode
    field = "Prime time", level
    field = "Hidden when off", hidden, { mode == 2 }, {}
    panel = inner, West

[OutputChannels]
rpm = scalar, U16, 0, "rpm", 1, 0
coolant = scalar, U08, 2, "C", 1, -40

[GaugeConfigurations]
cltGauge = coolant, "Coolant temperature", "C", -40, 120, 0, 0, 100, 110, 0, 0
"##;

    async fn index() -> Vec<Findable> {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = Backend::new(crate::testing::RecordingHost::new());
        let def = crate::test_fixtures::parse(INI);
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        // mode 0 (Off), level 4.2 ms.
        cache.load_page(def.constants["mode"].page, {
            let mut p = vec![0; 16];
            p[1] = 42;
            p
        });
        *session.tune_cache.lock().await = Some(cache);
        *session.definition.lock().await = Some(def);
        session.search_index().await.unwrap()
    }

    #[tokio::test]
    async fn menus_dialogs_and_their_fields_with_the_tune_applied() {
        let index = index().await;
        let rows: Vec<String> = index
            .iter()
            .filter(|f| f.kind != FindKind::Channel)
            .map(|f| format!("{:?} {} @ {}", f.kind, f.label, f.place.join(" › ")))
            .collect();
        // The heading isn't a field; "Gone" is hidden by the tune.
        assert_eq!(
            rows,
            [
                "Dialog Outer settings @ Fuel",
                "Field Mode @ Fuel › Outer settings",
                "Field Prime time @ Fuel › Outer settings",
                "Field Hidden when off @ Fuel › Outer settings",
                "Field Greyed when off @ Fuel › Outer settings",
                "Dialog Secret @ Fuel",
            ]
        );
        // The menu entry's first condition switches it off; its field is
        // listed once, where it was found first.
        let secret = index.iter().find(|f| f.label == "Secret").unwrap();
        assert_eq!(secret.off.as_deref(), Some("mode == 2"));
        let field = |name: &str| {
            index
                .iter()
                .find(|f| f.field.as_deref() == Some(name))
                .unwrap()
        };
        let level = field("level");
        assert_eq!(level.target, "outer");
        assert_eq!(level.value.as_deref(), Some("4.2"));
        assert_eq!(level.units, "ms");
        assert_eq!(level.help.as_deref(), Some("How long the pump primes"));
        assert_eq!(field("mode").value.as_deref(), Some("Off"));
        assert!(field("hidden").hidden);
        let greyed = field("greyed");
        assert_eq!(greyed.off.as_deref(), Some("mode == 2"));
        assert!(!greyed.hidden);
        assert!(greyed.words.contains(&"kPa".to_string()));
    }

    #[tokio::test]
    async fn the_sidebar_finds_a_dialog_by_its_fields() {
        let words = words_by_target(&index().await);
        let outer = &words["outer"];
        for w in ["Prime time", "level", "Greyed when off", "Outer"] {
            assert!(outer.contains(&w.to_string()), "{w}");
        }
        assert!(!words.contains_key("rpm"), "channels aren't menu entries");
    }

    #[tokio::test]
    async fn channels_take_their_gauge_title_as_a_word() {
        let index = index().await;
        let channels: Vec<&Findable> = index
            .iter()
            .filter(|f| f.kind == FindKind::Channel)
            .collect();
        assert_eq!(channels.len(), 2);
        let clt = channels.iter().find(|c| c.target == "coolant").unwrap();
        assert_eq!(clt.units, "C");
        assert!(clt.words.contains(&"Coolant temperature".to_string()));
        assert!(clt.place.is_empty());
    }
}
