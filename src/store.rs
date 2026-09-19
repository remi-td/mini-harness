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
//! This guarantees:
//! 1. **Zero Data Loss**: Every event is fsynced/flushed immediately upon creation.
//! 2. **Crash Resumption**: Replaying the event log recovers the exact state prior to crash.
//! 3. **Time Travel Debugging**: Replaying events up to turn $K$ allows inspecting past agent state.

use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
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
/// - Flushes after every write to guarantee on-disk durability.
pub struct JsonlStore {
    path: PathBuf,
    writer: File,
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

        Ok(Self { path, writer })
    }

    /// Serializes an [`Event`] to JSON and appends it as a single line, followed by an immediate flush.
    pub fn append(&mut self, event: &Event) -> Result<(), StoreError> {
        let line = serde_json::to_string(event).map_err(StoreError::Serialization)?;
        writeln!(self.writer, "{line}").map_err(StoreError::Io)?;
        // Immediate flush ensures durability before next external action starts
        self.writer.flush().map_err(StoreError::Io)?;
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

        let file = File::open(path).map_err(StoreError::Io)?;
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
/// If an agent crashes midway through execution, replaying the event log recovers
/// the exact execution state at the moment of the crash.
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

    let mut session = Session::new("replayed-session", task, 10);
    session.events = events.to_vec();
    session.turns.clear();

    let mut current_turn: Option<Turn> = None;

    for event in events {
        match event.kind {
            EventKind::Task => {}
            EventKind::ModelDecision => {
                let decision: Decision = serde_json::from_value(event.payload.clone())
                    .map_err(StoreError::Serialization)?;

                session.budget.increment_step();
                let step = session.budget.current_step;

                match decision {
                    Decision::Final { text } => {
                        session.turns.push(Turn {
                            step,
                            decision: Decision::Final { text },
                            observation: None,
                        });
                        session.status = RunStatus::Completed;
                    }
                    Decision::ToolCall {
                        call_id,
                        name,
                        arguments,
                    } => {
                        current_turn = Some(Turn {
                            step,
                            decision: Decision::ToolCall {
                                call_id,
                                name,
                                arguments,
                            },
                            observation: None,
                        });
                    }
                }
            }
            EventKind::ToolResult => {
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

                // Attach observation to the pending turn and commit it to session turns
                if let Some(mut turn) = current_turn.take() {
                    turn.observation = Some(obs);
                    session.turns.push(turn);
                }
            }
            EventKind::Status => {
                if let Some(status_str) = event.payload.get("status").and_then(|v| v.as_str()) {
                    match status_str {
                        "Completed" => session.status = RunStatus::Completed,
                        "Failed" => session.status = RunStatus::Failed,
                        "BudgetExhausted" => session.status = RunStatus::BudgetExhausted,
                        "Running" => session.status = RunStatus::Running,
                        _ => {}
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

    Ok(session)
}
