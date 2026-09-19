use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputerError {
    PathEscape(String),
    FileNotFound(String),
    CommandDisallowed(String),
    Io(String),
}

impl std::fmt::Display for ComputerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ComputerError::PathEscape(path) => {
                write!(f, "Access denied: path '{path}' escapes workspace boundary")
            }
            ComputerError::FileNotFound(path) => write!(f, "File not found: '{path}'"),
            ComputerError::CommandDisallowed(cmd) => {
                write!(f, "Policy denied: command '{cmd}' is not in allowlist")
            }
            ComputerError::Io(err) => write!(f, "IO error: {err}"),
        }
    }
}

impl std::error::Error for ComputerError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

pub trait Computer {
    fn read_file(
        &self,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> Result<String, ComputerError>;

    fn search_text(&self, query: &str, subpath: Option<&str>) -> Result<String, ComputerError>;

    fn run_tests(&self, target: Option<&str>) -> Result<CommandOutput, ComputerError>;

    fn write_file(&self, path: &str, content: &str) -> Result<(), ComputerError>;

    fn edit_file(&self, path: &str, target: &str, replacement: &str) -> Result<String, ComputerError>;

    fn root(&self) -> &Path;
}

pub struct LocalComputer {
    root: PathBuf,
    max_output_bytes: usize,
    max_output_lines: usize,
}

impl LocalComputer {
    pub fn new(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let canonical_root = root.canonicalize()?;
        Ok(Self {
            root: canonical_root,
            max_output_bytes: 4096,
            max_output_lines: 100,
        })
    }

    pub fn with_limits(root: impl Into<PathBuf>, max_bytes: usize, max_lines: usize) -> std::io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let canonical_root = root.canonicalize()?;
        Ok(Self {
            root: canonical_root,
            max_output_bytes: max_bytes,
            max_output_lines: max_lines,
        })
    }

    /// Resolves and validates that the path is strictly inside the workspace root.
    /// Traversal attacks like `../../etc/passwd` or `/etc/passwd` are rejected.
    pub fn safe_resolve(&self, relative: &str) -> Result<PathBuf, ComputerError> {
        let path = Path::new(relative);

        // Reject absolute paths that don't belong to root
        if path.is_absolute() && !path.starts_with(&self.root) {
            return Err(ComputerError::PathEscape(relative.to_string()));
        }

        // Check for parent directory components (..)
        for component in path.components() {
            if component == Component::ParentDir {
                return Err(ComputerError::PathEscape(relative.to_string()));
            }
        }

        let full_path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };

        // If file exists, check its canonical path
        if full_path.exists() {
            let canonical = full_path
                .canonicalize()
                .map_err(|e| ComputerError::Io(e.to_string()))?;
            if !canonical.starts_with(&self.root) {
                return Err(ComputerError::PathEscape(relative.to_string()));
            }
            Ok(canonical)
        } else {
            // For new files, verify parent directory
            if let Some(parent) = full_path.parent() {
                if parent.exists() {
                    let canonical_parent = parent
                        .canonicalize()
                        .map_err(|e| ComputerError::Io(e.to_string()))?;
                    if !canonical_parent.starts_with(&self.root) {
                        return Err(ComputerError::PathEscape(relative.to_string()));
                    }
                }
            }
            Ok(full_path)
        }
    }

    /// Bound string to max lines and max bytes to prevent context window blowout.
    fn bound_output(&self, text: &str) -> (String, bool) {
        let mut truncated = false;
        let lines: Vec<&str> = text.lines().collect();

        let bounded_lines = if lines.len() > self.max_output_lines {
            truncated = true;
            &lines[..self.max_output_lines]
        } else {
            &lines[..]
        };

        let joined = bounded_lines.join("\n");
        if joined.len() > self.max_output_bytes {
            let mut end = self.max_output_bytes;
            while end > 0 && !joined.is_char_boundary(end) {
                end -= 1;
            }
            (format!("{}... [TRUNCATED]", &joined[..end]), true)
        } else if truncated {
            (format!("{joined}\n... [TRUNCATED]"), true)
        } else {
            (joined, false)
        }
    }
}

impl Computer for LocalComputer {
    fn read_file(
        &self,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> Result<String, ComputerError> {
        let resolved = self.safe_resolve(path)?;
        if !resolved.exists() || !resolved.is_file() {
            return Err(ComputerError::FileNotFound(path.to_string()));
        }

        let content = fs::read_to_string(&resolved).map_err(|e| ComputerError::Io(e.to_string()))?;
        let lines: Vec<&str> = content.lines().collect();

        let start = start_line.unwrap_or(1).saturating_sub(1);
        let end = end_line.unwrap_or(lines.len()).min(lines.len());

        if start >= lines.len() {
            return Ok(String::new());
        }

        let selected = lines[start..end].join("\n");
        let (bounded, _) = self.bound_output(&selected);
        Ok(bounded)
    }

    fn search_text(&self, query: &str, subpath: Option<&str>) -> Result<String, ComputerError> {
        let search_dir = match subpath {
            Some(p) => self.safe_resolve(p)?,
            None => self.root.clone(),
        };

        if !search_dir.exists() {
            return Err(ComputerError::FileNotFound(
                subpath.unwrap_or(".").to_string(),
            ));
        }

        let mut matches = Vec::new();
        let mut queue = vec![search_dir];

        while let Some(current) = queue.pop() {
            if let Ok(entries) = fs::read_dir(current) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        queue.push(path);
                    } else if path.is_file() {
                        if let Ok(content) = fs::read_to_string(&path) {
                            for (line_idx, line) in content.lines().enumerate() {
                                if line.contains(query) {
                                    let rel = path
                                        .strip_prefix(&self.root)
                                        .unwrap_or(&path)
                                        .display()
                                        .to_string();
                                    matches.push(format!("{rel}:{}: {line}", line_idx + 1));
                                    if matches.len() >= self.max_output_lines {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if matches.is_empty() {
            Ok(format!("No matches found for query: '{query}'"))
        } else {
            let (bounded, _) = self.bound_output(&matches.join("\n"));
            Ok(bounded)
        }
    }

    fn run_tests(&self, target: Option<&str>) -> Result<CommandOutput, ComputerError> {
        // Enforce deterministic allowlisted test execution - never an arbitrary shell command!
        let mut cmd = Command::new("cargo");
        cmd.arg("test");
        cmd.current_dir(&self.root);

        if let Some(t) = target {
            // Sanitize target to ensure it is not an injected shell argument
            if t.contains(';') || t.contains('&') || t.contains('|') || t.starts_with('-') {
                return Err(ComputerError::CommandDisallowed(format!(
                    "Disallowed test target: {t}"
                )));
            }
            cmd.arg(t);
        }

        let output = cmd.output().map_err(|e| ComputerError::Io(e.to_string()))?;

        let stdout_raw = String::from_utf8_lossy(&output.stdout);
        let stderr_raw = String::from_utf8_lossy(&output.stderr);

        let (stdout_bounded, trunc1) = self.bound_output(&stdout_raw);
        let (stderr_bounded, trunc2) = self.bound_output(&stderr_raw);

        Ok(CommandOutput {
            exit_code: output.status.code().unwrap_or(-1),
            stdout: stdout_bounded,
            stderr: stderr_bounded,
            truncated: trunc1 || trunc2,
        })
    }

    fn write_file(&self, path: &str, content: &str) -> Result<(), ComputerError> {
        let resolved = self.safe_resolve(path)?;
        if let Some(parent) = resolved.parent() {
            fs::create_dir_all(parent).map_err(|e| ComputerError::Io(e.to_string()))?;
        }
        fs::write(resolved, content).map_err(|e| ComputerError::Io(e.to_string()))?;
        Ok(())
    }

    fn edit_file(&self, path: &str, target: &str, replacement: &str) -> Result<String, ComputerError> {
        let resolved = self.safe_resolve(path)?;
        if !resolved.exists() || !resolved.is_file() {
            return Err(ComputerError::FileNotFound(path.to_string()));
        }

        let content = fs::read_to_string(&resolved).map_err(|e| ComputerError::Io(e.to_string()))?;

        let matches: Vec<_> = content.match_indices(target).collect();
        if matches.is_empty() {
            return Err(ComputerError::Io(format!(
                "Target string '{target}' not found in '{path}'"
            )));
        }
        if matches.len() > 1 {
            return Err(ComputerError::Io(format!(
                "Ambiguous edit: target string '{target}' appears {} times in '{path}'. Must be unique.",
                matches.len()
            )));
        }

        let new_content = content.replacen(target, replacement, 1);
        fs::write(&resolved, new_content).map_err(|e| ComputerError::Io(e.to_string()))?;

        Ok(format!(
            "Successfully edited '{path}':\n- {}\n+ {}",
            target.trim(),
            replacement.trim()
        ))
    }

    fn root(&self) -> &Path {
        &self.root
    }
}
