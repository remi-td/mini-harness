use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::controller::run;
use mini_harness::model::FakeModel;
use mini_harness::tools::{Capability, ToolRegistry};
use mini_harness::types::{Decision, RunStatus, Session};
use std::collections::HashSet;
use tempfile::tempdir;

fn main() {
    println!("=== Mini-Harness: Session 2 Demo (The Action Boundary) ===\n");

    // 1. Setup isolated workspace (Agent Computer)
    let temp_workspace = tempdir().expect("Failed to create tempdir");
    let computer = LocalComputer::new(temp_workspace.path()).expect("Failed to init computer");

    // Pre-populate a file in the workspace
    computer
        .write_file(
            "app.rs",
            "fn main() {\n    println!(\"Server running on port 8080\");\n}\n",
        )
        .expect("Failed to write initial file");

    println!("Workspace initialized at: {:?}", computer.root());

    // 2. Setup Tool Registry and Capabilities
    let registry = ToolRegistry::new();
    let mut granted_caps = HashSet::new();
    granted_caps.insert(Capability::ReadFile);
    // Note: Capability::RunTests is intentionally NOT granted to demonstrate policy denial

    let mut session = Session::new("sess-2", "Check server port in app.rs", 4);

    // Trajectory demonstrating:
    // 1. Legitimate read_file call
    // 2. Attempted unauthorized run_tests call (returns capability_missing)
    // 3. Final answer based on observation 1
    let decisions = vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({ "path": "app.rs" }),
        },
        Decision::ToolCall {
            call_id: "c2".to_string(),
            name: "run_tests".to_string(),
            arguments: serde_json::json!({}),
        },
        Decision::Final {
            text: "Server runs on port 8080. Test execution was denied by harness policy.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);

    let status = run(&mut session, &mut model, |name, args| {
        registry
            .dispatch(name, args, &granted_caps, &computer)
            .map_err(|e| e.to_string())
    });

    println!("\nSession finished with status: {:?}", status);
    println!("Total turns: {}", session.turns.len());

    println!("\nTrajectory Trace:");
    for turn in &session.turns {
        println!("  Step {}:", turn.step);
        match &turn.decision {
            Decision::ToolCall { name, arguments, .. } => {
                println!("    Call: {name}({arguments})");
                if let Some(obs) = &turn.observation {
                    println!("    Obs : {obs}");
                }
            }
            Decision::Final { text } => {
                println!("    Final: {text}");
            }
        }
    }

    assert_eq!(status, RunStatus::Completed);
    println!("\nSession 2 demo completed successfully!");
}
