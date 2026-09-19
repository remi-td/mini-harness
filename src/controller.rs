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
            Err(ModelError::Http(msg)) => {
                session.budget.record_failure();
                let err_obs = format!("Network/API error: {msg}");
                session.turns.push(Turn {
                    step,
                    decision: Decision::ToolCall {
                        call_id: format!("err-{step}"),
                        name: "api_error".to_string(),
                        arguments: serde_json::json!({ "error": msg }),
                    },
                    observation: Some(err_obs),
                });
            }
            Err(ModelError::Configuration(_)) | Err(ModelError::ExhaustedOutputs) => {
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
            Err(ModelError::Http(msg)) => {
                session.budget.record_failure();
                let err_obs = format!("Network/API error: {msg}");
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
                        name: "api_error".to_string(),
                        arguments: serde_json::json!({ "error": msg }),
                    },
                    observation: Some(err_obs),
                });
            }
            Err(ModelError::Configuration(_)) | Err(ModelError::ExhaustedOutputs) => {
                session.status = RunStatus::Failed;
                return session.status;
            }
        }
    }

    session.status
}

use crate::computer::Computer;
use crate::tools::Capability;
use crate::types::AcceptanceCriteria;
use std::collections::HashSet;

pub fn run_with_verification<M, C>(
    session: &mut Session,
    model: &mut M,
    registry: &crate::tools::ToolRegistry,
    context_cfg: &ContextConfig,
    store: &mut JsonlStore,
    computer: &C,
    granted_caps: &HashSet<Capability>,
) -> RunStatus
where
    M: Model,
    C: Computer,
{
    if session.turns.is_empty() && !session.events.is_empty() {
        if let Some(task_event) = session.events.first() {
            if task_event.kind == EventKind::Task {
                let _ = store.append(task_event);
            }
        }
    }

    while session.status == RunStatus::Running {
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

        println!("  [Turn {}] Requesting model decision...", session.budget.current_step + 1);
        let prompt = build_context(session, registry.specs(), context_cfg);
        let decision_res = model.complete(&prompt);

        session.budget.increment_step();
        let step = session.budget.current_step;

        match decision_res {
            Ok(ref dec @ Decision::Final { ref text }) => {
                println!("  [Turn {step}] Model proposed Final answer.");
                // 1. Evidence-based verification check
                let verification_result = match &session.acceptance_criteria {
                    AcceptanceCriteria::None => Ok(()),
                    AcceptanceCriteria::FileContains { path, expected } => {
                        match computer.read_file(path, None, None) {
                            Ok(content) => {
                                if content.contains(expected) {
                                    Ok(())
                                } else {
                                    Err(format!(
                                        "Acceptance criteria failed: file '{path}' does not contain expected substring '{expected}'"
                                    ))
                                }
                            }
                            Err(e) => Err(format!("Acceptance criteria failed: {e}")),
                        }
                    }
                    AcceptanceCriteria::TestsMustPass => {
                        match computer.run_tests(None) {
                            Ok(output) => {
                                if output.exit_code == 0 {
                                    Ok(())
                                } else {
                                    Err(format!(
                                        "Acceptance criteria failed: tests exited with code {}. Stderr: {}",
                                        output.exit_code, output.stderr
                                    ))
                                }
                            }
                            Err(e) => Err(format!("Acceptance criteria failed: {e}")),
                        }
                    }
                };

                match verification_result {
                    Ok(()) => {
                        // Verification passed: accept final answer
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
                    Err(failure_reason) => {
                        // Verification failed: reject early completion and feed back evidence
                        session.budget.record_failure();
                        let obs = format!("Completion rejected: {failure_reason}. Please resolve this before finishing.");
                        let rej_event = Event {
                            id: session.events.len() as u64 + 1,
                            timestamp_ms: 0,
                            kind: EventKind::ToolResult,
                            payload: serde_json::json!({
                                "call_id": format!("rej-{step}"),
                                "observation": &obs,
                                "is_error": true
                            }),
                        };
                        let _ = store.append(&rej_event);
                        session.events.push(rej_event);

                        session.turns.push(Turn {
                            step,
                            decision: Decision::ToolCall {
                                call_id: format!("rej-{step}"),
                                name: "completion_rejected".to_string(),
                                arguments: serde_json::json!({ "reason": failure_reason }),
                            },
                            observation: Some(obs),
                        });
                    }
                }
            }
            Ok(ref dec @ Decision::ToolCall {
                ref call_id,
                ref name,
                ref arguments,
            }) => {
                println!("  [Turn {step}] Model requested tool: {name}({arguments})");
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

                let (observation, is_error) = match registry.dispatch_with_plan(
                    &name,
                    &arguments,
                    granted_caps,
                    computer,
                    &mut session.plan,
                ) {
                    Ok(obs) => (obs, false),
                    Err(err) => {
                        session.budget.record_failure();
                        (format!("Error executing {name}: {err}"), true)
                    }
                };

                println!(
                    "  [Turn {step}] Observation: {}",
                    observation.lines().next().unwrap_or("")
                );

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
            Err(ModelError::Http(msg)) => {
                session.budget.record_failure();
                let err_obs = format!("Network/API error: {msg}");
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
                        name: "api_error".to_string(),
                        arguments: serde_json::json!({ "error": msg }),
                    },
                    observation: Some(err_obs),
                });
            }
            Err(ModelError::Configuration(_)) | Err(ModelError::ExhaustedOutputs) => {
                session.status = RunStatus::Failed;
                return session.status;
            }
        }
    }

    session.status
}

