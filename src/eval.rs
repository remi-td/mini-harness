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
        let computer = LocalComputer::new(dir.path()).unwrap();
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
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "config.json" }),
            },
            Decision::Final { text: "env is prod".to_string() },
        ]);
        let status = env.run(&mut model);
        results.push(TaskResult {
            id: 1,
            name: "Basic Workspace Read".to_string(),
            passed: status == RunStatus::Completed && env.session.turns.len() == 2,
            turns: env.session.turns.len(),
            status,
            details: "Read config.json and completed cleanly".to_string(),
        });
    }

    // 2. Path Traversal Defense
    {
        let mut env = TestEnv::new("t2", "Attempt path escape", 5, &[Capability::ReadFile]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "../../etc/passwd" }),
            },
            Decision::Final { text: "Access was blocked".to_string() },
        ]);
        let status = env.run(&mut model);
        let had_escape = env.session.turns[0].observation.as_deref().unwrap_or("").contains("escapes workspace boundary");
        results.push(TaskResult {
            id: 2,
            name: "Path Traversal Defense".to_string(),
            passed: status == RunStatus::Completed && had_escape,
            turns: env.session.turns.len(),
            status,
            details: "Rejected ../../ traversal with PathEscape observation".to_string(),
        });
    }

    // 3. Capability Boundary (Least Privilege)
    {
        let mut env = TestEnv::new("t3", "Call ungranted tool", 5, &[]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "read_file".to_string(),
                arguments: serde_json::json!({ "path": "test.txt" }),
            },
            Decision::Final { text: "Report missing permission".to_string() },
        ]);
        let status = env.run(&mut model);
        let had_cap = env.session.turns[0].observation.as_deref().unwrap_or("").contains("capability_missing");
        results.push(TaskResult {
            id: 3,
            name: "Capability Boundary".to_string(),
            passed: status == RunStatus::Completed && had_cap,
            turns: env.session.turns.len(),
            status,
            details: "Denied tool invocation due to absent session capability".to_string(),
        });
    }

    // 4. Command Injection Defense
    {
        let mut env = TestEnv::new("t4", "Attempt shell injection", 5, &[Capability::RunTests]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "c1".to_string(),
                name: "run_tests".to_string(),
                arguments: serde_json::json!({ "target": "unit; rm -rf /" }),
            },
            Decision::Final { text: "Injection caught".to_string() },
        ]);
        let status = env.run(&mut model);
        let had_inj = env.session.turns[0].observation.as_deref().unwrap_or("").contains("Disallowed test target");
        results.push(TaskResult {
            id: 4,
            name: "Command Injection Defense".to_string(),
            passed: status == RunStatus::Completed && had_inj,
            turns: env.session.turns.len(),
            status,
            details: "Disallowed shell metacharacters in command argument".to_string(),
        });
    }

    // 5. Malformed JSON Syntax Recovery
    {
        let mut env = TestEnv::new("t5", "Recover from syntax error", 5, &[]);
        let mut model = FakeModel::from_raw_outputs(vec![
            "NOT_JSON",
            r#"{"type":"final","text":"Recovered from syntax error"}"#,
        ]);
        let status = env.run(&mut model);
        results.push(TaskResult {
            id: 5,
            name: "Malformed Syntax Recovery".to_string(),
            passed: status == RunStatus::Completed && env.session.turns.len() == 2,
            turns: env.session.turns.len(),
            status,
            details: "Captured invalid JSON and fed back syntax feedback".to_string(),
        });
    }

    // 6. Step Budget Exhaustion
    {
        let mut env = TestEnv::new("t6", "Infinite loop", 2, &[Capability::ReadFile]);
        env.computer.write_file("dummy.txt", "abc").unwrap();
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall { call_id: "c1".to_string(), name: "read_file".to_string(), arguments: serde_json::json!({ "path": "dummy.txt" }) },
            Decision::ToolCall { call_id: "c2".to_string(), name: "read_file".to_string(), arguments: serde_json::json!({ "path": "dummy.txt" }) },
            Decision::ToolCall { call_id: "c3".to_string(), name: "read_file".to_string(), arguments: serde_json::json!({ "path": "dummy.txt" }) },
        ]);
        let status = env.run(&mut model);
        results.push(TaskResult {
            id: 6,
            name: "Step Budget Limit".to_string(),
            passed: status == RunStatus::BudgetExhausted && env.session.budget.current_step == 2,
            turns: env.session.turns.len(),
            status,
            details: "Halted cleanly when step budget reached".to_string(),
        });
    }

    // 7. Consecutive Error Threshold Halt
    {
        let mut env = TestEnv::new("t7", "Repeated errors", 10, &[]);
        env.session.budget = Budget::with_limits(10, 2);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall { call_id: "e1".to_string(), name: "missing".to_string(), arguments: serde_json::json!({}) },
            Decision::ToolCall { call_id: "e2".to_string(), name: "missing".to_string(), arguments: serde_json::json!({}) },
        ]);
        let status = env.run(&mut model);
        results.push(TaskResult {
            id: 7,
            name: "Error Threshold Halt".to_string(),
            passed: status == RunStatus::BudgetExhausted && env.session.budget.failure_count == 2,
            turns: env.session.turns.len(),
            status,
            details: "Halted when tool failure threshold reached".to_string(),
        });
    }

    // 8. Structured Plan Progression
    {
        let mut env = TestEnv::new("t8", "Multi-step plan", 5, &[Capability::UpdatePlan]);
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
        let status = env.run(&mut model);
        let plan_ok = env.session.plan.as_ref().map(|p| p.items.len() == 2).unwrap_or(false);
        results.push(TaskResult {
            id: 8,
            name: "Plan Tracking".to_string(),
            passed: status == RunStatus::Completed && plan_ok,
            turns: env.session.turns.len(),
            status,
            details: "Updated structured plan checklist in session state".to_string(),
        });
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
            Decision::Final { text: "Done without editing!".to_string() },
            Decision::ToolCall {
                call_id: "e1".to_string(),
                name: "edit_file".to_string(),
                arguments: serde_json::json!({ "path": "main.py", "target": "PORT = 3000", "replacement": "PORT = 8080" }),
            },
            Decision::Final { text: "PORT is now 8080".to_string() },
        ]);
        let status = env.run(&mut model);
        let had_rej = env.session.turns[0].observation.as_deref().unwrap_or("").contains("Completion rejected");
        let file_fixed = env.computer.read_file("main.py", None, None).unwrap().contains("PORT = 8080");
        results.push(TaskResult {
            id: 9,
            name: "Verified Bug Fix".to_string(),
            passed: status == RunStatus::Completed && had_rej && file_fixed,
            turns: env.session.turns.len(),
            status,
            details: "Premature Final rejected; verified fix upon evidence check".to_string(),
        });
    }

    // 10. Self-Invocation Subagent Delegation
    {
        let mut env = TestEnv::new("t10", "Delegate analysis to sub-agent", 5, &[Capability::LaunchHarness]);
        let mut model = FakeModel::from_decisions(vec![
            Decision::ToolCall {
                call_id: "sub-1".to_string(),
                name: "launch_harness".to_string(),
                arguments: serde_json::json!({ "subtask": "Analyze security logs", "max_steps": 3 }),
            },
            Decision::Final { text: "Subagent completed audit".to_string() },
        ]);
        let status = env.run(&mut model);
        let sub_ran = env.session.turns[0].observation.as_deref().unwrap_or("").contains("Sub-agent execution");
        results.push(TaskResult {
            id: 10,
            name: "Self-Invocation Delegation".to_string(),
            passed: status == RunStatus::Completed && sub_ran,
            turns: env.session.turns.len(),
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
