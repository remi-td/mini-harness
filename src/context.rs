use crate::tools::ToolSpec;
use crate::types::{Decision, Session};

pub struct ContextConfig {
    pub max_recent_turns: usize,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            max_recent_turns: 3,
        }
    }
}

/// Builds a deterministic, bounded prompt for the model.
/// Follows trust ordering:
/// 1. System instructions & tool contracts (highest authority)
/// 2. Task & budget status
/// 3. Verified event summary
/// 4. Recent bounded observations (sliding window)
pub fn build_context(session: &Session, tools: &[ToolSpec], config: &ContextConfig) -> String {
    let mut out = String::new();

    // 1. System rules & Tool catalogue
    out.push_str("### SYSTEM INSTRUCTIONS\n");
    out.push_str("You are an autonomous coding agent operating inside a sandboxed environment.\n");
    out.push_str("Respond with a single JSON object conforming to one of the following schemas:\n");
    out.push_str("  Final answer: {\"type\": \"final\", \"text\": \"...\"}\n");
    out.push_str("  Tool call:    {\"type\": \"tool_call\", \"call_id\": \"...\", \"name\": \"...\", \"arguments\": {...}}\n\n");

    out.push_str("### AVAILABLE TOOLS\n");
    for tool in tools {
        out.push_str(&format!(
            "- {}: {}\n  Schema: {}\n",
            tool.name, tool.description, tool.input_schema
        ));
    }
    out.push('\n');

    // 2. Task & Budget Status
    out.push_str("### CURRENT TASK & BUDGET\n");
    out.push_str(&format!("Task: {}\n", session.task));
    out.push_str(&format!(
        "Turn: {} / {} (Failures: {} / {})\n\n",
        session.budget.current_step,
        session.budget.max_steps,
        session.budget.failure_count,
        session.budget.max_tool_failures
    ));

    if let Some(plan) = &session.plan {
        out.push_str("### ACTIVE PLAN CHECKLIST\n");
        out.push_str(&plan.render_summary());
        out.push('\n');
    }

    // 3. Compact Progress Summary (from events)
    let total_turns = session.turns.len();
    out.push_str("### PROGRESS SUMMARY\n");
    if total_turns == 0 {
        out.push_str("No steps taken yet.\n\n");
    } else {
        out.push_str(&format!("Total steps executed so far: {total_turns}.\n"));
        // Summarize older steps if beyond window
        if total_turns > config.max_recent_turns {
            let older_count = total_turns - config.max_recent_turns;
            out.push_str(&format!(
                "[Earlier context compacted: {older_count} initial turns summarized in event log]\n"
            ));
        }
        out.push('\n');
    }

    // 4. Recent Bounded Observations (Sliding Window)
    out.push_str("### RECENT OBSERVATIONS\n");
    let start_idx = total_turns.saturating_sub(config.max_recent_turns);
    let recent_turns = &session.turns[start_idx..];

    if recent_turns.is_empty() {
        out.push_str("None.\n");
    } else {
        for turn in recent_turns {
            out.push_str(&format!("- Step {}:\n", turn.step));
            match &turn.decision {
                Decision::ToolCall { name, arguments, .. } => {
                    out.push_str(&format!("  Action: {name}({arguments})\n"));
                    if let Some(obs) = &turn.observation {
                        out.push_str(&format!("  Observation: {obs}\n"));
                    }
                }
                Decision::Final { text } => {
                    out.push_str(&format!("  Proposed Final: {text}\n"));
                }
            }
        }
    }

    out.push_str("\n### YOUR DECISION\n");
    out.push_str("Choose your next action (tool_call or final):");

    out
}
