//! # Store Module: Append-Only Event Sourcing and Deterministic Replay
//!
//! Production agent harnesses face severe reliability challenges:
//! - **Unexpected Crashes**: An OS process may be terminated by OOM killers, network timeouts,
//!   or system reboots mid-execution.
//! - **Mutable State Corruption**: Mutating in-memory session objects across loops risks subtle
//!   desynchronization between what the model saw and what was saved.
//! - **Auditability & Observability**: Post-mortems require knowing the exact prompt, raw model
//!   response, tool arguments, latency, and tool output for every single turn.
//!
//! ## The Event Sourcing Pattern:
//!
//! Rather than persisting mutable snapshots of `Session`, we record an append-only ledger of
//! immutable [`Event`] instances to disk using JSON Lines (`.jsonl`).
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────────┐
//! │                    CONTROLLER EVENT STREAM                  │
//! │   Task ──> ModelDecision ──> ToolResult ──> Status ...      │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                     append()   ▼   flush()
//! ┌─────────────────────────────────────────────────────────────┐
//! │                   JSONL APPEND-ONLY LOG                     │
//! │  {"id":1, "kind":"Task", "timestamp_ms":100, ...}           │
//! │  {"id":2, "kind":"ModelDecision", "timestamp_ms":420, ...}  │
//! │  {"id":3, "kind":"ToolResult", "timestamp_ms":480, ...}     │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                 replay_session() (Fold Function)
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                 RECONSTRUCTED SESSION STATE                 │
//! │   Session { turns: [...], budget: ..., status: ... }        │
//! └─────────────────────────────────────────────────────────────┘
//! ```
//!
//! Mathematically, the current state of a session at step $N$ is a deterministic fold over its events:
//!
//! $$\text{Session}_N = \mathrm{fold}(\text{InitialState}, \text{Events}_{1 \dots N})$$
//!
//! Each recorded event is flushed and synced. Replay reconstructs recorded state,
//! while a missing result identifies an unresolved effect requiring reconciliation.

use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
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

        let writer = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(StoreError::Io)?;

        writer.try_lock().map_err(|e| StoreError::CorruptLog(format!("Journal already locked or lock failed: {e}")))?;
        let events = Self::read_events(&path)?;
        if events.iter().enumerate().any(|(i,event)|event.id != i as u64 + 1) {
            return Err(StoreError::CorruptLog("Nonsequential event IDs".into()));
        }
        let next_id = events.len() as u64 + 1;
        Ok(Self { path, writer, next_id, failed:false })
    }

    /// Serializes an [`Event`] to JSON and appends it as a single line, followed by an immediate flush.
    pub fn append(&mut self, event: &Event) -> Result<(), StoreError> {
        if self.failed || event.id != self.next_id {
            return Err(StoreError::CorruptLog("Journal append disabled or unexpected event id".into()));
        }
        let mut line = serde_json::to_vec(event).map_err(StoreError::Serialization)?;
        line.push(b'\n');
        let result = self.writer.write_all(&line).and_then(|_|self.writer.flush()).and_then(|_|self.writer.sync_data());
        if let Err(error) = result {
            self.failed = true;
            return Err(StoreError::Io(error));
        }
        self.next_id += 1;
        Ok(())
    }

    /// Reads all events from a `.jsonl` file sequentially into memory.
    ///
    /// Ignores blank lines. Returns [`StoreError::CorruptLog`] with the line number
    /// if any line fails JSON deserialization.
    pub fn read_events(path: &Path) -> Result<Vec<Event>, StoreError> {
        if !path.exists() {
            return Ok(Vec::new());
        }

        let mut file = File::open(path).map_err(StoreError::Io)?;
        if file.metadata().map_err(StoreError::Io)?.len() > 0 {
            file.seek(SeekFrom::End(-1)).map_err(StoreError::Io)?;
            let mut last = [0];
            file.read_exact(&mut last).map_err(StoreError::Io)?;
            if last[0] != b'\n' { return Err(StoreError::CorruptLog("Unterminated final event".into())); }
            file.seek(SeekFrom::Start(0)).map_err(StoreError::Io)?;
        }
        let reader = BufReader::new(file);
        let mut events = Vec::new();

        for (idx, line) in reader.lines().enumerate() {
            let line = line.map_err(StoreError::Io)?;
            if line.trim().is_empty() {
                continue;
            }
            let event = serde_json::from_str::<Event>(&line).map_err(|e| {
                StoreError::CorruptLog(format!("Line {}: {e} (content: {line})", idx + 1))
            })?;
            events.push(event);
        }

        Ok(events)
    }

    /// Returns the filesystem path to the underlying log file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Reconstructs a canonical [`Session`] in-memory state from an immutable event stream.
///
/// ## Deterministic Replay:
/// This function is the pure `fold` reduction over the event history:
/// 1. Verifies the log begins with an initial [`EventKind::Task`].
/// 2. Iterates chronologically through every event:
///    - `ModelDecision`: Increments step counter and records proposed action.
///    - `ToolResult`: Pairs observation with the pending turn and tallies errors.
///    - `Status`: Sets final execution state (`Completed`, `Failed`, etc.).
///
/// If an agent crashes midway through execution, replay recovers recorded state and
/// marks incomplete requests or effects as failed.
pub fn replay_session(events: &[Event]) -> Result<Session, StoreError> {
    if events.is_empty() {
        return Err(StoreError::CorruptLog("Event log is empty".to_string()));
    }

    // Invariant: The first event in any valid trace must be the initial Task declaration
    let first_event = &events[0];
    if first_event.kind != EventKind::Task {
        return Err(StoreError::CorruptLog(
            "First event must be EventKind::Task".to_string(),
        ));
    }

    let task = first_event
        .payload
        .get("task")
        .and_then(|v| v.as_str())
        .ok_or_else(|| StoreError::CorruptLog("Task payload missing 'task' field".to_string()))?
        .to_string();

    let modern = first_event.payload.get("id").is_some();
    let id = first_event.payload["id"].as_str().unwrap_or("replayed-session");
    let mut session = Session::new(id, task, 10);
    if modern {
        session.budget = serde_json::from_value(first_event.payload["budget"].clone()).map_err(StoreError::Serialization)?;
        session.acceptance_criteria = serde_json::from_value(first_event.payload["acceptance"].clone()).map_err(StoreError::Serialization)?;
        session.plan = serde_json::from_value(first_event.payload["plan"].clone()).map_err(StoreError::Serialization)?;
        session.authority = first_event.payload.get("authority").filter(|v| !v.is_null()).cloned();
        session.context_steps = serde_json::from_value(first_event.payload["context_steps"].clone()).map_err(StoreError::Serialization)?;
        session.deadline_ms = first_event.payload["deadline_ms"].as_u64();
        session.model_id = first_event.payload["model_id"].as_str().map(str::to_owned);
    }
    session.events = events.to_vec();
    session.turns.clear();

    let mut current_turn: Option<Turn> = None;
    let mut model_pending = false;
    let mut unresolved_effect = false;

    for (index, event) in events.iter().enumerate() {
        if event.id != index as u64 + 1 {
            return Err(StoreError::CorruptLog("Nonsequential event IDs".into()));
        }
        match event.kind {
            EventKind::Task | EventKind::Usage => {}
            EventKind::ModelRequest => {
                if model_pending || current_turn.is_some() { return Err(StoreError::CorruptLog("Unresolved earlier request".into())); }
                session.budget = serde_json::from_value(event.payload["budget"].clone()).map_err(StoreError::Serialization)?;
                model_pending = true;
            }
            EventKind::ModelDecision => {
                if current_turn.is_some() {
                    return Err(StoreError::CorruptLog("Unresolved earlier decision".into()));
                }
                let decision: Decision = serde_json::from_value(event.payload.clone())
                    .map_err(StoreError::Serialization)?;

                if !model_pending { session.budget.increment_step(); }
                model_pending = false;
                let step = session.budget.current_step;

                let is_final = matches!(decision, Decision::Final { .. });
                let turn = Turn {
                    step,
                    decision,
                    observation: None,
                };
                if is_final {
                    session.turns.push(turn);
                    if !modern { session.status = RunStatus::Completed; }
                } else {
                    current_turn = Some(turn);
                }
            }
            EventKind::ToolResult => {
                unresolved_effect |= event.payload["unresolved"].as_bool().unwrap_or(false);
                let obs = event
                    .payload
                    .get("observation")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                let is_error = event
                    .payload
                    .get("is_error")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                if is_error {
                    session.budget.record_failure();
                }

                if let Some(budget) = event.payload.get("budget") {
                    session.budget = serde_json::from_value(budget.clone()).map_err(StoreError::Serialization)?;
                }
                if let Some(plan) = event.payload.get("plan") {
                    session.plan = serde_json::from_value(plan.clone()).map_err(StoreError::Serialization)?;
                }
                if let Some(steps) = event.payload.get("context_steps") {
                    session.context_steps = serde_json::from_value(steps.clone()).map_err(StoreError::Serialization)?;
                }
                // Attach observation to the pending turn and commit it to session turns
                if let Some(mut turn) = current_turn.take() {
                    if let Decision::ToolCall { call_id, .. } = &turn.decision {
                        if event.payload["call_id"].as_str() != Some(call_id) {
                            return Err(StoreError::CorruptLog("Mismatched call ID".into()));
                        }
                    }
                    turn.observation = Some(obs);
                    session.turns.push(turn);
                } else if modern {
                    return Err(StoreError::CorruptLog("Result without pending decision".into()));
                }
            }
            EventKind::Status => {
                if let Some(budget) = event.payload.get("budget") {
                    session.budget = serde_json::from_value(budget.clone()).map_err(StoreError::Serialization)?;
                }
                model_pending = false;
                if let Some(status_val) = event.payload.get("status") {
                    if let Ok(status) = serde_json::from_value::<RunStatus>(status_val.clone()) {
                        session.status = status;
                    }
                }
            }
            EventKind::ToolCall => {
                // If explicitly recorded as ToolCall event, ensure current_turn tracks it if not already tracked
            }
            EventKind::Final => {
                session.status = RunStatus::Completed;
            }
        }
    }

    // A decision with no recorded result may have changed the environment.
    if unresolved_effect || model_pending || current_turn.is_some() || (modern && session.status == RunStatus::Running && session.turns.iter().any(|t| matches!(&t.decision, Decision::Final{..}) || matches!(&t.decision, Decision::ToolCall{name,..} if name=="spawn" || name=="launch_harness"))) { session.status = RunStatus::Failed; }
    Ok(session)
}
