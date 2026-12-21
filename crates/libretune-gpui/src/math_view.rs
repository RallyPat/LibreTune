//! The math channels tab (Tools › Math Channels…): channels the user
//! defines by a formula over the ECU's own, saved with the project. The
//! list on the left, the one open on the right: name, unit, decimals, the
//! formula (completion from the ECU's channels and the functions, unknown
//! names underlined), its value now and over the last 30 s, and where it's
//! used.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{
    CompletionProvider, Editor, EditorState, InputEvent, InputState, Rope, RopeExt as _,
};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::project::{
    formula_completions, formula_names, recent_trace, UserMathChannel, MATH_FUNCTIONS,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Documentation, TextEdit,
};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, icon_path_button, line_plot, primary_button, section_box, section_header, side_edge,
    tag, text_field, warn_note, LineLook, LinePlot, PlotLine, SideColumn, SideDrag, SideFold, Tone,
};

/// How the tab was left (`ViewState.math`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedMath {
    /// The channel open in the editor; none for a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// What the fields held when they differed from the channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

/// The editor's fields, as typed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub name: String,
    pub units: String,
    pub digits: String,
    pub formula: String,
}

impl Draft {
    fn of(c: &UserMathChannel) -> Self {
        Self {
            name: c.name.clone(),
            units: c.units.clone(),
            digits: c.digits.map(|d| d.to_string()).unwrap_or_default(),
            formula: c.expression.clone(),
        }
    }
}

/// What the formula check said.
#[derive(Debug, Clone, PartialEq)]
struct Check {
    ok: bool,
    message: String,
    unknown: Vec<String>,
}

/// The stretch the graph shows.
const SPAN: f64 = 30.0;
/// The list's width when first shown.
const LIST_WIDTH: f32 = 300.0;
/// The gap between the list and the editor.
const GAP: f32 = 0.0;
/// How often an edited formula is evaluated for its preview.
const PREVIEW_EVERY: Duration = Duration::from_millis(500);
/// The pause after typing before the formula is checked.
const CHECK_AFTER: Duration = Duration::from_millis(250);

pub struct MathView {
    backend: BackendHandle,
    saved: SavedMath,
    channels: Vec<UserMathChannel>,
    loaded: bool,
    /// The ECU's channels and the math channels: (name, label · units), for
    /// completion.
    known: Rc<RefCell<Vec<(String, String)>>>,
    name: Option<Entity<InputState>>,
    units: Option<Entity<InputState>>,
    digits: Option<Entity<InputState>>,
    formula: Option<Entity<EditorState>>,
    /// The fields need filling from `saved` (it takes a window).
    fill: bool,
    /// Set while the fields are filled, so that isn't typing.
    filling: bool,
    focused: Option<&'static str>,
    check: Option<Check>,
    check_seq: u64,
    /// Where the open channel is used.
    uses: Vec<String>,
    /// The edited formula's value now, or why there is none.
    preview: Option<Result<f64, String>>,
    /// Each saved channel's recent values, from the live stream.
    history: HashMap<String, VecDeque<(Instant, f64)>>,
    /// The edited formula's recent values.
    draft_history: VecDeque<(Instant, f64)>,
    values: HashMap<String, f64>,
    problem: Option<String>,
    said: Option<String>,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    _preview: Task<()>,
    _subs: Vec<Subscription>,
}

/// What the tab tells the workspace.
pub enum MathEvent {
    /// A channel was saved, renamed, deleted or imported: other views'
    /// channel lists are stale.
    Changed,
}

impl EventEmitter<MathEvent> for MathView {}

impl MathView {
    pub fn new(backend: BackendHandle, saved: Option<SavedMath>, cx: &mut Context<Self>) -> Self {
        let mut saved = saved.unwrap_or_default();
        if saved.side.width == SideColumn::default().width && saved.side == SideColumn::default() {
            saved.side.width = LIST_WIDTH;
        }
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PREVIEW_EVERY).await;
            if this.update(cx, |this, cx| this.preview_tick(cx)).is_err() {
                return;
            }
        });
        let mut view = Self {
            backend,
            saved,
            channels: Vec::new(),
            loaded: false,
            known: Rc::new(RefCell::new(Vec::new())),
            name: None,
            units: None,
            digits: None,
            formula: None,
            fill: true,
            filling: false,
            focused: None,
            check: None,
            check_seq: 0,
            uses: Vec::new(),
            preview: None,
            history: HashMap::new(),
            draft_history: VecDeque::new(),
            values: HashMap::new(),
            problem: None,
            said: None,
            side_drag: None,
            side_fold: SideFold::default(),
            _preview: poll,
            _subs: Vec::new(),
        };
        view.reload(cx);
        view
    }

    pub fn saved_state(&self, cx: &App) -> SavedMath {
        let mut saved = self.saved.clone();
        saved.draft = self.dirty(cx).then(|| self.draft(cx));
        saved
    }

    /// Read the channels (and the names completion offers) again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let channels = b.get_math_channels().await.unwrap_or_default();
            let known = b.get_available_channels().await.unwrap_or_default();
            (channels, known)
        });
        cx.spawn(async move |this, cx| {
            let Ok((channels, known)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                *this.known.borrow_mut() = known
                    .into_iter()
                    .map(|c| {
                        let label = c.label.unwrap_or_default();
                        let detail = match (label.is_empty(), c.units.is_empty()) {
                            (false, false) => format!("{label} · {}", c.units),
                            (false, true) => label,
                            (true, false) => c.units,
                            (true, true) => String::new(),
                        };
                        (c.name, detail)
                    })
                    .collect();
                let first_load = !this.loaded;
                this.channels = channels;
                this.loaded = true;
                // Open the first when none is, or the open one went.
                let gone = this
                    .saved
                    .open
                    .as_ref()
                    .is_some_and(|n| !this.channels.iter().any(|c| &c.name == n));
                if gone || (first_load && this.saved.open.is_none() && this.saved.draft.is_none()) {
                    this.saved.open = this.channels.first().map(|c| c.name.clone());
                    this.saved.draft = None;
                    this.fill = true;
                }
                if first_load {
                    this.fill = true;
                }
                this.read_uses(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn open_channel(&self) -> Option<&UserMathChannel> {
        let name = self.saved.open.as_ref()?;
        self.channels.iter().find(|c| &c.name == name)
    }

    fn draft(&self, cx: &App) -> Draft {
        let read = |i: &Option<Entity<InputState>>| {
            i.as_ref()
                .map(|i| i.read(cx).value().to_string())
                .unwrap_or_default()
        };
        if self.name.is_none() {
            // Not drawn yet: what it will be filled with.
            return self
                .saved
                .draft
                .clone()
                .or_else(|| self.open_channel().map(Draft::of))
                .unwrap_or_default();
        }
        Draft {
            name: read(&self.name),
            units: read(&self.units),
            digits: read(&self.digits),
            formula: self
                .formula
                .as_ref()
                .map(|f| f.read(cx).value().to_string())
                .unwrap_or_default(),
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let draft = self.draft(cx);
        match self.open_channel() {
            Some(c) => draft != Draft::of(c),
            None => draft != Draft::default(),
        }
    }

    /// The formula in the fields differs from the saved one (or it's new),
    /// so its value comes from previews, not the live stream.
    fn formula_edited(&self, cx: &App) -> bool {
        let formula = self.draft(cx).formula;
        match self.open_channel() {
            Some(c) => formula.trim() != c.expression.trim(),
            None => true,
        }
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.name.is_some() {
            return;
        }
        let mut field = |placeholder: &str, which: &'static str, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            self._subs.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, e: &InputEvent, _, cx| match e {
                    InputEvent::Change => {
                        if !this.filling {
                            this.problem = None;
                            this.said = None;
                        }
                        cx.notify();
                    }
                    InputEvent::Focus => {
                        this.focused = Some(which);
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        if this.focused == Some(which) {
                            this.focused = None;
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ));
            input
        };
        self.name = Some(field("lambdaError", "name", cx));
        self.units = Some(field("none", "units", cx));
        self.digits = Some(field("auto (2)", "digits", cx));
        let formula = cx.new(|cx| {
            // Lua's highlighter reads a formula well enough (names, numbers,
            // calls), and the editor underlines unknown names only with one.
            EditorState::new(window, cx)
                .language("lua")
                .line_number(false)
                .soft_wrap(true)
                .folding(false)
                .searchable(false)
                .placeholder("(afr - afrTarget) / 14.7")
        });
        formula.update(cx, |e, _| {
            e.lsp_mut().completion_provider = Some(Rc::new(FormulaHelp {
                known: self.known.clone(),
            }));
        });
        self._subs.push(cx.subscribe_in(
            &formula,
            window,
            |this, _, e: &InputEvent, _, cx| match e {
                InputEvent::Change => {
                    if !this.filling {
                        this.problem = None;
                        this.said = None;
                    }
                    this.draft_history.clear();
                    this.preview = None;
                    this.check_soon(cx);
                    cx.notify();
                }
                InputEvent::Focus => {
                    this.focused = Some("formula");
                    cx.notify();
                }
                InputEvent::Blur => {
                    if this.focused == Some("formula") {
                        this.focused = None;
                    }
                    cx.notify();
                }
                _ => {}
            },
        ));
        self.formula = Some(formula);
    }

    /// Put the open channel (or the draft left) in the fields.
    fn fill_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fill || self.name.is_none() || !self.loaded {
            return;
        }
        self.fill = false;
        let draft = self
            .saved
            .draft
            .take()
            .or_else(|| self.open_channel().map(Draft::of))
            .unwrap_or_default();
        self.filling = true;
        for (input, value) in [
            (&self.name, &draft.name),
            (&self.units, &draft.units),
            (&self.digits, &draft.digits),
        ] {
            if let Some(input) = input {
                input.update(cx, |i, cx| i.set_value(value.clone(), window, cx));
            }
        }
        if let Some(formula) = &self.formula {
            formula.update(cx, |e, cx| e.set_value(draft.formula.clone(), window, cx));
        }
        self.filling = false;
        self.check = None;
        self.preview = None;
        self.draft_history.clear();
        self.check_soon(cx);
    }

    /// Check the formula after a pause in typing.
    fn check_soon(&mut self, cx: &mut Context<Self>) {
        self.check_seq += 1;
        let seq = self.check_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if this.check_seq == seq {
                    this.check_now(cx);
                }
            });
        })
        .detach();
    }

    fn check_now(&mut self, cx: &mut Context<Self>) {
        let formula = self.draft(cx).formula;
        if formula.trim().is_empty() {
            self.check = None;
            self.underline(&[], cx);
            cx.notify();
            return;
        }
        let read = self
            .backend
            .run(move |b| async move { b.check_math_expression(formula).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(found)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let check = Check {
                    ok: found.syntax_ok,
                    message: found.message,
                    unknown: found.unknown_variables,
                };
                let unknown = check.unknown.clone();
                this.check = Some(check);
                this.underline(&unknown, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Underline the names in the formula that read nothing.
    fn underline(&mut self, unknown: &[String], cx: &mut Context<Self>) {
        let Some(formula) = &self.formula else {
            return;
        };
        let unknown = unknown.to_vec();
        formula.update(cx, |e, cx| {
            let rope = e.text().clone();
            let src = rope.to_string();
            if let Some(set) = e.diagnostics_mut() {
                set.reset(&rope);
                for (range, name) in formula_names(&src) {
                    if unknown.iter().any(|u| u == name) {
                        let at = rope.offset_to_position(range.start)
                            ..rope.offset_to_position(range.end);
                        set.push(
                            Diagnostic::new(
                                at,
                                format!("No channel or constant is called {name}: it reads 0."),
                            )
                            .with_severity(DiagnosticSeverity::Warning),
                        );
                    }
                }
            }
            cx.notify();
        });
    }

    fn read_uses(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.saved.open.clone() else {
            self.uses.clear();
            return;
        };
        let read = self
            .backend
            .run(move |b| async move { b.math_channel_uses(name).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(uses)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.uses = uses;
                cx.notify();
            });
        })
        .detach();
    }

    /// Live values: each saved channel's history grows.
    pub fn set_live(&mut self, values: &HashMap<String, f64>, cx: &mut Context<Self>) {
        let now = Instant::now();
        for c in &self.channels {
            if let Some(v) = values.get(&c.name) {
                let h = self.history.entry(c.name.clone()).or_default();
                h.push_back((now, *v));
                while h
                    .front()
                    .is_some_and(|(t, _)| now.duration_since(*t).as_secs_f64() > SPAN)
                {
                    h.pop_front();
                }
            }
        }
        self.values = values.clone();
        cx.notify();
    }

    /// An edited formula is evaluated now and then, for its value and graph.
    fn preview_tick(&mut self, cx: &mut Context<Self>) {
        if !self.loaded || !self.formula_edited(cx) {
            return;
        }
        let formula = self.draft(cx).formula;
        if formula.trim().is_empty() || self.check.as_ref().is_some_and(|c| !c.ok) {
            return;
        }
        let read = self
            .backend
            .run(move |b| async move { b.preview_math_expression(formula).await });
        cx.spawn(async move |this, cx| {
            let Ok(found) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let now = Instant::now();
                this.preview =
                    Some(match found {
                        Ok(p) => match p.value {
                            Some(v) => {
                                this.draft_history.push_back((now, v));
                                while this.draft_history.front().is_some_and(|(t, _)| {
                                    now.duration_since(*t).as_secs_f64() > SPAN
                                }) {
                                    this.draft_history.pop_front();
                                }
                                Ok(v)
                            }
                            None => Err(p.note.unwrap_or_else(|| "No value yet.".into())),
                        },
                        Err(e) => Err(e.to_string()),
                    });
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.saved.open == name && name.is_some() {
            return;
        }
        self.saved.open = name;
        self.saved.draft = None;
        self.fill = true;
        self.problem = None;
        self.said = None;
        self.uses.clear();
        self.read_uses(cx);
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.saved.draft = None;
        self.fill = true;
        self.problem = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let digits = match draft.digits.trim() {
            "" => None,
            d => match d.parse::<u8>() {
                Ok(n) if n <= 6 => Some(n),
                _ => {
                    self.problem = Some("Decimals is a whole number from 0 to 6.".into());
                    cx.notify();
                    return;
                }
            },
        };
        let mut channel = UserMathChannel::new(
            draft.name.trim().to_string(),
            draft.units.trim().to_string(),
            draft.formula.trim().to_string(),
        );
        channel.digits = digits;
        let previous = self.saved.open.clone();
        let name = channel.name.clone();
        let done = self
            .backend
            .run(move |b| async move { b.save_math_channel(previous, channel).await });
        cx.spawn(async move |this, cx| {
            let result = match done.await {
                Ok(r) => r.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    if let Some(old) = this.saved.open.take() {
                        if old != name {
                            if let Some(h) = this.history.remove(&old) {
                                this.history.insert(name.clone(), h);
                            }
                        }
                    }
                    this.saved.open = Some(name.clone());
                    this.saved.draft = None;
                    this.said = Some(format!("Saved {name}."));
                    this.reload(cx);
                    cx.emit(MathEvent::Changed);
                    cx.notify();
                }
                Err(e) => {
                    this.problem = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.saved.open.clone() else {
            return;
        };
        let used = if self.uses.is_empty() {
            "Nothing else uses it.".to_string()
        } else {
            format!(
                "It's used in: {}. Those read 0 once it's gone.",
                self.uses.join(", ")
            )
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete {name}?"),
            Some(&used),
            &["Delete", "Cancel"],
            cx,
        );
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let gone = name.clone();
            let done = backend
                .run(move |b| async move { b.delete_math_channel(gone).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(Ok(())) => {
                        this.history.remove(&name);
                        this.saved.open = None;
                        this.saved.draft = None;
                        this.said = Some(format!("Deleted {name}."));
                        // reload opens the first that's left.
                        this.loaded = false;
                        this.reload(cx);
                        cx.emit(MathEvent::Changed);
                    }
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let dir = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&dir, Some("Math channels.json"));
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let done = backend
                .run(move |b| async move { b.export_math_channels(path).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(Ok(n)) => this.said = Some(format!("Exported {}.", plural(n, "channel"))),
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let done = backend
                .run(move |b| async move { b.import_math_channels(path).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(Ok((n, refused))) => {
                        let mut said = format!("Imported {}.", plural(n, "channel"));
                        if !refused.is_empty() {
                            said.push_str(&format!(
                                " Left out, their formulas don't read: {}.",
                                refused.join(", ")
                            ));
                        }
                        this.said = Some(said);
                        this.reload(cx);
                        cx.emit(MathEvent::Changed);
                    }
                    Ok(Err(e)) => this.problem = Some(e.to_string()),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn new_channel(&mut self, cx: &mut Context<Self>) {
        self.pick(None, cx);
        self.fill = true;
    }

    fn toggle_side(&mut self, cx: &mut Context<Self>) {
        crate::ui::fold_side(
            &mut self.saved.side,
            &mut self.side_fold,
            |v: &mut Self| &mut v.side_fold,
            cx,
        );
    }

    /// A channel's value as shown: its decimals (2 when unset) and unit.
    fn shown(value: f64, digits: Option<u8>, units: &str) -> String {
        let n = format!("{:.*}", digits.unwrap_or(2) as usize, value);
        let n = if value > 0.0 && !n.starts_with('-') {
            n
        } else {
            n.replacen('-', "−", 1)
        };
        if units.is_empty() {
            n
        } else {
            format!("{n} {units}")
        }
    }

    fn list(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let rows = self.channels.iter().enumerate().map(|(i, c)| {
            let on = self.saved.open.as_ref() == Some(&c.name);
            let value = self
                .values
                .get(&c.name)
                .map(|v| Self::shown(*v, c.digits, &c.units))
                .unwrap_or_else(|| "—".into());
            let name = c.name.clone();
            v_flex()
                .id(("math-row", i))
                .px(px(14.))
                .py(px(10.))
                .gap(px(2.))
                .border_b_1()
                .border_color(colors.border)
                .cursor_pointer()
                .when(on, |r| r.bg(colors.accent_tint))
                .when(!on, |r| r.hover(|r| r.bg(colors.raised)))
                .child(
                    h_flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child(c.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.muted)
                                .child(value),
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child(c.expression.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick(Some(name.clone()), cx)))
        });
        let new_row = self.saved.open.is_none().then(|| {
            v_flex()
                .px(px(14.))
                .py(px(10.))
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.accent_tint)
                .child(
                    div()
                        .text_size(lt.text(text::ROW))
                        .font_weight(FontWeight::MEDIUM)
                        .child("New channel"),
                )
        });
        v_flex()
            .size_full()
            .bg(colors.panel)
            .border_r_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .h(px(50.))
                    .flex_shrink_0()
                    .pl(px(14.))
                    .pr(px(8.))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_size(lt.text(text::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Math channels"),
                    )
                    .child(div().ml(px(4.)).child(tag(
                        self.channels.len().to_string(),
                        Tone::Neutral,
                        lt,
                    )))
                    .child(div().flex_1())
                    .child(
                        icon_path_button(
                            "math-import",
                            icon::IMPORT,
                            "Import channels from a file…",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                    )
                    .child(
                        icon_path_button(
                            "math-export",
                            icon::DOWNLOAD,
                            "Export the channels to a file…",
                        )
                        .disabled(self.channels.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                    )
                    .child(
                        icon_path_button("math-hide", icon::SIDEBAR_LEFT, "Hide the list")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                    ),
            )
            .child(
                div()
                    .id("math-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .children(new_row)
                    .child(
                        div()
                            .px(px(14.))
                            .py(px(12.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .line_height(relative(1.5))
                            .child(
                                "Saved with the project. Each works like an ECU channel: on \
                                 gauges, in logs and in AutoTune filters.",
                            ),
                    ),
            )
            .child(
                div().flex_shrink_0().p(px(12.)).child(
                    button("math-new", "New channel")
                        .icon(Icon::empty().path(icon::ADD))
                        .w_full()
                        .on_click(cx.listener(|this, _, _, cx| this.new_channel(cx))),
                ),
            )
    }

    fn labelled(label: &'static str, field: impl IntoElement, lt: &Lt) -> Div {
        v_flex()
            .gap(px(6.))
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(lt.colors.muted)
                    .child(label),
            )
            .child(field)
    }

    fn check_line(&self, lt: &Lt) -> Div {
        let colors = lt.colors;
        let (color, icon_path, words) = match &self.check {
            None => (colors.muted, None, String::new()),
            Some(c) if !c.ok => (colors.danger, Some(icon::WARNING), c.message.clone()),
            Some(c) if !c.unknown.is_empty() => (
                colors.warn,
                Some(icon::WARNING),
                format!(
                    "Not in this ECU's definition: {}. Each reads 0.",
                    c.unknown.join(", ")
                ),
            ),
            Some(_) => (
                colors.ok,
                Some(icon::CHECK),
                "Every name is a channel or constant of this ECU.".into(),
            ),
        };
        let functions = MATH_FUNCTIONS
            .iter()
            .take(6)
            .map(|(n, _)| *n)
            .collect::<Vec<_>>()
            .join(" ");
        h_flex()
            .gap(px(8.))
            .items_start()
            .text_size(lt.text(text::SMALL))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .items_start()
                    .text_color(color)
                    .children(icon_path.map(|p| {
                        Icon::empty()
                            .path(p)
                            .size(px(13.))
                            .flex_shrink_0()
                            .mt(px(2.))
                    }))
                    .child(div().min_w_0().child(words)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(colors.faint)
                    .child(format!("+ − * / ( ) · {functions} … · other math channels")),
            )
    }

    fn now_section(&self, lt: &Lt, cx: &App) -> impl IntoElement {
        let colors = lt.colors;
        let draft = self.draft(cx);
        let digits = draft.digits.trim().parse::<u8>().ok();
        let units = draft.units.trim().to_string();
        let edited = self.formula_edited(cx);
        let now = Instant::now();
        let samples: Vec<(f64, f64)> = if edited {
            self.draft_history
                .iter()
                .map(|(t, v)| (now.duration_since(*t).as_secs_f64(), *v))
                .collect()
        } else {
            self.saved
                .open
                .as_ref()
                .and_then(|n| self.history.get(n))
                .map(|h| {
                    h.iter()
                        .map(|(t, v)| (now.duration_since(*t).as_secs_f64(), *v))
                        .collect()
                })
                .unwrap_or_default()
        };
        let value: Result<f64, String> = if edited {
            self.preview
                .clone()
                .unwrap_or_else(|| Err("Working it out…".into()))
        } else {
            self.saved
                .open
                .as_ref()
                .and_then(|n| self.values.get(n).copied())
                .ok_or_else(|| "No live data: connect, or start the demo.".to_string())
        };
        let (points, ticks) = recent_trace(&samples, SPAN);
        let label = |v: f64| {
            let d = digits.unwrap_or(2) as usize;
            let s = format!("{v:.d$}");
            if v > 0.0 {
                format!("+{s}")
            } else {
                s.replacen('-', "−", 1)
            }
        };
        let plot = LinePlot {
            lines: vec![PlotLine {
                points,
                look: LineLook::Live,
            }],
            marker: None,
            x_ticks: vec![
                (0.0, "−30 s".into()),
                (1.0 / 3.0, "−20 s".into()),
                (2.0 / 3.0, "−10 s".into()),
                (1.0, "now".into()),
            ],
            y_ticks: ticks
                .into_iter()
                .map(|(f, v)| (f, label(v).into()))
                .collect(),
        };
        let shown = match &value {
            Ok(v) => Self::shown(*v, digits, &units),
            Err(_) => "—".into(),
        };
        let header = section_header("Now", lt)
            .gap(px(12.))
            .child(
                div()
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(shown),
            )
            .child(
                div()
                    .ml_auto()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(if edited {
                        "the formula as typed · last 30 s"
                    } else {
                        "last 30 s"
                    }),
            );
        section_box(lt).child(header).child(
            div().px(px(14.)).pt(px(10.)).pb(px(6.)).child(match value {
                Err(why) if samples.is_empty() => div()
                    .h(px(150.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.muted)
                    .child(why),
                _ => div().h(px(150.)).child(line_plot(plot, lt)),
            }),
        )
    }

    fn editor(&self, window: &mut Window, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let draft = self.draft(cx);
        let dirty = self.dirty(cx);
        let title = if draft.name.trim().is_empty() {
            match &self.saved.open {
                Some(n) => n.clone(),
                None => "New channel".into(),
            }
        } else {
            draft.name.trim().to_string()
        };
        let can_save = dirty
            && !draft.name.trim().is_empty()
            && !draft.formula.trim().is_empty()
            && self.check.as_ref().is_none_or(|c| c.ok);
        let fields = h_flex()
            .gap(px(12.))
            .items_start()
            .children(self.name.as_ref().map(|n| {
                Self::labelled("Name", text_field(n, self.focused == Some("name"), lt), lt)
                    .flex_1()
                    .min_w_0()
            }))
            .children(self.units.as_ref().map(|u| {
                Self::labelled("Unit", text_field(u, self.focused == Some("units"), lt), lt)
                    .w(px(140.))
                    .flex_shrink_0()
            }))
            .children(self.digits.as_ref().map(|d| {
                Self::labelled(
                    "Decimals",
                    text_field(d, self.focused == Some("digits"), lt),
                    lt,
                )
                .w(px(110.))
                .flex_shrink_0()
            }));
        let focused = self.focused == Some("formula");
        let formula = self.formula.as_ref().map(|f| {
            div()
                .px(px(12.))
                .py(px(8.))
                .h(px(96.))
                .rounded(px(8.))
                .border_1()
                .border_color(if focused {
                    colors.accent
                } else {
                    colors.border_strong
                })
                .when(focused, |b| {
                    b.shadow(vec![BoxShadow {
                        color: colors.accent_tint,
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(3.),
                        inset: false,
                    }])
                })
                .bg(colors.bg)
                .child(
                    Editor::new(f)
                        .appearance(false)
                        .bordered(false)
                        .h_full()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::ROW)),
                )
        });
        let _ = window;
        let uses = self.saved.open.as_ref().map(|_| {
            Self::labelled(
                "Used in",
                if self.uses.is_empty() {
                    div()
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child("Not on a dashboard or in another formula yet.")
                } else {
                    h_flex()
                        .gap(px(6.))
                        .flex_wrap()
                        .children(self.uses.iter().map(|u| tag(u.clone(), Tone::Accent, lt)))
                },
                lt,
            )
        });
        v_flex()
            .w_full()
            .max_w(px(760.))
            .gap(px(18.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .children((!self.saved.side.open).then(|| {
                        icon_path_button("math-show", icon::SIDEBAR_LEFT, "Show the list")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx)))
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(lt.text(text::DISPLAY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(self.saved.open.as_ref().map(|_| {
                        button("math-delete", "Delete…")
                            .icon(Icon::empty().path(icon::DELETE))
                            .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx)))
                    })),
            )
            .child(fields)
            .child(
                Self::labelled("Formula", v_flex().gap(px(8.)).children(formula), lt)
                    .child(self.check_line(lt)),
            )
            .children(self.problem.clone().map(|p| warn_note(p, lt)))
            .child(self.now_section(lt, cx))
            .children(uses)
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .children(self.said.clone()),
                    )
                    .child(
                        button("math-cancel", "Cancel")
                            .icon(Icon::empty().path(icon::CLOSE))
                            .disabled(!dirty)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(
                        primary_button("math-save", "Save")
                            .icon(Icon::empty().path(icon::CHECK))
                            .disabled(!can_save)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}

impl Render for MathView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        self.fill_fields(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let center = div()
            .id("math-editor")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .px(px(28.))
            .py(px(24.))
            .child(self.editor(window, &lt, cx));
        let side = self.side_fold.drawn(&self.saved.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.saved.side.width + GAP))
                .h_full()
                .flex_shrink_0()
                .child(div().absolute().inset_0().child(self.list(&lt, cx)))
                .child(
                    side_edge(
                        "math-list-edge",
                        self.side_drag.is_some(),
                        &lt,
                        move |x, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.side_drag = Some(SideDrag::start(x, &this.saved.side));
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.saved.side.width = LIST_WIDTH;
                                cx.notify();
                            });
                        },
                    )
                    .left_auto()
                    .right(px(-2.)),
                );
            self.side_fold
                .wrap_left("math-list-reveal", self.saved.side.width + GAP, column)
        });
        div()
            .id("math-page")
            .relative()
            .size_full()
            .bg(colors.bg)
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.saved.side.width = drag.width_at_left(e.position.x);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.side_drag = None;
                            cx.notify();
                        }),
                    )
            })
            .child(h_flex().absolute().inset_0().children(side).child(center))
    }
}

/// Completion for the formula: the ECU's channels, the math channels and
/// the functions, from core's `formula_completions`.
struct FormulaHelp {
    known: Rc<RefCell<Vec<(String, String)>>>,
}

impl CompletionProvider for FormulaHelp {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let (replace, found) =
            formula_completions(&text.to_string(), offset, &self.known.borrow(), 40);
        let range = lsp_types::Range {
            start: text.offset_to_position(replace.start),
            end: text.offset_to_position(replace.end),
        };
        let items = found
            .into_iter()
            .map(|c| {
                let insert = if c.function {
                    format!("{}(", c.name)
                } else {
                    c.name.clone()
                };
                CompletionItem {
                    kind: Some(if c.function {
                        CompletionItemKind::FUNCTION
                    } else {
                        CompletionItemKind::VARIABLE
                    }),
                    detail: (!c.detail.is_empty()).then(|| c.detail.clone()),
                    documentation: c.function.then(|| Documentation::String(c.detail.clone())),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range,
                        new_text: insert,
                    })),
                    label: c.name,
                    ..Default::default()
                }
            })
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        let mut chars = new_text.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some(c), None) if c.is_ascii_alphanumeric() || c == '_'
        )
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// Made-up channels for the screenshots (`LIBRETUNE_DEBUG_OPEN=Math`).
#[cfg(debug_assertions)]
impl MathView {
    /// `open`: the channel to show (`afrSpread` reads a name the demo
    /// hasn't: underlined).
    pub fn debug_seed(&mut self, open: String, cx: &mut Context<Self>) {
        let made = [
            ("lambdaError", "λ", Some(2), "lambdaValue - targetLambda"),
            (
                "injectorDuty",
                "%",
                Some(1),
                "actualLastInjection * RPMValue / 1200",
            ),
            (
                "boostPsi",
                "psi",
                Some(1),
                "(MAPValue - baroPressure) * 0.145",
            ),
            (
                "fuelFlow",
                "L/h",
                Some(1),
                "actualLastInjection * RPMValue * 4 * 0.00038",
            ),
            ("speedMph", "mph", Some(0), "vehicleSpeedKph * 0.621"),
            (
                "afrSpread",
                "",
                Some(2),
                "abs(AFRValue - targetAFR) + knockLimit",
            ),
        ];
        let backend = self.backend.clone();
        let done = backend.run(move |b| async move {
            for (name, units, digits, formula) in made {
                let mut c = UserMathChannel::new(name.into(), units.into(), formula.into());
                c.digits = digits;
                let _ = b.save_math_channel(None, c).await;
            }
        });
        cx.spawn(async move |this, cx| {
            let _ = done.await;
            let _ = this.update(cx, |this, cx| {
                this.saved.open = Some(open);
                this.loaded = false;
                this.reload(cx);
                cx.emit(MathEvent::Changed);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, MathView, SavedMath};
    use libretune_core::project::UserMathChannel;

    #[test]
    fn a_value_shows_its_decimals_and_unit_with_a_true_minus() {
        assert_eq!(MathView::shown(0.034, Some(2), "λ"), "0.03 λ");
        assert_eq!(MathView::shown(-9.81, Some(1), "psi"), "−9.8 psi");
        assert_eq!(MathView::shown(4.0, None, ""), "4.00");
    }

    #[test]
    fn a_draft_comes_from_a_channel_and_the_tab_keeps_it() {
        let mut c = UserMathChannel::new("boost".into(), "psi".into(), "map - baro".into());
        c.digits = Some(1);
        let d = Draft::of(&c);
        assert_eq!(d.digits, "1");
        let saved = SavedMath {
            open: Some("boost".into()),
            draft: Some(d),
            ..Default::default()
        };
        let back: SavedMath =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
        assert_eq!(serde_json::to_string(&SavedMath::default()).unwrap(), "{}");
    }
}
