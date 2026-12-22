//! One writer per journal. The controller syncs intent before dispatch.
//! Replay accepts a prefix ending between turns and never performs effects.
//! Earlier formats can be inspected with read_events, but lack the current
//! recovery contract and must be started as new, explicitly authorized tasks.
use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Domain errors occurring during log persistence, deserialization, or replay.
#[derive(Debug)]
pub enum StoreError {
    /// File system or I/O failure when creating or appending to the log file.
    Io(std::io::Error),
    /// JSON serialization or deserialization failure.
    Serialization(serde_json::Error),
    /// The event log is empty, out of order, or contains malformed lines.
    CorruptLog(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "IO error: {e}"),
            StoreError::Serialization(e) => write!(f, "JSON serialization error: {e}"),
            StoreError::CorruptLog(msg) => write!(f, "Corrupt log: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// An append-only persistence store writing newline-delimited JSON ([`Event`]) records.
///
/// Designed for low overhead and crash safety:
/// - Opens file with `append: true, create: true`.
/// - Flushes and syncs each append.
pub struct JsonlStore {
    path: PathBuf,
    writer: File,
    next_id: u64,
    failed: bool,
}

impl Drop for JsonlStore {
    fn drop(&mut self) {
        // Release immediately even if a concurrent subprocess temporarily inherited
        // the descriptor between fork and exec.
        let _ = self.writer.unlock();
    }
}

impl JsonlStore {
    /// Opens or creates a JSONL log file at the specified path.
    ///
    /// Automatically creates any missing parent directories.
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(StoreError::Io)?;
        }

        let writer =
            OpenOptions::new().create(true).append(true).open(&path).map_err(StoreError::Io)?;

        writer.try_lock().map_err(|e| {
            StoreError::CorruptLog(format!("Journal already locked or lock failed: {e}"))
        })?;
        let events = Self::read_events(&path)?;
        if events.iter().enumerate().any(|(i, event)| event.id != i as u64 + 1) {
            return Err(StoreError::CorruptLog("Nonsequential event IDs".into()));
        }
        let next_id = events.len() as u64 + 1;
        Ok(Self { path, writer, next_id, failed: false })
    }

    /// Serializes an [`Event`] to JSON and appends it as a single line, followed by an immediate flush.
    pub fn append(&mut self, event: &Event) -> Result<(), StoreError> {
        if self.failed || event.id != self.next_id {
            return Err(StoreError::CorruptLog(
                "Journal append disabled or unexpected event id".into(),
            ));
        }
        let mut line = serde_json::to_vec(event).map_err(StoreError::Serialization)?;
        line.push(b'\n');
        let result = self
            .writer
            .write_all(&line)
            .and_then(|_| self.writer.flush())
            .and_then(|_| self.writer.sync_data());
        if let Err(error) = result {
            self.failed = true;
            return Err(StoreError::Io(error));
        }
        self.next_id += 1;
        Ok(())
    }

    /// Reads all events from a `.jsonl` file sequentially into memory.
    ///
    /// An incomplete last line may represent an unknown effect.
    pub fn read_events(path: &Path) -> Result<Vec<Event>, StoreError> {
        let text = std::fs::read_to_string(path).map_err(StoreError::Io)?;
        if !text.is_empty() && !text.ends_with('\n') {
            return Err(corrupt("unterminated final event"));
        }
        text.lines()
            .map(|line| serde_json::from_str(line).map_err(StoreError::Serialization))
            .collect()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn corrupt(message: &str) -> StoreError {
    StoreError::CorruptLog(message.into())
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(error)
    }
}

/// Enforce request → proposal → intent → outcome. A final proposal is
/// itself the intent to check evidence, including any authorized test run.
pub fn replay_session(events: &[Event]) -> Result<Session, StoreError> {
    use EventKind::*;
    let first = events.first().ok_or_else(|| corrupt("empty journal"))?;
    if first.kind != Task || first.id != 1 || first.payload["version"] != 2 {
        return Err(corrupt("expected v2 task, older journals are inspection only"));
    }
    let mut s: Session = serde_json::from_value(first.payload.clone())?;
    if s.status != RunStatus::Running
        || !s.turns.is_empty()
        || !s.events.is_empty()
        || s.model_id.is_none()
        || s.deadline_ms.is_none()
        || s.authority.is_none()
    {
        return Err(corrupt("invalid initial session"));
    }
    let initial_limit = s.budget.max_steps;
    let mut last = Task;
    let mut pending = None;
    let mut unresolved = false;
    let mut delegated = false;
    for (i, event) in events.iter().enumerate().skip(1) {
        if event.kind == Verification
            && s.status != RunStatus::Running
            && last != Verification
            && event.id == i as u64 + 1
        {
            s.verification = serde_json::from_value(event.payload["outcome"].clone())?;
            s.resources = serde_json::from_value(event.payload["resources"].clone())?;
            if let Some(limit) = event.payload.get("max_steps") {
                let limit: usize = serde_json::from_value(limit.clone())?;
                if limit > initial_limit
                    || limit < s.budget.max_steps
                    || (!delegated && limit != initial_limit)
                {
                    return Err(corrupt("invalid terminal step refund"));
                }
                s.budget.max_steps = limit;
            }
            last = Verification;
            continue;
        }
        if event.id != i as u64 + 1
            || s.status != RunStatus::Running
            || (unresolved && event.kind != Status)
        {
            return Err(corrupt("nonsequential or post-terminal event"));
        }
        let p = &event.payload;
        let between = matches!(last, Task | ToolResult | Rejected | ModelError);
        match event.kind {
            ModelRequest if between && !s.budget.is_exhausted() => {
                s.budget.increment_step();
                if p["step"] != s.budget.current_step {
                    return Err(corrupt("bad request charge"));
                }
                if let Some(resources) = p.get("resources") {
                    s.resources = serde_json::from_value(resources.clone())?;
                }
            }
            Usage if last == ModelRequest => {
                if let Some(resources) = p.get("resources") {
                    s.resources = serde_json::from_value(resources.clone())?;
                } else {
                    let usage = serde_json::from_value(p.clone())?;
                    s.resources.record_legacy(&usage, &s.resource_limits);
                }
            }
            ModelDecision if last == Usage => {
                pending = Some(serde_json::from_value::<Decision>(p.clone())?);
            }
            ToolCall if last == ModelDecision => {
                let Some(Decision::ToolCall { call_id, name, .. }) = &pending else {
                    return Err(corrupt("intent without action"));
                };
                if p["call_id"] != *call_id {
                    return Err(corrupt("intent ID mismatch"));
                }
                delegated |= name == "spawn" || name == "launch_harness";
            }
            Final if last == ModelDecision => {
                let Some(decision @ Decision::Final { .. }) = pending.take() else {
                    return Err(corrupt("missing final proposal"));
                };
                if p != &serde_json::to_value(&decision)? {
                    return Err(corrupt("final mismatch"));
                }
                s.turns.push(Turn { step: s.budget.current_step, decision, observation: None });
                s.status = RunStatus::Completed;
                s.termination_reason = Some("final accepted".into());
            }
            ToolResult | Rejected | ModelError => {
                let step = s.budget.current_step;
                let decision = match (event.kind, last, pending.take()) {
                    (ToolResult, ToolCall, Some(d @ Decision::ToolCall { .. }))
                        if p["call_id"] == serde_json::to_value(&d)?["call_id"] =>
                    {
                        d
                    }
                    (Rejected, ModelDecision, Some(d @ Decision::Final { .. })) => d,
                    (ModelError, Usage | ModelRequest, None) => feedback(step),
                    _ => return Err(corrupt("outcome does not match pending decision")),
                };
                if last == ModelRequest {
                    s.resources.record_legacy(&crate::model::Usage::default(), &s.resource_limits);
                }
                let observation = serde_json::from_value::<String>(p["observation"].clone())?;
                unresolved = serde_json::from_value(p["unresolved"].clone())?;
                let failed: bool = serde_json::from_value(p["is_error"].clone())?;
                if !failed && event.kind != ToolResult {
                    return Err(corrupt("missing error charge"));
                }
                if failed {
                    s.budget.record_failure();
                }
                s.budget.max_steps = serde_json::from_value(p["max_steps"].clone())?;
                if s.budget.max_steps > initial_limit
                    || s.budget.max_steps < step
                    || (!delegated && s.budget.max_steps != initial_limit)
                {
                    return Err(corrupt("invalid step reservation"));
                }
                s.plan = serde_json::from_value(p["plan"].clone())?;
                s.context_steps = serde_json::from_value(p["context_steps"].clone())?;
                if let Some(summary) = p.get("context_summary") {
                    s.context_summary = serde_json::from_value(summary.clone())?;
                }
                s.turns.push(Turn { step, decision, observation: Some(observation) });
            }
            Status => {
                if let Some(resources) = p.get("resources") {
                    s.resources = serde_json::from_value(resources.clone())?;
                }
                s.status = serde_json::from_value(p["status"].clone())?;
                s.termination_reason = p["reason"].as_str().map(str::to_owned);
                if !matches!(s.status, RunStatus::Failed | RunStatus::BudgetExhausted) {
                    return Err(corrupt("only a verified final can complete"));
                }
            }
            _ => return Err(corrupt("invalid event order")),
        }
        last = event.kind;
    }
    if s.status == RunStatus::Running
        && (delegated || unresolved || !matches!(last, Task | ToolResult | Rejected | ModelError))
    {
        s.status = RunStatus::Failed;
        s.termination_reason = Some("interrupted or unresolved operation".into());
    }
    s.events = events.to_vec();
    Ok(s)
}

// A display turn for the next request. No fictitious action enters the journal.
pub(crate) fn feedback(step: usize) -> Decision {
    Decision::tool_call(format!("error-{step}"), "model_error", serde_json::json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{context::ContextConfig, controller::run_with_store, model::FakeModel};

    #[test]
    fn failed_sync_path_disables_writer_before_any_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events");
        let mut store = JsonlStore::new(&path).unwrap();
        // Substitute a read-only handle so a real write fails on every OS.
        store.writer = File::open(&path).unwrap();
        let mut session = Session::new("fail", "No effect", 2);
        let mut script = FakeModel::from_decisions(vec![Decision::tool_call(
            "c",
            "write",
            serde_json::json!({}),
        )]);
        let status = run_with_store(
            &mut session,
            &mut script,
            &[],
            &ContextConfig::default(),
            &mut store,
            |_, _| panic!(),
        );
        assert_eq!(status, RunStatus::Failed);
        assert!(store.failed);
        assert_eq!(session.budget.current_step, 0);
        assert!(session.events.is_empty());
    }
}
