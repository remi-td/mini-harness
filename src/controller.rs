use crate::context::{build_context, ContextConfig};
use crate::model::{Model, ModelError};
use crate::store::JsonlStore;
use crate::tools::ToolSpec;
use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};

pub fn run<M, F>(session: &mut Session, model: &mut M, mut execute_tool: F) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    let empty_tools = Vec::new();
    let ctx_cfg = ContextConfig::default();

    while session.status == RunStatus::Running {
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            return session.status;
        }

        let prompt = build_context(session, &empty_tools, &ctx_cfg);
        let decision_res = model.complete(&prompt);

        session.budget.increment_step();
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
                let observation = match execute_tool(&name, &arguments) {
                    Ok(obs) => obs,
                    Err(err) => {
                        session.budget.record_failure();
                        format!("Error executing {name}: {err}")
                    }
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
                session.budget.record_failure();
                let err_obs = format!("Syntax error: invalid JSON. Detail: {raw}");
                session.turns.push(Turn {
                    step,
                    decision: Decision::ToolCall {
                        call_id: format!("err-{step}"),
                        name: "invalid_syntax".to_string(),
                        arguments: serde_json::json!({ "raw": raw }),
                    },
                    observation: Some(err_obs),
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

pub fn run_with_store<M, F>(
    session: &mut Session,
    model: &mut M,
    tools: &[ToolSpec],
    context_cfg: &ContextConfig,
    store: &mut JsonlStore,
    mut execute_tool: F,
) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    // Ensure initial task event is recorded in the store for fresh sessions
    if session.turns.is_empty() && !session.events.is_empty() {
        if let Some(task_event) = session.events.first() {
            if task_event.kind == EventKind::Task {
                let _ = store.append(task_event);
            }
        }
    }

    while session.status == RunStatus::Running {
        // 1. Budget and Failure limit enforcement
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            let _ = store.append(&Event {
                id: session.events.len() as u64 + 1,
                timestamp_ms: 0,
                kind: EventKind::Status,
                payload: serde_json::json!({ "status": "BudgetExhausted" }),
            });
            return session.status;
        }

        // 2. Build deterministic bounded context
        let prompt = build_context(session, tools, context_cfg);

        // 3. Ask model for decision
        let decision_res = model.complete(&prompt);

        session.budget.increment_step();
        let step = session.budget.current_step;

        match decision_res {
            Ok(ref dec @ Decision::Final { ref text }) => {
                let event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: 0,
                    kind: EventKind::ModelDecision,
                    payload: serde_json::to_value(dec).unwrap(),
                };
                let _ = store.append(&event);
                session.events.push(event);

                session.turns.push(Turn {
                    step,
                    decision: Decision::Final { text: text.clone() },
                    observation: None,
                });
                session.status = RunStatus::Completed;
                return session.status;
            }
            Ok(ref dec @ Decision::ToolCall {
                ref call_id,
                ref name,
                ref arguments,
            }) => {
                // Record ModelDecision event
                let call_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: 0,
                    kind: EventKind::ModelDecision,
                    payload: serde_json::to_value(dec).unwrap(),
                };
                let _ = store.append(&call_event);
                session.events.push(call_event);

                let call_id = call_id.clone();
                let name = name.clone();
                let arguments = arguments.clone();

                // Execute tool
                let (observation, is_error) = match execute_tool(&name, &arguments) {
                    Ok(obs) => (obs, false),
                    Err(err) => {
                        session.budget.record_failure();
                        (format!("Error executing {name}: {err}"), true)
                    }
                };

                // Record ToolResult event
                let result_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: 0,
                    kind: EventKind::ToolResult,
                    payload: serde_json::json!({
                        "call_id": &call_id,
                        "observation": &observation,
                        "is_error": is_error
                    }),
                };
                let _ = store.append(&result_event);
                session.events.push(result_event);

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
                session.budget.record_failure();
                let err_obs = format!("Syntax error: invalid JSON. Detail: {raw}");
                let err_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: 0,
                    kind: EventKind::ToolResult,
                    payload: serde_json::json!({
                        "call_id": format!("err-{step}"),
                        "observation": &err_obs,
                        "is_error": true
                    }),
                };
                let _ = store.append(&err_event);
                session.events.push(err_event);

                session.turns.push(Turn {
                    step,
                    decision: Decision::ToolCall {
                        call_id: format!("err-{step}"),
                        name: "invalid_syntax".to_string(),
                        arguments: serde_json::json!({ "raw": raw }),
                    },
                    observation: Some(err_obs),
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
