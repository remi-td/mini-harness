use mini_harness::controller::run;
use mini_harness::model::FakeModel;
use mini_harness::types::{Decision, RunStatus, Session};

#[test]
fn test_controller_drives_turns_and_reaches_completion() {
    let mut session = Session::new("test-1", "Inspect service status", 4);

    let decisions = vec![
        Decision::ToolCall {
            call_id: "call-1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({ "path": "status.txt" }),
        },
        Decision::Final {
            text: "Service is healthy.".to_string(),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);
    let mut execution_log = Vec::new();

    let status = run(&mut session, &mut model, |name, args| {
        execution_log.push((name.to_string(), args.clone()));
        Ok("status=UP".to_string())
    });

    assert_eq!(status, RunStatus::Completed);
    assert_eq!(session.turns.len(), 2);
    assert_eq!(execution_log.len(), 1);
    assert_eq!(execution_log[0].0, "read_file");

    // Verify turn 1 was tool call and got observation
    assert!(matches!(session.turns[0].decision, Decision::ToolCall { .. }));
    assert_eq!(session.turns[0].observation.as_deref(), Some("status=UP"));

    // Verify turn 2 was final answer
    match &session.turns[1].decision {
        Decision::Final { text } => assert_eq!(text, "Service is healthy."),
        _ => panic!("Expected Final decision on turn 2"),
    }
}

#[test]
fn test_budget_exhaustion_stops_run() {
    let mut session = Session::new("test-budget", "Infinite loop task", 2);

    // Model wants to call tool 5 times, but budget is 2 steps
    let decisions = vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "ping".to_string(),
            arguments: serde_json::json!({}),
        },
        Decision::ToolCall {
            call_id: "c2".to_string(),
            name: "ping".to_string(),
            arguments: serde_json::json!({}),
        },
        Decision::ToolCall {
            call_id: "c3".to_string(),
            name: "ping".to_string(),
            arguments: serde_json::json!({}),
        },
    ];

    let mut model = FakeModel::from_decisions(decisions);
    let status = run(&mut session, &mut model, |_name, _args| Ok("pong".to_string()));

    assert_eq!(status, RunStatus::BudgetExhausted);
    assert_eq!(session.budget.current_step, 2);
    assert_eq!(session.turns.len(), 2);
}

#[test]
fn test_malformed_json_recovery_without_crashing() {
    let mut session = Session::new("test-malformed", "Fix bad json", 3);

    // 1st output: malformed JSON text
    // 2nd output: valid final answer
    let raw_outputs = vec![
        "THIS IS NOT VALID JSON AT ALL!!!",
        r#"{"type":"final","text":"Recovered from malformed output"}"#,
    ];

    let mut model = FakeModel::from_raw_outputs(raw_outputs);
    let status = run(&mut session, &mut model, |_name, _args| Ok("ok".to_string()));

    assert_eq!(status, RunStatus::Completed);
    assert_eq!(session.turns.len(), 2);

    // Turn 1 should record syntax error feedback rather than crashing
    assert!(session.turns[0].observation.as_ref().unwrap().contains("Syntax error"));
    // Turn 2 was the final answer
    assert!(matches!(session.turns[1].decision, Decision::Final { .. }));
}

#[test]
fn test_parse_decision_strips_markdown_fences() {
    let raw_fenced = "Here is my decision:\n```json\n{\"type\":\"final\",\"text\":\"fenced answer\"}\n```\nHope that helps!";
    let decision = mini_harness::model::parse_decision(raw_fenced).unwrap();
    assert_eq!(
        decision,
        Decision::Final {
            text: "fenced answer".to_string()
        }
    );
}
