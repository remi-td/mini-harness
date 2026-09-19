//! # Controller Module: Execution Loops, Verification Gates, and Dual Latency Measurement
//!
//! The Controller is the operational heartbeat of the agent harness. It implements the
//! **Sense ──> Think ──> Act ──> Observe** feedback loop, coordinating between the Model,
//! the Computer boundary, the Tool Registry, the Event Store, and Acceptance Verification.
//!
//! ## Three Progressive Loop APIs:
//!
//! 1. [`run`]: **Session 1 Minimal Loop**
//!    - Pure Inversion of Control with in-memory execution.
//!    - Self-correction on syntax errors and budget termination.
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

use crate::computer::Computer;
use crate::context::{build_context, ContextConfig};
use crate::model::{Model, ModelError};
use crate::store::JsonlStore;
use crate::tools::{Capability, ToolRegistry, ToolSpec};
use crate::types::{AcceptanceCriteria, Decision, Event, EventKind, RunStatus, Session, Turn};
use std::collections::HashSet;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn record_event(
    session: &mut Session,
    store: &mut Option<&mut JsonlStore>,
    kind: EventKind,
    payload: serde_json::Value,
) {
    let event = Event {
        id: session.events.len() as u64 + 1,
        timestamp_ms: now_ms(),
        kind,
        payload,
    };
    if let Some(s) = store {
        let _ = s.append(&event);
    }
    session.events.push(event);
}

/// Unified core control loop driving agent steps across all session tiers.
#[allow(clippy::too_many_arguments)]
fn run_loop<M, E, V>(
    session: &mut Session,
    model: &mut M,
    tools: &[ToolSpec],
    context_cfg: &ContextConfig,
    mut store: Option<&mut JsonlStore>,
    mut execute_tool: E,
    mut verify_final: V,
    verbose: bool,
) -> RunStatus
where
    M: Model,
    E: FnMut(&str, &serde_json::Value) -> Result<String, String>,
    V: FnMut(&str) -> Result<(), String>,
{
    // Record initial Task declaration event if fresh session
    if session.turns.is_empty() && !session.events.is_empty() {
        if let Some(task_event) = session.events.first() {
            if task_event.kind == EventKind::Task {
                if let Some(ref mut s) = store {
                    let _ = s.append(task_event);
                }
            }
        }
    }

    while session.status == RunStatus::Running {
        // Gate 1: Stopping rules (step count & failure thresholds)
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            record_event(
                session,
                &mut store,
                EventKind::Status,
                serde_json::json!({ "status": "BudgetExhausted" }),
            );
            return session.status;
        }

        if verbose {
            println!("  [Turn {}] Requesting model decision...", session.budget.current_step + 1);
        }

        let model_start = std::time::Instant::now();
        let prompt = build_context(session, tools, context_cfg);
        let decision_res = model.complete(&prompt);
        let model_duration = model_start.elapsed();

        session.budget.increment_step();
        let step = session.budget.current_step;

        match decision_res {
            Ok(ref dec @ Decision::Final { ref text }) => {
                if verbose {
                    println!(
                        "  [Turn {step}] Model completed in {:.2}s -> Proposed Final Answer.",
                        model_duration.as_secs_f64()
                    );
                }

                // Gate 2: Evidence-based acceptance verification ("Proof over Prose")
                match verify_final(text) {
                    Ok(()) => {
                        record_event(
                            session,
                            &mut store,
                            EventKind::ModelDecision,
                            serde_json::to_value(dec).expect("Decision is always serializable"),
                        );
                        session.turns.push(Turn {
                            step,
                            decision: dec.clone(),
                            observation: None,
                        });
                        session.status = RunStatus::Completed;
                        return session.status;
                    }
                    Err(failure_reason) => {
                        session.budget.record_failure();
                        if verbose {
                            println!("  [Turn {step}] Acceptance check rejected completion: {failure_reason}");
                        }
                        let obs = format!("Completion rejected: {failure_reason}. Please resolve this before finishing.");
                        record_event(
                            session,
                            &mut store,
                            EventKind::ToolResult,
                            serde_json::json!({
                                "call_id": format!("rej-{step}"),
                                "observation": &obs,
                                "is_error": true
                            }),
                        );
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
                if verbose {
                    println!(
                        "  [Turn {step}] Model completed in {:.2}s -> ToolCall: {name}({arguments})",
                        model_duration.as_secs_f64()
                    );
                }
                record_event(
                    session,
                    &mut store,
                    EventKind::ModelDecision,
                    serde_json::to_value(dec).expect("Decision is always serializable"),
                );

                let tool_start = std::time::Instant::now();
                let (observation, is_error) = match execute_tool(name, arguments) {
                    Ok(obs) => (obs, false),
                    Err(err) => {
                        session.budget.record_failure();
                        (format!("Error executing {name}: {err}"), true)
                    }
                };
                let tool_duration = tool_start.elapsed();

                if verbose {
                    let first_line = observation.lines().next().unwrap_or("");
                    let preview = if first_line.len() > 80 {
                        let mut boundary = 80;
                        while boundary > 0 && !first_line.is_char_boundary(boundary) {
                            boundary -= 1;
                        }
                        format!("{}...", &first_line[..boundary])
                    } else {
                        first_line.to_string()
                    };
                    println!("  [Turn {step}] Tool '{name}' executed in {:.2?} -> {preview}", tool_duration);
                }

                record_event(
                    session,
                    &mut store,
                    EventKind::ToolResult,
                    serde_json::json!({
                        "call_id": call_id,
                        "observation": &observation,
                        "is_error": is_error
                    }),
                );

                session.turns.push(Turn {
                    step,
                    decision: dec.clone(),
                    observation: Some(observation),
                });
            }
            Err(ModelError::MalformedOutput(raw)) => {
                if verbose {
                    println!("  [Turn {step}] Model completed in {:.2}s with syntax error", model_duration.as_secs_f64());
                }
                session.budget.record_failure();
                let err_obs = format!("Syntax error: invalid JSON. Detail: {raw}");
                record_event(
                    session,
                    &mut store,
                    EventKind::ToolResult,
                    serde_json::json!({
                        "call_id": format!("err-{step}"),
                        "observation": &err_obs,
                        "is_error": true
                    }),
                );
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
                if verbose {
                    println!("  [Turn {step}] Model completed in {:.2}s with HTTP error: {msg}", model_duration.as_secs_f64());
                }
                session.budget.record_failure();
                let err_obs = format!("Network/API error: {msg}");
                record_event(
                    session,
                    &mut store,
                    EventKind::ToolResult,
                    serde_json::json!({
                        "call_id": format!("err-{step}"),
                        "observation": &err_obs,
                        "is_error": true
                    }),
                );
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

/// Minimal Inversion of Control execution loop (Session 1).
pub fn run<M, F>(session: &mut Session, model: &mut M, execute_tool: F) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    run_loop(
        session,
        model,
        &[],
        &ContextConfig::default(),
        None,
        execute_tool,
        |_| Ok(()),
        false,
    )
}

/// Execution loop augmented with append-only [`JsonlStore`] event logging (Session 1 & 2).
pub fn run_with_store<M, F>(
    session: &mut Session,
    model: &mut M,
    tools: &[ToolSpec],
    context_cfg: &ContextConfig,
    store: &mut JsonlStore,
    execute_tool: F,
) -> RunStatus
where
    M: Model,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    run_loop(
        session,
        model,
        tools,
        context_cfg,
        Some(store),
        execute_tool,
        |_| Ok(()),
        false,
    )
}

/// Production controller loop with evidence-based verification and dual latency tracking (Session 4).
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
    let mut plan = session.plan.take();
    let criteria = session.acceptance_criteria.clone();
    let status = run_loop(
        session,
        model,
        registry.specs(),
        context_cfg,
        Some(store),
        |name, args| {
            registry
                .dispatch_with_plan(name, args, granted_caps, computer, &mut plan)
                .map_err(|e| e.to_string())
        },
        |_text| match &criteria {
            AcceptanceCriteria::None => Ok(()),
            AcceptanceCriteria::FileContains { path, expected } => {
                match computer.read_file(path, None, None) {
                    Ok(c) if c.contains(expected) => Ok(()),
                    Ok(_) => Err(format!(
                        "Acceptance criteria failed: file '{path}' does not contain expected substring '{expected}'"
                    )),
                    Err(e) => Err(format!("Acceptance criteria failed: {e}")),
                }
            }
            AcceptanceCriteria::TestsMustPass => match computer.run_tests(None) {
                Ok(out) if out.exit_code == 0 => Ok(()),
                Ok(out) => Err(format!(
                    "Acceptance criteria failed: tests exited with code {}. Stderr: {}",
                    out.exit_code, out.stderr
                )),
                Err(e) => Err(format!("Acceptance criteria failed: {e}")),
            },
        },
        true,
    );
    session.plan = plan;
    status
}

