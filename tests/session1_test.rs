//! # Session 1 Test Suite: The Core Loop and Inversion of Control
//!
//! Verifies the foundational mechanics established in Session 1:
//! - Autonomous turn execution under Inversion of Control.
//! - Deterministic budget termination stopping rules.
//! - Self-correcting recovery from malformed/non-JSON LLM responses.
//! - 3-stage robust JSON decision parsing and markdown fence stripping.

use mini_harness::controller::run;
use mini_harness::model::FakeModel;
use mini_harness::types::{Decision, RunStatus, Session};

/// Verifies that the controller loop drives multi-turn execution, passes observations
/// back to the model, and halts with `RunStatus::Completed` when `Decision::Final` is received.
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

/// Verifies that budget limits stop runaway execution loops deterministically,
/// setting status to `RunStatus::BudgetExhausted`.
#[test]
fn test_budget_exhaustion_stops_run() {
    let mut session = Session::new("test-budget", "Infinite loop task", 2);

    // Model wants to call tool 5 times, but budget is restricted to 2 steps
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

/// Verifies that when a model produces invalid, non-JSON text, the harness does not crash.
/// Instead, it records syntax error feedback and allows the model to self-correct on the next turn.
#[test]
fn test_malformed_json_recovery_without_crashing() {
    let mut session = Session::new("test-malformed", "Fix bad json", 3);

    // 1st output: malformed raw text
    // 2nd output: valid JSON final answer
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

/// Verifies Stage 2 extraction: stripping markdown code fences (```json ... ```)
/// and extracting embedded JSON payloads.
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

/// Verifies Stage 3 normalization: accommodating varied LLM formats:
/// 1. Implicit tool call without explicit `"type": "tool_call"`.
/// 2. OpenAI function-calling schema (`"tool_calls": [...]`).
/// 3. Implicit final answer with `"content": "..."`.
#[test]
fn test_parse_decision_normalizes_flexible_llm_schemas() {
    // 1. Implicit tool_call omitting "type": "tool_call"
    let raw_implicit = r#"{"name": "read_file", "arguments": {"path": "main.rs"}}"#;
    let d1 = mini_harness::model::parse_decision(raw_implicit).unwrap();
    assert_eq!(
        d1,
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({ "path": "main.rs" }),
        }
    );

    // 2. OpenAI style tool_calls array
    let raw_openai = r#"{"tool_calls": [{"id": "call_99", "function": {"name": "write_file", "arguments": "{\"path\":\"a.txt\",\"content\":\"hi\"}"}}]}"#;
    let d2 = mini_harness::model::parse_decision(raw_openai).unwrap();
    assert_eq!(
        d2,
        Decision::ToolCall {
            call_id: "call_99".to_string(),
            name: "write_file".to_string(),
            arguments: serde_json::json!({ "path": "a.txt", "content": "hi" }),
        }
    );

    // 3. Implicit final answer with content
    let raw_content = r#"{"content": "Completed successfully!"}"#;
    let d3 = mini_harness::model::parse_decision(raw_content).unwrap();
    assert_eq!(
        d3,
        Decision::Final {
            text: "Completed successfully!".to_string()
        }
    );
}
