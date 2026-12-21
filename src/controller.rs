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
use crate::context::{build_messages, ContextConfig};
use crate::model::{Model, ModelError};
use crate::store::JsonlStore;
use crate::tools::{Capability, ToolRegistry, ToolSpec};
use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};
use std::collections::HashSet;

/// A shared cap on simultaneous inference calls in a session tree.
#[derive(Clone, Default)]
pub(crate) struct ModelSlots(std::sync::Arc<std::sync::Mutex<usize>>);

struct ModelSlot(ModelSlots);

impl Drop for ModelSlot {
    fn drop(&mut self) {
        if let Ok(mut active) = self.0.0.lock() { *active -= 1; }
    }
}

impl ModelSlots {
    fn acquire(&self, cancellation: &std::sync::atomic::AtomicBool, deadline: Option<u64>) -> Option<ModelSlot> {
        loop {
            if cancellation.load(std::sync::atomic::Ordering::Relaxed) || deadline.is_some_and(|d|now_ms() >= d) { return None; }
            {
                let mut active = self.0.lock().ok()?;
                if *active < 4 {
                    *active += 1;
                    return Some(ModelSlot(self.clone()));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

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
) -> bool {
    let event = Event {
        id: session.events.len() as u64 + 1,
        timestamp_ms: now_ms(),
        kind,
        payload,
    };
    if let Some(s) = store {
        if s.append(&event).is_err() { session.status = RunStatus::Failed; return false; }
    }
    session.events.push(event);
    true
}

/// Records a model error as both a ToolResult event and a synthetic error turn.
fn record_error_turn(
    session: &mut Session,
    store: &mut Option<&mut JsonlStore>,
    step: usize,
    name: &str,
    observation: String,
    err_payload: serde_json::Value,
) {
    session.budget.record_failure();
    let decision = Decision::tool_call(format!("err-{step}"), name, err_payload);
    if !record_event(session, store, EventKind::ModelDecision, serde_json::to_value(&decision).expect("serializable decision")) { return; }
    record_event(
        session,
        store,
        EventKind::ToolResult,
        serde_json::json!({
            "call_id": format!("err-{step}"),
            "observation": &observation,
            "is_error": true
        }),
    );
    session.turns.push(Turn {
        step,
        decision,
        observation: Some(observation),
    });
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
    cancellation: &std::sync::atomic::AtomicBool,
    slots: &ModelSlots,
) -> RunStatus
where
    M: Model + ?Sized,
    E: FnMut(&mut Session, &mut M, &str, &serde_json::Value) -> Result<String, String>,
    V: FnMut(&str) -> Result<(), String>,
{
    // Refuse to append a new trajectory to an unrelated or modified journal.
    if let Some(ref s) = store {
        match JsonlStore::read_events(s.path()) {
            Ok(events) if events.is_empty() && session.events.len() == 1 => {},
            Ok(events) if events == session.events && session.events.len() > 1 => {},
            _ => { session.status = RunStatus::Failed; return session.status; }
        }
    }
    let model_id = model.identity();
    if session.model_id.as_ref().is_some_and(|saved|saved != &model_id) {
        session.status = RunStatus::Failed;
        return session.status;
    }
    session.model_id = Some(model_id);
    // Bind a deadline at instantiation. Descendants inherit the same value.
    if session.deadline_ms.is_none() {
        session.deadline_ms = Some(now_ms().saturating_add(120_000));
    }
    // Record initial Task declaration event if fresh session
    if session.events.len() == 1 && session.status == RunStatus::Running {
        session.events[0].timestamp_ms = now_ms();
        session.events[0].payload = serde_json::json!({"task":session.task,"id":session.id,"budget":session.budget,"acceptance":session.acceptance_criteria,"plan":session.plan,"authority":session.authority,"context_steps":session.context_steps,"deadline_ms":session.deadline_ms,"model_id":session.model_id});
        if let Some(task_event) = session.events.first() {
            if task_event.kind == EventKind::Task {
                if let Some(ref mut s) = store {
                    if s.append(task_event).is_err() { session.status = RunStatus::Failed; return session.status; }
                }
            }
        }
    }

    while session.status == RunStatus::Running {
        if cancellation.load(std::sync::atomic::Ordering::Relaxed) || session.deadline_ms.is_some_and(|deadline| now_ms() >= deadline) {
            session.status = RunStatus::Failed;
            record_event(session, &mut store, EventKind::Status, serde_json::json!({"status":"Failed","reason":"cancelled or deadline expired"}));
            return session.status;
        }
        // Gate 1: Stopping rules (step count & failure thresholds)
        if session.budget.is_exhausted() {
            session.status = RunStatus::BudgetExhausted;
            record_event(
                session,
                &mut store,
                EventKind::Status,
                serde_json::json!({ "status": "BudgetExhausted", "budget": session.budget }),
            );
            return session.status;
        }

        if verbose {
            println!("  [Turn {}] Requesting model decision...", session.budget.current_step + 1);
        }

        let model_start = std::time::Instant::now();
        let messages = build_messages(session, tools, context_cfg);
        if messages.iter().map(|message| message.content.len()).sum::<usize>() > 64 * 1024 {
            session.status = RunStatus::Failed;
            record_event(session,&mut store,EventKind::Status,serde_json::json!({"status":"Failed","reason":"context exceeds 64 KiB"}));
            return session.status;
        }
        let Some(slot) = slots.acquire(cancellation, session.deadline_ms) else {
            session.status = RunStatus::Failed;
            record_event(session,&mut store,EventKind::Status,serde_json::json!({"status":"Failed","reason":"inference slot cancelled or deadline expired"}));
            return session.status;
        };
        session.budget.increment_step();
        if !record_event(session, &mut store, EventKind::ModelRequest, serde_json::json!({"budget":session.budget})) { return session.status; }
        let remaining = std::time::Duration::from_millis(session.deadline_ms.unwrap_or_else(now_ms).saturating_sub(now_ms()));
        let decision_res = model.complete(&messages, tools, remaining).and_then(|completion| {
            record_event(session, &mut store, EventKind::Usage, serde_json::to_value(completion.usage).expect("serializable usage"));
            completion.decision
        });
        drop(slot);
        let model_duration = model_start.elapsed();

        if session.status != RunStatus::Running { return session.status; }
        if cancellation.load(std::sync::atomic::Ordering::Relaxed) || session.deadline_ms.is_some_and(|deadline| now_ms() >= deadline) {
            session.status = RunStatus::Failed;
            record_event(session, &mut store, EventKind::Status, serde_json::json!({"status":"Failed","reason":"cancelled or deadline expired","budget":session.budget}));
            return session.status;
        }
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
                        if cancellation.load(std::sync::atomic::Ordering::Relaxed) || session.deadline_ms.is_some_and(|deadline| now_ms() >= deadline) {
                            session.status=RunStatus::Failed;
                            record_event(session,&mut store,EventKind::Status,serde_json::json!({"status":"Failed","reason":"cancelled or deadline expired during verification"}));
                            return session.status;
                        }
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
                        if session.status == RunStatus::Running {
                            if record_event(session, &mut store, EventKind::Final, serde_json::json!({"text": text})) {
                                session.status = RunStatus::Completed;
                            }
                        }
                        return session.status;
                    }
                    Err(failure_reason) => {
                        if verbose {
                            println!("  [Turn {step}] Acceptance check rejected completion: {failure_reason}");
                        }
                        record_error_turn(session, &mut store, step,
                            "completion_rejected",
                            format!("Completion rejected: {failure_reason}. Please resolve this before finishing."),
                            serde_json::json!({ "reason": failure_reason }),
                        );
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
                if !record_event(
                    session,
                    &mut store,
                    EventKind::ModelDecision,
                    serde_json::to_value(dec).expect("Decision is always serializable"),
                ) { return session.status; }
                if !record_event(session, &mut store, EventKind::ToolCall,
                    serde_json::json!({"call_id":call_id})) { return session.status; }

                let tool_start = std::time::Instant::now();
                let (observation, is_error) = match execute_tool(session, model, name, arguments) {
                    Ok(obs) => (obs, false),
                    Err(err) => {
                        session.budget.record_failure();
                        (format!("Error executing {name}: {err}"), true)
                    }
                };
                let tool_duration = tool_start.elapsed();
                let unresolved = is_error && observation.contains("unresolved_effect:");

                if verbose {
                    let first_line = observation.lines().next().unwrap_or("");
                    let preview = match first_line.char_indices().nth(80) {
                        Some((idx, _)) => format!("{}...", &first_line[..idx]),
                        None => first_line.to_string(),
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
                        "is_error": is_error,
                        "unresolved": unresolved,
                        "budget": session.budget,
                        "plan": session.plan,
                        "context_steps": session.context_steps
                    }),
                );

                session.turns.push(Turn {
                    step,
                    decision: dec.clone(),
                    observation: Some(observation),
                });
                if unresolved {
                    session.status = RunStatus::Failed;
                    record_event(session,&mut store,EventKind::Status,serde_json::json!({"status":"Failed","reason":"unresolved external effect"}));
                    return session.status;
                }
            }
            Err(ModelError::MalformedOutput(raw)) => {
                if verbose {
                    println!("  [Turn {step}] Model completed in {:.2}s with syntax error", model_duration.as_secs_f64());
                }
                record_error_turn(session, &mut store, step,
                    "invalid_syntax",
                    format!("Syntax error: invalid JSON. Detail: {raw}"),
                    serde_json::json!({ "raw": raw }),
                );
            }
            Err(ModelError::Http(msg)) => {
                if verbose {
                    println!("  [Turn {step}] Model completed in {:.2}s with HTTP error: {msg}", model_duration.as_secs_f64());
                }
                record_error_turn(session, &mut store, step,
                    "api_error",
                    format!("Network/API error: {msg}"),
                    serde_json::json!({ "error": msg }),
                );
            }
            Err(ModelError::Configuration(_) | ModelError::ExhaustedOutputs) => {
                session.status = RunStatus::Failed;
                record_event(session, &mut store, EventKind::Status, serde_json::json!({"status":"Failed","budget":session.budget}));
                return session.status;
            }
        }
    }

    session.status
}

/// Minimal Inversion of Control execution loop (Session 1).
pub fn run<M, F>(session: &mut Session, model: &mut M, mut execute_tool: F) -> RunStatus
where
    M: Model + ?Sized,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    run_loop(
        session,
        model,
        &[],
        &ContextConfig::default(),
        None,
        |_, _, name, args| execute_tool(name, args),
        |_| Ok(()),
        false,
        &std::sync::atomic::AtomicBool::new(false),
        &ModelSlots::default(),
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
    M: Model + ?Sized,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
{
    run_with_proof(session,model,tools,context_cfg,store,execute_tool, |_| Ok(()))
}

/// Run the shared controller with a domain-specific independent verifier.
pub fn run_with_proof<M, F, V>(
    session: &mut Session,
    model: &mut M,
    tools: &[ToolSpec],
    context_cfg: &ContextConfig,
    store: &mut JsonlStore,
    mut execute_tool: F,
    verify: V,
) -> RunStatus
where
    M: Model + ?Sized,
    F: FnMut(&str, &serde_json::Value) -> Result<String, String>,
    V: FnMut(&str) -> Result<(), String>,
{
    run_loop(
        session,
        model,
        tools,
        context_cfg,
        Some(store),
        |_, _, name, args| execute_tool(name, args),
        verify,
        false,
        &std::sync::atomic::AtomicBool::new(false),
        &ModelSlots::default(),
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
    M: Model + ?Sized,
    C: Computer,
{

    run_child(session, model, registry, context_cfg, store, computer, granted_caps, 0, &std::sync::atomic::AtomicBool::new(false), &ModelSlots::default())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_child<M: Model + ?Sized, C: Computer>(
    session: &mut Session, model: &mut M, registry: &ToolRegistry, context_cfg: &ContextConfig,
    store: &mut JsonlStore, computer: &C, granted_caps: &HashSet<Capability>,
    depth: usize, cancellation: &std::sync::atomic::AtomicBool, slots: &ModelSlots,
) -> RunStatus {
    let criteria = session.acceptance_criteria.clone();
    let deadline = *session.deadline_ms.get_or_insert_with(||now_ms().saturating_add(120_000));
    let remaining = || std::time::Duration::from_millis(deadline.saturating_sub(now_ms()));
    let mut sorted_caps = granted_caps.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>();
    sorted_caps.sort();
    let authority = serde_json::json!({"capabilities":sorted_caps,"workspace":computer.root(),"depth":depth});
    if session.authority.as_ref().is_some_and(|saved| saved != &authority) {
        session.status = RunStatus::Failed;
        return session.status;
    }
    session.authority = Some(authority);
    let visible_tools: Vec<_> = registry.specs().iter().filter(|tool| granted_caps.contains(&tool.required_capability) || tool.name == "context").cloned().collect();
    let children = std::cell::RefCell::new(crate::delegation::Children::new(store.path().with_extension("children"), depth));
    run_loop(
        session, model, &visible_tools, context_cfg, Some(store),
        |session, model, name, args| {
            if matches!(name, "spawn" | "launch_harness" | "status" | "join" | "cancel") {
                let result = children.borrow_mut().dispatch(cancellation, slots, session, model, name, args, granted_caps, computer.trusted_local_execution())?;
                if name == "join" {
                    if let Some(destination) = args["destination"].as_str() {
                        let evidence: serde_json::Value = serde_json::from_str(&result).map_err(|e|e.to_string())?;
                        let artifact = evidence["artifact"].as_str().ok_or("child did not return verified artifact")?;
                        registry.dispatch("write_file",&serde_json::json!({"path":destination,"content":artifact}),granted_caps,computer).map_err(|e|e.to_string())?;
                    }
                }
                Ok(result)
            } else if name == "context" {
                let steps = args["steps"].as_array().ok_or("steps must be an array")?;
                if steps.len() > context_cfg.max_recent_turns { return Err("context view exceeds limit".into()); }
                let selected = steps.iter().map(|s| s.as_u64().and_then(|n|usize::try_from(n).ok()).filter(|n| session.turns.iter().any(|t|t.step == *n)).ok_or("unknown step")).collect::<Result<Vec<_>,_>>()?;
                session.context_steps = Some(selected);
                Ok("Context view updated".into())
            } else {
                registry.dispatch_with_plan(name, args, granted_caps, &crate::computer::ControlledComputer{inner:computer,timeout:remaining(),cancel:cancellation}, &mut session.plan).map_err(|e| e.to_string())
            }
        },
        |_text| {
            if children.borrow().has_pending() { return Err("Join or cancel all children before completing".into()); }
            if matches!(criteria, crate::types::AcceptanceCriteria::TestsMustPass) && !granted_caps.contains(&Capability::RunTests) {
                return Err("test verification requires execution authority".into());
            }
            criteria.verify(&crate::computer::ControlledComputer{inner:computer,timeout:remaining(),cancel:cancellation})
        },
        true,
        cancellation,
        slots,
    )
}
