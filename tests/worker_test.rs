//! Run against an explicitly provisioned disposable worker.
use mini_harness::{
    computer::Computer,
    limbs::{self, LimbStore},
    ssh::SshComputer,
};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

#[test]
#[ignore = "requires scripts/container-worker start and an explicit retained revision"]
fn retained_revision_on_isolated_worker() {
    let host = std::env::var("MINI_HARNESS_WORKER_HOST").unwrap_or("mini-harness-worker".into());
    let remote = SshComputer::new(host).unwrap();
    let repository = PathBuf::from(std::env::var("MINI_HARNESS_PILOT_REPOSITORY").unwrap());
    let revision = std::env::var("MINI_HARNESS_PILOT_REVISION").unwrap();
    let store = LimbStore::open(&repository).unwrap();
    let local = tempfile::tempdir().unwrap();
    // On replacement, no source or build cache from the old workspace exists.
    assert!(remote.read_file("Cargo.toml", None, None).is_err());
    let evidence = limbs::invoke_remote(&repository, &revision, "30,10".into(), &remote).unwrap();
    assert_eq!(evidence["exit_code"], 0);
    assert_eq!(evidence["stdout"], "-20\n");
    assert_eq!(evidence["source_revision"], revision);
    assert_eq!(evidence["os"], "linux");
    assert_eq!(evidence["binary_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(store.revision().unwrap(), revision);
    println!(
        "Rebuilt {revision} on SSH worker: {} (binary SHA-256 {})",
        evidence["stdout"].as_str().unwrap().trim(),
        evidence["binary_sha256"].as_str().unwrap()
    );

    // Retained execution leaves the workspace empty. Set up an independent
    // temporary package for the OS authority probes below.
    assert!(remote.read_file("Cargo.toml", None, None).is_err());
    remote
        .write_file(
            "Cargo.toml",
            "[package]\nname='scratch-probe'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
    remote
        .write_file(
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"scratch-probe\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
    // Exercise the real OS authority of generated code, not just path guards.
    let sentinel = local.path().join("controller-only");
    std::fs::write(&sentinel, "controller-only").unwrap();
    let probe = format!(
        r#"
fn main() {{
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let uid = status.lines().find(|line| line.starts_with("Uid:")).unwrap().split_whitespace().nth(1).unwrap().to_string();
    assert_ne!(uid, "0");
    assert!(status.lines().any(|line| line.starts_with("CapEff:") && line.split_whitespace().nth(1)==Some("0000000000000000")));
    assert!(status.lines().any(|line| line.starts_with("NoNewPrivs:") && line.split_whitespace().nth(1)==Some("1")));
    assert!(std::env::var("OPENROUTER_API_KEY").is_err());
    assert!(std::fs::read_to_string({sentinel:?}).is_err());
    assert!(std::fs::metadata({repository:?}).is_err());
    assert!(std::fs::write({repo_probe:?}, "escape").is_err());
    assert!(std::fs::write("/etc/mini-harness-probe", "escape").is_err());
    assert!(std::fs::metadata("/var/run/docker.sock").is_err());
    assert!(std::net::TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(),std::time::Duration::from_secs(2)).is_err());
    std::os::unix::fs::symlink("/etc/passwd","escape").unwrap();
    println!("isolation probe passed; uid={{uid}}; os={{}}",std::env::consts::OS);
}}
"#,
        sentinel = sentinel.to_str().unwrap(),
        repository = repository.to_str().unwrap(),
        repo_probe = repository.join("worker-probe").to_str().unwrap(),
    );
    remote.write_file("src/main.rs", &probe).unwrap();
    let output = remote.run_package(&[]).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    assert!(output.stdout.contains("isolation probe passed"));
    assert!(!repository.join("worker-probe").exists());
    assert_eq!(store.revision().unwrap(), revision);
    println!("{}", output.stdout.trim());
    assert!(remote.read_file("escape", None, None).is_err());
    assert!(remote.read_file("../etc/passwd", None, None).is_err());

    // Test concurrent stream draining and the cap over real SSH.
    remote.write_file("src/main.rs", r#"fn main(){ for _ in 0..100_000 {print!("x");} }"#).unwrap();
    let output = remote.run_package(&[]).unwrap();
    assert_eq!(output.exit_code, 0);
    assert!(output.truncated);
    assert!(output.stdout.len() <= 4096);

    // Compile once so the following deadline targets a running program.
    remote.write_file("src/main.rs", r#"fn main(){ if std::env::args().nth(1).as_deref()==Some("sleep") { std::process::Command::new("sh").args(["-c","sleep 4; touch /workspace/escaped-child"]).spawn().unwrap(); std::thread::sleep(std::time::Duration::from_secs(30)); } }"#).unwrap();
    assert_eq!(remote.run_package(&[]).unwrap().exit_code, 0);
    let start = std::time::Instant::now();
    let result = remote.run_package_controlled(
        &["sleep".into()],
        Duration::from_secs(2),
        &AtomicBool::new(false),
    );
    assert!(result.is_err() || result.unwrap().exit_code != 0);
    assert!(start.elapsed() < Duration::from_secs(8));
    std::thread::sleep(Duration::from_secs(5));
    assert!(remote.read_file("escaped-child", None, None).is_err());
    println!("Remote output cap and process-tree deadline passed");

    // A frozen session may independently authorize temporary computation on
    // the remote worker while its retained trusted fixture stays pinned.
    use mini_harness::{model::FakeModel, store::JsonlStore, types::Decision};
    use serde_json::json;
    let journal = local.path().join("frozen-scratch.jsonl");
    let mut model = FakeModel::from_decisions(vec![
        Decision::tool_call(
            "scratch-write",
            "write_scratch",
            json!({"path":"src/main.rs","content":"fn main(){println!(\"scratch\");}"}),
        ),
        Decision::tool_call("scratch-run", "run_generated", json!({"args":[]})),
        Decision::tool_call("publish", "publish", json!({})),
        Decision::tool_call("retained", "run", json!({"args":["30,10"]})),
        Decision::final_answer("Verified frozen reuse"),
    ]);
    let proof = limbs::reuse_with_scratch(
        &repository,
        &revision,
        "30,10",
        &mut model,
        &journal,
        Some(&remote),
    )
    .unwrap();
    assert_eq!(proof["stdout"], "-20\n");
    let events = JsonlStore::read_events(&journal).unwrap();
    let scratch_output = events
        .iter()
        .find(|event| {
            event.kind == mini_harness::types::EventKind::ToolResult
                && event.payload["call_id"] == "scratch-run"
        })
        .unwrap();
    let scratch_result: serde_json::Value =
        serde_json::from_str(scratch_output.payload["observation"].as_str().unwrap()).unwrap();
    assert_eq!(scratch_result["exit_code"], 0);
    assert_eq!(scratch_result["stdout"], "scratch\n");
    assert!(events
        .iter()
        .any(|e| e.payload["call_id"] == "publish" && e.payload["is_error"] == true));
    assert_eq!(store.revision().unwrap(), revision);
    println!("Frozen session executed authorized scratch code and rejected publication");
}
