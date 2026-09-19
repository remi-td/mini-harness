use crate::types::{Decision, Event, EventKind, RunStatus, Session, Turn};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Serialization(serde_json::Error),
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

pub struct JsonlStore {
    path: PathBuf,
    writer: File,
}

impl JsonlStore {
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

    pub fn append(&mut self, event: &Event) -> Result<(), StoreError> {
        let line = serde_json::to_string(event).map_err(StoreError::Serialization)?;
        writeln!(self.writer, "{line}").map_err(StoreError::Io)?;
        self.writer.flush().map_err(StoreError::Io)?;
        Ok(())
    }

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

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Reconstructs canonical Session state from an append-only event stream.
pub fn replay_session(events: &[Event]) -> Result<Session, StoreError> {
    if events.is_empty() {
        return Err(StoreError::CorruptLog("Event log is empty".to_string()));
    }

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
