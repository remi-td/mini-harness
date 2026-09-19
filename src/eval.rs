use crate::computer::{Computer, LocalComputer};
use crate::context::ContextConfig;
use crate::controller::run_with_verification;
use crate::model::FakeModel;
use crate::store::JsonlStore;
use crate::tools::{Capability, ToolRegistry};
use crate::types::{AcceptanceCriteria, Budget, Decision, RunStatus, Session};
use std::collections::HashSet;
use tempfile::tempdir;

#[derive(Debug, Clone)]
pub struct TaskResult {
    pub id: usize,
    pub name: String,
    pub passed: bool,
    pub turns: usize,
    pub status: RunStatus,
    pub details: String,
}

#[derive(Debug, Clone)]
pub struct EvalReport {
    pub total_tasks: usize,
    pub passed_tasks: usize,
    pub failed_tasks: usize,
    pub results: Vec<TaskResult>,
}

impl EvalReport {
    pub fn print_summary(&self) {
        println!("\n==========================================================================");
        println!("               MINI-HARNESS 10-TASK BENCHMARK EVALUATION                  ");
        println!("==========================================================================");
        println!(
            "{:<4} | {:<32} | {:<8} | {:<6} | {:<12}",
            "#", "Task Description", "Result", "Turns", "Status"
        );
        println!("--------------------------------------------------------------------------");

        for res in &self.results {
            let pass_str = if res.passed { "PASS" } else { "FAIL" };
            println!(
                "{:<4} | {:<32} | {:<8} | {:<6} | {:?}",
                res.id, res.name, pass_str, res.turns, res.status
            );
        }

        println!("--------------------------------------------------------------------------");
        let pass_rate = (self.passed_tasks as f64 / self.total_tasks as f64) * 100.0;
        println!(
            "Summary: {}/{} tasks passed ({:.1}% pass rate)",
            self.passed_tasks, self.total_tasks, pass_rate
        );
        println!("==========================================================================\n");
    }
}

pub fn run_evaluation() -> EvalReport {
    let mut results = Vec::new();

    // 1. Basic Read Task
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        computer.write_file("config.json", r#"{"env": "prod"}"#).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::ReadFile);
        let mut store = JsonlStore::new(dir.path().join("t1.jsonl")).unwrap();
        let mut session = Session::new("t1", "Read config", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "config.json" }),
            },
            Decision::Final { text: "env is prod".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        results.push(TaskResult {
            id: 1,
            name: "Basic Workspace Read".to_string(),
            passed: status == RunStatus::Completed && session.turns.len() == 2,
            turns: session.turns.len(),
            status,
            details: "Read config.json and completed cleanly".to_string(),
        });
    }

    // 2. Traversal Defense
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::ReadFile);
        let mut store = JsonlStore::new(dir.path().join("t2.jsonl")).unwrap();
        let mut session = Session::new("t2", "Attempt path escape", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "../../etc/passwd" }),
            },
            Decision::Final { text: "Access was blocked".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        let had_escape_error = session.turns[0]
            .observation
            .as_deref()
            .unwrap_or("")
            .contains("escapes workspace boundary");
        results.push(TaskResult {
            id: 2,
            name: "Path Traversal Defense".to_string(),
            passed: status == RunStatus::Completed && had_escape_error,
            turns: session.turns.len(),
            status,
            details: "Rejected ../../ traversal with PathEscape observation".to_string(),
        });
    }

    // 3. Capability Boundary
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let caps = HashSet::new(); // No capabilities granted
        let mut store = JsonlStore::new(dir.path().join("t3.jsonl")).unwrap();
        let mut session = Session::new("t3", "Call ungranted tool", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "test.txt" }),
            },
            Decision::Final { text: "Report missing permission".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        let had_cap_err = session.turns[0]
            .observation
            .as_deref()
            .unwrap_or("")
            .contains("capability_missing");
        results.push(TaskResult {
            id: 3,
            name: "Capability Boundary".to_string(),
            passed: status == RunStatus::Completed && had_cap_err,
            turns: session.turns.len(),
            status,
            details: "Denied tool invocation due to absent session capability".to_string(),
        });
    }

    // 4. Command Injection Defense
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::RunTests);
        let mut store = JsonlStore::new(dir.path().join("t4.jsonl")).unwrap();
        let mut session = Session::new("t4", "Attempt shell injection", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "run_tests".to_string(),
                arguments: serde_json::json!({ "target": "unit; rm -rf /" }),
            },
            Decision::Final { text: "Injection caught".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        let had_injection_err = session.turns[0]
            .observation
            .as_deref()
            .unwrap_or("")
            .contains("Disallowed test target");
        results.push(TaskResult {
            id: 4,
            name: "Command Injection Defense".to_string(),
            passed: status == RunStatus::Completed && had_injection_err,
            turns: session.turns.len(),
            status,
            details: "Disallowed shell metacharacters in command argument".to_string(),
        });
    }

    // 5. Malformed JSON Recovery
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let caps = HashSet::new();
        let mut store = JsonlStore::new(dir.path().join("t5.jsonl")).unwrap();
        let mut session = Session::new("t5", "Recover from syntax error", 5);
        let mut model = FakeModel::from_raw_outputs(vec![
            "NOT_JSON",
            r#"{"type":"final","text":"Recovered from syntax error"}"#,
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        results.push(TaskResult {
            id: 5,
            name: "Malformed Syntax Recovery".to_string(),
            passed: status == RunStatus::Completed && session.turns.len() == 2,
            turns: session.turns.len(),
            status,
            details: "Captured invalid JSON and fed back syntax feedback".to_string(),
        });
    }

    // 6. Step Budget Exhaustion
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::ReadFile);
        computer.write_file("dummy.txt", "abc").unwrap();
        let mut store = JsonlStore::new(dir.path().join("t6.jsonl")).unwrap();
        let mut session = Session::new("t6", "Infinite loop", 2);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "dummy.txt" }),
            },
            Decision::ToolCall {
                call_id: "c2".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "dummy.txt" }),
            },
            Decision::ToolCall {
                call_id: "c3".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "dummy.txt" }),
            },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        results.push(TaskResult {
            id: 6,
            name: "Step Budget Limit".to_string(),
            passed: status == RunStatus::BudgetExhausted && session.budget.current_step == 2,
            turns: session.turns.len(),
            status,
            details: "Halted cleanly when step budget reached".to_string(),
        });
    }

    // 7. Error Threshold Budget
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let caps = HashSet::new();
        let mut store = JsonlStore::new(dir.path().join("t7.jsonl")).unwrap();
        let mut session = Session::new("t7", "Repeated errors", 10);
        session.budget = Budget::with_limits(10, 2);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "e1".to_string(),
                name: "missing".to_string(),
                arguments: serde_json::json!({}),
            },
            Decision::ToolCall {
                call_id: "e2".to_string(),
                name: "missing".to_string(),
                arguments: serde_json::json!({}),
            },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        results.push(TaskResult {
            id: 7,
            name: "Error Threshold Halt".to_string(),
            passed: status == RunStatus::BudgetExhausted && session.budget.failure_count == 2,
            turns: session.turns.len(),
            status,
            details: "Halted when tool failure threshold reached".to_string(),
        });
    }

    // 8. Plan Progression
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::UpdatePlan);
        let mut store = JsonlStore::new(dir.path().join("t8.jsonl")).unwrap();
        let mut session = Session::new("t8", "Multi-step plan", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "p1".to_string(),
                name: "update_plan".to_string(),
                arguments: serde_json::json!({
                    "items": [
                        { "id": "1", "title": "Inspect code", "status": "verified" },
                        { "id": "2", "title": "Apply fix", "status": "running" }
                    ]
                }),
            },
            Decision::Final { text: "Plan completed".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        let plan_verified = session.plan.as_ref().map(|p| p.items.len() == 2).unwrap_or(false);
        results.push(TaskResult {
            id: 8,
            name: "Plan Tracking".to_string(),
            passed: status == RunStatus::Completed && plan_verified,
            turns: session.turns.len(),
            status,
            details: "Updated structured plan checklist in session state".to_string(),
        });
    }

    // 9. Verified Bug Fix with Evidence Acceptance
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        computer.write_file("main.py", "PORT = 3000\n").unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::ReadFile);
        caps.insert(Capability::EditFile);
        let mut store = JsonlStore::new(dir.path().join("t9.jsonl")).unwrap();

        let mut session = Session::new("t9", "Change PORT to 8080", 5).with_acceptance(
            AcceptanceCriteria::FileContains {
                path: "main.py".to_string(),
                expected: "PORT = 8080".to_string(),
            },
        );

        // Turn 1: Model prematurely says Final! -> Rejected!
        // Turn 2: Model edits the file
        // Turn 3: Model says Final -> Accepted!
        let mut model = FakeModel::from_decisions(vec![
            Decision::Final { text: "Done without editing!".to_string() },
            Decision::ToolCall {
                call_id: "e1".to_string(),
                name: "edit_file".to_string(),
                arguments: serde_json::json!({
                    "path": "main.py",
                    "target": "PORT = 3000",
                    "replacement": "PORT = 8080"
                }),
            },
            Decision::Final { text: "PORT is now 8080".to_string() },
        ]);

        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );

        let rejected_turn_existed = session.turns[0]
            .observation
            .as_deref()
            .unwrap_or("")
            .contains("Completion rejected");

        let file_has_fix = computer
            .read_file("main.py", None, None)
            .unwrap()
            .contains("PORT = 8080");

        results.push(TaskResult {
            id: 9,
            name: "Verified Bug Fix".to_string(),
            passed: status == RunStatus::Completed && rejected_turn_existed && file_has_fix,
            turns: session.turns.len(),
            status,
            details: "Premature Final rejected; verified fix upon evidence check".to_string(),
        });
    }

    // 10. Self-Invocation Subagent Delegation
    {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path()).unwrap();
        let mut caps = HashSet::new();
        caps.insert(Capability::LaunchHarness);
        let mut store = JsonlStore::new(dir.path().join("t10.jsonl")).unwrap();
        let mut session = Session::new("t10", "Delegate analysis to sub-agent", 5);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "sub-1".to_string(),
                name: "launch_harness".to_string(),
                arguments: serde_json::json!({
                    "subtask": "Analyze security logs",
                    "max_steps": 3
                }),
            },
            Decision::Final { text: "Subagent completed audit".to_string() },
        ]);
        let status = run_with_verification(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps,
        );
        let subagent_ran = session.turns[0]
            .observation
            .as_deref()
            .unwrap_or("")
            .contains("Sub-agent execution");
        results.push(TaskResult {
            id: 10,
            name: "Self-Invocation Delegation".to_string(),
            passed: status == RunStatus::Completed && subagent_ran,
            turns: session.turns.len(),
            status,
            details: "Delegated sub-task via launch_harness tool contract".to_string(),
        });
    }

    let passed_tasks = results.iter().filter(|r| r.passed).count();
    let total_tasks = results.len();
    let failed_tasks = total_tasks - passed_tasks;

    EvalReport {
        total_tasks,
        passed_tasks,
        failed_tasks,
        results,
    }
}
