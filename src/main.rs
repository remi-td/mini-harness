//! Run the four cumulative checkpoints against one small configuration file.
use clap::{Parser, Subcommand};
use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::context::ContextConfig;
use mini_harness::controller::{run, run_with_verification};
use mini_harness::eval::run_evaluation;
use mini_harness::model::{FakeModel, Model, OpenRouterModel};
use mini_harness::store::{replay_session, JsonlStore};
use mini_harness::tools::{Capability, ToolRegistry};
use mini_harness::types::{AcceptanceCriteria, Decision, RunStatus, Session};
use mini_harness::{
    limbs,
    ssh::{self, SshComputer},
};
use serde_json::json;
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
        #[arg(long, conflicts_with = "ssh")]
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
        /// Controller-owned bare Git capability repository (created if morphing).
        #[arg(long)]
        limbs: Option<PathBuf>,
        /// Pin a retained commit (defaults to the current revision).
        #[arg(long, requires = "limbs")]
        revision: Option<String>,
        /// Permit publication of tested capability source, independently of temporary code.
        #[arg(long, requires = "limbs")]
        morph: bool,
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
    /// Rebuild and invoke a pinned Cargo executable.
    Invoke {
        repository: PathBuf,
        revision: String,
        #[arg(long, default_value = "Cargo.toml")]
        manifest: String,
        #[arg(long)]
        package: Option<String>,
        #[arg(long)]
        bin: Option<String>,
        /// Execute on an isolated worker instead of trusted local execution.
        #[arg(long)]
        ssh: Option<String>,
        /// Existing local working directory for relative input and output paths.
        #[arg(long, conflicts_with = "ssh")]
        workspace: Option<PathBuf>,
        #[arg(allow_hyphen_values = true, num_args = 0..)]
        input: Vec<String>,
    },
    /// Legacy reconciliation lesson: develop and publish on an isolated worker.
    Morph {
        #[arg(long)]
        durable: PathBuf,
        #[arg(long)]
        ssh: String,
        #[arg(long, default_value_t = 16)]
        max_steps: usize,
        #[arg(long)]
        model: Option<String>,
    },
    /// Legacy reconciliation lesson: verify a fresh restricted frozen session.
    Reuse {
        repository: PathBuf,
        revision: String,
        #[arg(allow_hyphen_values = true)]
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

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    use Capability::*;
    use Commands::*;
    let command = Cli::parse().command.unwrap_or(Demo { session: 4, live: false, model: None });
    match command {
        Demo { session, live, model } => demo(session, live, model)?,
        Worker => ssh::worker()?,
        Eval => {
            let report = run_evaluation();
            report.print_summary();
            if report.failed_tasks > 0 {
                return Err("evaluation failed".into());
            }
        }
        Limbs { durable } => match durable {
            Some(path) => limbs::demo_at(&path)?,
            None => limbs::demo()?,
        },
        Invoke { repository, revision, manifest, package, bin, ssh, workspace, input } => {
            let worker = ssh.map(SshComputer::new).transpose()?;
            let store = limbs::LimbStore::open(&repository)?;
            let request = limbs::CargoRequest { manifest, package, bin, args: input };
            let scratch = tempdir()?;
            println!(
                "{}",
                store.invoke_in_workspace(
                    &revision,
                    &request,
                    workspace.as_deref().unwrap_or(scratch.path()),
                    worker.as_ref(),
                    std::time::Duration::from_secs(60),
                    &std::sync::atomic::AtomicBool::new(false)
                )?
            );
        }
        Morph { durable, ssh, model, max_steps } => {
            let worker = SshComputer::new(ssh)?;
            let mut model = OpenRouterModel::from_env(model)?;
            let revision = limbs::develop_remote(&durable, &worker, &mut model, max_steps)?;
            println!("Published {revision}");
        }
        Reuse { repository, revision, input, journal, live, model, scratch_ssh, execution_ssh } => {
            let mut model = provider(
                live,
                model,
                vec![
                    Decision::tool_call("run", "run", json!({"args":[input]})),
                    Decision::final_answer("Reconciled"),
                ],
            )?;
            let execution = execution_ssh.map(SshComputer::new).transpose()?;
            let scratch = scratch_ssh.map(SshComputer::new).transpose()?;
            let evidence = limbs::reuse_on_computer(
                &repository,
                &revision,
                &input,
                model.as_mut(),
                &journal,
                execution.as_ref(),
                scratch.as_ref(),
            )?;
            println!("{evidence}");
        }
        Run {
            task,
            workspace,
            ssh,
            max_steps,
            model,
            run_tests,
            generated_code,
            delegate,
            limbs: repository,
            revision,
            morph,
        } => {
            let mut model = OpenRouterModel::from_env(model)?;
            let dir = tempdir()?;
            let remote = ssh.map(SshComputer::new).transpose()?;
            let local;
            let computer: &dyn Computer = match &remote {
                Some(worker) => worker,
                None => {
                    local = LocalComputer::new(workspace.unwrap_or_else(|| dir.path().to_owned()))?;
                    &local
                }
            };
            let mut caps = HashSet::from([ReadFile, WriteFile, EditFile, SearchText, UpdatePlan]);
            for (enabled, cap) in [
                (run_tests, RunTests),
                (generated_code, RunGeneratedCode),
                (delegate, LaunchHarness),
            ] {
                if enabled {
                    caps.insert(cap);
                }
            }
            let audit = tempdir()?.keep().join("audit.jsonl");
            println!("Workspace {:?}\nJournal {:?}", computer.root(), audit);
            let mut session = Session::new("live", task, max_steps);
            let mut store = JsonlStore::new(audit)?;
            if let Some(repository) = repository {
                let retained = if morph && !repository.exists() {
                    limbs::LimbStore::init(&repository)?
                } else {
                    limbs::LimbStore::open(&repository)?
                };
                let policy = limbs::LimbPolicy {
                    revision: revision.unwrap_or(retained.revision()?),
                    morph,
                    generated_code,
                };
                caps.insert(RunRetained);
                if morph {
                    caps.insert(Publish);
                }
                let mut anatomy = limbs::LimbSession::new(&retained, policy, remote.as_ref());
                mini_harness::controller::run_with_limbs(
                    &mut session,
                    &mut model,
                    &ToolRegistry::new(),
                    &ContextConfig::default(),
                    &mut store,
                    computer,
                    &caps,
                    &mut anatomy,
                );
            } else {
                workspace_run(&mut session, &mut model, computer, &caps, &mut store);
            }
            trace(&session)?;
        }
    }
    Ok(())
}

fn provider(live: bool, name: Option<String>, script: Vec<Decision>) -> Result<Box<dyn Model>> {
    if live {
        Ok(Box::new(OpenRouterModel::from_env(name)?))
    } else {
        Ok(Box::new(FakeModel::from_decisions(script)))
    }
}

fn workspace_run(
    s: &mut Session,
    model: &mut dyn Model,
    computer: &dyn Computer,
    caps: &HashSet<Capability>,
    store: &mut JsonlStore,
) {
    run_with_verification(
        s,
        model,
        &ToolRegistry::new(),
        &ContextConfig::default(),
        store,
        computer,
        caps,
    );
}

fn trace(s: &Session) -> Result<()> {
    for turn in &s.turns {
        let step = turn.step;
        match &turn.decision {
            Decision::ToolCall { name, arguments, .. } => println!("{step}. {name} {arguments}"),
            Decision::Final { text } => println!("{step}. Proposed final: {text}"),
        }
        if let Some(obs) = &turn.observation {
            println!("   {obs}");
        }
    }
    println!("{:?} in {} turns", s.status, s.turns.len());
    if s.status != RunStatus::Completed {
        return Err("session did not complete".into());
    }
    Ok(())
}

fn demo(number: u8, live: bool, name: Option<String>) -> Result<()> {
    use Capability::*;
    let read = Decision::tool_call("read", "file", json!({"op":"read","path":"service.conf"}));
    let answer = Decision::final_answer("The port is 3000.");
    let mut session = Session::new(
        format!("demo-{number}"),
        "Read service.conf with file (op read, path service.conf) and report the port.",
        6,
    );
    let mut caps = HashSet::from([ReadFile]);
    let script = match number {
        1 => vec![read, answer],
        2 => vec![read, Decision::tool_call("test", "run_tests", json!({})), answer],
        3 => {
            caps.insert(SearchText);
            vec![
                Decision::tool_call("find", "search", json!({"query":"PORT"})),
                Decision::tool_call("keep", "context", json!({"steps":[1]})),
                answer,
            ]
        }
        4 => {
            caps.extend([EditFile, UpdatePlan]);
            session.task = "Change PORT in service.conf from 3000 to 8080.".into();
            session.acceptance_criteria = AcceptanceCriteria::FileContains {
                path: "service.conf".into(),
                expected: "PORT=8080".into(),
            };
            vec![
                Decision::tool_call(
                    "plan",
                    "update_plan",
                    json!({"items":[
                        {"id":"1","title":"Change port","status":"running"}
                    ]}),
                ),
                Decision::final_answer("Already done."),
                Decision::tool_call(
                    "fix",
                    "file",
                    json!({
                        "op":"edit","path":"service.conf","target":"PORT=3000","replacement":"PORT=8080"
                    }),
                ),
                Decision::final_answer("The port is now 8080."),
            ]
        }
        _ => return Err("choose session 1 through 4".into()),
    };
    let mut model = provider(live, name, script)?;
    println!("Session {number} with {}", model.identity());
    if number == 1 {
        run(&mut session, model.as_mut(), |name, args| {
            if name == "file" && args["op"] == "read" && args["path"] == "service.conf" {
                Ok("PORT=3000".into())
            } else {
                Err("Only service.conf is available".into())
            }
        });
    } else {
        let dir = tempdir()?;
        let computer = LocalComputer::new(dir.path().join("workspace"))?;
        computer.write_file("service.conf", "PORT=3000\n")?;
        let mut store = JsonlStore::new(dir.path().join("events.jsonl"))?;
        workspace_run(&mut session, model.as_mut(), &computer, &caps, &mut store);
        if number == 3 {
            let events = JsonlStore::read_events(store.path())?;
            if replay_session(&events)? != session {
                return Err("replay mismatch".into());
            }
            println!("Replayed {} events. Session matches.", events.len());
        }
        if number == 4 {
            println!("Verified file: {}", computer.read_file("service.conf", None, None)?);
        }
    }
    trace(&session)
}
