use mini_harness::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::run_with_limbs,
    limbs::{CargoRequest, LimbPolicy, LimbSession, LimbStore},
    model::FakeModel,
    store::JsonlStore,
    tools::{Capability, ToolRegistry},
    types::{Decision, RunStatus, Session},
};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path, sync::atomic::AtomicBool, time::Duration};

fn call(name: &str, args: Value) -> Decision {
    Decision::tool_call(name, name, args)
}

fn write(path: &str, content: &str) -> Decision {
    call("file", json!({"op":"write","path":path,"content":content}))
}

fn run_session(
    root: &Path,
    name: &str,
    anatomy: &mut LimbSession<'_>,
    mut script: Vec<Decision>,
) -> Session {
    let workspace = root.join(name);
    let computer = LocalComputer::new(workspace).unwrap();
    let mut store = JsonlStore::new(root.join(format!("{name}.jsonl"))).unwrap();
    script.push(Decision::final_answer("Done"));
    let mut session = Session::new(name, "Solve the computational objective", script.len() + 2);
    session.budget.max_tool_failures = 10;
    let caps = HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::SearchText,
        Capability::EditFile,
        Capability::RunGeneratedCode,
        Capability::RunTests,
        Capability::RunRetained,
        Capability::Publish,
        Capability::LaunchHarness,
    ]);
    let status = run_with_limbs(
        &mut session,
        &mut FakeModel::from_decisions(script),
        &ToolRegistry::new(),
        &ContextConfig::default(),
        &mut store,
        &computer,
        &caps,
        anatomy,
    );
    assert_eq!(status, RunStatus::Completed, "{:?}", session.turns);
    session
}

fn evidence(session: &Session, step: usize) -> Value {
    let observation = session.turns[step].observation.as_ref().unwrap();
    serde_json::from_str(observation)
        .unwrap_or_else(|e| panic!("{} step {}: {observation}: {e}", session.id, step + 1))
}

fn manifest(name: &str) -> String {
    format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n")
}

#[test]
fn ordinary_sessions_retain_compose_and_reuse_three_domains() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = LimbStore::init(&root.join("repo")).unwrap();
    let mut anatomy = LimbSession::new(
        &store,
        LimbPolicy { revision: store.revision().unwrap(), morph: true, generated_code: true },
        None,
    );
    // An independently developed library-only package is a valid retained limb.
    let first = run_session(
        root,
        "first",
        &mut anatomy,
        vec![
            call("limb_file", json!({})),
            write("geometry/Cargo.toml", &manifest("geometry")),
            write(
                "geometry/src/lib.rs",
                "pub fn area(w:u32,h:u32)->u32 {w*h}\n#[test] fn square(){assert_eq!(area(3,3),9)}",
            ),
            call("publish", json!({})),
        ],
    );
    assert!(first.turns[3].observation.as_ref().unwrap().starts_with("Tested and retained"));
    let library_rev = anatomy.policy.revision.clone();
    fs::remove_dir_all(root.join("first")).unwrap();

    // A fresh session discovers that library and composes it using a path dependency.
    let second = run_session(root, "second", &mut anatomy, vec![
        call("limb_file",json!({})),
        call("limb_file",json!({"path":"geometry/src/lib.rs"})),
        call("limb_checkout",json!({"path":"collection"})),
        write("collection/measure/Cargo.toml",&format!("{}\n[dependencies]\ngeometry={{path='../geometry'}}\n",manifest("measure"))),
        write("collection/measure/src/bin/rectangle.rs","fn main(){println!(\"{}\",geometry::area(7,8));}"),
        write("collection/measure/src/bin/other.rs","fn main(){println!(\"other\");}"),
        call("cargo",json!({"path":"collection","manifest":"measure/Cargo.toml","bin":"rectangle","operation":"run"})),
        call("publish",json!({"path":"collection","manifest":"measure/Cargo.toml"})),
        write("collection/words/Cargo.toml",&manifest("words")),
        write("collection/words/src/main.rs","fn main(){println!(\"{}\",std::env::args().nth(1).unwrap().split_whitespace().count());}"),
        write("collection/words/README.md","Count whitespace-separated words."),
        call("publish",json!({"path":"collection","manifest":"words/Cargo.toml"})),
        write("collection/routes/Cargo.toml",&manifest("routes")),
        write("collection/routes/src/main.rs","fn main(){let edges=[(0,1),(1,2),(0,3)];let n=edges.iter().filter(|(a,_)|*a==0).count();println!(\"{n}\");}"),
        call("publish",json!({"path":"collection","manifest":"routes/Cargo.toml"})),
    ]);
    assert_eq!(evidence(&second, 6)["stdout"], "56\n");
    assert!(second.turns[1].observation.as_ref().unwrap().contains("pub fn area"));
    let revision = anatomy.policy.revision.clone();
    assert_ne!(revision, library_rev);
    fs::remove_dir_all(root.join("second")).unwrap();

    // A restricted frozen session can inspect and invoke every package with
    // arbitrary Cargo selectors. Deliberately pass excess caps to test policy.
    anatomy.policy = LimbPolicy { revision: revision.clone(), morph: false, generated_code: false };
    let frozen = run_session(
        root,
        "frozen",
        &mut anatomy,
        vec![
            call("limb_file", json!({})),
            call("limb_run", json!({"manifest":"measure/Cargo.toml","bin":"rectangle"})),
            call("limb_run", json!({"manifest":"words/Cargo.toml","args":["fresh unseen input"]})),
            call("limb_run", json!({"manifest":"routes/Cargo.toml"})),
            call("limb_run", json!({"manifest":"measure/Cargo.toml"})),
            call("publish", json!({})),
            call("cargo", json!({"operation":"run"})),
            call("run_tests", json!({})),
            call("run", json!({"args":[]})),
            call("spawn", json!({"morph":true})),
        ],
    );
    for (index, output) in [(1, "56\n"), (2, "3\n"), (3, "2\n")] {
        let proof = evidence(&frozen, index);
        assert_eq!(proof["stdout"], output);
        assert_eq!(proof["source_revision"], revision);
        assert_eq!(proof["binary_sha256"].as_str().unwrap().len(), 64);
        assert_eq!(proof["lock_sha256"].as_str().unwrap().len(), 64);
        assert!(proof["dependencies"]["resolve"]["nodes"].is_array());
    }
    assert_eq!(frozen.budget.failure_count, 6);
    assert!(frozen.turns[4]
        .observation
        .as_ref()
        .unwrap()
        .contains("select exactly one executable"));
    assert_eq!(store.revision().unwrap(), revision);

    // Independent temporary-code authority permits editing and executing a
    // disposable checkout, but the original revision still executes identically.
    anatomy.policy.generated_code = true;
    let adaptive = run_session(
        root,
        "adaptive",
        &mut anatomy,
        vec![
            call("limb_checkout", json!({"path":"scratch"})),
            write("scratch/words/src/main.rs", "fn main(){println!(\"temporary\");}"),
            call(
                "cargo",
                json!({"path":"scratch","manifest":"words/Cargo.toml","operation":"run"}),
            ),
            call("publish", json!({"path":"scratch","manifest":"words/Cargo.toml"})),
            call("limb_run", json!({"manifest":"words/Cargo.toml","args":["two words"]})),
        ],
    );
    assert_eq!(evidence(&adaptive, 2)["stdout"], "temporary\n");
    assert_eq!(evidence(&adaptive, 4)["stdout"], "2\n");
    assert_eq!(adaptive.budget.failure_count, 1);
    assert_eq!(store.revision().unwrap(), revision);
    let restored = root.join("old");
    store.restore(&library_rev, &restored).unwrap();
    assert!(restored.join("geometry/src/lib.rs").exists());
    assert!(!restored.join("words").exists());
}

#[test]
fn invalid_candidates_do_not_advance_the_pin() {
    let dir = tempfile::tempdir().unwrap();
    let store = LimbStore::init(&dir.path().join("repo")).unwrap();
    let revision = store.revision().unwrap();
    let policy = LimbPolicy { revision: revision.clone(), morph: true, generated_code: true };
    let computer = LocalComputer::new(dir.path().join("candidate")).unwrap();
    computer.write_file("Cargo.toml", &manifest("broken")).unwrap();
    computer.write_file("src/lib.rs", "#[test]fn fails(){panic!(\"bad\");}").unwrap();
    let request = CargoRequest::default();
    let publish = || {
        store.publish_candidate(
            &policy,
            computer.root(),
            &request,
            &[],
            Duration::from_secs(60),
            &AtomicBool::new(false),
        )
    };
    assert!(publish().is_err());
    computer.write_file("src/lib.rs", "pub fn works(){}").unwrap();
    std::os::unix::fs::symlink(dir.path(), computer.root().join("escape")).unwrap();
    assert!(publish().unwrap_err().contains("unsupported source entry"));
    fs::remove_file(computer.root().join("escape")).unwrap();
    let external = LocalComputer::new(dir.path().join("external")).unwrap();
    external.write_file("Cargo.toml", &manifest("outside")).unwrap();
    external.write_file("src/lib.rs", "pub fn outside(){}").unwrap();
    computer
        .write_file(
            "Cargo.toml",
            &format!(
                "{}\n[dependencies]\noutside={{path={:?}}}\n",
                manifest("broken"),
                external.root().display().to_string()
            ),
        )
        .unwrap();
    assert!(publish().unwrap_err().contains("path dependency escapes"));
    computer.write_file("Cargo.toml", &manifest("broken")).unwrap();
    computer
        .write_file("build.rs", "fn main(){std::fs::write(\"mutated.txt\",\"bad\").unwrap();}")
        .unwrap();
    assert!(publish().unwrap_err().contains("source changed"));
    fs::remove_file(computer.root().join("build.rs")).unwrap();
    // An ordinary source tree with a binary data fixture survives retention exactly.
    fs::write(computer.root().join("sample.bin"), [0, 255, 1, 128]).unwrap();
    computer.write_file(".gitattributes", "*.rs text eol=lf").unwrap();
    computer.write_file("src/target/data.txt", "ordinary directory").unwrap();
    computer.write_file("helper.sh", "#!/bin/sh\nexit 0\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(computer.root().join("helper.sh"), fs::Permissions::from_mode(0o755))
        .unwrap();
    let rev = publish().unwrap();
    let target = dir.path().join("restored");
    store.restore(&rev, &target).unwrap();
    assert_eq!(fs::read(target.join("sample.bin")).unwrap(), [0, 255, 1, 128]);
    assert!(target.join("Cargo.lock").exists());
    assert_eq!(
        fs::read_to_string(target.join("src/target/data.txt")).unwrap(),
        "ordinary directory"
    );
    assert_ne!(fs::metadata(target.join("helper.sh")).unwrap().permissions().mode() & 0o111, 0);
    assert_ne!(store.revision().unwrap(), revision);
}

/// Run develop and reuse in separate disposable worker processes using a
/// shared controller-owned repository. See the roadmap for the commands.
#[test]
#[ignore = "requires a provisioned disposable SSH worker and shared experiment directory"]
fn ordinary_limb_session_on_remote_computer() {
    use mini_harness::ssh::SshComputer;
    let dir = std::path::PathBuf::from(std::env::var("MINI_HARNESS_MILESTONE_DIR").unwrap());
    let phase = std::env::var("MINI_HARNESS_MILESTONE_PHASE").unwrap();
    let worker = SshComputer::new("mini-harness-worker".into()).unwrap();
    assert!(worker.read_file("Cargo.toml", None, None).is_err());
    let repo = dir.join("remote-limbs");
    let development = phase == "develop";
    let store =
        if development { LimbStore::init(&repo).unwrap() } else { LimbStore::open(&repo).unwrap() };
    let revision = store.revision().unwrap();
    let mut anatomy = LimbSession::new(
        &store,
        LimbPolicy { revision: revision.clone(), morph: development, generated_code: development },
        Some(&worker),
    );
    let mut journal = JsonlStore::new(dir.join(format!("remote-{phase}.jsonl"))).unwrap();
    let mut session =
        Session::new(&phase, "Compute the length of an input string in Unicode scalar values", 12);
    let mut script = if development {
        vec![
            write("Cargo.toml", &manifest("unicode-count")),
            write(
                "src/main.rs",
                "fn main(){println!(\"{}\",std::env::args().nth(1).unwrap().chars().count())}",
            ),
            call("cargo", json!({"operation":"run","args":["héllo"]})),
            call("publish", json!({})),
        ]
    } else {
        vec![
            call("limb_file", json!({})),
            call("limb_run", json!({"args":["été ☀"]})),
            call("publish", json!({})),
        ]
    };
    script.push(Decision::final_answer("Done"));
    let caps = HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::RunGeneratedCode,
        Capability::RunRetained,
        Capability::Publish,
    ]);
    assert_eq!(
        run_with_limbs(
            &mut session,
            &mut FakeModel::from_decisions(script),
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut journal,
            &worker,
            &caps,
            &mut anatomy
        ),
        RunStatus::Completed
    );
    if development {
        assert_eq!(evidence(&session, 2)["stdout"], "5\n");
        assert_ne!(store.revision().unwrap(), revision, "{:?}", session.turns);
    } else {
        let proof = evidence(&session, 1);
        assert_eq!(proof["stdout"], "5\n");
        assert_eq!(proof["source_revision"], revision);
        assert_eq!(proof["os"], "linux");
        assert_eq!(session.budget.failure_count, 1);
        assert_eq!(store.revision().unwrap(), revision);
        assert!(worker.read_file("Cargo.toml", None, None).is_err());
    }
}

#[test]
fn frozen_parent_can_delegate_without_granting_morphability() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let retained = LimbStore::init(&root.join("repo")).unwrap();
    let revision = retained.revision().unwrap();
    let policy = LimbPolicy { revision: revision.clone(), morph: false, generated_code: false };
    let mut anatomy = LimbSession::new(&retained, policy, None);
    let computer = LocalComputer::new(root.join("workspace")).unwrap();
    let mut journal = JsonlStore::new(root.join("parent.jsonl")).unwrap();
    let child = FakeModel::from_decisions(vec![
        call("publish", json!({})),
        call("cargo", json!({"operation":"run"})),
        write("answer.txt", "verified child output"),
        Decision::final_answer("Done"),
    ]);
    // Keep the child script owned by the model so it runs in the existing
    // recursive controller with the parent's actual inherited grants.
    let mut model = FakeModel::from_decisions(vec![
        call("spawn",json!({"subtask":"Write the answer","max_steps":5,"path":"answer.txt","expected":"verified child output"})),
        call("join",json!({"id":"child-1","destination":"answer.txt"})),
        Decision::final_answer("Done"),
    ]).with_children(vec![child]);
    let mut session = Session::new("parent", "Obtain the child artifact", 12).with_acceptance(
        mini_harness::types::AcceptanceCriteria::FileContains {
            path: "answer.txt".into(),
            expected: "verified child output".into(),
        },
    );
    let caps = HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::LaunchHarness,
        Capability::Publish,
        Capability::RunGeneratedCode,
    ]);
    assert_eq!(
        run_with_limbs(
            &mut session,
            &mut model,
            &ToolRegistry::new(),
            &ContextConfig::default(),
            &mut journal,
            &computer,
            &caps,
            &mut anatomy
        ),
        RunStatus::Completed
    );
    assert_eq!(retained.revision().unwrap(), revision);
    let events =
        JsonlStore::read_events(&root.join("parent.children/child-1/events.jsonl")).unwrap();
    assert_eq!(events.iter().filter(|event| event.payload["is_error"] == true).count(), 2);
}
