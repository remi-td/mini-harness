//! # Canonical Types & Domain Vocabulary
//!
//! This module defines the core data structures that govern an agentic session.
//!
//! ### Core Philosophy: Inversion of Control
//! In a naive AI chat, the user drives the conversation and the model outputs unstructured text.
//! In an **agentic harness**, the relationship is inverted:
//! - The **harness** is the driver program owning a stateful control loop.
//! - The **model** is a pure, untrusted proposal generator ($f(\text{context}) \to \text{Decision}$).
//! - All state, budgets, capabilities, and historical records live strictly **outside** the model.

use crate::computer::Computer;
use crate::plan::Plan;
use serde::{Deserialize, Serialize};

/// The typed action protocol emitted by the model at each turn.
///
/// An agentic model cannot produce ambient side-effects. At every turn, it must commit
/// to exactly one of two choices:
/// 1. `Final`: Assert that the task is finished and output the final user-facing text.
/// 2. `ToolCall`: Request that the harness execute a specific tool on its behalf.
///
/// ### Serialization Contract
/// We use internally tagged JSON (`type: "final"` or `type: "tool_call"`):
/// ```json
/// {"type": "final", "text": "The host is localhost."}
/// {"type": "tool_call", "call_id": "c1", "name": "read_file", "arguments": {"path": "config.json"}}
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Decision {
    /// The model asserts completion of the task.
    ///
    /// Note: If the session has an active [`AcceptanceCriteria`], proposing `Final` does not
    /// automatically end the session. The harness first checks environmental proof (e.g. file contents
    /// or test exit codes). If proof fails, completion is rejected.
    Final {
        /// The user-facing explanation or answer.
        text: String,
    },
    /// The model requests execution of an external capability.
    ToolCall {
        /// Unique correlation ID generated for this call.
        call_id: String,
        /// Machine-readable identifier matching a registered [`ToolSpec`](crate::tools::ToolSpec).
        name: String,
        /// JSON object containing the tool arguments.
        arguments: serde_json::Value,
    },
}

impl Decision {
    /// Convenient constructor for a `ToolCall` decision.
    pub fn tool_call(
        call_id: impl Into<String>,
        name: impl Into<String>,
        arguments: serde_json::Value,
    ) -> Self {
        Self::ToolCall { call_id: call_id.into(), name: name.into(), arguments }
    }

    /// Convenient constructor for a `Final` decision.
    pub fn final_answer(text: impl Into<String>) -> Self {
        Self::Final { text: text.into() }
    }
}

/// The lifecycle status of an agent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunStatus {
    /// The session loop is actively executing turns.
    Running,
    /// The loop accepted a final proposal. Consult verification separately.
    Completed,
    /// An unrecoverable internal error occurred (e.g. invalid configuration or missing model).
    Failed,
    /// A resource ceiling or explicitly authorised emergency limit stopped the loop.
    BudgetExhausted,
}

/// The economic and safety envelope bounding agent execution.
///
/// Without explicit budgets, autonomous loops can spin forever if a model gets stuck
/// repeating a failed action or encounters an unresolvable bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// Maximum allowed loop turns (`step <= max_steps`).
    pub max_steps: usize,
    /// Current step counter, incremented before each model request.
    pub current_step: usize,
    /// Maximum allowable tool or verification failures before forcing an early halt.
    pub max_tool_failures: usize,
    /// Current count of failed tool executions or rejected completions.
    pub failure_count: usize,
}

impl Budget {
    /// Creates a budget with an explicit request ceiling and no failure-count cutoff.
    pub fn new(max_steps: usize) -> Self {
        Self::with_limits(max_steps, usize::MAX)
    }

    /// Creates a budget with custom step and failure limits.
    pub fn with_limits(max_steps: usize, max_failures: usize) -> Self {
        Self { max_steps, current_step: 0, max_tool_failures: max_failures, failure_count: 0 }
    }

    /// Checks whether any stopping rule has been triggered.
    pub fn is_exhausted(&self) -> bool {
        self.current_step >= self.max_steps || self.failure_count >= self.max_tool_failures
    }

    /// Advances the step counter.
    pub fn increment_step(&mut self) {
        self.current_step += 1;
    }

    /// Records a failed tool execution or failed acceptance verification.
    pub fn record_failure(&mut self) {
        self.failure_count += 1;
    }
}

/// An ephemeral record of a single turn in the transient loop trajectory.
///
/// While [`Event`] is the durable, append-only record written to disk, `Turn` represents
/// the in-memory causal pair: `decision -> observation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// The 1-indexed turn number.
    pub step: usize,
    /// The model's proposed decision for this turn.
    pub decision: Decision,
    /// The observation returned by the environment (stdout, error message, or diff).
    /// Is `None` for successful `Final` decisions.
    pub observation: Option<String>,
}

/// Domain vocabulary of events in the append-only event store.
///
/// In event-sourcing, state is not mutated in place; rather, immutable facts are appended
/// chronologically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Verification,
    /// Provider-reported token counts, nullable when unknown.
    Usage,
    /// A failed provider call or invalid response, never dispatched.
    ModelError,
    /// Controller feedback on a proposed final.
    Rejected,
    /// Inference budget was charged before requesting a completion.
    ModelRequest,
    /// The session was initialized with a task goal.
    Task,
    /// The model completed an inference step and emitted a [`Decision`].
    ModelDecision,
    /// A tool invocation was initiated.
    ToolCall,
    /// A tool returned an observation or execution error.
    ToolResult,
    /// The session lifecycle status changed.
    Status,
    /// The final answer was accepted.
    Final,
}

/// An immutable, append-only historical fact recorded in the JSONL audit log.
///
/// The collection of all events forms the complete, causal ground truth of the session.
/// Replay reconstructs the recorded state and identifies unresolved operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Monotonically increasing event ID (1, 2, 3...).
    pub id: u64,
    /// Wall-clock timestamp in milliseconds since UNIX epoch, providing telemetry.
    pub timestamp_ms: u64,
    /// The category of domain event.
    pub kind: EventKind,
    /// Arbitrary structured payload associated with the event.
    pub payload: serde_json::Value,
}

/// Environmental proof requirements for task completion.
///
/// ### Principle: Proof over Prose
/// Large language models frequently hallucinate that a problem is fixed (*"I have updated
/// the port to 8080 and everything is working!"*). Acceptance criteria allow the harness
/// to act as an objective referee, verifying environmental reality before accepting `Final`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcceptanceCriteria {
    /// No automated verification required; accept the model's `Final` text directly.
    #[default]
    None,
    /// Task is only complete if the specified file contains the expected substring.
    FileContains {
        /// Relative path inside the workspace.
        path: String,
        /// Expected substring that must be present in the file content.
        expected: String,
    },
    /// Exact textual equality (line-ending normalization follows File reads).
    FileEquals { path: String, expected: String },
    /// All file checks must pass independently.
    FilesContain { files: Vec<(String, String)> },
    /// Task is only complete if the workspace test suite passes with exit code 0.
    TestsMustPass,
}

impl AcceptanceCriteria {
    /// Objectively verifies whether the acceptance criteria are met against the given computer.
    pub fn verify(&self, computer: &(impl Computer + ?Sized)) -> Result<(), String> {
        match self {
            Self::None => Ok(()),
            Self::FileContains { path, expected } => match computer.read_file(path, None, None) {
                Ok(content) if content.contains(expected) => Ok(()),
                Ok(_) => Err(format!(
                    "Acceptance criteria failed: file '{path}' does not contain expected substring '{expected}'"
                )),
                Err(e) => Err(format!("Acceptance criteria failed: {e}")),
            },
            Self::FileEquals { path, expected } => {
                match computer.read_file(path, None, None) {
                    Ok(actual) if actual == *expected => Ok(()),
                    Ok(_) => Err(format!("Acceptance criteria failed: file '{path}' differs from reference")),
                    Err(error) => Err(format!("Acceptance criteria failed: {error}")),
                }
            }
            Self::FilesContain { files } => {
                for (path, expected) in files {
                    Self::FileContains {path:path.clone(), expected:expected.clone()}.verify(computer)?;
                }
                Ok(())
            }
            Self::TestsMustPass => match computer.run_tests(None) {
                Ok(out) if out.exit_code == 0 => Ok(()),
                Ok(out) => Err(format!(
                    "Acceptance criteria failed: tests exited with code {}. Stderr: {}",
                    out.exit_code, out.stderr
                )),
                Err(e) => Err(format!("Acceptance criteria failed: {e}")),
            },
        }
    }
}

/// The canonical state aggregate of an agentic session.
///
/// The `Session` struct is the single source of truth for an ongoing or replayed agent run.
/// It contains everything required to build prompt contexts, enforce budgets, and resume execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Optional interactive acceptance gate. The post-run check is independent.
    #[serde(default = "default_acceptance_gate")]
    pub acceptance_gate: bool,
    #[serde(default)]
    pub termination_reason: Option<String>,
    #[serde(default)]
    pub verification: Verification,
    #[serde(default)]
    pub context_summary: String,
    #[serde(default)]
    pub resource_limits: crate::resources::ResourceLimits,
    #[serde(default)]
    pub resources: crate::resources::ResourceUsage,
    /// Unique identifier for this session run.
    pub id: String,
    /// The user's original objective or prompt.
    pub task: String,
    /// The current lifecycle status (Running, Completed, Failed, BudgetExhausted).
    pub status: RunStatus,
    /// The economic limits constraining step count and tool failures.
    pub budget: Budget,
    /// The complete chronological stream of domain events.
    pub events: Vec<Event>,
    /// High-level turn trajectory (decisions paired with observations).
    pub turns: Vec<Turn>,
    /// Optional multi-step checklist plan (Session 4).
    pub plan: Option<Plan>,
    /// The environmental acceptance criteria required to complete the task.
    pub acceptance_criteria: AcceptanceCriteria,
    #[serde(default)]
    pub context_steps: Option<Vec<usize>>,
    #[serde(default)]
    pub authority: Option<serde_json::Value>,
    /// Absolute deadline inherited by descendants.
    #[serde(default)]
    pub deadline_ms: Option<u64>,
    #[serde(default)]
    pub model_id: Option<String>,
}

fn default_acceptance_gate() -> bool {
    true
}

impl Session {
    /// Initializes a new session before the controller binds and journals its configuration.
    pub fn new(id: impl Into<String>, task: impl Into<String>, max_steps: usize) -> Self {
        Self {
            acceptance_gate: true,
            termination_reason: None,
            verification: Verification::NotChecked,
            context_summary: String::new(),
            resource_limits: Default::default(),
            resources: Default::default(),
            id: id.into(),
            task: task.into(),
            status: RunStatus::Running,
            budget: Budget::new(max_steps),
            events: Vec::new(),
            turns: Vec::new(),
            plan: None,
            acceptance_criteria: AcceptanceCriteria::default(),
            context_steps: None,
            authority: None,
            deadline_ms: None,
            model_id: None,
        }
    }

    /// Attaches an objective verification criterion to the session.
    pub fn with_acceptance(mut self, criteria: AcceptanceCriteria) -> Self {
        self.acceptance_criteria = criteria;
        self
    }
}

impl Turn {
    pub(crate) fn decision_text(&self) -> String {
        serde_json::to_string(&self.decision).expect("serializable decision")
    }
}

/// Outcome of an independent check, separate from the loop's termination.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verification {
    #[default]
    NotChecked,
    Passed,
    Failed(String),
}
