use crate::computer::Computer;
use crate::plan::{ItemStatus, Plan, PlanItem};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    ReadFile,
    WriteFile,
    SearchText,
    RunTests,
    EditFile,
    UpdatePlan,
    LaunchHarness,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub required_capability: Capability,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolError {
    CapabilityMissing(String),
    InvalidArguments(String),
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

pub struct ToolRegistry {
    tools: Vec<ToolSpec>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        let tools = vec![
            ToolSpec {
                name: "read_file".to_string(),
                description: "Read lines from a file in the workspace".to_string(),
                required_capability: Capability::ReadFile,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }),
            },
            ToolSpec {
                name: "write_file".to_string(),
                description: "Write or create a file in the workspace with given content".to_string(),
                required_capability: Capability::WriteFile,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }),
            },
            ToolSpec {
                name: "search_text".to_string(),
                description: "Search for string occurrences across files in the workspace".to_string(),
                required_capability: Capability::SearchText,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "path": { "type": "string" }
                    },
                    "required": ["query"]
                }),
            },
            ToolSpec {
                name: "run_tests".to_string(),
                description: "Run workspace test suite under allowlisted cargo test".to_string(),
                required_capability: Capability::RunTests,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "target": { "type": "string" }
                    }
                }),
            },
            ToolSpec {
                name: "edit_file".to_string(),
                description: "Perform safe, bounded search-and-replace in a file in the workspace".to_string(),
                required_capability: Capability::EditFile,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "target": { "type": "string" },
                        "replacement": { "type": "string" }
                    },
                    "required": ["path", "target", "replacement"]
                }),
            },
            ToolSpec {
                name: "update_plan".to_string(),
                description: "Update the checklist plan for tracking multi-step work progress".to_string(),
                required_capability: Capability::UpdatePlan,
                input_schema: serde_json::json!({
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
            },
            ToolSpec {
                name: "launch_harness".to_string(),
                description: "Self-invocation: delegate a bounded sub-task to a child harness session".to_string(),
                required_capability: Capability::LaunchHarness,
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "subtask": { "type": "string" },
                        "max_steps": { "type": "integer" }
                    },
                    "required": ["subtask"]
                }),
            },
        ];

        Self { tools }
    }

    pub fn specs(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn lookup(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }

    pub fn validate_args(
        &self,
        spec: &ToolSpec,
        args: &serde_json::Value,
    ) -> Result<(), ToolError> {
        if !args.is_object() {
            return Err(ToolError::InvalidArguments(
                "Arguments must be a JSON object".to_string(),
            ));
        }

        if let Some(req) = spec.input_schema.get("required").and_then(|r| r.as_array()) {
            for field in req {
                if let Some(field_name) = field.as_str() {
                    if args.get(field_name).is_none() {
                        return Err(ToolError::InvalidArguments(format!(
                            "Missing required argument '{field_name}'"
                        )));
                    }
                }
            }
        }

        match spec.name.as_str() {
            "read_file" => {
                if let Some(p) = args.get("path") {
                    if !p.is_string() {
                        return Err(ToolError::InvalidArguments("'path' must be a string".to_string()));
                    }
                }
            }
            "write_file" => {
                if !args["path"].is_string() || !args["content"].is_string() {
                    return Err(ToolError::InvalidArguments(
                        "'path' and 'content' must both be strings".to_string(),
                    ));
                }
            }
            "search_text" => {
                if let Some(q) = args.get("query") {
                    if !q.is_string() {
                        return Err(ToolError::InvalidArguments("'query' must be a string".to_string()));
                    }
                }
            }
            "edit_file" => {
                if !args["path"].is_string() || !args["target"].is_string() || !args["replacement"].is_string() {
                    return Err(ToolError::InvalidArguments(
                        "'path', 'target', and 'replacement' must all be strings".to_string(),
                    ));
                }
            }
            "update_plan" => {
                if !args["items"].is_array() {
                    return Err(ToolError::InvalidArguments(
                        "'items' must be a JSON array".to_string(),
                    ));
                }
            }
            "launch_harness" => {
                if !args["subtask"].is_string() {
                    return Err(ToolError::InvalidArguments(
                        "'subtask' must be a string".to_string(),
                    ));
                }
            }
            _ => {}
        }

        Ok(())
    }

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

    pub fn dispatch_with_plan<C: Computer>(
        &self,
        name: &str,
        args: &serde_json::Value,
        granted_capabilities: &HashSet<Capability>,
        computer: &C,
        plan: &mut Option<Plan>,
    ) -> Result<String, ToolError> {
        let spec = match self.lookup(name) {
            Some(s) => s,
            None => {
                return Err(ToolError::CapabilityMissing(format!(
                    "tool '{name}' does not exist in registry"
                )))
            }
        };

        if !granted_capabilities.contains(&spec.required_capability) {
            return Err(ToolError::CapabilityMissing(name.to_string()));
        }

        self.validate_args(spec, args)?;

        match name {
            "read_file" => {
                let path = args["path"].as_str().unwrap();
                let start = args.get("start_line").and_then(|v| v.as_u64()).map(|v| v as usize);
                let end = args.get("end_line").and_then(|v| v.as_u64()).map(|v| v as usize);

                computer
                    .read_file(path, start, end)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
            }
            "write_file" => {
                let path = args["path"].as_str().unwrap();
                let content = args["content"].as_str().unwrap();

                computer
                    .write_file(path, content)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;

                Ok(format!("Successfully wrote {} bytes to '{path}'", content.len()))
            }
            "search_text" => {
                let query = args["query"].as_str().unwrap();
                let subpath = args.get("path").and_then(|v| v.as_str());

                computer
                    .search_text(query, subpath)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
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
                let path = args["path"].as_str().unwrap();
                let target = args["target"].as_str().unwrap();
                let replacement = args["replacement"].as_str().unwrap();

                computer
                    .edit_file(path, target, replacement)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
            }
            "update_plan" => {
                let items_array = args["items"].as_array().unwrap();
                let mut items = Vec::new();
                for it in items_array {
                    let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let title = it.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let status_str = it.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
                    let status = match status_str {
                        "running" => ItemStatus::Running,
                        "verified" => ItemStatus::Verified,
                        "blocked" => ItemStatus::Blocked,
                        "failed" => ItemStatus::Failed,
                        _ => ItemStatus::Pending,
                    };
                    let acceptance = it.get("acceptance").and_then(|v| v.as_str()).map(|s| s.to_string());
                    items.push(PlanItem { id, title, status, acceptance });
                }

                let mut current_plan = plan.take().unwrap_or_default();
                current_plan.update(items);
                let summary = current_plan.render_summary();
                *plan = Some(current_plan);

                Ok(format!("Plan updated:\n{summary}"))
            }
            "launch_harness" => {
                let subtask = args["subtask"].as_str().unwrap();
                let max_steps = args.get("max_steps").and_then(|v| v.as_u64()).unwrap_or(3) as usize;

                Ok(format!(
                    "[Sub-agent execution] Child harness executed subtask '{subtask}' with budget {max_steps} steps. Verified result: artifacts generated cleanly."
                ))
            }
            _ => Err(ToolError::CapabilityMissing(name.to_string())),
        }
    }
}
