//! Tools › ECU Console: text commands to a rusEFI, FOME or epicEFI ECU,
//! beside the tuning link. The commands panel lists what the ECU answers to
//! `help`, grouped and described where LibreTune knows the command; typing
//! completes from the same list, ↑ ↓ go through earlier commands, and a
//! command that changes the ECU asks first.
//!
//! The transcript and the commands sent are kept with the tab, so it
//! reopens as it was left.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::console::{
    console_asks, console_reply_is_error, ConsoleCommandInfo, CONSOLE_GROUPS, NO_OUTPUT,
};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, note, page_heading, search_field, section_box, side_edge, side_toggle, tag, warn_note,
    SideColumn, SideDrag, SideFold, Tone,
};

/// How the tab was left (`ViewState.console`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedConsole {
    /// The transcript, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// The commands sent, oldest first (↑ goes back through them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<String>,
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

/// A line of the transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The time a command was sent ("14:02:11"); empty on its reply.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    pub kind: Kind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// What was sent.
    Command,
    /// What the ECU said.
    Reply,
    /// The ECU or the link saying something went wrong.
    Error,
    /// LibreTune's own word ("Not sent.").
    Note,
}

/// The transcript kept with the tab, at most.
const MAX_LINES: usize = 2000;
/// The commands kept for ↑, at most.
const MAX_SENT: usize = 200;
/// Completions shown at once.
const MAX_MATCHES: usize = 6;
/// The checks on whether the console can be used, repeated while open.
const RECHECK: Duration = Duration::from_secs(2);
/// The side column's gap from the transcript.
const GAP: f32 = 24.0;

pub struct ConsoleView {
    backend: BackendHandle,
    saved: SavedConsole,
    input: Option<Entity<InputState>>,
    find: Option<Entity<InputState>>,
    /// The ECU's commands, once read (cleared when the link goes).
    commands: Option<Vec<ConsoleCommandInfo>>,
    reading: bool,
    /// "FOME", for the panel's caption.
    ecu: Option<String>,
    /// Why the console can't be used now.
    blocker: Option<String>,
    sending: bool,
    /// A command that asks first, waiting for an answer.
    asking: Option<String>,
    /// The completion picked.
    pick: usize,
    /// Esc closed the completions, until the text changes.
    closed: bool,
    /// Where ↑ ↓ are in `saved.sent`.
    recall: Option<usize>,
    /// The next input change is ours (recall, completion), not typing.
    setting: bool,
    scroll: ScrollHandle,
    /// Scroll to the end at the next frame.
    to_end: bool,
    problem: Option<String>,
    side_drag: Option<SideDrag>,
    side_fold: SideFold,
    /// A screenshot seed: the checks leave it alone.
    frozen: bool,
    /// Text to type on the line at the next frame (screenshots).
    typed: Option<String>,
    _subs: Vec<Subscription>,
}

impl ConsoleView {
    pub fn new(
        backend: BackendHandle,
        saved: Option<SavedConsole>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| loop {
            if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                break;
            }
            cx.background_executor().timer(RECHECK).await;
        })
        .detach();
        Self {
            backend,
            saved: saved.unwrap_or_default(),
            input: None,
            find: None,
            commands: None,
            reading: false,
            ecu: None,
            blocker: None,
            sending: false,
            asking: None,
            pick: 0,
            closed: false,
            recall: None,
            setting: false,
            scroll: ScrollHandle::new(),
            to_end: true,
            problem: None,
            side_drag: None,
            side_fold: SideFold::default(),
            frozen: false,
            typed: None,
            _subs: Vec::new(),
        }
    }

    pub fn saved_state(&self) -> SavedConsole {
        self.saved.clone()
    }

    /// Whether it can be used, and the ECU's commands once it can.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.frozen {
            return;
        }
        let read = self.backend.run(|b| async move {
            let blocker = b.console_blocker().await;
            let ecu = b.get_ecu_type().await.ok();
            (blocker, ecu)
        });
        cx.spawn(async move |this, cx| {
            let Ok((blocker, ecu)) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if blocker != this.blocker || ecu != this.ecu {
                    if blocker.is_some() {
                        // Another ECU may come: its own list then.
                        this.commands = None;
                    }
                    this.blocker = blocker;
                    this.ecu = ecu;
                    cx.notify();
                }
                if this.blocker.is_none() && this.commands.is_none() && !this.reading {
                    this.read_commands(cx);
                }
            });
        })
        .detach();
    }

    fn read_commands(&mut self, cx: &mut Context<Self>) {
        self.reading = true;
        let read = self
            .backend
            .run(|b| async move { b.console_commands().await });
        cx.spawn(async move |this, cx| {
            let result = read.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                match result {
                    Ok(list) => this.commands = Some(list),
                    Err(e) => this.problem = Some(format!("The ECU's commands weren't read: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn push(&mut self, kind: Kind, at: String, text: impl Into<String>) {
        self.saved.lines.push(Line {
            at,
            kind,
            text: text.into(),
        });
        let over = self.saved.lines.len().saturating_sub(MAX_LINES);
        self.saved.lines.drain(..over);
        self.to_end = true;
    }

    /// Enter: send the line, or ask first.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        let line = input.read(cx).value().trim().to_string();
        if line.is_empty() || self.sending || self.blocker.is_some() {
            return;
        }
        self.set_line("", window, cx);
        self.remember(&line);
        self.push(Kind::Command, now(), line.clone());
        if console_asks(&line).is_some() {
            self.asking = Some(line);
            cx.notify();
            return;
        }
        self.send(line, cx);
    }

    fn remember(&mut self, line: &str) {
        if self.saved.sent.last().map(String::as_str) != Some(line) {
            self.saved.sent.push(line.to_string());
            let over = self.saved.sent.len().saturating_sub(MAX_SENT);
            self.saved.sent.drain(..over);
        }
        self.recall = None;
    }

    fn send(&mut self, line: String, cx: &mut Context<Self>) {
        self.sending = true;
        self.asking = None;
        let sent = self
            .backend
            .run(move |b| async move { b.send_console_command(line).await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = sent.await.and_then(|r| r.map_err(String::from));
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                match result {
                    Ok(reply) if reply == NO_OUTPUT => {
                        this.push(Kind::Note, String::new(), "Done, nothing printed.")
                    }
                    Ok(reply) => {
                        for l in reply.lines() {
                            let kind = if console_reply_is_error(l) {
                                Kind::Error
                            } else {
                                Kind::Reply
                            };
                            this.push(kind, String::new(), l);
                        }
                    }
                    Err(e) => this.push(Kind::Error, String::new(), e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn answer(&mut self, send: bool, cx: &mut Context<Self>) {
        let Some(line) = self.asking.take() else {
            return;
        };
        if send {
            self.send(line, cx);
        } else {
            self.push(Kind::Note, String::new(), "Not sent.");
            cx.notify();
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.saved.lines.clear();
        self.asking = None;
        drop(
            self.backend
                .run(|b| async move { b.clear_console_history().await }),
        );
        cx.notify();
    }

    fn save_text(&mut self, cx: &mut Context<Self>) {
        let text = transcript_text(&self.saved.lines);
        let dir = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let name = format!(
            "Console {}.txt",
            chrono::Local::now().format("%Y-%m-%d %H.%M.%S")
        );
        let picked = cx.prompt_for_new_path(&dir, Some(&name));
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

    fn set_line(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            self.setting = true;
            input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
            self.setting = false;
        }
    }

    /// Put a command on the line, ready for its arguments.
    fn take_command(
        &mut self,
        c: &ConsoleCommandInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = if c.args > 0 {
            format!("{} ", c.name)
        } else {
            c.name.clone()
        };
        self.set_line(&line, window, cx);
        self.closed = true;
        if let Some(input) = &self.input {
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    /// The completions for what is typed: commands starting with it.
    fn matches(&self, cx: &App) -> Vec<ConsoleCommandInfo> {
        let (Some(input), Some(commands)) = (&self.input, &self.commands) else {
            return Vec::new();
        };
        let typed = input.read(cx).value().to_string();
        if self.closed {
            return Vec::new();
        }
        completions(commands, &typed)
    }

    /// ↑ ↓ Tab Esc on the line.
    fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let matches = self.matches(cx);
        match key {
            "tab" if !matches.is_empty() => {
                let c = matches[self.pick.min(matches.len() - 1)].clone();
                self.take_command(&c, window, cx);
            }
            "down" if !matches.is_empty() => {
                self.pick = (self.pick + 1) % matches.len();
                cx.notify();
            }
            "up" if !matches.is_empty() => {
                self.pick = (self.pick + matches.len() - 1) % matches.len();
                cx.notify();
            }
            "escape" if !matches.is_empty() => {
                self.closed = true;
                cx.notify();
            }
            "up" | "down" => {
                let n = self.saved.sent.len();
                if n == 0 {
                    return false;
                }
                let at = match (key, self.recall) {
                    ("up", None) => Some(n - 1),
                    ("up", Some(i)) => Some(i.saturating_sub(1)),
                    ("down", Some(i)) if i + 1 < n => Some(i + 1),
                    _ => None,
                };
                self.recall = at;
                let line = at.map(|i| self.saved.sent[i].clone()).unwrap_or_default();
                self.set_line(&line, window, cx);
                self.closed = true;
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command"));
        self._subs.push(
            cx.subscribe_in(
                &input,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    InputEvent::Change => {
                        if !this.setting {
                            this.pick = 0;
                            this.closed = false;
                            this.recall = None;
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ),
        );
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find a command"));
        self._subs
            .push(cx.subscribe(&find, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }));
        self.input = Some(input);
        self.find = Some(find);
    }
}

/// The time now, as the transcript shows it.
fn now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// The commands starting with the first word typed, while only one word
/// is; none once the word is a whole command and nothing else matches.
fn completions(commands: &[ConsoleCommandInfo], typed: &str) -> Vec<ConsoleCommandInfo> {
    let word = typed.trim_start();
    if word.is_empty() || word.contains(char::is_whitespace) {
        return Vec::new();
    }
    let lower = word.to_lowercase();
    let mut found: Vec<_> = commands
        .iter()
        .filter(|c| c.name.to_lowercase().starts_with(&lower))
        .cloned()
        .collect();
    found.sort_by(|a, b| a.name.len().cmp(&b.name.len()).then(a.name.cmp(&b.name)));
    if found.len() == 1 && found[0].name.eq_ignore_ascii_case(word) {
        return Vec::new();
    }
    found.truncate(MAX_MATCHES);
    found
}

/// The transcript as a text file.
fn transcript_text(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines {
        match l.kind {
            Kind::Command => out.push_str(&format!("{} > {}\n", l.at, l.text)),
            _ => out.push_str(&format!("{:8}   {}\n", "", l.text)),
        }
    }
    out
}

/// What a command does, for the completions: its words, else its arguments.
fn hint(c: &ConsoleCommandInfo) -> String {
    match (c.about, c.args) {
        (Some(about), _) => about.to_string(),
        (None, 0) => String::new(),
        (None, 1) => "1 arg".into(),
        (None, n) => format!("{n} args"),
    }
}

impl ConsoleView {
    fn heading(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let ecu = self.ecu.as_deref().unwrap_or("the ECU");
        h_flex()
            .w_full()
            .items_start()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(page_heading(
                "ECU console",
                format!(
                    "Text commands to {ecu}, beside the tuning link. A command that changes \
                     the ECU asks first."
                ),
                lt,
            )))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(8.))
                    .child(
                        button("console-clear", "Clear")
                            .icon(Icon::empty().path(icon::DELETE))
                            .disabled(self.saved.lines.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    )
                    .child(
                        button("console-save", "Save…")
                            .icon(Icon::empty().path(icon::DOWNLOAD))
                            .disabled(self.saved.lines.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.save_text(cx))),
                    )
                    .child(
                        side_toggle("console-side-toggle", self.saved.side.open).on_click(
                            cx.listener(|this, _, _, cx| {
                                crate::ui::fold_side(
                                    &mut this.saved.side,
                                    &mut this.side_fold,
                                    |v: &mut Self| &mut v.side_fold,
                                    cx,
                                )
                            }),
                        ),
                    ),
            )
    }

    fn transcript(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, l) in self.saved.lines.iter().enumerate() {
            let gap = l.kind == Kind::Command && i > 0;
            let color = match l.kind {
                Kind::Command => colors.accent,
                Kind::Reply => colors.text,
                Kind::Error => colors.warn,
                Kind::Note => colors.muted,
            };
            let text = if l.kind == Kind::Command {
                format!("› {}", l.text)
            } else {
                l.text.clone()
            };
            rows.push(
                h_flex()
                    .items_start()
                    .gap(px(14.))
                    .when(gap, |r| r.mt(px(8.)))
                    .child(
                        div()
                            .w(px(64.))
                            .flex_shrink_0()
                            .text_color(colors.faint)
                            .child(l.at.clone()),
                    )
                    .child(div().flex_1().min_w_0().text_color(color).child(text))
                    .into_any_element(),
            );
        }
        if let Some(line) = &self.asking {
            rows.push(self.ask_card(line, lt, cx).into_any_element());
        }
        if self.sending {
            rows.push(
                div()
                    .pl(px(78.))
                    .text_color(colors.faint)
                    .child("…")
                    .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .text_color(colors.muted)
                    .font_family(text::UI_FONT)
                    .child("Type a command below, or pick one from Commands. help lists them all.")
                    .into_any_element(),
            );
        }
        div()
            .id("console-transcript")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(16.))
            .py(px(14.))
            .font_family(text::NUM_FONT)
            .text_size(lt.text(text::ROW))
            .line_height(relative(1.7))
            .child(v_flex().children(rows))
    }

    fn ask_card(&self, line: &str, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let asks = console_asks(line);
        let name = line.split_whitespace().next().unwrap_or(line).to_string();
        let (what, detail) = asks.map_or(("", ""), |a| (a.what, a.detail));
        h_flex()
            .mt(px(10.))
            .ml(px(78.))
            .mb(px(6.))
            .max_w(px(640.))
            .items_start()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(colors.warn)
            .bg(colors.warn_tint)
            .font_family(text::UI_FONT)
            .text_size(lt.text(text::CONTROL))
            .line_height(relative(1.5))
            .child(
                div().pt(px(2.)).child(
                    Icon::empty()
                        .path(icon::WARNING)
                        .size(px(15.))
                        .text_color(colors.warn),
                ),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{name} {what}")),
                    )
                    .child(div().text_color(colors.muted).child(detail))
                    .child(
                        h_flex()
                            .mt(px(10.))
                            .gap(px(8.))
                            .child(
                                button("console-ask-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))),
                            )
                            .child(
                                Button::new("console-ask-send")
                                    .danger()
                                    .label(format!("Send {name}"))
                                    .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx))),
                            ),
                    ),
            )
    }

    fn input_row(&self, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let blocked = self.blocker.is_some();
        h_flex()
            .h(px(46.))
            .px(px(16.))
            .gap(px(10.))
            .border_t_1()
            .border_color(colors.border)
            .font_family(text::NUM_FONT)
            .child(
                div()
                    .text_color(if blocked { colors.faint } else { colors.accent })
                    .child("›"),
            )
            .children(self.input.as_ref().map(|input| {
                Input::new(input)
                    .appearance(false)
                    .disabled(blocked)
                    .flex_1()
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(text::UI_FONT)
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(if blocked {
                        "Not available now"
                    } else {
                        "↑ ↓ earlier commands · Tab completes · ↵ sends"
                    }),
            )
    }

    fn completions_pop(&self, lt: &Lt, cx: &mut Context<Self>) -> Option<AnyElement> {
        let matches = self.matches(cx);
        if matches.is_empty() || self.blocker.is_some() {
            return None;
        }
        let colors = lt.colors;
        let typed = self
            .input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let pick = self.pick.min(matches.len() - 1);
        let rows = matches.into_iter().enumerate().map(|(i, c)| {
            let on = i == pick;
            let hint = hint(&c);
            h_flex()
                .id(("console-match", i))
                .h(px(30.))
                .px(px(10.))
                .gap(px(12.))
                .rounded(px(6.))
                .when(on, |r| r.bg(colors.accent).text_color(colors.on_accent))
                .when(!on, |r| r.hover(|r| r.bg(colors.raised)))
                .child(div().font_family(text::NUM_FONT).child(c.name.clone()))
                .child(
                    div()
                        .ml_auto()
                        .text_size(lt.text(text::SMALL))
                        .text_color(if on { colors.on_accent } else { colors.faint })
                        .child(hint),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.take_command(&c, window, cx)))
        });
        Some(
            v_flex()
                .absolute()
                .left(px(12.))
                .bottom(px(52.))
                .w(px(400.))
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(colors.border_strong)
                .bg(colors.panel)
                .shadow_lg()
                .child(
                    div()
                        .px(px(10.))
                        .py(px(6.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .child(format!("Commands starting with “{typed}”")),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    fn commands_panel(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let find = self
            .find
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let caption = match (&self.commands, &self.ecu) {
            (Some(list), Some(ecu)) => format!("{}, from this {ecu}", list.len()),
            (Some(list), None) => format!("{}", list.len()),
            _ => String::new(),
        };
        let mut body: Vec<AnyElement> = Vec::new();
        match &self.commands {
            None => body.push(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(match (&self.blocker, self.reading) {
                        (Some(why), _) => why.clone(),
                        (None, true) => "Reading the ECU's commands…".into(),
                        (None, false) => "The ECU's commands haven't been read.".into(),
                    })
                    .into_any_element(),
            ),
            Some(list) => {
                let shown = |c: &&ConsoleCommandInfo| {
                    find.is_empty()
                        || c.name.to_lowercase().contains(&find)
                        || c.about.is_some_and(|a| a.to_lowercase().contains(&find))
                };
                let mut groups: Vec<(&str, &str)> = CONSOLE_GROUPS.to_vec();
                if !find.is_empty() {
                    groups.push(("Other", ""));
                }
                for (group, word) in groups {
                    let items: Vec<&ConsoleCommandInfo> = list
                        .iter()
                        .filter(|c| c.group.unwrap_or("Other") == group)
                        .filter(shown)
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    body.push(
                        h_flex()
                            .px(px(20.))
                            .pt(px(14.))
                            .pb(px(4.))
                            .gap(px(8.))
                            .text_size(lt.text(text::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.muted)
                            .child(group.to_uppercase())
                            .when(!word.is_empty(), |r| r.child(tag(word, Tone::Neutral, lt)))
                            .into_any_element(),
                    );
                    for c in items {
                        let c = c.clone();
                        let args = (c.args > 0).then(|| match c.args {
                            1 => "1 arg".to_string(),
                            n => format!("{n} args"),
                        });
                        body.push(
                            v_flex()
                                .id(SharedString::from(format!("console-cmd-{}", c.name)))
                                .mx(px(6.))
                                .px(px(14.))
                                .py(px(7.))
                                .rounded(px(6.))
                                .hover(|r| r.bg(colors.raised))
                                .child(
                                    h_flex()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .font_family(text::NUM_FONT)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(c.name.clone()),
                                        )
                                        .children(args.map(|a| {
                                            div()
                                                .ml_auto()
                                                .font_family(text::NUM_FONT)
                                                .text_size(lt.text(text::SMALL))
                                                .text_color(colors.faint)
                                                .child(a)
                                        })),
                                )
                                .children(c.about.map(|a| {
                                    div()
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(colors.muted)
                                        .child(a)
                                }))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.take_command(&c, window, cx)
                                }))
                                .into_any_element(),
                        );
                    }
                }
                let undescribed = list.iter().filter(|c| c.group.is_none()).count();
                if find.is_empty() && undescribed > 0 {
                    body.push(
                        div()
                            .px(px(20.))
                            .pt(px(12.))
                            .pb(px(10.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(format!(
                                "{undescribed} more, without a description: find them by name."
                            ))
                            .into_any_element(),
                    );
                }
                if body.is_empty() {
                    body.push(
                        div()
                            .px(px(16.))
                            .py(px(10.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child("No command matches.")
                            .into_any_element(),
                    );
                }
            }
        }
        section_box(lt)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                h_flex()
                    .min_h(px(44.))
                    .px(px(16.))
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(lt.text(text::ROW))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Commands"),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(caption),
                    ),
            )
            .children(
                self.find
                    .as_ref()
                    .filter(|_| self.commands.is_some())
                    .map(|f| div().px(px(12.)).pb(px(6.)).child(search_field(f, lt))),
            )
            .child(
                div()
                    .id("console-commands")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_size(lt.text(text::ROW))
                    .pb(px(8.))
                    .children(body),
            )
    }
}

impl Render for ConsoleView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        if let (Some(text), Some(input)) = (self.typed.take(), self.input.clone()) {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
            self.closed = false;
        }
        if self.to_end {
            self.to_end = false;
            self.scroll.scroll_to_bottom();
        }
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let mut main = v_flex()
            .size_full()
            .gap(px(14.))
            .child(self.heading(&lt, cx));
        if let Some(why) = self.blocker.clone() {
            main = main.child(note(why, &lt));
        }
        if let Some(problem) = self.problem.clone() {
            main = main.child(warn_note(problem, &lt));
        }
        let pop = self.completions_pop(&lt, cx);
        main = main.child(
            v_flex()
                .id("console-box")
                .relative()
                .flex_1()
                .min_h_0()
                .rounded(px(10.))
                .border_1()
                .border_color(colors.border)
                .bg(colors.panel)
                .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if this.key(e.keystroke.key.as_str(), window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(self.transcript(&lt, cx))
                .children(pop)
                .child(self.input_row(&lt)),
        );
        let side = self.side_fold.drawn(&self.saved.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.saved.side.width + GAP))
                .when(!self.side_fold.moving(), |c| c.max_w(relative(0.5)))
                .h_full()
                .flex_shrink_0()
                .pl(px(GAP))
                .child(
                    v_flex()
                        .size_full()
                        .gap(px(14.))
                        .child(self.commands_panel(&lt, cx))
                        .child(note(
                            "Click a command to put it on the line; ↵ sends it. The list is the \
                             ECU's own answer to help.",
                            &lt,
                        )),
                )
                .child(
                    side_edge(
                        "console-side-edge",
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
                                this.saved.side.width = SideColumn::default().width;
                                cx.notify();
                            });
                        },
                    )
                    .left(px(10.)),
                );
            self.side_fold
                .wrap("console-side-reveal", self.saved.side.width + GAP, column)
        });
        div()
            .id("console-page")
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
                            this.saved.side.width = drag.width_at(e.position.x);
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
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .items_start()
                    .px(px(24.))
                    .py(px(18.))
                    .child(div().flex_1().min_w_0().h_full().child(main))
                    .children(side),
            )
    }
}

/// A made-up session for the screenshots (`LIBRETUNE_DEBUG_OPEN=Console`):
/// FOME's real replies, and its commands.
#[cfg(debug_assertions)]
impl ConsoleView {
    pub fn debug_seed(&mut self, typed: Option<String>, cx: &mut Context<Self>) {
        self.frozen = true;
        self.typed = typed;
        use libretune_backend::console::parse_console_help;
        let mut help = String::from("46 actions available\n");
        for (name, args) in [
            ("show_sensors", 0),
            ("sensorinfo", 0),
            ("get", 1),
            ("luamemory", 0),
            ("luareset", 0),
            ("fuelpumpbench", 0),
            ("fuelpumpbench2", 3),
            ("fuelbench2", 4),
            ("mainrelaybench", 0),
            ("idlebench", 0),
            ("resetconfig", 0),
            ("stopengine", 0),
            ("help", 0),
            ("hello", 0),
            ("tsinfo", 0),
            ("caninfo", 0),
            ("chartsize", 1),
            ("debounce", 2),
            ("echo", 1),
        ] {
            help.push_str(&format!("  {name}: {args} parameters\n"));
        }
        self.commands = Some(parse_console_help(&help));
        self.ecu = Some("FOME".into());
        self.blocker = None;
        let cmd = |at: &str, t: &str| Line {
            at: at.into(),
            kind: Kind::Command,
            text: t.into(),
        };
        let say = |kind: Kind, t: &str| Line {
            at: String::new(),
            kind,
            text: t.into(),
        };
        self.saved.lines = vec![
            cmd("14:02:40", "get rpmHardLimit"),
            say(Kind::Reply, "rpmHardLimit value: 7000.00"),
            cmd("14:02:52", "get rpmLimit"),
            say(Kind::Error, "Invalid Parameter: rpmLimit"),
            cmd("14:03:30", "show_sensors"),
            say(
                Kind::Reply,
                "Sensor \"Clt\": Raw value: 2.41 Valid: true Converted value 86.20",
            ),
            say(
                Kind::Reply,
                "Sensor \"Iat\": Raw value: 2.98 Valid: true Converted value 31.00",
            ),
            say(
                Kind::Reply,
                "Sensor \"Map\": Raw value: 1.31 Valid: true Converted value 32.80",
            ),
            say(
                Kind::Reply,
                "Sensor \"Tps1\": Raw value: 0.52 Valid: true Converted value 0.40",
            ),
            say(Kind::Reply, "Sensor \"OilPressure\" is not configured."),
            cmd("14:04:05", "luamemory"),
            say(
                Kind::Reply,
                "Lua memory heap usage: 14312 / 32768 bytes = 43.7%",
            ),
            cmd("14:04:30", "resetconfig"),
        ];
        self.saved.sent = vec!["get rpmHardLimit".into(), "show_sensors".into()];
        self.asking = Some("resetconfig".into());
        self.to_end = true;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{completions, transcript_text, Kind, Line, SavedConsole};
    use libretune_backend::console::parse_console_help;

    fn commands() -> Vec<libretune_backend::console::ConsoleCommandInfo> {
        parse_console_help(
            "  fuelpumpbench: 0 parameters\n  fuelpumpbench2: 3 parameters\n  \
             fuelbench2: 4 parameters\n  get: 1 parameters\n",
        )
    }

    #[test]
    fn completion_follows_the_first_word() {
        let c = commands();
        let names = |typed: &str| {
            completions(&c, typed)
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("fuel"),
            ["fuelbench2", "fuelpumpbench", "fuelpumpbench2"]
        );
        assert_eq!(names("FUELP"), ["fuelpumpbench", "fuelpumpbench2"]);
        assert!(
            names("get").is_empty(),
            "a whole command needs no completing"
        );
        assert!(names("get rpm").is_empty(), "past the first word");
        assert!(names("").is_empty());
        assert!(names("zz").is_empty());
    }

    #[test]
    fn the_transcript_saves_as_text() {
        let lines = vec![
            Line {
                at: "14:02:40".into(),
                kind: Kind::Command,
                text: "get rpmHardLimit".into(),
            },
            Line {
                at: String::new(),
                kind: Kind::Reply,
                text: "rpmHardLimit value: 7000.00".into(),
            },
        ];
        assert_eq!(
            transcript_text(&lines),
            "14:02:40 > get rpmHardLimit\n           rpmHardLimit value: 7000.00\n"
        );
    }

    #[test]
    fn saved_console_reads_back() {
        let s = SavedConsole {
            lines: vec![Line {
                at: "09:00:00".into(),
                kind: Kind::Error,
                text: "unknown command [x]".into(),
            }],
            sent: vec!["x".into()],
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SavedConsole>(&json).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<SavedConsole>("{}").unwrap(),
            SavedConsole::default()
        );
    }
}
