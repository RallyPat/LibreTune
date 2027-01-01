//! The assistant's setup as Settings shows it: seven provider choices over
//! the saved `ai_provider` / `ai_base_url` pair, and what each one needs
//! before the assistant can work.
//!
//! Ollama, LM Studio and "other OpenAI-compatible" all speak the OpenAI
//! protocol; only the address tells them apart.

use serde::Serialize;

use crate::events::Event;
use crate::settings::Settings;
use crate::{Backend, BackendResult};

/// Where Ollama listens by default.
pub const OLLAMA_URL: &str = "http://localhost:11434/v1";
/// Where LM Studio listens by default.
pub const LM_STUDIO_URL: &str = "http://localhost:1234/v1";

/// A provider row in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AiChoice {
    ChatGpt,
    Anthropic,
    OpenAi,
    Google,
    Ollama,
    LmStudio,
    Compatible,
}

impl AiChoice {
    pub const ALL: [AiChoice; 7] = [
        AiChoice::ChatGpt,
        AiChoice::Anthropic,
        AiChoice::OpenAi,
        AiChoice::Google,
        AiChoice::Ollama,
        AiChoice::LmStudio,
        AiChoice::Compatible,
    ];

    /// The choice the saved settings make.
    pub fn of(provider: &str, base_url: &str) -> Self {
        let base = base_url.trim().trim_end_matches('/');
        match provider {
            "chatgpt" => AiChoice::ChatGpt,
            "anthropic" => AiChoice::Anthropic,
            "google" => AiChoice::Google,
            _ if base.is_empty() => AiChoice::OpenAi,
            _ if base == OLLAMA_URL => AiChoice::Ollama,
            _ if base == LM_STUDIO_URL => AiChoice::LmStudio,
            _ => AiChoice::Compatible,
        }
    }

    /// The `ai_provider` value it saves.
    pub fn provider(self) -> &'static str {
        match self {
            AiChoice::ChatGpt => "chatgpt",
            AiChoice::Anthropic => "anthropic",
            AiChoice::Google => "google",
            AiChoice::OpenAi | AiChoice::Ollama | AiChoice::LmStudio | AiChoice::Compatible => {
                "openai"
            }
        }
    }

    /// The address it saves: the provider's own (empty), a local app's, or
    /// `None` for one the user types.
    pub fn base_url(self) -> Option<&'static str> {
        match self {
            AiChoice::Ollama => Some(OLLAMA_URL),
            AiChoice::LmStudio => Some(LM_STUDIO_URL),
            AiChoice::Compatible => None,
            _ => Some(""),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            AiChoice::ChatGpt => "ChatGPT plan",
            AiChoice::Anthropic => "Anthropic",
            AiChoice::OpenAi => "OpenAI",
            AiChoice::Google => "Google",
            AiChoice::Ollama => "Ollama",
            AiChoice::LmStudio => "LM Studio",
            AiChoice::Compatible => "Other, OpenAI-compatible",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            AiChoice::ChatGpt => "Your ChatGPT subscription, signed in through the browser.",
            AiChoice::Anthropic => "Claude, with your API key.",
            AiChoice::OpenAi => "GPT models, with your API key.",
            AiChoice::Google => "Gemini, with your API key.",
            AiChoice::Ollama | AiChoice::LmStudio => {
                "A model on this computer. Your tune never leaves it."
            }
            AiChoice::Compatible => "OpenRouter or your own server: its address, key and model.",
        }
    }

    /// Whether it runs on this computer.
    pub fn local(self) -> bool {
        matches!(self, AiChoice::Ollama | AiChoice::LmStudio)
    }

    /// Whether it needs an API key (an OpenAI-compatible server may not).
    pub fn needs_key(self) -> bool {
        matches!(
            self,
            AiChoice::Anthropic | AiChoice::OpenAi | AiChoice::Google
        )
    }

    /// Whether it takes a key at all.
    pub fn takes_key(self) -> bool {
        self.needs_key() || self == AiChoice::Compatible
    }

    /// The model it starts with, when one is a safe guess.
    pub fn default_model(self) -> &'static str {
        match self {
            AiChoice::Anthropic => "claude-sonnet-5-5",
            _ => "",
        }
    }

    /// An example model name, for an empty model field.
    pub fn model_example(self) -> &'static str {
        match self {
            AiChoice::ChatGpt => "",
            AiChoice::Anthropic => "claude-sonnet-5-5",
            AiChoice::OpenAi => "gpt-4o",
            AiChoice::Google => "gemini-flash-latest",
            AiChoice::Ollama => "llama3.1",
            AiChoice::LmStudio => "the model loaded in LM Studio",
            AiChoice::Compatible => "the server's model name",
        }
    }
}

/// What the assistant may do: `ai_capability_tier`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AiTier {
    Read,
    Tune,
    Config,
}

impl AiTier {
    pub const ALL: [AiTier; 3] = [AiTier::Read, AiTier::Tune, AiTier::Config];

    pub fn of(saved: &str) -> Self {
        match saved {
            "tune" => AiTier::Tune,
            "config" => AiTier::Config,
            _ => AiTier::Read,
        }
    }

    pub fn saved(self) -> &'static str {
        match self {
            AiTier::Read => "read",
            AiTier::Tune => "tune",
            AiTier::Config => "config",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            AiTier::Read => "Read only",
            AiTier::Tune => "Propose tune changes",
            AiTier::Config => "Propose configuration changes",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            AiTier::Read => "Answers questions about the tune and logs.",
            AiTier::Tune => "Also proposes table and setting changes.",
            AiTier::Config => "Also pins, sensors and outputs.",
        }
    }

    /// The panel's header tag.
    pub fn tag(self) -> &'static str {
        match self {
            AiTier::Read => "Reads only",
            AiTier::Tune => "Tunes",
            AiTier::Config => "Configures",
        }
    }
}

/// The assistant's setup, for Settings and the panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiSetup {
    pub choice: AiChoice,
    pub enabled: bool,
    pub risk_acknowledged: bool,
    pub base_url: String,
    /// The model for the chosen provider (the ChatGPT plan keeps its own).
    pub model: String,
    /// The saved key's last four characters, if there is one.
    pub key_end: Option<String>,
    /// The key is in the settings file, readable by anyone who can read the
    /// file: this computer has no keychain that would take it.
    pub key_in_file: bool,
    pub tier: AiTier,
    /// What's still missing before it can answer, if anything.
    pub missing: Option<&'static str>,
}

impl AiSetup {
    /// The setup the saved settings describe. `chatgpt_signed_in` only
    /// matters for the ChatGPT plan.
    pub fn of(s: &Settings, chatgpt_signed_in: bool) -> Self {
        let choice = AiChoice::of(&s.ai_provider, &s.ai_base_url);
        let model = if choice == AiChoice::ChatGpt {
            s.ai_chatgpt_model.clone()
        } else {
            s.ai_model.clone()
        };
        let key = s.ai_api_key.trim();
        let key_end = (!key.is_empty()).then(|| {
            let n = key.chars().count();
            key.chars().skip(n.saturating_sub(4)).collect()
        });
        let missing = if choice == AiChoice::ChatGpt && !chatgpt_signed_in {
            Some("Sign in to ChatGPT")
        } else if choice.needs_key() && key_end.is_none() {
            Some("Add an API key")
        } else if choice == AiChoice::Compatible && s.ai_base_url.trim().is_empty() {
            Some("Add the server's address")
        } else if model.trim().is_empty() {
            Some("Choose a model")
        } else if !s.ai_risk_acknowledged {
            Some("Accept the risk")
        } else if !s.ai_assistant_enabled {
            Some("Turn the assistant on")
        } else {
            None
        };
        AiSetup {
            choice,
            enabled: s.ai_assistant_enabled,
            risk_acknowledged: s.ai_risk_acknowledged,
            base_url: s.ai_base_url.clone(),
            model,
            key_end,
            key_in_file: !key.is_empty() && !crate::keychain::holds(&s.ai_api_key),
            tier: AiTier::of(&s.ai_capability_tier),
            missing,
        }
    }
}

/// Switch to `choice`: its provider and address, a fresh model, and the
/// risk to accept again (a different provider is a different place the
/// tune goes).
pub fn choose(s: &mut Settings, choice: AiChoice) {
    if AiChoice::of(&s.ai_provider, &s.ai_base_url) == choice {
        return;
    }
    s.ai_provider = choice.provider().to_string();
    match choice.base_url() {
        Some(url) => s.ai_base_url = url.to_string(),
        // Keep a typed address; drop a preset's, which is someone else's.
        None => {
            let base = s.ai_base_url.trim().trim_end_matches('/');
            if base == OLLAMA_URL || base == LM_STUDIO_URL {
                s.ai_base_url.clear();
            }
        }
    }
    if choice != AiChoice::ChatGpt {
        s.ai_model = choice.default_model().to_string();
    }
    s.ai_risk_acknowledged = false;
    s.ai_assistant_enabled = false;
}

impl Backend {
    /// The assistant's setup as saved.
    pub async fn ai_setup(&self) -> BackendResult<AiSetup> {
        let s = self.load_settings();
        let signed_in = s.ai_provider == "chatgpt" && crate::chatgpt::connected(self);
        Ok(AiSetup::of(&s, signed_in))
    }

    /// Pick a provider row.
    pub async fn ai_choose(&self, choice: AiChoice) -> BackendResult<AiSetup> {
        self.with_settings(|s| choose(s, choice));
        self.host
            .emit(Event::SettingsChanged("ai_provider".to_string()));
        self.ai_setup().await
    }
}

#[cfg(test)]
mod tests {
    use super::{choose, AiChoice, AiSetup, AiTier, LM_STUDIO_URL, OLLAMA_URL};
    use crate::settings::Settings;

    fn settings() -> Settings {
        serde_json::from_str("{}").expect("defaults")
    }

    #[test]
    fn the_saved_pair_reads_back_as_the_row_that_wrote_it() {
        for choice in AiChoice::ALL {
            let mut s = settings();
            s.ai_provider = "anthropic".into();
            choose(&mut s, choice);
            if choice == AiChoice::Compatible {
                s.ai_base_url = "https://openrouter.ai/api/v1".into();
            }
            assert_eq!(AiChoice::of(&s.ai_provider, &s.ai_base_url), choice);
        }
        assert_eq!(
            AiChoice::of("openai", &format!("{OLLAMA_URL}/")),
            AiChoice::Ollama
        );
    }

    #[test]
    fn another_provider_asks_for_the_risk_again_and_a_new_model() {
        let mut s = settings();
        s.ai_provider = "openai".into();
        s.ai_model = "gpt-4o".into();
        s.ai_risk_acknowledged = true;
        s.ai_assistant_enabled = true;
        choose(&mut s, AiChoice::Anthropic);
        assert!(!s.ai_risk_acknowledged && !s.ai_assistant_enabled);
        assert_eq!(s.ai_model, "claude-sonnet-5-5");

        // Picking the same row again changes nothing.
        s.ai_risk_acknowledged = true;
        choose(&mut s, AiChoice::Anthropic);
        assert!(s.ai_risk_acknowledged);
    }

    #[test]
    fn a_typed_address_survives_but_a_local_apps_does_not() {
        let mut s = settings();
        choose(&mut s, AiChoice::LmStudio);
        assert_eq!(s.ai_base_url, LM_STUDIO_URL);
        choose(&mut s, AiChoice::Compatible);
        assert_eq!(s.ai_base_url, "");

        s.ai_base_url = "https://example.test/v1".into();
        s.ai_provider = "openai".into();
        assert_eq!(
            AiChoice::of(&s.ai_provider, &s.ai_base_url),
            AiChoice::Compatible
        );
        choose(&mut s, AiChoice::Compatible);
        assert_eq!(s.ai_base_url, "https://example.test/v1");
    }

    #[test]
    fn the_setup_says_what_is_missing_first() {
        let mut s = settings();
        choose(&mut s, AiChoice::Anthropic);
        assert_eq!(AiSetup::of(&s, false).missing, Some("Add an API key"));
        s.ai_api_key = "sk-ant-abcdef4f2a".into();
        let setup = AiSetup::of(&s, false);
        assert_eq!(setup.key_end.as_deref(), Some("4f2a"));
        assert_eq!(setup.missing, Some("Accept the risk"));
        s.ai_risk_acknowledged = true;
        assert_eq!(
            AiSetup::of(&s, false).missing,
            Some("Turn the assistant on")
        );
        s.ai_assistant_enabled = true;
        assert_eq!(AiSetup::of(&s, false).missing, None);

        choose(&mut s, AiChoice::ChatGpt);
        assert_eq!(AiSetup::of(&s, false).missing, Some("Sign in to ChatGPT"));

        choose(&mut s, AiChoice::Ollama);
        assert_eq!(AiSetup::of(&s, false).missing, Some("Choose a model"));
    }

    #[test]
    fn an_unknown_tier_reads_as_read_only() {
        assert_eq!(AiTier::of("config"), AiTier::Config);
        assert_eq!(AiTier::of("everything"), AiTier::Read);
        for t in AiTier::ALL {
            assert_eq!(AiTier::of(t.saved()), t);
        }
    }
}
