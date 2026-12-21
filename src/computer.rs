//! # Computer Module: Sandboxing, Path Safety, and Controlled Environment Effects
//!
//! In an agent harness, the model is an untrusted planner that emits text requests.
//! If those text requests are executed directly against the operating system (for example, via
//! `sh -c "$cmd"` or unrestricted filesystem APIs), catastrophic failure modes emerge:
//!
//! 1. **Path Escape / Directory Traversal**: `../../etc/passwd` or absolute paths reading or
//!    overwriting system files outside the workspace.
//! 2. **Arbitrary Command Injection**: Executing shell scripts containing destructive commands
//!    (`rm -rf /`), network calls exfiltrating secrets, or long-running background processes.
//! 3. **Context Window Blowout**: Commands that output megabytes of logs (like a verbose build
//!    or infinite loop) flood the prompt context, exhausting token budgets and inducing amnesia.
//! 4. **Destructive File Rewrites**: Rewriting entire source files from scratch frequently drops
//!    unrelated functions, introduces syntax bugs, or silently deletes critical code.
//!
//! The [`Computer`] abstraction provides a typed action boundary. The local adapter
//! is intended for trusted fixtures; OS isolation must be supplied independently.
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────────┐
//! │                       MODEL DECISION                        │
//! │             {"name": "write_file", "path": ...}             │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                 TOOL REGISTRY / DISPATCH                    │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                   COMPUTER TRAIT BOUNDARY                   │
//! │  - safe_resolve(): Path canonicalization & escape checks   │
//! │  - bound_output(): Max byte & line quotas (UTF-8 safe)      │
//! │  - edit_file(): Single-match unique substring substitution  │
//! │  - run_tests(): Allowlisted 'cargo test' runner only        │
//! └──────────────────────────────┬──────────────────────────────┘
//!                                │
//!                                ▼
//! ┌─────────────────────────────────────────────────────────────┐
//! │                 OPERATING SYSTEM / DISK                     │
//! │                (Restricted to Workspace)                    │
//! └─────────────────────────────────────────────────────────────┘
//! ```

use std::fs;
use std::io::Read;

const MAX_FILE_BYTES: usize = 1024 * 1024;

fn read_bounded_file(path: &Path) -> Result<String, ComputerError> {
    let mut bytes = Vec::new();
    fs::File::open(path).map_err(|e| ComputerError::Io(e.to_string()))?.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| ComputerError::Io(e.to_string()))?;
    if bytes.len() > MAX_FILE_BYTES { return Err(ComputerError::Io("file exceeds one MiB fixture limit".into())); }
    String::from_utf8(bytes).map_err(|e| ComputerError::Io(e.to_string()))
}

use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// Domain errors produced when interacting with the computer boundary.
///
/// Every error variant maps to an actionable failure mode that can be reported
/// back to the model during the loop, allowing self-correction without panicking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputerError {
    /// Attempted to access or mutate a path outside the workspace boundary.
    PathEscape(String),
    /// Target file or directory does not exist.
    FileNotFound(String),
    /// Model attempted to execute a command or argument disallowed by policy.
    CommandDisallowed(String),
    /// Low-level filesystem or process I/O failure.
    Io(String),
    /// The transport failed after an effect may have been executed.
    Unresolved(String),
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
            ComputerError::Unresolved(err) => write!(f,"unresolved_effect: {err}"),
        }
    }
}

impl std::error::Error for ComputerError {}

/// Bounded standard execution output from running a process in the sandbox.
///
/// Prevents large stdout/stderr streams from blowing out LLM token context limits.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommandOutput {
    /// OS process exit code (0 indicates success).
    pub exit_code: i32,
    /// Standard output, bounded to max byte/line limits.
    pub stdout: String,
    /// Standard error, bounded to max byte/line limits.
    pub stderr: String,
    /// Flag indicating whether either stream was truncated due to quota limits.
    pub truncated: bool,
}

/// The abstraction representing the target environment where the agent acts.
///
/// Decoupling the computer behind a trait allows:
/// 1. Mocking out filesystem and OS operations in unit tests without disk access.
/// 2. Implementing remote execution backends (Docker containers, SSH nodes, WebAssembly).
/// 3. Enforcing security invariants uniformly before touching disk.
pub trait Computer {
    /// List immediate entries in an assigned workspace directory.
    fn list_files(&self, _path: &str) -> Result<String, ComputerError> {
        Err(ComputerError::CommandDisallowed("list unsupported".into()))
    }
    /// Read the contents of a file within the workspace, optionally bounded by line ranges.
    fn read_file(
        &self,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> Result<String, ComputerError>;

    /// Recursively search text inside files within the workspace or a subpath.
    fn search_text(&self, query: &str, subpath: Option<&str>) -> Result<String, ComputerError>;

    /// Execute the project's test suite via an allowlisted test runner (`cargo test`).
    fn run_tests(&self, target: Option<&str>) -> Result<CommandOutput, ComputerError>;
    fn run_tests_controlled(&self, target: Option<&str>, _timeout: std::time::Duration, _cancel: &std::sync::atomic::AtomicBool) -> Result<CommandOutput, ComputerError> {
        self.run_tests(target)
    }
    fn run_package_controlled(&self, args: &[String], _timeout: std::time::Duration, _cancel: &std::sync::atomic::AtomicBool) -> Result<CommandOutput, ComputerError> {
        self.run_package(args)
    }
    fn trusted_local_execution(&self) -> bool { false }

    /// Create or overwrite a file within the workspace.
    fn write_file(&self, path: &str, content: &str) -> Result<(), ComputerError>;

    /// Perform a localized, surgical replacement of `target` with `replacement` in a file.
    ///
    /// Fails if `target` is not found, or appears more than once (ambiguous edit).
    fn edit_file(&self, path: &str, target: &str, replacement: &str) -> Result<String, ComputerError>;

    /// Run a generated Cargo package, when the backend explicitly supports it.
    fn run_package(&self, _args: &[String]) -> Result<CommandOutput, ComputerError> {
        Err(ComputerError::CommandDisallowed("generated code requires an authorized execution environment".into()))
    }
    /// Return the canonical root directory of the workspace.
    fn root(&self) -> &Path;
}

/// A local filesystem and subprocess implementation of [`Computer`].
///
/// Routes file operations through a canonical root. Cargo executes with the
/// process's OS authority; use this backend for trusted fixtures.
pub struct LocalComputer {
    root: PathBuf,
    max_output_bytes: usize,
    max_output_lines: usize,
}

impl LocalComputer {
    /// Transfer the exact bytes or reject the artifact. A display excerpt
    /// (which can lose trailing newlines) is never an integration artifact.
    pub(crate) fn artifact(&self,path:&str)->Result<String,String>{
        let file=self.safe_resolve(path).map_err(|e|e.to_string())?;
        let text=read_bounded_file(&file).map_err(|e|e.to_string())?;
        if self.bound_output(&text).1 {return Err("artifact too large".into());}
        Ok(text)
    }

    /// Create a new `LocalComputer` anchored at `root` with standard default quotas
    /// (4096 bytes, 100 lines max output per command).
    pub fn new(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        Self::with_limits(root, 4096, 100)
    }

    /// Create a new `LocalComputer` with custom output quota limits.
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

    /// Resolves and validates that a given path is strictly inside the workspace root.
    ///
    /// ## Defense In Depth:
    /// 1. **Component Inspection**: Explicitly rejects any path component matching `..` (ParentDir).
    /// 2. **Prefix Verification**: Rejects absolute paths that do not start with `root`.
    /// 3. **Canonicalization**: Resolves symlinks for existing files/directories and ensures the
    ///    canonical physical target resides inside `root`.
    /// 4. **New File Parent Verification**: If creating a new file, validates that its parent
    ///    directory exists and is inside `root`.
    pub fn safe_resolve(&self, relative: &str) -> Result<PathBuf, ComputerError> {
        let path = Path::new(relative);
        let mut checking = self.root.clone();
        let relative_path = if path.is_absolute() { path.strip_prefix(&self.root).unwrap_or(path) } else { path };
        for part in relative_path.components() {
            checking.push(part);
            if fs::symlink_metadata(&checking).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(ComputerError::PathEscape(relative.to_string()));
            }
        }

        // Reject absolute paths that don't belong to root, or paths containing ParentDir (..)
        if (path.is_absolute() && !path.starts_with(&self.root))
            || path.components().any(|c| c == Component::ParentDir)
        {
            return Err(ComputerError::PathEscape(relative.to_string()));
        }

        let full_path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };

        // If file exists, check its canonical path (resolves symlinks)
        if full_path.exists() {
            let canonical = full_path
                .canonicalize()
                .map_err(|e| ComputerError::Io(e.to_string()))?;
            if !canonical.starts_with(&self.root) {
                return Err(ComputerError::PathEscape(relative.to_string()));
            }
            Ok(canonical)
        } else {
            // For new files that don't exist yet, verify closest existing ancestor directory
            let mut ancestor = full_path.as_path();
            while let Some(parent) = ancestor.parent() {
                if parent.exists() {
                    let canonical_parent = parent
                        .canonicalize()
                        .map_err(|e| ComputerError::Io(e.to_string()))?;
                    if !canonical_parent.starts_with(&self.root) {
                        return Err(ComputerError::PathEscape(relative.to_string()));
                    }
                    break;
                }
                ancestor = parent;
            }
            Ok(full_path)
        }
    }

    /// Bound string to max lines and max bytes to prevent context window blowout.
    ///
    /// Respects UTF-8 character boundaries when truncating byte slices so we never
    /// produce invalid or corrupted multi-byte characters. Operates with zero heap
    /// vector allocations.
    fn bound_output(&self, text: &str) -> (String, bool) {
        let mut line_truncated = false;
        let mut end_line_byte = text.len();

        let mut newline_count = 0;
        for (byte_pos, ch) in text.char_indices() {
            if ch == '\n' {
                newline_count += 1;
                if newline_count == self.max_output_lines {
                    end_line_byte = byte_pos;
                    if byte_pos + 1 < text.len() {
                        line_truncated = true;
                    }
                    break;
                }
            }
        }

        let slice = &text[..end_line_byte];

        if slice.len() > self.max_output_bytes {
            let mut end = self.max_output_bytes;
            while end > 0 && !slice.is_char_boundary(end) {
                end -= 1;
            }
            (format!("{}... [TRUNCATED]", &slice[..end]), true)
        } else if line_truncated {
            (format!("{slice}\n... [TRUNCATED]"), true)
        } else {
            (slice.to_string(), false)
        }
    }
}

impl Computer for LocalComputer {
    fn list_files(&self, path: &str) -> Result<String, ComputerError> {
        let directory = self.safe_resolve(path)?;
        let entries = fs::read_dir(directory).map_err(|e| ComputerError::Io(e.to_string()))?;
        let names = entries.take(self.max_output_lines.saturating_add(1)).filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
        if names.is_empty() { return Ok("Directory is empty.".into()); }
        Ok(self.bound_output(&names.join("\n")).0)
    }
    /// Reads a file within the sandbox, supporting 1-indexed start and end line ranges.
    ///
    /// Line slicing allows the agent to inspect specific functions or diff regions
    /// without loading thousands of lines of code into its context window.
    fn read_file(
        &self,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> Result<String, ComputerError> {
        let resolved = self.safe_resolve(path)?;
        if !resolved.is_file() {
            return Err(ComputerError::FileNotFound(path.to_string()));
        }

        let content = read_bounded_file(&resolved)?;

        // Convert 1-indexed human line numbers to 0-indexed slice bounds without whole-file allocation
        let start = start_line.unwrap_or(1).saturating_sub(1);
        let count = end_line.unwrap_or(usize::MAX).saturating_sub(start);

        let selected = content.lines().skip(start).take(count).collect::<Vec<_>>().join("\n");
        let (bounded, _) = self.bound_output(&selected);
        Ok(bounded)
    }

    /// Recursively searches for a substring across files in the workspace.
    ///
    /// Formats results as `relative_path:line_number: content` matching standard grep output.
    /// Halts early once output line limits are reached to conserve resources.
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

        // Breadth-first traversal of directory tree with early termination on output limit
        'search: while let Some(current) = queue.pop() {
            if let Ok(entries) = fs::read_dir(current) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if entry.file_type().map_or(true, |kind| kind.is_symlink()) { continue; }
                    if path.is_dir() {
                        queue.push(path);
                    } else if path.is_file() {
                        if let Ok(content) = read_bounded_file(&path) {
                            for (line_idx, line) in content.lines().enumerate() {
                                if line.contains(query) {
                                    let rel = path
                                        .strip_prefix(&self.root)
                                        .unwrap_or(&path)
                                        .display();
                                    matches.push(format!("{rel}:{}: {line}", line_idx + 1));
                                    if matches.len() >= self.max_output_lines {
                                        break 'search;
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

    /// Executes the test runner in the workspace root.
    ///
    /// ## Sandboxing Invariant:
    /// Never invokes an arbitrary shell (`sh -c "$cmd"`).
    /// Instead, directly invokes `cargo test` and sanitizes the optional target filter
    /// to disallow shell operators (`;`, `&`, `|`, `-`).
    fn run_tests(&self, target: Option<&str>) -> Result<CommandOutput, ComputerError> {
        self.run_tests_controlled(target, std::time::Duration::from_secs(60), &std::sync::atomic::AtomicBool::new(false))
    }

    fn trusted_local_execution(&self) -> bool { true }

    fn run_tests_controlled(&self, target: Option<&str>, timeout: std::time::Duration, cancel: &std::sync::atomic::AtomicBool) -> Result<CommandOutput, ComputerError> {
        let mut cmd = Command::new("cargo");
        cmd.arg("test");
        cmd.current_dir(&self.root);

        if let Some(t) = target {
            // Sanitize target to ensure it is not an injected shell command or flag argument
            if t.starts_with('-') || t.contains([';', '&', '|', '`', '$', '\n', '\r', '>', '<', '\\']) {
                return Err(ComputerError::CommandDisallowed(format!(
                    "Disallowed test target: {t}"
                )));
            }
            cmd.arg(t);
        }

        let mut output = crate::process::execute(
            &mut cmd, self.max_output_bytes, timeout.min(std::time::Duration::from_secs(60)),
            cancel,
        ).map_err(|e| ComputerError::Io(e.to_string()))?;
        let (stdout, a) = self.bound_output(&output.stdout);
        let (stderr, b) = self.bound_output(&output.stderr);
        output.stdout = stdout;
        output.stderr = stderr;
        output.truncated |= a || b;
        Ok(output)
    }

    /// Writes raw content to a file, creating any required parent directories automatically.
    fn write_file(&self, path: &str, content: &str) -> Result<(), ComputerError> {
        if content.len() > MAX_FILE_BYTES { return Err(ComputerError::Io("write exceeds one MiB fixture limit".into())); }
        let resolved = self.safe_resolve(path)?;
        if let Some(parent) = resolved.parent() {
            fs::create_dir_all(parent).map_err(|e| ComputerError::Io(e.to_string()))?;
        }
        fs::write(resolved, content).map_err(|e| ComputerError::Io(e.to_string()))?;
        Ok(())
    }

    /// Performs surgical file editing by searching for a unique target string and replacing it.
    ///
    /// ## Why Surgical Editing?
    /// Full file rewrites in LLMs are notoriously error-prone: models frequently drop functions,
    /// truncate code with `// ... rest of code unchanged ...`, or fail on large files.
    ///
    /// ## Invariants:
    /// - **Existence**: The target substring must exist in the file.
    /// - **Uniqueness**: The target substring must appear exactly once. If it appears multiple times,
    ///   the edit is rejected as ambiguous, forcing the model to provide more context.
    fn edit_file(&self, path: &str, target: &str, replacement: &str) -> Result<String, ComputerError> {
        let resolved = self.safe_resolve(path)?;
        if !resolved.is_file() {
            return Err(ComputerError::FileNotFound(path.to_string()));
        }

        let content = read_bounded_file(&resolved)?;

        let mut match_iter = content.match_indices(target);
        if match_iter.next().is_none() {
            return Err(ComputerError::Io(format!(
                "Target string '{target}' not found in '{path}'"
            )));
        }
        if match_iter.next().is_some() {
            let total = 2 + match_iter.count();
            return Err(ComputerError::Io(format!(
                "Ambiguous edit: target string '{target}' appears {total} times in '{path}'. Must be unique."
            )));
        }

        let new_content = content.replacen(target, replacement, 1);
        if new_content.len() > MAX_FILE_BYTES { return Err(ComputerError::Io("edit exceeds one MiB fixture limit".into())); }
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

impl Computer for Box<dyn Computer> {
    fn trusted_local_execution(&self) -> bool { (**self).trusted_local_execution() }
    fn run_tests_controlled(&self, target:Option<&str>, timeout:std::time::Duration, cancel:&std::sync::atomic::AtomicBool) -> Result<CommandOutput,ComputerError> { (**self).run_tests_controlled(target,timeout,cancel) }
    fn run_package_controlled(&self, args:&[String], timeout:std::time::Duration, cancel:&std::sync::atomic::AtomicBool) -> Result<CommandOutput,ComputerError> { (**self).run_package_controlled(args,timeout,cancel) }
    fn list_files(&self,path:&str) -> Result<String,ComputerError> { (**self).list_files(path) }
    fn root(&self) -> &Path { (**self).root() }
    fn run_package(&self,args:&[String]) -> Result<CommandOutput,ComputerError> { (**self).run_package(args) }
    fn read_file(&self,p:&str,s:Option<usize>,e:Option<usize>) -> Result<String,ComputerError> { (**self).read_file(p,s,e) }
    fn search_text(&self,q:&str,p:Option<&str>) -> Result<String,ComputerError> { (**self).search_text(q,p) }
    fn run_tests(&self,t:Option<&str>) -> Result<CommandOutput,ComputerError> { (**self).run_tests(t) }
    fn write_file(&self,p:&str,c:&str) -> Result<(),ComputerError> { (**self).write_file(p,c) }
    fn edit_file(&self,p:&str,t:&str,r:&str) -> Result<String,ComputerError> { (**self).edit_file(p,t,r) }
}

/// Applies controller deadline and cancellation to executable effects while
/// preserving the backend's ordinary file operations.
pub(crate) struct ControlledComputer<'a,C> {
    pub inner: &'a C,
    pub timeout: std::time::Duration,
    pub cancel: &'a std::sync::atomic::AtomicBool,
}

impl<C: Computer> Computer for ControlledComputer<'_,C> {
    fn root(&self) -> &Path { self.inner.root() }
    fn list_files(&self,p:&str) -> Result<String,ComputerError> { self.inner.list_files(p) }
    fn read_file(&self,p:&str,s:Option<usize>,e:Option<usize>) -> Result<String,ComputerError> { self.inner.read_file(p,s,e) }
    fn search_text(&self,q:&str,p:Option<&str>) -> Result<String,ComputerError> { self.inner.search_text(q,p) }
    fn run_tests(&self,t:Option<&str>) -> Result<CommandOutput,ComputerError> { self.inner.run_tests_controlled(t,self.timeout,self.cancel) }
    fn run_package(&self,args:&[String]) -> Result<CommandOutput,ComputerError> { self.inner.run_package_controlled(args,self.timeout,self.cancel) }
    fn write_file(&self,p:&str,c:&str) -> Result<(),ComputerError> { self.inner.write_file(p,c) }
    fn edit_file(&self,p:&str,t:&str,r:&str) -> Result<String,ComputerError> { self.inner.edit_file(p,t,r) }
}
