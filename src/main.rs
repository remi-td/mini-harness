//! # Main CLI Module: Command-Line Interface and Educational Demonstrations
//!
//! Serves as the primary entry point for the `mini-harness` application.
//! It bridges the educational curriculum across the 4 sessions into interactive,
//! executable command-line workflows.
//!
//! ## Subcommands:
//!
//! - `mini-harness demo [1|2|3|4]`:
//!   Runs an interactive walkthrough of the specific session concepts:
//!   - **Session 1**: The Core Loop (Sense ──> Think ──> Act), Inversion of Control, and Stopping Rules.
//!   - **Session 2**: The Action Boundary, `LocalComputer` workspaceing, and `Capability` allowlists.
//!   - **Session 3**: State & Context, JSONL append-only persistence, and deterministic replay fold.
//!   - **Session 4**: Long Work & Proof, structured plan checklists, and evidence-based verification gates.
//!
//!   *(Note: Add `--live` to any demo to use real OpenRouter LLM inference instead of scripted FakeModel).*
//!
//! - `mini-harness run "<task>"`:
//!   Launches a live autonomous coding agent against a target workspace directory using OpenRouter.
//!
//! - `mini-harness eval`:
//!   Executes the 10-task quantitative benchmark suite and outputs a formatted pass/fail report card.

use clap::{Parser, Subcommand};
use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::context::ContextConfig;
use mini_harness::controller::{run, run_with_store, run_with_verification};
use mini_harness::eval::run_evaluation;
use mini_harness::model::{FakeModel, Model, OpenRouterModel};
use mini_harness::store::{replay_session, JsonlStore};
use mini_harness::tools::{Capability, ToolRegistry};
use mini_harness::types::{AcceptanceCriteria, Decision, Session, Turn};
use std::collections::HashSet;
use std::path::PathBuf;
use tempfile::tempdir;

/// Command-line argument schema for the mini-harness executable.
#[derive(Parser, Debug)]
#[command(name = "mini-harness")]
#[command(about = "A minimal modern agentic harness for educational and practical understanding", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

/// Available CLI operations.
#[derive(Subcommand, Debug)]
enum Commands {
    /// Run a pedagogical demonstration for a specific session (1, 2, 3, or 4)
    Demo {
        /// Session number (1, 2, 3, or 4)
        #[arg(default_value_t = 4)]
        session: u8,

        /// Run with live OpenRouter model instead of deterministic FakeModel
        #[arg(long)]
        live: bool,

        /// OpenRouter model ID (defaults to OPENROUTER_MODEL env var or ~deepseek/deepseek-flash-latest)
        #[arg(long)]
        model: Option<String>,
    },
    /// Run an agent task against a workspace using OpenRouter
    Run {
        /// The task prompt for the agent
        task: String,

        /// Workspace directory to bind the Agent Computer to (defaults to a temporary directory)
        #[arg(long)]
        workspace: Option<PathBuf>,

        /// Pre-provisioned isolated SSH worker (optional)
        #[arg(long)]
        ssh: Option<String>,
        /// Allow Cargo tests on the pre-provisioned worker
        #[arg(long, requires = "ssh")]
        run_tests: bool,
        /// Permit generated Rust package execution on an isolated SSH worker.
        #[arg(long, requires = "ssh")]
        generated_code: bool,
        /// Permit recursive child sessions with scoped file workspaces.
        #[arg(long)]
        delegate: bool,
        /// Maximum allowed loop turns
        #[arg(long, default_value_t = 8)]
        max_steps: usize,

        /// OpenRouter model ID (defaults to OPENROUTER_MODEL env var or ~deepseek/deepseek-flash-latest)
        #[arg(long)]
        model: Option<String>,
    },
    /// Run the 10-task benchmark evaluation suite
    Eval,
    #[command(hide = true)]
    Worker,
    /// Rebuild and invoke a trusted pinned reconciliation package.
    Invoke { repository: PathBuf, revision: String, input: String },
    /// Develop and publish a reconciliation package on an isolated SSH worker.
    Morph {
        #[arg(long)]
        durable: PathBuf,
        #[arg(long)]
        ssh: String,
        #[arg(long, default_value_t=16)]
        max_steps: usize,
        #[arg(long)]
        model: Option<String>,
    },
    /// Use a pinned trusted package in a fresh restricted frozen session.
    Reuse {
        repository: PathBuf,
        revision: String,
        input: String,
        #[arg(long)]
        journal: PathBuf,
        /// Separately authorize temporary generated code on this isolated SSH worker.
        #[arg(long)]
        scratch_ssh: Option<String>,
        /// Rebuild the pinned package on an isolated SSH execution worker.
        #[arg(long)]
        execution_ssh: Option<String>,
        #[arg(long)]
        live: bool,
        #[arg(long)]
        model: Option<String>,
    },
    /// Retain and rebuild a trusted reconciliation package.
    Limbs {
        /// New directory for retained source and journals.
        #[arg(long)]
        durable: Option<PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();

    match cli.command.unwrap_or(Commands::Demo {
        session: 4,
        live: false,
        model: None,
    }) {
        Commands::Demo { session, live, model } => match session {
            1 => run_demo_1(live, model),
            2 => run_demo_2(live, model),
            3 => run_demo_3(live, model),
            4 => run_demo_4(live, model),
            _ => {
                eprintln!("Invalid session number: {session}. Please choose 1, 2, 3, or 4.");
                std::process::exit(1);
            }
        },
        Commands::Run {
            task,
            workspace,
            max_steps,
            model, ssh, run_tests, generated_code, delegate,
        } => {
            run_live_task(&task, workspace, max_steps, model, ssh, run_tests, generated_code, delegate);
        }
        Commands::Limbs { durable } => { if let Err(e) = match durable { Some(path) => mini_harness::limbs::demo_at(&path), None => mini_harness::limbs::demo() } { eprintln!("{e}"); std::process::exit(1); } }
        Commands::Worker => { if let Err(e) = mini_harness::ssh::worker() { eprintln!("{e}"); std::process::exit(1); } }
        Commands::Invoke { repository, revision, input } => {
            match mini_harness::limbs::invoke(&repository,&revision,input) { Ok(evidence) => println!("{evidence}"), Err(e) => { eprintln!("{e}"); std::process::exit(1); } }
        }
        Commands::Reuse { repository, revision, input, journal, live, model, scratch_ssh,execution_ssh } => {
            let decisions = vec![Decision::tool_call("run","run",serde_json::json!({"args":[input]})),Decision::final_answer("Reconciled")];
            let mut model = get_model(live,model,decisions);
            if execution_ssh.is_some() && execution_ssh == scratch_ssh { eprintln!("Use separate execution and scratch workers"); std::process::exit(1); }
            let scratch = scratch_ssh.map(|host|mini_harness::ssh::SshComputer::new(host).expect("invalid SSH host"));
            let execution=execution_ssh.map(|host|mini_harness::ssh::SshComputer::new(host).expect("invalid SSH host"));
            match mini_harness::limbs::reuse_on_computer(&repository,&revision,&input,model.as_mut(),&journal,execution.as_ref(),scratch.as_ref()) {
                Ok(evidence)=>println!("{evidence}"),
                Err(error)=>{eprintln!("{error}");std::process::exit(1);}
            }
        }
        Commands::Morph {durable,ssh,max_steps,model} => {
            let computer=mini_harness::ssh::SshComputer::new(ssh).expect("invalid SSH host");
            let mut model=get_model(true,model,vec![]);
            match mini_harness::limbs::develop_remote(&durable,&computer,model.as_mut(),max_steps) {Ok(revision)=>println!("Published {revision}"),Err(e)=>{eprintln!("{e}");std::process::exit(1);}}
        }
        Commands::Eval => {
            println!("Running mini-harness benchmark evaluation...");
            let report = run_evaluation();
            report.print_summary();
            if report.failed_tasks > 0 { std::process::exit(1); }
        }
    }
}

/// Helper function to construct either a live [`OpenRouterModel`] or offline [`FakeModel`].
fn get_model(live: bool, model_override: Option<String>, default_decisions: Vec<Decision>) -> Box<dyn Model> {
    if live {
        match OpenRouterModel::from_env(model_override) {
            Ok(m) => {
                println!("  [Model Provider] Connected to OpenRouter (Model: {})\n", m.model_name());
                Box::new(m)
            }
            Err(e) => {
                eprintln!("Error initializing OpenRouter: {e}");
                eprintln!("Ensure OPENROUTER_API_KEY is set in your environment or .env file.");
                std::process::exit(1);
            }
        }
    } else {
        println!("  [Model Provider] Using deterministic FakeModel (offline mode)\n");
        Box::new(FakeModel::from_decisions(default_decisions))
    }
}

/// Formats and displays an execution trajectory trace across turns.
fn print_trajectory(turns: &[Turn]) {
    for turn in turns {
        match &turn.decision {
            Decision::ToolCall { name, arguments, .. } => {
                println!("  Turn {}: Action -> {name}({arguments})", turn.step);
                if let Some(obs) = &turn.observation {
                    let first_line = obs.lines().next().unwrap_or("");
                    println!("          Obs    -> {first_line}");
                }
            }
            Decision::Final { text } => {
                println!("  Turn {}: Final  -> {text}", turn.step);
            }
        }
    }
}

/// Demonstrates Session 1: The Core Loop and Inversion of Control.
///
/// Features:
/// - Step budget enforcement.
/// - Tool execution via pure closure dispatch.
/// - Trajectory tracing.
fn run_demo_1(live: bool, model_override: Option<String>) {
    println!("=== Mini-Harness: Session 1 Demo (The Loop) ===");
    let mut session = Session::new(
        "sess-1",
        "Use read_file with a path argument to inspect config.json and report what db_host is configured.",
        5,
    );

    let scripted = vec![
        Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "config.json" })),
        Decision::final_answer("The db_host is localhost."),
    ];

    let mut model = get_model(live, model_override, scripted);

    let start = std::time::Instant::now();
    let status = run(&mut session, model.as_mut(), |name, args| {
        println!("  -> [Harness Tool Dispatch] name={name}, args={args}");
        if name == "read_file" {
            Ok(r#"{"db_host": "localhost", "db_pass": "s3cr3t_p@ss!"}"#.to_string())
        } else {
            Err(format!("Unknown tool: {name}"))
        }
    });
    println!("\nSession finished with status: {:?} (took {:.2}s)", status, start.elapsed().as_secs_f64());
    println!("Total turns: {}\n\nTrajectory Trace:", session.turns.len());
    print_trajectory(&session.turns);
    if status != mini_harness::types::RunStatus::Completed { std::process::exit(1); }
    println!("\nSession 1 demo completed successfully!\n");
}

/// Demonstrates Session 2: The Action Boundary & Capability Sandboxing.
///
/// Features:
/// - `LocalComputer` workspace isolating filesystem operations.
/// - Principle of Least Privilege: `read_file` is granted; `run_tests` is denied by policy.
fn run_demo_2(live: bool, model_override: Option<String>) {
    println!("=== Mini-Harness: Session 2 Demo (The Action Boundary) ===");
    let temp_workspace = tempdir().expect("Failed to create tempdir");
    let computer = LocalComputer::new(temp_workspace.path()).expect("Failed to init computer");

    computer
        .write_file("app.rs", "fn main() {\n    println!(\"Server running on port 8080\");\n}\n")
        .unwrap();

    let registry = ToolRegistry::new();
    let granted_caps = HashSet::from([Capability::ReadFile]);
    // Note: RunTests is intentionally NOT granted to demonstrate policy denial!

    let mut session = Session::new("sess-2", "Check server port in app.rs", 4);
    let scripted = vec![
        Decision::tool_call("c1", "read_file", serde_json::json!({ "path": "app.rs" })),
        Decision::tool_call("c2", "run_tests", serde_json::json!({})),
        Decision::final_answer("Server runs on port 8080. Test execution was denied by policy."),
    ];

    let mut model = get_model(live, model_override, scripted);
    let start = std::time::Instant::now();
    let status = run(&mut session, model.as_mut(), |name, args| {
        registry
            .dispatch(name, args, &granted_caps, &computer)
            .map_err(|e| e.to_string())
    });
    println!("Session finished with status: {:?} (took {:.2}s)", status, start.elapsed().as_secs_f64());
    print_trajectory(&session.turns);
    if status != mini_harness::types::RunStatus::Completed { std::process::exit(1); }
    println!("\nSession 2 demo completed successfully!\n");
}

/// Demonstrates Session 3: State, Context & Event Sourcing.
///
/// Features:
/// - Durable JSONL logging of all session events.
/// - Deterministic replay fold (`replay_session`) verifying recorded turn reconstruction.
fn run_demo_3(live: bool, model_override: Option<String>) {
    println!("=== Mini-Harness: Session 3 Demo (State & Context) ===");
    let temp_dir = tempdir().expect("Failed to create tempdir");
    let log_file = temp_dir.path().join("session_audit.jsonl");

    let mut store = JsonlStore::new(&log_file).unwrap();
    let registry = ToolRegistry::new();
    let context_cfg = ContextConfig::default();

    let mut session = Session::new("sess-3", "Search for server tokens in .env and report", 5);
    let scripted = vec![
        Decision::tool_call("c1", "search_text", serde_json::json!({ "query": "TOKEN" })),
        Decision::final_answer("Found token in .env: ABC-123"),
    ];

    let mut model = get_model(live, model_override, scripted);

    let start = std::time::Instant::now();
    let status = run_with_store(
        &mut session,
        model.as_mut(),
        registry.specs(),
        &context_cfg,
        &mut store,
        |_name, _args| Ok(".env:1: TOKEN=ABC-123".to_string()),
    );
    let elapsed = start.elapsed();

    println!("Session status: {:?} (took {:.2}s)", status, elapsed.as_secs_f64());
    let events = JsonlStore::read_events(&log_file).unwrap();
    println!("Persisted events count in JSONL: {}", events.len());

    let replayed = replay_session(&events).unwrap();
    println!("Replayed session task: {}", replayed.task);
    assert_eq!(replayed.turns.len(), session.turns.len());
    if status != mini_harness::types::RunStatus::Completed { std::process::exit(1); }
    println!("Session 3 demo completed successfully with recorded turns restored!\n");
}

/// Demonstrates Session 4: Long Work, Checklists, and Acceptance Verification.
///
/// Features:
/// - Plan checklist creation and progression.
/// - "Proof over Prose": Premature `Decision::Final` is rejected by verification check.
/// - Agent performs surgical edit and succeeds upon re-verification.
fn run_demo_4(live: bool, model_override: Option<String>) {
    println!("=== Mini-Harness: Session 4 Demo (Long Work & Proof) ===");
    let temp_dir = tempdir().expect("Failed to create tempdir");
    let log_file = temp_dir.path().join("session4_audit.jsonl");
    let mut store = JsonlStore::new(&log_file).unwrap();

    let computer = LocalComputer::new(temp_dir.path().join("workspace")).unwrap();
    computer.write_file("main.py", "PORT = 3000\n").unwrap();

    let registry = ToolRegistry::new();
    let granted_caps = HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::EditFile,
        Capability::UpdatePlan,
    ]);

    let context_cfg = ContextConfig::default();

    let mut session = Session::new("sess-4", "Update PORT in main.py to 8080 and verify", 6)
        .with_acceptance(AcceptanceCriteria::FileContains {
            path: "main.py".to_string(),
            expected: "PORT = 8080".to_string(),
        });

    let scripted = vec![
        Decision::tool_call("p1", "update_plan", serde_json::json!({
            "items": [
                { "id": "1", "title": "Change PORT to 8080", "status": "running", "acceptance": "PORT = 8080 in main.py" },
                { "id": "2", "title": "Verify service", "status": "pending", "acceptance": "verified" }
            ]
        })),
        Decision::final_answer("I finished without making the edit!"),
        Decision::tool_call("e1", "edit_file", serde_json::json!({
            "path": "main.py",
            "target": "PORT = 3000",
            "replacement": "PORT = 8080"
        })),
        Decision::final_answer("PORT successfully updated to 8080 and verified."),
    ];

    let mut model = get_model(live, model_override, scripted);

    let start = std::time::Instant::now();
    let status = run_with_verification(
        &mut session,
        model.as_mut(),
        &registry,
        &context_cfg,
        &mut store,
        &computer,
        &granted_caps,
    );

    println!("Session status: {:?} (took {:.2}s)", status, start.elapsed().as_secs_f64());
    println!("Turns executed: {}\n\nTurn Trace:", session.turns.len());
    print_trajectory(&session.turns);
    println!("\nFinal File Content: {:?}", computer.read_file("main.py", None, None).unwrap());
    if status != mini_harness::types::RunStatus::Completed { std::process::exit(1); }
    println!("\nSession 4 demo completed successfully!\n");
}

/// Executes a live autonomous coding task against a workspace using OpenRouter.
fn run_live_task(
    task_prompt: &str,
    workspace_dir: Option<PathBuf>,
    max_steps: usize,
    model_override: Option<String>,
    ssh: Option<String>,
    run_tests: bool,
    generated_code: bool,
    delegate: bool,
) {
    println!("=== Mini-Harness: Live Autonomous Execution ===");
    let temp_workspace = tempdir().expect("Failed to create temp workspace");
    let workspace = workspace_dir.unwrap_or_else(|| temp_workspace.path().to_path_buf());

    let computer: Box<dyn Computer> = match ssh {
        Some(host) => Box::new(mini_harness::ssh::SshComputer::new(host).expect("invalid SSH host")),
        None => match LocalComputer::new(&workspace) {
        Ok(c) => Box::new(c),
        Err(e) => {
            eprintln!("Failed to initialize workspace computer at {:?}: {e}", workspace);
            std::process::exit(1);
        }
    }};

    println!("Workspace: {:?}", computer.root());
    println!("Task Goal        : {task_prompt}");
    println!("Budget Limit     : {max_steps} steps");

    let audit_dir = tempfile::tempdir().expect("audit directory").keep();
    let audit_log = audit_dir.join("audit.jsonl");
    let mut store = JsonlStore::new(&audit_log).expect("Failed to create audit store");

    let registry = ToolRegistry::new();
    let mut granted_caps = HashSet::from([
        Capability::ReadFile,
        Capability::WriteFile,
        Capability::SearchText,
        Capability::EditFile,
        Capability::UpdatePlan,
    ]);
    if run_tests { granted_caps.insert(Capability::RunTests); }
    if generated_code { granted_caps.insert(Capability::RunGeneratedCode); }
    if delegate { granted_caps.insert(Capability::LaunchHarness); }

    let mut model = match OpenRouterModel::from_env(model_override) {
        Ok(m) => {
            println!("Model Provider   : OpenRouter ({})\n", m.model_name());
            m
        }
        Err(e) => {
            eprintln!("Failed to configure OpenRouter model: {e}");
            eprintln!("Please check your OPENROUTER_API_KEY in .env or environment.");
            std::process::exit(1);
        }
    };

    let context_cfg = ContextConfig::default();
    let mut session = Session::new("live-session", task_prompt, max_steps);

    println!("Starting autonomous control loop...\n");
    let session_start = std::time::Instant::now();
    let status = run_with_verification(
        &mut session,
        &mut model,
        &registry,
        &context_cfg,
        &mut store,
        computer.as_ref(),
        &granted_caps,
    );
    let total_elapsed = session_start.elapsed();

    println!("\n=======================================================");
    println!("Execution Finished: {:?}", status);
    println!("Total Turns       : {}", session.turns.len());
    println!("Total Duration    : {:.2}s", total_elapsed.as_secs_f64());
    println!("Audit Log         : {:?}", audit_log);
    println!("=======================================================\n");

    print_trajectory(&session.turns);
    if status != mini_harness::types::RunStatus::Completed { std::process::exit(1); }
}
