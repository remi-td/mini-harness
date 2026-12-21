//! Real child sessions use independent models, journals and workspaces.
use crate::{
    computer::{Computer, LocalComputer},
    context::ContextConfig,
    controller::run_child,
    model::Model,
    store::JsonlStore,
    tools::{Capability, ToolRegistry},
    types::{AcceptanceCriteria, RunStatus, Session},
};
use serde_json::Value;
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
}

impl Children {
    pub fn new(root: PathBuf, depth: usize) -> Self {
        Self {
            children: HashMap::new(),
            root,
            depth,
        }
    }

    pub fn has_pending(&self) -> bool {
        self.children.values().any(|child| child.worker.is_some())
    }

    pub fn dispatch(
        &mut self,
        cancellation: &AtomicBool,
        slots: &crate::controller::ModelSlots,
        session: &mut Session,
        model: &mut (impl Model + ?Sized),
        name: &str,
        args: &Value,
        caps: &HashSet<Capability>,
        trusted_local_execution: bool,
    ) -> Result<String, String> {
        if !caps.contains(&Capability::LaunchHarness) {
            return Err("delegation denied".into());
        }
        if name == "spawn" || name == "launch_harness" {
            if self.depth >= 3 || self.children.len() >= 4 {
                return Err("child limit reached".into());
            }
            let steps = args["max_steps"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("invalid child budget")?;
            if steps
                >= session
                    .budget
                    .max_steps
                    .saturating_sub(session.budget.current_step)
            {
                return Err("insufficient remaining budget".into());
            }
            let task = args["subtask"]
                .as_str()
                .ok_or("missing subtask")?
                .to_owned();
            let path = args["path"]
                .as_str()
                .ok_or("missing artifact path")?
                .to_owned();
            let expected = args["expected"]
                .as_str()
                .ok_or("missing expected artifact content")?
                .to_owned();
            let requested_caps: Option<HashSet<Capability>> = args
                .get("capabilities")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            if requested_caps
                .as_ref()
                .is_some_and(|requested| !requested.is_subset(caps))
            {
                return Err("child capability escalation denied".into());
            }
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
                    computer
                        .write_file(&path, &content)
                        .map_err(|e| e.to_string())?;
                }
            }
            let mut store = JsonlStore::new(dir.join("events.jsonl")).map_err(|e| e.to_string())?;
            let mut child_session = Session::new(format!("{}/{}", session.id, id), task, steps)
                .with_acceptance(AcceptanceCriteria::FileContains {
                    path: path.clone(),
                    expected,
                });
            child_session.deadline_ms = session.deadline_ms;
            child_session.budget.max_tool_failures = session
                .budget
                .max_tool_failures
                .saturating_sub(session.budget.failure_count);
            let mut child_caps = requested_caps.unwrap_or_else(|| caps.clone());
            // The child workspace uses the trusted-local backend. Do not move
            // executable authority from a remote isolated worker into the host.
            child_caps.remove(&Capability::RunGeneratedCode);
            if !trusted_local_execution {
                child_caps.remove(&Capability::RunTests);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let token = cancel.clone();
            let depth = self.depth + 1;
            let slots = slots.clone();
            let worker = std::thread::spawn(move || {
                // Keep the disposable workspace alive through execution and verification.
                let _workspace = workspace;
                let started = std::time::Instant::now();
                let start_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let status = run_child(
                    &mut child_session,
                    child_model.as_mut(),
                    &ToolRegistry::new(),
                    &ContextConfig::default(),
                    &mut store,
                    &computer,
                    &child_caps,
                    depth,
                    &token,
                    &slots,
                );
                let artifact = if status == RunStatus::Completed {
                    Some(
                        computer
                            .read_file(&path, None, None)
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                let elapsed_ms = started.elapsed().as_millis();
                let used = child_session.budget.current_step
                    + steps.saturating_sub(child_session.budget.max_steps);
                Ok(
                    serde_json::json!({"status":status,"artifact":artifact,"steps":used,"start_ms":start_ms,"end_ms":start_ms+elapsed_ms,"elapsed_ms":elapsed_ms}),
                )
            });
            session.budget.max_steps -= steps;
            self.children.insert(
                id.clone(),
                Child {
                    cancel,
                    worker: Some(worker),
                    reserved: steps,
                },
            );
            return Ok(id);
        }
        let id = args["id"].as_str().ok_or("missing child id")?;
        let child = self.children.get_mut(id).ok_or("unknown child")?;
        if name == "status" {
            return Ok(serde_json::json!({"finished":child.worker.as_ref().is_none_or(|w| w.is_finished()),"reserved":child.reserved}).to_string());
        }
        if name == "cancel" {
            child.cancel.store(true, Ordering::Relaxed);
        }
        let worker = child.worker.take().ok_or("child already joined")?;
        while !worker.is_finished() {
            if cancellation.load(Ordering::Relaxed) {
                child.cancel.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let result = worker.join().map_err(|_| "child panicked")??;
        let used = result["steps"].as_u64().unwrap_or(child.reserved as u64) as usize;
        session.budget.max_steps += child.reserved.saturating_sub(used);
        if name == "join" && result["status"] != "Completed" {
            return Err(result.to_string());
        }
        Ok(result.to_string())
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        for child in self.children.values() {
            child.cancel.store(true, Ordering::Relaxed);
        }
        for child in self.children.values_mut() {
            if let Some(worker) = child.worker.take() {
                let _ = worker.join();
            }
        }
    }
}
