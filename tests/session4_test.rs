//! # Session 4 Test Suite: Long-Horizon Work, Proof Verification, and Benchmark Suite
//!
//! Verifies the long-horizon discipline and verification mechanics established in Session 4:
//! - "Proof over Prose": Evidence-based completion gates rejecting premature victory declarations.
//! - Surgical file editing invariants (existence and uniqueness).
//! - 100% pass rate across the full 10-task quantitative benchmark evaluation battery.

use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::context::ContextConfig;
use mini_harness::controller::run_with_verification;
use mini_harness::eval::run_evaluation;
use mini_harness::model::FakeModel;
use mini_harness::store::JsonlStore;
use mini_harness::tools::{Capability, ToolRegistry};
use mini_harness::types::{AcceptanceCriteria, Decision, RunStatus, Session};
use std::collections::HashSet;
use tempfile::tempdir;

/// Verifies "Proof over Prose": when a model prematurely proposes `Decision::Final`
/// before meeting acceptance criteria, the verification gate intercepts and rejects completion.
/// The model is forced to perform the required action (`edit_file`) before termination is permitted.
#[test]
fn test_evidence_based_completion_rejects_unverified_final() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    computer.write_file("status.py", "HEALTHY = False\n").unwrap();

    let mut caps = HashSet::new();
    caps.insert(Capability::ReadFile);
    caps.insert(Capability::EditFile);

    let mut store = JsonlStore::new(dir.path().join("evidence.jsonl")).unwrap();
    let mut session = Session::new("test-evidence", "Set HEALTHY to True", 5).with_acceptance(
        AcceptanceCriteria::FileContains {
            path: "status.py".to_string(),
            expected: "HEALTHY = True".to_string(),
        },
    );

    // Turn 1: Model prematurely claims it is done without making the change -> REJECTED!
    // Turn 2: Model applies the requested surgical edit
    // Turn 3: Model claims Final again -> ACCEPTED!
    let decisions = vec![
        Decision::Final {
            text: "All done, everything is healthy!".to_string(),
        },
        Decision::ToolCall {
            call_id: "e1".to_string(),
            name: "edit_file".to_string(),
            arguments: serde_json::json!({
                "path": "status.py",
                "target": "HEALTHY = False",
                "replacement": "HEALTHY = True"
            }),
        },
        Decision::Final {
            text: "Fixed and verified.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);
    let status = run_with_verification(
        &mut session,
        &mut model,
        &ToolRegistry::new(),
        &ContextConfig::default(),
        &mut store,
        &computer,
        &caps,
    );

    assert_eq!(status, RunStatus::Completed);
    assert_eq!(session.turns.len(), 3);

    // Turn 1 should record rejection evidence
    assert!(session.turns[0]
        .observation
        .as_ref()
        .unwrap()
        .contains("Completion rejected: Acceptance criteria failed"));

    // Verify file actually has the edit
    let content = computer.read_file("status.py", None, None).unwrap();
    assert_eq!(content.trim(), "HEALTHY = True");
}

/// Verifies that surgical editing fails safely with an informative error
/// if the target substring does not exist in the destination file.
#[test]
fn test_edit_file_rejects_missing_target() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    computer.write_file("code.rs", "fn hello() {}\n").unwrap();

    let res = computer.edit_file("code.rs", "non_existent_target", "new_code");
    assert!(res.is_err());
    let err = res.unwrap_err();
    assert!(err.to_string().contains("not found in 'code.rs'"));
}

/// Executes the complete 10-task benchmark suite and asserts 100% pass rate (10/10).
#[test]
fn test_10_task_benchmark_evaluation_suite() {
    let report = run_evaluation();
    assert_eq!(report.total_tasks, 10);
    assert_eq!(report.passed_tasks, 10, "All 10 benchmark tasks must pass");
    assert_eq!(report.failed_tasks, 0);
}
