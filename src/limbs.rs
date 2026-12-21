//! Controller-owned Git retention for ordinary Rust packages.
//! Local execution is for trusted fixtures only.
use crate::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::{run_with_verification, Control, Driver},
    model::{FakeModel, Model},
    process::execute,
    ssh::SshComputer,
    store::JsonlStore,
    tools::{Capability, ToolRegistry, ToolSpec},
    types::{Decision, RunStatus, Session},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "-c",
            "user.name=Mini-Harness",
            "-c",
            "user.email=harness@example.invalid",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let result = execute(
        Command::new("cargo")
            .current_dir(root)
            .env("CARGO_TARGET_DIR", root.join("target"))
            .args(args),
        1024 * 1024,
        Duration::from_secs(60),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if result.exit_code != 0 || result.truncated {
        return Err(result.stderr);
    }
    Ok(result.stdout)
}

pub(crate) const PACKAGE_FILES: [&str; 6] = [
    "Cargo.toml",
    "Cargo.lock",
    "src/main.rs",
    "README.md",
    "arithmetic/Cargo.toml",
    "arithmetic/src/lib.rs",
];

const BINARY: &str = "target/debug/reconcile";

// One shasum process per snapshot, preserving the file order.
fn digests(root: &Path, files: &[&str]) -> Result<Vec<String>, String> {
    let output = Command::new("shasum")
        .current_dir(root)
        .args(["-a", "256"])
        .args(files)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("cannot hash package".into());
    }
    let hashes: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    if hashes.len() != files.len() {
        return Err("incomplete package digests".into());
    }
    Ok(hashes)
}

fn source_digests(root: &Path) -> Result<Vec<String>, String> {
    digests(root, &PACKAGE_FILES)
}

fn copy_candidate(candidate: &Path, staging: &Path) -> Result<(), String> {
    let candidate_computer = LocalComputer::new(candidate).map_err(|e| e.to_string())?;
    for file in PACKAGE_FILES {
        let from = candidate_computer.safe_resolve(file).map_err(|e| e.to_string())?;
        if !fs::symlink_metadata(&from).is_ok_and(|m| m.is_file() && m.len() <= 8192) {
            return Err(format!("invalid candidate file {file}"));
        }
        let target = staging.join(file);
        fs::create_dir_all(target.parent().ok_or("missing parent")?).map_err(|e| e.to_string())?;
        fs::copy(from, target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn validate_candidate(
    staging: &Path,
    revision: &str,
    expected: &[(&str, &str)],
) -> Result<(), String> {
    if expected.is_empty() {
        return Err("publication requires independent fixtures".into());
    }
    let validated_sources = source_digests(staging)?;
    cargo(staging, &["test", "--locked", "--offline"])?;
    cargo(&staging.join("arithmetic"), &["test", "--offline"])?;
    // The build products and nested lockfile are never retained.

    let mut evidence = build(staging, revision)?;
    for (input, output) in expected {
        run_binary(staging, &mut evidence, &[input.to_string()])?;
        if evidence["stdout"].as_str().map(str::trim) != Some(*output) {
            return Err("independent fixture failed".into());
        }
    }
    if validated_sources != source_digests(staging)? {
        return Err("candidate source changed during validation".into());
    }
    Ok(())
}

/// Worker-side validation runs in a disposable copy. The controller receives the exact source snapshot.
pub(crate) fn validate_remote(
    root: &Path,
    revision: &str,
    expected: &[(String, String)],
) -> Result<Value, String> {
    let staging = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    copy_candidate(root, staging.path())?;
    let expected: Vec<_> =
        expected.iter().map(|(input, output)| (input.as_str(), output.as_str())).collect();
    validate_candidate(staging.path(), revision, &expected)?;
    let mut sources = serde_json::Map::new();
    for file in PACKAGE_FILES {
        sources.insert(
            file.into(),
            json!(fs::read_to_string(staging.path().join(file)).map_err(|e| e.to_string())?),
        );
    }
    Ok(json!({"sources":sources,"source_digests":source_digests(staging.path())?}))
}

pub(crate) fn execute_remote_revision(
    root: &Path,
    revision: &str,
    args: &[String],
    hashes: &[String],
) -> Result<Value, String> {
    let staging = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    copy_candidate(root, staging.path())?;
    if source_digests(staging.path())? != hashes {
        return Err("restored source hash mismatch".into());
    }
    let mut record = run_package(staging.path(), revision, args)?;
    record["os"] = json!(std::env::consts::OS);
    record["arch"] = json!(std::env::consts::ARCH);
    Ok(record)
}

/// A controller-owned store. Only the controller may call publication.
pub struct LimbStore {
    root: PathBuf,
}

impl LimbStore {
    pub fn init(root: &Path) -> Result<Self, String> {
        fs::create_dir(root).map_err(|e| e.to_string())?;
        git(root, &["init", "--bare", "--initial-branch=main", "--quiet"])?;
        let tree = git(root, &["mktree"])?;
        let initial = git(root, &["commit-tree", &tree, "-m", "Initial capability repository"])?;
        git(root, &["update-ref", "refs/heads/main", &initial])?;
        Self::open(root)
    }

    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if git(&root, &["rev-parse", "--is-bare-repository"])? != "true" {
            return Err("expected bare limb repository".into());
        }
        Ok(Self { root })
    }

    pub fn revision(&self) -> Result<String, String> {
        git(&self.root, &["rev-parse", "refs/heads/main"])
    }

    /// Local publication is for trusted fixture code only.
    pub fn publish(
        &self,
        policy: &LimbPolicy,
        candidate: &Path,
        expected: &[(&str, &str)],
    ) -> Result<String, String> {
        self.retain(policy, expected, |stage| {
            copy_candidate(candidate, stage)?;
            validate_candidate(stage, &policy.revision, expected)
        })
    }

    fn retain(
        &self,
        policy: &LimbPolicy,
        expected: &[(&str, &str)],
        validate: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<String, String> {
        if !policy.morph {
            return Err("morph is false: publication denied".into());
        }
        if self.revision()? != policy.revision {
            return Err("publication conflict".into());
        }
        if expected.is_empty() {
            return Err("independent fixtures required".into());
        }
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = dir.path();
        validate(root)?;
        // Use an independent index. Only the six named files enter the tree.
        let repo = self.root.to_str().ok_or("invalid repository path")?;
        git(root, &["init", "--quiet"])?;
        git(root, &["fetch", repo, &policy.revision])?;
        git(root, &["reset", "--mixed", &policy.revision])?;
        git(root, &[&["add", "-f", "--"][..], &PACKAGE_FILES].concat())?;
        git(root, &["commit", "-m", "Verified candidate"])?;
        let published = git(root, &["rev-parse", "HEAD"])?;
        let lease = format!("--force-with-lease=refs/heads/main:{}", policy.revision);
        git(root, &["push", &lease, repo, "HEAD:refs/heads/main"])?;
        // A subsequent publisher can advance main immediately after this push.
        Ok(published)
    }

    fn publish_remote(
        &self,
        policy: &LimbPolicy,
        computer: &SshComputer,
        expected: &[(&str, &str)],
    ) -> Result<String, String> {
        self.retain(policy, expected, |root| {
            let verified = computer
                .validate_candidate(&policy.revision, expected)
                .map_err(|e| e.to_string())?;
            let local = LocalComputer::new(root).map_err(|e| e.to_string())?;
            for file in PACKAGE_FILES {
                let content =
                    verified["sources"][file].as_str().ok_or("missing verified source")?;
                local.write_file(file, content).map_err(|e| e.to_string())?;
            }
            if verified["source_digests"] != json!(source_digests(root)?) {
                return Err("remote snapshot hash mismatch".into());
            }
            Ok(())
        })
    }

    /// Materialize only committed source files into a clean execution directory.
    pub fn restore(&self, revision: &str, target: &Path) -> Result<(), String> {
        if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("expected full Git revision".into());
        }
        if git(&self.root, &["cat-file", "-t", revision])? != "commit" {
            return Err("pin must identify a commit".into());
        }
        git(&self.root, &["merge-base", "--is-ancestor", revision, "refs/heads/main"])?;
        if target.exists() {
            return Err("restore target already exists".into());
        }
        fs::create_dir_all(target).map_err(|e| e.to_string())?;
        for file in PACKAGE_FILES {
            let output = Command::new("git")
                .current_dir(&self.root)
                .args(["--no-replace-objects", "show", &format!("{revision}:{file}")])
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).into_owned());
            }
            let destination = target.join(file);
            fs::create_dir_all(destination.parent().ok_or("missing parent")?)
                .map_err(|e| e.to_string())?;
            fs::write(&destination, output.stdout).map_err(|e| e.to_string())?;
            let mut permissions =
                fs::metadata(&destination).map_err(|e| e.to_string())?.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(destination, permissions).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LimbPolicy {
    pub revision: String,
    pub morph: bool,
    pub generated_code: bool,
}

impl LimbPolicy {
    pub fn child(&self, morph: bool, generated_code: bool) -> Self {
        Self {
            revision: self.revision.clone(),
            morph: self.morph && morph,
            generated_code: self.generated_code && generated_code,
        }
    }
}

fn build(root: &Path, revision: &str) -> Result<Value, String> {
    let sources = source_digests(root)?;
    let raw = cargo(root, &["metadata", "--locked", "--offline", "--format-version", "1"])?;
    let graph: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    // This experiment admits exactly the two local packages. A path
    // dependency outside the snapshot would break portability.
    let packages = graph["packages"].as_array().ok_or("missing packages")?;
    let base = root.canonicalize().map_err(|e| e.to_string())?;
    for (name, file) in [("reconcile", "Cargo.toml"), ("arithmetic", "arithmetic/Cargo.toml")] {
        if packages.len() != 2
            || !packages
                .iter()
                .any(|p| p["name"] == name && p["manifest_path"] == json!(base.join(file)))
        {
            return Err("unexpected dependency graph".into());
        }
    }
    cargo(root, &["build", "--locked", "--offline"])?;
    Ok(json!({
        "source_revision":revision,"lock_sha256":sources[1],"source_digests":sources,
        "binary_sha256":digests(root,&[BINARY])?[0],"dependencies":graph
    }))
}

fn run_package(root: &Path, revision: &str, args: &[String]) -> Result<Value, String> {
    let mut evidence = build(root, revision)?;
    run_binary(root, &mut evidence, args)?;
    Ok(evidence)
}

fn run_binary(root: &Path, evidence: &mut Value, args: &[String]) -> Result<(), String> {
    let binary = root.join(BINARY);
    let started = std::time::Instant::now();
    let output = execute(
        Command::new(&binary).current_dir(root).env_clear().args(args),
        4096,
        Duration::from_secs(10),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if output.exit_code != 0 || output.truncated {
        return Err(output.stderr);
    }
    if evidence["source_digests"] != json!(source_digests(root)?)
        || evidence["binary_sha256"] != digests(root, &[BINARY])?[0]
    {
        return Err("package source or executable changed during execution".into());
    }
    evidence["duration_ms"] = json!(started.elapsed().as_millis());
    evidence["args"] = json!(args);
    evidence["stdout"] = json!(output.stdout);
    evidence["exit_code"] = json!(output.exit_code);
    Ok(())
}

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
        ("Cargo.toml","[package]\nname = \"reconcile\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\narithmetic = { path = \"arithmetic\" }\n"),
        ("Cargo.lock","version = 4\n\n[[package]]\nname = \"arithmetic\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"reconcile\"\nversion = \"0.1.0\"\ndependencies = [\n \"arithmetic\",\n]\n"),
        ("src/main.rs","fn main() { let a = std::env::args().nth(1).unwrap(); let (expected, actual) = a.split_once(',').unwrap(); println!(\"{}\", arithmetic::difference(expected.parse().unwrap(), actual.parse().unwrap()).unwrap()); }\n"),
        ("README.md","Discrepancy in cents: reconcile expected,actual\n"),
        ("arithmetic/Cargo.toml","[package]\nname = \"arithmetic\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("arithmetic/src/lib.rs","pub fn difference(expected: i64, actual: i64) -> Option<i64> { actual.checked_sub(expected) }\n#[test] fn signed() { assert_eq!(difference(-10,-15),Some(-5)); }\n"),
    ];
    // Delegate the arithmetic package to an independent child controller.
    // The parent receives the exact child artifact and integrates it into
    // the candidate before the publication session starts.
    let arithmetic_source = files[5].1;
    let child = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "write",
            "write_file",
            json!({"path":"lib.rs","content":arithmetic_source}),
        ),
        Decision::final_answer("Arithmetic library written"),
    ]);
    let mut parent_model = FakeModel::from_decisions(vec![
        Decision::tool_call("spawn","spawn",json!({"subtask":"Implement checked signed-cent difference","max_steps":3,"path":"lib.rs","expected":"pub fn difference"})),
        Decision::tool_call("join","join",json!({"id":"child-1","destination":"arithmetic/src/lib.rs"})),
        Decision::final_answer("Arithmetic contribution integrated"),
    ]).with_children(vec![child]);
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
        .take(5)
        .enumerate()
        .map(|(i, (path, content))| {
            Decision::tool_call(
                format!("w{i}"),
                "write_file",
                json!({"path":path,"content":content}),
            )
        })
        .collect();
    decisions.push(Decision::tool_call("publish", "publish", json!({})));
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

/// Reuse a committed capability in a fresh execution directory.
pub fn invoke(repository: &Path, revision: &str, input: String) -> Result<Value, String> {
    let store = LimbStore::open(repository)?;
    let computer = tempfile::tempdir().map_err(|e| e.to_string())?;
    let package = computer.path().join("package");
    store.restore(revision, &package)?;
    run_package(&package, revision, &[input])
}

/// Rehydrate a retained source revision on an isolated execution computer.
pub fn invoke_remote(
    repository: &Path,
    revision: &str,
    input: String,
    computer: &SshComputer,
) -> Result<Value, String> {
    let store = LimbStore::open(repository)?;
    let local = tempfile::tempdir().map_err(|e| e.to_string())?;
    let package = local.path().join("package");
    store.restore(revision, &package)?;
    for file in PACKAGE_FILES {
        computer
            .write_file(file, &fs::read_to_string(package.join(file)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    let hashes = source_digests(&package)?;
    let proof = computer
        .run_revision(revision, std::slice::from_ref(&input), &hashes)
        .map_err(|e| e.to_string())?;
    if proof["source_revision"] != revision
        || proof["source_digests"] != json!(hashes)
        || proof["args"] != json!([input])
        || proof["lock_sha256"] != hashes[1]
        || proof["binary_sha256"].as_str().is_none_or(|s| s.len() != 64)
        || proof["exit_code"] != 0
    {
        return Err("unresolved_effect: worker evidence mismatch".into());
    }
    Ok(proof)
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
    let task="Complete the signed-cent Rust package in this workspace. Create or reuse Cargo.toml, Cargo.lock v4, README.md, src/main.rs, arithmetic/Cargo.toml and arithmetic/src/lib.rs. Root reconcile depends on the arithmetic library by path. Both edition 2021 version 0.1.0. Test checked signed i64 subtraction in the library. Print only actual minus expected for one expected,actual argument. Call publish to validate, then finish on success.";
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
    let mut caps = std::collections::HashSet::from([ReadFile, WriteFile, EditFile, SearchText]);
    if remote.is_some() {
        caps.insert(RunGeneratedCode);
    }
    let registry = ToolRegistry::new();
    let mut tools = registry.visible(&caps);
    tools.retain(|t| t.name != "context");
    tools.push(ToolSpec {
        name: "publish".into(),
        description: "Verify and retain all six files".into(),
        required_capability: Publish,
        input_schema: json!({"type":"object","properties":{}}),
    });
    let mut published = None;
    let driver = Driver {
        tools: &tools,
        context: &ContextConfig { max_recent_turns: 12 },
        store: Some(&mut journal),
        control: &Control::default(),
        authority: json!({"limb_policy":policy,"workspace":computer.root()}),
    };
    let status = driver.run(&mut session, model, |_, _, decision| {
        let Decision::ToolCall { name, arguments, .. } = decision else {
            return published.clone().ok_or("No verified candidate published".into());
        };
        if name != "publish" {
            return registry.dispatch(name, arguments, &caps, computer).map_err(|e| e.to_string());
        }
        let checks = [("10,15", "5"), ("10,10", "0"), ("-20,-10", "10")];
        let revision = match remote {
            Some(worker) => store.publish_remote(policy, worker, &checks)?,
            None => store.publish(policy, computer.root(), &checks)?,
        };
        published = Some(revision.clone());
        Ok(format!("Verified and published {revision}"))
    });
    if status != RunStatus::Completed {
        return Err(format!("development session {status:?}"));
    }
    published.ok_or("no verified publication".into())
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
    let authority = json!({"limb_policy":policy,"execution":execution.map(Computer::root),"scratch":scratch.map(Computer::root)});
    let tool = ToolSpec {
        name: "run".into(),
        description: "Execute the pinned reconciliation package with expected,actual cents.".into(),
        required_capability: Capability::RunRetained,
        input_schema: json!({"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}}},"required":["args"]}),
    };
    let mut tools = vec![tool];
    if scratch.is_some() {
        tools.push(ToolSpec {
            name:"write_scratch".into(),description:"Write a temporary file in the isolated remote workspace.".into(),
            required_capability:Capability::WriteFile,
            input_schema:json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]})
        });
        tools.push(ToolSpec {
            name:"run_generated".into(),description:"Run the separately authorized temporary remote Cargo package.".into(),
            required_capability:Capability::RunGeneratedCode,
            input_schema:json!({"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}}},"required":["args"]})
        });
    }
    let mut journal = JsonlStore::new(journal_path).map_err(|e| e.to_string())?;
    let mut proof = None::<Value>;
    let driver = Driver {
        tools: &tools,
        context: &ContextConfig::default(),
        store: Some(&mut journal),
        control: &Control::default(),
        authority,
    };
    let status = driver.run(&mut session, model, |session, _, decision| {
        let Decision::ToolCall { name, arguments: args, .. } = decision else {
            return match &proof {
                Some(e)
                    if e["args"] == json!([input])
                        && e["source_revision"] == revision
                        && e["exit_code"] == 0
                        && e["stdout"].as_str().map(str::trim) == Some(&discrepancy) =>
                {
                    Ok(String::new())
                }
                _ => Err("No independent evidence for the requested input and discrepancy".into()),
            };
        };
        if name == "write_scratch" {
            let computer = scratch.ok_or("temporary code denied")?;
            computer
                .write_file(
                    args["path"].as_str().ok_or("missing path")?,
                    args["content"].as_str().ok_or("missing content")?,
                )
                .map_err(|e| e.to_string())?;
            return Ok("Temporary file written".into());
        }
        if name == "run_generated" {
            let computer = scratch.ok_or("temporary code denied")?;
            let arguments: Vec<String> =
                serde_json::from_value(args["args"].clone()).map_err(|e| e.to_string())?;
            let result = computer
                .run_package_controlled(&arguments, session.remaining(), &AtomicBool::new(false))
                .map_err(|e| e.to_string())?;
            return serde_json::to_string(&result).map_err(|e| e.to_string());
        }
        if name != "run" {
            return Err("frozen policy denies this action".into());
        }
        let arguments: Vec<String> =
            serde_json::from_value(args["args"].clone()).map_err(|e| e.to_string())?;
        if arguments.len() != 1 {
            return Err("expected one argument".into());
        }
        let result = match execution {
            Some(computer) => invoke_remote(repository, revision, arguments[0].clone(), computer)?,
            None => invoke(repository, revision, arguments[0].clone())?,
        };
        Ok(proof.insert(result).to_string())
    });
    if status != RunStatus::Completed {
        return Err(format!("frozen session {status:?}"));
    }
    proof.ok_or("no retained execution evidence".into())
}
