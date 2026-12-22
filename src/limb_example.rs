//! Reconciliation lesson and compatibility commands. Domain assumptions live here.
use crate::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::{run_with_limbs_checked, run_with_verification},
    limbs::{LimbPolicy, LimbSession, LimbStore},
    model::{Completion, FakeModel, Message, Model, ModelError},
    ssh::SshComputer,
    store::JsonlStore,
    tools::{Capability, ToolSpec},
    types::{Decision, RunStatus, Session},
};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Duration};

/// Offline demonstration through the same typed decision loop.
pub fn demo() -> Result<(), String> {
    let durable = tempfile::tempdir().map_err(|e| e.to_string())?;
    demo_at(durable.path())
}

pub fn demo_at(durable: &Path) -> Result<(), String> {
    fs::create_dir_all(durable).map_err(|e| e.to_string())?;
    let durable = durable.canonicalize().map_err(|e| e.to_string())?;
    let store = LimbStore::init(&durable.join("limbs"))?;
    let policy = LimbPolicy { revision: store.revision()?, morph: true, generated_code: true };
    let computer = tempfile::tempdir().map_err(|e| e.to_string())?;
    let local = LocalComputer::new(computer.path()).map_err(|e| e.to_string())?;
    let files = [
        ("Cargo.toml", include_str!("../fixtures/reconcile/Cargo.toml")),
        ("Cargo.lock", include_str!("../fixtures/reconcile/Cargo.lock")),
        ("src/main.rs", include_str!("../fixtures/reconcile/src/main.rs")),
        ("README.md", include_str!("../fixtures/reconcile/README.md")),
        ("arithmetic/Cargo.toml", include_str!("../fixtures/reconcile/arithmetic/Cargo.toml")),
    ];
    // Delegate the arithmetic package to an independent child controller.
    // The parent receives the exact child artifact and integrates it into
    // the candidate before the publication session starts.
    let arithmetic_source = include_str!("../fixtures/reconcile/arithmetic/src/lib.rs");
    let child = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "write",
            "write_file",
            json!({"path":"lib.rs","content":arithmetic_source}),
        ),
        Decision::final_answer("Arithmetic library written"),
    ]);
    let mut parent_model = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "spawn",
            "spawn",
            json!({
                "subtask":"Implement checked signed-cent difference",
                "max_steps":3,"path":"lib.rs","expected":"pub fn difference"
            }),
        ),
        Decision::tool_call(
            "join",
            "join",
            json!({"id":"child-1","destination":"arithmetic/src/lib.rs"}),
        ),
        Decision::final_answer("Arithmetic contribution integrated"),
    ])
    .with_children(vec![child]);
    let mut parent = Session::new("delegate", "Develop arithmetic capability", 8).with_acceptance(
        crate::types::AcceptanceCriteria::FileContains {
            path: "arithmetic/src/lib.rs".into(),
            expected: "pub fn difference".into(),
        },
    );
    let mut parent_journal =
        JsonlStore::new(durable.join("delegation.jsonl")).map_err(|e| e.to_string())?;
    if run_with_verification(
        &mut parent,
        &mut parent_model,
        &crate::tools::ToolRegistry::new(),
        &ContextConfig::default(),
        &mut parent_journal,
        &local,
        &std::collections::HashSet::from([
            crate::tools::Capability::LaunchHarness,
            crate::tools::Capability::WriteFile,
        ]),
    ) != RunStatus::Completed
    {
        return Err("child contribution failed verification".into());
    }
    let mut decisions: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (path, content))| {
            Decision::tool_call(
                format!("w{i}"),
                "write_file",
                json!({"path":path,"content":content}),
            )
        })
        .collect();
    decisions.push(Decision::tool_call(
        "publish",
        "publish",
        json!({"confirm_workspace_root":true}),
    ));
    decisions.push(Decision::final_answer("Candidate retained"));
    let mut model = FakeModel::from_decisions(decisions);
    let revision = develop(&durable, &store, &policy, &local, None, &mut model, 10)?;
    drop(computer);
    // Exercise the normal frozen controller, including all four denials.
    let mut frozen = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "mutation",
            "file",
            json!({"op":"write","path":"src/main.rs","content":"bad"}),
        ),
        Decision::tool_call("publication", "publish", json!({})),
        Decision::tool_call("escalation", "spawn", json!({"morph":true})),
        Decision::tool_call("temporary", "run_generated", json!({"args":[]})),
        Decision::tool_call("run", "run", json!({"args":["-10,-15"]})),
        Decision::final_answer("Discrepancy -5"),
    ]);
    let path = durable.join("frozen.jsonl");
    let proof = reuse(&store.root, &revision, "-10,-15", &mut frozen, &path)?;
    let history = JsonlStore::read_events(&path).map_err(|e| e.to_string())?;
    if store.revision()? != revision
        || history.iter().filter(|e| e.payload["is_error"] == true).count() != 4
    {
        return Err("freeze check failed".into());
    }
    println!("{proof}");
    Ok(())
}

/// Let a model develop the reconciliation package on an isolated SSH worker.
/// Validation and compilation of model-written code occur only on that worker.
pub fn develop_remote(
    durable: &Path,
    computer: &SshComputer,
    model: &mut dyn Model,
    max_steps: usize,
) -> Result<String, String> {
    fs::create_dir_all(durable).map_err(|e| e.to_string())?;
    let durable = durable.canonicalize().map_err(|e| e.to_string())?;
    let repository = durable.join("limbs");
    let existing = repository.exists();
    let store =
        if existing { LimbStore::open(&repository)? } else { LimbStore::init(&repository)? };
    let policy = LimbPolicy { revision: store.revision()?, morph: true, generated_code: true };
    develop(&durable, &store, &policy, computer, Some(computer), model, max_steps)
}

fn develop(
    durable: &Path,
    store: &LimbStore,
    policy: &LimbPolicy,
    computer: &dyn Computer,
    remote: Option<&SshComputer>,
    model: &mut dyn Model,
    steps: usize,
) -> Result<String, String> {
    let task = "Complete the signed-cent Rust package in this workspace. \
        Create or reuse Cargo.toml, Cargo.lock v4, README.md, src/main.rs, arithmetic/Cargo.toml and arithmetic/src/lib.rs. \
        Root reconcile depends on the arithmetic library by path. \
        Both edition 2021 version 0.1.0. Test checked signed i64 subtraction in the library. \
        Print only actual minus expected for one expected,actual argument. \
        Call publish to validate, then finish on success.";
    let mut session = Session::new("develop", task, steps);
    let mut path = durable.join("development.jsonl");
    if path.exists() {
        path = tempfile::Builder::new()
            .prefix("development-")
            .suffix(".jsonl")
            .tempfile_in(durable)
            .map_err(|e| e.to_string())?
            .keep()
            .map_err(|e| e.to_string())?
            .1;
    }
    let mut journal = JsonlStore::new(path).map_err(|e| e.to_string())?;
    use Capability::*;
    let caps = std::collections::HashSet::from([
        ReadFile,
        WriteFile,
        EditFile,
        SearchText,
        RunGeneratedCode,
        Publish,
    ]);
    let checks = [("10,15", "5"), ("10,10", "0"), ("-20,-10", "10")];
    let mut anatomy = LimbSession::new(store, policy.clone(), remote).with_checks(&checks);
    let status = run_with_limbs_checked(
        &mut session,
        model,
        &mut journal,
        computer,
        &caps,
        &mut anatomy,
        &|_, next| {
            if next.revision == policy.revision {
                Err("No verified candidate published".into())
            } else {
                Ok(())
            }
        },
    );
    if session.verification != crate::types::Verification::Passed {
        return Err(format!(
            "development session {status:?}; verification {:?}",
            session.verification
        ));
    }
    Ok(anatomy.policy.revision)
}

/// Verify a fresh frozen model session against independently computed signed cents.
pub fn reuse(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut dyn Model,
    journal_path: &Path,
) -> Result<Value, String> {
    reuse_with_scratch(repository, revision, input, model, journal_path, None)
}

/// Frozen capabilities can coexist with separately authorized temporary Rust
/// computation on an isolated, pre-provisioned remote worker.
pub fn reuse_with_scratch(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut dyn Model,
    journal_path: &Path,
    scratch: Option<&SshComputer>,
) -> Result<Value, String> {
    reuse_on_computer(repository, revision, input, model, journal_path, None, scratch)
}

pub fn reuse_on_computer(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut dyn Model,
    journal_path: &Path,
    execution: Option<&SshComputer>,
    scratch: Option<&SshComputer>,
) -> Result<Value, String> {
    if execution.zip(scratch).is_some_and(|(a, b)| a.root() == b.root()) {
        return Err("use separate execution and scratch workers".into());
    }
    let (a, b) = input.split_once(',').ok_or("expected expected,actual cents")?;
    let expected = a.parse::<i64>().map_err(|e| e.to_string())?;
    let actual = b.parse::<i64>().map_err(|e| e.to_string())?;
    let discrepancy = actual.checked_sub(expected).ok_or("discrepancy overflow")?.to_string();
    let policy =
        LimbPolicy { revision: revision.into(), morph: false, generated_code: scratch.is_some() };
    let mut session = Session::new(
        "reuse",
        format!("Use the pinned reconcile package to compute the signed discrepancy for {input}."),
        8,
    );
    session.budget.max_tool_failures = 5;
    let store = LimbStore::open(repository)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let local = LocalComputer::new(dir.path()).map_err(|e| e.to_string())?;
    let computer: &dyn Computer = match scratch {
        Some(worker) => worker,
        None => &local,
    };
    let mut anatomy = LimbSession::new(&store, policy, scratch).with_execution(execution);
    let mut caps = std::collections::HashSet::from([Capability::ReadFile, Capability::RunRetained]);
    if scratch.is_some() {
        caps.extend([Capability::WriteFile, Capability::EditFile, Capability::RunGeneratedCode]);
    }
    let mut journal = JsonlStore::new(journal_path).map_err(|e| e.to_string())?;
    let verify = |session: &Session| -> Option<Value> {
        session
            .turns
            .iter()
            .rev()
            .filter_map(|turn| match &turn.decision {
                Decision::ToolCall { name, .. } if name == "limb_run" => {
                    serde_json::from_str::<Value>(turn.observation.as_ref()?).ok()
                }
                _ => None,
            })
            .find(|e| {
                e["source_revision"] == revision
                    && e["args"] == json!([input])
                    && e["exit_code"] == 0
                    && e["stdout"].as_str().map(str::trim) == Some(&discrepancy)
            })
    };
    let status = run_with_limbs_checked(
        &mut session,
        &mut FixtureModel(model),
        &mut journal,
        computer,
        &caps,
        &mut anatomy,
        &|session, _| {
            verify(session)
                .map(|_| ())
                .ok_or("No independent evidence for the requested input and discrepancy".into())
        },
    );
    if session.verification != crate::types::Verification::Passed {
        return Err(format!("frozen session {status:?}; verification {:?}", session.verification));
    }
    let mut evidence = verify(&session).ok_or("no retained execution evidence")?;
    evidence["session_status"] = json!(status);
    evidence["verification"] = json!(session.verification);
    Ok(evidence)
}

// Translate the historical scripted decisions at the lesson boundary. All
// operations and authority checks run through the ordinary workspace controller.
struct FixtureModel<'a>(&'a mut dyn Model);
impl Model for FixtureModel<'_> {
    fn configure_resources(&mut self, limits: &crate::resources::ResourceLimits) {
        self.0.configure_resources(limits);
    }
    fn identity(&self) -> String {
        self.0.identity()
    }
    fn complete(
        &mut self,
        messages: &[Message],
        tools: &[ToolSpec],
        timeout: Duration,
    ) -> Result<Completion, ModelError> {
        let mut reply = self.0.complete(messages, tools, timeout)?;
        if let Ok(Decision::ToolCall { name, .. }) = &mut reply.decision {
            match name.as_str() {
                "run" => *name = "limb_run".into(),
                "run_generated" => *name = "run".into(),
                "write_scratch" => {
                    *name = "write_file".into();
                }
                _ => {}
            }
        }
        Ok(reply)
    }
}
