//! SSH transport for a pre-provisioned worker. The remote administrator supplies
//! the OS isolation and assigns MINI_HARNESS_WORKSPACE to the worker.
use crate::{
    computer::{CommandOutput, Computer, ComputerError, LocalComputer},
    process::execute_with_input,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::Path,
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

pub struct SshComputer {
    host: String,
}

impl SshComputer {
    pub fn new(host: String) -> Result<Self, ComputerError> {
        if host.is_empty()
            || host.starts_with('-')
            || !host.bytes().all(|c| c.is_ascii_alphanumeric() || b"@.-_:".contains(&c))
        {
            return Err(ComputerError::CommandDisallowed("invalid SSH host".into()));
        }
        Ok(Self { host })
    }

    pub(crate) fn validate_candidate(
        &self,
        path: &str,
        request: &crate::limbs::CargoRequest,
        expected: &[(&str, &str)],
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Value, ComputerError> {
        self.call_controlled(
            json!({"op":"validate_limb","path":path,"request":request,"expected":expected}),
            timeout,
            cancel,
        )
    }

    pub(crate) fn run_revision(
        &self,
        revision: &str,
        files: &crate::limbs::Snapshot,
        request: &crate::limbs::CargoRequest,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Value, ComputerError> {
        self.call_controlled(
            json!({"op":"run_limb","revision":revision,"files":files,"request":request}),
            timeout,
            cancel,
        )
    }

    pub(crate) fn cargo(
        &self,
        path: &str,
        operation: &str,
        request: &crate::limbs::CargoRequest,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Value, ComputerError> {
        self.call_controlled(
            json!({"op":"cargo","path":path,"operation":operation,"request":request}),
            timeout,
            cancel,
        )
    }

    pub(crate) fn checkout(
        &self,
        path: &str,
        files: &crate::limbs::Snapshot,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<(), ComputerError> {
        self.call_controlled(json!({"op":"checkout","path":path,"files":files}), timeout, cancel)
    }

    fn call<T: serde::de::DeserializeOwned>(&self, request: Value) -> Result<T, ComputerError> {
        self.call_controlled(request, Duration::from_secs(75), &AtomicBool::new(false))
    }

    fn call_controlled<T: serde::de::DeserializeOwned>(
        &self,
        mut request: Value,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<T, ComputerError> {
        request["timeout_ms"] = json!(timeout.min(Duration::from_secs(60)).as_millis());
        let bytes = serde_json::to_vec(&request).map_err(|e| ComputerError::Io(e.to_string()))?;
        let mut ssh = Command::new("ssh");
        if let Some(config) = std::env::var_os("MINI_HARNESS_SSH_CONFIG") {
            ssh.arg("-F").arg(config);
        }
        let output = execute_with_input(
            ssh.args([
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=10",
                "-o",
                "ForwardAgent=no",
                "-o",
                "ClearAllForwardings=yes",
                &self.host,
                "mini-harness worker",
            ]),
            8 * 1024 * 1024,
            timeout.min(Duration::from_secs(75)),
            cancel,
            Some(&bytes),
        )
        .map_err(|e| ComputerError::Unresolved(e.to_string()))?;
        if output.exit_code != 0 || output.truncated {
            return Err(ComputerError::Unresolved(output.stderr));
        }
        let answer: Result<T, String> = serde_json::from_str(&output.stdout)
            .map_err(|e| ComputerError::Unresolved(e.to_string()))?;
        answer.map_err(ComputerError::Io)
    }
}
impl Computer for SshComputer {
    fn list_files(&self, path: &str) -> Result<String, ComputerError> {
        self.call(json!({"op":"list","path":path}))
    }
    fn list_files_controlled(
        &self,
        path: &str,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, ComputerError> {
        self.call_controlled(json!({"op":"list","path":path}), timeout, cancel)
    }
    fn read_file_controlled(
        &self,
        path: &str,
        start: Option<usize>,
        end: Option<usize>,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, ComputerError> {
        self.call_controlled(
            json!({"op":"read","path":path,"start":start,"end":end}),
            timeout,
            cancel,
        )
    }
    fn search_text_controlled(
        &self,
        query: &str,
        path: Option<&str>,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, ComputerError> {
        self.call_controlled(json!({"op":"search","query":query,"path":path}), timeout, cancel)
    }
    fn write_file_controlled(
        &self,
        path: &str,
        content: &str,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<(), ComputerError> {
        self.call_controlled(json!({"op":"write","path":path,"content":content}), timeout, cancel)
    }
    fn edit_file_controlled(
        &self,
        path: &str,
        target: &str,
        replacement: &str,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, ComputerError> {
        self.call_controlled(
            json!({"op":"edit","path":path,"target":target,"replacement":replacement}),
            timeout,
            cancel,
        )
    }
    fn run_package(&self, args: &[String]) -> Result<CommandOutput, ComputerError> {
        self.call(json!({"op":"run","args":args}))
    }
    fn run_package_controlled(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<CommandOutput, ComputerError> {
        self.call_controlled(json!({"op":"run","args":args}), timeout, cancel)
    }
    fn run_tests_controlled(
        &self,
        target: Option<&str>,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<CommandOutput, ComputerError> {
        self.call_controlled(json!({"op":"test","target":target}), timeout, cancel)
    }
    fn root(&self) -> &Path {
        Path::new(&self.host)
    }
    fn read_file(
        &self,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> Result<String, ComputerError> {
        self.call(json!({"op":"read","path":path,"start":start_line,"end":end_line}))
    }
    fn write_file(&self, path: &str, content: &str) -> Result<(), ComputerError> {
        self.call(json!({"op":"write","path":path,"content":content}))
    }
    fn search_text(&self, query: &str, subpath: Option<&str>) -> Result<String, ComputerError> {
        self.call(json!({"op":"search","query":query,"path":subpath}))
    }
    fn edit_file(
        &self,
        path: &str,
        target: &str,
        replacement: &str,
    ) -> Result<String, ComputerError> {
        self.call(json!({"op":"edit","path":path,"target":target,"replacement":replacement}))
    }
    fn run_tests(&self, target: Option<&str>) -> Result<CommandOutput, ComputerError> {
        self.call(json!({"op":"test","target":target}))
    }
}

/// Fixed remote command; all model-provided argument bytes travel over stdin.
pub fn worker() -> Result<(), String> {
    let root = std::env::var("MINI_HARNESS_WORKSPACE")
        .map_err(|_| "worker requires an assigned workspace")?;
    let computer = LocalComputer::new(root).map_err(|e| e.to_string())?;
    let mut input = Vec::new();
    std::io::stdin()
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut input)
        .map_err(|e| e.to_string())?;
    if input.len() > 8 * 1024 * 1024 {
        return Err("request too large".into());
    }
    let request: Value = serde_json::from_slice(&input).map_err(|e| e.to_string())?;
    let timeout =
        Duration::from_millis(request["timeout_ms"].as_u64().unwrap_or(60_000).min(60_000));
    let arg = |key: &str| request[key].as_str().ok_or_else(|| format!("missing {key}"));
    let result: Result<Value, String> = (|| {
        let encode =
            |r: Result<String, ComputerError>| r.map(|s| json!(s)).map_err(|e| e.to_string());
        let op = arg("op")?;
        if matches!(op, "run" | "test" | "validate_limb" | "run_limb" | "cargo")
            && std::env::var("MINI_HARNESS_RUN_GENERATED").as_deref() != Ok("1")
        {
            return Err("worker package execution permission denied".into());
        }
        match op {
            "list" => encode(computer.list_files(arg("path")?)),
            "read" => encode(computer.read_file(
                arg("path")?,
                request["start"].as_u64().map(|n| n as usize),
                request["end"].as_u64().map(|n| n as usize),
            )),
            "write" => computer
                .write_file(arg("path")?, arg("content")?)
                .map(|_| Value::Null)
                .map_err(|e| e.to_string()),
            "search" => encode(computer.search_text(arg("query")?, request["path"].as_str())),
            "edit" => encode(computer.edit_file(arg("path")?, arg("target")?, arg("replacement")?)),
            "validate_limb" => {
                let expected: Vec<(String, String)> =
                    serde_json::from_value(request["expected"].clone())
                        .map_err(|e| e.to_string())?;
                let selection = serde_json::from_value(request["request"].clone())
                    .map_err(|e| e.to_string())?;
                crate::limbs::validate_remote(
                    computer.root(),
                    arg("path")?,
                    &selection,
                    &expected,
                    timeout,
                )
            }
            "run_limb" => {
                let files =
                    serde_json::from_value(request["files"].clone()).map_err(|e| e.to_string())?;
                let selection = serde_json::from_value(request["request"].clone())
                    .map_err(|e| e.to_string())?;
                crate::limbs::execute_revision(
                    computer.root(),
                    &files,
                    arg("revision")?,
                    &selection,
                    timeout,
                    &AtomicBool::new(false),
                )
            }
            "cargo" => {
                let root = computer.safe_resolve(arg("path")?).map_err(|e| e.to_string())?;
                let selection = serde_json::from_value(request["request"].clone())
                    .map_err(|e| e.to_string())?;
                crate::limbs::execute_package(
                    &root,
                    computer.root(),
                    None,
                    &selection,
                    arg("operation")?,
                    timeout,
                    &AtomicBool::new(false),
                )
            }
            "checkout" => {
                let root = computer.safe_resolve(arg("path")?).map_err(|e| e.to_string())?;
                let files =
                    serde_json::from_value(request["files"].clone()).map_err(|e| e.to_string())?;
                crate::limbs::checkout_files(&root, &files)?;
                Ok(Value::Null)
            }
            "run" => {
                let arguments: Vec<String> =
                    serde_json::from_value(request["args"].clone()).map_err(|e| e.to_string())?;
                let output = crate::process::execute(
                    Command::new("cargo")
                        .current_dir(computer.root())
                        .args(["run", "--locked", "--offline", "--"])
                        .args(arguments),
                    4096,
                    timeout,
                    &AtomicBool::new(false),
                )
                .map_err(|e| e.to_string())?;
                Ok(json!(output))
            }
            "test" => computer
                .run_tests_controlled(request["target"].as_str(), timeout, &AtomicBool::new(false))
                .map(|r| json!(r))
                .map_err(|e| e.to_string()),
            _ => Err("unsupported operation".into()),
        }
    })();
    let bytes = serde_json::to_vec(&result).map_err(|e| e.to_string())?;
    std::io::stdout().write_all(&bytes).map_err(|e| e.to_string())
}
