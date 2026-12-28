//! The AI assistant, docked at the window's right, after the canvas's
//! `AiAssistant.dc.html` and `AiAssistantStates.dc.html`: a chat that reads
//! the tune and the logs, says what it read as it goes, and proposes
//! changes into a review where each one is accepted or rejected. Apply
//! writes the accepted ones (never a burn); a restore point is saved first.
//!
//! The backend does the work (`agent_send_message`, `agent_review`,
//! `agent_apply_proposals`, the chat files); this file keeps the chat and
//! draws it. A chat is saved in the project as it changes, its undecided
//! review included, and the project reopens it.

use std::collections::HashSet;
use std::path::Path;

use gpui_kit::base::text::TextView;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Position, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::agent::{
    AgentProgress, AgentTurnRequest, ApplyProposalsRequest, ChatHistory, ChatMessage, ChatSummary,
    SerializedMessage,
};
use libretune_backend::agent_review::{self, ReviewItem, Risk};
use libretune_backend::ai_setup::AiSetup;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::{AppData, Lt};
use crate::settings_model::Section;
use crate::theme::text;
use crate::ui::motion::spinner;
use crate::ui::{button, icon_path_button, primary_button, side_edge, tag, warn_note, Tone};
use crate::workspace::Workspace;

/// The panel's width to start with, and the range a drag keeps it in.
pub const WIDTH_DEFAULT: f32 = 420.0;
pub const WIDTH_MIN: f32 = 300.0;
pub const WIDTH_MAX: f32 = 680.0;

/// A width the panel can have; not-a-number gives the default.
pub fn clamp_width(width: f32) -> f32 {
    if width.is_nan() {
        WIDTH_DEFAULT
    } else {
        width.clamp(WIDTH_MIN, WIDTH_MAX)
    }
}

/// First questions for a new chat.
const SUGGESTIONS: [&str; 4] = [
    "Check the tune for problems",
    "What happened in the last log?",
    "Explain the warm-up enrichment",
    "Why might it stumble at light throttle?",
];

/// Message roles beyond the model's own two: what it read during a turn,
/// what Apply did, and a failed turn.
const ACTIVITY: &str = "activity";
const NOTE: &str = "note";
const ERROR: &str = "error";

/// The cells a bulk row lists before "Show All".
const CELLS_SHOWN: usize = 6;

/// The chat a project had open (`assistant/<project>.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct OpenChat {
    chat: Option<String>,
}

impl OpenChat {
    fn load(app_data: &Path, project_key: &str) -> Self {
        std::fs::read_to_string(crate::layout::project_file(
            app_data,
            "assistant",
            project_key,
        ))
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
    }

    fn save(&self, app_data: &Path, project_key: &str) {
        let path = crate::layout::project_file(app_data, "assistant", project_key);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let json = serde_json::to_string_pretty(self).expect("an OpenChat always serializes");
        let _ = std::fs::write(path, json);
    }
}

fn new_chat() -> ChatHistory {
    ChatHistory {
        id: String::new(),
        title: String::new(),
        messages: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
        pending: Vec::new(),
        decisions: Vec::new(),
        tokens: 0,
    }
}

/// A new chat's id, as the Tauri app made them: `chat-<millis>-<random>`.
fn new_chat_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    use std::hash::BuildHasher as _;
    let random = std::collections::hash_map::RandomState::new().hash_one(millis);
    format!("chat-{millis}-{:06x}", random & 0xff_ffff)
}

/// The messages the model sees again: its own and the user's.
fn history_of(messages: &[ChatMessage]) -> Vec<SerializedMessage> {
    messages
        .iter()
        .filter(|m| m.role == "user" || m.role == "assistant")
        .map(|m| SerializedMessage {
            role: m.role.clone(),
            content: m.content.clone(),
        })
        .collect()
}

/// "5 accepted, 1 rejected, 1 to decide".
fn tally(decisions: &[Option<bool>]) -> String {
    let yes = decisions.iter().filter(|d| **d == Some(true)).count();
    let no = decisions.iter().filter(|d| **d == Some(false)).count();
    let open = decisions.len() - yes - no;
    let mut parts = Vec::new();
    if yes > 0 {
        parts.push(format!("{yes} accepted"));
    }
    if no > 0 {
        parts.push(format!("{no} rejected"));
    }
    if open > 0 {
        parts.push(format!("{open} to decide"));
    }
    parts.join(", ")
}

/// Accept or reject every row. Accepting leaves the dangerous ones as they
/// are: each needs a click of its own.
fn set_all(decisions: &mut [Option<bool>], review: &[ReviewItem], accept: bool) {
    for (d, row) in decisions.iter_mut().zip(review) {
        if !accept || !row.valid() {
            *d = Some(false);
        } else if row.in_accept_all() {
            *d = Some(true);
        }
    }
}

/// A count with thin-space thousands, as numbers read elsewhere ("4 210").
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}

pub struct Assistant {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    setup: Option<AiSetup>,
    /// The project's key, while one is open (chats are kept in projects).
    project: Option<String>,
    chat: ChatHistory,
    /// The review's rows, one for each of `chat.pending`.
    review: Vec<ReviewItem>,
    /// The bulk rows showing every cell, not only the first few.
    all_cells: HashSet<usize>,
    input: Entity<TextareaState>,
    /// The question field has the keys (its frame lights up).
    input_focused: bool,
    /// A turn is running: what it has read so far, and what it reads now.
    working: bool,
    steps: Vec<String>,
    now: Option<String>,
    /// The step under way, as it will read once done.
    now_done: Option<String>,
    applying: bool,
    /// The question was sent: empty the field when next drawn.
    clear_input: bool,
    /// The chats list, while it's open.
    chats: Option<Vec<ChatSummary>>,
    /// What the question is about: a table's title, from its Ask button.
    context: Option<String>,
    /// The Lua tab is in front: the turn carries its script and output,
    /// and a script the assistant writes goes into its editor.
    pub(crate) lua_front: bool,
    /// The question field's placeholder is the Lua one.
    lua_placeholder: bool,
    scroll: ScrollHandle,
    dragging: bool,
    /// In a window of its own (its header is that window's title bar).
    popped: bool,
}

impl Assistant {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Ask about this tune…")
        });
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.send_typed(cx),
            InputEvent::Change => cx.notify(),
            InputEvent::Focus => {
                this.input_focused = true;
                cx.notify();
            }
            InputEvent::Blur => {
                this.input_focused = false;
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            backend,
            workspace,
            setup: None,
            project: None,
            chat: new_chat(),
            review: Vec::new(),
            all_cells: HashSet::new(),
            input,
            input_focused: false,
            working: false,
            steps: Vec::new(),
            now: None,
            now_done: None,
            applying: false,
            clear_input: false,
            chats: None,
            context: None,
            lua_front: false,
            lua_placeholder: false,
            scroll: ScrollHandle::new(),
            dragging: false,
            popped: false,
        };
        this.read_setup(cx);
        this
    }

    /// Read the provider setup again (Settings changed it).
    pub fn read_setup(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.ai_setup().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(setup)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.setup = Some(setup);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// A project opened (`Some`) or closed: its last chat comes back.
    pub fn project_changed(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if self.project == project {
            return;
        }
        self.project = project.clone();
        self.chat = new_chat();
        self.review.clear();
        self.chats = None;
        self.context = None;
        let (Some(key), Some(dir)) = (project, cx.try_global::<AppData>().map(|a| a.0.clone()))
        else {
            cx.notify();
            return;
        };
        if let Some(id) = OpenChat::load(&dir, &key).chat {
            self.open_chat(id, cx);
        }
        cx.notify();
    }

    fn remember_open_chat(&self, cx: &App) {
        if let (Some(key), Some(AppData(dir))) = (&self.project, cx.try_global::<AppData>()) {
            let chat = (!self.chat.id.is_empty()).then(|| self.chat.id.clone());
            OpenChat { chat }.save(dir, key);
        }
    }

    fn open_chat(&mut self, id: String, cx: &mut Context<Self>) {
        let load = self
            .backend
            .run(move |b| async move { b.agent_load_chat(id).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(chat)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.chat = chat;
                this.chats = None;
                this.review.clear();
                this.describe_review(cx);
                this.remember_open_chat(cx);
                this.scroll.scroll_to_bottom();
                cx.notify();
            });
        })
        .detach();
    }

    fn start_new_chat(&mut self, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.chat = new_chat();
        self.review.clear();
        self.chats = None;
        self.remember_open_chat(cx);
        cx.notify();
    }

    fn toggle_chats(&mut self, cx: &mut Context<Self>) {
        if self.chats.take().is_some() {
            cx.notify();
            return;
        }
        let list = self
            .backend
            .run(|b| async move { b.agent_list_chats().await });
        cx.spawn(async move |this, cx| {
            let list = list.await.ok().and_then(|r| r.ok()).unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.chats = Some(list);
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_chat(&mut self, id: String, cx: &mut Context<Self>) {
        if id == self.chat.id {
            self.chat = new_chat();
            self.review.clear();
            self.remember_open_chat(cx);
        }
        if let Some(list) = self.chats.as_mut() {
            list.retain(|c| c.id != id);
        }
        cx.notify();
        let delete = self
            .backend
            .run(move |b| async move { b.agent_delete_chat(id).await });
        cx.spawn(async move |_, _| {
            let _ = delete.await;
        })
        .detach();
    }

    /// Save the chat in the project (the demo's aren't kept).
    fn save_chat(&mut self, cx: &mut Context<Self>) {
        if self.project.is_none() || self.chat.messages.is_empty() {
            return;
        }
        if self.chat.id.is_empty() {
            self.chat.id = new_chat_id();
            self.remember_open_chat(cx);
        }
        let chat = self.chat.clone();
        let save = self
            .backend
            .run(move |b| async move { b.agent_save_chat(chat).await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(saved)) = save.await {
                let _ = this.update(cx, |this, _| {
                    if this.chat.id == saved.id && this.chat.created_at.is_empty() {
                        this.chat.created_at = saved.created_at;
                    }
                });
            }
        })
        .detach();
    }

    /// Ask about a table: the panel shows its tag and starts the question,
    /// the cursor after it. What the user typed stays.
    pub fn ask_about(&mut self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.context.replace(title.clone());
        self.input.update(cx, |input, cx| {
            if unasked(&input.value(), before.as_deref()) {
                let start = question_start(&title);
                // Filling a box of several lines puts the cursor first.
                let end = Position::new(0, start.chars().count() as u32);
                input.set_value(start, window, cx);
                input.set_cursor_position(end, window, cx);
            }
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// The Lua tab came to the front or left it.
    pub fn set_lua_front(&mut self, front: bool, cx: &mut Context<Self>) {
        if front != self.lua_front {
            self.lua_front = front;
            cx.notify();
        }
    }

    /// May it write the script (the config tier)?
    fn writes_lua(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|s| s.tier == libretune_backend::ai_setup::AiTier::Config)
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn send_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() || self.working || !self.ready() {
            return;
        }
        self.clear_input = true;
        self.send(text, cx);
    }

    fn ready(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| s.missing.is_none())
    }

    /// Ask `text`.
    fn send(&mut self, text: String, cx: &mut Context<Self>) {
        if self.working || !self.ready() {
            return;
        }
        let history = history_of(&self.chat.messages);
        if self.chat.title.is_empty() {
            self.chat.title = agent_review::chat_title(&text);
        }
        self.chat.messages.push(ChatMessage {
            role: "user".into(),
            content: text.clone(),
        });
        self.chats = None;
        self.working = true;
        self.steps.clear();
        self.now = Some("Thinking…".into());
        self.now_done = None;
        self.scroll.scroll_to_bottom();
        self.save_chat(cx);
        cx.notify();
        // With the Lua tab in front, the script and what the ECU printed.
        let lua = self
            .lua_front
            .then(|| {
                self.workspace
                    .upgrade()
                    .and_then(|w| w.read(cx).lua_context(cx))
            })
            .flatten();
        let mut system_prompt = agent_review::system_prompt(self.context.as_deref());
        if let Some(lua) = &lua {
            system_prompt.push_str("\n\n");
            system_prompt.push_str(&agent_review::lua_prompt(
                &lua.ecu,
                &lua.script,
                &lua.output,
                self.writes_lua(),
            ));
        }
        let request = AgentTurnRequest {
            user_message: text,
            history,
            system_prompt,
            unit_prefs: Some(agent_review::unit_prefs(&crate::units::Units::get(cx))),
            lua: lua.is_some(),
        };
        let turn = self
            .backend
            .run(move |b| async move { b.agent_send_message(request).await });
        cx.spawn(async move |this, cx| {
            let result = turn.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| this.turn_done(result, cx));
        })
        .detach();
    }

    fn turn_done(
        &mut self,
        result: Result<libretune_core::agent::orchestrator::Proposal, String>,
        cx: &mut Context<Self>,
    ) {
        self.working = false;
        self.now = None;
        if let Some(done) = self.now_done.take() {
            self.steps.push(done);
        }
        if !self.steps.is_empty() {
            self.chat.messages.push(ChatMessage {
                role: ACTIVITY.into(),
                content: std::mem::take(&mut self.steps).join("\n"),
            });
        }
        match result {
            Ok(proposal) => {
                if let Some(usage) = &proposal.usage {
                    self.chat.tokens += u64::from(usage.total_tokens);
                }
                let reply = proposal.reply.trim();
                self.chat.messages.push(ChatMessage {
                    role: "assistant".into(),
                    content: if reply.is_empty() {
                        "(No reply.)".into()
                    } else {
                        reply.to_string()
                    },
                });
                if let Some(lua) = proposal.lua {
                    self.chat.messages.push(ChatMessage {
                        role: NOTE.into(),
                        content: "Put a new script in the Lua editor, marked green: accept or \
                                  reject it there. Only you send it to the ECU."
                            .into(),
                    });
                    if let Some(w) = self.workspace.upgrade() {
                        w.update(cx, |w, cx| w.assistant_lua(lua.script, lua.reason, cx));
                    }
                }
                if !proposal.proposed.is_empty() {
                    let n = proposal.proposed.len();
                    self.chat.pending.extend(proposal.proposed);
                    self.chat.decisions.extend(std::iter::repeat_n(None, n));
                    self.describe_review(cx);
                }
            }
            Err(e) if e.contains("__cancelled__") => self.chat.messages.push(ChatMessage {
                role: NOTE.into(),
                content: "Stopped. Nothing was proposed.".into(),
            }),
            Err(e) => self.chat.messages.push(ChatMessage {
                role: ERROR.into(),
                content: e,
            }),
        }
        self.scroll.scroll_to_bottom();
        self.save_chat(cx);
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let stop = self.backend.run(|b| async move { b.agent_stop().await });
        cx.spawn(async move |_, _| {
            let _ = stop.await;
        })
        .detach();
    }

    /// The last question, asked again (after an error).
    fn try_again(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.chat.messages.iter().rposition(|m| m.role == "user") else {
            return;
        };
        let text = self.chat.messages[at].content.clone();
        self.chat.messages.truncate(at);
        self.send(text, cx);
    }

    /// Work out the review's rows for the pending changes.
    fn describe_review(&mut self, cx: &mut Context<Self>) {
        self.all_cells.clear();
        let pending = self.chat.pending.clone();
        if self.chat.decisions.len() != pending.len() {
            self.chat.decisions.resize(pending.len(), None);
        }
        if pending.is_empty() {
            self.review.clear();
            self.marks_changed(cx);
            return;
        }
        let read = self
            .backend
            .run(move |b| async move { b.agent_review(pending).await });
        cx.spawn(async move |this, cx| {
            if let Ok(rows) = read.await {
                let _ = this.update(cx, |this, cx| {
                    if rows.len() == this.chat.pending.len() {
                        this.review = rows;
                        this.marks_changed(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn decide(&mut self, index: usize, accept: bool, cx: &mut Context<Self>) {
        if let Some(d) = self.chat.decisions.get_mut(index) {
            *d = if *d == Some(accept) {
                None
            } else {
                Some(accept)
            };
        }
        self.marks_changed(cx);
        self.save_chat(cx);
        cx.notify();
    }

    fn decide_all(&mut self, accept: bool, cx: &mut Context<Self>) {
        set_all(&mut self.chat.decisions, &self.review, accept);
        self.marks_changed(cx);
        self.save_chat(cx);
        cx.notify();
    }

    /// The cells tables mark: the review's table rows and their decisions.
    pub fn marks(&self) -> Vec<(String, usize, usize, Option<bool>)> {
        self.review
            .iter()
            .flat_map(|r| {
                let decision = self.chat.decisions.get(r.index).copied().flatten();
                r.cell
                    .iter()
                    .chain(r.cells.iter().map(|c| &c.place))
                    .map(move |(table, x, y)| (table.clone(), *x, *y, decision))
            })
            .collect()
    }

    fn marks_changed(&self, cx: &mut Context<Self>) {
        let marks = self.marks();
        if let Some(w) = self.workspace.upgrade() {
            cx.defer(move |cx| {
                w.update(cx, |w, cx| w.set_assistant_marks(marks, cx));
            });
        }
    }

    /// Apply the accepted changes; the rejected ones go.
    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.applying {
            return;
        }
        let accepted: Vec<usize> = (0..self.chat.pending.len())
            .filter(|&i| self.chat.decisions.get(i).copied().flatten() == Some(true))
            .collect();
        if accepted.is_empty() {
            return;
        }
        let actions = accepted
            .iter()
            .map(|&i| self.chat.pending[i].action.clone())
            .collect();
        let groups: Vec<String> = accepted
            .iter()
            .filter_map(|&i| self.review.get(i).map(|r| r.group.clone()))
            .collect();
        let cells = accepted
            .iter()
            .map(|&i| self.chat.pending[i].cells.clone())
            .collect();
        self.applying = true;
        cx.notify();
        let apply = self.backend.run(move |b| async move {
            b.agent_apply_proposals(ApplyProposalsRequest { actions, cells })
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = apply.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.applying = false;
                match result {
                    Ok(done) => {
                        let applied = done.results.iter().filter(|r| r.applied).count();
                        let mut lines = vec![applied_headline(applied, &groups)];
                        for (r, group) in done.results.iter().zip(&groups) {
                            if let Some(e) = &r.error {
                                lines.push(format!("! Not applied ({group}): {e}"));
                            }
                        }
                        for w in &done.batch_warnings {
                            lines.push(format!("! {w}"));
                        }
                        if let Some(point) = &done.restore_point {
                            lines.push(format!("Restore point\t{point}"));
                        }
                        if let Some(sha) = &done.auto_committed {
                            lines.push(format!("Project history\t{}", &sha[..sha.len().min(8)]));
                        } else if let Some(message) = &done.suggest_commit {
                            lines.push(format!("To commit\t{message}"));
                        }
                        this.chat.messages.push(ChatMessage {
                            role: NOTE.into(),
                            content: lines.join("\n"),
                        });
                        this.chat.pending.clear();
                        this.chat.decisions.clear();
                        this.review.clear();
                        this.marks_changed(cx);
                        if applied > 0 {
                            if let Some(w) = this.workspace.upgrade() {
                                cx.defer(move |cx| w.update(cx, |w, cx| w.assistant_wrote(cx)));
                            }
                        }
                    }
                    Err(e) => this.chat.messages.push(ChatMessage {
                        role: ERROR.into(),
                        content: format!("Couldn't apply the changes: {e}"),
                    }),
                }
                this.scroll.scroll_to_bottom();
                this.save_chat(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The backend's word on how a turn is going.
    pub fn on_progress(&mut self, progress: AgentProgress, cx: &mut Context<Self>) {
        if !self.working {
            return;
        }
        // The step before is done once the next one starts.
        if let Some(done) = self.now_done.take() {
            self.steps.push(done);
        }
        match progress {
            AgentProgress::Thinking { .. } => self.now = Some("Thinking…".into()),
            AgentProgress::ReadingTool {
                tool, doing, done, ..
            } => {
                let doing = if doing.is_empty() {
                    tool.clone()
                } else {
                    doing
                };
                self.now = Some(format!("{doing}…"));
                self.now_done = Some(if done.is_empty() { tool } else { done });
            }
            AgentProgress::Done { .. } => self.now = None,
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn hide(&self, cx: &mut App) {
        if let Some(w) = self.workspace.upgrade() {
            w.update(cx, |w, cx| w.toggle_assistant(cx));
        }
    }

    /// In a window of its own, or back in the main one's side panel.
    pub fn set_popped(&mut self, popped: bool, cx: &mut Context<Self>) {
        if self.popped != popped {
            self.popped = popped;
            cx.notify();
        }
    }
}

/// "Applied 5 changes to VE Table 1." (or "… to 2 tables and settings").
fn applied_headline(applied: usize, groups: &[String]) -> String {
    let mut distinct: Vec<&String> = Vec::new();
    for g in groups {
        if !distinct.contains(&g) {
            distinct.push(g);
        }
    }
    let changes = if applied == 1 { "change" } else { "changes" };
    match distinct.as_slice() {
        [] => format!("Applied {applied} {changes}."),
        [one] if one.as_str() == "Settings" => format!("Applied {applied} {changes} to settings."),
        [one] => format!("Applied {applied} {changes} to {one}."),
        _ => format!("Applied {applied} {changes} in {} places.", distinct.len()),
    }
}

// ---------------------------------------------------------------- drawing

impl Assistant {
    fn header(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let ready = self.ready();
        let setup = self.setup.as_ref();
        let workspace = self.workspace.clone();
        let row = h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .pr(px(8.))
            .gap(px(8.))
            .child(
                Icon::empty()
                    .path(icon::SPARKLES)
                    .size(px(16.))
                    .text_color(colors.accent),
            )
            .child(
                div()
                    .text_size(lt.text(text::SECTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Assistant"),
            )
            .when_some(setup.filter(|_| ready), |row, s| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(colors.raised)
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::TINY))
                        .text_color(colors.muted)
                        .child(s.model.clone()),
                )
                .child(tag(
                    if self.lua_front && self.writes_lua() {
                        "Writes Lua"
                    } else {
                        s.tier.tag()
                    },
                    Tone::Accent,
                    lt,
                ))
            })
            .child(div().flex_1())
            .when(ready, |row| {
                row.child(
                    icon_path_button("assistant-chats", icon::CHATS, "Chats in this project")
                        .small()
                        .disabled(self.project.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_chats(cx))),
                )
                .child(
                    icon_path_button("assistant-new", icon::NEW_CHAT, "New chat")
                        .small()
                        .disabled(self.working || self.chat.messages.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.start_new_chat(cx))),
                )
            })
            .map(|row| {
                if self.popped {
                    // Back into the main window's side panel.
                    row.child(
                        icon_path_button("assistant-dock", icon::DOCK, "Dock")
                            .small()
                            .on_click(move |_, _, cx| {
                                let _ = workspace.update(cx, |w, cx| w.dock_assistant(cx));
                            }),
                    )
                } else {
                    row.child(
                        icon_path_button("assistant-pop-out", icon::EXTERNAL, "Open in New Window")
                            .small()
                            .on_click(move |_, _, cx| {
                                let _ = workspace.update(cx, |w, cx| w.pop_out_assistant(cx));
                            }),
                    )
                    .child(
                        icon_path_button(
                            "assistant-hide",
                            icon::HIDE_RIGHT,
                            crate::keys::tip("Hide the assistant", "view.toggle_assistant", cx),
                        )
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.hide(cx))),
                    )
                }
            });
        // In its own window the header is the title bar (it moves the
        // window, and leaves room for the window's buttons).
        if self.popped {
            TitleBar::new()
                .h(px(46.))
                .bg(colors.panel)
                .border_color(colors.border)
                .child(row)
                .into_any_element()
        } else {
            h_flex()
                .h(px(46.))
                .flex_shrink_0()
                .pl(px(16.))
                .border_b_1()
                .border_color(colors.border)
                .child(row)
                .into_any_element()
        }
    }

    fn not_set_up(&self, setup: &AiSetup, lt: &Lt) -> AnyElement {
        let colors = lt.colors;
        let workspace = self.workspace.clone();
        v_flex()
            .flex_1()
            .p(px(24.))
            .gap(px(14.))
            .child(
                Icon::empty()
                    .path(icon::SPARKLES)
                    .size(px(28.))
                    .text_color(colors.accent),
            )
            .child(
                div()
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Set up the assistant"),
            )
            .child(
                div()
                    .text_size(lt.text(text::BODY))
                    .line_height(relative(1.5))
                    .child(
                        "It uses your own AI account, or a model running on this computer. It \
                         reads the tune and your logs, explains what it sees, and proposes \
                         changes that you accept one by one. It never burns.",
                    ),
            )
            .child(warn_note(
                "An AI can be confidently wrong. A bad fuel or ignition value can damage an \
                 engine, so check each change before you apply it.",
                lt,
            ))
            .child(
                h_flex().child(
                    Button::new("assistant-setup")
                        .primary()
                        .icon(Icon::empty().path(icon::GENERAL))
                        .label("Set Up in Settings")
                        .on_click(move |_, _, cx| {
                            let _ = workspace.update(cx, |w, cx| {
                                w.open_settings_at(Some(Section::Assistant), cx)
                            });
                        }),
                ),
            )
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(match setup.missing {
                        Some(m) => format!("Still to do: {}.", m.to_lowercase()),
                        None => String::new(),
                    }),
            )
            .into_any_element()
    }

    fn empty_chat(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        v_flex()
            .pt(px(60.))
            .gap(px(14.))
            .child(
                div()
                    .text_size(lt.text(text::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Ask about this tune"),
            )
            .child(
                div()
                    .text_size(lt.text(text::BODY))
                    .text_color(colors.muted)
                    .child("It can read every table and setting, live data and your logs."),
            )
            .child(
                v_flex()
                    .gap(px(6.))
                    .children(SUGGESTIONS.iter().enumerate().map(|(i, q)| {
                        let q = q.to_string();
                        h_flex()
                            .id(("assistant-suggestion", i))
                            .px(px(12.))
                            .py(px(9.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.bg)
                            .cursor_pointer()
                            .hover(|s| s.bg(colors.raised))
                            .text_size(lt.text(text::BODY))
                            .child(q.clone())
                            .on_click(cx.listener(move |this, _, _, cx| this.send(q.clone(), cx)))
                    })),
            )
            .into_any_element()
    }

    fn message(&self, i: usize, m: &ChatMessage, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        match m.role.as_str() {
            "user" => div()
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(colors.raised)
                .text_size(lt.text(text::BODY))
                .line_height(relative(1.5))
                .child(m.content.clone())
                .into_any_element(),
            ACTIVITY => v_flex()
                .gap(px(4.))
                .children(m.content.lines().map(|l| step(l, false, lt)))
                .into_any_element(),
            NOTE => applied_note(&m.content, lt),
            ERROR => {
                let last = i + 1 == self.chat.messages.len();
                let workspace = self.workspace.clone();
                v_flex()
                    .gap(px(8.))
                    .child(danger_note(&m.content, lt))
                    .when(last && !self.working, |c| {
                        c.child(
                            h_flex()
                                .gap(px(8.))
                                .child(
                                    Button::new(("assistant-again", i))
                                        .outline()
                                        .icon(Icon::empty().path(icon::REFRESH))
                                        .label("Try Again")
                                        .on_click(cx.listener(|this, _, _, cx| this.try_again(cx))),
                                )
                                .child(
                                    Button::new(("assistant-settings", i))
                                        .ghost()
                                        .label("Settings…")
                                        .on_click(move |_, _, cx| {
                                            let _ = workspace.update(cx, |w, cx| {
                                                w.open_settings_at(Some(Section::Assistant), cx)
                                            });
                                        }),
                                ),
                        )
                    })
                    .into_any_element()
            }
            _ => TextView::markdown(("assistant-reply", i), m.content.clone())
                .text_size(lt.text(text::BODY))
                .into_any_element(),
        }
    }

    fn review_box(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.review.is_empty() {
            return None;
        }
        let colors = lt.colors;
        let mut body: Vec<AnyElement> = Vec::new();
        let mut group: Option<&str> = None;
        for row in &self.review {
            if group != Some(row.group.as_str()) {
                group = Some(row.group.as_str());
                let n = self.review.iter().filter(|r| r.group == row.group).count();
                let heading = if row.group == "Settings" {
                    format!("{n} {}", if n == 1 { "setting" } else { "settings" })
                } else {
                    format!(
                        "{n} {} to {}",
                        if n == 1 { "change" } else { "changes" },
                        row.group
                    )
                };
                body.push(
                    h_flex()
                        .min_h(px(38.))
                        .px(px(12.))
                        .when(!body.is_empty(), |h| {
                            h.border_t_1().border_color(colors.border)
                        })
                        .text_size(lt.text(text::SECTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading)
                        .into_any_element(),
                );
            }
            body.push(self.review_row(row, lt, cx));
        }
        let accepted = self
            .chat
            .decisions
            .iter()
            .filter(|d| **d == Some(true))
            .count();
        let undecided = || {
            let rows = self.review.iter().zip(&self.chat.decisions);
            rows.filter(|(_, d)| d.is_none()).map(|(row, _)| row)
        };
        // Accept All has something to take, or leaves something to the user.
        let open = undecided().any(|row| row.in_accept_all());
        let left_out = undecided().any(|row| row.valid() && !row.in_accept_all());
        body.push(
            h_flex()
                .gap(px(8.))
                .px(px(12.))
                .py(px(10.))
                .border_t_1()
                .border_color(colors.border)
                .bg(colors.chrome)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(lt.text(text::CAPTION))
                        .text_color(colors.muted)
                        .child(tally(&self.chat.decisions))
                        .when(left_out, |d| {
                            d.child(
                                div()
                                    .text_color(colors.warn)
                                    .child("Accept each dangerous one yourself"),
                            )
                        }),
                )
                .child(
                    Button::new("assistant-reject-all")
                        .outline()
                        .small()
                        .label("Reject All")
                        .on_click(cx.listener(|this, _, _, cx| this.decide_all(false, cx))),
                )
                .when(open, |r| {
                    r.child(
                        Button::new("assistant-accept-all")
                            .outline()
                            .small()
                            .label("Accept All")
                            .on_click(cx.listener(|this, _, _, cx| this.decide_all(true, cx))),
                    )
                })
                .child(
                    primary_button(
                        "assistant-apply",
                        if self.applying {
                            "Applying…".to_string()
                        } else {
                            format!("Apply {accepted}")
                        },
                    )
                    .small()
                    .icon(Icon::empty().path(icon::CHECK))
                    .disabled(accepted == 0 || self.applying)
                    .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                )
                .into_any_element(),
        );
        Some(
            v_flex()
                .gap(px(8.))
                .child(
                    v_flex()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.panel)
                        .overflow_hidden()
                        .children(body),
                )
                .child(
                    div()
                        .text_size(lt.text(text::CAPTION))
                        .text_color(colors.muted)
                        .line_height(relative(1.45))
                        .child(
                            "Applying writes to the tune and the ECU's memory, not its flash: \
                             Burn keeps it. A restore point is saved first.",
                        ),
                )
                .into_any_element(),
        )
    }

    fn review_row(&self, row: &ReviewItem, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let decision = self.chat.decisions.get(row.index).copied().flatten();
        let index = row.index;
        let struck = decision == Some(false);
        let value_color = if struck { colors.faint } else { colors.muted };
        let tagged: AnyElement = match (row.risk, &row.change) {
            (Some(risk), _) => tag(
                risk.label(),
                match risk {
                    Risk::Safe => Tone::Neutral,
                    Risk::Caution => Tone::Warn,
                    Risk::Dangerous => Tone::Danger,
                },
                lt,
            )
            .into_any_element(),
            (None, Some(change)) => tag(change.clone(), Tone::Warn, lt).into_any_element(),
            (None, None) => div().into_any_element(),
        };
        let mut subs: Vec<(String, Hsla)> = Vec::new();
        if let Some(d) = &row.detail {
            subs.push((d.clone(), colors.muted));
        }
        if let Some(c) = &row.clamp {
            subs.push((c.clone(), colors.warn));
        }
        for w in &row.warnings {
            subs.push((w.clone(), colors.warn));
        }
        for e in &row.errors {
            subs.push((format!("Can't apply: {e}"), colors.danger));
        }
        if let Some(r) = &row.reason {
            subs.push((r.clone(), colors.muted));
        }
        let new_text = if row.units.is_empty() || row.cell.is_some() {
            row.new.clone()
        } else {
            format!("{} {}", row.new, row.units)
        };
        v_flex()
            .border_t_1()
            .border_color(colors.border)
            .when(decision == Some(true), |r| r.bg(colors.ok_tint))
            .child(
                h_flex()
                    .min_h(px(34.))
                    .px(px(12.))
                    .py(px(4.))
                    .gap(px(8.))
                    .text_size(lt.text(text::CONTROL))
                    .child(
                        div()
                            .w(px(96.))
                            .flex_shrink_0()
                            .truncate()
                            .when(row.cell.is_some(), |d| d.font_family(text::NUM_FONT))
                            .text_color(if struck { colors.faint } else { colors.text })
                            .when(struck, |d| d.line_through())
                            .child(row.target.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            // Two ranges, or two long options, take two lines.
                            .flex_wrap()
                            .gap_x(px(4.))
                            .font_family(text::NUM_FONT)
                            .text_color(value_color)
                            .when(struck, |d| d.line_through())
                            .children(row.old.clone())
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .when(row.old.is_some(), |d| d.child("→"))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if struck {
                                                colors.faint
                                            } else {
                                                colors.text
                                            })
                                            .child(new_text),
                                    ),
                            ),
                    )
                    .child(tagged)
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .child(
                                Button::new(("assistant-reject", index))
                                    .ghost()
                                    .small()
                                    .icon(Icon::empty().path(icon::MULTIPLY))
                                    .tooltip("Reject")
                                    .when(struck, |b| b.outline())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.decide(index, false, cx)
                                    })),
                            )
                            .child(
                                Button::new(("assistant-accept", index))
                                    .ghost()
                                    .small()
                                    .icon(Icon::empty().path(icon::CHECK))
                                    .tooltip(if row.valid() {
                                        "Accept"
                                    } else {
                                        "It can't be applied"
                                    })
                                    .disabled(!row.valid())
                                    .when(decision == Some(true), |b| b.outline())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.decide(index, true, cx)
                                    })),
                            ),
                    ),
            )
            .children(subs.into_iter().map(|(t, color)| {
                div()
                    .pl(px(116.))
                    .pr(px(12.))
                    .pb(px(8.))
                    .text_size(lt.text(text::CAPTION))
                    .line_height(relative(1.45))
                    .text_color(color)
                    .child(t)
            }))
            .children(self.review_cells(row, value_color, lt, cx))
            .into_any_element()
    }

    /// Each cell a bulk operation changes, the first few until asked for all.
    fn review_cells(
        &self,
        row: &ReviewItem,
        color: Hsla,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (index, n) = (row.index, row.cells.len());
        if n == 0 {
            return None;
        }
        let all = self.all_cells.contains(&index);
        let shown = if all { n } else { n.min(CELLS_SHOWN) };
        Some(
            v_flex()
                .pl(px(116.))
                .pr(px(12.))
                .pb(px(8.))
                .gap(px(2.))
                .text_size(lt.text(text::CAPTION))
                .font_family(text::NUM_FONT)
                .text_color(color)
                .children(row.cells[..shown].iter().map(|c| {
                    h_flex()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().truncate().child(c.at.clone()))
                        .child(format!("{} → {}", c.old, c.new))
                }))
                .when(n > CELLS_SHOWN, |list| {
                    let label = if all {
                        "Show Fewer Cells".to_string()
                    } else {
                        format!("Show All {n} Cells")
                    };
                    list.child(h_flex().pt(px(4.)).child(
                        button(("assistant-cells", index), label).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if !this.all_cells.remove(&index) {
                                    this.all_cells.insert(index);
                                }
                                cx.notify();
                            },
                        )),
                    ))
                })
                .into_any_element(),
        )
    }

    fn chats_list(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.chats.as_ref()?;
        let colors = lt.colors;
        let rows: Vec<AnyElement> = if list.is_empty() {
            vec![div()
                .px(px(10.))
                .py(px(8.))
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child("No chats yet.")
                .into_any_element()]
        } else {
            list.iter()
                .enumerate()
                .map(|(i, c)| {
                    let (id, del) = (c.id.clone(), c.id.clone());
                    let on = c.id == self.chat.id;
                    let when = chrono::DateTime::parse_from_rfc3339(&c.updated_at)
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%-d %b, %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default();
                    h_flex()
                        .id(("assistant-chat", i))
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(on, |r| r.bg(colors.accent_tint))
                        .when(!on, |r| r.hover(|s| s.bg(colors.raised)))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(lt.text(text::BODY))
                                        .child(c.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(lt.text(text::CAPTION))
                                        .text_color(colors.muted)
                                        .child(format!(
                                            "{} {} · {when}",
                                            c.message_count,
                                            if c.message_count == 1 {
                                                "message"
                                            } else {
                                                "messages"
                                            }
                                        )),
                                ),
                        )
                        .child(
                            icon_path_button(
                                ("assistant-chat-delete", i),
                                icon::DELETE,
                                "Delete this chat",
                            )
                            .small()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.delete_chat(del.clone(), cx)
                                },
                            )),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.open_chat(id.clone(), cx)))
                        .into_any_element()
                })
                .collect()
        };
        Some(
            v_flex()
                .absolute()
                .top(px(44.))
                .right(px(10.))
                .w(px(300.))
                .max_h(px(420.))
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(colors.border_strong)
                .bg(colors.overlay)
                .shadow_lg()
                .child(
                    div()
                        .px(px(10.))
                        .pt(px(6.))
                        .pb(px(4.))
                        .text_size(lt.text(text::TINY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.muted)
                        .child("CHATS IN THIS PROJECT"),
                )
                .child(
                    v_flex()
                        .id("assistant-chat-list")
                        .overflow_y_scroll()
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    fn composer(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let empty = self.input.read(cx).value().trim().is_empty();
        let caption = if self.working {
            "Working: Stop ends it without proposing anything.".to_string()
        } else if self.lua_front && self.ready() {
            if self.writes_lua() {
                "It writes into the editor for you to accept. Only you send a script to the ECU."
                    .to_string()
            } else {
                "It explains but doesn't write the script: for that, allow \
                 configuration changes in Settings › AI Assistant."
                    .to_string()
            }
        } else if self.chat.tokens > 0 {
            format!(
                "Enter sends, Shift+Enter starts a new line. {} tokens in this chat.",
                grouped(self.chat.tokens)
            )
        } else {
            "Enter sends, Shift+Enter starts a new line.".to_string()
        };
        let focused = self.input_focused;
        v_flex()
            .flex_shrink_0()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(14.))
            .gap(px(8.))
            .border_t_1()
            .border_color(colors.border)
            .child(
                v_flex()
                    .px(px(12.))
                    .py(px(10.))
                    .gap(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if focused {
                        colors.accent
                    } else {
                        colors.border_strong
                    })
                    .bg(colors.bg)
                    .child(
                        Textarea::new(&self.input)
                            .appearance(false)
                            .px_0()
                            .text_size(lt.text(text::BODY)),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .when_some(self.context.clone(), |r, title| {
                                r.child(
                                    h_flex()
                                        .id("assistant-context")
                                        .gap(px(4.))
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(colors.raised)
                                        .text_size(lt.text(text::TINY))
                                        .text_color(colors.muted)
                                        .cursor_pointer()
                                        .child(
                                            Icon::empty()
                                                .path(icon::TABLE)
                                                .size(px(12.))
                                                .text_color(colors.muted),
                                        )
                                        .child(title)
                                        .child(
                                            Icon::empty()
                                                .path(icon::MULTIPLY)
                                                .size(px(10.))
                                                .text_color(colors.faint),
                                        )
                                        .tooltip(|window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                "What the question is about. Click to drop it.",
                                            )
                                            .build(window, cx)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.context = None;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(self.lua_front, |r| {
                                r.child(tag("Lua script", Tone::Neutral, lt)).child(tag(
                                    "Output",
                                    Tone::Neutral,
                                    lt,
                                ))
                            })
                            .child(div().flex_1())
                            .child(if self.working {
                                Button::new("assistant-stop")
                                    .outline()
                                    .small()
                                    .icon(Icon::empty().path(icon::STOP))
                                    .label("Stop")
                                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                                    .into_any_element()
                            } else {
                                Button::new("assistant-send")
                                    .primary()
                                    .small()
                                    .icon(Icon::empty().path(icon::SEND))
                                    .tooltip("Send (Enter)")
                                    .disabled(empty || !self.ready())
                                    .on_click(cx.listener(|this, _, _, cx| this.send_typed(cx)))
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(lt.text(text::CAPTION))
                    .text_color(colors.muted)
                    .child(caption),
            )
    }
}

/// How a question about a table starts.
fn question_start(table: &str) -> String {
    format!("About {table}: ")
}

/// Whether nothing has been asked yet in `typed`: it's empty, or only the
/// start that Ask put there for the table `before`.
fn unasked(typed: &str, before: Option<&str>) -> bool {
    let typed = typed.trim();
    typed.is_empty() || before.is_some_and(|t| typed == question_start(t).trim())
}

/// A step of a turn: a check when done, a spinner while under way.
fn step(line: &str, now: bool, lt: &Lt) -> AnyElement {
    let colors = lt.colors;
    h_flex()
        .items_start()
        .gap(px(8.))
        .text_size(lt.text(text::CONTROL))
        .text_color(if now { colors.text } else { colors.muted })
        .child(div().pt(px(3.)).flex_shrink_0().child(if now {
            spinner("assistant-step", 13., colors.accent).into_any_element()
        } else {
            Icon::empty()
                .path(icon::CHECK)
                .size(px(13.))
                .text_color(colors.ok)
                .into_any_element()
        }))
        .child(div().flex_1().min_w_0().child(line.to_string()))
        .into_any_element()
}

/// What Apply did: a headline, then problems ("! …") and facts
/// ("name\tvalue").
fn applied_note(content: &str, lt: &Lt) -> AnyElement {
    let colors = lt.colors;
    let mut lines = content.lines();
    let headline = lines.next().unwrap_or_default().to_string();
    let applied = headline.starts_with("Applied") && !headline.starts_with("Applied 0");
    let mut facts: Vec<AnyElement> = Vec::new();
    for line in lines {
        if let Some(problem) = line.strip_prefix("! ") {
            facts.push(
                div()
                    .text_size(lt.text(text::CAPTION))
                    .text_color(colors.warn)
                    .line_height(relative(1.45))
                    .child(problem.to_string())
                    .into_any_element(),
            );
        } else if let Some((name, value)) = line.split_once('\t') {
            facts.push(
                h_flex()
                    .gap(px(10.))
                    .text_size(lt.text(text::CAPTION))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .text_color(colors.muted)
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(text::NUM_FONT)
                            .child(value.to_string()),
                    )
                    .into_any_element(),
            );
        }
    }
    v_flex()
        .gap(px(8.))
        .child(
            h_flex()
                .items_start()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(if applied {
                    colors.accent_tint
                } else {
                    colors.raised
                })
                .text_size(lt.text(text::CONTROL))
                .line_height(relative(1.5))
                .child(
                    Icon::empty()
                        .path(if applied { icon::CHECK } else { icon::INFO })
                        .size(px(14.))
                        .mt(px(3.))
                        .text_color(if applied { colors.accent } else { colors.faint }),
                )
                .child(div().flex_1().min_w_0().child(if applied {
                    format!("{headline} Not burned yet: Burn keeps them, Undo takes them back.")
                } else {
                    headline
                })),
        )
        .children(facts)
        .into_any_element()
}

fn danger_note(content: &str, lt: &Lt) -> impl IntoElement {
    let colors = lt.colors;
    h_flex()
        .items_start()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(8.))
        .bg(colors.danger_tint)
        .text_size(lt.text(text::CONTROL))
        .line_height(relative(1.5))
        .child(
            Icon::empty()
                .path(icon::WARNING)
                .size(px(14.))
                .mt(px(3.))
                .text_color(colors.danger),
        )
        .child(div().flex_1().min_w_0().child(content.to_string()))
}

impl Render for Assistant {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.clear_input) {
            self.input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        if self.lua_placeholder != self.lua_front {
            self.lua_placeholder = self.lua_front;
            let text = if self.lua_front {
                "Describe what the script should do…"
            } else {
                "Ask about this tune…"
            };
            self.input
                .update(cx, |i, cx| i.set_placeholder(text, window, cx));
        }
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let header = self.header(&lt, cx);
        let body: AnyElement = match self.setup.clone() {
            None => div().flex_1().into_any_element(),
            Some(setup) if setup.missing.is_some() => self.not_set_up(&setup, &lt),
            Some(_) => {
                let mut items: Vec<AnyElement> = Vec::new();
                if self.chat.messages.is_empty() && !self.working {
                    items.push(self.empty_chat(&lt, cx));
                }
                let messages = self.chat.messages.clone();
                for (i, m) in messages.iter().enumerate() {
                    items.push(self.message(i, m, &lt, cx));
                }
                if self.working {
                    let mut steps: Vec<AnyElement> =
                        self.steps.iter().map(|s| step(s, false, &lt)).collect();
                    if let Some(now) = &self.now {
                        steps.push(step(now, true, &lt));
                    }
                    items.push(v_flex().gap(px(4.)).children(steps).into_any_element());
                }
                if let Some(review) = self.review_box(&lt, cx) {
                    items.push(review);
                }
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("assistant-chat-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .p(px(16.))
                            .gap(px(14.))
                            .children(items),
                    )
                    .child(self.composer(&lt, cx))
                    .into_any_element()
            }
        };
        let chats = self.chats_list(&lt, cx);
        let workspace = self.workspace.clone();
        let reset = self.workspace.clone();
        let popped = self.popped;
        v_flex()
            .relative()
            .size_full()
            .bg(colors.panel)
            .when(!popped, |p| p.border_l_1())
            .border_color(colors.border)
            .font_family(text::UI_FONT)
            .child(header)
            .child(body)
            .children(chats)
            .when(!popped, |p| {
                p.child(side_edge(
                    "assistant-edge",
                    self.dragging,
                    &lt,
                    move |x, _, cx| {
                        let _ = workspace.update(cx, |w, cx| w.start_assistant_resize(x, cx));
                    },
                    move |_, cx| {
                        let _ = reset.update(cx, |w, cx| w.set_assistant_width(WIDTH_DEFAULT, cx));
                    },
                ))
            })
    }
}

impl Assistant {
    pub fn set_dragging(&mut self, dragging: bool, cx: &mut Context<Self>) {
        if self.dragging != dragging {
            self.dragging = dragging;
            cx.notify();
        }
    }
}

/// Debug builds: made-up chats for screenshots
/// (`LIBRETUNE_DEBUG_OPEN=Assistant:<which>`), on a made-up provider set
/// up in the scratch settings (a screenshot run keeps the key in memory).
#[cfg(debug_assertions)]
impl Assistant {
    pub fn debug_seed(&mut self, which: String, cx: &mut Context<Self>) {
        use libretune_backend::ai_setup::AiChoice;
        if which == "setup" {
            return;
        }
        let tier = if which == "lua" { "config" } else { "tune" };
        let ready = self.backend.run(move |b| async move {
            let _ = b.ai_choose(AiChoice::Anthropic).await;
            for (k, v) in [
                ("ai_api_key", "sk-ant-debug-4f2a"),
                ("ai_risk_acknowledged", "true"),
                ("ai_assistant_enabled", "true"),
                ("ai_capability_tier", tier),
            ] {
                let _ = b.update_setting(k.into(), v.into()).await;
            }
            let ve = b.get_table_data("veTableTbl".into()).await.ok();
            (b.ai_setup().await.ok(), ve)
        });
        cx.spawn(async move |this, cx| {
            let Ok((setup, ve)) = ready.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.setup = setup;
                this.debug_fill(&which, ve, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn debug_fill(
        &mut self,
        which: &str,
        ve: Option<libretune_backend::table_internals::TableData>,
        cx: &mut Context<Self>,
    ) {
        use libretune_core::action_scripting::Action;
        use libretune_core::agent::orchestrator::{ProposedAction, ValidationResult};
        use libretune_core::agent::safety::CellChange;
        use libretune_core::agent::tiers::ConstantSafetyTier;
        let say = |role: &str, content: &str| ChatMessage {
            role: role.into(),
            content: content.into(),
        };
        self.chat = new_chat();
        self.chat.title = "Stumble at 2 500–3 000 rpm".into();
        match which {
            "new" => {
                self.context = Some("VE Table".into());
            }
            "lua" => {
                // The Lua board: a script that stopped, the fix in the editor.
                self.chat.title = "Launch control".into();
                self.chat.tokens = 3120;
                self.chat.messages.push(say(
                    "user",
                    "Launch control: hold 4 000 rpm with the clutch in and the car stopped, by cutting sparks.",
                ));
                self.chat.messages.push(say(
                    "assistant",
                    "Done: it's in the editor. Send it to the ECU when you're happy with it.",
                ));
                self.chat.messages.push(say("user", "It stopped. Fix it?"));
                self.chat.messages.push(say(
                    ACTIVITY,
                    "Read the Lua reference: onTick, getSensor, getDigital, setSparkSkipRatio\nChecked the script",
                ));
                self.chat.messages.push(say(
                    "assistant",
                    "`getSensor` gives nil for a sensor that isn't set up, and this car has no \
                     speed sensor, so line 7 compared nil with a number. I default the readings \
                     to **0** and keep the rest as it was.",
                ));
                self.chat.messages.push(say(
                    NOTE,
                    "Put a new script in the Lua editor, marked green: accept or reject it there. Only you send it to the ECU.",
                ));
                let script = r#"-- Launch control: hold launchRpm with the clutch in
local launchRpm = 4000

function onTick()
  local speed = getSensor("VehicleSpeed") or 0
  local rpm = getSensor("Rpm") or 0
  local clutchIn = getDigital(0)  -- 0: clutch down

  if clutchIn and speed < 3 and rpm > launchRpm then
    setSparkSkipRatio(0.5)  -- cut half the sparks
    setTimingAdd(-10)
  else
    setSparkSkipRatio(0)
    setTimingAdd(0)
  end
end
"#;
                let me = self.workspace.clone();
                cx.spawn(async move |_, cx| {
                    // After the Lua tab's own seed.
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(800))
                        .await;
                    let _ = me.update(cx, |w, cx| {
                        w.assistant_lua(
                            script.to_string(),
                            Some(
                                "Defaults the sensor readings to 0 so a missing one can't stop it."
                                    .into(),
                            ),
                            cx,
                        )
                    });
                })
                .detach();
            }
            "chats" => {
                self.chats = Some(
                    [
                        ("Stumble at 2 500–3 000 rpm", 12, "2026-12-20T14:31:00Z"),
                        ("Idle hunts when warm", 6, "2026-12-18T09:12:00Z"),
                        ("Boost target on E85", 9, "2026-12-15T19:40:00Z"),
                        ("Cold start, first try", 4, "2026-12-11T07:05:00Z"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (t, n, when))| ChatSummary {
                        id: if i == 0 {
                            "seed".into()
                        } else {
                            format!("seed-{i}")
                        },
                        title: t.into(),
                        message_count: n,
                        created_at: when.into(),
                        updated_at: when.into(),
                    })
                    .collect(),
                );
            }
            "working" => {
                self.chat.messages.push(say(
                    "user",
                    "Idle hunts between 750 and 950 when it's warm. What would you change?",
                ));
                self.working = true;
                self.steps = vec!["Read Idle Target RPM".into(), "Read idlePidP".into()];
                self.now = Some("Looking at the log…".into());
            }
            "applied" => {
                self.chat.tokens = 6880;
                self.chat.messages.push(say("user", "Apply them."));
                self.chat.messages.push(say(
                    NOTE,
                    "Applied 5 changes to VE Table.\nRestore point\tbefore-ai-2026-12-20-1432.msq\nProject history\t3f9c2a1e",
                ));
                self.chat.messages.push(say("user", "And the warm-up?"));
                self.chat.messages.push(say(
                    ERROR,
                    "Anthropic refused the request: the API key isn't valid (HTTP 401). Check it in Settings › AI Assistant.",
                ));
            }
            _ => {
                // "review": a question, what it read, its answer and changes.
                self.chat.tokens = 4210;
                self.context = Some("VE Table".into());
                self.chat.messages.push(say(
                    "user",
                    "It stumbles a bit at 2 500–3 000 rpm on light throttle. Is it lean there?",
                ));
                self.chat.messages.push(say(
                    ACTIVITY,
                    "Read VE Table\nRead AFR Target Table\nLooked at the log",
                ));
                self.chat.messages.push(say(
                    "assistant",
                    "Yes. Between **2 400** and **3 200** rpm at **50–60 kPa** the AFR ran \
                     0.5–0.9 leaner than the target, and those cells sit below their \
                     neighbours. I'd raise six of them by 3–6 %, and start the accel \
                     enrichment a little sooner.",
                ));
                let cells = [
                    (9, 10, 1.053_f64),
                    (9, 11, 1.041),
                    (10, 10, 1.06),
                    (10, 11, 1.32),
                    (11, 10, 1.032),
                    (11, 11, 1.03),
                ];
                for (x, y, k) in cells {
                    let old = ve
                        .as_ref()
                        .and_then(|t| t.z_values.get(y).and_then(|r| r.get(x)).copied())
                        .unwrap_or(60.0);
                    let clamped = k > 1.15;
                    self.chat.pending.push(ProposedAction {
                        action: Action::TableEdit {
                            table_name: "veTableTbl".into(),
                            x_index: x as u16,
                            y_index: y as u16,
                            new_value: old * k.min(1.2),
                            old_value: None,
                        },
                        safety_tier: ConstantSafetyTier::Caution,
                        validation: ValidationResult::Ok { warnings: vec![] },
                        clamped_from: clamped.then_some(old * k),
                        clamp_reason: clamped
                            .then(|| format!("kept to {:.2} units per change", old * 0.2)),
                        reason: None,
                        cells: Vec::new(),
                    });
                }
                let cells: Vec<CellChange> = (0..16)
                    .map(|x| {
                        let old = ve
                            .as_ref()
                            .and_then(|t| t.z_values.get(3).and_then(|r| r.get(x)).copied())
                            .unwrap_or(40.0);
                        CellChange {
                            x: x as u16,
                            y: 3,
                            old,
                            new: old * 1.04,
                        }
                    })
                    .collect();
                self.chat.pending.push(ProposedAction {
                    action: Action::BulkOperation {
                        operation: "scale".into(),
                        table_name: "veTableTbl".into(),
                        cells: cells.iter().map(|c| (c.x, c.y)).collect(),
                        parameters: [("factor".to_string(), 1.04)].into(),
                        old_values: None,
                    },
                    safety_tier: ConstantSafetyTier::Caution,
                    validation: ValidationResult::Ok { warnings: vec![] },
                    clamped_from: None,
                    clamp_reason: None,
                    reason: None,
                    cells,
                });
                self.chat.pending.push(ProposedAction {
                    action: Action::ConstantChange {
                        constant_name: "tpsAccelEnrichmentThreshold".into(),
                        new_value: 30.0,
                        old_value: None,
                    },
                    safety_tier: ConstantSafetyTier::Caution,
                    validation: ValidationResult::Ok { warnings: vec![] },
                    clamped_from: None,
                    clamp_reason: None,
                    reason: Some("Accel enrichment starts at a smaller throttle movement.".into()),
                    cells: Vec::new(),
                });
                self.chat.decisions = vec![
                    Some(true),
                    Some(true),
                    Some(true),
                    Some(true),
                    Some(true),
                    Some(false),
                    None,
                    None,
                ];
                self.describe_review(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use libretune_backend::agent::ChatMessage;

    use super::{
        applied_headline, clamp_width, grouped, history_of, question_start, set_all, tally,
        unasked, ReviewItem, Risk, WIDTH_DEFAULT,
    };

    #[test]
    fn asking_about_another_table_replaces_only_an_unasked_question() {
        assert!(unasked("  ", None));
        assert!(unasked(&question_start("VE Table"), Some("VE Table")));
        assert!(!unasked("About VE Table: why 95?", Some("VE Table")));
        assert!(!unasked("About VE Table: ", Some("AFR Table")));
        assert!(!unasked("Why does it stumble?", None));
    }

    #[test]
    fn the_model_sees_only_questions_and_replies() {
        let m = |role: &str| ChatMessage {
            role: role.into(),
            content: role.into(),
        };
        let history = history_of(&[
            m("user"),
            m("activity"),
            m("assistant"),
            m("note"),
            m("error"),
        ]);
        let roles: Vec<_> = history.iter().map(|h| h.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant"]);
    }

    #[test]
    fn the_review_counts_what_is_decided() {
        assert_eq!(
            tally(&[Some(true), Some(true), Some(false), None]),
            "2 accepted, 1 rejected, 1 to decide"
        );
        assert_eq!(tally(&[None, None]), "2 to decide");
    }

    #[test]
    fn accept_all_leaves_dangerous_settings_to_a_click_of_their_own() {
        let row = |risk, errors: &[&str]| ReviewItem {
            index: 0,
            group: "Settings".into(),
            target: String::new(),
            old: None,
            new: String::new(),
            units: String::new(),
            change: None,
            risk,
            reason: None,
            clamp: None,
            detail: None,
            warnings: Vec::new(),
            errors: errors.iter().map(|e| e.to_string()).collect(),
            cell: None,
            cells: Vec::new(),
        };
        let rows = [
            row(None, &[]),
            row(Some(Risk::Caution), &[]),
            row(Some(Risk::Dangerous), &[]),
            row(Some(Risk::Dangerous), &[]),
            row(Some(Risk::Safe), &["no such setting"]),
        ];
        let mut decisions = [None, Some(false), None, Some(true), None];
        set_all(&mut decisions, &rows, true);
        assert_eq!(
            decisions,
            [Some(true), Some(true), None, Some(true), Some(false)]
        );
        set_all(&mut decisions, &rows, false);
        assert_eq!(decisions, [Some(false); 5]);
    }

    #[test]
    fn the_headline_names_one_place_or_counts_them() {
        let one = vec!["VE Table 1".to_string(); 3];
        assert_eq!(
            applied_headline(3, &one),
            "Applied 3 changes to VE Table 1."
        );
        assert_eq!(
            applied_headline(1, &["Settings".to_string()]),
            "Applied 1 change to settings."
        );
        let two = vec!["VE Table 1".to_string(), "Settings".to_string()];
        assert_eq!(applied_headline(2, &two), "Applied 2 changes in 2 places.");
    }

    #[test]
    fn tokens_read_in_groups_and_widths_stay_in_range() {
        assert_eq!(grouped(4210), "4\u{2009}210");
        assert_eq!(grouped(999), "999");
        assert_eq!(clamp_width(f32::NAN), WIDTH_DEFAULT);
        assert_eq!(clamp_width(10_000.0), super::WIDTH_MAX);
    }
}
