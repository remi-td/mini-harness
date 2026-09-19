use crate::types::Decision;
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    MalformedOutput(String),
    ExhaustedOutputs,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelError::MalformedOutput(msg) => write!(f, "Malformed model output: {msg}"),
            ModelError::ExhaustedOutputs => write!(f, "No more outputs scripted in FakeModel"),
        }
    }
}

impl std::error::Error for ModelError {}

pub trait Model {
    fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError>;
}

pub fn parse_decision(raw: &str) -> Result<Decision, ModelError> {
    serde_json::from_str::<Decision>(raw)
        .map_err(|e| ModelError::MalformedOutput(format!("{e} (input: {raw})")))
}

/// A deterministic model adapter useful for reproducible testing and verification.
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
