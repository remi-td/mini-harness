//! Provider schemas describe the available calls. The dispatcher checks the
//! specific operation again, even for JSON proposals outside the catalogue.
use crate::computer::Computer;
use crate::plan::Plan;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
    Publish,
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

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum FileOp {
    List { path: String },
    Read { path: String, start_line: Option<usize>, end_line: Option<usize> },
    Write { path: String, content: String },
    Edit { path: String, target: String, replacement: String },
}

impl ToolRegistry {
    pub fn new() -> Self {
        use Capability::*;
        let text = json!({"type":"string"});
        let number = json!({"type":"integer","minimum":1});
        let id = json!({"id":text});
        let spec = |name: &str,
                    description: &str,
                    required_capability,
                    properties: Value,
                    required: &[&str]| ToolSpec {
            name: name.into(),
            description: description.into(),
            required_capability,
            input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        };
        let tools=vec![
            spec("file","List/read a path, write content or edit one unique target with replacement",ReadFile,json!({
                "op":{"type":"string","enum":["list","read","write","edit"]},"path":text,
                "start_line":number,"end_line":number,"content":text,"target":text,"replacement":text
            }),&["op","path"]),
            spec("search","Search workspace text",SearchText,json!({"query":text,"path":text}),&["query"]),
            spec("run","Run the workspace Cargo package",RunGeneratedCode,
                json!({"args":{"type":"array","items":text}}),&["args"]),
            spec("run_tests","Run Cargo tests",RunTests,json!({"target":text}),&[]),
            spec("update_plan","Replace the optional checklist",UpdatePlan,json!({
                "items":{"type":"array","items":{"type":"object","properties":{
                    "id":text,"title":text,"acceptance":text,
                    "status":{"type":"string","enum":["pending","running","verified","blocked","failed"]}
                },"required":["id","title","status"]}}
            }),&["items"]),
            spec("context","Manage working history. Select steps and optional summary, reset to all turns, list historical steps from a step number, or read a prior decision/observation by byte offset. Later turns accumulate.",Context,
                json!({"op":{"type":"string","enum":["select","reset","list","read"]},
                    "steps":{"type":"array","items":number},"summary":text,"from":number,"step":number,
                    "field":{"type":"string","enum":["decision","observation"]},"offset":{"type":"integer","minimum":0}}),&[]),
            spec("spawn","Start a child. Give its exact relative artifact path and a literal expected substring.",
                LaunchHarness,json!({"subtask":text,"max_steps":number,"path":text,"expected":text,
                    "inputs":{"type":"object","additionalProperties":text},
                    "capabilities":{"type":"array","items":text}
                }),&["subtask","max_steps","path","expected"]),
            spec("status","Inspect a child",LaunchHarness,id.clone(),&["id"]),
            spec("cancel","Stop a child",LaunchHarness,id,&["id"]),
            spec("join","Wait for a verified artifact and optionally copy it to destination",LaunchHarness,
                json!({"id":text,"destination":text}),&["id"]),
        ];
        Self { tools }
    }

    pub fn specs(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub(crate) fn visible(&self, caps: &HashSet<Capability>) -> Vec<ToolSpec> {
        use Capability::*;
        let mut tools = Vec::new();
        for spec in &self.tools {
            let mut tool = spec.clone();
            if tool.name == "file" {
                let ops = [
                    ("read", ReadFile),
                    ("list", ReadFile),
                    ("write", WriteFile),
                    ("edit", EditFile),
                ];
                let allowed: Vec<_> = ops.iter().filter(|(_, cap)| caps.contains(cap)).collect();
                let Some((_, cap)) = allowed.first() else { continue };
                tool.required_capability = *cap;
                tool.input_schema["properties"]["op"]["enum"] =
                    json!(allowed.iter().map(|(op, _)| op).collect::<Vec<_>>());
            } else if !caps.contains(&tool.required_capability) && tool.name != "context" {
                continue;
            }
            tools.push(tool);
        }
        tools
    }

    pub fn dispatch(
        &self,
        name: &str,
        args: &Value,
        caps: &HashSet<Capability>,
        computer: &dyn Computer,
    ) -> Result<String, ToolError> {
        self.dispatch_with_plan(name, args, caps, computer, &mut None)
    }

    pub(crate) fn dispatch_with_plan(
        &self,
        name: &str,
        args: &Value,
        caps: &HashSet<Capability>,
        computer: &dyn Computer,
        plan: &mut Option<Plan>,
    ) -> Result<String, ToolError> {
        use Capability::*;
        let permit = |cap| {
            if caps.contains(&cap) {
                Ok(())
            } else {
                Err(ToolError::CapabilityMissing(name.into()))
            }
        };
        let invalid = |e: serde_json::Error| ToolError::InvalidArguments(e.to_string());
        let failed = |e: crate::computer::ComputerError| ToolError::ExecutionFailed(e.to_string());
        if !args.is_object() {
            return Err(ToolError::InvalidArguments("expected object".into()));
        }
        // Keep historical input names without advertising duplicate native functions.
        match name {
            "file" | "read_file" | "edit_file" | "write_file" => {
                let mut file = args.clone();
                if let Some(op) = name.strip_suffix("_file") {
                    file["op"] = json!(op);
                }
                match serde_json::from_value(file).map_err(invalid)? {
                    FileOp::List { path } => {
                        permit(ReadFile)?;
                        computer.list_files(&path)
                    }
                    FileOp::Read { path, start_line, end_line } => {
                        permit(ReadFile)?;
                        if start_line == Some(0)
                            || end_line.is_some_and(|end| end < start_line.unwrap_or(1))
                        {
                            return Err(ToolError::InvalidArguments("invalid line range".into()));
                        }
                        computer.read_file(&path, start_line, end_line)
                    }
                    FileOp::Write { path, content } => {
                        permit(WriteFile)?;
                        computer.write_file(&path, &content).map_err(failed)?;
                        Ok(format!("Wrote {} bytes to {path}", content.len()))
                    }
                    FileOp::Edit { path, target, replacement } => {
                        permit(EditFile)?;
                        computer.edit_file(&path, &target, &replacement)
                    }
                }
                .map_err(failed)
            }
            "search" | "search_text" => {
                permit(SearchText)?;
                let query = args["query"]
                    .as_str()
                    .ok_or_else(|| ToolError::InvalidArguments("missing query".into()))?;
                let path: Option<String> =
                    serde_json::from_value(args["path"].clone()).map_err(invalid)?;
                computer.search_text(query, path.as_deref()).map_err(failed)
            }
            "run" => {
                permit(RunGeneratedCode)?;
                let argv: Vec<String> =
                    serde_json::from_value(args["args"].clone()).map_err(invalid)?;
                Ok(json!(computer.run_package(&argv).map_err(failed)?).to_string())
            }
            "run_tests" => {
                permit(RunTests)?;
                let target: Option<String> =
                    serde_json::from_value(args["target"].clone()).map_err(invalid)?;
                Ok(json!(computer.run_tests(target.as_deref()).map_err(failed)?).to_string())
            }
            "update_plan" => {
                permit(UpdatePlan)?;
                let next: Plan = serde_json::from_value(args.clone()).map_err(invalid)?;
                Ok(plan.insert(next).render_summary())
            }
            _ => Err(ToolError::CapabilityMissing(name.into())),
        }
    }
}
