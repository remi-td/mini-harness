use mini_harness::context::ContextConfig;
use mini_harness::controller::run_with_store;
use mini_harness::model::FakeModel;
use mini_harness::store::{replay_session, JsonlStore};
use mini_harness::tools::ToolRegistry;
use mini_harness::types::{Decision, RunStatus, Session};
use tempfile::tempdir;

fn main() {
    println!("=== Mini-Harness: Session 3 Demo (State & Context) ===\n");

    let temp_dir = tempdir().expect("Failed to create tempdir");
    let log_file = temp_dir.path().join("session_audit.jsonl");

    println!("Audit log path: {:?}", log_file);

    let mut store = JsonlStore::new(&log_file).expect("Failed to init store");
    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig {
        max_recent_turns: 2,
    };

    let mut session = Session::new(
        "sess-3",
        "Investigate broken endpoint in routes.rs and explain the fix",
        5,
    );

    let decisions = vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "search_text".to_string(),
            arguments: serde_json::json!({ "query": "500 Internal Server Error" }),
        },
        Decision::ToolCall {
            call_id: "c2".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({ "path": "routes.rs", "start_line": 40, "end_line": 45 }),
        },
        Decision::Final {
            text: "Root cause found: missing unwrap handler on line 42 in routes.rs.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);

    let status = run_with_store(
        &mut session,
        &mut model,
        registry.specs(),
        &context_cfg,
        &mut store,
        |name, args| {
            println!("  [Dispatch] {name}({args})");
            match name {
                "search_text" => Ok("routes.rs:42: return StatusCode::INTERNAL_SERVER_ERROR;".to_string()),
                "read_file" => Ok("40: match query() {\n41:   Ok(v) => Ok(v),\n42:   Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,\n43: };".to_string()),
                _ => Err("tool not found".to_string()),
            }
        },
    );

    println!("\nSession execution finished with status: {:?}", status);

    // Read raw JSONL events from disk
    let stored_events = JsonlStore::read_events(&log_file).expect("Failed to read events");
    println!("Total events persisted to JSONL: {}", stored_events.len());

    println!("\nPersisted Event Stream:");
    for e in &stored_events {
        println!("  [Event #{} | {:?}] payload: {}", e.id, e.kind, e.payload);
    }

    // Demonstrate deterministic replay
    println!("\nReplaying session from JSONL log...");
    let replayed = replay_session(&stored_events).expect("Replay failed");

    println!("Replayed Session Task: {}", replayed.task);
    println!("Replayed Session Status: {:?}", replayed.status);
    println!("Replayed Session Turns count: {}", replayed.turns.len());

    assert_eq!(replayed.turns.len(), session.turns.len());
    assert_eq!(replayed.status, RunStatus::Completed);

    println!("\nSession 3 demo completed successfully with 100% replay fidelity!");
}
