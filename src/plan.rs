//! # Plan Module: Structured Checklists and Long-Horizon Execution Discipline
//!
//! Autonomous coding agents suffer from **Task Amnesia** during extended, multi-turn work:
//! - **Goal Drift**: The model loses track of the initial objective after several verbose tool outputs.
//! - **Repetition Loops**: The agent repeatedly attempts failed edits because earlier turns were compacted out.
//! - **Premature Completion**: Declaring victory before sub-requirements (e.g. tests or docs) are addressed.
//!
//! ## The Checklist Pattern:
//!
//! To conquer amnesia, the harness introduces a structured, externally grounded checklist:
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────────┐
//! │                    ACTIVE PLAN CHECKLIST                    │
//! │  [x] 1. inspect-code: Read src/lib.rs and identify bug      │
//! │      Criterion: file content read cleanly                   │
//! │  [>] 2. apply-fix: Surgically update broken function        │
//! │      Criterion: edit_file returns success                   │
//! │  [ ] 3. verify-tests: Execute cargo test suite              │
//! │      Criterion: exit code 0                                 │
//! └─────────────────────────────────────────────────────────────┘
//! ```
//!
//! ### Why Render Checklists in Every Turn?
//! 1. **Context Survivability**: Even when sliding-window compaction prunes older turns from the prompt,
//!    the high-level [`Plan`] checklist remains pinned near the top of the prompt.
//! 2. **Explicit Transitions**: Agents must explicitly advance an item from `Pending` -> `Running` -> `Verified`.
//! 3. **Acceptance Anchor**: Each milestone specifies its concrete verification criteria.

use serde::{Deserialize, Serialize};

/// Lifecycle state for an individual plan checklist item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    /// Work on this milestone has not yet begun (`[ ]`).
    Pending,
    /// Currently active work in progress (`[>]`).
    Running,
    /// Milestone has been completed and verified against criteria (`[x]`).
    Verified,
    /// Progress is halted due to an external dependency or obstacle (`[!]`).
    Blocked,
    /// Milestone attempted but failed verification (`[-]`).
    Failed,
}

/// An individual verifiable milestone in the agent's multi-step plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    /// Unique identifier for referencing this task (e.g. `"step-1"`, `"run-tests"`).
    pub id: String,
    /// Concise summary of what needs to be accomplished.
    pub title: String,
    /// Current execution state in the checklist lifecycle.
    pub status: ItemStatus,
    /// Explicit, verifiable condition required to consider this milestone complete.
    #[serde(default)]
    pub acceptance: Option<String>,
}

impl PlanItem {
    /// Creates a new plan item with pending status and no initial acceptance criteria.
    pub fn new(id: impl Into<String>, title: impl Into<String>, status: ItemStatus) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status,
            acceptance: None,
        }
    }

    /// Attaches an explicit acceptance criterion to this plan milestone.
    pub fn with_acceptance(mut self, acceptance: impl Into<String>) -> Self {
        self.acceptance = Some(acceptance.into());
        self
    }
}

/// A structured collection of milestones representing an agent's active execution plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The chronological list of plan items.
    pub items: Vec<PlanItem>,
}

impl Plan {
    /// Replaces the current checklist items with a new set of items.
    ///
    /// Invoked whenever the model calls the `update_plan` tool.
    pub fn update(&mut self, new_items: Vec<PlanItem>) {
        self.items = new_items;
    }

    /// Formats the plan as a clean, human- and LLM-readable ASCII checklist.
    ///
    /// This summary is injected directly into Layer 3 of the prompt context
    /// (see [`crate::context::build_messages`]) so the agent always sees its roadmap.
    pub fn render_summary(&self) -> String {
        if self.items.is_empty() {
            return "No active plan.".to_string();
        }

        use std::fmt::Write;
        let mut out = String::new();
        for item in &self.items {
            let status_icon = match item.status {
                ItemStatus::Pending => "[ ]",
                ItemStatus::Running => "[>]",
                ItemStatus::Verified => "[x]",
                ItemStatus::Blocked => "[!]",
                ItemStatus::Failed => "[-]",
            };
            let _ = writeln!(out, "  {} {}: {} ({:?})", status_icon, item.id, item.title, item.status);
            if let Some(acc) = &item.acceptance {
                let _ = writeln!(out, "      Criterion: {acc}");
            }
        }
        out
    }
}
