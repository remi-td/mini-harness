use mini_harness::controller::run;
use mini_harness::model::FakeModel;
use mini_harness::types::{Decision, RunStatus, Session};

fn main() {
    println!("=== Mini-Harness: Session 1 Demo (The Loop) ===\n");

    let mut session = Session::new(
        "sess-1",
        "Find the database password in config.json and report it.",
        5, // max 5 steps
    );

    // Scripted fake model decisions:
    // 1. Calls read_file on config.json
    // 2. Receives observation, then emits Final answer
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

    // Fake tool executor
    let execute_tool = |name: &str, args: &serde_json::Value| -> Result<String, String> {
        println!("  -> [Harness Tool Dispatch] name={name}, args={args}");
        if name == "read_file" {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if path == "config.json" {
                Ok(r#"{"db_host": "localhost", "db_pass": "s3cr3t_p@ss!"}"#.to_string())
            } else {
                Err(format!("File not found: {path}"))
            }
        } else {
            Err(format!("Unknown tool: {name}"))
        }
    };

    println!("Starting session for task: {}", session.task);
    let status = run(&mut session, &mut model, execute_tool);

    println!("\nSession finished with status: {:?}", status);
    println!("Total turns: {}", session.turns.len());

    println!("\nTrajectory:");
    for turn in &session.turns {
        println!("  Step {}:", turn.step);
        match &turn.decision {
            Decision::ToolCall { name, arguments, .. } => {
                println!("    Decision: ToolCall({name}, {arguments})");
                if let Some(obs) = &turn.observation {
                    println!("    Observation: {obs}");
                }
            }
            Decision::Final { text } => {
                println!("    Decision: Final({text})");
            }
        }
    }

    assert_eq!(status, RunStatus::Completed);
    println!("\nSession 1 demo completed successfully!");
}
