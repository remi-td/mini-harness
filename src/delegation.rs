//! Real child sessions use independent models, journals and workspaces.
use crate::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::Control,
    model::Model,
    store::JsonlStore,
    tools::{Capability, ToolRegistry},
    types::{AcceptanceCriteria, Session},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

struct Child {
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<Value, String>>>,
    reserved: usize,
}

pub(crate) struct Children {
    children: HashMap<String, Child>,
    root: PathBuf,
    depth: usize,
    context: ContextConfig,
}

impl Children {
    pub fn new(root: PathBuf, depth: usize, context: &ContextConfig) -> Self {
        Self { children: HashMap::new(), root, depth, context: context.clone() }
    }

    pub fn has_pending(&self) -> bool {
        self.children.values().any(|child| child.worker.is_some())
    }

    pub fn dispatch(
        &mut self,
        control: &Control,
        session: &mut Session,
        model: &mut dyn Model,
        name: &str,
        args: &Value,
        caps: &HashSet<Capability>,
    ) -> Result<Value, String> {
        if !caps.contains(&Capability::LaunchHarness) {
            return Err("delegation denied".into());
        }
        if name == "spawn" || name == "launch_harness" {
            if args.get("morph").is_some() || args.get("generated_code").is_some() {
                return Err("children cannot request publication or execution".into());
            }
            if self.depth >= 3 || self.children.len() >= 4 {
                return Err("child limit reached".into());
            }
            let steps = args["max_steps"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("invalid child budget")?;
            if steps >= session.budget.max_steps.saturating_sub(session.budget.current_step) {
                return Err("insufficient remaining budget".into());
            }
            let task = args["subtask"].as_str().ok_or("missing subtask")?.to_owned();
            let path = args["path"].as_str().ok_or("missing artifact path")?.to_owned();
            let expected = args["expected"]
                .as_str()
                .filter(|text| !text.is_empty())
                .ok_or("missing expected artifact content")?
                .to_owned();
            let requested_caps: Option<HashSet<Capability>> = args
                .get("capabilities")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            if requested_caps.as_ref().is_some_and(|requested| !requested.is_subset(caps)) {
                return Err("child capability escalation denied".into());
            }
            let context = self.context.clone();
            let mut child_model = model.child(&task).map_err(|e| e.to_string())?;
            let id = format!("child-{}", self.children.len() + 1);
            let dir = self.root.join(&id);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let workspace = tempfile::tempdir().map_err(|e| e.to_string())?;
            let computer = LocalComputer::new(workspace.path()).map_err(|e| e.to_string())?;
            if let Some(inputs) = args.get("inputs") {
                if !caps.contains(&Capability::WriteFile) {
                    return Err("child input creation denied".into());
                }
                let inputs: HashMap<String, String> =
                    serde_json::from_value(inputs.clone()).map_err(|e| e.to_string())?;
                if inputs.len() > 16 {
                    return Err("too many child input files".into());
                }
                for (path, content) in inputs {
                    computer.write_file(&path, &content).map_err(|e| e.to_string())?;
                }
            }
            let mut store = JsonlStore::new(dir.join("events.jsonl")).map_err(|e| e.to_string())?;
            let mut child_session = Session::new(format!("{}/{}", session.id, id), task, steps)
                .with_acceptance(AcceptanceCriteria::FileContains { path: path.clone(), expected });
            child_session.deadline_ms = session.deadline_ms;
            child_session.resource_limits = session.resource_limits.clone();
            child_session.budget.max_tool_failures =
                session.budget.max_tool_failures.saturating_sub(session.budget.failure_count);
            let mut child_caps = requested_caps.unwrap_or_else(|| caps.clone());
            // The child workspace uses the trusted-local backend. Do not move
            // executable authority from a remote isolated worker into the host.
            child_caps.remove(&Capability::RunGeneratedCode);
            child_caps.remove(&Capability::RunTests);
            child_caps.remove(&Capability::Publish);
            child_caps.remove(&Capability::RunRetained);
            let child = control.child();
            let cancel = child.cancel.clone();
            session.budget.max_steps -= steps;
            let worker = std::thread::Builder::new()
                .spawn(move || {
                    // Keep the disposable workspace alive through execution and verification.
                    let _workspace = workspace;
                    let started = std::time::Instant::now();
                    let start_ms = crate::controller::now_ms();
                    let status = child.workspace(
                        &mut child_session,
                        child_model.as_mut(),
                        &ToolRegistry::new(),
                        &context,
                        &mut store,
                        &computer,
                        &child_caps,
                    );
                    let (artifact, artifact_error) = if child_session.verification == crate::types::Verification::Passed {
                        match computer.artifact(&path) {
                            Ok(content) => (Some(content), None),
                            Err(error) => (None, Some(error)),
                        }
                    } else {
                        (None, None)
                    };
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    let used = child_session.budget.current_step
                        + steps.saturating_sub(child_session.budget.max_steps);
                    Ok(json!({
                        "status":status,"verification":child_session.verification,"artifact":artifact,"artifact_error":artifact_error,"steps":used,
                        "start_ms":start_ms,"end_ms":start_ms+elapsed_ms,"elapsed_ms":elapsed_ms
                    }))
                })
                .map_err(|e| {
                    session.budget.max_steps += steps;
                    e.to_string()
                })?;
            self.children
                .insert(id.clone(), Child { cancel, worker: Some(worker), reserved: steps });
            return Ok(json!(id));
        }
        let id = args["id"].as_str().ok_or("missing child id")?;
        let child = self.children.get_mut(id).ok_or("unknown child")?;
        if name == "status" {
            let finished = child.worker.as_ref().is_none_or(|w| w.is_finished());
            return Ok(json!({"finished":finished,"reserved":child.reserved}));
        }
        if name == "cancel" {
            child.cancel.store(true, Ordering::Relaxed);
        }
        let worker = child.worker.take().ok_or("child already joined")?;
        // Descendants inspect their ancestor tokens directly. No polling
        // is needed while the parent waits for a join.
        let result = worker.join().map_err(|_| "child panicked")??;
        let used = result["steps"].as_u64().unwrap_or(child.reserved as u64) as usize;
        session.budget.max_steps += child.reserved.saturating_sub(used);
        if name == "join" && (result["verification"] != "Passed" || !result["artifact"].is_string())
        {
            return Err(result.to_string());
        }
        Ok(result)
    }

    /// Stop outstanding descendants and reconcile unused request reservations.
    /// A panicked or otherwise unobservable worker retains its reservation.
    pub fn finish(&mut self, session: &mut Session) -> Vec<Value> {
        for child in self.children.values() {
            if child.worker.is_some() {
                child.cancel.store(true, Ordering::Relaxed);
            }
        }
        let mut outcomes = Vec::new();
        for (id, child) in &mut self.children {
            if let Some(worker) = child.worker.take() {
                match worker.join() {
                    Ok(Ok(result)) => {
                        let used =
                            result["steps"].as_u64().unwrap_or(child.reserved as u64) as usize;
                        session.budget.max_steps += child.reserved.saturating_sub(used);
                        outcomes.push(json!({"id":id,"status":result["status"],"verification":result["verification"],"steps":used}));
                    }
                    Ok(Err(error)) => {
                        outcomes.push(json!({"id":id,"error":error,"reserved":child.reserved}))
                    }
                    Err(_) => outcomes
                        .push(json!({"id":id,"error":"child panicked","reserved":child.reserved})),
                }
            }
        }
        outcomes
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        for child in self.children.values() {
            child.cancel.store(true, Ordering::Relaxed);
        }
        for child in self.children.values_mut() {
            if let Some(worker) = child.worker.take() {
                match worker.join() {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => eprintln!("Child cleanup failed: {error}"),
                    Err(_) => eprintln!("Child panicked during cleanup"),
                }
            }
        }
    }
}
