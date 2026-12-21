//! # Session 3 Test Suite: State, Persistence, and Event Sourcing
//!
//! Verifies the durable state and replay mechanics established in Session 3:
//! - Append-only JSONL event logging with immediate flushing.
//! - Event-sourcing deterministic fold: $\text{Session} = \mathrm{fold}(\text{Events})$.
//! - Failure budget enforcement halting runs on excessive tool errors.
//! - Crash recovery and resumption: recovering session state mid-flight and continuing to completion.

use mini_harness::context::ContextConfig;
use mini_harness::controller::run_with_store;
use mini_harness::model::FakeModel;
use mini_harness::store::{replay_session, JsonlStore};
use mini_harness::tools::ToolRegistry;
use mini_harness::types::{Budget, Decision, Event, EventKind, RunStatus, Session};
use tempfile::tempdir;

/// Verifies that serializing an execution trajectory into JSONL events on disk
/// and replaying them with `replay_session` reconstructs an identical `Session` state.
#[test]
fn test_jsonl_append_and_replay_identity() {
    let dir = tempdir().unwrap();
    let log_path = dir.path().join("events.jsonl");

    let mut store = JsonlStore::new(&log_path).unwrap();
    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig::default();

    let mut session = Session::new("replay-test", "Find the api token", 5);

    let decisions = vec![
        Decision::tool_call("c1", "search_text", serde_json::json!({ "query": "TOKEN" })),
        Decision::final_answer("Found token: ABC-123"),
    ];
    let mut model = FakeModel::from_decisions(decisions);

    let status = run_with_store(
        &mut session,
        &mut model,
        registry.specs(),
        &context_cfg,
        &mut store,
        |name, _args| {
            if name == "search_text" {
                Ok(".env:1: TOKEN=ABC-123".to_string())
            } else {
                Err("unknown tool".to_string())
            }
        },
    );

    assert_eq!(status, RunStatus::Completed);
    assert_eq!(session.turns.len(), 2);

    // Now read the raw JSONL events from disk
    let stored_events = JsonlStore::read_events(&log_path).unwrap();
    assert!(!stored_events.is_empty());

    // Replay session from disk events (deterministic fold)
    let replayed = replay_session(&stored_events).unwrap();

    assert_eq!(replayed.task, session.task);
    assert_eq!(replayed.status, RunStatus::Completed);
    assert_eq!(replayed.turns.len(), session.turns.len());
    assert_eq!(replayed.turns[0].decision, session.turns[0].decision);
    assert_eq!(replayed.turns[0].observation, session.turns[0].observation);
    assert_eq!(replayed.turns[1].decision, session.turns[1].decision);
}

/// Verifies that consecutive tool execution failures increment the failure budget
/// and cleanly halt the loop with `RunStatus::BudgetExhausted` when the threshold is hit.
#[test]
fn test_budget_exhaustion_on_excessive_failures() {
    let dir = tempdir().unwrap();
    let log_path = dir.path().join("failures.jsonl");
    let mut store = JsonlStore::new(&log_path).unwrap();
    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig::default();

    // Budget allows 10 steps but only 2 tool failures
    let mut session = Session::new("failure-test", "Keep failing", 10);
    session.budget = Budget::with_limits(10, 2);

    let decisions = vec![
        Decision::tool_call("f1", "bad_tool", serde_json::json!({})),
        Decision::tool_call("f2", "bad_tool", serde_json::json!({})),
        Decision::tool_call("f3", "bad_tool", serde_json::json!({})),
    ];
    let mut model = FakeModel::from_decisions(decisions);

    let status = run_with_store(
        &mut session,
        &mut model,
        registry.specs(),
        &context_cfg,
        &mut store,
        |_name, _args| Err("Tool does not exist".to_string()),
    );

    assert_eq!(status, RunStatus::BudgetExhausted);
    assert_eq!(session.budget.failure_count, 2);
}

/// Verifies crash recovery and session resumption:
/// Simulates an interrupted session by reading an on-disk event stream, folding it into
/// active state, and continuing execution to a clean finish without duplicating steps.
#[test]
fn test_interrupted_session_resumption() {
    let dir = tempdir().unwrap();
    let log_path = dir.path().join("resume.jsonl");

    // Use a real synced prefix. Never fabricate missing authority or counters.
    let mut original = Session::new("recover", "Resume after crash", 4);
    let mut script = FakeModel::from_decisions(vec![
        Decision::tool_call("c1", "read_file", serde_json::json!({"path":"notes.txt"})),
        Decision::final_answer("finished"),
    ]);
    let mut source = JsonlStore::new(dir.path().join("source.jsonl")).unwrap();
    run_with_store(
        &mut original,
        &mut script,
        ToolRegistry::new().specs(),
        &ContextConfig::default(),
        &mut source,
        |_, _| Ok("Step 1 complete.".into()),
    );
    let mut events = original.events;
    let end = events
        .iter()
        .position(|e| e.kind == EventKind::ToolResult)
        .unwrap();
    events.truncate(end + 1);
    let mut invalid = events.clone();
    invalid.push(Event {
        id: invalid.len() as u64 + 1,
        timestamp_ms: 0,
        kind: EventKind::Final,
        payload: serde_json::json!({}),
    });
    assert!(replay_session(&invalid).is_err());
    assert!(replay_session(&invalid[..1]).is_ok());
    invalid[0].payload = serde_json::json!({"task":"legacy"});
    assert!(replay_session(&invalid[..1]).is_err());
    let mut store = JsonlStore::new(&log_path).unwrap();
    for e in &events {
        store.append(e).unwrap();
    }

    // Now re-open and replay the session state
    let loaded_events = JsonlStore::read_events(&log_path).unwrap();
    let mut resumed_session = replay_session(&loaded_events).unwrap();
    assert_eq!(resumed_session.status, RunStatus::Running);
    assert_eq!(resumed_session.turns.len(), 1);

    let mut altered = resumed_session.clone();
    altered.budget.max_steps += 1;
    assert_eq!(
        run_with_store(
            &mut altered,
            &mut FakeModel::default(),
            ToolRegistry::new().specs(),
            &ContextConfig::default(),
            &mut store,
            |_, _| panic!()
        ),
        RunStatus::Failed
    );
    assert_eq!(JsonlStore::read_events(&log_path).unwrap(), events);

    // Provide model with the next decision to finish the task
    let remaining_decisions = vec![Decision::final_answer("Task completed after resumption.")];
    let mut model = FakeModel::from_decisions(remaining_decisions);

    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig::default();

    let status = run_with_store(
        &mut resumed_session,
        &mut model,
        registry.specs(),
        &context_cfg,
        &mut store,
        |_name, _args| Ok("ok".to_string()),
    );

    assert_eq!(status, RunStatus::Completed);
    assert_eq!(resumed_session.turns.len(), 2);
    assert!(matches!(
        resumed_session.turns[1].decision,
        Decision::Final { .. }
    ));
}
