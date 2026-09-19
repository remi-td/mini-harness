use crate::types::Decision;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    MalformedOutput(String),
    ExhaustedOutputs,
    Http(String),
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

pub trait Model {
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError>;
}

/// Helper to load environment variables from a local `.env` file if not already set.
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
                let mut val = value.trim();
                if (val.starts_with('"') && val.ends_with('"'))
                    || (val.starts_with('\'') && val.ends_with('\''))
                {
                    val = &val[1..val.len() - 1];
                }
                if std::env::var(key).is_err() {
                    std::env::set_var(key, val);
                }
            }
        }
    }
}

/// Robust JSON decision parser that strips markdown code fences (```json ... ```)
/// and leading/trailing conversational filler from real LLMs.
pub fn parse_decision(raw: &str) -> Result<Decision, ModelError> {
    let trimmed = raw.trim();

    // 1. Check for markdown code fence ```json ... ```
    let candidate = if let Some(start_idx) = trimmed.find("```json") {
        let content_after = &trimmed[start_idx + 7..];
        if let Some(end_idx) = content_after.find("```") {
            content_after[..end_idx].trim()
        } else {
            content_after.trim()
        }
    } else if let Some(start_idx) = trimmed.find("```") {
        let content_after = &trimmed[start_idx + 3..];
        if let Some(end_idx) = content_after.find("```") {
            content_after[..end_idx].trim()
        } else {
            content_after.trim()
        }
    } else if let (Some(first_brace), Some(last_brace)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if first_brace <= last_brace {
            &trimmed[first_brace..=last_brace]
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    serde_json::from_str::<Decision>(candidate)
        .map_err(|e| ModelError::MalformedOutput(format!("{e} (raw text: {raw})")))
}

/// A deterministic model adapter useful for reproducible testing, evaluation, and CI.
pub struct FakeModel {
    outputs: VecDeque<Result<String, ModelError>>,
}

impl FakeModel {
    pub fn from_decisions(decisions: Vec<Decision>) -> Self {
        let outputs = decisions
            .into_iter()
            .map(|d| serde_json::to_string(&d).map_err(|e| ModelError::MalformedOutput(e.to_string())))
            .collect();
        Self { outputs }
    }

    pub fn from_raw_outputs(raw_outputs: Vec<&str>) -> Self {
        let outputs = raw_outputs
            .into_iter()
            .map(|s| Ok(s.to_string()))
            .collect();
        Self { outputs }
    }
}

impl Model for FakeModel {
    fn complete(&mut self, _prompt: &str) -> Result<Decision, ModelError> {
        match self.outputs.pop_front() {
            Some(Ok(raw)) => parse_decision(&raw),
            Some(Err(e)) => Err(e),
            None => Err(ModelError::ExhaustedOutputs),
        }
    }
}

/// A live OpenRouter model adapter supporting DeepSeek Flash Latest and other foundation models.
pub struct OpenRouterModel {
    api_key: String,
    model: String,
    base_url: String,
}

impl OpenRouterModel {
    pub const DEFAULT_MODEL: &'static str = "~deepseek/deepseek-flash-latest";

    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            base_url: "https://openrouter.ai/api/v1/chat/completions".to_string(),
        }
    }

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

    pub fn model_name(&self) -> &str {
        &self.model
    }
}

impl Model for OpenRouterModel {
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError> {
        let payload = serde_json::json!({
            "model": self.model,
            "messages": [
                {
                    "role": "user",
                    "content": prompt
                }
            ],
            "temperature": 0.0
        });

        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(90))
            .build();

        let response = agent
            .post(&self.base_url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .set("HTTP-Referer", "https://github.com/mini-harness")
            .set("X-Title", "Mini-Harness")
            .send_json(payload)
            .map_err(|e| ModelError::Http(e.to_string()))?;

        let body: serde_json::Value = response
            .into_json()
            .map_err(|e| ModelError::Http(e.to_string()))?;

        if let Some(err) = body.get("error") {
            return Err(ModelError::Http(format!("OpenRouter API error: {err}")));
        }

        let content = body["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| {
                ModelError::MalformedOutput(format!(
                    "Missing message content in OpenRouter response: {body}"
                ))
            })?;

        parse_decision(content)
    }
}

impl<T: Model + ?Sized> Model for Box<T> {
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError> {
        (**self).complete(prompt)
    }
}
