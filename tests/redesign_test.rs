use mini_harness::{
    context::{build_messages, ContextConfig},
    controller::run_with_store,
    limbs::{self, LimbPolicy, LimbStore},
    model::{parse_decision, FakeModel},
    process::execute,
    store::{replay_session, JsonlStore},
    types::{Decision, Event, EventKind, RunStatus, Session},
};
use serde_json::json;
use std::{process::Command, sync::atomic::AtomicBool, time::Duration};

#[test]
fn native_message_roles_and_invalid_arguments() {
    let mut session = Session::new("roles", "Inspect", 4);
    session.turns.push(mini_harness::types::Turn {
        step: 1,
        decision: Decision::tool_call("call", "read_file", json!({"path":"x"})),
        observation: Some("environment evidence".into()),
    });
    let messages = build_messages(&session, &[], &ContextConfig::default());
    assert_eq!(messages[0].role, "system");
    assert_eq!(messages[2].role, "assistant");
    assert_eq!(messages[3].role, "user");
    assert!(parse_decision(
        r#"{"tool_calls":[{"id":"a","function":{"name":"read_file","arguments":"{"}}]}"#
    )
    .is_err());
}

#[test]
fn subprocess_deadline_and_output_bound() {
    let cancel = AtomicBool::new(false);
    let output = execute(
        Command::new("sh").args(["-c", "yes x | head -c 100000"]),
        100,
        Duration::from_secs(3),
        &cancel,
    )
    .unwrap();
    assert_eq!(output.exit_code, 0);
    assert_eq!(output.stdout.len(), 100);
    assert!(output.truncated);
    let start = std::time::Instant::now();
    let output = execute(
        Command::new("sh").args(["-c", "sleep 30 & wait"]),
        100,
        Duration::from_millis(100),
        &cancel,
    )
    .unwrap();
    assert_eq!(output.exit_code, -1);
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn unresolved_effect_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut store = JsonlStore::new(&path).unwrap();
    let mut session = Session::new("preserved", "Write", 7);
    let mut model = FakeModel::from_decisions(vec![
        Decision::tool_call("write", "write_file", json!({})),
        Decision::final_answer("done"),
    ]);
    assert_eq!(
        run_with_store(
            &mut session,
            &mut model,
            &[],
            &ContextConfig::default(),
            &mut store,
            |_, _| Ok("written".into())
        ),
        RunStatus::Completed
    );
    let events = JsonlStore::read_events(&path).unwrap();
    let replayed = replay_session(&events).unwrap();
    assert_eq!(replayed.id, "preserved");
    assert_eq!(replayed.budget, session.budget);
    let pending = events.iter().position(|e| e.kind == EventKind::ToolCall).unwrap();
    assert_eq!(replay_session(&events[..=pending]).unwrap().status, RunStatus::Failed);
    let mut invalid = events.clone();
    invalid.push(Event {
        id: invalid.len() as u64 + 1,
        timestamp_ms: 0,
        kind: EventKind::ToolResult,
        payload: json!({"call_id":"write","observation":"duplicate"}),
    });
    assert!(replay_session(&invalid).is_err());
}

#[test]
fn retained_package_rebuilds_and_frozen_child_cannot_publish() {
    let dir = tempfile::tempdir().unwrap();
    limbs::demo_at(dir.path()).unwrap();
    let repo = dir.path().join("limbs");
    let store = LimbStore::open(&repo).unwrap();
    let revision = store.revision().unwrap();
    let frozen = LimbPolicy { revision: revision.clone(), morph: false, generated_code: false };
    let child = frozen.child(true, true);
    assert!(!child.morph);
    assert!(!child.generated_code);
    assert!(store.publish(&child, dir.path(), &[]).is_err());
    let proof = limbs::invoke(&repo, &revision, "30,10".into()).unwrap();
    assert_eq!(proof["stdout"], "-20\n");
    assert_eq!(proof["source_revision"], revision);
    assert_eq!(store.revision().unwrap(), revision);
    assert_eq!(proof["binary_sha256"].as_str().unwrap().len(), 64);
    let mut model = FakeModel::from_decisions(vec![
        Decision::final_answer("I claim it is done"),
        Decision::tool_call("actual", "run", json!({"args":["30,10"]})),
        Decision::final_answer("Verified"),
    ]);
    let journal = dir.path().join("reuse.jsonl");
    let result = limbs::reuse(&repo, &revision, "30,10", &mut model, &journal).unwrap();
    assert_eq!(result["stdout"], "-20\n");
    let session = replay_session(&JsonlStore::read_events(&journal).unwrap()).unwrap();
    assert_eq!(session.budget.failure_count, 1);
    let stale = LimbPolicy {
        revision: "0000000000000000000000000000000000000000".into(),
        morph: true,
        generated_code: true,
    };
    assert!(store.publish(&stale, dir.path(), &[("10,15", "5")]).unwrap_err().contains("conflict"));
}

#[test]
fn parent_cancels_child_and_refunds_unused_reservation() {
    use mini_harness::{
        computer::LocalComputer,
        controller::run_with_verification,
        tools::{Capability, ToolRegistry},
    };
    use std::collections::HashSet;
    let dir = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(dir.path().join("workspace")).unwrap();
    let mut store = JsonlStore::new(dir.path().join("parent.jsonl")).unwrap();
    let child = FakeModel::from_decisions(vec![
        Decision::tool_call("w", "write_file", json!({"path":"result.txt","content":"unexpected"})),
        Decision::final_answer("done"),
    ])
    .with_delay(Duration::from_millis(300));
    let mut model = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "s",
            "spawn",
            json!({"subtask":"delayed","max_steps":4,"path":"result.txt","expected":"unexpected"}),
        ),
        Decision::tool_call("c", "cancel", json!({"id":"child-1"})),
        Decision::final_answer("cancelled"),
    ])
    .with_children(vec![child]);
    let mut session = Session::new("parent", "Cancel child", 10);
    let status = run_with_verification(
        &mut session,
        &mut model,
        &ToolRegistry::new(),
        &ContextConfig::default(),
        &mut store,
        &computer,
        &HashSet::from([Capability::LaunchHarness, Capability::WriteFile]),
    );
    assert_eq!(status, RunStatus::Completed);
    let child_events =
        JsonlStore::read_events(&dir.path().join("parent.children/child-1/events.jsonl")).unwrap();
    assert!(!child_events.iter().any(|event| event.kind == EventKind::ToolCall));
    assert_eq!(replay_session(&child_events).unwrap().status, RunStatus::Failed);
    assert!(session.budget.max_steps >= 9);
    assert_eq!(replay_session(&session.events).unwrap().budget, session.budget);
}

#[test]
fn remote_worker_protocol_uses_json_stdin() {
    use std::io::Write;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes"), "fixture").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mini-harness"))
        .arg("worker")
        .env("MINI_HARNESS_WORKSPACE", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(br#"{"op":"read","path":"notes"}"#).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Result<String, String>>(&output.stdout).unwrap().unwrap(),
        "fixture"
    );
}

#[test]
fn journal_has_one_writer_and_rejects_bad_event_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.jsonl");
    let mut store = JsonlStore::new(&path).unwrap();
    assert!(JsonlStore::new(&path).is_err());
    let wrong =
        Event { id: 2, timestamp_ms: 0, kind: EventKind::Task, payload: json!({"task":"wrong"}) };
    assert!(store.append(&wrong).is_err());
    drop(store);
    assert!(JsonlStore::new(&path).is_ok());
    std::fs::write(&path, b"{").unwrap();
    assert!(JsonlStore::read_events(&path).is_err());
    assert!(JsonlStore::new(&path).is_err());
}

#[test]
fn context_selection_keeps_latest_observation_without_rewriting_history() {
    let mut session = Session::new("context", "Select evidence", 8);
    for step in 1..=4 {
        session.turns.push(mini_harness::types::Turn {
            step,
            decision: Decision::tool_call(format!("c{step}"), "read_file", json!({})),
            observation: Some(format!("evidence-{step}")),
        });
    }
    session.context_steps = Some(vec![1]);
    let messages = build_messages(&session, &[], &ContextConfig { max_recent_turns: 2 });
    let view =
        messages.iter().map(|message| message.content.as_str()).collect::<Vec<_>>().join("\n");
    assert!(view.contains("evidence-1"));
    assert!(view.contains("evidence-4"));
    assert!(!view.contains("evidence-2"));
    assert!(!view.contains("evidence-3"));
    assert_eq!(session.turns.len(), 4);
}

#[test]
fn compact_file_operations_and_search_enforce_workspace_rules() {
    use mini_harness::{
        computer::{Computer, LocalComputer},
        tools::{Capability, ToolRegistry},
    };
    use std::{collections::HashSet, os::unix::fs::symlink};
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("outside"), "hidden-needle").unwrap();
    symlink(outside.path(), root.path().join("escape")).unwrap();
    let computer = LocalComputer::new(root.path()).unwrap();
    let registry = ToolRegistry::new();
    let caps = HashSet::from([Capability::ReadFile, Capability::SearchText]);
    assert!(registry
        .dispatch("file", &json!({"op":"write","path":"new","content":"bad"}), &caps, &computer)
        .is_err());
    assert!(registry
        .dispatch("file", &json!({"op":"read","path":"escape/outside"}), &caps, &computer)
        .is_err());
    assert!(!registry
        .dispatch("search", &json!({"query":"hidden-needle"}), &caps, &computer)
        .unwrap()
        .contains("outside"));
    assert!(computer.write_file("escape/new", "bad").is_err());
}

#[test]
fn ambiguous_effect_stops_without_retry_even_if_terminal_record_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = JsonlStore::new(dir.path().join("remote.jsonl")).unwrap();
    let mut session = Session::new("remote", "Perform one remote operation", 4);
    let mut model = FakeModel::from_decisions(vec![
        Decision::tool_call("c1", "write_file", json!({})),
        Decision::tool_call("c2", "write_file", json!({})),
        Decision::final_answer("done"),
    ]);
    let mut calls = 0;
    let status = run_with_store(
        &mut session,
        &mut model,
        &[],
        &ContextConfig::default(),
        &mut store,
        |_, _| {
            calls += 1;
            Err("unresolved_effect: lost SSH connection".into())
        },
    );
    assert_eq!(calls, 1);
    assert_eq!(status, RunStatus::Failed);
    assert_eq!(
        replay_session(&session.events[..session.events.len() - 1]).unwrap().status,
        RunStatus::Failed
    );
}

#[test]
fn native_provider_envelope_with_code_fences_decodes_without_touching_reasoning() {
    let envelope = json!({
        "role":"assistant",
        "content":null,
        "reasoning":"Prepare manifest.\n```toml\n[package]\n```",
        "tool_calls":[{"id":"native-1","type":"function","function":{"name":"write_file","arguments":"{\"path\":\"Cargo.toml\",\"content\":\"[package]\"}"}}]
    });
    let decision = parse_decision(&envelope.to_string()).unwrap();
    assert_eq!(
        decision,
        Decision::tool_call(
            "native-1",
            "write_file",
            json!({"path":"Cargo.toml","content":"[package]"})
        )
    );
}

#[test]
fn native_tool_history_preserves_call_correlation() {
    use mini_harness::tools::ToolRegistry;
    let mut session = Session::new("native", "Read", 5);
    session.turns.push(mini_harness::types::Turn {
        step: 1,
        decision: Decision::tool_call("native-1", "file", json!({"op":"read","path":"notes.txt"})),
        observation: Some("evidence".into()),
    });
    let registry = ToolRegistry::new();
    let messages = build_messages(&session, registry.specs(), &ContextConfig::default());
    assert_eq!(messages[2].tool_calls.as_ref().unwrap()[0]["id"], "native-1");
    assert_eq!(messages[3].role, "tool");
    assert_eq!(messages[3].tool_call_id.as_deref(), Some("native-1"));
}

#[test]
fn worker_requires_execution_permission_even_for_tests() {
    use std::{io::Write, process::Stdio};
    let root = tempfile::tempdir().unwrap();
    for op in ["test", "run", "run_limb", "validate_limb"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mini-harness"))
            .arg("worker")
            .env("MINI_HARNESS_WORKSPACE", root.path())
            .env_remove("MINI_HARNESS_RUN_GENERATED")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "{}", json!({"op":op})).unwrap();
        let reply = child.wait_with_output().unwrap();
        assert!(reply.status.success());
        let result: Result<serde_json::Value, String> =
            serde_json::from_slice(&reply.stdout).unwrap();
        assert!(result.unwrap_err().contains("permission denied"));
    }
}

#[test]
fn journal_inside_workspace_is_refused_before_model_dispatch() {
    use mini_harness::{
        computer::LocalComputer, controller::run_with_verification, tools::ToolRegistry,
    };
    let root = tempfile::tempdir().unwrap();
    let computer = LocalComputer::new(root.path()).unwrap();
    let mut store = JsonlStore::new(root.path().join("journal")).unwrap();
    let mut model = FakeModel::from_decisions(vec![Decision::final_answer("done")]);
    let mut s = Session::new("x", "task", 3);
    let status = run_with_verification(
        &mut s,
        &mut model,
        &ToolRegistry::new(),
        &ContextConfig::default(),
        &mut store,
        &computer,
        &Default::default(),
    );
    assert_eq!(status, RunStatus::Failed);
    assert_eq!(s.budget.current_step, 0);
}

#[test]
fn publication_race_preserves_exact_winner_and_rejects_non_commit_pin() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repository");
    let store = LimbStore::init(&repo).unwrap();
    let policy =
        LimbPolicy { revision: store.revision().unwrap(), morph: true, generated_code: true };
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/reconcile");
    let candidates = ["left", "right"].map(|name| {
        let dest = root.path().join(name);
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            "arithmetic/Cargo.toml",
            "arithmetic/src/lib.rs",
            "src/main.rs",
        ] {
            let target = dest.join(file);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(fixture.join(file), target).unwrap();
        }
        std::fs::write(dest.join("README.md"), name).unwrap();
        dest
    });
    let results = std::thread::scope(|scope| {
        let jobs = candidates
            .each_ref()
            .map(|dir| scope.spawn(|| store.publish(&policy, dir, &[("3,8", "5")])));
        jobs.map(|job| job.join().unwrap())
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    let winner = results.iter().position(Result::is_ok).unwrap();
    let revision = store.revision().unwrap();
    assert_eq!(results[winner].as_ref().unwrap(), &revision);
    let restored = root.path().join("restored");
    store.restore(&revision, &restored).unwrap();
    assert_eq!(
        std::fs::read(restored.join("README.md")).unwrap(),
        std::fs::read(candidates[winner].join("README.md")).unwrap()
    );
    let tree =
        Command::new("git").current_dir(&repo).args(["rev-parse", "HEAD^{tree}"]).output().unwrap();
    let id = String::from_utf8(tree.stdout).unwrap();
    assert!(store.restore(id.trim(), &root.path().join("bad")).is_err());
    let successor = LimbPolicy { revision: revision.clone(), ..policy };
    assert!(store.publish(&successor, &fixture, &[("3,8", "0")]).is_err());
    assert_eq!(store.revision().unwrap(), revision);
}
