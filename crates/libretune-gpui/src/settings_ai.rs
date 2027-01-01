//! Settings › AI Assistant, after the canvas's `SettingsAi.dc.html`: turning
//! the assistant on (after accepting the risk), the provider as one row
//! each (the chosen one opens to its key, address and model), what it may
//! do, and the local MCP server other AI apps can read the tune through, and
//! propose a Lua script when the assistant may configure.
//!
//! The rules (what each provider saves, what's still missing) are the
//! backend's `ai_setup`; this file draws them and saves what's typed.

use std::time::Duration;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::ai_setup::{AiChoice, AiSetup, AiTier};
use libretune_backend::chatgpt::{ChatGptStatus, PlanModel};
use libretune_backend::mcp::control::McpStatus;
use libretune_backend::mcp::tune::{DraftAction, DraftView};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::settings_model::Setting;
use crate::theme::text;
use crate::ui::{
    button, choice_row, divided, icon_path_button, menu_row, section_box, select_button, switch,
    tag, text_field, tool_button, warn_note, Tone,
};

/// A setting's control, and anything shown below its row.
type Control = (AnyElement, Option<AnyElement>);

/// How long typing rests before the model or address is saved.
const SAVE_AFTER: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Key,
    Model,
    BaseUrl,
    Port,
}

pub struct AiSettings {
    backend: BackendHandle,
    setup: Option<AiSetup>,
    mcp: Option<McpStatus>,
    draft: DraftView,
    draft_error: Option<String>,
    token: Option<String>,
    token_shown: bool,
    chatgpt: Option<ChatGptStatus>,
    /// The ChatGPT plan's models, once asked (or why they couldn't be).
    plan_models: Option<Result<Vec<PlanModel>, String>>,
    key: Entity<InputState>,
    model: Entity<InputState>,
    base_url: Entity<InputState>,
    port: Entity<InputState>,
    focused: Option<Field>,
    /// "Change…" was pressed: the key field shows in place of the saved key.
    changing_key: bool,
    /// Waiting for the browser sign-in to ChatGPT.
    signing_in: bool,
    problem: Option<String>,
    /// Saved values to put into the fields when next drawn.
    to_fill: Option<(AiSetup, u16)>,
    _save: Option<Task<()>>,
}

impl AiSettings {
    pub fn new(backend: BackendHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Paste your API key")
        });
        let model = cx.new(|cx| InputState::new(window, cx));
        let base_url =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://openrouter.ai/api/v1"));
        let port = cx.new(|cx| InputState::new(window, cx));
        for (input, field) in [
            (&key, Field::Key),
            (&model, Field::Model),
            (&base_url, Field::BaseUrl),
            (&port, Field::Port),
        ] {
            cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Focus => this.focused = Some(field),
                    InputEvent::Blur => {
                        if this.focused == Some(field) {
                            this.focused = None;
                        }
                    }
                    InputEvent::Change => match field {
                        Field::Model => this.save_text_soon("ai_model", field, cx),
                        Field::BaseUrl => this.save_text_soon("ai_base_url", field, cx),
                        Field::Key | Field::Port => {}
                    },
                    InputEvent::PressEnter { .. } => match field {
                        Field::Key => this.save_key(cx),
                        Field::Port => this.apply_port(cx),
                        Field::Model | Field::BaseUrl => {}
                    },
                }
                cx.notify();
            })
            .detach();
        }
        let mut this = Self {
            backend,
            setup: None,
            mcp: None,
            draft: DraftView::default(),
            draft_error: None,
            token: None,
            token_shown: false,
            chatgpt: None,
            plan_models: None,
            key,
            model,
            base_url,
            port,
            focused: None,
            changing_key: false,
            signing_in: false,
            problem: None,
            to_fill: None,
            _save: None,
        };
        this.load(true, cx);
        this
    }

    /// Read the setup, the MCP server's state and ChatGPT's accounts.
    /// `fill` puts the saved model, address and port into their fields.
    fn load(&mut self, fill: bool, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move {
            let setup = b.ai_setup().await?;
            let chatgpt = b.chatgpt_status().await.ok();
            let port = b.load_settings().mcp_port;
            Ok::<_, libretune_backend::BackendError>((setup, b.mcp_status(), chatgpt, port))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok((setup, mcp, chatgpt, port))) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if fill {
                    // Fields are set with the window, when next drawn.
                    this.to_fill = Some((setup.clone(), port));
                }
                let plan = setup.choice == AiChoice::ChatGpt;
                let signed_in = chatgpt
                    .as_ref()
                    .is_some_and(|c| c.accounts.iter().any(|a| a.connected));
                this.setup = Some(setup);
                if mcp.running && this.allows_draft_edits() {
                    this.draft_action(DraftAction::Refresh, cx);
                } else {
                    this.draft = DraftView::default();
                }
                this.mcp = Some(mcp);
                this.chatgpt = chatgpt;
                if plan && signed_in && this.plan_models.is_none() {
                    this.load_plan_models(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Put the saved model, address and port into their fields, once read.
    /// Settings calls this before drawing the page.
    pub fn fill_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((setup, port)) = self.to_fill.take() {
            self.fill(&setup, port, window, cx);
        }
    }

    fn fill(&mut self, setup: &AiSetup, port: u16, window: &mut Window, cx: &mut Context<Self>) {
        let example = setup.choice.model_example();
        self.model.update(cx, |m, cx| {
            m.set_value(setup.model.clone(), window, cx);
            m.set_placeholder(format!("e.g. {example}"), window, cx);
        });
        self.base_url
            .update(cx, |m, cx| m.set_value(setup.base_url.clone(), window, cx));
        self.port
            .update(cx, |m, cx| m.set_value(port.to_string(), window, cx));
    }

    fn load_plan_models(&mut self, cx: &mut Context<Self>) {
        self.plan_models = Some(Ok(Vec::new()));
        let read = self
            .backend
            .run(|b| async move { b.chatgpt_models().await });
        cx.spawn(async move |this, cx| {
            let models = match read.await {
                Ok(Ok(m)) => Ok(m),
                Ok(Err(e)) => Err(String::from(e)),
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.plan_models = Some(models);
                cx.notify();
            });
        })
        .detach();
    }

    /// Save one setting, then read the setup again (a new key or provider
    /// asks for the risk again).
    fn set(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        let save = self
            .backend
            .run(move |b| async move { b.update_setting(key.into(), value).await });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                this.problem = match result {
                    Ok(Ok(())) => None,
                    Ok(Err(e)) => Some(String::from(e)),
                    Err(e) => Some(e),
                };
                this.load(false, cx);
            });
        })
        .detach();
    }

    /// Save the model or address once typing rests.
    fn save_text_soon(&mut self, key: &'static str, field: Field, cx: &mut Context<Self>) {
        if self.focused != Some(field) {
            return; // filled in, not typed
        }
        let input = match field {
            Field::Model => self.model.clone(),
            _ => self.base_url.clone(),
        };
        self._save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                let value = input.read(cx).value().trim().to_string();
                this.set(key, value, cx);
            });
        }));
    }

    fn save_key(&mut self, cx: &mut Context<Self>) {
        let value = self.key.read(cx).value().trim().to_string();
        if value.is_empty() {
            return;
        }
        self.changing_key = false;
        self.set("ai_api_key", value, cx);
    }

    fn choose(&mut self, choice: AiChoice, cx: &mut Context<Self>) {
        if self.setup.as_ref().is_some_and(|s| s.choice == choice) {
            return;
        }
        let pick = self
            .backend
            .run(move |b| async move { b.ai_choose(choice).await });
        cx.spawn(async move |this, cx| {
            let _ = pick.await;
            let _ = this.update(cx, |this, cx| {
                this.changing_key = false;
                this.plan_models = None;
                this.load(true, cx);
            });
        })
        .detach();
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        self.signing_in = true;
        self.problem = None;
        cx.notify();
        let sign_in = self
            .backend
            .run(|b| async move { b.chatgpt_sign_in(None).await });
        cx.spawn(async move |this, cx| {
            let result = sign_in.await;
            let _ = this.update(cx, |this, cx| {
                this.signing_in = false;
                if let Ok(Err(e)) = result {
                    this.problem = Some(String::from(e));
                }
                this.plan_models = None;
                this.load(false, cx);
            });
        })
        .detach();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        let out = self
            .backend
            .run(|b| async move { b.chatgpt_sign_out().await });
        cx.spawn(async move |this, cx| {
            let _ = out.await;
            let _ = this.update(cx, |this, cx| {
                this.plan_models = None;
                this.load(false, cx);
            });
        })
        .detach();
    }

    fn set_mcp(&mut self, on: bool, cx: &mut Context<Self>) {
        let set = self
            .backend
            .run(move |b| async move { b.mcp_set_enabled(on).await });
        self.after_mcp(set, cx);
    }

    fn apply_port(&mut self, cx: &mut Context<Self>) {
        let typed = self.port.read(cx).value().trim().to_string();
        let Ok(port) = typed.parse::<u16>() else {
            self.problem = Some(format!("“{typed}” isn't a port: use one from 1024 up."));
            cx.notify();
            return;
        };
        let set = self
            .backend
            .run(move |b| async move { b.mcp_set_port(port).await });
        self.after_mcp(set, cx);
    }

    fn after_mcp(
        &mut self,
        set: impl std::future::Future<
                Output = Result<libretune_backend::BackendResult<McpStatus>, String>,
            > + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = set.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(status)) => {
                        this.mcp = Some(status);
                        this.problem = None;
                    }
                    Ok(Err(e)) => this.problem = Some(String::from(e)),
                    Err(e) => this.problem = Some(e),
                }
                this.load(true, cx);
            });
        })
        .detach();
    }

    /// The token, read once it's needed (shown or copied).
    fn with_token(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &str, &mut Context<Self>) + 'static,
    ) {
        if let Some(token) = self.token.clone() {
            then(self, &token, cx);
            return;
        }
        let read = self.backend.run(|b| async move { b.mcp_get_token() });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(token)) = read.await {
                let _ = this.update(cx, |this, cx| {
                    this.token = Some(token.clone());
                    then(this, &token, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn new_token(&mut self, cx: &mut Context<Self>) {
        let make = self
            .backend
            .run(|b| async move { b.mcp_regenerate_token().await });
        cx.spawn(async move |this, cx| {
            let result = make.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(token)) => {
                        this.token = Some(token);
                        this.draft_action(DraftAction::Refresh, cx);
                    }
                    Ok(Err(e)) => this.problem = Some(String::from(e)),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn port_now(&self) -> u16 {
        match self.mcp {
            Some(McpStatus {
                running: true,
                port,
            }) => port,
            _ => 8765,
        }
    }

    /// The `claude mcp add` line, with the token only while it's shown.
    fn command(&self) -> String {
        let token = match (&self.token, self.token_shown) {
            (Some(t), true) => t.as_str(),
            _ => "<TOKEN>",
        };
        mcp_command(self.port_now(), token)
    }

    pub fn control(&mut self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let Some(setup) = self.setup.clone() else {
            return (div().into_any_element(), None);
        };
        match setting {
            Setting::AiUse => self.use_control(&setup, lt, cx),
            Setting::AiRisk => self.risk_control(&setup, lt, cx),
            Setting::AiProvider => self.provider_control(&setup, lt, cx),
            Setting::AiTier => self.tier_control(&setup, lt, cx),
            Setting::McpOn | Setting::McpPort | Setting::McpToken | Setting::McpCommand => {
                self.mcp_control(setting, lt, cx)
            }
            _ => unreachable!("{setting:?} is not an AI assistant setting"),
        }
    }

    fn use_control(&mut self, setup: &AiSetup, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let me = cx.entity().downgrade();
        let blocked = !setup.risk_acknowledged;
        let missing = setup
            .missing
            .filter(|m| *m != "Turn the assistant on" && *m != "Accept the risk");
        let said = match (setup.enabled, missing) {
            (true, None) => "Ready".to_string(),
            (true, Some(m)) => format!("{m} first"),
            (false, _) if blocked => "Accept the risk first".to_string(),
            (false, _) => "Off".to_string(),
        };
        (
            h_flex()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(lt.text(text::CONTROL))
                        .text_color(if setup.enabled && missing.is_some() {
                            lt.colors.warn
                        } else {
                            lt.colors.muted
                        })
                        .child(said),
                )
                .child(switch(
                    "ai-use",
                    setup.enabled,
                    blocked,
                    lt,
                    move |on, _, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.set("ai_assistant_enabled", on.to_string(), cx)
                        });
                    },
                ))
                .into_any_element(),
            self.problem
                .clone()
                .map(|p| warn_note(p, lt).into_any_element()),
        )
    }

    fn risk_control(&mut self, setup: &AiSetup, _lt: &Lt, cx: &mut Context<Self>) -> Control {
        (
            Checkbox::new("ai-risk")
                .checked(setup.risk_acknowledged)
                .label("I check each change before I apply it")
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if !checked {
                        // Taking it back turns the assistant off too.
                        this.set("ai_assistant_enabled", "false".into(), cx);
                    }
                    this.set("ai_risk_acknowledged", checked.to_string(), cx);
                }))
                .into_any_element(),
            None,
        )
    }

    fn provider_control(&mut self, setup: &AiSetup, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, choice) in AiChoice::ALL.into_iter().enumerate() {
            let on = choice == setup.choice;
            let row = choice_row(("ai-provider", i), on, choice.title(), choice.hint(), lt)
                .when(on, |r| r.bg(lt.colors.accent_tint))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(choice, cx)));
            let mut block = v_flex().child(row);
            if on {
                block = block.child(self.provider_body(setup, lt, cx));
            }
            rows.push(divided(i, block, lt).into_any_element());
        }
        let status = match setup.missing {
            Some(m) if m != "Turn the assistant on" && m != "Accept the risk" => (m, true),
            _ => ("Set up", false),
        };
        (
            div()
                .text_size(lt.text(text::CONTROL))
                .text_color(if status.1 {
                    lt.colors.warn
                } else {
                    lt.colors.muted
                })
                .child(status.0)
                .into_any_element(),
            Some(
                v_flex()
                    .gap(px(8.))
                    .child(section_box(lt).children(rows))
                    .child(
                        div()
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.muted)
                            .child(
                                "Keys are kept in the system keychain, never in the project or the settings file.",
                            ),
                    )
                    .into_any_element(),
            ),
        )
    }

    /// The chosen provider's fields: sign-in or key, address, model.
    fn provider_body(&mut self, setup: &AiSetup, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let colors = lt.colors;
        let label = |s: &'static str| {
            div()
                .w(px(110.))
                .flex_shrink_0()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .child(s)
        };
        let line = |name: &'static str, control: AnyElement| {
            h_flex()
                .w_full()
                .gap(px(12.))
                .child(label(name))
                .child(div().flex_1().min_w_0().child(control))
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        if setup.choice == AiChoice::ChatGpt {
            let account = self.chatgpt.as_ref().and_then(|c| {
                c.accounts
                    .iter()
                    .find(|a| a.connected && c.active.as_deref() == Some(a.id.as_str()))
                    .or_else(|| c.accounts.iter().find(|a| a.connected))
                    .map(|a| a.label.clone())
            });
            let control = match account {
                Some(who) => h_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(lt.text(text::CONTROL))
                            .child(format!("Signed in: {who}")),
                    )
                    .child(
                        button("chatgpt-sign-out", "Sign Out")
                            .on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))),
                    )
                    .into_any_element(),
                None => h_flex()
                    .gap(px(10.))
                    .child(
                        tool_button(
                            "chatgpt-sign-in",
                            icon::KEY,
                            if self.signing_in {
                                "Waiting for the Browser…"
                            } else {
                                "Sign In with ChatGPT…"
                            },
                        )
                        .disabled(self.signing_in)
                        .on_click(cx.listener(|this, _, _, cx| this.sign_in(cx))),
                    )
                    .into_any_element(),
            };
            lines.push(line("Account", control).into_any_element());
            let models = self.plan_models.clone();
            let now = if setup.model.is_empty() {
                "Choose a model".to_string()
            } else {
                setup.model.clone()
            };
            let picker = match models {
                Some(Ok(list)) if !list.is_empty() => {
                    let (me, lt2) = (cx.entity().downgrade(), lt.clone());
                    select_button("chatgpt-model", now)
                        .dropdown_menu(move |popup, _, _| {
                            list.iter().fold(popup, |popup, m| {
                                let (me, slug) = (me.clone(), m.slug.clone());
                                popup.item(menu_row(m.display_name.clone(), &lt2).on_click(
                                    move |_, _, cx| {
                                        let _ = me.update(cx, |this, cx| {
                                            this.set("ai_chatgpt_model", slug.clone(), cx)
                                        });
                                    },
                                ))
                            })
                        })
                        .into_any_element()
                }
                Some(Err(e)) => div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.warn)
                    .child(e)
                    .into_any_element(),
                Some(Ok(_)) => div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("Reading your plan's models…")
                    .into_any_element(),
                None => div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child("Sign in to see your plan's models.")
                    .into_any_element(),
            };
            lines.push(line("Model", picker).into_any_element());
        } else {
            if setup.choice == AiChoice::Compatible {
                let focused = self.focused == Some(Field::BaseUrl);
                lines.push(
                    line(
                        "Address",
                        text_field(&self.base_url, focused, lt).into_any_element(),
                    )
                    .into_any_element(),
                );
            } else if setup.choice.local() {
                lines.push(
                    line(
                        "Address",
                        div()
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(setup.base_url.clone())
                            .into_any_element(),
                    )
                    .into_any_element(),
                );
            }
            if setup.choice.takes_key() {
                let key = match (&setup.key_end, self.changing_key) {
                    (Some(end), false) => h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child(format!("•••••••• {end}")),
                        )
                        .child(button("ai-key-change", "Change…").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.changing_key = true;
                                this.key.update(cx, |k, cx| {
                                    k.set_value("", window, cx);
                                    k.focus(window, cx);
                                });
                                cx.notify();
                            },
                        )))
                        .child(button("ai-key-remove", "Remove").on_click(
                            cx.listener(|this, _, _, cx| this.set("ai_api_key", String::new(), cx)),
                        ))
                        .into_any_element(),
                    _ => {
                        let focused = self.focused == Some(Field::Key);
                        h_flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(text_field(&self.key, focused, lt)))
                            .child(
                                button("ai-key-save", "Save")
                                    .on_click(cx.listener(|this, _, _, cx| this.save_key(cx))),
                            )
                            .when(setup.key_end.is_some(), |r| {
                                r.child(button("ai-key-cancel", "Cancel").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.changing_key = false;
                                        cx.notify();
                                    },
                                )))
                            })
                            .into_any_element()
                    }
                };
                lines.push(line("API key", key).into_any_element());
            }
            let focused = self.focused == Some(Field::Model);
            lines.push(
                line(
                    "Model",
                    text_field(&self.model, focused, lt).into_any_element(),
                )
                .into_any_element(),
            );
        }
        v_flex()
            .w_full()
            .gap(px(10.))
            .pl(px(42.))
            .pr(px(16.))
            .pb(px(14.))
            .pt(px(2.))
            .bg(colors.accent_tint)
            .children(lines)
            .into_any_element()
    }

    fn tier_control(&mut self, setup: &AiSetup, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let rows = AiTier::ALL.into_iter().enumerate().map(|(i, tier)| {
            divided(
                i,
                choice_row(
                    ("ai-tier", i),
                    tier == setup.tier,
                    tier.title(),
                    tier.hint(),
                    lt,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set("ai_capability_tier", tier.saved().into(), cx)
                })),
                lt,
            )
        });
        (
            div().into_any_element(),
            Some(section_box(lt).children(rows).into_any_element()),
        )
    }

    fn allows_draft_edits(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| s.tier != AiTier::Read)
    }

    fn draft_action(&mut self, action: DraftAction, cx: &mut Context<Self>) {
        let revision = self.draft.revision.clone();
        let work = self
            .backend
            .run(move |b| async move { b.mcp_draft_action(action, revision).await });
        cx.spawn(async move |this, cx| {
            let result = work.await.and_then(|v| v);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(view) => {
                        this.draft = view;
                        this.draft_error = None;
                    }
                    Err(e) => this.draft_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn draft_controls(&self, lt: &Lt, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let pending = !self.draft.changes.is_empty();
        v_flex()
            .gap(px(8.))
            .text_size(lt.text(text::CONTROL))
            .child(h_flex().gap(px(8.))
                .child(tool_button("mcp-refresh", icon::REFRESH, "Refresh draft")
                    .on_click(cx.listener(|this, _, _, cx| this.draft_action(DraftAction::Refresh, cx))))
                .child(self.draft.status.clone()))
            .children(self.draft_error.clone().map(|message| warn_note(message, lt)))
            .when(!self.draft.revision.is_empty(), |panel| panel
                .child(h_flex().gap(px(8.))
                    .child(switch("mcp-direct", self.draft.direct, pending, lt, move |on, _, cx| {
                        let action = if on { DraftAction::EnableDirect } else { DraftAction::ReviewOnly };
                        let _ = me.update(cx, |this, cx| this.draft_action(action, cx));
                    }))
                    .child("Allow edits without review on this offline copy"))
                .child(div().text_color(lt.colors.muted)
                    .child("Export before changing the active tune, stopping MCP or renewing the token. These reset the copy."))
                .children(self.draft.changes.iter().cloned().map(|line| div().font_family(text::NUM_FONT).child(line)))
                .when(pending, |p| p.child(h_flex().gap(px(8.))
                    .child(tool_button("mcp-accept", icon::CHECK, "Accept in copy")
                        .on_click(cx.listener(|this, _, _, cx| this.draft_action(DraftAction::Approve, cx))))
                    .child(button("mcp-reject", "Reject")
                        .on_click(cx.listener(|this, _, _, cx| this.draft_action(DraftAction::Reject, cx))))))
                .when(self.draft.dirty && !pending, |p| p.child(h_flex().gap(px(8.))
                    .child(tool_button("mcp-export", icon::DOWNLOAD, "Save new MSQ")
                        .on_click(cx.listener(|this, _, _, cx| this.draft_action(DraftAction::Export, cx))))
                    .child(tool_button("mcp-discard", icon::DELETE, "Discard copy")
                        .on_click(cx.listener(|this, _, _, cx| this.draft_action(DraftAction::Discard, cx)))))))
            .into_any_element()
    }

    fn mcp_control(&mut self, setting: Setting, lt: &Lt, cx: &mut Context<Self>) -> Control {
        let colors = lt.colors;
        let running = self.mcp.as_ref().is_some_and(|m| m.running);
        match setting {
            Setting::McpOn => {
                let me = cx.entity().downgrade();
                (
                    h_flex()
                        .gap(px(10.))
                        .when(running, |r| r.child(tag("Running", Tone::Accent, lt)))
                        .child(switch("mcp-on", running, false, lt, move |on, _, cx| {
                            let _ = me.update(cx, |this, cx| this.set_mcp(on, cx));
                        }))
                        .into_any_element(),
                    (running && self.allows_draft_edits()).then(|| self.draft_controls(lt, cx)),
                )
            }
            Setting::McpPort => {
                let focused = self.focused == Some(Field::Port);
                (
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child("127.0.0.1 :"),
                        )
                        .child(div().w(px(90.)).child(text_field(&self.port, focused, lt)))
                        .child(
                            button("mcp-port-apply", "Apply")
                                .on_click(cx.listener(|this, _, _, cx| this.apply_port(cx))),
                        )
                        .into_any_element(),
                    None,
                )
            }
            Setting::McpToken => {
                let shown = self.token_shown;
                let face = match (&self.token, shown) {
                    (Some(t), true) => t.clone(),
                    _ => "••••••••••••••••".to_string(),
                };
                (
                    h_flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .max_w(px(220.))
                                .truncate()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::CONTROL))
                                .text_color(colors.muted)
                                .child(face),
                        )
                        .child(
                            icon_path_button(
                                "mcp-token-show",
                                if shown { icon::HIDE } else { icon::SHOW },
                                if shown { "Hide" } else { "Show" },
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.with_token(cx, move |this, _, cx| {
                                        this.token_shown = !shown;
                                        cx.notify();
                                    });
                                },
                            )),
                        )
                        .child(
                            icon_path_button("mcp-token-copy", icon::COPY, "Copy the token")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.with_token(cx, |_, token, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            token.to_string(),
                                        ))
                                    });
                                })),
                        )
                        .child(
                            tool_button("mcp-token-new", icon::REFRESH, "New Token")
                                .tooltip("Makes a new token; apps using the old one stop working")
                                .on_click(cx.listener(|this, _, _, cx| this.new_token(cx))),
                        )
                        .into_any_element(),
                    None,
                )
            }
            Setting::McpCommand => {
                let command = self.command();
                (
                    icon_path_button(
                        "mcp-command-copy",
                        icon::COPY,
                        "Copy the command, with the token",
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        let port = this.port_now();
                        this.with_token(cx, move |_, token, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(mcp_command(
                                port, token,
                            )))
                        });
                    }))
                    .into_any_element(),
                    Some(
                        div()
                            .w_full()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .bg(colors.raised)
                            .font_family(text::NUM_FONT)
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .line_height(relative(1.5))
                            .child(command)
                            .into_any_element(),
                    ),
                )
            }
            _ => unreachable!(),
        }
    }
}

/// The line that adds LibreTune to Claude Code.
fn mcp_command(port: u16, token: &str) -> String {
    format!(
        "claude mcp add --transport http libretune http://127.0.0.1:{port}/mcp --header \"Authorization: Bearer {token}\""
    )
}

#[cfg(test)]
mod tests {
    use super::mcp_command;

    #[test]
    fn the_claude_code_line_names_the_port_and_token() {
        assert_eq!(
            mcp_command(9000, "<TOKEN>"),
            "claude mcp add --transport http libretune http://127.0.0.1:9000/mcp --header \"Authorization: Bearer <TOKEN>\""
        );
    }
}
