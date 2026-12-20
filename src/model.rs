//! # Model Abstraction, Decision Parsing, and Provider Adapters
//!
//! This module implements the boundary between the deterministic harness control loop
//! and probabilistic language models.
//!
//! ### Key Pedagogical Takeaways
//! 1. **The Model is a Pure Function**: $f(\text{context}) \to \text{Decision}$. The harness passes
//!    a curated prompt string and receives a structured [`Decision`].
//! 2. **Deterministic Testing via [`FakeModel`]**: You should never require internet access,
//!    API keys, or financial expense to run unit tests or evaluate harness control logic.
//! 3. **Real-World Model Resilience via [`OpenRouterModel`]**: Real foundation models do not always
//!    emit perfect JSON. They wrap JSON in markdown blocks (` ```json ... ``` `), include
//!    conversational pleasantries, or vary schemas. Our [`parse_decision`] function normalizes
//!    these quirks without adding runtime complexity.

use crate::types::Decision;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

/// Errors that can occur during model invocation or output interpretation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    /// The model emitted text that could not be parsed into a valid [`Decision`].
    /// In an agentic loop, this is non-fatal: it is fed back to the model as an observation.
    MalformedOutput(String),
    /// A [`FakeModel`] reached the end of its scripted queue of decisions.
    ExhaustedOutputs,
    /// An HTTP or network transport failure occurred (e.g. timeout or connection drop).
    Http(String),
    /// Missing environment variable or misconfigured provider (e.g. absent API key).
    Configuration(String),
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelError::MalformedOutput(msg) => write!(f, "Malformed model output: {msg}"),
            ModelError::ExhaustedOutputs => write!(f, "No more outputs scripted in FakeModel"),
            ModelError::Http(msg) => write!(f, "HTTP error: {msg}"),
            ModelError::Configuration(msg) => write!(f, "Configuration error: {msg}"),
        }
    }
}

impl std::error::Error for ModelError {}

/// The core interface implemented by all model providers (fake, mock, or live foundation LLMs).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

pub struct Completion {
    pub decision: Decision,
    pub usage: Usage,
}

pub trait Model: Send {
    fn identity(&self) -> String { "custom-model".into() }
    fn complete_bounded(&mut self, messages: &[Message], tools: &[crate::tools::ToolSpec], _timeout: std::time::Duration) -> Result<Completion, ModelError> {
        self.complete_request(messages, tools)
    }
    fn complete_request(&mut self, messages: &[Message], _tools: &[crate::tools::ToolSpec]) -> Result<Completion, ModelError> {
        self.complete_messages(messages)
    }
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        Err(ModelError::Configuration("No child model configured".into()))
    }

    fn complete_messages(&mut self, messages: &[Message]) -> Result<Completion, ModelError> {
        let prompt = messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n");
        Ok(Completion { decision: self.complete(&prompt)?, usage: Usage::default() })
    }

    /// Completes a prompt and returns a typed [`Decision`].
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError>;
}

/// Lightweight, zero-dependency `.env` file loader.
///
/// Avoids dragging in heavy external crates while allowing users to store `OPENROUTER_API_KEY`
/// and `OPENROUTER_MODEL` in a local `.env` file that is git-ignored.
pub fn load_env() {
    let path = Path::new(".env");
    if !path.exists() {
        return;
    }

    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=') {
                let key = key.trim();
                let val = value.trim();
                let val = val
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                    .unwrap_or(val);
                if std::env::var(key).is_err() {
                    std::env::set_var(key, val);
                }
            }
        }
    }
}

/// Robust JSON decision parser that strips markdown code fences (```json ... ```),
/// extracts JSON from conversational filler, and gracefully normalizes model output schemas.
///
/// ### Three-Stage Parsing Pipeline
/// 1. **Direct Deserialization**: If the model output is already clean, valid JSON, parse immediately.
/// 2. **Outer Fence Stripping**: Uses `rfind("```")` to identify the outermost code fence,
///    ensuring that code blocks *inside* JSON strings (e.g. ````x = 1````) do not prematurely close parsing.
/// 3. **Schema Normalization**: If the model emitted a valid JSON object with slightly divergent keys
///    (such as OpenAI-style `tool_calls` arrays, or omitted `"type": "tool_call"`), normalizes them
///    into the canonical [`Decision`] enum.
pub fn parse_decision(raw: &str) -> Result<Decision, ModelError> {
    let trimmed = raw.trim();

    // Stage 1: Direct parse attempt if clean JSON
    if let Ok(d) = serde_json::from_str::<Decision>(trimmed) {
        return Ok(d);
    }

    // Stage 2: Extract from markdown code fences ```json ... ``` or ``` ... ```
    let candidate = {
        let fenced = ["```json", "```"].iter().find_map(|marker| {
            let start = trimmed.find(marker)?;
            let after = &trimmed[start + marker.len()..];
            Some(match after.rfind("```") {
                Some(end) => after[..end].trim(),
                None => after.trim(),
            })
        });
        fenced.unwrap_or_else(|| match (trimmed.find('{'), trimmed.rfind('}')) {
            (Some(first), Some(last)) if first <= last => &trimmed[first..=last],
            _ => trimmed,
        })
    };

    let candidate_err = match serde_json::from_str::<Decision>(candidate) {
        Ok(d) => return Ok(d),
        Err(e) => e,
    };

    // Stage 3: Parse as generic JSON Value and normalize common LLM schema variations
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(candidate) {
        // OpenAI-style tool_calls: [{"function": {"name": "...", "arguments": "{...}"}}]
        if let Some(calls) = val.get("tool_calls") {
            let calls = calls.as_array().filter(|calls| calls.len() == 1)
                .ok_or_else(|| ModelError::MalformedOutput("Expected exactly one native tool call".into()))?;
            let call = &calls[0];
            let call_id = call["id"].as_str().filter(|id|!id.is_empty())
                .ok_or_else(|| ModelError::MalformedOutput("Native call is missing an ID".into()))?;
            let function = call.get("function").unwrap_or(call);
            let name = function["name"].as_str().filter(|name|!name.is_empty())
                .ok_or_else(|| ModelError::MalformedOutput("Native call is missing a name".into()))?;
            let arguments = match &function["arguments"] {
                serde_json::Value::String(raw) => serde_json::from_str(raw)
                    .map_err(|e| ModelError::MalformedOutput(format!("Invalid native arguments: {e}")))?,
                value => value.clone(),
            };
            if !arguments.is_object() {
                return Err(ModelError::MalformedOutput("Native arguments must be an object".into()));
            }
            return Ok(Decision::tool_call(call_id,name,arguments));
        }

        // Implicit tool_call omitting "type": "tool_call"
        if let Some(name) = val.get("name").and_then(|v| v.as_str()) {
            if let Some(args) = val.get("arguments") {
                let call_id = val.get("call_id").and_then(|v| v.as_str()).unwrap_or("c1");
                return Ok(Decision::tool_call(call_id, name, args.clone()));
            }
        }

        // Implicit final without "type": "final"
        if let Some(text) = val.get("text").or_else(|| val.get("content")).and_then(|v| v.as_str()) {
            return Ok(Decision::final_answer(text));
        }
    }

    Err(ModelError::MalformedOutput(format!("{candidate_err} (raw text: {raw})")))
}

/// A deterministic model adapter useful for reproducible testing, evaluation, and CI.
///
/// Instead of calling a real network endpoint, `FakeModel` pops decisions from a scripted FIFO queue.
/// This allows you to verify that the harness correctly executes tools, bounds context, and
/// terminates under budgets without spending money or suffering API latency.
pub struct FakeModel {
    outputs: VecDeque<Result<String, ModelError>>,
    children: VecDeque<FakeModel>,
    delay: std::time::Duration,
}

impl FakeModel {
    /// Creates a fake model from a sequence of typed decisions.
    pub fn from_decisions(decisions: Vec<Decision>) -> Self {
        let outputs = decisions
            .into_iter()
            .map(|d| serde_json::to_string(&d).map_err(|e| ModelError::MalformedOutput(e.to_string())))
            .collect();
        Self { outputs, children: VecDeque::new(), delay: std::time::Duration::ZERO }
    }

    /// Creates a fake model from raw output strings (useful for testing syntax error recovery).
    pub fn from_raw_outputs(raw_outputs: Vec<&str>) -> Self {
        let outputs = raw_outputs
            .into_iter()
            .map(|s| Ok(s.to_string()))
            .collect();
        Self { outputs, children: VecDeque::new(), delay: std::time::Duration::ZERO }
    }
}

impl FakeModel {
    pub fn with_children(mut self, children: Vec<FakeModel>) -> Self {
        self.children = children.into();
        self
    }
    pub fn with_delay(mut self, delay: std::time::Duration) -> Self {
        self.delay = delay;
        self
    }
}

impl Model for FakeModel {
    fn identity(&self) -> String { "fake".into() }
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        self.children.pop_front().map(|m| Box::new(m) as Box<dyn Model>).ok_or(ModelError::ExhaustedOutputs)
    }
    fn complete(&mut self, _prompt: &str) -> Result<Decision, ModelError> {
        std::thread::sleep(self.delay);
        match self.outputs.pop_front() {
            Some(Ok(raw)) => parse_decision(&raw),
            Some(Err(e)) => Err(e),
            None => Err(ModelError::ExhaustedOutputs),
        }
    }
}

/// A live OpenRouter model adapter supporting DeepSeek Flash Latest and other foundation models.
///
/// Uses synchronous blocking HTTP (`ureq`) to maintain causal clarity.
pub struct OpenRouterModel {
    api_key: String,
    model: String,
    base_url: String,
}

impl OpenRouterModel {
    /// The default model configured for mini-harness: DeepSeek Flash Latest.
    pub const DEFAULT_MODEL: &'static str = "~deepseek/deepseek-flash-latest";

    /// Creates an OpenRouter adapter with explicit credentials and model identifier.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            base_url: "https://openrouter.ai/api/v1/chat/completions".to_string(),
        }
    }

    /// Automatically constructs an OpenRouter adapter reading `OPENROUTER_API_KEY` from `.env`
    /// or the environment, with an optional model override flag.
    pub fn from_env(model_override: Option<String>) -> Result<Self, ModelError> {
        load_env();

        let api_key = std::env::var("OPENROUTER_API_KEY").map_err(|_| {
            ModelError::Configuration(
                "OPENROUTER_API_KEY not found in environment or .env file. Please set OPENROUTER_API_KEY."
                    .to_string(),
            )
        })?;

        let model = model_override
            .or_else(|| std::env::var("OPENROUTER_MODEL").ok())
            .unwrap_or_else(|| Self::DEFAULT_MODEL.to_string());

        Ok(Self::new(api_key, model))
    }

    /// Returns the currently active model identifier.
    pub fn model_name(&self) -> &str {
        &self.model
    }
}

impl Model for OpenRouterModel {
    fn identity(&self) -> String { format!("openrouter:{}",self.model) }
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        Ok(Box::new(Self::new(self.api_key.clone(), self.model.clone())))
    }
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError> {
        Ok(self.complete_messages(&[Message { role: "user".into(), content: prompt.into() }])?.decision)
    }

    fn complete_messages(&mut self, messages: &[Message]) -> Result<Completion, ModelError> {
        self.complete_request(messages, &[])
    }

    fn complete_request(&mut self, messages: &[Message], tools: &[crate::tools::ToolSpec]) -> Result<Completion, ModelError> {
        self.complete_bounded(messages,tools,std::time::Duration::from_secs(90))
    }
    fn complete_bounded(&mut self, messages: &[Message], tools: &[crate::tools::ToolSpec], timeout: std::time::Duration) -> Result<Completion, ModelError> {
        let mut payload = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "temperature": 0.0,
            "max_tokens": 4096
        });

        if !tools.is_empty() {
            payload["tools"] = serde_json::json!(tools.iter().map(|tool| serde_json::json!({
                "type":"function",
                "function":{"name":tool.name,"description":tool.description,"parameters":tool.input_schema}
            })).collect::<Vec<_>>());
            payload["parallel_tool_calls"] = serde_json::json!(false);
        }
        // Use a generous 90-second timeout to accommodate reasoning models
        // (like DeepSeek Flash) that emit internal reasoning tokens before outputting JSON.
        let agent = ureq::AgentBuilder::new()
            .timeout(timeout.min(std::time::Duration::from_secs(90)).max(std::time::Duration::from_millis(1)))
            .build();

        let response = agent
            .post(&self.base_url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .set("HTTP-Referer", "https://github.com/mini-harness")
            .set("X-Title", "Mini-Harness")
            .send_json(payload)
            .map_err(|e| ModelError::Http(e.to_string()))?;

        use std::io::Read;
        let mut bytes = Vec::new();
        response.into_reader().take(1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|e|ModelError::Http(e.to_string()))?;
        if bytes.len() > 1024 * 1024 { return Err(ModelError::MalformedOutput("Provider response exceeds one MiB".into())); }
        let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| ModelError::Http(e.to_string()))?;

        if let Some(err) = body.get("error") {
            return Err(ModelError::Http(format!("OpenRouter API error: {err}")));
        }

        let message = &body["choices"][0]["message"];
        let decision = if message["tool_calls"].is_array() {
            if message["tool_calls"].as_array().map_or(0, Vec::len) != 1 {
                return Err(ModelError::MalformedOutput("Expected exactly one tool call".into()));
            }
            parse_decision(&message.to_string())?
        } else {
            let content = message["content"].as_str().ok_or_else(|| ModelError::MalformedOutput("Missing message content".into()))?;
            parse_decision(content).or_else(|error| {
                if !tools.is_empty() && !content.trim_start().starts_with(['{','`']) {
                    Ok(Decision::final_answer(content))
                } else { Err(error) }
            })?
        };
        Ok(Completion {
            decision,
            usage: Usage {
                input_tokens: body["usage"]["prompt_tokens"].as_u64(),
                output_tokens: body["usage"]["completion_tokens"].as_u64(),
            },
        })
    }
}

impl<T: Model + ?Sized> Model for Box<T> {
    fn identity(&self) -> String { (**self).identity() }
    fn complete_bounded(&mut self, messages: &[Message], tools: &[crate::tools::ToolSpec], timeout: std::time::Duration) -> Result<Completion, ModelError> {
        (**self).complete_bounded(messages,tools,timeout)
    }
    fn complete_request(&mut self, messages: &[Message], tools: &[crate::tools::ToolSpec]) -> Result<Completion, ModelError> {
        (**self).complete_request(messages,tools)
    }
    fn child(&mut self, task: &str) -> Result<Box<dyn Model>, ModelError> { (**self).child(task) }

    fn complete_messages(&mut self, messages: &[Message]) -> Result<Completion, ModelError> {
        (**self).complete_messages(messages)
    }

    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError> {
        (**self).complete(prompt)
    }
}
