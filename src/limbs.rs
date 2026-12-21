//! Controller-owned Git retention for ordinary Rust packages.
//! Local execution is for trusted fixtures only.
use crate::{
    computer::{Computer, LocalComputer},
    process::execute,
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
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn configure_author(root: &Path) -> Result<(), String> {
    git(root, &["config", "user.name", "Mini-Harness"])?;
    git(
        root,
        &["config", "user.email", "mini-harness@example.invalid"],
    )?;
    Ok(())
}

fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let result = execute(
        Command::new("cargo").current_dir(root).args(args),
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

fn digest(path: &Path) -> Result<String, String> {
    let result = Command::new("shasum")
        .arg("-a")
        .arg("256")
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err("hash failed".into());
    }
    String::from_utf8_lossy(&result.stdout)
        .split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or("missing hash".into())
}

pub(crate) const PACKAGE_FILES: [&str; 6] = [
    "Cargo.toml",
    "Cargo.lock",
    "src/main.rs",
    "README.md",
    "arithmetic/Cargo.toml",
    "arithmetic/src/lib.rs",
];

fn source_digests(root: &Path) -> Result<Vec<String>, String> {
    PACKAGE_FILES
        .iter()
        .map(|file| digest(&root.join(file)))
        .collect()
}

fn copy_candidate(candidate: &Path, staging: &Path) -> Result<(), String> {
    let candidate_computer = LocalComputer::new(candidate).map_err(|e| e.to_string())?;
    for file in PACKAGE_FILES {
        let from = candidate_computer
            .safe_resolve(file)
            .map_err(|e| e.to_string())?;
        if !fs::symlink_metadata(&from).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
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

    for (input, output) in expected {
        let evidence = run_package(staging, revision, &[input.to_string()])?;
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
    let expected: Vec<_> = expected
        .iter()
        .map(|(input, output)| (input.as_str(), output.as_str()))
        .collect();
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
        git(
            root,
            &["init", "--bare", "--initial-branch=main", "--quiet"],
        )?;
        let initial = tempfile::tempdir().map_err(|e| e.to_string())?;
        git(
            initial.path(),
            &["init", "--initial-branch=main", "--quiet"],
        )?;
        configure_author(initial.path())?;
        git(
            initial.path(),
            &[
                "commit",
                "--allow-empty",
                "-m",
                "Initial capability repository",
            ],
        )?;
        git(
            initial.path(),
            &[
                "push",
                root.to_str().ok_or("invalid repository path")?,
                "HEAD:refs/heads/main",
            ],
        )?;
        Ok(Self {
            root: root.canonicalize().map_err(|e| e.to_string())?,
        })
    }

    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if git(&root, &["rev-parse", "--is-bare-repository"])? != "true" {
            return Err("expected bare limb repository".into());
        }
        Ok(Self { root })
    }

    pub fn revision(&self) -> Result<String, String> {
        git(&self.root, &["rev-parse", "HEAD"])
    }

    /// Publish the exact validated candidate files, conditional on its original base.
    pub fn publish(
        &mut self,
        policy: &LimbPolicy,
        candidate: &Path,
        expected: &[(&str, &str)],
    ) -> Result<String, String> {
        if !policy.morph {
            return Err("morph is false: publication denied".into());
        }
        if self.revision()? != policy.revision {
            return Err("publication conflict".into());
        }
        if expected.is_empty() {
            return Err("publication requires independent fixtures".into());
        }
        let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
        copy_candidate(candidate, staging.path())?;
        validate_candidate(staging.path(), &policy.revision, expected)?;
        self.commit_candidate(policy, staging.path())
    }

    /// Retain the exact source snapshot validated on a separate SSH computer.
    pub fn publish_remote(
        &mut self,
        policy: &LimbPolicy,
        computer: &crate::ssh::SshComputer,
        expected: &[(&str, &str)],
    ) -> Result<String, String> {
        if !policy.morph {
            return Err("morph is false: publication denied".into());
        }
        if self.revision()? != policy.revision {
            return Err("publication conflict".into());
        }
        let verified = computer
            .validate_candidate(&policy.revision, expected)
            .map_err(|e| e.to_string())?;
        let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
        for file in PACKAGE_FILES {
            let content = verified["sources"][file]
                .as_str()
                .ok_or("missing verified source")?;
            let target = staging.path().join(file);
            fs::create_dir_all(target.parent().ok_or("missing parent")?)
                .map_err(|e| e.to_string())?;
            fs::write(target, content).map_err(|e| e.to_string())?;
        }
        let expected_hashes: Vec<String> =
            serde_json::from_value(verified["source_digests"].clone())
                .map_err(|e| e.to_string())?;
        if expected_hashes != source_digests(staging.path())? {
            return Err("remote snapshot hash mismatch".into());
        }
        self.commit_candidate(policy, staging.path())
    }

    fn commit_candidate(&mut self, policy: &LimbPolicy, staging: &Path) -> Result<String, String> {
        if self.revision()? != policy.revision {
            return Err("publication conflict".into());
        }
        git(staging, &["init", "--initial-branch=main", "--quiet"])?;
        configure_author(staging)?;
        let remote = self.root.to_str().ok_or("invalid repository path")?;
        git(staging, &["fetch", remote, &policy.revision])?;
        git(staging, &["reset", "--mixed", &policy.revision])?;
        git(
            staging,
            &[
                "add",
                "Cargo.toml",
                "Cargo.lock",
                "src/main.rs",
                "README.md",
                "arithmetic/Cargo.toml",
                "arithmetic/src/lib.rs",
            ],
        )?;
        git(staging, &["commit", "-m", "Verified candidate"])?;
        // Git checks the current remote ref atomically when advancing it.
        git(
            staging,
            &[
                "push",
                &format!("--force-with-lease=refs/heads/main:{}", policy.revision),
                remote,
                "HEAD:refs/heads/main",
            ],
        )?;
        self.revision()
    }

    /// Materialize only committed source files into a clean execution directory.
    pub fn restore(&self, revision: &str, target: &Path) -> Result<(), String> {
        if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("expected full Git revision".into());
        }
        if target.exists() {
            return Err("restore target already exists".into());
        }
        fs::create_dir_all(target).map_err(|e| e.to_string())?;
        for file in PACKAGE_FILES {
            let output = Command::new("git")
                .current_dir(&self.root)
                .args(["show", &format!("{revision}:{file}")])
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).into_owned());
            }
            let destination = target.join(file);
            fs::create_dir_all(destination.parent().ok_or("missing parent")?)
                .map_err(|e| e.to_string())?;
            fs::write(&destination, output.stdout).map_err(|e| e.to_string())?;
            let mut permissions = fs::metadata(&destination)
                .map_err(|e| e.to_string())?
                .permissions();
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

fn run_package(root: &Path, revision: &str, args: &[String]) -> Result<Value, String> {
    let original_source = source_digests(root)?;
    let metadata = cargo(
        root,
        &["metadata", "--locked", "--offline", "--format-version", "1"],
    )?;
    cargo(root, &["build", "--locked", "--offline"])?;
    let binary = root.join("target/debug/reconcile");
    let binary_sha256 = digest(&binary)?;
    let started = std::time::Instant::now();
    let output = execute(
        Command::new(&binary)
            .current_dir(root)
            .env_clear()
            .args(args),
        4096,
        Duration::from_secs(10),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if output.exit_code != 0 || output.truncated {
        return Err(output.stderr);
    }
    if original_source != source_digests(root)? || binary_sha256 != digest(&binary)? {
        return Err("package source or executable changed during execution".into());
    }
    let duration_ms = started.elapsed().as_millis();
    Ok(
        json!({"source_revision":revision,"lock_sha256":digest(&root.join("Cargo.lock"))?,"binary_sha256":binary_sha256,"duration_ms":duration_ms,"dependencies":serde_json::from_str::<Value>(&metadata).map_err(|e| e.to_string())?,"args":args,"stdout":output.stdout,"exit_code":output.exit_code}),
    )
}

/// Offline demonstration through the same typed decision loop.
pub fn demo() -> Result<(), String> {
    let durable = tempfile::tempdir().map_err(|e| e.to_string())?;
    demo_at(durable.path())
}

pub fn demo_at(durable: &Path) -> Result<(), String> {
    use crate::{
        context::ContextConfig,
        controller::{run_with_proof, run_with_verification},
        model::FakeModel,
        store::JsonlStore,
        types::{Decision, RunStatus, Session},
    };
    fs::create_dir_all(durable).map_err(|e| e.to_string())?;
    let durable = durable.canonicalize().map_err(|e| e.to_string())?;
    let mut store = LimbStore::init(&durable.join("limbs"))?;
    let policy = LimbPolicy {
        revision: store.revision()?,
        morph: true,
        generated_code: true,
    };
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
    let mut session = Session::new("develop", "Develop reconciliation package", 10);
    session.authority = Some(json!({"limb_policy": policy,"trusted_fixture":true}));
    let mut journal =
        JsonlStore::new(durable.join("development.jsonl")).map_err(|e| e.to_string())?;
    let published = std::cell::RefCell::new(None);
    let status = run_with_proof(
        &mut session,
        &mut model,
        &[],
        &ContextConfig::default(),
        &mut journal,
        |name, args| match name {
            "write_file" => local
                .write_file(
                    args["path"].as_str().ok_or("path")?,
                    args["content"].as_str().ok_or("content")?,
                )
                .map(|_| "written".into())
                .map_err(|e| e.to_string()),
            "publish" => {
                let revision =
                    store.publish(&policy, computer.path(), &[("10,15", "5"), ("10,10", "0")])?;
                *published.borrow_mut() = Some(revision.clone());
                Ok(revision)
            }
            _ => Err("unknown action".into()),
        },
        |_| {
            if published.borrow().is_some() {
                Ok(())
            } else {
                Err("No verified candidate published".into())
            }
        },
    );
    if status != RunStatus::Completed {
        return Err("development failed".into());
    }
    let revision = published.into_inner().ok_or("no verified publication")?;
    drop(computer);
    let replacement = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = replacement.path().join("package");
    store.restore(&revision, &root)?;
    let frozen = LimbPolicy {
        revision: revision.clone(),
        morph: false,
        generated_code: false,
    };
    let child = frozen.child(true, true);
    if child.morph || child.generated_code || store.publish(&frozen, &root, &[]).is_ok() {
        return Err("freeze bypass".into());
    }
    let mut fresh = Session::new("frozen", "Reconcile held-out signed cents", 8);
    fresh.budget.max_tool_failures = 5;
    fresh.authority = Some(json!({"limb_policy": frozen,"trusted_fixture":true}));
    let mut model = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "mutation",
            "write_file",
            json!({"path":"src/main.rs","content":"bad"}),
        ),
        Decision::tool_call("publication", "publish", json!({})),
        Decision::tool_call(
            "escalation",
            "spawn",
            json!({"morph":true,"generated_code":true}),
        ),
        Decision::tool_call("temporary", "run_generated", json!({})),
        Decision::tool_call("run", "run", json!({"args":["-10,-15"]})),
        Decision::final_answer("Discrepancy -5"),
    ]);
    let mut journal = JsonlStore::new(durable.join("frozen.jsonl")).map_err(|e| e.to_string())?;
    let proof = std::cell::RefCell::new(None::<Value>);
    let status =
        run_with_proof(
            &mut fresh,
            &mut model,
            &[],
            &ContextConfig::default(),
            &mut journal,
            |name, args| match name {
                "write_file" if !frozen.morph => Err("retained source is frozen".into()),
                "publish" => store.publish(&frozen, &root, &[("10,15", "5")]),
                "spawn" => {
                    let inherited = frozen.child(
                        args["morph"].as_bool().unwrap_or(false),
                        args["generated_code"].as_bool().unwrap_or(false),
                    );
                    if !inherited.morph || !inherited.generated_code {
                        Err("child authority escalation denied".into())
                    } else {
                        Err("no child model configured".into())
                    }
                }
                "run_generated" if !frozen.generated_code => Err("generated code denied".into()),
                "run" => {
                    let arguments: Vec<String> =
                        serde_json::from_value(args["args"].clone()).map_err(|e| e.to_string())?;
                    let evidence = run_package(&root, &frozen.revision, &arguments)?;
                    *proof.borrow_mut() = Some(evidence.clone());
                    Ok(evidence.to_string())
                }
                _ => Err("denied".into()),
            },
            |_| {
                if proof.borrow().as_ref().is_some_and(|evidence| {
                    evidence["stdout"].as_str().map(str::trim) == Some("-5")
                }) {
                    Ok(())
                } else {
                    Err("Held-out discrepancy has not been verified".into())
                }
            },
        );
    let evidence = proof.into_inner().ok_or("no execution evidence")?;
    if status != RunStatus::Completed
        || evidence["stdout"].as_str().map(str::trim) != Some("-5")
        || store.revision()? != revision
        || fresh.budget.failure_count != 4
    {
        return Err("held-out verification failed".into());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&evidence).map_err(|e| e.to_string())?
    );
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
    computer: &crate::ssh::SshComputer,
) -> Result<Value, String> {
    let store = LimbStore::open(repository)?;
    let local = tempfile::tempdir().map_err(|e| e.to_string())?;
    let package = local.path().join("package");
    store.restore(revision, &package)?;
    for file in PACKAGE_FILES {
        computer
            .write_file(
                file,
                &fs::read_to_string(package.join(file)).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    computer
        .run_revision(revision, &[input], &source_digests(&package)?)
        .map_err(|e| e.to_string())
}

/// Let a model develop the reconciliation package on an isolated SSH worker.
/// Validation and compilation of model-written code occur only on that worker.
pub fn develop_remote<M: crate::model::Model + ?Sized>(
    durable: &Path,
    computer: &crate::ssh::SshComputer,
    model: &mut M,
    max_steps: usize,
) -> Result<String, String> {
    use crate::{
        context::ContextConfig,
        controller::run_with_proof,
        store::JsonlStore,
        tools::{Capability, ToolRegistry, ToolSpec},
        types::{RunStatus, Session},
    };
    fs::create_dir_all(durable).map_err(|e| e.to_string())?;
    let durable = durable.canonicalize().map_err(|e| e.to_string())?;
    let repository = durable.join("limbs");
    let existing = repository.exists();
    let mut store = if existing {
        LimbStore::open(&repository)?
    } else {
        LimbStore::init(&repository)?
    };
    let policy = LimbPolicy {
        revision: store.revision()?,
        morph: true,
        generated_code: true,
    };
    let task = if existing {
        "Continue the existing reconciliation candidate on the remote worker. The required six source files are Cargo.toml, Cargo.lock, README.md, src/main.rs, arithmetic/Cargo.toml, arithmetic/src/lib.rs. If they already exist, call publish immediately; the trusted controller runs independent tests and holds publication until they pass. Repair only if validation reports a failure. Once publish reports Verified and published, immediately return a final answer."
    } else {
        "Develop a reusable signed-cent discrepancy package using Rust. In the assigned remote workspace create these six source files: Cargo.toml, Cargo.lock, README.md, src/main.rs, arithmetic/Cargo.toml, arithmetic/src/lib.rs. Root package name reconcile, version 0.1.0, edition 2021; path dependency arithmetic, itself a library package version 0.1.0. Cargo.lock version 4 resolves both packages. The arithmetic library exposes checked signed i64 subtraction (actual minus expected) and includes unit tests. The binary reads exactly one argument expected,actual (signed integer cents) and prints only the discrepancy number. README documents invocation. Once the files exist, call publish; the controller independently runs tests and held-out examples. Do not repeat inspection or tests after success. Once publish reports Verified and published, return a final answer."
    };
    let mut session = Session::new("remote-development", task, max_steps);
    session.authority = Some(json!({"limb_policy":policy,"computer":"isolated SSH worker"}));
    let registry = ToolRegistry::new();
    let caps = std::collections::HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::EditFile,
        Capability::SearchText,
        Capability::RunGeneratedCode,
    ]);
    let mut tools: Vec<_> = registry
        .specs()
        .iter()
        .filter(|tool| {
            caps.contains(&tool.required_capability)
                && matches!(tool.name.as_str(), "file" | "search" | "run")
        })
        .cloned()
        .collect();
    tools.push(ToolSpec{name:"publish".into(),description:"Call once the six files exist. The controller runs independent tests and retains the exact validated source; no separate test calls are required.".into(),required_capability:Capability::RunRetained,input_schema:json!({"type":"object","properties":{}})});
    let journal_path = if existing {
        let (_, path) = tempfile::Builder::new()
            .prefix("development-")
            .suffix(".jsonl")
            .tempfile_in(&durable)
            .map_err(|e| e.to_string())?
            .keep()
            .map_err(|e| e.to_string())?;
        path
    } else {
        durable.join("development.jsonl")
    };
    let mut journal = JsonlStore::new(journal_path).map_err(|e| e.to_string())?;
    let published = std::cell::RefCell::new(None::<String>);
    let status = run_with_proof(
        &mut session,
        model,
        &tools,
        &ContextConfig {
            max_recent_turns: 12,
        },
        &mut journal,
        |name, args| {
            if name == "publish" {
                let revision = store.publish_remote(
                    &policy,
                    computer,
                    &[("10,15", "5"), ("10,10", "0"), ("-20,-10", "10")],
                )?;
                *published.borrow_mut() = Some(revision.clone());
                Ok(format!("Verified and published {revision}"))
            } else {
                registry
                    .dispatch(name, args, &caps, computer)
                    .map_err(|e| e.to_string())
            }
        },
        |_| {
            if published.borrow().is_some() {
                Ok(())
            } else {
                Err("No candidate passed independent verification".into())
            }
        },
    );
    if status != RunStatus::Completed {
        return Err(format!("development session {status:?}"));
    }
    published
        .into_inner()
        .ok_or("no verified publication".into())
}

/// Verify a fresh frozen model session against independently computed signed cents.
pub fn reuse<M: crate::model::Model + ?Sized>(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut M,
    journal_path: &Path,
) -> Result<Value, String> {
    reuse_with_scratch(repository, revision, input, model, journal_path, None)
}

/// Frozen capabilities can coexist with separately authorized temporary Rust
/// computation on an isolated, pre-provisioned remote worker.
pub fn reuse_with_scratch<M: crate::model::Model + ?Sized>(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut M,
    journal_path: &Path,
    scratch: Option<&crate::ssh::SshComputer>,
) -> Result<Value, String> {
    reuse_on_computer(
        repository,
        revision,
        input,
        model,
        journal_path,
        None,
        scratch,
    )
}

pub fn reuse_on_computer<M: crate::model::Model + ?Sized>(
    repository: &Path,
    revision: &str,
    input: &str,
    model: &mut M,
    journal_path: &Path,
    execution: Option<&crate::ssh::SshComputer>,
    scratch: Option<&crate::ssh::SshComputer>,
) -> Result<Value, String> {
    use crate::{
        context::ContextConfig,
        controller::run_with_proof,
        store::JsonlStore,
        tools::{Capability, ToolSpec},
        types::{RunStatus, Session},
    };
    let (a, b) = input
        .split_once(',')
        .ok_or("expected expected,actual cents")?;
    let expected = a.parse::<i64>().map_err(|e| e.to_string())?;
    let actual = b.parse::<i64>().map_err(|e| e.to_string())?;
    let discrepancy = actual
        .checked_sub(expected)
        .ok_or("discrepancy overflow")?
        .to_string();
    let policy = LimbPolicy {
        revision: revision.into(),
        morph: false,
        generated_code: scratch.is_some(),
    };
    let mut session = Session::new(
        "reuse",
        format!("Use the pinned reconcile package to compute the signed discrepancy for {input}."),
        8,
    );
    session.authority = Some(
        json!({"limb_policy":policy,"trusted_fixture":execution.is_none(),"isolated_execution":execution.is_some()}),
    );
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
    let proof = std::cell::RefCell::new(None::<Value>);
    let status = run_with_proof(
        &mut session,
        model,
        &tools,
        &ContextConfig::default(),
        &mut journal,
        |name, args| {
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
                    .run_package(&arguments)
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
                Some(computer) => {
                    invoke_remote(repository, revision, arguments[0].clone(), computer)?
                }
                None => invoke(repository, revision, arguments[0].clone())?,
            };
            *proof.borrow_mut() = Some(result.clone());
            Ok(result.to_string())
        },
        |_| {
            let proof = proof.borrow();
            if proof.as_ref().is_some_and(|e| {
                e["args"] == json!([input])
                    && e["stdout"].as_str().map(str::trim) == Some(discrepancy.as_str())
            }) {
                Ok(())
            } else {
                Err(
                    "The expected input and discrepancy have not been independently verified"
                        .into(),
                )
            }
        },
    );
    if status != RunStatus::Completed {
        return Err(format!("frozen session {status:?}"));
    }
    proof
        .into_inner()
        .ok_or("no retained execution evidence".into())
}
