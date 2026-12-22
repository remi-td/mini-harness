//! Both adapters receive the same role-separated messages. A response can
//! carry billable usage even if its proposed action fails to decode.
use crate::{tools::ToolSpec, types::Decision};
use serde_json::{json, Value};
use std::{collections::VecDeque, fs, time::Duration};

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
    ContextLimit(String),
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelError::MalformedOutput(msg) => write!(f, "Malformed model output: {msg}"),
            ModelError::ExhaustedOutputs => write!(f, "No more outputs scripted in FakeModel"),
            ModelError::Http(msg) => write!(f, "HTTP error: {msg}"),
            ModelError::ContextLimit(msg) => write!(f, "Provider context limit: {msg}"),
            ModelError::Configuration(msg) => write!(f, "Configuration error: {msg}"),
        }
    }
}

impl std::error::Error for ModelError {}

/// Provider message. A tool response carries the ID of its assistant call.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_details: Option<Value>,
}
impl Message {
    pub fn text(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            reasoning_details: None,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub reasoning_details: Option<Value>,
    pub cost_usd: Option<f64>,
    pub generation_id: Option<String>,
    pub provider: Option<String>,
}

pub struct Completion {
    pub decision: Result<Decision, ModelError>,
    pub usage: Usage,
}

pub trait Model: Send {
    fn configure_resources(&mut self, _limits: &crate::resources::ResourceLimits) {}
    /// Conservative request size estimate (serialized bytes plus output allowance).
    fn request_tokens(&self, messages: &[Message], tools: &[ToolSpec]) -> u64 {
        serde_json::to_vec(&(messages, tools)).map_or(u64::MAX, |v| v.len() as u64 + 4096 + 1024)
    }

    fn identity(&self) -> String;
    fn complete(
        &mut self,
        messages: &[Message],
        tools: &[ToolSpec],
        timeout: Duration,
    ) -> Result<Completion, ModelError>;
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        Err(ModelError::Configuration("No child model configured".into()))
    }
}

// Read only provider settings. Never export arbitrary .env entries to children.
fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().or_else(|| {
        fs::read_to_string(".env").ok()?.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == name).then(|| value.trim().trim_matches(['\'', '"']).to_owned())
        })
    })
}

fn decode_native_call(message: &Value) -> Result<Decision, ModelError> {
    let calls = &message["tool_calls"];
    let calls = calls.as_array().filter(|calls| calls.len() == 1).ok_or_else(|| {
        ModelError::MalformedOutput("Expected exactly one native tool call".into())
    })?;
    let call = &calls[0];
    let call_id = call["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| ModelError::MalformedOutput("Native call is missing an ID".into()))?;
    let function = call.get("function").unwrap_or(call);
    let name = function["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ModelError::MalformedOutput("Native call is missing a name".into()))?;
    let arguments = match &function["arguments"] {
        Value::String(raw) => serde_json::from_str(raw)
            .map_err(|e| ModelError::MalformedOutput(format!("Invalid native arguments: {e}")))?,
        value => value.clone(),
    };
    if !arguments.is_object() {
        return Err(ModelError::MalformedOutput("Native arguments must be an object".into()));
    }
    Ok(Decision::tool_call(call_id, name, arguments))
}

/// Decode a whole object first, including any code fences inside its strings.
/// Accept wrapped JSON and the two historical untagged forms as input only.
pub fn parse_decision(raw: &str) -> Result<Decision, ModelError> {
    let invalid = |e: serde_json::Error| ModelError::MalformedOutput(e.to_string());
    let mut value: Value = serde_json::from_str(raw).or_else(|err| {
        let start = raw.find('{').ok_or_else(|| invalid(err))?;
        let end = raw
            .rfind('}')
            .filter(|end| *end > start)
            .ok_or_else(|| ModelError::MalformedOutput("Incomplete object".into()))?;
        serde_json::from_str(&raw[start..=end]).map_err(invalid)
    })?;
    if value.get("tool_calls").is_some() {
        return decode_native_call(&value);
    }
    if let Some(obj) = value.as_object_mut().filter(|o| !o.contains_key("type")) {
        if obj.contains_key("name") {
            obj.insert("type".into(), json!("tool_call"));
            obj.entry("call_id").or_insert(json!("c1"));
        } else {
            obj.insert("type".into(), json!("final"));
            if let Some(content) = obj.remove("content") {
                obj.entry("text").or_insert(content);
            }
        }
    }
    let decision = serde_json::from_value(value).map_err(invalid)?;
    match &decision {
        Decision::ToolCall { call_id, name, arguments }
            if call_id.is_empty() || name.is_empty() || !arguments.is_object() =>
        {
            Err(ModelError::MalformedOutput("Invalid tool call".into()))
        }
        _ => Ok(decision),
    }
}

/// A script is a queue of decisions, not a second controller.
#[derive(Default)]
pub struct FakeModel {
    outputs: VecDeque<Result<Decision, ModelError>>,
    children: VecDeque<FakeModel>,
    delay: Duration,
}

impl FakeModel {
    pub fn from_decisions(decisions: Vec<Decision>) -> Self {
        Self { outputs: decisions.into_iter().map(Ok).collect(), ..Self::default() }
    }

    pub fn from_raw_outputs(outputs: Vec<&str>) -> Self {
        Self { outputs: outputs.into_iter().map(parse_decision).collect(), ..Self::default() }
    }

    pub fn with_children(mut self, children: Vec<FakeModel>) -> Self {
        self.children = children.into();
        self
    }
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

impl Model for FakeModel {
    fn identity(&self) -> String {
        "fake".into()
    }
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        self.children
            .pop_front()
            .map(|m| Box::new(m) as Box<dyn Model>)
            .ok_or(ModelError::ExhaustedOutputs)
    }
    fn complete(
        &mut self,
        _: &[Message],
        _: &[ToolSpec],
        timeout: Duration,
    ) -> Result<Completion, ModelError> {
        std::thread::sleep(self.delay.min(timeout));
        Ok(Completion {
            decision: self.outputs.pop_front().ok_or(ModelError::ExhaustedOutputs)?,
            usage: Usage {
                input_tokens: Some(0),
                output_tokens: Some(0),
                cached_tokens: Some(0),
                cost_usd: Some(0.0),
                provider: Some("scripted".into()),
                ..Default::default()
            },
        })
    }
}

/// A live OpenRouter model adapter supporting DeepSeek Flash Latest and other foundation models.
///
/// Uses synchronous blocking HTTP (`ureq`) to maintain causal clarity.
pub struct OpenRouterModel {
    api_key: String,
    model: String,
    agent: ureq::Agent,
    resource_limits: crate::resources::ResourceLimits,
}

impl OpenRouterModel {
    /// The default model configured for mini-harness: DeepSeek Flash Latest.
    pub const DEFAULT_MODEL: &'static str = "~deepseek/deepseek-flash-latest";

    /// Creates an OpenRouter adapter with explicit credentials and model identifier.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            agent: ureq::AgentBuilder::new().redirects(0).build(),
            resource_limits: Default::default(),
        }
    }

    /// Automatically constructs an OpenRouter adapter reading `OPENROUTER_API_KEY` from `.env`
    /// or the environment, with an optional model override flag.
    pub fn from_env(model_override: Option<String>) -> Result<Self, ModelError> {
        let api_key = setting("OPENROUTER_API_KEY").ok_or_else(|| {
            ModelError::Configuration(
                "OPENROUTER_API_KEY not found in environment or .env file. Please set OPENROUTER_API_KEY."
                    .to_string(),
            )
        })?;

        let model = model_override
            .or_else(|| setting("OPENROUTER_MODEL"))
            .unwrap_or_else(|| Self::DEFAULT_MODEL.to_string());

        Ok(Self::new(api_key, model))
    }

    /// Returns the currently active model identifier.
    pub fn model_name(&self) -> &str {
        &self.model
    }
}

/// A conservative shared ledger used only when an operator selects the paid pilot.
/// Every request reserves 2.5 cents, including failed or unresolved calls.
fn pilot_ledger(path: &std::path::Path, event: Value, reserve: bool) -> Result<(), ModelError> {
    use std::io::{Read, Write};
    let mut file = fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)
        .map_err(|e| ModelError::Configuration(e.to_string()))?;
    file.lock().map_err(|e| ModelError::Configuration(e.to_string()))?;
    let mut entries = String::new();
    file.read_to_string(&mut entries).map_err(|e| ModelError::Configuration(e.to_string()))?;
    let mut requests = 0;
    let mut settled = 0;
    let mut spent = 0.0;
    for line in entries.lines() {
        let value: Value =
            serde_json::from_str(line).map_err(|e| ModelError::Configuration(e.to_string()))?;
        if value["kind"] == "reservation" {
            requests += 1;
        }
        if value["kind"] == "response" {
            if let Some(cost) =
                value["usage"]["cost"].as_f64().filter(|cost| cost.is_finite() && *cost >= 0.0)
            {
                settled += 1;
                spent += cost;
            }
        }
    }
    if settled > requests {
        return Err(ModelError::Configuration("Pilot ledger has unmatched response".into()));
    }
    // Unknown costs remain reserved. Completed costs replace their reservations.
    // Keep $0.20 of the approved $1 as margin, with an additional request cap.
    if reserve && (requests >= 120 || spent + (requests - settled + 1) as f64 * 0.025 > 0.800000001)
    {
        return Err(ModelError::Configuration(
            "Paid pilot reached its conservative request cap".into(),
        ));
    }
    writeln!(file, "{event}")
        .and_then(|_| file.sync_data())
        .map_err(|e| ModelError::Configuration(e.to_string()))
}

impl Model for OpenRouterModel {
    fn configure_resources(&mut self, limits: &crate::resources::ResourceLimits) {
        self.resource_limits = limits.clone();
    }
    fn identity(&self) -> String {
        format!("openrouter:{}", self.model)
    }
    fn child(&mut self, _task: &str) -> Result<Box<dyn Model>, ModelError> {
        Ok(Box::new(Self::new(self.api_key.clone(), self.model.clone())))
    }
    fn complete(
        &mut self,
        messages: &[Message],
        tools: &[ToolSpec],
        timeout: Duration,
    ) -> Result<Completion, ModelError> {
        let mut payload = json!({
            "model": self.model,
            "messages": messages,
            "temperature": 0.0,
            "max_tokens": 4096,
            "usage": {"include":true}
        });

        if !tools.is_empty() {
            payload["tools"] = json!(tools.iter().map(|tool| json!({
                "type":"function",
                "function":{"name":tool.name,"description":tool.description,"parameters":tool.input_schema}
            })).collect::<Vec<_>>());
            payload["parallel_tool_calls"] = json!(false);
        }
        if self.resource_limits.max_cost_usd.is_some() {
            // Reuse the pilot's provider price control. Allocate the reservation
            // against the configured context allowance and maximum completion.
            let reserve = self.resource_limits.reserve_usd;
            let prompt = reserve * 0.75 * 1_000_000.0
                / self
                    .resource_limits
                    .context_tokens
                    .unwrap_or_else(|| self.request_tokens(messages, tools))
                    .max(1) as f64;
            let completion = reserve * 0.25 * 1_000_000.0 / 4096.0;
            payload["provider"] = json!({"allow_fallbacks":false,
                "max_price":{"prompt":prompt,"completion":completion,"request":0},
                "require_parameters":true});
        }
        let ledger = std::env::var_os("MINI_HARNESS_PILOT_LEDGER").map(std::path::PathBuf::from);
        if ledger.is_some() {
            if self.model != "deepseek/deepseek-v4.1-flash" {
                return Err(ModelError::Configuration(
                    "Paid pilot requires the price-checked deepseek/deepseek-v4.1-flash model"
                        .into(),
                ));
            }
            payload["max_tokens"] = json!(2048);
            // Preserve the stricter ordinary allocation if both ceilings apply.
            let prompt =
                payload["provider"]["max_price"]["prompt"].as_f64().unwrap_or(0.2).min(0.2);
            let completion =
                payload["provider"]["max_price"]["completion"].as_f64().unwrap_or(0.6).min(0.6);
            payload["provider"] = json!({"allow_fallbacks":false,"max_price":{"prompt":prompt,"completion":completion,"request":0},"require_parameters":true});
        }
        let bytes =
            serde_json::to_vec(&payload).map_err(|e| ModelError::Configuration(e.to_string()))?;
        if ledger.is_some() && bytes.len() > 32 * 1024 {
            return Err(ModelError::ContextLimit("legacy pilot request exceeds 32 KiB".into()));
        }
        if let Some(path) = &ledger {
            pilot_ledger(
                path,
                json!({"kind":"reservation","reserved_usd":0.025,"model":self.model}),
                true,
            )?;
        }
        let response = self
            .agent
            .post("https://openrouter.ai/api/v1/chat/completions")
            .timeout(timeout.min(Duration::from_secs(90)))
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .set("HTTP-Referer", "https://github.com/mini-harness")
            .set("X-Title", "Mini-Harness")
            .send_bytes(&bytes)
            .map_err(|e| match e {
                ureq::Error::Status(401, _) => {
                    ModelError::Configuration("OpenRouter authentication rejected (401). Check OPENROUTER_API_KEY; the process environment takes precedence over .env.".into())
                }
                ureq::Error::Status(code @ (400 | 413), response) => {
                    let mut detail = String::new();
                    let _ = std::io::Read::read_to_string(&mut response.into_reader().take(16384), &mut detail);
                    if code == 413 || detail.to_lowercase().contains("context") || detail.to_lowercase().contains("too many tokens") {
                        ModelError::ContextLimit(detail)
                    } else { ModelError::Configuration(detail) }
                }
                other => ModelError::Http(other.to_string()),
            })?;

        use std::io::Read;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| ModelError::Http(e.to_string()))?;
        if bytes.len() > 1024 * 1024 {
            return Err(ModelError::MalformedOutput("Provider response exceeds one MiB".into()));
        }
        let body: Value =
            serde_json::from_slice(&bytes).map_err(|e| ModelError::Http(e.to_string()))?;

        if let Some(path) = &ledger {
            pilot_ledger(
                path,
                json!({"kind":"response","generation":body["id"],"model":body["model"],"provider":body["provider"],"usage":body["usage"]}),
                false,
            )?;
        }
        let message = &body["choices"][0]["message"];
        let decision = if let Some(err) = body.get("error") {
            let detail = err.to_string();
            if detail.to_lowercase().contains("context") {
                Err(ModelError::ContextLimit(detail))
            } else {
                Err(ModelError::Http(format!("OpenRouter API error: {detail}")))
            }
        } else if body["choices"][0]["finish_reason"] == "length" {
            Err(ModelError::MalformedOutput("Provider stopped at completion token limit".into()))
        } else if !message["tool_calls"].is_null() {
            decode_native_call(message)
        } else {
            match message["content"].as_str().map(str::trim) {
                None | Some("") => {
                    Err(ModelError::MalformedOutput("Missing message content".into()))
                }
                Some(text) if !tools.is_empty() && !text.starts_with(['{', '`']) => {
                    Ok(Decision::final_answer(text))
                }
                Some(text) => parse_decision(text),
            }
        };
        Ok(Completion {
            decision,
            usage: Usage {
                input_tokens: body["usage"]["prompt_tokens"].as_u64(),
                output_tokens: body["usage"]["completion_tokens"].as_u64(),
                cached_tokens: body["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64(),
                reasoning_details: message
                    .get("reasoning_details")
                    .filter(|v| v.is_array())
                    .cloned(),
                cost_usd: body["usage"]["cost"].as_f64(),
                generation_id: body["id"].as_str().map(str::to_owned),
                provider: body["provider"].as_str().map(str::to_owned),
            },
        })
    }
}

#[cfg(test)]
mod pilot_tests {
    use super::pilot_ledger;
    use serde_json::json;

    #[test]
    fn concurrent_pilot_reservations_cannot_exceed_budget() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = dir.path().join("ledger.jsonl");
        let accepted = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        (0..5)
                            .filter(|_| {
                                pilot_ledger(
                                    &ledger,
                                    json!({"kind":"reservation","reserved_usd":0.025}),
                                    true,
                                )
                                .is_ok()
                            })
                            .count()
                    })
                })
                .collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).sum::<usize>()
        });
        assert_eq!(accepted, 32);
        assert!(pilot_ledger(&ledger, json!({"kind":"reservation","reserved_usd":0.025}), true)
            .is_err());
        pilot_ledger(&ledger, json!({"kind":"response","usage":{"cost":0.001}}), false).unwrap();
        // One known response replaces its reservation; two are needed before
        // another full reservation fits under the conservative ceiling.
        assert!(pilot_ledger(&ledger, json!({"kind":"reservation","reserved_usd":0.025}), true)
            .is_err());
        pilot_ledger(&ledger, json!({"kind":"response","usage":{"cost":0.001}}), false).unwrap();
        assert!(
            pilot_ledger(&ledger, json!({"kind":"reservation","reserved_usd":0.025}), true).is_ok()
        );
    }
}
