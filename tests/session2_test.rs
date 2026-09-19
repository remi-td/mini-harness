//! # Session 2 Test Suite: Sandboxing, Capabilities, and Controlled Effects
//!
//! Verifies the security and execution invariants established in Session 2:
//! - Path traversal attacks (`../../etc/passwd`) are blocked before touching disk.
//! - Capability-based authorization strictly enforces the Principle of Least Privilege.
//! - Input arguments are structurally validated against tool schemas.
//! - Arbitrary shell command injections in subprocess execution are rejected.
//! - Tool outputs are bounded by byte and line quotas to protect prompt context.

use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::tools::{Capability, ToolError, ToolRegistry};
use std::collections::HashSet;
use tempfile::tempdir;

/// Verifies that directory traversal attacks attempting to access files outside the workspace root
/// are rejected by `safe_resolve` with a `PathEscape` error.
#[test]
fn test_path_traversal_attack_rejected() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    let registry = ToolRegistry::new();

    let mut caps = HashSet::new();
    caps.insert(Capability::ReadFile);

    // Attempt traversal outside sandbox
    let malicious_args = serde_json::json!({
        "path": "../../etc/passwd"
    });

    let res = registry.dispatch("read_file", &malicious_args, &caps, &computer);
    assert!(res.is_err());
    let err = res.unwrap_err();
    assert!(
        matches!(err, ToolError::ExecutionFailed(ref msg) if msg.contains("escapes workspace boundary")),
        "Expected PathEscape error, got: {err:?}"
    );
}

/// Verifies the Principle of Least Privilege: attempting to execute a tool without
/// the corresponding `Capability` token is rejected with `CapabilityMissing`.
#[test]
fn test_missing_capability_rejected() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    let registry = ToolRegistry::new();

    // Granted NO capabilities
    let caps = HashSet::new();

    let args = serde_json::json!({
        "path": "hello.txt"
    });

    let res = registry.dispatch("read_file", &args, &caps, &computer);
    assert_eq!(
        res.unwrap_err(),
        ToolError::CapabilityMissing("read_file".to_string())
    );
}

/// Verifies that tool argument schemas are strictly enforced prior to execution.
/// Missing required fields or incorrect types return `InvalidArguments`.
#[test]
fn test_malformed_arguments_rejected() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    let registry = ToolRegistry::new();

    let mut caps = HashSet::new();
    caps.insert(Capability::ReadFile);

    // Missing required "path" field
    let bad_args = serde_json::json!({
        "wrong_field": 123
    });

    let res = registry.dispatch("read_file", &bad_args, &caps, &computer);
    assert!(matches!(res.unwrap_err(), ToolError::InvalidArguments(_)));
}

/// Verifies that subprocess arguments cannot inject arbitrary shell commands.
/// Characters like `;`, `&`, `|` in the test target argument trigger `Disallowed test target`.
#[test]
fn test_arbitrary_shell_injection_rejected_in_run_tests() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    let registry = ToolRegistry::new();

    let mut caps = HashSet::new();
    caps.insert(Capability::RunTests);

    // Attempt shell injection via target argument
    let injection_args = serde_json::json!({
        "target": "foo; rm -rf /"
    });

    let res = registry.dispatch("run_tests", &injection_args, &caps, &computer);
    assert!(res.is_err());
    let err = res.unwrap_err();
    assert!(
        matches!(err, ToolError::ExecutionFailed(ref msg) if msg.contains("Disallowed test target")),
        "Expected command disallowed, got: {err:?}"
    );
}

/// Verifies that large tool outputs are bounded according to byte and line limits,
/// preventing the agent from exhausting its context window with excessive logs.
#[test]
fn test_normal_tool_output_is_bounded() {
    let dir = tempdir().unwrap();
    // Computer with strict small limit: 50 bytes, 5 lines
    let computer = LocalComputer::with_limits(dir.path(), 50, 5).unwrap();

    // Create a large file
    let large_content = "line1: some text\nline2: more text\nline3: extra text\nline4: another line\nline5: fifth line\nline6: sixth line\nline7: seventh line\n";
    computer.write_file("large.txt", large_content).unwrap();

    let registry = ToolRegistry::new();
    let mut caps = HashSet::new();
    caps.insert(Capability::ReadFile);

    let res = registry
        .dispatch(
            "read_file",
            &serde_json::json!({ "path": "large.txt" }),
            &caps,
            &computer,
        )
        .unwrap();

    assert!(res.contains("[TRUNCATED]"));
    assert!(res.len() <= 100);
}

/// Verifies that `write_file` creates parent directories automatically, respects
/// capability authorization, and accurately mutates workspace files.
#[test]
fn test_write_file_creates_file_and_enforces_capability() {
    let dir = tempdir().unwrap();
    let computer = LocalComputer::new(dir.path()).unwrap();
    let registry = ToolRegistry::new();

    // 1. Without WriteFile capability -> Denied
    let mut caps = HashSet::new();
    caps.insert(Capability::ReadFile);

    let res = registry.dispatch(
        "write_file",
        &serde_json::json!({ "path": "sub/hello.txt", "content": "Hello World!" }),
        &caps,
        &computer,
    );
    assert_eq!(
        res.unwrap_err(),
        ToolError::CapabilityMissing("write_file".to_string())
    );

    // 2. With WriteFile capability -> Success
    caps.insert(Capability::WriteFile);
    let ok_res = registry.dispatch(
        "write_file",
        &serde_json::json!({ "path": "sub/hello.txt", "content": "Hello World!" }),
        &caps,
        &computer,
    );
    assert!(ok_res.is_ok());

    // 3. Verify file content matches
    let content = computer.read_file("sub/hello.txt", None, None).unwrap();
    assert_eq!(content, "Hello World!");
}
