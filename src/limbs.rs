//! Controller-owned Git retention for ordinary Rust packages.
//! Local execution is for trusted fixtures only.
use crate::{computer::{Computer, LocalComputer}, process::execute};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, process::Command, sync::atomic::AtomicBool, time::Duration};

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git").current_dir(root).args(args).output().map_err(|e| e.to_string())?;
    if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).into_owned()); }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let result = execute(Command::new("cargo").current_dir(root).args(args), 1024 * 1024, Duration::from_secs(60), &AtomicBool::new(false)).map_err(|e| e.to_string())?;
    if result.exit_code != 0 || result.truncated { return Err(result.stderr); }
    Ok(result.stdout)
}

fn digest(path: &Path) -> Result<String, String> {
    let result = Command::new("shasum").arg("-a").arg("256").arg(path).output().map_err(|e| e.to_string())?;
    if !result.status.success() { return Err("hash failed".into()); }
    String::from_utf8_lossy(&result.stdout).split_whitespace().next().map(str::to_owned).ok_or("missing hash".into())
}

/// A controller-owned store. Only the controller may call publication.
pub struct LimbStore { root: PathBuf }

impl LimbStore {
    pub fn init(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        git(root,&["init","--quiet"])?;
        git(root,&["config","user.name","Mini-Harness"])?;
        git(root,&["config","user.email","mini-harness@example.invalid"])?;
        git(root,&["commit","--allow-empty","-m","Initial capability repository"])?;
        Ok(Self { root: root.to_owned() })
    }

    pub fn revision(&self) -> Result<String, String> { git(&self.root,&["rev-parse","HEAD"]) }

    /// Publish the exact validated candidate files, conditional on its original base.
    pub fn publish(&mut self, policy: &LimbPolicy, candidate: &Path, expected: &[(&str,&str)]) -> Result<String,String> {
        if !policy.morph { return Err("morph is false: publication denied".into()); }
        if self.revision()? != policy.revision { return Err("publication conflict".into()); }
        let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
        let files = ["Cargo.toml","Cargo.lock","src/main.rs","README.md"];
        for file in files {
            let from = candidate.join(file);
            if !fs::symlink_metadata(&from).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) { return Err(format!("invalid candidate file {file}")); }
            let target = staging.path().join(file);
            fs::create_dir_all(target.parent().ok_or("missing parent")?).map_err(|e| e.to_string())?;
            fs::copy(from,target).map_err(|e| e.to_string())?;
        }
        cargo(staging.path(), &["test","--locked","--offline"])?;
        for (input, output) in expected {
            let evidence = run_package(staging.path(), &policy.revision, &[input.to_string()])?;
            if evidence["stdout"].as_str().map(str::trim) != Some(*output) { return Err("independent fixture failed".into()); }
        }
        for file in files {
            let target = self.root.join(file);
            fs::create_dir_all(target.parent().ok_or("missing parent")?).map_err(|e| e.to_string())?;
            fs::copy(staging.path().join(file),target).map_err(|e| e.to_string())?;
        }
        git(&self.root,&["add","Cargo.toml","Cargo.lock","src/main.rs","README.md"])?;
        git(&self.root,&["commit","-m","Verified candidate"])?;
        self.revision()
    }

    /// Materialize only committed source files into a clean execution directory.
    pub fn restore(&self, revision: &str, target: &Path) -> Result<(),String> {
        if revision.len()!=40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("expected full Git revision".into()); }
        if target.exists() { return Err("restore target already exists".into()); }
        fs::create_dir_all(target).map_err(|e| e.to_string())?;
        for file in ["Cargo.toml","Cargo.lock","src/main.rs","README.md"] {
            let output = Command::new("git").current_dir(&self.root).args(["show",&format!("{revision}:{file}")]).output().map_err(|e| e.to_string())?;
            if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).into_owned()); }
            let destination = target.join(file);
            fs::create_dir_all(destination.parent().ok_or("missing parent")?).map_err(|e| e.to_string())?;
            fs::write(destination, output.stdout).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct LimbPolicy { pub revision: String, pub morph: bool, pub generated_code: bool }

impl LimbPolicy {
    pub fn child(&self, morph: bool, generated_code: bool) -> Self {
        Self { revision:self.revision.clone(), morph:self.morph && morph, generated_code:self.generated_code && generated_code }
    }
}

pub fn run_package(root: &Path, revision: &str, args: &[String]) -> Result<Value,String> {
    let metadata = cargo(root,&["metadata","--locked","--offline","--format-version","1"])?;
    cargo(root,&["build","--locked","--offline"])?;
    let binary = root.join("target/debug/reconcile");
    let output = execute(Command::new(&binary).current_dir(root).args(args),4096,Duration::from_secs(10),&AtomicBool::new(false)).map_err(|e| e.to_string())?;
    if output.exit_code != 0 { return Err(output.stderr); }
    Ok(json!({"source_revision":revision,"lock_sha256":digest(&root.join("Cargo.lock"))?,"binary_sha256":digest(&binary)?,"dependencies":serde_json::from_str::<Value>(&metadata).map_err(|e| e.to_string())?,"args":args,"stdout":output.stdout,"exit_code":output.exit_code}))
}

/// Offline demonstration through the same typed decision loop.
pub fn demo() -> Result<(), String> {
    let durable = tempfile::tempdir().map_err(|e| e.to_string())?;
    demo_at(durable.path())
}

pub fn demo_at(durable: &Path) -> Result<(), String> {
    use crate::{controller::run_with_store, context::ContextConfig, model::FakeModel, store::JsonlStore, types::{Decision,Session,RunStatus}};
    let mut store = LimbStore::init(&durable.join("limbs"))?;
    let policy = LimbPolicy { revision:store.revision()?,morph:true,generated_code:true };
    let computer = tempfile::tempdir().map_err(|e| e.to_string())?;
    let local = LocalComputer::new(computer.path()).map_err(|e| e.to_string())?;
    let files = [
        ("Cargo.toml","[package]\nname = \"reconcile\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("Cargo.lock","version = 4\n\n[[package]]\nname = \"reconcile\"\nversion = \"0.1.0\"\n"),
        ("src/main.rs","fn main() { let a = std::env::args().nth(1).unwrap(); let (expected, actual) = a.split_once(',').unwrap(); println!(\"{}\", actual.parse::<i64>().unwrap() - expected.parse::<i64>().unwrap()); }\n"),
        ("README.md","Discrepancy in cents: reconcile expected,actual\n"),
    ];
    let mut decisions: Vec<_> = files.iter().enumerate().map(|(i,(path,content))| Decision::tool_call(format!("w{i}"),"write_file",json!({"path":path,"content":content}))).collect();
    decisions.push(Decision::tool_call("publish","publish",json!({})));
    decisions.push(Decision::final_answer("Candidate retained"));
    let mut model = FakeModel::from_decisions(decisions);
    let mut session = Session::new("develop","Develop reconciliation package",8);
    let mut journal = JsonlStore::new(durable.join("development.jsonl")).map_err(|e|e.to_string())?;
    let mut published = None;
    let status = run_with_store(&mut session,&mut model,&[],&ContextConfig::default(),&mut journal,|name,args| match name {
        "write_file" => local.write_file(args["path"].as_str().ok_or("path")?,args["content"].as_str().ok_or("content")?).map(|_|"written".into()).map_err(|e|e.to_string()),
        "publish" => { let revision = store.publish(&policy,computer.path(),&[("10,15","5"),("10,10","0")])?; published=Some(revision.clone()); Ok(revision) },
        _ => Err("unknown action".into()),
    });
    if status != RunStatus::Completed { return Err("development failed".into()); }
    let revision = published.ok_or("no verified publication")?;
    drop(computer);
    let replacement = tempfile::tempdir().map_err(|e|e.to_string())?;
    let root = replacement.path().join("package");
    store.restore(&revision,&root)?;
    let frozen = LimbPolicy { revision:revision.clone(),morph:false,generated_code:false };
    let child = frozen.child(true,true);
    if child.morph || child.generated_code || store.publish(&frozen,&root,&[]).is_ok() { return Err("freeze bypass".into()); }
    let mut fresh = Session::new("frozen","Reconcile held-out signed cents",3);
    let mut model = FakeModel::from_decisions(vec![Decision::tool_call("run","run",json!({"args":["-10,-15"]})),Decision::final_answer("Discrepancy -5")]);
    let mut journal = JsonlStore::new(durable.join("frozen.jsonl")).map_err(|e|e.to_string())?;
    let mut proof = None;
    let status = run_with_store(&mut fresh,&mut model,&[],&ContextConfig::default(),&mut journal,|name,_| {
        if name != "run" { return Err("denied".into()); }
        let evidence = run_package(&root,&frozen.revision,&["-10,-15".into()])?;
        proof=Some(evidence.clone());
        Ok(evidence.to_string())
    });
    let evidence = proof.ok_or("no execution evidence")?;
    if status != RunStatus::Completed || evidence["stdout"].as_str().map(str::trim)!=Some("-5") || store.revision()? != revision { return Err("held-out verification failed".into()); }
    println!("{}",serde_json::to_string_pretty(&evidence).map_err(|e|e.to_string())?);
    Ok(())
}
