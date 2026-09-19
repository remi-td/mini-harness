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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Budget {
    pub max_steps: usize,
    pub current_step: usize,
}

impl Budget {
    pub fn new(max_steps: usize) -> Self {
        Self {
            max_steps,
            current_step: 0,
        }
    }

    pub fn is_exhausted(&self) -> bool {
        self.current_step >= self.max_steps
    }

    pub fn increment(&mut self) {
        self.current_step += 1;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    pub step: usize,
    pub decision: Decision,
    pub observation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub task: String,
    pub status: RunStatus,
    pub budget: Budget,
    pub turns: Vec<Turn>,
}

impl Session {
    pub fn new(id: impl Into<String>, task: impl Into<String>, max_steps: usize) -> Self {
        Self {
            id: id.into(),
            task: task.into(),
            status: RunStatus::Running,
            budget: Budget::new(max_steps),
            turns: Vec::new(),
        }
    }
}
