//! # Controller Module: Execution Loops, Verification Gates, and Dual Latency Measurement
//!
//! The Controller is the operational heartbeat of the agent harness. It implements the
//! **Sense ──> Think ──> Act ──> Observe** feedback loop, coordinating between the Model,
//! the Computer boundary, the Tool Registry, the Event Store, and Acceptance Verification.
//!
//! ## Three Progressive Loop Implementations:
//!
//! 1. [`run`]: **Session 1 Minimal Loop**
//!    - Pure Inversion of Control.
//!    - Interacts with a model and an arbitrary closure `FnMut(name, args)`.
//!    - Demonstrates self-correction on syntax errors and budget termination.
//!
//! 2. [`run_with_store`]: **Session 1 & 2 Durability Loop**
//!    - Introduces append-only [`JsonlStore`] logging.
//!    - Emits immutable [`Event`] records on every decision and tool execution.
//!    - Enables crash resumption and post-mortem auditability.
//!
//! 3. [`run_with_verification`]: **Session 4 Production Controller**
//!    - Full capability-based tool dispatch with plan tracking.
//!    - **Dual Latency Instrumentation**: Decouples model inference time from tool execution time.
//!    - **Evidence-Based Completion Gates ("Proof over Prose")**: Intercepts `Decision::Final`
//!      and physically tests acceptance criteria before permitting termination.
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────────────┐
//! │                   CONTROLLER VERIFICATION GATE                   │
//! └──────────────────────────────────┬───────────────────────────────┘
//!                                    │
//!                      Model emits Decision::Final
//!                                    │
//!                                    ▼
//!                     ┌─────────────────────────────┐
//!                     │  Check AcceptanceCriteria?  │
//!                     └──────────────┬──────────────┘
//!                                    │
//!                  ┌─────────────────┴─────────────────┐
//!                  │                                   │
//!               PASSED                              FAILED
//!                  │                                   │
//!                  ▼                                   ▼
//!     ┌────────────────────────┐         ┌───────────────────────────┐
//!     │  RunStatus::Completed  │         │  Reject Completion!       │
//!     │  Session Terminates    │         │  Feed failure back to LLM │
//!     └────────────────────────┘         │  Agent continues working  │
//!                                        └───────────────────────────┘
//! ```

use crate::computer::Computer;
use crate::context::{build_context, ContextConfig};
use crate::model::{Model, ModelError};
use crate::store::JsonlStore;
use crate::tools::{Capability, ToolRegistry, ToolSpec};
use crate::types::{AcceptanceCriteria, Decision, Event, EventKind, RunStatus, Session, Turn};
use std::collections::HashSet;

/// Minimal Inversion of Control execution loop (Session 1).
///
/// Runs the agent loop in memory using an arbitrary tool execution closure.
///
/// ## Features:
/// - Enforces step count and consecutive failure budgets.
/// - Catches syntax and HTTP errors and feeds them back as observations,
///   enabling the model to self-correct invalid JSON.
pub fn run<M, F>(session: &mut Session, model: &mut M, mut execute_tool: F) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    let empty_tools = Vec::new();
    let ctx_cfg = ContextConfig::default();

    while session.status == RunStatus::Running {
        // Step 1: Stopping rule check - have we reached budget exhaustion?
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            return session.status;
        }

        // Step 2: Prompt compilation
        let prompt = build_context(session, &empty_tools, &ctx_cfg);
        let decision_res = model.complete(&prompt);

        session.budget.increment_step();
        let step = session.budget.current_step;

        // Step 3: Action dispatch & error feedback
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
                // Self-correction mechanism: report raw invalid JSON to LLM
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

/// Execution loop augmented with append-only [`JsonlStore`] event logging (Session 1 & 2).
///
/// Guarantees durability and crash recoverability by committing every model decision
/// and tool execution result to disk as an [`Event`] immediately upon occurrence.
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

/// Production controller loop featuring evidence-based verification gates and dual latency instrumentation (Session 4).
///
/// ## Key Architectural Mechanisms:
///
/// 1. **Evidence-Based Completion Gates ("Proof over Prose")**:
///    LLMs are prone to hallucinating task completion: declaring "Done!" while code fails
///    to compile or tests are broken. When the model emits [`Decision::Final`], this controller
///    intercepts the decision and physically checks [`AcceptanceCriteria`]:
///    - If criteria pass: completion is accepted and session terminates with [`RunStatus::Completed`].
///    - If criteria fail: completion is **rejected**. An actionable failure message is recorded
///      and fed back to the model as an observation, forcing it to continue working until tests pass.
///
/// 2. **Dual Latency Instrumentation**:
///    Separately tracks model inference duration (`model_duration`) and environment tool execution
///    duration (`tool_duration`). This prevents diagnostic ambiguity between remote API throttling
///    and slow local filesystem/test operations.
///
/// 3. **Plan State Synchronization**:
///    Passes `&mut session.plan` into the tool registry so that tools like `update_plan` immediately
///    update the active checklist in memory and prompt context.
pub fn run_with_verification<M, C>(
    session: &mut Session,
    model: &mut M,
    registry: &ToolRegistry,
    context_cfg: &ContextConfig,
    store: &mut JsonlStore,
    computer: &C,
    granted_caps: &HashSet<Capability>,
) -> RunStatus
where
    M: Model,
    C: Computer,
{
    // Record initial Task declaration event if not already written
    if session.turns.is_empty() && !session.events.is_empty() {
        if let Some(task_event) = session.events.first() {
            if task_event.kind == EventKind::Task {
                let _ = store.append(task_event);
            }
        }
    }

    while session.status == RunStatus::Running {
        // Gate 1: Budget and stopping rule evaluation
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

        // Latency Measurement 1: Model Completion Latency
        let model_start = std::time::Instant::now();
        let prompt = build_context(session, registry.specs(), context_cfg);
        let decision_res = model.complete(&prompt);
        let model_duration = model_start.elapsed();

        session.budget.increment_step();
        let step = session.budget.current_step;

        match decision_res {
            Ok(ref dec @ Decision::Final { ref text }) => {
                println!(
                    "  [Turn {step}] Model completed in {:.2}s -> Proposed Final Answer.",
                    model_duration.as_secs_f64()
                );

                // Gate 2: Acceptance Criteria Verification ("Proof over Prose")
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
                        // Verification passed: accept final answer and terminate
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let event = Event {
                            id: session.events.len() as u64 + 1,
                            timestamp_ms: now_ms,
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
                        println!("  [Turn {step}] Acceptance check rejected completion: {failure_reason}");
                        let obs = format!("Completion rejected: {failure_reason}. Please resolve this before finishing.");
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let rej_event = Event {
                            id: session.events.len() as u64 + 1,
                            timestamp_ms: now_ms,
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
                println!(
                    "  [Turn {step}] Model completed in {:.2}s -> ToolCall: {name}({arguments})",
                    model_duration.as_secs_f64()
                );
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let call_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: now_ms,
                    kind: EventKind::ModelDecision,
                    payload: serde_json::to_value(dec).unwrap(),
                };
                let _ = store.append(&call_event);
                session.events.push(call_event);

                let call_id = call_id.clone();
                let name = name.clone();
                let arguments = arguments.clone();

                // Latency Measurement 2: Environment Tool Execution Latency
                let tool_start = std::time::Instant::now();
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
                let tool_duration = tool_start.elapsed();

                let first_line = observation.lines().next().unwrap_or("");
                let preview = if first_line.len() > 80 {
                    format!("{}...", &first_line[..80])
                } else {
                    first_line.to_string()
                };
                println!("  [Turn {step}] Tool '{name}' executed in {:.2?} -> {preview}", tool_duration);

                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let result_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: now_ms,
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
                println!(
                    "  [Turn {step}] Model completed in {:.2}s with syntax error",
                    model_duration.as_secs_f64()
                );
                session.budget.record_failure();
                let err_obs = format!("Syntax error: invalid JSON. Detail: {raw}");
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let err_event = Event {
                    id: session.events.len() as u64 + 1,
                    timestamp_ms: now_ms,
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
                println!(
                    "  [Turn {step}] Model completed in {:.2}s with HTTP error: {msg}",
                    model_duration.as_secs_f64()
                );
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

