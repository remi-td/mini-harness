//! # Tools Module: Capabilities, Tool Schemas, and Safe Execution Dispatch
//!
//! An agent harness never exposes raw OS syscalls or unchecked execution primitives to an LLM.
//! Instead, all interactions with the external world are brokered through **Tools** — typed,
//! schema-validated, capability-governed function boundaries.
//!
//! ## Core Architecture:
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────────┐
//! │                 MODEL DECISION (JSON AST)                   │
//! │           Decision::CallTool { name, arguments }            │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                  TOOL REGISTRY VALIDATION                   │
//! │  1. Registry Lookup: Does this tool name exist?             │
//! │  2. Capability Allowlist: Does session have permission?     │
//! │  3. Schema Validation: Do argument types and keys match?   │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │ (Passes All Gates)
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                      TOOL DISPATCH                          │
//! │  - computer.read_file()   - computer.edit_file()            │
//! │  - computer.write_file()  - computer.run_tests()            │
//! │  - computer.search_text() - plan.update()                   │
//! └─────────────────────────────────────────────────────────────┘
//! ```
//!
//! ## Key Invariants & Principles:
//! - **Capability-Based Security (Least Privilege)**: A tool cannot execute unless the caller
//!   specifically holds its associated [`Capability`]. For instance, a read-only code review
//!   session omits `Capability::WriteFile` and `Capability::EditFile`.
//! - **Structural Argument Validation**: Before any filesystem or subprocess operation occurs,
//!   `validate_args` verifies JSON types, required fields, and semantic bounds.
//! - **Actionable Failure Feedback**: Validation and execution errors return structured [`ToolError`]
//!   messages that are fed back into the agent's context, allowing it to self-correct invalid arguments
//!   rather than crashing the harness.

use crate::computer::Computer;
use crate::plan::{Plan, PlanItem};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Fine-grained capability tokens governing tool access.
///
/// Under the Principle of Least Privilege, an agent session is instantiated with an allowlist
/// of `HashSet<Capability>`. Attempting to call a tool without its granted capability is
/// rejected with [`ToolError::CapabilityMissing`] before any effect occurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    /// Permission to inspect files within workspace bounds.
    ReadFile,
    /// Permission to create or overwrite files in the workspace.
    WriteFile,
    /// Permission to search across file contents in the workspace.
    SearchText,
    /// Permission to invoke allowlisted project test runner (`cargo test`).
    RunTests,
    /// Permission to perform surgical substring search-and-replace edits.
    EditFile,
    /// Permission to mutate the multi-step plan checklist.
    UpdatePlan,
    /// Permission to spawn recursive child sub-agents for isolated subtasks.
    LaunchHarness,
    Context,
    RunGeneratedCode,
    RunRetained,
}

/// Metadata specification defining a tool's contract and argument schema.
///
/// These specifications are serialized and embedded directly into the model's system prompt,
/// teaching the LLM which tools exist, what arguments they accept, and what they accomplish.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Unique identifier for the tool (e.g. `"read_file"`).
    pub name: String,
    /// Human- and LLM-readable description of what the tool does and when to call it.
    pub description: String,
    /// The capability token required to invoke this tool.
    pub required_capability: Capability,
    /// JSON Schema describing expected parameters and required object properties.
    pub input_schema: serde_json::Value,
}

/// Domain errors occurring during tool resolution, validation, or execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolError {
    /// The current session does not hold the required capability token for this tool.
    CapabilityMissing(String),
    /// The arguments supplied by the model did not conform to the tool's JSON schema.
    InvalidArguments(String),
    /// The underlying computer boundary or plan engine failed during execution.
    ExecutionFailed(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::CapabilityMissing(name) => {
                write!(f, "capability_missing: session lacks permission for tool '{name}'")
            }
            ToolError::InvalidArguments(msg) => write!(f, "invalid_arguments: {msg}"),
            ToolError::ExecutionFailed(msg) => write!(f, "execution_failed: {msg}"),
        }
    }
}

impl std::error::Error for ToolError {}

/// Central catalog and dispatch coordinator for all agent tools.
///
/// Houses the specifications for all available actions and acts as the gatekeeper
/// ensuring security capabilities and argument validity prior to execution.
pub struct ToolRegistry {
    tools: Vec<ToolSpec>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    /// Initializes the default tool registry populated with standard harness capabilities:
    /// - `read_file`: Line-bounded file inspection.
    /// - `write_file`: File creation and atomic overwrite.
    /// - `search_text`: Grep-like recursive text search.
    /// - `run_tests`: Sandboxed test runner execution.
    /// - `edit_file`: Safe, surgical single-match string substitution.
    /// - `update_plan`: Multi-step checklist state tracking.
    /// - `launch_harness`: Recursive sub-agent delegation.
    pub fn new() -> Self {
        let spec = |name: &str, desc: &str, cap: Capability, schema: serde_json::Value| ToolSpec {
            name: name.to_string(),
            description: desc.to_string(),
            required_capability: cap,
            input_schema: schema,
        };

        Self {
            tools: vec![
                spec(
                    "read_file",
                    "Read lines from a file in the workspace",
                    Capability::ReadFile,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "path": { "type": "string" },
                            "start_line": { "type": "integer" },
                            "end_line": { "type": "integer" }
                        },
                        "required": ["path"]
                    }),
                ),
                spec(
                    "write_file",
                    "Write or create a file in the workspace with given content",
                    Capability::WriteFile,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "path": { "type": "string" },
                            "content": { "type": "string" }
                        },
                        "required": ["path", "content"]
                    }),
                ),
                spec(
                    "search_text",
                    "Search for string occurrences across files in the workspace",
                    Capability::SearchText,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "query": { "type": "string" },
                            "path": { "type": "string" }
                        },
                        "required": ["query"]
                    }),
                ),
                spec(
                    "run_tests",
                    "Run workspace test suite under allowlisted cargo test",
                    Capability::RunTests,
                    serde_json::json!({
                        "type": "object",
                        "properties": { "target": { "type": "string" } }
                    }),
                ),
                spec(
                    "edit_file",
                    "Perform safe, bounded search-and-replace in a file in the workspace",
                    Capability::EditFile,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "path": { "type": "string" },
                            "target": { "type": "string" },
                            "replacement": { "type": "string" }
                        },
                        "required": ["path", "target", "replacement"]
                    }),
                ),
                spec(
                    "update_plan",
                    "Update the checklist plan for tracking multi-step work progress",
                    Capability::UpdatePlan,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "items": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "id": { "type": "string" },
                                        "title": { "type": "string" },
                                        "status": { "type": "string" },
                                        "acceptance": { "type": "string" }
                                    },
                                    "required": ["id", "title", "status"]
                                }
                            }
                        },
                        "required": ["items"]
                    }),
                ),
                spec("file", "List/read/write/edit files; each operation has its own permission", Capability::ReadFile, serde_json::json!({"type":"object","properties":{"op":{"type":"string","enum":["list","read","write","edit"]},"path":{"type":"string"},"content":{"type":"string"},"target":{"type":"string"},"replacement":{"type":"string"},"start_line":{"type":"integer"},"end_line":{"type":"integer"}},"required":["op","path"]})),
                spec("search", "Search workspace text", Capability::SearchText, serde_json::json!({"type":"object","properties":{"query":{"type":"string"},"path":{"type":"string"}},"required":["query"]})),
                spec("run", "Run the workspace Cargo package with argument values", Capability::RunGeneratedCode, serde_json::json!({"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}}},"required":["args"]})),
                spec("context", "Select past observation steps for the next context view", Capability::Context, serde_json::json!({"type":"object","properties":{"steps":{"type":"array","items":{"type":"integer"}}},"required":["steps"]})),
                spec("spawn", "Start a child session; path is the exact relative artifact filename the child must create and expected is a literal substring to verify", Capability::LaunchHarness, serde_json::json!({"type":"object","properties":{"subtask":{"type":"string","description":"The child's independent task"},"max_steps":{"type":"integer","description":"Reserved number of model decisions"},"path":{"type":"string","description":"Exact artifact path relative to child workspace, e.g. result.txt; not the child name"},"expected":{"type":"string","description":"Literal substring to verify in the artifact, e.g. alpha; not a natural-language condition"},"inputs":{"type":"object","additionalProperties":{"type":"string"}},"capabilities":{"type":"array","items":{"type":"string"}}},"required":["subtask","max_steps","path","expected"]})),
                spec("status", "Inspect a child", Capability::LaunchHarness, serde_json::json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"]})),
                spec("join", "Join a child and return verified artifact, optionally integrating into the parent workspace", Capability::LaunchHarness, serde_json::json!({"type":"object","properties":{"id":{"type":"string"},"destination":{"type":"string"}},"required":["id"]})),
                spec("cancel", "Cancel a child", Capability::LaunchHarness, serde_json::json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"]})),
                spec(
                    "launch_harness",
                    "Self-invocation: delegate a bounded sub-task to a child harness session",
                    Capability::LaunchHarness,
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "subtask": { "type": "string" },
                            "max_steps": { "type": "integer" }
                        },
                        "required": ["subtask"]
                    }),
                ),
            ],
        }
    }

    /// Access the registered tool specifications.
    pub fn specs(&self) -> &[ToolSpec] {
        &self.tools
    }

    /// Find a tool specification by its unique name.
    pub fn lookup(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Validates raw JSON arguments against the tool's specification.
    ///
    /// Checks:
    /// 1. Arguments payload is a JSON object.
    /// 2. All mandatory fields declared in `"required"` exist.
    /// 3. Types for present fields match their declared schema types.
    pub fn validate_args(
        &self,
        spec: &ToolSpec,
        args: &serde_json::Value,
    ) -> Result<(), ToolError> {
        let obj = args.as_object().ok_or_else(|| {
            ToolError::InvalidArguments("Arguments must be a JSON object".to_string())
        })?;

        // Validate presence of all required fields
        if let Some(req) = spec.input_schema.get("required").and_then(|r| r.as_array()) {
            for field in req {
                if let Some(field_name) = field.as_str() {
                    if !obj.contains_key(field_name) {
                        return Err(ToolError::InvalidArguments(format!(
                            "Missing required argument '{field_name}'"
                        )));
                    }
                }
            }
        }

        // Schema-driven type validation: check each present field against its declared type
        if let Some(props) = spec.input_schema.get("properties").and_then(|p| p.as_object()) {
            for (key, val) in obj {
                if let Some(prop_schema) = props.get(key.as_str()) {
                    let expected_type = prop_schema.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    let type_ok = match expected_type {
                        "string" => val.is_string(),
                        "integer" => val.is_i64() || val.is_u64(),
                        "number" => val.is_number(),
                        "boolean" => val.is_boolean(),
                        "array" => val.is_array(),
                        "object" => val.is_object(),
                        _ => true,
                    };
                    if !type_ok {
                        return Err(ToolError::InvalidArguments(format!(
                            "'{key}' must be of type '{expected_type}'"
                        )));
                    }
                }
            }
        }

        Ok(())
    }

    /// Dispatches a tool execution request without persisting or modifying plan state.
    ///
    /// Convenience wrapper around [`Self::dispatch_with_plan`].
    pub fn dispatch<C: Computer>(
        &self,
        name: &str,
        args: &serde_json::Value,
        granted_capabilities: &HashSet<Capability>,
        computer: &C,
    ) -> Result<String, ToolError> {
        let mut dummy_plan = None;
        self.dispatch_with_plan(name, args, granted_capabilities, computer, &mut dummy_plan)
    }

    /// Dispatches a tool execution through all security and validation gates.
    ///
    /// ## Execution Flow:
    /// 1. Look up tool by name in the registry.
    /// 2. Verify that `granted_capabilities` contains `spec.required_capability`.
    /// 3. Validate arguments against `spec.input_schema`.
    /// 4. Execute operation against the `computer` or mutate `plan`.
    /// 5. Return formatted string output on success, or [`ToolError`] on failure.
    pub fn dispatch_with_plan<C: Computer>(
        &self,
        name: &str,
        args: &serde_json::Value,
        granted_capabilities: &HashSet<Capability>,
        computer: &C,
        plan: &mut Option<Plan>,
    ) -> Result<String, ToolError> {
        // Compact File and Search operations reuse the established authority checks.
        if name == "file" {
            let op = args["op"].as_str().ok_or_else(|| ToolError::InvalidArguments("missing file operation".into()))?;
            if op == "list" {
                if !granted_capabilities.contains(&Capability::ReadFile) { return Err(ToolError::CapabilityMissing("file.list".into())); }
                let path = args["path"].as_str().ok_or_else(|| ToolError::InvalidArguments("missing path".into()))?;
                return computer.list_files(path).map_err(|e|ToolError::ExecutionFailed(e.to_string()));
            }
            let alias = match op {
                "read" => "read_file",
                "write" => "write_file",
                "edit" => "edit_file",
                _ => return Err(ToolError::InvalidArguments("unknown file operation".into())),
            };
            return self.dispatch_with_plan(alias,args,granted_capabilities,computer,plan);
        }
        if name == "search" {
            return self.dispatch_with_plan("search_text",args,granted_capabilities,computer,plan);
        }
        // Gate 1: Tool must exist
        let spec = match self.lookup(name) {
            Some(s) => s,
            None => {
                return Err(ToolError::CapabilityMissing(format!(
                    "tool '{name}' does not exist in registry"
                )))
            }
        };

        // Gate 2: Capability authorization check
        if !granted_capabilities.contains(&spec.required_capability) {
            return Err(ToolError::CapabilityMissing(name.to_string()));
        }

        // Gate 3: Schema and argument type validation
        self.validate_args(spec, args)?;

        // Helper for safe parameter extraction without panicking
        let str_arg = |key: &str| -> Result<&str, ToolError> {
            args[key].as_str().ok_or_else(|| {
                ToolError::InvalidArguments(format!("Argument '{key}' must be a string"))
            })
        };

        // Gate 4: Execution dispatch
        match name {
            "read_file" => {
                let path = str_arg("path")?;
                let start = args.get("start_line").and_then(|v| v.as_u64()).map(|v| v as usize);
                let end = args.get("end_line").and_then(|v| v.as_u64()).map(|v| v as usize);

                computer
                    .read_file(path, start, end)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
            }
            "write_file" => {
                let path = str_arg("path")?;
                let content = str_arg("content")?;

                computer
                    .write_file(path, content)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;

                Ok(format!("Successfully wrote {} bytes to '{path}'", content.len()))
            }
            "search_text" => {
                let query = str_arg("query")?;
                let subpath = args.get("path").and_then(|v| v.as_str());

                computer
                    .search_text(query, subpath)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
            }
            "run" => {
                let args: Vec<String> = serde_json::from_value(args["args"].clone()).map_err(|e|ToolError::InvalidArguments(e.to_string()))?;
                let output = computer.run_package(&args).map_err(|e|ToolError::ExecutionFailed(e.to_string()))?;
                serde_json::to_string(&output).map_err(|e|ToolError::ExecutionFailed(e.to_string()))
            }
            "run_tests" => {
                let target = args.get("target").and_then(|v| v.as_str());
                let output = computer
                    .run_tests(target)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;

                Ok(format!(
                    "exit_code: {}\nstdout:\n{}\nstderr:\n{}",
                    output.exit_code, output.stdout, output.stderr
                ))
            }
            "edit_file" => {
                let path = str_arg("path")?;
                let target = str_arg("target")?;
                let replacement = str_arg("replacement")?;

                computer
                    .edit_file(path, target, replacement)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
            }
            "update_plan" => {
                let items: Vec<PlanItem> = serde_json::from_value(args["items"].clone())
                    .map_err(|e| ToolError::InvalidArguments(format!("Invalid plan items: {e}")))?;

                let mut current_plan = plan.take().unwrap_or_default();
                current_plan.update(items);
                let summary = current_plan.render_summary();
                *plan = Some(current_plan);

                Ok(format!("Plan updated:\n{summary}"))
            }
            "launch_harness" => Err(ToolError::ExecutionFailed("Delegation requires the controller".into())),
            _ => Err(ToolError::CapabilityMissing(name.to_string())),
        }
    }
}
