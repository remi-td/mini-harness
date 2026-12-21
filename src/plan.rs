//! The model may replace its checklist. Even a Verified item is a claim.
//! Acceptance criteria are separate controller state.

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

/// A structured collection of milestones representing an agent's active execution plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The chronological list of plan items.
    pub items: Vec<PlanItem>,
}

impl Plan {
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
            let _ =
                writeln!(out, "  {} {}: {} ({:?})", status_icon, item.id, item.title, item.status);
            if let Some(acc) = &item.acceptance {
                let _ = writeln!(out, "      Criterion: {acc}");
            }
        }
        out
    }
}
