//! Tools › ECU Lua Editor: the script a rusEFI-family ECU runs, edited
//! here and sent back. The reference on the left lists what a script can
//! call (FOME's functions), the editor marks the line an error stopped the
//! script at, and the Output pane shows what the ECU prints while it runs.
//! Room is left on the right for the assistant.
//!
//! While typing, the editor completes FOME's functions, sensors and the
//! script's own names, shows what a function does on hover, and underlines
//! what the ECU would reject (core's `lua_assist`): a syntax error, and
//! for FOME what its Lua lacks or misspelt names.
//!
//! The editor's text, the ECU's copy it is compared with, the output and
//! the picked function are kept with the tab, so it reopens as it was left.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    CompletionProvider, Editor, EditorState, Enter, HoverProvider, IndentInline, InputEvent,
    InputState, LineDecoration, LineDecorationCollection, LineDecorationProvider, Rope,
    RopeExt as _,
};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, Selectable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::lua::{lua_line_is_error, lua_run_of, LuaInfo, LuaRun};
use libretune_core::ini::EcuType;
use libretune_core::lua_assist::{
    lua_changed_rows, lua_check, lua_completions, lua_hover, LuaIssue, LuaItemKind, LuaSeverity,
};
use libretune_core::lua_reference::{lua_group_note, LuaApi, LuaFunction, LUA_GROUPS};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Documentation, Hover, HoverContents, MarkupContent, MarkupKind, TextEdit,
};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, icon_path_button, primary_button, search_field, side_edge, tag, warn_note, SideColumn,
    SideDrag, SideFold, Tone,
};

/// How the tab was left (`ViewState.lua`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLua {
    /// The editor's text, sent or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The script as last read from or sent to the ECU (or the tune's,
    /// offline): what "Changed here" compares with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecu_copy: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<OutLine>,
    /// The reference's picked function.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
    /// The reference column.
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
    /// A script the assistant put in the editor, not accepted or rejected
    /// yet: what it replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<LuaChange>,
}

/// The assistant's script in the editor, waiting: the text it replaced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LuaChange {
    pub before: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Another app proposed it, over MCP.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
}

/// What the assistant reads from the Lua tab.
pub struct LuaContext {
    pub ecu: String,
    pub script: String,
    pub output: Vec<String>,
}

/// A line of the Output pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutLine {
    /// When it was (last) printed.
    pub at: String,
    pub kind: OutKind,
    pub text: String,
    /// How many more times it came right after itself (an error every
    /// tick, a print in onTick): one line, counted, not hundreds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub again: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutKind {
    /// What LibreTune did ("Sent 612 bytes…", "› luareset").
    Done,
    /// What the ECU printed.
    Printed,
    /// An error, the ECU's or LibreTune's.
    Error,
}

/// The output kept, at most.
const MAX_OUTPUT: usize = 1000;
/// How often the ECU's output is read while the tab is open.
const POLL: Duration = Duration::from_millis(500);
/// How often whether the ECU can be reached is checked.
const RECHECK: Duration = Duration::from_secs(2);
/// The reference column's gap from the editor.
const GAP: f32 = 0.0;
/// The reference column's width to begin with.
const REF_WIDTH: f32 = 290.0;
/// The output pane's height.
const OUT_H: f32 = 180.0;

/// The editor's band on the line an error stopped the script at.
struct ErrorLine {
    row: Rc<Cell<Option<usize>>>,
    color: Hsla,
}

impl LineDecorationProvider for ErrorLine {
    fn line_decorations(&self, rows: Range<usize>, _: &App) -> Vec<LineDecoration> {
        match self.row.get() {
            Some(row) if rows.contains(&row) => {
                vec![LineDecoration::new(row).with_background(self.color)]
            }
            _ => Vec::new(),
        }
    }
}

/// The editor's green bands on the lines the assistant's script adds or
/// changes.
struct AddedLines {
    rows: Rc<RefCell<Vec<usize>>>,
    color: Hsla,
}

impl LineDecorationProvider for AddedLines {
    fn line_decorations(&self, rows: Range<usize>, _: &App) -> Vec<LineDecoration> {
        self.rows
            .borrow()
            .iter()
            .filter(|r| rows.contains(r))
            .map(|&r| LineDecoration::new(r).with_background(self.color))
            .collect()
    }
}

/// Completion and hover for the editor, from core's `lua_assist`, for the
/// ECU the tab is on.
struct LuaHelp {
    api: Rc<RefCell<Arc<LuaApi>>>,
}

impl CompletionProvider for LuaHelp {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let found = lua_completions(&text.to_string(), offset, &self.api.borrow());
        let range = lsp_types::Range {
            start: text.offset_to_position(found.replace.start),
            end: text.offset_to_position(found.replace.end),
        };
        let items = found
            .items
            .into_iter()
            .map(|c| CompletionItem {
                kind: Some(match c.kind {
                    LuaItemKind::Function => CompletionItemKind::FUNCTION,
                    LuaItemKind::Method => CompletionItemKind::METHOD,
                    LuaItemKind::Class => CompletionItemKind::CLASS,
                    LuaItemKind::Module => CompletionItemKind::MODULE,
                    LuaItemKind::Constant => CompletionItemKind::CONSTANT,
                    LuaItemKind::Keyword => CompletionItemKind::KEYWORD,
                    LuaItemKind::Variable => CompletionItemKind::VARIABLE,
                    LuaItemKind::Sensor => CompletionItemKind::VALUE,
                }),
                detail: c.detail,
                documentation: c.about.map(Documentation::String),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range,
                    new_text: c.label.clone(),
                })),
                label: c.label,
                ..Default::default()
            })
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        let mut chars = new_text.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some(c), None) if c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '"' | '\'')
        )
    }
}

impl HoverProvider for LuaHelp {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let api = self.api.borrow();
        let found = lua_hover(&text.to_string(), offset, &api);
        Task::ready(Ok(found.map(|f| Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: hover_text(f),
            }),
            range: None,
        })))
    }
}

/// A function's hover card: how it's called, what it does, an example.
fn hover_text(f: &LuaFunction) -> String {
    let mut s = format!("```lua\n{}\n```\n\n{}", f.call, f.about);
    if let Some(example) = f.example {
        s.push_str(&format!("\n\n```lua\n{example}\n```"));
    }
    s
}

/// How long typing pauses before the script is checked again.
const CHECK_AFTER: Duration = Duration::from_millis(300);

pub struct LuaView {
    backend: BackendHandle,
    saved: SavedLua,
    info: Option<LuaInfo>,
    editor: Option<Entity<EditorState>>,
    find: Option<Entity<InputState>>,
    /// The row (from 0) the error band is on.
    error_row: Rc<Cell<Option<usize>>>,
    _error_band: Option<LineDecorationCollection>,
    /// The rows the assistant's waiting script adds or changes, and how
    /// many of the old lines it drops.
    added_rows: Rc<RefCell<Vec<usize>>>,
    removed_lines: usize,
    _added_band: Option<LineDecorationCollection>,
    reading: bool,
    /// The first read, into an editor that has nothing yet, isn't done.
    filling: bool,
    sending: bool,
    /// Read from ECU was pressed with changes here: it asks once.
    replacing: bool,
    /// Text to put in the editor once it exists.
    pending_text: Option<String>,
    problem: Option<String>,
    output_scroll: ScrollHandle,
    to_end: bool,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    /// A screenshot seed: the checks leave it alone.
    frozen: bool,
    /// The firmware, for completion, hover and the checks.
    api: Rc<RefCell<Arc<LuaApi>>>,
    /// What the script check found, newest.
    issues: Vec<LuaIssue>,
    _check: Option<Task<()>>,
    /// Send to ECU was pressed on a script that won't load: it asks once.
    confirm_send: bool,
    /// A screenshot seed's place to open completions at, once the editor
    /// exists.
    #[cfg(debug_assertions)]
    debug_complete_at: Option<usize>,
    _subs: Vec<Subscription>,
}

impl LuaView {
    pub fn new(backend: BackendHandle, saved: Option<SavedLua>, cx: &mut Context<Self>) -> Self {
        let mut saved = saved.unwrap_or_default();
        if saved.side == SideColumn::default() {
            saved.side.width = REF_WIDTH;
        }
        saved.side = saved.side.restored();
        cx.spawn(async move |this, cx| loop {
            if this.update(cx, |this, cx| this.check(cx)).is_err() {
                break;
            }
            cx.background_executor().timer(RECHECK).await;
        })
        .detach();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                break;
            }
        })
        .detach();
        let pending_text = saved.script.clone();
        let mut view = Self {
            backend,
            saved,
            info: None,
            editor: None,
            find: None,
            error_row: Rc::new(Cell::new(None)),
            _error_band: None,
            added_rows: Rc::new(RefCell::new(Vec::new())),
            removed_lines: 0,
            _added_band: None,
            reading: false,
            filling: false,
            sending: false,
            replacing: false,
            pending_text,
            problem: None,
            output_scroll: ScrollHandle::new(),
            to_end: true,
            side_drag: None,
            side_fold: SideFold::default(),
            frozen: false,
            api: Rc::new(RefCell::new(Arc::new(LuaApi::bundled(EcuType::Unknown)))),
            issues: Vec::new(),
            _check: None,
            confirm_send: false,
            #[cfg(debug_assertions)]
            debug_complete_at: None,
            _subs: Vec::new(),
        };
        view.mark_error();
        // The ECU's copy, to compare with; the editor's too when nothing was
        // kept.
        view.filling = view.saved.script.is_none();
        view.read(view.filling, cx);
        view.take_proposal(cx);
        view
    }

    pub fn saved_state(&self, cx: &App) -> SavedLua {
        let mut saved = self.saved.clone();
        if let Some(editor) = &self.editor {
            saved.script = Some(editor.read(cx).value().to_string());
        }
        saved
    }

    fn text(&self, cx: &App) -> String {
        match &self.editor {
            Some(e) => e.read(cx).value().to_string(),
            None => self.pending_text.clone().unwrap_or_default(),
        }
    }

    /// Whether the editor differs from the ECU's copy.
    fn changed(&self, cx: &App) -> bool {
        self.saved
            .ecu_copy
            .as_ref()
            .is_some_and(|copy| *copy != self.text(cx))
    }

    /// How the script stands, from the newest line that says.
    fn run(&self) -> Option<LuaRun> {
        self.saved
            .output
            .iter()
            .rev()
            .filter(|l| l.kind != OutKind::Done)
            .find_map(|l| lua_run_of(&l.text))
    }

    fn mark_error(&mut self) {
        let row = match self.run() {
            Some(LuaRun::Stopped(Some(line)) | LuaRun::Failing(Some(line))) if line > 0 => {
                Some(line as usize - 1)
            }
            _ => None,
        };
        self.error_row.set(row);
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        if self.frozen {
            return;
        }
        let info = self.backend.run(|b| async move { b.lua_info().await });
        cx.spawn(async move |this, cx| {
            let Ok(info) = info.await else { return };
            let _ = this.update(cx, |this, cx| {
                let was_blocked = this.info.as_ref().map(|i| i.blocker.is_some());
                let blocked = info.blocker.is_some();
                if this.info.as_ref() != Some(&info) {
                    let new_api = *this.api.borrow() != info.api;
                    this.api.replace(info.api.clone());
                    this.info = Some(info);
                    if new_api {
                        this.recheck(cx);
                        this.fetch_api(cx);
                    }
                    cx.notify();
                }
                // Connected again: the ECU's copy may differ from the tune's.
                if was_blocked == Some(true) && !blocked {
                    this.read(false, cx);
                }
            });
        })
        .detach();
    }

    /// Read what the ECU printed.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.frozen || self.sending || self.info.as_ref().is_none_or(|i| i.blocker.is_some()) {
            return;
        }
        let read = self.backend.run(|b| async move { b.poll_ecu_text().await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(lines)) = read.await else { return };
            if lines.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for l in lines {
                    let kind = if lua_line_is_error(&l) {
                        OutKind::Error
                    } else {
                        OutKind::Printed
                    };
                    this.out(kind, l);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn out(&mut self, kind: OutKind, text: impl Into<String>) {
        push_out(
            &mut self.saved.output,
            chrono::Local::now().format("%H:%M:%S").to_string(),
            kind,
            text.into(),
        );
        let over = self.saved.output.len().saturating_sub(MAX_OUTPUT);
        self.saved.output.drain(..over);
        self.to_end = true;
        self.mark_error();
    }

    /// Read the script (the ECU's, else the tune's) as the copy to compare
    /// with, and into the editor when `into_editor`.
    fn read(&mut self, into_editor: bool, cx: &mut Context<Self>) {
        self.reading = true;
        self.replacing = false;
        let read = self
            .backend
            .run(|b| async move { b.read_lua_script().await });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                let filling = std::mem::take(&mut this.filling);
                if this.frozen {
                    return;
                }
                match result {
                    Ok(script) => {
                        // A proposal that came before the script did: it
                        // replaces the script, not an empty editor.
                        let early = this.saved.proposal.as_mut().filter(|_| filling);
                        if let Some(change) = early {
                            change.before = script.clone();
                            this.mark_added(cx);
                        } else if into_editor {
                            this.set_text(script.clone(), cx);
                        }
                        this.saved.ecu_copy = Some(script);
                    }
                    // No script constant: the blocker says so.
                    Err(e) if e.contains("no Lua script") => {}
                    Err(e) => this.problem = Some(format!("The script wasn't read: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the assistant reads: the firmware, the editor's script and the
    /// latest output.
    pub fn assistant_context(&self, cx: &App) -> LuaContext {
        LuaContext {
            ecu: self
                .info
                .as_ref()
                .map_or_else(|| "this".to_string(), |i| i.ecu.clone()),
            script: self.text(cx),
            output: self
                .saved
                .output
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(|l| match l.again {
                    0 => l.text.clone(),
                    n => format!("{} (×{})", l.text, n + 1),
                })
                .collect(),
        }
    }

    /// The assistant's new script: into the editor, marked, for the user
    /// to accept or reject. A second one before deciding still compares
    /// with the text before the first.
    pub fn propose(
        &mut self,
        script: String,
        reason: Option<String>,
        outside: bool,
        cx: &mut Context<Self>,
    ) {
        let before = match self.saved.proposal.take() {
            Some(waiting) => waiting.before,
            None => self.text(cx),
        };
        self.saved.proposal = Some(LuaChange {
            before,
            reason,
            outside,
        });
        self.set_text(script, cx);
        self.mark_added(cx);
    }

    /// Take the script another app proposed over MCP, if one waits.
    pub fn take_proposal(&mut self, cx: &mut Context<Self>) {
        let take = self
            .backend
            .run(|b| async move { b.take_lua_proposal().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(p)) = take.await {
                let _ = this.update(cx, |this, cx| this.propose(p.script, p.reason, true, cx));
            }
        })
        .detach();
    }

    /// Tell the app that proposed the script how it went.
    fn decided(&self, change: &LuaChange, accepted: bool) {
        if change.outside {
            drop(
                self.backend
                    .run(move |b| async move { b.decide_lua_proposal(accepted).await }),
            );
        }
    }

    /// Keep the assistant's script.
    fn accept(&mut self, cx: &mut Context<Self>) {
        if let Some(change) = self.saved.proposal.take() {
            self.decided(&change, true);
        }
        self.mark_added(cx);
        cx.notify();
    }

    /// Put back what the assistant's script replaced.
    fn reject(&mut self, cx: &mut Context<Self>) {
        if let Some(change) = self.saved.proposal.take() {
            self.decided(&change, false);
            self.set_text(change.before, cx);
        }
        self.mark_added(cx);
    }

    /// Work out the green lines again.
    fn mark_added(&mut self, cx: &mut Context<Self>) {
        let (rows, removed) = match &self.saved.proposal {
            Some(change) => lua_changed_rows(&change.before, &self.text(cx)),
            None => (Vec::new(), 0),
        };
        *self.added_rows.borrow_mut() = rows;
        self.removed_lines = removed;
        cx.notify();
    }

    /// The bar under the editor while the assistant's script waits.
    fn proposal_bar(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let change = self.saved.proposal.as_ref()?;
        let colors = lt.colors;
        let (from, who) = match change.outside {
            true => ("another app", "Another app"),
            false => ("the assistant", "The assistant"),
        };
        let added = self.added_rows.borrow().len();
        let mut what = match added {
            0 => String::new(),
            1 => "1 line".to_string(),
            n => format!("{n} lines"),
        };
        match (self.removed_lines, what.is_empty()) {
            (0, true) => what = "No changes".into(),
            (0, false) => what.push_str(&format!(" from {from}")),
            (r, true) => what = format!("{who} removes {r} line{}", plural(r)),
            (r, false) => what.push_str(&format!(" from {from}, {r} line{} removed", plural(r))),
        }
        Some(
            h_flex()
                .flex_shrink_0()
                .gap(px(8.))
                .px(px(18.))
                .py(px(8.))
                .border_t_1()
                .border_color(colors.border)
                .bg(colors.ok_tint)
                .child(
                    Icon::empty()
                        .path(icon::SPARKLES)
                        .size(px(14.))
                        .text_color(colors.accent),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(lt.text(text::CONTROL))
                                .font_weight(FontWeight::MEDIUM)
                                .child(what),
                        )
                        .children(change.reason.clone().map(|r| {
                            div()
                                .truncate()
                                .text_size(lt.text(text::CAPTION))
                                .text_color(colors.muted)
                                .child(r)
                        })),
                )
                .child(
                    button("lua-proposal-reject", "Reject")
                        .icon(Icon::empty().path(icon::CLOSE))
                        .on_click(cx.listener(|this, _, _, cx| this.reject(cx))),
                )
                .child(
                    primary_button("lua-proposal-accept", "Accept")
                        .icon(Icon::empty().path(icon::CHECK))
                        .on_click(cx.listener(|this, _, _, cx| this.accept(cx))),
                )
                .into_any_element(),
        )
    }

    fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.pending_text = Some(text);
        cx.notify();
    }

    fn read_pressed(&mut self, cx: &mut Context<Self>) {
        if self.changed(cx) && !self.replacing {
            self.replacing = true;
            cx.notify();
            return;
        }
        self.read(true, cx);
    }

    /// Look for the list of this ECU's own version, and use it when there
    /// is one (`check` picks it up).
    fn fetch_api(&mut self, cx: &mut Context<Self>) {
        let fetched = self.backend.run(|b| async move { b.fetch_lua_api().await });
        cx.spawn(async move |this, cx| {
            if fetched.await.unwrap_or(false) {
                let _ = this.update(cx, |this, cx| this.check(cx));
            }
        })
        .detach();
    }

    /// Check the script again once typing pauses.
    fn recheck_soon(&mut self, cx: &mut Context<Self>) {
        self.confirm_send = false;
        self._check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_AFTER).await;
            let _ = this.update(cx, |this, cx| this.recheck(cx));
        }));
    }

    /// Check the script and underline what was found.
    fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let api = self.api.borrow().clone();
        self.issues = editor.update(cx, |e, cx| {
            let rope = e.text().clone();
            let issues = lua_check(&rope.to_string(), &api);
            if let Some(set) = e.diagnostics_mut() {
                set.reset(&rope);
                for issue in &issues {
                    let range = rope.offset_to_position(issue.range.start)
                        ..rope.offset_to_position(issue.range.end);
                    set.push(Diagnostic::new(range, issue.message.clone()).with_severity(
                        match issue.severity {
                            LuaSeverity::Error => DiagnosticSeverity::Error,
                            LuaSeverity::Warning => DiagnosticSeverity::Warning,
                            LuaSeverity::Info => DiagnosticSeverity::Info,
                        },
                    ));
                }
            }
            cx.notify();
            issues
        });
        cx.notify();
    }

    /// The syntax error the ECU would stop at, if there is one.
    fn load_error(&self) -> Option<&LuaIssue> {
        self.issues
            .iter()
            .find(|i| i.severity == LuaSeverity::Error)
    }

    fn send_pressed(&mut self, cx: &mut Context<Self>) {
        if self.load_error().is_some() && !self.confirm_send {
            self.confirm_send = true;
            cx.notify();
            return;
        }
        self.confirm_send = false;
        self.send(cx);
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let script = self.text(cx);
        self.sending = true;
        self.problem = None;
        let sent = {
            let script = script.clone();
            self.backend
                .run(move |b| async move { b.send_lua_script(script).await })
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = sent.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                match result {
                    Ok(lines) => {
                        this.saved.ecu_copy = Some(script);
                        for l in lines {
                            let kind = if l.starts_with("Sent ") || l.starts_with('›') {
                                OutKind::Done
                            } else if lua_line_is_error(&l) {
                                OutKind::Error
                            } else {
                                OutKind::Printed
                            };
                            this.out(kind, l);
                        }
                    }
                    Err(e) => this.out(OutKind::Error, format!("Not sent: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = std::fs::read_to_string(&path);
            let _ = this.update(cx, |this, cx| match read {
                Ok(text) => this.set_text(text, cx),
                Err(e) => {
                    this.problem = Some(format!("Couldn't open {}: {e}", path.display()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_file(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let dir = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&dir, Some("script.lua"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let written = std::fs::write(&path, text);
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = written {
                    this.problem = Some(format!("Couldn't save {}: {e}", path.display()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() {
            let editor = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("lua")
                    .line_number(true)
                    .soft_wrap(false)
            });
            let band = editor.update(cx, |e, cx| {
                e.create_line_decorations_collection(
                    Rc::new(ErrorLine {
                        row: self.error_row.clone(),
                        color: Lt::get(cx).colors.warn.opacity(0.16),
                    }),
                    cx,
                )
            });
            self._error_band = Some(band);
            let added = editor.update(cx, |e, cx| {
                e.create_line_decorations_collection(
                    Rc::new(AddedLines {
                        rows: self.added_rows.clone(),
                        color: Lt::get(cx).colors.ok_tint,
                    }),
                    cx,
                )
            });
            self._added_band = Some(added);
            editor.update(cx, |e, _| {
                let help = Rc::new(LuaHelp {
                    api: self.api.clone(),
                });
                let lsp = e.lsp_mut();
                lsp.completion_provider = Some(help.clone());
                lsp.hover_provider = Some(help);
            });
            self._subs
                .push(cx.subscribe(&editor, |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        this.recheck_soon(cx);
                        if this.saved.proposal.is_some() {
                            this.mark_added(cx);
                        }
                        cx.notify();
                    }
                }));
            self.editor = Some(editor);
        }
        if self.find.is_none() {
            let find = cx.new(|cx| InputState::new(window, cx).placeholder("Search functions"));
            self._subs
                .push(cx.subscribe(&find, |_, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        cx.notify();
                    }
                }));
            self.find = Some(find);
        }
        if let (Some(text), Some(editor)) = (self.pending_text.take(), self.editor.clone()) {
            editor.update(cx, |e, cx| e.set_value(text, window, cx));
            self.recheck(cx);
            self.mark_added(cx);
        }
        #[cfg(debug_assertions)]
        if let (Some(at), Some(editor)) = (self.debug_complete_at.take(), self.editor.clone()) {
            editor.update(cx, |e, cx| {
                let position = e.text().offset_to_position(at);
                e.set_cursor_position(position, window, cx);
                e.show_completions(window, cx);
            });
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Add a line to the output, or count it on the last when it repeats.
fn push_out(output: &mut Vec<OutLine>, at: String, kind: OutKind, text: String) {
    if let Some(last) = output.last_mut() {
        if last.text == text && last.kind == kind && kind != OutKind::Done {
            last.again += 1;
            last.at = at;
            return;
        }
    }
    output.push(OutLine {
        at,
        kind,
        text,
        again: 0,
    });
}

/// "612 of 8 000 bytes".
fn bytes_of(len: usize, max: usize) -> String {
    let group = |n: usize| {
        let s = n.to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push('\u{2009}');
            }
            out.push(c);
        }
        out
    };
    format!("{} of {} bytes", group(len), group(max))
}

/// The functions matching `find` (name or words), in their groups' order.
fn found<'a>(
    reference: &'a [LuaFunction],
    find: &str,
) -> Vec<(&'static str, Vec<&'a LuaFunction>)> {
    let find = find.trim().to_lowercase();
    LUA_GROUPS
        .iter()
        .filter_map(|g| {
            let items: Vec<&LuaFunction> = reference
                .iter()
                .filter(|f| f.group == *g)
                .filter(|f| {
                    find.is_empty()
                        || f.name.to_lowercase().contains(&find)
                        || f.about.to_lowercase().contains(&find)
                })
                .collect();
            (!items.is_empty()).then_some((*g, items))
        })
        .collect()
}

impl LuaView {
    fn reference(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let api = self.info.as_ref().map(|i| i.api.clone());
        let reference = api.as_ref().map_or(&[][..], |a| &a.functions[..]);
        let ecu = self.info.as_ref().map_or("", |i| i.ecu.as_str());
        let find = self
            .find
            .as_ref()
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        let picked = self
            .saved
            .picked
            .as_deref()
            .and_then(|p| reference.iter().find(|f| f.name == p));
        let mut list: Vec<AnyElement> = Vec::new();
        for (group, items) in found(reference, &find) {
            list.push(
                v_flex()
                    .px(px(8.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.muted)
                            .child(group.to_uppercase()),
                    )
                    .children(lua_group_note(group).map(|n| {
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.faint)
                            .child(n)
                    }))
                    .into_any_element(),
            );
            for f in items {
                let on = picked.is_some_and(|p| p.name == f.name);
                let name = f.name.to_string();
                list.push(
                    div()
                        .id(SharedString::from(format!("lua-ref-{name}")))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .rounded(px(6.))
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::CONTROL))
                        .when(on, |r| r.bg(colors.accent_tint).text_color(colors.accent))
                        .when(!on, |r| r.hover(|r| r.bg(colors.raised)))
                        .child(name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.saved.picked = Some(name.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        if reference.is_empty() {
            list.push(
                div()
                    .p(px(10.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(if ecu.is_empty() {
                        "Reading the ECU…".to_string()
                    } else {
                        format!("LibreTune has no list of Lua functions for {ecu}.")
                    })
                    .into_any_element(),
            );
        } else if list.is_empty() {
            list.push(
                div()
                    .p(px(10.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("No function matches.")
                    .into_any_element(),
            );
        }
        let doc = picked.map(|f| {
            v_flex()
                .mx(px(10.))
                .mt(px(10.))
                .p(px(12.))
                .gap(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(colors.border)
                .bg(colors.bg)
                .text_size(lt.text(text::CONTROL))
                .line_height(relative(1.5))
                .child(
                    div()
                        .font_family(text::NUM_FONT)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(f.call.to_string()),
                )
                .child(div().text_color(colors.muted).child(f.about))
                .children(f.example.map(|e| {
                    div()
                        .mt(px(6.))
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .whitespace_nowrap()
                        .children(e.lines().map(|l| div().child(l.to_string())))
                }))
        });
        v_flex()
            .size_full()
            .border_r_1()
            .border_color(colors.border)
            .bg(colors.panel)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px(px(14.))
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        Icon::empty()
                            .path(icon::REFERENCE)
                            .size(px(15.))
                            .text_color(colors.muted),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(lt.text(text::ROW))
                            .child("Reference"),
                    )
                    .child(div().flex_1())
                    .when(!reference.is_empty(), |r| {
                        r.child(tag(ecu.to_string(), Tone::Neutral, lt))
                    })
                    .child(
                        icon_path_button("lua-ref-hide", icon::SIDEBAR_LEFT, "Hide the reference")
                            .selected(true)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                    ),
            )
            .children(
                self.find
                    .as_ref()
                    .filter(|_| !reference.is_empty())
                    .map(|f| div().px(px(10.)).pt(px(10.)).child(search_field(f, lt))),
            )
            .children(doc)
            .child(
                div()
                    .id("lua-ref-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(8.))
                    .children(list),
            )
            .when(!reference.is_empty(), |c| {
                c.child(
                    div()
                        .flex_shrink_0()
                        .px(px(14.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(colors.border)
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(format!(
                            "{} functions. Click one to read about it.",
                            reference.len()
                        ))
                        .children(api.as_ref().and_then(|a| a.basis_text())),
                )
            })
    }

    fn header(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let blocked = self.info.as_ref().and_then(|i| i.blocker.clone());
        let has_script = self.info.as_ref().is_some_and(|i| i.constant.is_some());
        let connected = blocked.is_none() && has_script;
        let status = match self.run() {
            Some(LuaRun::Running) => Some(tag("Running", Tone::Accent, lt).into_any_element()),
            Some(LuaRun::Stopped(Some(line))) => Some(
                tag(format!("Didn't load: error on line {line}"), Tone::Warn, lt)
                    .into_any_element(),
            ),
            Some(LuaRun::Stopped(None)) => {
                Some(tag("Didn't load", Tone::Warn, lt).into_any_element())
            }
            Some(LuaRun::Failing(Some(line))) => Some(
                tag(format!("Running, erring on line {line}"), Tone::Warn, lt).into_any_element(),
            ),
            Some(LuaRun::Failing(None)) => {
                Some(tag("Running, with errors", Tone::Warn, lt).into_any_element())
            }
            None => None,
        };
        let changed = self.changed(cx);
        let script = self.text(cx);
        let checked = match self.load_error() {
            Some(e) => {
                let line = script[..e.range.start.min(script.len())]
                    .matches('\n')
                    .count()
                    + 1;
                Some(tag(format!("Won't load: line {line}"), Tone::Warn, lt).into_any_element())
            }
            None => match self
                .issues
                .iter()
                .filter(|i| i.severity == LuaSeverity::Warning)
                .count()
            {
                0 => None,
                1 => Some(tag("1 problem", Tone::Warn, lt).into_any_element()),
                n => Some(tag(format!("{n} problems"), Tone::Warn, lt).into_any_element()),
            },
        };
        let len = script.len();
        let max = self.info.as_ref().map_or(0, |i| i.max_len);
        let too_long = max > 0 && len > max;
        let side_open = self.saved.side.open;
        // Wraps when the window is narrow (or the assistant is open): the
        // buttons go to a second line, never off the edge.
        h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .min_h(px(56.))
            .py(px(10.))
            .px(px(18.))
            .gap(px(8.))
            .border_b_1()
            .border_color(colors.border)
            .when(!side_open, |r| {
                r.child(
                    icon_path_button("lua-ref-show", icon::SIDEBAR_LEFT, "Show the reference")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                )
            })
            .child(
                div()
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .child("Lua script"),
            )
            .children(status)
            .when(changed, |r| r.child(tag("Changed here", Tone::Neutral, lt)))
            .children(checked)
            .child(div().flex_1())
            .when(max > 0, |r| {
                r.child(
                    div()
                        .text_size(lt.text(text::SMALL))
                        .text_color(if too_long { colors.warn } else { colors.faint })
                        .whitespace_nowrap()
                        .child(bytes_of(len, max)),
                )
            })
            .when(self.replacing, |r| {
                r.child(button("lua-read-keep", "Keep Them").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.replacing = false;
                        cx.notify();
                    },
                )))
            })
            .child(
                button(
                    "lua-read",
                    if self.replacing {
                        "Replace My Changes?"
                    } else {
                        "Read from ECU"
                    },
                )
                .icon(Icon::empty().path(icon::REFRESH))
                .disabled(!connected || self.reading || self.sending)
                .on_click(cx.listener(|this, _, _, cx| this.read_pressed(cx))),
            )
            .child(
                icon_path_button("lua-open", icon::OPEN, "Open a .lua file")
                    .on_click(cx.listener(|this, _, _, cx| this.open_file(cx))),
            )
            .child(
                icon_path_button("lua-save", icon::DOWNLOAD, "Save as a .lua file")
                    .on_click(cx.listener(|this, _, _, cx| this.save_file(cx))),
            )
            .when(self.confirm_send, |r| {
                r.child(
                    button("lua-send-keep", "Keep Editing").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.confirm_send = false;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(
                primary_button(
                    "lua-send",
                    if self.sending {
                        "Sending…"
                    } else if self.confirm_send {
                        "Won't Load: Send Anyway?"
                    } else {
                        "Send to ECU"
                    },
                )
                .icon(Icon::empty().path(icon::SEND))
                .disabled(!connected || self.sending || too_long)
                .tooltip("Writes the script, burns it, and restarts it")
                .on_click(cx.listener(|this, _, _, cx| this.send_pressed(cx))),
            )
    }

    fn output(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let rows = self.saved.output.iter().map(|l| {
            let color = match l.kind {
                OutKind::Done => colors.muted,
                OutKind::Printed => colors.text,
                OutKind::Error => colors.warn,
            };
            h_flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(64.))
                        .flex_shrink_0()
                        .text_color(colors.faint)
                        .child(l.at.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color)
                        .child(l.text.clone()),
                )
                .when(l.again > 0, |r| {
                    r.child(
                        div()
                            .flex_shrink_0()
                            .text_color(colors.faint)
                            .child(format!("×{}", l.again + 1)),
                    )
                })
        });
        let empty = self.saved.output.is_empty();
        v_flex()
            .h(px(OUT_H))
            .flex_shrink_0()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.panel)
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px(px(16.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Output"),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child("print() and errors from the ECU"),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("lua-out-clear")
                            .ghost()
                            .icon(Icon::empty().path(icon::DELETE))
                            .label("Clear")
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.saved.output.clear();
                                this.mark_error();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("lua-output")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.output_scroll)
                    .px(px(16.))
                    .py(px(10.))
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::CONTROL))
                    .line_height(relative(1.7))
                    .when(empty, |c| {
                        c.child(
                            div()
                                .font_family(text::UI_FONT)
                                .text_color(colors.muted)
                                .child("Nothing yet. What the script prints shows here while this tab is open."),
                        )
                    })
                    .children(rows),
            )
    }

    fn toggle_side(&mut self, cx: &mut Context<Self>) {
        crate::ui::fold_side(
            &mut self.saved.side,
            &mut self.side_fold,
            |v: &mut Self| &mut v.side_fold,
            cx,
        );
    }
}

impl Render for LuaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        if self.to_end {
            self.to_end = false;
            self.output_scroll.scroll_to_bottom();
        }
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let blocker = self.info.as_ref().and_then(|i| i.blocker.clone());
        let has_script = self.info.as_ref().is_none_or(|i| i.constant.is_some());
        let mut center = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.header(&lt, cx));
        if let Some(why) = blocker {
            center = center.child(
                div()
                    .px(px(18.))
                    .pt(px(12.))
                    .child(crate::ui::note(why, &lt)),
            );
        }
        if let Some(problem) = self.problem.clone() {
            center = center.child(div().px(px(18.)).pt(px(12.)).child(warn_note(problem, &lt)));
        }
        center = center
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .py(px(8.))
                    .capture_action(cx.listener(
                        // Tab takes the picked completion, as in other code editors;
                        // without the menu it indents as before.
                        |this, _: &IndentInline, window, cx| {
                            let menu_open = this
                                .editor
                                .as_ref()
                                .is_some_and(|e| e.read(cx).completion_menu_state().open);
                            if menu_open {
                                cx.stop_propagation();
                                window.dispatch_action(
                                    Box::new(Enter {
                                        secondary: false,
                                        shift: false,
                                    }),
                                    cx,
                                );
                            }
                        },
                    ))
                    .children(self.editor.as_ref().filter(|_| has_script).map(|e| {
                        Editor::new(e)
                            .appearance(false)
                            .bordered(false)
                            .h_full()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::CONTROL))
                    })),
            )
            .children(self.proposal_bar(&lt, cx))
            .child(self.output(&lt, cx));
        let side = self.side_fold.drawn(&self.saved.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.saved.side.width + GAP))
                .h_full()
                .flex_shrink_0()
                .child(div().absolute().inset_0().child(self.reference(&lt, cx)))
                .child(
                    side_edge(
                        "lua-ref-edge",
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
                                this.saved.side.width = REF_WIDTH;
                                cx.notify();
                            });
                        },
                    )
                    .left_auto()
                    .right(px(-2.)),
                );
            self.side_fold
                .wrap_left("lua-ref-reveal", self.saved.side.width + GAP, column)
        });
        div()
            .id("lua-page")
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

/// A made-up FOME session for the screenshots (`LIBRETUNE_DEBUG_OPEN=Lua`):
/// a launch-control script that stopped at line 7.
#[cfg(debug_assertions)]
impl LuaView {
    /// `help`: a script with problems underlined and completions open.
    pub fn debug_seed(&mut self, help: bool, ecu: EcuType, cx: &mut Context<Self>) {
        let script = r#"-- Launch control: hold launchRpm with the clutch in
local launchRpm = 4000

function onTick()
  local speed = getSensor("VehicleSpeed")
  local rpm = getSensor("Rpm") or 0
  if getDigital(0) and speed < 3 and rpm > launchRpm then
    setSparkSkipRatio(0.5)  -- cut half the sparks
    setTimingAdd(-10)
  else
    setSparkSkipRatio(0)
    setTimingAdd(0)
  end
end
"#;
        let helped = r#"-- Launch control: hold launchRpm with the clutch in
local launchRpm = 4000
local t = Timer.new()

function onTick()
  local speed = getSensor("Speed") or 0
  local rpm = getSensor("Rpm") or 0
  if t:getElapsedSeconds() > 1 then
    t:reset()
    print("rpm " .. tostring(rpm))
  end
  if getDigital(0) and speed < 3 and rpm > launchRpm then
    setSparkSkipRatio(0.5)  -- cut half the sparks
    setTimingAdd(-10)
  else
    setSparkSkipRatio(0)
    setTimi
  end
end
"#;
        let script = if help { helped } else { script };
        if help {
            self.debug_complete_at = script.find("setTimi\n").map(|i| i + "setTimi".len());
        }
        self.frozen = true;
        let api = Arc::new(LuaApi::bundled(ecu));
        self.api.replace(api.clone());
        self.info = Some(LuaInfo {
            ecu: ecu.display_name().into(),
            constant: Some("luaScript".into()),
            max_len: 8000,
            blocker: None,
            api,
        });
        self.saved.ecu_copy = Some(script.replace("or 0\n", "\n"));
        self.set_text(script.to_string(), cx);
        let line = |at: &str, kind: OutKind, text: &str| OutLine {
            at: at.into(),
            kind,
            text: text.into(),
            again: 0,
        };
        self.saved.output = vec![
            line("14:08:39", OutKind::Done, "Sent 346 bytes to luaScript and burned"),
            line("14:08:40", OutKind::Done, "› luareset"),
            line("14:08:40", OutKind::Printed, "LUA loading script length: 346..."),
            line("14:08:40", OutKind::Printed, "LUA script loaded successfully!"),
            line(
                "14:08:41",
                OutKind::Error,
                "LUA error [string \"-- Launch control: hold launchRpm with th...\"]:7: attempt to compare nil with number",
            ),
        ];
        if let Some(last) = self.saved.output.last_mut() {
            last.again = 37;
            last.at = "14:08:45".into();
        }
        self.saved.picked = Some("getSensor".into());
        self.mark_error();
        self.to_end = true;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{bytes_of, found, push_out, OutKind, OutLine, SavedLua};
    use libretune_core::lua_reference::FOME_LUA;

    #[test]
    fn a_repeated_line_is_counted_not_added() {
        let mut out = Vec::new();
        for at in ["1", "2", "3"] {
            push_out(&mut out, at.into(), OutKind::Error, "LUA error x".into());
        }
        push_out(&mut out, "4".into(), OutKind::Printed, "hi".into());
        push_out(&mut out, "5".into(), OutKind::Error, "LUA error x".into());
        let seen: Vec<_> = out.iter().map(|l| (l.at.as_str(), l.again)).collect();
        assert_eq!(seen, [("3", 2), ("4", 0), ("5", 0)]);
    }

    #[test]
    fn the_size_reads_in_thousands() {
        assert_eq!(bytes_of(612, 8000), "612 of 8\u{2009}000 bytes");
        assert_eq!(bytes_of(0, 48), "0 of 48 bytes");
    }

    #[test]
    fn the_reference_finds_by_name_or_words() {
        let all = found(FOME_LUA, "");
        assert_eq!(
            all.first().map(|g| g.0),
            Some("Functions your script defines")
        );
        assert_eq!(all.iter().map(|g| g.1.len()).sum::<usize>(), FOME_LUA.len());
        let sensors = found(FOME_LUA, "GETSENSOR");
        let names: Vec<_> = sensors
            .iter()
            .flat_map(|g| g.1.iter().map(|f| &*f.name))
            .collect();
        assert_eq!(names, ["getSensor", "getSensorRaw"]);
        assert!(!found(FOME_LUA, "spark").is_empty(), "by its words");
        assert!(found(FOME_LUA, "zzzz").is_empty());
    }

    #[test]
    fn saved_lua_reads_back() {
        let s = SavedLua {
            script: Some("print(1)".into()),
            output: vec![OutLine {
                at: "09:00:00".into(),
                kind: OutKind::Error,
                text: "LUA error x".into(),
                again: 3,
            }],
            picked: Some("print".into()),
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SavedLua>(&json).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<SavedLua>("{}").unwrap(),
            SavedLua::default()
        );
    }
}
