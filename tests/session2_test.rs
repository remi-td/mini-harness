use mini_harness::computer::{Computer, LocalComputer};
use mini_harness::tools::{Capability, ToolError, ToolRegistry};
use std::collections::HashSet;
use tempfile::tempdir;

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
