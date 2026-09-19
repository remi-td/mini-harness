use crate::computer::Computer;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    ReadFile,
    SearchText,
    RunTests,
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
        ];

        Self { tools }
    }

    pub fn specs(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn lookup(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Validates arguments against required schema fields.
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

        // Check specific types
        if spec.name == "read_file" {
            let path_val = args.get("path");
            if let Some(p) = path_val {
                if !p.is_string() {
                    return Err(ToolError::InvalidArguments(
                        "'path' argument must be a string".to_string(),
                    ));
                }
            }
        }

        if spec.name == "search_text" {
            let q_val = args.get("query");
            if let Some(q) = q_val {
                if !q.is_string() {
                    return Err(ToolError::InvalidArguments(
                        "'query' argument must be a string".to_string(),
                    ));
                }
            }
        }

        Ok(())
    }

    /// Dispatch tool call with capability and computer enforcement.
    pub fn dispatch<C: Computer>(
        &self,
        name: &str,
        args: &serde_json::Value,
        granted_capabilities: &HashSet<Capability>,
        computer: &C,
    ) -> Result<String, ToolError> {
        let spec = match self.lookup(name) {
            Some(s) => s,
            None => {
                return Err(ToolError::CapabilityMissing(format!(
                    "tool '{name}' does not exist in registry"
                )))
            }
        };

        // Capability enforcement
        if !granted_capabilities.contains(&spec.required_capability) {
            return Err(ToolError::CapabilityMissing(name.to_string()));
        }

        // Schema validation
        self.validate_args(spec, args)?;

        // Execute against bounded computer
        match name {
            "read_file" => {
                let path = args["path"].as_str().unwrap();
                let start = args.get("start_line").and_then(|v| v.as_u64()).map(|v| v as usize);
                let end = args.get("end_line").and_then(|v| v.as_u64()).map(|v| v as usize);

                computer
                    .read_file(path, start, end)
                    .map_err(|e| ToolError::ExecutionFailed(e.to_string()))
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
            _ => Err(ToolError::CapabilityMissing(name.to_string())),
        }
    }
}
