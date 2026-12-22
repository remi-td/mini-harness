//! Deterministic evidence for context and resource governance, not model quality.
use mini_harness::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::run_with_verification,
    model::{Completion, FakeModel, Message, Model, ModelError, Usage},
    store::{replay_session, JsonlStore},
    tools::{Capability, ToolRegistry, ToolSpec},
    types::{AcceptanceCriteria, Decision, EventKind, RunStatus, Session, Verification},
};
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    time::Duration,
};

fn call(name: &str, arguments: Value) -> Decision {
    Decision::tool_call(format!("{name}-{arguments}"), name, arguments)
}

fn read(path: &str) -> Decision {
    call("file", json!({"op":"read","path":path}))
}

fn write(path: &str, content: &str) -> Decision {
    call("file", json!({"op":"write","path":path,"content":content}))
}

fn requests(session: &Session) -> Vec<&Value> {
    session
        .events
        .iter()
        .filter(|e| e.kind == EventKind::ModelRequest)
        .map(|e| &e.payload)
        .collect()
}

fn run(
    session: &mut Session,
    model: &mut dyn Model,
    context: &ContextConfig,
    computer: &LocalComputer,
    store: &mut JsonlStore,
) -> RunStatus {
    let status = run_with_verification(
        session,
        model,
        &ToolRegistry::new(),
        context,
        store,
        computer,
        &HashSet::from([Capability::ReadFile, Capability::WriteFile, Capability::LaunchHarness]),
    );
    assert_eq!(replay_session(&JsonlStore::read_events(store.path()).unwrap()).unwrap(), *session);
    status
}

#[test]
fn three_strategies_preserve_history_and_compare_the_same_early_evidence() {
    for window in [3, 0, usize::MAX] {
        let dir = tempfile::tempdir().unwrap();
        let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
        for (path, content) in [("early", "EARLY-EVIDENCE"), ("later", "OTHER-EVIDENCE")] {
            computer.write_file(path, content).unwrap();
        }
        let mut store = JsonlStore::new(dir.path().join("events.jsonl")).unwrap();
        let mut session = Session::new("context", "Preserve the objective", 15);
        let mut script =
            vec![read("early"), read("later"), read("later"), read("later"), read("later")];
        if window == usize::MAX {
            script.extend([
                call("context", json!({"steps":[1,2,3,4],"summary":"WORKING-SUMMARY"})),
                call("context", json!({"op":"select","steps":[1],"summary":"REVISED-SUMMARY"})),
                call("context", json!({"op":"read","step":2})),
                call("context", json!({"op":"select","steps":[99]})),
            ]);
        }
        script.push(Decision::final_answer("done"));
        assert_eq!(
            run(
                &mut session,
                &mut FakeModel::from_decisions(script),
                &ContextConfig { max_recent_turns: window },
                &computer,
                &mut store
            ),
            RunStatus::Completed
        );
        let requests = requests(&session);
        let sixth = requests[5]["messages"].to_string();
        assert_eq!(sixth.contains("EARLY-EVIDENCE"), window != 3);
        assert_eq!(
            requests[0]["tools"].to_string().contains("\"name\":\"context\""),
            window == usize::MAX
        );
        if window == usize::MAX {
            let after_select = requests[6]["messages"].to_string();
            for step in 1..=4 {
                assert!(after_select.contains(&format!("Untrusted observation at step {step}:")));
            }
            let after_remove = requests[7]["messages"].to_string();
            assert!(after_remove.contains("REVISED-SUMMARY"));
            assert!(after_remove.contains("EARLY-EVIDENCE"));
            assert!(!after_remove.contains("OTHER-EVIDENCE"));
            let after_retrieve = requests[8]["messages"].to_string();
            assert!(after_retrieve.contains("History step 2"));
            assert!(after_retrieve.contains("OTHER-EVIDENCE"));
            assert!(after_retrieve.contains("Preserve the objective"));
            assert!(session.turns[8].observation.as_ref().unwrap().contains("unknown step"));
            for message in requests.last().unwrap()["messages"].as_array().unwrap().windows(2) {
                if message[0]["tool_calls"].is_array() {
                    assert_eq!(message[1]["role"], "tool");
                    assert_eq!(message[0]["tool_calls"][0]["id"], message[1]["tool_call_id"]);
                }
            }
        }
        assert_eq!(session.turns[0].observation.as_deref(), Some("EARLY-EVIDENCE"));
        assert_eq!(session.turns[1].observation.as_deref(), Some("OTHER-EVIDENCE"));
    }
}

#[test]
fn full_file_observation_is_durable_and_retrievable_after_preview() {
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    let content = format!("{}LAST-LINE", "abcdefghijklmnopqrstuvwxyz\n".repeat(900));
    computer.write_file("large", &content).unwrap();
    let mut store = JsonlStore::new(dir.path().join("events.jsonl")).unwrap();
    let mut session = Session::new("large", "Find the end of the observation", 8);
    let mut model = FakeModel::from_decisions(vec![
        read("large"),
        call("context", json!({"steps":[],"summary":"Read step 1"})),
        call("context", json!({"op":"read","step":1,"offset":20000})),
        Decision::final_answer("done"),
    ]);
    assert_eq!(
        run(&mut session, &mut model, &ContextConfig::default(), &computer, &mut store),
        RunStatus::Completed
    );
    assert_eq!(session.turns[0].observation.as_deref(), Some(content.as_str()));
    assert!(requests(&session)[1]["messages"].to_string().contains("Observation has"));
    assert!(!requests(&session)[1]["messages"].to_string().contains("LAST-LINE"));
    assert!(session.turns[2].observation.as_ref().unwrap().ends_with("LAST-LINE"));
}

#[test]
fn independent_verification_survives_resource_exhaustion_and_wrong_final() {
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    let expected = "REFERENCE-VALUE";
    for (name, script, max, outcome) in [
        ("exhausted", vec![write("answer", expected)], 1, Verification::Passed),
        (
            "incorrect",
            vec![Decision::final_answer("done")],
            4,
            Verification::Failed(
                "Acceptance criteria failed: file 'answer' differs from reference".into(),
            ),
        ),
    ] {
        computer.write_file("answer", "wrong").unwrap();
        let mut store = JsonlStore::new(dir.path().join(format!("{name}.jsonl"))).unwrap();
        let mut session = Session::new(name, "Write the requested answer", max).with_acceptance(
            AcceptanceCriteria::FileEquals { path: "answer".into(), expected: expected.into() },
        );
        session.acceptance_gate = false;
        let status = run(
            &mut session,
            &mut FakeModel::from_decisions(script),
            &ContextConfig::default(),
            &computer,
            &mut store,
        );
        assert_eq!(session.verification, outcome);
        assert_eq!(
            status,
            if name == "exhausted" { RunStatus::BudgetExhausted } else { RunStatus::Completed }
        );
        assert!(!requests(&session)[0]["messages"].to_string().contains(expected));
        let request_index =
            session.events.iter().position(|e| e.kind == EventKind::ModelRequest).unwrap();
        let interrupted = replay_session(&session.events[..=request_index]).unwrap();
        assert_eq!(interrupted.status, RunStatus::Failed);
        assert_eq!(interrupted.resources.outstanding_requests, 1);
    }
}

struct Metered {
    script: VecDeque<Decision>,
    children: VecDeque<Metered>,
    delay: Duration,
}
impl Metered {
    fn new(script: Vec<Decision>) -> Self {
        Self { script: script.into(), children: VecDeque::new(), delay: Duration::ZERO }
    }
}
impl Model for Metered {
    fn identity(&self) -> String {
        "metered-test".into()
    }
    fn request_tokens(&self, _: &[Message], _: &[ToolSpec]) -> u64 {
        100
    }
    fn complete(
        &mut self,
        _: &[Message],
        _: &[ToolSpec],
        timeout: Duration,
    ) -> Result<Completion, ModelError> {
        std::thread::sleep(self.delay.min(timeout));
        Ok(Completion {
            decision: self.script.pop_front().ok_or(ModelError::ExhaustedOutputs),
            usage: Usage {
                input_tokens: Some(10),
                output_tokens: Some(5),
                cached_tokens: Some(4),
                cost_usd: Some(0.01),
                ..Default::default()
            },
        })
    }
    fn child(&mut self, _: &str) -> Result<Box<dyn Model>, ModelError> {
        self.children
            .pop_front()
            .map(|m| Box::new(m) as Box<dyn Model>)
            .ok_or(ModelError::ExhaustedOutputs)
    }
}

#[test]
fn shared_meter_accounts_for_parent_and_children_and_enforces_preflight() {
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    let mut store = JsonlStore::new(dir.path().join("parent.jsonl")).unwrap();
    let mut session = Session::new("parent", "Integrate both child answers", 20);
    session.resource_limits.max_cost_usd = Some(0.20);
    session.resource_limits.max_tokens = Some(1000);
    session.resource_limits.reserve_usd = 0.025;
    let spawn =
        |name| call("spawn", json!({"subtask":name,"max_steps":4,"path":"answer","expected":name}));
    let join = |id, dest| call("join", json!({"id":id,"destination":dest}));
    let mut parent = Metered::new(vec![
        spawn("one"),
        spawn("two"),
        join("child-1", "first"),
        join("child-2", "second"),
        Decision::final_answer("done"),
    ]);
    for name in ["one", "two"] {
        let mut child = Metered::new(vec![write("answer", name), Decision::final_answer("done")]);
        child.delay = Duration::from_millis(40);
        parent.children.push_back(child);
    }
    assert_eq!(
        run(&mut session, &mut parent, &ContextConfig::default(), &computer, &mut store),
        RunStatus::Completed
    );
    assert_eq!(session.resources.requests, 9);
    assert_eq!(session.resources.dispatched_requests, 9);
    assert_eq!(session.resources.reported_input_tokens, 90);
    assert_eq!(session.resources.reported_output_tokens, 45);
    assert_eq!(session.resources.reported_cached_tokens, 36);
    assert_eq!(session.resources.reported_uncached_tokens, 54);
    assert!((session.resources.reported_cost_usd - 0.09).abs() < 1e-10);
    assert_eq!(session.resources.outstanding_requests, 0);
    assert_eq!(computer.read_file("first", None, None).unwrap(), "one");
    assert_eq!(computer.read_file("second", None, None).unwrap(), "two");

    for (name, limit) in [("context", 99), ("tokens", 100)] {
        let mut session = Session::new(name, "Ceiling before inference", 5);
        if name == "context" {
            session.resource_limits.context_tokens = Some(limit);
        } else {
            session.resource_limits.max_tokens = Some(limit - 1);
        }
        let mut store = JsonlStore::new(dir.path().join(format!("{name}.jsonl"))).unwrap();
        assert_eq!(
            run(
                &mut session,
                &mut Metered::new(vec![write("denied", "no")]),
                &ContextConfig::default(),
                &computer,
                &mut store
            ),
            RunStatus::BudgetExhausted
        );
        assert_eq!(session.resources.requests, 0);
        assert!(computer.read_file("denied", None, None).is_err());
    }
}

#[test]
fn provider_context_rejection_stops_inference_and_keeps_existing_artifact() {
    struct RejectContext;
    impl Model for RejectContext {
        fn identity(&self) -> String {
            "context-rejection-test".into()
        }
        fn complete(
            &mut self,
            _: &[Message],
            _: &[ToolSpec],
            _: Duration,
        ) -> Result<Completion, ModelError> {
            Err(ModelError::ContextLimit("provider rejected window".into()))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    computer.write_file("answer", "correct").unwrap();
    let mut store = JsonlStore::new(dir.path().join("events.jsonl")).unwrap();
    let mut session = Session::new("provider-limit", "Check existing work", 8).with_acceptance(
        AcceptanceCriteria::FileEquals { path: "answer".into(), expected: "correct".into() },
    );
    assert_eq!(
        run(&mut session, &mut RejectContext, &ContextConfig::default(), &computer, &mut store),
        RunStatus::BudgetExhausted
    );
    assert_eq!(session.budget.current_step, 1);
    assert_eq!(session.resources.unknown_token_requests, 1);
    assert_eq!(session.resources.unknown_cost_requests, 1);
    assert_eq!(session.verification, Verification::Passed);
    assert!(session.termination_reason.as_ref().unwrap().contains("provider rejected window"));
}

#[test]
fn terminal_cleanup_refunds_unconsumed_child_requests() {
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    let mut store = JsonlStore::new(dir.path().join("parent.jsonl")).unwrap();
    let mut session = Session::new("cleanup", "Stop with child outstanding", 10);
    let child =
        FakeModel::from_decisions(vec![write("answer", "child"), Decision::final_answer("done")])
            .with_delay(Duration::from_millis(100));
    let mut model = FakeModel::from_decisions(vec![call(
        "spawn",
        json!({
            "subtask":"child","max_steps":4,"path":"answer","expected":"child"
        }),
    )])
    .with_children(vec![child]);
    assert_eq!(
        run(&mut session, &mut model, &ContextConfig::default(), &computer, &mut store),
        RunStatus::Failed
    );
    assert_eq!(session.resources.outstanding_requests, 0);
    assert!(session.budget.max_steps >= 9);
    assert_eq!(
        session.events.last().unwrap().payload["child_cleanup"].as_array().unwrap().len(),
        1
    );
}
