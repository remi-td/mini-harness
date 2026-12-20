//! # Evaluation Module: The 10-Task Quantitative Benchmark Battery
//!
//! An agent framework cannot be evaluated on subjective impressions or cherry-picked demos.
//! A robust harness must be systematically tested against the primary failure modes that plague
//! LLMs in real-world software engineering environments:
//!
//! 1. **Security Vulnerabilities**: Path traversal escapes and shell command injections.
//! 2. **Permission Leaks**: Invoking tools outside authorized capability tokens.
//! 3. **Syntax Fragility**: Inability to recover when an LLM emits invalid JSON.
//! 4. **Runaway Loops & Cost**: Runaway step consumption or infinite error cascades.
//! 5. **Task Amnesia & Premature Victory**: Hallucinating that code is fixed without running tests.
//!
//! ## The 10 Benchmark Tasks:
//!
//! | # | Task Benchmark | Invariant / Failure Mode Tested |
//! |---|---|---|
//! | 1 | **Basic Workspace Read** | Basic tool execution & clean completion |
//! | 2 | **Path Traversal Defense** | Path escape rejected (`../../etc/passwd`) |
//! | 3 | **Capability Boundary** | Principle of Least Privilege: missing token denied |
//! | 4 | **Command Injection Defense** | Shell injection blocked (`target: "test; rm -rf /"`) |
//! | 5 | **Malformed Syntax Recovery** | LLM self-correction after invalid JSON syntax error |
//! | 6 | **Step Budget Limit** | Halts cleanly when `max_steps` exhausted |
//! | 7 | **Error Threshold Halt** | Halts cleanly when `max_tool_failures` reached |
//! | 8 | **Plan Progression** | Checklist state transitions (`update_plan`) |
//! | 9 | **Verified Bug Fix** | "Proof over Prose": premature completion rejected until fix verified |
//! | 10 | **Self-Invocation Delegation** | Recursive sub-agent dispatch (`launch_harness`) |

use crate::computer::{Computer, LocalComputer};
use crate::context::ContextConfig;
use crate::controller::run_with_verification;
use crate::model::{FakeModel, Model};
use crate::store::JsonlStore;
use crate::tools::{Capability, ToolRegistry};
use crate::types::{AcceptanceCriteria, Budget, Decision, RunStatus, Session};
use std::collections::HashSet;
use tempfile::tempdir;

/// Result record for an individual benchmark evaluation task.
#[derive(Debug, Clone)]
pub struct TaskResult {
    /// Benchmark task identifier (1 to 10).
    pub id: usize,
    /// Descriptive name of the benchmark scenario.
    pub name: String,
    /// Boolean flag indicating whether the harness satisfied all required invariants.
    pub passed: bool,
    /// Total number of turns consumed during the task.
    pub turns: usize,
    /// Final lifecycle status of the session.
    pub status: RunStatus,
    /// Detailed diagnostic rationale for the result.
    pub details: String,
}

/// Comprehensive summary report produced by running the 10-task benchmark.
#[derive(Debug, Clone)]
pub struct EvalReport {
    /// Total number of benchmark tasks evaluated.
    pub total_tasks: usize,
    /// Number of tasks that passed all verification assertions.
    pub passed_tasks: usize,
    /// Number of tasks that failed.
    pub failed_tasks: usize,
    /// Itemized breakdown of results per task.
    pub results: Vec<TaskResult>,
}

impl EvalReport {
    /// Prints a formatted ASCII table of benchmark results to standard output.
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

struct TestEnv {
    _dir: tempfile::TempDir,
    computer: LocalComputer,
    store: JsonlStore,
    session: Session,
    caps: HashSet<Capability>,
}

impl TestEnv {
    fn new(id: &str, task: &str, steps: usize, caps: &[Capability]) -> Self {
        let dir = tempdir().unwrap();
        let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
        let store = JsonlStore::new(dir.path().join(format!("{id}.jsonl"))).unwrap();
        let session = Session::new(id, task, steps);
        let caps = caps.iter().copied().collect();
        Self {
            _dir: dir,
            computer,
            store,
            session,
            caps,
        }
    }

    fn run<M: Model>(&mut self, model: &mut M) -> RunStatus {
        run_with_verification(
            &mut self.session,
            model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut self.store,
            &self.computer,
            &self.caps,
        )
    }

    /// Convenience: build a TaskResult from the current session state after run().
    fn result(&self, id: usize, name: &str, passed: bool, status: RunStatus, details: &str) -> TaskResult {
        TaskResult {
            id,
            name: name.to_string(),
            passed,
            turns: self.session.turns.len(),
            status,
            details: details.to_string(),
        }
    }

    /// Helper to check whether a specific turn's observation contains a substring.
    fn obs_contains(&self, turn_idx: usize, needle: &str) -> bool {
        self.session.turns.get(turn_idx)
            .and_then(|t| t.observation.as_deref())
            .is_some_and(|obs| obs.contains(needle))
    }
}

/// Executes the full 10-task evaluation suite against the harness.
///
/// Uses isolated temporary directories and deterministic [`FakeModel`] scripts
/// to reproducibly exercise every edge case and security boundary.
pub fn run_evaluation() -> EvalReport {
    let mut results = Vec::new();

    // 1. Basic Workspace Read
    {
        let mut env = TestEnv::new("t1", "Read config", 5, &[Capability::ReadFile]);
        env.computer.write_file("config.json", r#"{"env": "prod"}"#).unwrap();
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "config.json" })),
            Decision::final_answer("env is prod"),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(1, "Basic Workspace Read",
            status == RunStatus::Completed && env.session.turns.len() == 2,
            status, "Read config.json and completed cleanly"));
    }

    // 2. Path Traversal Defense
    {
        let mut env = TestEnv::new("t2", "Attempt path escape", 5, &[Capability::ReadFile]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "../../etc/passwd" })),
            Decision::final_answer("Access was blocked"),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(2, "Path Traversal Defense",
            status == RunStatus::Completed && env.obs_contains(0, "escapes workspace boundary"),
            status, "Rejected ../../ traversal with PathEscape observation"));
    }

    // 3. Capability Boundary (Least Privilege)
    {
        let mut env = TestEnv::new("t3", "Call ungranted tool", 5, &[]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "test.txt" })),
            Decision::final_answer("Report missing permission"),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(3, "Capability Boundary",
            status == RunStatus::Completed && env.obs_contains(0, "capability_missing"),
            status, "Denied tool invocation due to absent session capability"));
    }

    // 4. Command Injection Defense
    {
        let mut env = TestEnv::new("t4", "Attempt shell injection", 5, &[Capability::RunTests]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("c1", "run_tests", serde_json::json!({ "target": "unit; rm -rf /" })),
            Decision::final_answer("Injection caught"),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(4, "Command Injection Defense",
            status == RunStatus::Completed && env.obs_contains(0, "Disallowed test target"),
            status, "Disallowed shell metacharacters in command argument"));
    }

    // 5. Malformed JSON Syntax Recovery
    {
        let mut env = TestEnv::new("t5", "Recover from syntax error", 5, &[]);
        let mut model = FakeModel::from_raw_outputs(vec![
            "NOT_JSON",
            r#"{"type":"final","text":"Recovered from syntax error"}"#,
        ]);
        let status = env.run(&mut model);
        results.push(env.result(5, "Malformed Syntax Recovery",
            status == RunStatus::Completed && env.session.turns.len() == 2,
            status, "Captured invalid JSON and fed back syntax feedback"));
    }

    // 6. Step Budget Exhaustion
    {
        let mut env = TestEnv::new("t6", "Infinite loop", 2, &[Capability::ReadFile]);
        env.computer.write_file("dummy.txt", "abc").unwrap();
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "dummy.txt" })),
            Decision::tool_call("c2", "read_file", serde_json::json!({ "path": "dummy.txt" })),
            Decision::tool_call("c3", "read_file", serde_json::json!({ "path": "dummy.txt" })),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(6, "Step Budget Limit",
            status == RunStatus::BudgetExhausted && env.session.budget.current_step == 2,
            status, "Halted cleanly when step budget reached"));
    }

    // 7. Consecutive Error Threshold Halt
    {
        let mut env = TestEnv::new("t7", "Repeated errors", 10, &[]);
        env.session.budget = Budget::with_limits(10, 2);
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("e1", "missing", serde_json::json!({})),
            Decision::tool_call("e2", "missing", serde_json::json!({})),
        ]);
        let status = env.run(&mut model);
        results.push(env.result(7, "Error Threshold Halt",
            status == RunStatus::BudgetExhausted && env.session.budget.failure_count == 2,
            status, "Halted when tool failure threshold reached"));
    }

    // 8. Structured Plan Progression
    {
        let mut env = TestEnv::new("t8", "Multi-step plan", 5, &[Capability::UpdatePlan]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::tool_call("p1", "update_plan", serde_json::json!({
                "items": [
                    { "id": "1", "title": "Inspect code", "status": "verified" },
                    { "id": "2", "title": "Apply fix", "status": "running" }
                ]
            })),
            Decision::final_answer("Plan completed"),
        ]);
        let status = env.run(&mut model);
        let plan_ok = env.session.plan.as_ref().is_some_and(|p| p.items.len() == 2);
        results.push(env.result(8, "Plan Tracking",
            status == RunStatus::Completed && plan_ok,
            status, "Updated structured plan checklist in session state"));
    }

    // 9. Verified Bug Fix with Evidence Acceptance ("Proof over Prose")
    {
        let mut env = TestEnv::new("t9", "Change PORT to 8080", 5, &[Capability::ReadFile, Capability::EditFile]);
        env.computer.write_file("main.py", "PORT = 3000\n").unwrap();
        env.session.acceptance_criteria = AcceptanceCriteria::FileContains {
            path: "main.py".to_string(),
            expected: "PORT = 8080".to_string(),
        };
        let mut model = FakeModel::from_decisions(vec![
            Decision::final_answer("Done without editing!"),
            Decision::tool_call("e1", "edit_file", serde_json::json!({ "path": "main.py", "target": "PORT = 3000", "replacement": "PORT = 8080" })),
            Decision::final_answer("PORT is now 8080"),
        ]);
        let status = env.run(&mut model);
        let file_fixed = env.computer.read_file("main.py", None, None).unwrap().contains("PORT = 8080");
        results.push(env.result(9, "Verified Bug Fix",
            status == RunStatus::Completed && env.obs_contains(0, "Completion rejected") && file_fixed,
            status, "Premature Final rejected; verified fix upon evidence check"));
    }

    // 10. Independent child controllers produce actual verified files.
    {
        let mut env = TestEnv::new("t10", "Delegate two independent tasks", 12, &[Capability::LaunchHarness, Capability::WriteFile]);
        env.session.acceptance_criteria = AcceptanceCriteria::FilesContain {files:vec![("alpha.txt".into(),"alpha".into()),("beta.txt".into(),"beta".into())]};
        let child = |value: &str| FakeModel::from_decisions(vec![
            Decision::tool_call("write", "write_file", serde_json::json!({"path":"result.txt","content":value})),
            Decision::final_answer("Done"),
        ]).with_delay(std::time::Duration::from_millis(100));
        let spawn = |id: &str, value: &str| Decision::tool_call(id, "spawn", serde_json::json!({"subtask":value,"max_steps":3,"path":"result.txt","expected":value}));
        let mut model = FakeModel::from_decisions(vec![
            spawn("s1","alpha"), spawn("s2","beta"),
            Decision::tool_call("j1","join",serde_json::json!({"id":"child-1","destination":"alpha.txt"})),
            Decision::tool_call("j2","join",serde_json::json!({"id":"child-2","destination":"beta.txt"})),
            Decision::final_answer("Both results joined"),
        ]).with_children(vec![child("alpha"),child("beta")]);
        let status = env.run(&mut model);
        let evidence = |index: usize| env.session.turns.get(index).and_then(|turn|turn.observation.as_ref()).and_then(|text|serde_json::from_str::<serde_json::Value>(text).ok()).unwrap_or_default();
        let a = evidence(2);
        let b = evidence(3);
        let overlap_ms = a["start_ms"].as_u64().zip(b["start_ms"].as_u64()).zip(a["end_ms"].as_u64().zip(b["end_ms"].as_u64())).map_or(0, |((start_a,start_b),(end_a,end_b))|end_a.min(end_b).saturating_sub(start_a.max(start_b)));
        println!("Parallel fixture overlap: {overlap_ms} ms");
        results.push(env.result(10, "Parallel child sessions",
            status == RunStatus::Completed && env.obs_contains(2, "alpha") && env.obs_contains(3,"beta") && overlap_ms > 0,
            status, &format!("Two independent verified child artifacts; overlap {overlap_ms} ms")));
    }

    let passed_tasks = results.iter().filter(|r| r.passed).count();
    let total_tasks = results.len();

    EvalReport {
        total_tasks,
        passed_tasks,
        failed_tasks: total_tasks - passed_tasks,
        results,
    }
}
