//! Google Gemini API provider.
//!
//! Speaks `POST /v1beta/models/{model}:generateContent`. The API key goes in
//! the `x-goog-api-key` header, not in the address (`?key=...`), which ends up
//! in error texts. Tool calls come back as `functionCall` parts.

use crate::llm::provider::Provider;
use crate::llm::types::{ChatRequest, ChatResponse, FinishReason, LlmError, MessageRole, ToolCall};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub struct GoogleProvider {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
}

impl GoogleProvider {
    pub fn new(client: reqwest::Client, base_url: String, api_key: String, model: String) -> Self {
        let base_url = if base_url.is_empty() {
            "https://generativelanguage.googleapis.com".to_string()
        } else {
            base_url.trim_end_matches('/').to_string()
        };
        Self {
            client,
            base_url,
            api_key,
            model,
        }
    }

    fn endpoint(&self) -> String {
        format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url, self.model
        )
    }
}

#[async_trait]
impl Provider for GoogleProvider {
    fn name(&self) -> &str {
        "google"
    }

    async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse, LlmError> {
        let resp = self
            .client
            .post(self.endpoint())
            .header("x-goog-api-key", &self.api_key)
            .json(&GeminiRequest::new(req))
            .send()
            .await
            .map_err(LlmError::from)?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(map_status_error(status, text));
        }

        let parsed: GeminiResponse = resp.json().await.map_err(LlmError::from)?;
        Ok(parsed.into_generic())
    }
}

impl GeminiRequest {
    fn new(req: &ChatRequest) -> Self {
        // System instructions go in a separate `systemInstruction` field.
        let mut system_instruction: Option<GeminiContent> = None;
        let mut contents: Vec<GeminiContent> = Vec::new();
        let mut sys_parts: Vec<GeminiPart> = Vec::new();
        for m in &req.messages {
            match m.role {
                MessageRole::System => {
                    sys_parts.push(GeminiPart::text(&m.content));
                }
                MessageRole::User => contents.push(GeminiContent {
                    role: "user".into(),
                    parts: vec![GeminiPart::text(&m.content)],
                }),
                MessageRole::Assistant => {
                    let mut parts: Vec<GeminiPart> = Vec::new();
                    if !m.content.is_empty() {
                        parts.push(GeminiPart::text(&m.content));
                    }
                    for tc in &m.tool_calls {
                        let args: serde_json::Value =
                            serde_json::from_str(&tc.arguments).unwrap_or_default();
                        parts.push(GeminiPart {
                            function_call: Some(GeminiFunctionCall {
                                id: tc.id.clone(),
                                name: tc.name.clone(),
                                args,
                            }),
                            thought_signature: tc.signature.clone(),
                            ..Default::default()
                        });
                    }
                    contents.push(GeminiContent {
                        role: "model".into(),
                        parts,
                    });
                }
                MessageRole::Tool => {
                    let answer = GeminiPart {
                        function_response: Some(GeminiFunctionResponse {
                            id: m.tool_call_id.clone().unwrap_or_default(),
                            name: m.tool_name.clone().unwrap_or_default(),
                            response: serde_json::json!({ "result": m.content }),
                        }),
                        ..Default::default()
                    };
                    // The answers to one turn's calls belong in one message.
                    match contents.last_mut() {
                        Some(last) if last.parts.iter().any(|p| p.function_response.is_some()) => {
                            last.parts.push(answer)
                        }
                        _ => contents.push(GeminiContent {
                            role: "user".into(),
                            parts: vec![answer],
                        }),
                    }
                }
            }
        }
        if !sys_parts.is_empty() {
            system_instruction = Some(GeminiContent {
                role: "user".into(),
                parts: sys_parts,
            });
        }

        let function_declarations: Vec<_> = req
            .tools
            .iter()
            .map(|t| GeminiFunctionDeclaration {
                name: t.name.clone(),
                description: t.description.clone(),
                parameters_json_schema: t.parameters.clone(),
            })
            .collect();

        GeminiRequest {
            contents,
            system_instruction,
            tools: (!function_declarations.is_empty()).then(|| {
                vec![GeminiTool {
                    function_declarations,
                }]
            }),
            generation_config: Some(GeminiGenerationConfig {
                temperature: req.temperature,
                max_output_tokens: req.max_tokens,
            }),
        }
    }
}

fn map_status_error(status: reqwest::StatusCode, body: String) -> LlmError {
    match status {
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
            LlmError::Auth(format!("HTTP {status}: {body}"))
        }
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            LlmError::RateLimit(format!("HTTP {status}: {body}"))
        }
        _ => LlmError::ApiError(format!("HTTP {status}: {body}")),
    }
}

// ---------------------------------------------------------------------------
// Wire types
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<GeminiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<GeminiTool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    generation_config: Option<GeminiGenerationConfig>,
}

#[derive(Serialize)]
struct GeminiContent {
    role: String,
    parts: Vec<GeminiPart>,
}

/// One part of a message: a text, a call or an answer to one. Which of them
/// it is shows only in the field that is there.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiPart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    function_call: Option<GeminiFunctionCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    function_response: Option<GeminiFunctionResponse>,
    /// Has to come back with the call it was on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thought_signature: Option<String>,
    /// The text is the model thinking, not its answer.
    #[serde(default, skip_serializing)]
    thought: bool,
}

impl GeminiPart {
    fn text(text: &str) -> Self {
        GeminiPart {
            text: Some(text.into()),
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
struct GeminiFunctionCall {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    /// Left out by the model when there are none.
    #[serde(default = "no_args")]
    args: serde_json::Value,
}

fn no_args() -> serde_json::Value {
    serde_json::json!({})
}

#[derive(Serialize, Deserialize)]
struct GeminiFunctionResponse {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    response: serde_json::Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiTool {
    function_declarations: Vec<GeminiFunctionDeclaration>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiFunctionDeclaration {
    name: String,
    description: String,
    parameters_json_schema: serde_json::Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiGenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(default)]
    usage_metadata: Option<GeminiUsageMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiCandidate {
    #[serde(default)]
    content: Option<GeminiCandidateContent>,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiCandidateContent {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiUsageMetadata {
    #[serde(default)]
    prompt_token_count: u32,
    #[serde(default)]
    candidates_token_count: u32,
    #[serde(default)]
    total_token_count: u32,
}

impl GeminiResponse {
    fn into_generic(self) -> ChatResponse {
        let cand = self.candidates.into_iter().next();
        let (mut content, mut tool_calls) = (String::new(), Vec::new());
        let mut finish_reason_str = String::new();
        if let Some(c) = cand {
            finish_reason_str = c.finish_reason.unwrap_or_default();
            if let Some(cc) = c.content {
                for part in cc.parts {
                    if let Some(text) = part.text.filter(|_| !part.thought) {
                        content.push_str(&text);
                    }
                    if let Some(call) = part.function_call {
                        tool_calls.push(ToolCall {
                            id: call.id,
                            name: call.name,
                            arguments: call.args.to_string(),
                            signature: part.thought_signature,
                        });
                    }
                }
            }
        }
        let finish_reason = match finish_reason_str.to_uppercase().as_str() {
            "STOP" => FinishReason::Stop,
            "MAX_TOKENS" => FinishReason::Length,
            "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" => {
                FinishReason::ContentFilter
            }
            _ => FinishReason::Other(finish_reason_str.clone()),
        };
        ChatResponse {
            content,
            tool_calls,
            finish_reason,
            usage: self.usage_metadata.map(|u| crate::llm::types::Usage {
                prompt_tokens: u.prompt_token_count,
                completion_tokens: u.candidates_token_count,
                total_tokens: u.total_token_count,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GeminiRequest, GeminiResponse, GoogleProvider};
    use crate::llm::types::{ChatRequest, Message, ToolDef};
    use serde_json::json;

    #[test]
    fn endpoint_built() {
        let p = GoogleProvider::new(
            reqwest::Client::new(),
            "".into(),
            "k".into(),
            "gemini-flash-latest".into(),
        );
        assert_eq!(
            p.endpoint(),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-flash-latest:generateContent"
        );
    }

    /// A question, two calls in one turn, and their answers. Google refuses
    /// a request with a field it doesn't know.
    #[test]
    fn a_turn_with_calls_goes_out_as_google_describes_it() {
        let reply: GeminiResponse = serde_json::from_value(json!({
            "candidates": [{
                "content": { "role": "model", "parts": [
                    { "text": "Let me see.", "thought": true },
                    { "text": "Sure." },
                    { "functionCall": { "id": "a1", "name": "list_tables" },
                      "thoughtSignature": "c2ln" },
                    { "functionCall": { "name": "read_table", "args": { "table_name": "ve" } } }
                ]},
                "finishReason": "STOP"
            }],
            "usageMetadata": {
                "promptTokenCount": 40, "candidatesTokenCount": 20, "totalTokenCount": 60
            }
        }))
        .unwrap();
        let reply = reply.into_generic();
        assert_eq!(reply.content, "Sure.");
        assert_eq!(reply.usage.as_ref().unwrap().total_tokens, 60);
        assert_eq!(reply.tool_calls.len(), 2);
        assert_eq!(reply.tool_calls[1].arguments, r#"{"table_name":"ve"}"#);

        let answers = [
            Message::tool(&reply.tool_calls[0], "[]"),
            Message::tool(&reply.tool_calls[1], "1 2"),
        ];
        let request = ChatRequest {
            messages: vec![
                Message::system("Be brief."),
                Message::user("Which tables?"),
                Message {
                    tool_calls: reply.tool_calls,
                    ..Message::assistant(reply.content)
                },
            ]
            .into_iter()
            .chain(answers)
            .collect(),
            tools: vec![ToolDef {
                name: "list_tables".into(),
                description: "Lists them.".into(),
                parameters: json!({ "type": "object", "properties": {} }),
            }],
            temperature: None,
            max_tokens: Some(100),
        };
        assert_eq!(
            serde_json::to_value(GeminiRequest::new(&request)).unwrap(),
            json!({
                "systemInstruction": { "role": "user", "parts": [{ "text": "Be brief." }] },
                "contents": [
                    { "role": "user", "parts": [{ "text": "Which tables?" }] },
                    { "role": "model", "parts": [
                        { "text": "Sure." },
                        { "functionCall": { "id": "a1", "name": "list_tables", "args": {} },
                          "thoughtSignature": "c2ln" },
                        { "functionCall": { "name": "read_table", "args": { "table_name": "ve" } } }
                    ]},
                    { "role": "user", "parts": [
                        { "functionResponse": {
                            "id": "a1", "name": "list_tables", "response": { "result": "[]" } } },
                        { "functionResponse": {
                            "name": "read_table", "response": { "result": "1 2" } } }
                    ]}
                ],
                "tools": [{ "functionDeclarations": [{
                    "name": "list_tables",
                    "description": "Lists them.",
                    "parametersJsonSchema": { "type": "object", "properties": {} }
                }]}],
                "generationConfig": { "maxOutputTokens": 100 }
            })
        );
    }
}
