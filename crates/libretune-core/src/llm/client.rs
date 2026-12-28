//! [`LlmClient`] — owns the provider and is the single entry point the agent
//! orchestrator and Tauri commands use.

use crate::llm::provider::{build_provider, Provider, ProviderConfig};
use crate::llm::redact::strip_keys;
use crate::llm::types::{ChatRequest, ChatResponse, LlmError};

/// The top-level LLM client. Construct it from user settings via
/// [`LlmClient::new`], then call [`LlmClient::chat`] per agent turn.
pub struct LlmClient {
    provider: Box<dyn Provider>,
    /// The key or token it signs in with, to keep out of error texts.
    secret: String,
}

impl LlmClient {
    /// Build a client from a [`ProviderConfig`] (typically read from settings).
    pub fn new(cfg: &ProviderConfig) -> Result<Self, LlmError> {
        Ok(Self {
            provider: build_provider(cfg)?,
            secret: cfg.api_key.clone(),
        })
    }

    /// Use an OAuth grant for a ChatGPT plan with its own Responses transport.
    pub fn chatgpt_plan(access_token: String, model: String) -> Result<Self, LlmError> {
        let secret = access_token.clone();
        Ok(Self {
            secret,
            provider: Box::new(super::providers::chatgpt::ChatGptProvider::new(
                access_token,
                model,
            )?),
        })
    }

    /// The provider name (e.g. "openai"), for logging / UI display.
    pub fn provider_name(&self) -> &str {
        self.provider.name()
    }

    /// Send a chat-completion request. An error never holds the key, however
    /// the provider or its server worded it.
    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse, LlmError> {
        self.provider
            .chat(req)
            .await
            .map_err(|e| e.map_text(|t| strip_keys(t, &self.secret)))
    }

    /// Test-only constructor that wraps an arbitrary [`Provider`] (typically
    /// a mock/recording one) instead of building one from a
    /// [`ProviderConfig`]. Lets tests elsewhere in the crate (e.g.
    /// `agent::orchestrator`) observe exactly what gets sent to the model on
    /// each round of a turn, without a live provider.
    #[cfg(test)]
    pub(crate) fn from_provider(provider: Box<dyn Provider>) -> Self {
        Self {
            provider,
            secret: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::LlmClient;
    use crate::llm::provider::ProviderConfig;
    use crate::llm::types::{ChatRequest, Message};

    const KEY: &str = "AIzaSecret-4711";

    /// Ask `provider` on a local server that answers 400 with what it was
    /// sent: the request as it arrived, and the error.
    async fn refused(provider: &str) -> (String, String) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let length: usize = head
                .lines()
                .find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("content-length:")?
                        .trim()
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            stream.read_exact(&mut vec![0; length]).unwrap();
            let reply = format!("bad request: {head}");
            write!(
                stream,
                "HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
            head
        });
        let error = ask(provider, base_url).await;
        (server.join().unwrap(), error)
    }

    async fn ask(provider: &str, base_url: String) -> String {
        let client = LlmClient::new(&ProviderConfig {
            provider: provider.into(),
            base_url,
            api_key: KEY.into(),
            model: "m".into(),
        })
        .unwrap();
        let request = ChatRequest::new(vec![Message::user("hi")]);
        client.chat(&request).await.unwrap_err().to_string()
    }

    #[tokio::test]
    async fn the_key_goes_in_a_header_and_into_no_error() {
        for provider in ["openai", "anthropic", "google"] {
            let (request, error) = refused(provider).await;
            let address = request.lines().next().unwrap();
            assert!(!address.contains(KEY), "{provider}: {address}");
            assert!(request.contains(KEY), "{provider}: sent no key");
            assert!(error.contains("[removed]"), "{provider}: {error}");
            assert!(!error.contains(KEY), "{provider}: {error}");

            // Nobody there: the error names the server, not the address.
            let error = ask(provider, "http://127.0.0.1:9/x?key=other-key".into()).await;
            assert!(error.contains("127.0.0.1"), "{provider}: {error}");
            assert!(!error.contains("key"), "{provider}: {error}");
        }
        let (request, _) = refused("google").await;
        assert!(request.contains(&format!("x-goog-api-key: {KEY}")));
    }
}
