//! Real child sessions use independent models, journals and workspaces.
use crate::{computer::{Computer, LocalComputer}, context::ContextConfig, controller::run_child, model::Model, store::JsonlStore, tools::{Capability, ToolRegistry}, types::{AcceptanceCriteria, RunStatus, Session}};
use std::{collections::{HashMap, HashSet}, path::PathBuf, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::JoinHandle};
use serde_json::Value;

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
        Self { children: HashMap::new(), root, depth }
    }

    pub fn dispatch(&mut self, session: &mut Session, model: &mut impl Model, name: &str, args: &Value, caps: &HashSet<Capability>) -> Result<String, String> {
        if !caps.contains(&Capability::LaunchHarness) { return Err("delegation denied".into()); }
        if name == "spawn" || name == "launch_harness" {
            if self.depth >= 3 || self.children.len() >= 4 { return Err("child limit reached".into()); }
            let steps = args["max_steps"].as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n > 0).ok_or("invalid child budget")?;
            if steps >= session.budget.max_steps.saturating_sub(session.budget.current_step) { return Err("insufficient remaining budget".into()); }
            let task = args["subtask"].as_str().ok_or("missing subtask")?.to_owned();
            let path = args["path"].as_str().ok_or("missing artifact path")?.to_owned();
            let expected = args["expected"].as_str().ok_or("missing expected artifact content")?.to_owned();
            let mut child_model = model.child(&task).map_err(|e| e.to_string())?;
            let id = format!("child-{}", self.children.len()+1);
            let dir = self.root.join(&id);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let computer = LocalComputer::new(dir.join("workspace")).map_err(|e| e.to_string())?;
            let mut store = JsonlStore::new(dir.join("events.jsonl")).map_err(|e| e.to_string())?;
            let mut child_session = Session::new(format!("{}/{}", session.id,id), task, steps).with_acceptance(AcceptanceCriteria::FileContains {path:path.clone(),expected});
            let child_caps = caps.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let token = cancel.clone();
            let depth = self.depth + 1;
            let worker = std::thread::spawn(move || {
                let started = std::time::Instant::now();
                let status = run_child(&mut child_session, &mut child_model, &ToolRegistry::new(), &ContextConfig::default(), &mut store, &computer, &child_caps, depth, &token);
                let artifact = if status == RunStatus::Completed { Some(computer.read_file(&path,None,None).map_err(|e| e.to_string())?) } else { None };
                Ok(serde_json::json!({"status":status,"artifact":artifact,"steps":child_session.budget.current_step,"elapsed_ms":started.elapsed().as_millis()}))
            });
            session.budget.max_steps -= steps;
            self.children.insert(id.clone(),Child { cancel, worker:Some(worker), reserved:steps });
            return Ok(id);
        }
        let id = args["id"].as_str().ok_or("missing child id")?;
        let child = self.children.get_mut(id).ok_or("unknown child")?;
        if name == "status" { return Ok(serde_json::json!({"finished":child.worker.as_ref().is_none_or(|w| w.is_finished()),"reserved":child.reserved}).to_string()); }
        if name == "cancel" { child.cancel.store(true,Ordering::Relaxed); }
        let result = child.worker.take().ok_or("child already joined")?.join().map_err(|_| "child panicked")??;
        // A reservation is conservatively charged in full, including descendant work.
        Ok(result.to_string())
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        for child in self.children.values() { child.cancel.store(true, Ordering::Relaxed); }
        for child in self.children.values_mut() {
            if let Some(worker) = child.worker.take() { let _ = worker.join(); }
        }
    }
}
