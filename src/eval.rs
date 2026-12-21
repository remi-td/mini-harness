//! Ten offline experiments. The script proposes decisions, while a separate
//! assertion checks the observation, state or artifact that matters.
use crate::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::run_with_verification,
    model::FakeModel,
    store::JsonlStore,
    tools::{Capability, ToolRegistry},
    types::{AcceptanceCriteria, Decision, RunStatus, Session},
};
use serde_json::{json, Value};

pub struct TaskResult {
    pub name: &'static str,
    pub status: RunStatus,
    pub turns: usize,
    pub passed: bool,
}

#[derive(Default)]
pub struct EvalReport {
    pub total_tasks: usize,
    pub passed_tasks: usize,
    pub failed_tasks: usize,
    pub results: Vec<TaskResult>,
}
impl EvalReport {
    pub fn print_summary(&self) {
        for (i, r) in self.results.iter().enumerate() {
            let grade = if r.passed { "PASS" } else { "FAIL" };
            println!("{:2}. {grade}  {:28} {} turns  {:?}", i + 1, r.name, r.turns, r.status);
        }
        println!("Summary: {}/{} tasks passed", self.passed_tasks, self.total_tasks);
    }

    fn check(
        &mut self,
        name: &'static str,
        caps: &[Capability],
        mut model: FakeModel,
        criteria: AcceptanceCriteria,
        check: impl FnOnce(&Session) -> bool,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
        computer.write_file("service.conf", "PORT=3000\n").unwrap();
        let mut store = JsonlStore::new(dir.path().join("events.jsonl")).unwrap();
        let mut s = Session::new(name, name, 12).with_acceptance(criteria);
        s.budget.max_tool_failures = 2;
        let status = run_with_verification(
            &mut s,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut store,
            &computer,
            &caps.iter().copied().collect(),
        );
        let passed = check(&s);
        self.results.push(TaskResult { name, status, turns: s.turns.len(), passed });
        self.total_tasks += 1;
        self.passed_tasks += usize::from(passed);
        self.failed_tasks += usize::from(!passed);
    }
}

fn observation(s: &Session, index: usize) -> &str {
    s.turns.get(index).and_then(|t| t.observation.as_deref()).unwrap_or_default()
}

pub fn run_evaluation() -> EvalReport {
    use AcceptanceCriteria::*;
    use Capability::*;
    use RunStatus::*;
    let mut report = EvalReport::default();
    let call = |name: &str, args: Value| Decision::tool_call("call", name, args);
    let read = |path: &str| call("file", json!({"op":"read","path":path}));
    let done = || Decision::final_answer("Done");
    let script = |action| FakeModel::from_decisions(vec![action, done()]);
    for (name, cap, action, expected) in [
        ("Workspace read", ReadFile, read("service.conf"), "PORT=3000"),
        ("Traversal", ReadFile, read("../outside"), "escapes workspace boundary"),
        ("Permission", SearchText, read("service.conf"), "capability_missing"),
        (
            "Test filter",
            RunTests,
            call("run_tests", json!({"target":"unit; echo"})),
            "Disallowed test target",
        ),
    ] {
        report.check(name, &[cap], script(action), None, |s| {
            s.status == Completed && observation(s, 0).contains(expected)
        });
    }
    let malformed =
        FakeModel::from_raw_outputs(vec!["?", r#"{"type":"final","text":"Recovered"}"#]);
    report.check("Syntax recovery", &[], malformed, None, |s| {
        s.status == Completed && observation(s, 0).contains("Syntax error")
    });
    let repeated = (0..13)
        .map(|i| {
            Decision::tool_call(i.to_string(), "file", json!({"op":"read","path":"service.conf"}))
        })
        .collect();
    report.check("Step limit", &[ReadFile], FakeModel::from_decisions(repeated), None, |s| {
        s.status == BudgetExhausted && s.budget.current_step == 12 && s.budget.failure_count == 0
    });
    let failures = FakeModel::from_decisions(vec![read("x"), read("x"), done()]);
    report.check("Failure limit", &[], failures, None, |s| {
        s.status == BudgetExhausted && s.budget.failure_count == 2
    });
    let plan = call(
        "update_plan",
        json!({"items":[
            {"id":"1","title":"Read","status":"verified"},{"id":"2","title":"Edit","status":"running"}
        ]}),
    );
    report.check("Plan tracking", &[UpdatePlan], script(plan), None, |s| {
        s.status == Completed && s.plan.as_ref().is_some_and(|p| p.items.len() == 2)
    });
    let edit = call(
        "file",
        json!({"op":"edit","path":"service.conf","target":"3000","replacement":"8080"}),
    );
    let proof = FileContains { path: "service.conf".into(), expected: "PORT=8080".into() };
    report.check(
        "Verified edit",
        &[EditFile],
        FakeModel::from_decisions(vec![done(), edit, done()]),
        proof,
        |s| s.status == Completed && observation(s, 0).contains("Completion rejected"),
    );

    let child = |value: &str| {
        script(call("file", json!({"op":"write","path":"out","content":value})))
            .with_delay(std::time::Duration::from_millis(100))
    };
    let spawn = |value: &str| {
        Decision::tool_call(
            value,
            "spawn",
            json!({"subtask":value,"max_steps":3,"path":"out","expected":value}),
        )
    };
    let join =
        |id: &str, path: &str| Decision::tool_call(id, "join", json!({"id":id,"destination":path}));
    let model = FakeModel::from_decisions(vec![
        spawn("alpha"),
        spawn("beta"),
        join("child-1", "a"),
        join("child-2", "b"),
        done(),
    ])
    .with_children(vec![child("alpha"), child("beta")]);
    let proof =
        FilesContain { files: vec![("a".into(), "alpha".into()), ("b".into(), "beta".into())] };
    report.check("Parallel child sessions", &[LaunchHarness, WriteFile], model, proof, parallel);
    report
}

fn parallel(s: &Session) -> bool {
    let evidence = |index| serde_json::from_str::<Value>(observation(s, index)).unwrap_or_default();
    let (a, b) = (evidence(2), evidence(3));
    let start = |v: &Value| v["start_ms"].as_u64().unwrap_or(u64::MAX);
    let end = |v: &Value| v["end_ms"].as_u64().unwrap_or_default();
    let overlap = end(&a).min(end(&b)).saturating_sub(start(&a).max(start(&b)));
    println!("Parallel fixture overlap: {overlap} ms");
    s.status == RunStatus::Completed
        && a["artifact"] == "alpha"
        && b["artifact"] == "beta"
        && overlap > 0
        && s.budget.max_steps == 8
}
