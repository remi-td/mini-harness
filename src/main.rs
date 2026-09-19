use clap::{Parser, Subcommand};
use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::context::ContextConfig;
use mini_harness::controller::{run, run_with_store, run_with_verification};
use mini_harness::eval::run_evaluation;
use mini_harness::model::FakeModel;
use mini_harness::store::{replay_session, JsonlStore};
use mini_harness::tools::{Capability, ToolRegistry};
use mini_harness::types::{AcceptanceCriteria, Decision, Session};
use std::collections::HashSet;
use tempfile::tempdir;

#[derive(Parser, Debug)]
#[command(name = "mini-harness")]
#[command(about = "A minimal modern agentic harness for educational and practical understanding", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run a pedagogical demonstration for a specific session (1, 2, 3, or 4)
    Demo {
        /// Session number (1, 2, 3, or 4)
        #[arg(default_value_t = 4)]
        session: u8,
    },
    /// Run the 10-task benchmark evaluation suite
    Eval,
}

fn main() {
    let cli = Cli::parse();

    match cli.command.unwrap_or(Commands::Demo { session: 4 }) {
        Commands::Demo { session } => match session {
            1 => run_demo_1(),
            2 => run_demo_2(),
            3 => run_demo_3(),
            4 => run_demo_4(),
            _ => {
                eprintln!("Invalid session number: {session}. Please choose 1, 2, 3, or 4.");
                std::process::exit(1);
            }
        },
        Commands::Eval => {
            println!("Running mini-harness benchmark evaluation...");
            let report = run_evaluation();
            report.print_summary();
        }
    }
}

fn run_demo_1() {
    println!("=== Mini-Harness: Session 1 Demo (The Loop) ===\n");
    let mut session = Session::new(
        "sess-1",
        "Find the database password in config.json and report it.",
        5,
    );

    let decisions = vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({ "path": "config.json" }),
        },
        Decision::Final {
            text: "The database password in config.json is 's3cr3t_p@ss!'".to_string(),
        },
    ];
    let mut model = FakeModel::from_decisions(decisions);

    let status = run(&mut session, &mut model, |name, args| {
        println!("  -> [Tool Dispatch] name={name}, args={args}");
        if name == "read_file" {
            Ok(r#"{"db_host": "localhost", "db_pass": "s3cr3t_p@ss!"}"#.to_string())
        } else {
            Err(format!("Unknown tool: {name}"))
        }
    });

    println!("\nSession finished with status: {:?}", status);
    println!("Total turns: {}", session.turns.len());
    println!("Session 1 demo completed successfully!\n");
}

fn run_demo_2() {
    println!("=== Mini-Harness: Session 2 Demo (The Action Boundary) ===\n");
    let temp_workspace = tempdir().expect("Failed to create tempdir");
    let computer = LocalComputer::new(temp_workspace.path()).expect("Failed to init computer");

    computer
        .write_file("app.rs", "fn main() { println!(\"port 8080\"); }\n")
        .unwrap();

    let registry = ToolRegistry::new();
    let mut granted_caps = HashSet::new();
    granted_caps.insert(Capability::ReadFile);
    // RunTests is NOT granted to show policy denial

    let mut session = Session::new("sess-2", "Check server port in app.rs", 4);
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
            text: "Server runs on port 8080. Test execution was denied by policy.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);
    let status = run(&mut session, &mut model, |name, args| {
        registry
            .dispatch(name, args, &granted_caps, &computer)
            .map_err(|e| e.to_string())
    });

    println!("\nSession finished with status: {:?}", status);
    for turn in &session.turns {
        if let Some(obs) = &turn.observation {
            println!("  Step {}: Obs -> {obs}", turn.step);
        }
    }
    println!("Session 2 demo completed successfully!\n");
}

fn run_demo_3() {
    println!("=== Mini-Harness: Session 3 Demo (State & Context) ===\n");
    let temp_dir = tempdir().expect("Failed to create tempdir");
    let log_file = temp_dir.path().join("session_audit.jsonl");

    let mut store = JsonlStore::new(&log_file).unwrap();
    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig::default();

    let mut session = Session::new("sess-3", "Search for server tokens", 5);
    let decisions = vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "search_text".to_string(),
            arguments: serde_json::json!({ "query": "TOKEN" }),
        },
        Decision::Final {
            text: "Found token in .env: ABC-123".to_string(),
        },
    ];
    let mut model = FakeModel::from_decisions(decisions);

    let status = run_with_store(
        &mut session,
        &mut model,
        registry.specs(),
        &context_cfg,
        &mut store,
        |_name, _args| Ok(".env:1: TOKEN=ABC-123".to_string()),
    );

    println!("Session status: {:?}", status);
    let events = JsonlStore::read_events(&log_file).unwrap();
    println!("Persisted events count: {}", events.len());

    let replayed = replay_session(&events).unwrap();
    println!("Replayed session task: {}", replayed.task);
    assert_eq!(replayed.turns.len(), session.turns.len());
    println!("Session 3 demo completed successfully with 100% replay fidelity!\n");
}

fn run_demo_4() {
    println!("=== Mini-Harness: Session 4 Demo (Long Work & Proof) ===\n");
    let temp_dir = tempdir().expect("Failed to create tempdir");
    let log_file = temp_dir.path().join("session4_audit.jsonl");
    let mut store = JsonlStore::new(&log_file).unwrap();

    let computer = LocalComputer::new(temp_dir.path().join("workspace")).unwrap();
    computer.write_file("main.py", "PORT = 3000\n").unwrap();

    let registry = ToolRegistry::new();
    let mut granted_caps = HashSet::new();
    granted_caps.insert(Capability::ReadFile);
    granted_caps.insert(Capability::EditFile);
    granted_caps.insert(Capability::UpdatePlan);

    let context_cfg = ContextConfig::default();

    let mut session = Session::new("sess-4", "Update PORT from 3000 to 8080 and verify", 6)
        .with_acceptance(AcceptanceCriteria::FileContains {
            path: "main.py".to_string(),
            expected: "PORT = 8080".to_string(),
        });

    let decisions = vec![
        // 1. Model updates plan
        Decision::ToolCall {
            call_id: "p1".to_string(),
            name: "update_plan".to_string(),
            arguments: serde_json::json!({
                "items": [
                    { "id": "1", "title": "Change PORT to 8080", "status": "running", "acceptance": "PORT = 8080 in main.py" },
                    { "id": "2", "title": "Verify service", "status": "pending", "acceptance": "verified" }
                ]
            }),
        },
        // 2. Model tries to complete prematurely -> REJECTED by harness!
        Decision::Final {
            text: "I finished without making the edit!".to_string(),
        },
        // 3. Model receives rejection observation, then applies edit
        Decision::ToolCall {
            call_id: "e1".to_string(),
            name: "edit_file".to_string(),
            arguments: serde_json::json!({
                "path": "main.py",
                "target": "PORT = 3000",
                "replacement": "PORT = 8080"
            }),
        },
        // 4. Model emits Final after verified change -> ACCEPTED!
        Decision::Final {
            text: "PORT successfully updated to 8080 and verified.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);

    let status = run_with_verification(
        &mut session,
        &mut model,
        &registry,
        &context_cfg,
        &mut store,
        &computer,
        &granted_caps,
    );

    println!("Session status: {:?}", status);
    println!("Turns executed: {}\n", session.turns.len());

    println!("Turn Trace:");
    for turn in &session.turns {
        println!("  Step {}:", turn.step);
        match &turn.decision {
            Decision::ToolCall { name, arguments, .. } => {
                println!("    Action: {name}({arguments})");
                if let Some(obs) = &turn.observation {
                    println!("    Obs   : {}", obs.lines().next().unwrap_or(""));
                }
            }
            Decision::Final { text } => {
                println!("    Final : {text}");
            }
        }
    }

    println!("\nFinal File Content: {:?}", computer.read_file("main.py", None, None).unwrap());
    println!("\nSession 4 demo completed successfully!");
}
