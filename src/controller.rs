use crate::model::{Model, ModelError};
use crate::types::{Decision, RunStatus, Session, Turn};

pub fn format_prompt(session: &Session) -> String {
    let mut prompt = format!("Task: {}\n\nHistory:\n", session.task);
    if session.turns.is_empty() {
        prompt.push_str("No prior actions.\n");
    } else {
        for turn in &session.turns {
            match &turn.decision {
                Decision::ToolCall { name, arguments, .. } => {
                    prompt.push_str(&format!(
                        "- Step {}: Called tool '{}' with {}\n",
                        turn.step, name, arguments
                    ));
                    if let Some(obs) = &turn.observation {
                        prompt.push_str(&format!("  Observation: {}\n", obs));
                    }
                }
                Decision::Final { text } => {
                    prompt.push_str(&format!("- Step {}: Final answer: {}\n", turn.step, text));
                }
            }
        }
    }
    prompt.push_str("\nRespond with either a tool call or a final answer.");
    prompt
}

pub fn run<M, F>(session: &mut Session, model: &mut M, mut execute_tool: F) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    while session.status == RunStatus::Running {
        // 1. Budget enforcement
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            return session.status;
        }

        // 2. Build context
        let prompt = format_prompt(session);

        // 3. Ask model for decision
        let decision_res = model.complete(&prompt);

        session.budget.increment();
        let step = session.budget.current_step;

        match decision_res {
            Ok(Decision::Final { text }) => {
                session.turns.push(Turn {
                    step,
                    decision: Decision::Final { text },
                    observation: None,
                });
                session.status = RunStatus::Completed;
                return session.status;
            }
            Ok(Decision::ToolCall { call_id, name, arguments }) => {
                // Execute tool
                let observation = match execute_tool(&name, &arguments) {
                    Ok(obs) => obs,
                    Err(err) => format!("Error executing {name}: {err}"),
                };

                session.turns.push(Turn {
                    step,
                    decision: Decision::ToolCall {
                        call_id,
                        name,
                        arguments,
                    },
                    observation: Some(observation),
                });
            }
            Err(ModelError::MalformedOutput(raw)) => {
                // The harness catches malformed outputs and feeds back an error observation
                session.turns.push(Turn {
                    step,
                    decision: Decision::ToolCall {
                        call_id: format!("err-{step}"),
                        name: "invalid_syntax".to_string(),
                        arguments: serde_json::json!({ "raw": raw }),
                    },
                    observation: Some(format!(
                        "Syntax error: your decision was not valid JSON. Detail: {raw}"
                    )),
                });
            }
            Err(ModelError::ExhaustedOutputs) => {
                session.status = RunStatus::Failed;
                return session.status;
            }
        }
    }

    session.status
}
