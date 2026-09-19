use crate::plan::Plan;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Decision {
    Final {
        text: String,
    },
    ToolCall {
        call_id: String,
        name: String,
        arguments: serde_json::Value,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunStatus {
    Running,
    Completed,
    Failed,
    BudgetExhausted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Budget {
    pub max_steps: usize,
    pub current_step: usize,
    pub max_tool_failures: usize,
    pub failure_count: usize,
}

impl Budget {
    pub fn new(max_steps: usize) -> Self {
        Self {
            max_steps,
            current_step: 0,
            max_tool_failures: 3,
            failure_count: 0,
        }
    }

    pub fn with_limits(max_steps: usize, max_failures: usize) -> Self {
        Self {
            max_steps,
            current_step: 0,
            max_tool_failures: max_failures,
            failure_count: 0,
        }
    }

    pub fn is_exhausted(&self) -> bool {
        self.current_step >= self.max_steps || self.failure_count >= self.max_tool_failures
    }

    pub fn increment_step(&mut self) {
        self.current_step += 1;
    }

    pub fn record_failure(&mut self) {
        self.failure_count += 1;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub step: usize,
    pub decision: Decision,
    pub observation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Task,
    ModelDecision,
    ToolCall,
    ToolResult,
    Status,
    Final,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: u64,
    pub timestamp_ms: u64,
    pub kind: EventKind,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcceptanceCriteria {
    None,
    FileContains { path: String, expected: String },
    TestsMustPass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub task: String,
    pub status: RunStatus,
    pub budget: Budget,
    pub events: Vec<Event>,
    pub turns: Vec<Turn>,
    pub plan: Option<Plan>,
    pub acceptance_criteria: AcceptanceCriteria,
}

impl Session {
    pub fn new(id: impl Into<String>, task: impl Into<String>, max_steps: usize) -> Self {
        let task_str = task.into();
        let initial_event = Event {
            id: 1,
            timestamp_ms: 0,
            kind: EventKind::Task,
            payload: serde_json::json!({ "task": &task_str }),
        };

        Self {
            id: id.into(),
            task: task_str,
            status: RunStatus::Running,
            budget: Budget::new(max_steps),
            events: vec![initial_event],
            turns: Vec::new(),
            plan: None,
            acceptance_criteria: AcceptanceCriteria::None,
        }
    }

    pub fn with_acceptance(mut self, criteria: AcceptanceCriteria) -> Self {
        self.acceptance_criteria = criteria;
        self
    }
}
