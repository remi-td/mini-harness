//! Cargo execution and controller-owned Git retention of ordinary source trees.
use crate::{
    computer::{Computer, LocalComputer},
    process::execute,
    ssh::SshComputer,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub use crate::limb_example::{
    demo, demo_at, develop_remote, reuse, reuse_on_computer, reuse_with_scratch,
};

const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;
/// Internal transport of regular Git tree entries, including executable mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SourceFile {
    bytes: Vec<u8>,
    executable: bool,
}
pub(crate) type Snapshot = BTreeMap<String, SourceFile>;

fn git_output(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "-c",
            "user.name=Mini-Harness",
            "-c",
            "user.email=harness@example.invalid",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(output.stdout)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8(git_output(root, args)?).map_err(|e| e.to_string())?.trim().to_owned())
}

fn io_error(e: std::io::Error) -> String {
    e.to_string()
}

fn relative(path: &str) -> Result<&Path, String> {
    let p = Path::new(path);
    if p.as_os_str().is_empty()
        || p.components().any(|c| match c {
            Component::Normal(name) => {
                name.to_str().is_none_or(|name| name.eq_ignore_ascii_case(".git"))
            }
            Component::CurDir => false,
            _ => true,
        })
    {
        return Err(format!("invalid source path {path}"));
    }
    Ok(p)
}

// Source trees include ordinary data, tests and documentation, excluding Git
// internals and Cargo's conventional build directory. Never follow symlinks.
fn snapshot(root: &Path) -> Result<Snapshot, String> {
    fn walk(root: &Path, dir: &Path, files: &mut Snapshot, size: &mut usize) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let path = entry.path();
            let kind = entry.file_type().map_err(io_error)?;
            if entry.file_name() == ".git" || (kind.is_dir() && path.join("CACHEDIR.TAG").is_file())
            {
                continue;
            }
            if kind.is_dir() {
                walk(root, &path, files, size)?;
            } else if kind.is_file() {
                let name = path
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_str()
                    .ok_or("non-UTF-8 source path")?
                    .to_owned();
                relative(&name)?;
                let metadata = entry.metadata().map_err(io_error)?;
                let len = metadata.len();
                if len > MAX_SNAPSHOT_BYTES as u64
                    || *size + len as usize > MAX_SNAPSHOT_BYTES
                    || files.len() >= 4096
                {
                    return Err("source snapshot exceeds limits".into());
                }
                let bytes = fs::read(&path).map_err(io_error)?;
                *size += bytes.len();
                if *size > MAX_SNAPSHOT_BYTES {
                    return Err("source snapshot exceeds limits".into());
                }
                files.insert(
                    name,
                    SourceFile { bytes, executable: metadata.permissions().mode() & 0o111 != 0 },
                );
            } else {
                return Err(format!("unsupported source entry {}", path.display()));
            }
        }
        Ok(())
    }
    let mut files = Snapshot::new();
    walk(root, root, &mut files, &mut 0)?;
    Ok(files)
}

fn materialize(root: &Path, files: &Snapshot) -> Result<(), String> {
    if files.len() > 4096
        || files.values().map(|file| file.bytes.len()).sum::<usize>() > MAX_SNAPSHOT_BYTES
    {
        return Err("source snapshot exceeds limits".into());
    }
    for (name, file) in files {
        let path = root.join(relative(name)?);
        if path == root {
            return Err("invalid source file".into());
        }
        fs::create_dir_all(path.parent().ok_or("missing parent")?).map_err(io_error)?;
        fs::write(&path, &file.bytes).map_err(io_error)?;
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if file.executable { 0o755 } else { 0o644 }),
        )
        .map_err(io_error)?;
    }
    Ok(())
}

fn hex(hash: ring::digest::Digest) -> String {
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(io_error)?;
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0; 8192];
    loop {
        let n = file.read(&mut buf).map_err(io_error)?;
        if n == 0 {
            break;
        }
        context.update(&buf[..n]);
    }
    Ok(hex(context.finish()))
}

fn source_digests(files: &Snapshot) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(name, file)| {
            (name.clone(), hex(ring::digest::digest(&ring::digest::SHA256, &file.bytes)))
        })
        .collect()
}

fn executable_sources(files: &Snapshot) -> Vec<&str> {
    files.iter().filter(|(_, file)| file.executable).map(|(name, _)| name.as_str()).collect()
}

/// Standard Cargo selectors. Paths are relative to the source tree.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CargoRequest {
    pub manifest: String,
    pub package: Option<String>,
    pub bin: Option<String>,
    pub args: Vec<String>,
}

impl Default for CargoRequest {
    fn default() -> Self {
        Self { manifest: "Cargo.toml".into(), package: None, bin: None, args: vec![] }
    }
}

fn cargo(
    root: &Path,
    target: &Path,
    args: &[&str],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let result = execute(
        Command::new("cargo").current_dir(root).env("CARGO_TARGET_DIR", target).args(args),
        1024 * 1024,
        deadline.saturating_duration_since(Instant::now()),
        cancel,
    )
    .map_err(io_error)?;
    if result.exit_code != 0 || result.truncated {
        return Err(format!("Cargo failed ({}): {}", result.exit_code, result.stderr));
    }
    Ok(result.stdout)
}

/// Compile/test/run a standard package. Cargo resolves dependencies and reports
/// the actual artifact path. A separate target directory keeps builds out of retention.
pub(crate) fn execute_package(
    root: &Path,
    workdir: &Path,
    revision: Option<&str>,
    request: &CargoRequest,
    operation: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let root = root.canonicalize().map_err(io_error)?;
    let workdir = workdir.canonicalize().map_err(io_error)?;
    let manifest = root.join(relative(&request.manifest)?);
    if !manifest.is_file() {
        return Err("Cargo manifest missing".into());
    }
    let before = snapshot(&root)?;
    let target = tempfile::tempdir().map_err(io_error)?;
    let deadline = Instant::now() + timeout.min(Duration::from_secs(60));
    let manifest = manifest.to_str().ok_or("invalid manifest path")?;
    let mut metadata_args =
        vec!["metadata", "--offline", "--format-version", "1", "--manifest-path", manifest];
    if revision.is_some() {
        metadata_args.push("--locked");
    }
    let started = Instant::now();
    let raw = cargo(&root, target.path(), &metadata_args, deadline, cancel)?;
    let resolution_ms = started.elapsed().as_millis();
    let graph: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let packages = graph["packages"].as_array().ok_or("missing packages")?;
    let workspace = Path::new(graph["workspace_root"].as_str().ok_or("missing workspace root")?);
    if !workspace.starts_with(&root) {
        return Err("Cargo workspace escapes source tree".into());
    }
    for package in packages {
        if package["source"].is_null() {
            let path =
                Path::new(package["manifest_path"].as_str().ok_or("missing package manifest")?);
            let canonical = path.canonicalize().map_err(io_error)?;
            if !canonical
                .strip_prefix(&root)
                .ok()
                .and_then(Path::to_str)
                .is_some_and(|name| before.contains_key(name))
            {
                return Err("path dependency escapes source tree".into());
            }
            for target in package["targets"].as_array().ok_or("missing targets")? {
                let source = Path::new(target["src_path"].as_str().ok_or("missing target source")?);
                let canonical = source.canonicalize().map_err(io_error)?;
                if !canonical
                    .strip_prefix(&root)
                    .ok()
                    .and_then(Path::to_str)
                    .is_some_and(|name| before.contains_key(name))
                {
                    return Err("target source escapes source tree".into());
                }
            }
        }
    }
    let sources = snapshot(&root)?;
    // Metadata may create/update the lockfile during development. Any other
    // change before compilation invalidates the snapshot.
    let lock = workspace.join("Cargo.lock");
    let lock_name =
        lock.strip_prefix(&root).map_err(|e| e.to_string())?.to_str().ok_or("invalid lock path")?;
    if (revision.is_some() && before != sources)
        || before
            .iter()
            .filter(|(k, _)| k.as_str() != lock_name)
            .ne(sources.iter().filter(|(k, _)| k.as_str() != lock_name))
    {
        return Err("source changed during dependency resolution".into());
    }
    let hashes = source_digests(&sources);
    let mut command = vec![
        match operation {
            "run" | "build" => "build",
            "test" => "test",
            _ => return Err("invalid Cargo operation".into()),
        },
        "--locked",
        "--offline",
        "--manifest-path",
        manifest,
    ];
    if let Some(package) = &request.package {
        command.extend(["--package", package]);
    }
    if let Some(bin) = &request.bin {
        command.extend(["--bin", bin]);
    }
    if operation == "test" && request.package.is_none() && request.bin.is_none() {
        command.push("--workspace");
    }

    let mut evidence = json!({"source_revision":revision, "source_digests":hashes,
        "lock_sha256":digest(&lock)?, "lock_path":lock_name, "executable_sources":executable_sources(&sources), "dependencies":graph, "manifest":request.manifest,
        "package":request.package, "bin":request.bin, "os":std::env::consts::OS,"arch":std::env::consts::ARCH});
    evidence["resolution_ms"] = json!(resolution_ms);
    if operation == "run" {
        command.push("--message-format=json");
        let started = Instant::now();
        let output = cargo(&root, target.path(), &command, deadline, cancel)?;
        evidence["build_ms"] = json!(started.elapsed().as_millis());
        let binaries: Vec<_> = output
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|m| {
                m["reason"] == "compiler-artifact"
                    && m["executable"].is_string()
                    && m["target"]["kind"].as_array().is_some_and(|k| k.iter().any(|v| v == "bin"))
            })
            .collect();
        let chosen: Vec<_> = if binaries.len() > 1 && request.bin.is_none() {
            binaries
                .iter()
                .filter(|artifact| {
                    packages.iter().any(|package| {
                        package["id"] == artifact["package_id"]
                            && package["default_run"].is_string()
                            && package["default_run"] == artifact["target"]["name"]
                    })
                })
                .collect()
        } else {
            binaries.iter().collect()
        };
        if chosen.len() != 1 {
            return Err("select exactly one executable with package/bin".into());
        }
        let artifact = chosen[0];
        let binary = Path::new(artifact["executable"].as_str().ok_or("missing executable")?);
        if !binary
            .canonicalize()
            .map_err(io_error)?
            .starts_with(target.path().canonicalize().map_err(io_error)?)
        {
            return Err("artifact escapes build directory".into());
        }
        let hash = digest(binary)?;
        if snapshot(&root)? != sources {
            return Err("source changed during build".into());
        }
        let started = Instant::now();
        let result = execute(
            Command::new(binary).current_dir(&workdir).env_clear().args(&request.args),
            4096,
            deadline.saturating_duration_since(Instant::now()).min(Duration::from_secs(10)),
            cancel,
        )
        .map_err(io_error)?;
        if result.exit_code != 0 || result.truncated {
            return Err(format!("execution failed ({}): {}", result.exit_code, result.stderr));
        }
        if digest(binary)? != hash {
            return Err("executable changed during execution".into());
        }
        evidence["binary_sha256"] = json!(hash);
        evidence["artifact"] = artifact.clone();
        evidence["args"] = json!(request.args);
        evidence["stdout"] = json!(result.stdout);
        evidence["stderr"] = json!(result.stderr);
        evidence["duration_ms"] = json!(started.elapsed().as_millis());
        evidence["working_directory"] = json!(workdir);
    } else {
        evidence["stdout"] = json!(cargo(&root, target.path(), &command, deadline, cancel)?);
    }
    // A development run may write ordinary working files, including in the
    // candidate directory if it is the workspace. Its proof identifies the
    // source at compilation time. Retained source lives outside the workspace
    // and must still match its pinned tree after execution.
    if (revision.is_some() || operation != "run") && snapshot(&root)? != sources {
        return Err("source changed during execution".into());
    }
    evidence["exit_code"] = json!(0);
    Ok(evidence)
}

fn validate(
    root: &Path,
    request: &CargoRequest,
    expected: &[(&str, &str)],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Snapshot, String> {
    let deadline = Instant::now() + timeout;
    // A collection can contain independent packages or Cargo workspaces.
    // Test every workspace once, ensuring each retained graph has a lockfile.
    let mut manifests: Vec<_> = snapshot(root)?
        .keys()
        .filter(|path| Path::new(path).file_name().is_some_and(|name| name == "Cargo.toml"))
        .cloned()
        .collect();
    if manifests.is_empty() {
        return Err("candidate has no Cargo manifest".into());
    }
    if let Some(position) = manifests.iter().position(|path| path == &request.manifest) {
        manifests.swap(0, position);
    } else if request.manifest != CargoRequest::default().manifest {
        return Err("selected Cargo manifest missing".into());
    }
    let base = root.canonicalize().map_err(io_error)?;
    let mut tested = std::collections::HashSet::new();
    for manifest in manifests {
        if tested.contains(&base.join(&manifest)) {
            continue;
        }
        let tests = CargoRequest { manifest, ..Default::default() };
        let evidence = execute_package(
            root,
            root,
            None,
            &tests,
            "test",
            deadline.saturating_duration_since(Instant::now()),
            cancel,
        )?;
        let graph = &evidence["dependencies"];
        let members = graph["workspace_members"].as_array().ok_or("missing workspace members")?;
        for package in graph["packages"].as_array().ok_or("missing packages")? {
            if members.contains(&package["id"]) {
                let path = package["manifest_path"].as_str().ok_or("missing manifest path")?;
                tested.insert(PathBuf::from(path));
            }
        }
        let workspace = graph["workspace_root"].as_str().ok_or("missing workspace root")?;
        tested.insert(Path::new(workspace).join("Cargo.toml"));
    }
    let locked = snapshot(root)?;
    for (input, output) in expected {
        let mut run = request.clone();
        run.args = vec![input.to_string()];
        let evidence = execute_package(
            root,
            root,
            None,
            &run,
            "run",
            deadline.saturating_duration_since(Instant::now()),
            cancel,
        )?;
        if evidence["stdout"].as_str().map(str::trim) != Some(*output) {
            return Err("independent fixture failed".into());
        }
    }
    if snapshot(root)? != locked {
        return Err("candidate source changed during validation".into());
    }
    Ok(locked)
}

pub(crate) fn validate_remote(
    root: &Path,
    path: &str,
    request: &CargoRequest,
    expected: &[(String, String)],
    timeout: Duration,
) -> Result<Value, String> {
    let candidate = LocalComputer::new(root)
        .map_err(io_error)?
        .safe_resolve(path)
        .map_err(|e| e.to_string())?;
    let stage = tempfile::tempdir().map_err(io_error)?;
    materialize(stage.path(), &snapshot(&candidate)?)?;
    let checks: Vec<_> = expected.iter().map(|(i, o)| (i.as_str(), o.as_str())).collect();
    let files = validate(stage.path(), request, &checks, timeout, &AtomicBool::new(false))?;
    Ok(json!({"sources":files, "source_digests":source_digests(&files)}))
}

pub(crate) fn execute_revision(
    workdir: &Path,
    files: &Snapshot,
    revision: &str,
    request: &CargoRequest,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let stage = tempfile::tempdir().map_err(io_error)?;
    materialize(stage.path(), files)?;
    execute_package(stage.path(), workdir, Some(revision), request, "run", timeout, cancel)
}

/// A controller-owned bare Git repository. The model never gets its path.
pub struct LimbStore {
    pub(crate) root: PathBuf,
}

impl LimbStore {
    pub fn init(root: &Path) -> Result<Self, String> {
        fs::create_dir(root).map_err(io_error)?;
        git(root, &["init", "--bare", "--initial-branch=main", "--quiet"])?;
        let tree = git(root, &["mktree"])?;
        let initial = git(root, &["commit-tree", &tree, "-m", "Initial capability repository"])?;
        git(root, &["update-ref", "refs/heads/main", &initial])?;
        Self::open(root)
    }
    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(io_error)?;
        if git(&root, &["rev-parse", "--is-bare-repository"])? != "true" {
            return Err("expected bare limb repository".into());
        }
        Ok(Self { root })
    }
    pub fn revision(&self) -> Result<String, String> {
        git(&self.root, &["rev-parse", "refs/heads/main"])
    }

    pub fn publish(
        &self,
        policy: &LimbPolicy,
        candidate: &Path,
        expected: &[(&str, &str)],
    ) -> Result<String, String> {
        self.publish_candidate(
            policy,
            candidate,
            &CargoRequest::default(),
            expected,
            Duration::from_secs(60),
            &AtomicBool::new(false),
        )
    }
    pub fn publish_candidate(
        &self,
        policy: &LimbPolicy,
        candidate: &Path,
        request: &CargoRequest,
        expected: &[(&str, &str)],
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        // Trusted callers explicitly supply their entire replacement tree.
        self.publish_candidate_with_removals(
            policy, candidate, request, expected, timeout, cancel, true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_candidate_with_removals(
        &self,
        policy: &LimbPolicy,
        candidate: &Path,
        request: &CargoRequest,
        expected: &[(&str, &str)],
        timeout: Duration,
        cancel: &AtomicBool,
        allow_removals: bool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        self.check_publication(policy)?;
        let stage = tempfile::tempdir().map_err(io_error)?;
        materialize(stage.path(), &snapshot(candidate)?)?;
        let files = validate(
            stage.path(),
            request,
            expected,
            deadline.saturating_duration_since(Instant::now()),
            cancel,
        )?;
        if cancel.load(std::sync::atomic::Ordering::Relaxed) || Instant::now() >= deadline {
            return Err("publication cancelled".into());
        }
        self.retain(policy, files, allow_removals)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_remote(
        &self,
        policy: &LimbPolicy,
        computer: &SshComputer,
        path: &str,
        request: &CargoRequest,
        expected: &[(&str, &str)],
        timeout: Duration,
        cancel: &AtomicBool,
        allow_removals: bool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        self.check_publication(policy)?;
        let verified = computer
            .validate_candidate(path, request, expected, timeout, cancel)
            .map_err(|e| e.to_string())?;
        let files: Snapshot =
            serde_json::from_value(verified["sources"].clone()).map_err(|e| e.to_string())?;
        if verified["source_digests"] != json!(source_digests(&files)) {
            return Err("remote snapshot hash mismatch".into());
        }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) || Instant::now() >= deadline {
            return Err("publication cancelled or deadline elapsed".into());
        }
        self.retain(policy, files, allow_removals)
    }
    fn check_publication(&self, policy: &LimbPolicy) -> Result<(), String> {
        if !policy.morph {
            return Err("morph is false: publication denied".into());
        }
        if !policy.generated_code {
            return Err("candidate execution denied".into());
        }
        if self.revision()? != policy.revision {
            return Err("publication conflict".into());
        }
        Ok(())
    }
    fn retain(
        &self,
        policy: &LimbPolicy,
        files: Snapshot,
        allow_removals: bool,
    ) -> Result<String, String> {
        self.check_publication(policy)?;
        if !allow_removals {
            let missing: Vec<_> = self
                .files(&policy.revision)?
                .into_keys()
                .filter(|path| {
                    Path::new(path).file_name().is_some_and(|name| name == "Cargo.toml")
                        && !files.contains_key(path)
                })
                .collect();
            if !missing.is_empty() {
                return Err(format!("Publication omits inherited manifests: {}. Include them or set allow_removals=true for an intentional replacement.", missing.join(", ")));
            }
        }
        let source = tempfile::tempdir().map_err(io_error)?;
        materialize(source.path(), &files)?;
        // Keep the Git index and configuration separate from candidate-controlled
        // paths and attributes. Only the exact blob bytes are staged.
        let dir = tempfile::tempdir().map_err(io_error)?;
        let root = dir.path();
        let repo = self.root.to_str().ok_or("invalid repository path")?;
        git(root, &["init", "--quiet"])?;
        git(root, &["fetch", repo, &policy.revision])?;
        git(root, &["reset", "--mixed", &policy.revision])?;
        git(root, &["read-tree", "--empty"])?;
        for (name, file) in &files {
            let path = source.path().join(name);
            let hash = git(
                root,
                &[
                    "hash-object",
                    "-w",
                    "--no-filters",
                    "--",
                    path.to_str().ok_or("invalid source path")?,
                ],
            )?;
            let mode = if file.executable { "100755" } else { "100644" };
            git(root, &["update-index", "--add", "--cacheinfo", mode, &hash, name])?;
        }
        git(root, &["commit", "--allow-empty", "-m", "Tested candidate"])?;
        let published = git(root, &["rev-parse", "HEAD"])?;
        let lease = format!("--force-with-lease=refs/heads/main:{}", policy.revision);
        git(root, &["push", &lease, repo, "HEAD:refs/heads/main"])?;
        Ok(published)
    }
    fn files(&self, revision: &str) -> Result<Snapshot, String> {
        if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("expected full Git revision".into());
        }
        if git(&self.root, &["cat-file", "-t", revision])? != "commit" {
            return Err("pin must identify a commit".into());
        }
        git(&self.root, &["merge-base", "--is-ancestor", revision, "refs/heads/main"])?;
        let tree = git_output(&self.root, &["ls-tree", "-rz", revision])?;
        let mut files = Snapshot::new();
        for entry in tree.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            let entry = std::str::from_utf8(entry).map_err(|e| e.to_string())?;
            let (meta, name) = entry.split_once('\t').ok_or("invalid tree")?;
            relative(name)?;
            if !meta.starts_with("100644 blob ") && !meta.starts_with("100755 blob ") {
                return Err("unsupported Git tree entry".into());
            }
            files.insert(
                name.to_owned(),
                SourceFile {
                    bytes: git_output(&self.root, &["show", &format!("{revision}:{name}")])?,
                    executable: meta.starts_with("100755 blob "),
                },
            );
        }
        Ok(files)
    }
    pub fn restore(&self, revision: &str, target: &Path) -> Result<(), String> {
        let files = self.files(revision)?;
        checkout_files(target, &files)
    }
    pub fn invoke(
        &self,
        revision: &str,
        request: &CargoRequest,
        remote: Option<&SshComputer>,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Value, String> {
        let workspace = tempfile::tempdir().map_err(io_error)?;
        self.invoke_in_workspace(revision, request, workspace.path(), remote, timeout, cancel)
    }

    /// Run a pinned executable with the session workspace as its working directory.
    /// A remote computer supplies its own assigned workspace.
    pub fn invoke_in_workspace(
        &self,
        revision: &str,
        request: &CargoRequest,
        workspace: &Path,
        remote: Option<&SshComputer>,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Value, String> {
        let files = self.files(revision)?;
        let proof = match remote {
            Some(worker) => worker
                .run_revision(revision, &files, request, timeout, cancel)
                .map_err(|e| e.to_string())?,
            None => {
                let workspace = workspace.canonicalize().map_err(io_error)?;
                if self.root.starts_with(&workspace) || workspace.starts_with(&self.root) {
                    return Err(
                        "workspace and durable capability repository must be separate".into()
                    );
                }
                execute_revision(&workspace, &files, revision, request, timeout, cancel)?
            }
        };
        let hashes = source_digests(&files);
        let lock_path = proof["lock_path"].as_str().ok_or("missing lockfile evidence")?;
        if proof["source_revision"] != revision
            || proof["source_digests"] != json!(hashes)
            || proof["executable_sources"] != json!(executable_sources(&files))
            || hashes.get(lock_path).is_none_or(|hash| proof["lock_sha256"] != *hash)
            || proof["args"] != json!(request.args)
            || proof["exit_code"] != 0
            || proof["binary_sha256"].as_str().is_none_or(|s| s.len() != 64)
        {
            return Err("unresolved_effect: execution evidence mismatch".into());
        }
        Ok(proof)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimbPolicy {
    pub revision: String,
    pub morph: bool,
    pub generated_code: bool,
}
impl LimbPolicy {
    pub fn child(&self, morph: bool, generated_code: bool) -> Self {
        Self {
            revision: self.revision.clone(),
            morph: self.morph && morph,
            generated_code: self.generated_code && generated_code,
        }
    }
}

pub fn invoke(repository: &Path, revision: &str, input: String) -> Result<Value, String> {
    LimbStore::open(repository)?.invoke(
        revision,
        &CargoRequest { args: vec![input], ..Default::default() },
        None,
        Duration::from_secs(60),
        &AtomicBool::new(false),
    )
}
pub fn invoke_remote(
    repository: &Path,
    revision: &str,
    input: String,
    computer: &SshComputer,
) -> Result<Value, String> {
    let store = LimbStore::open(repository)?;
    store.invoke(
        revision,
        &CargoRequest { args: vec![input], ..Default::default() },
        Some(computer),
        Duration::from_secs(60),
        &AtomicBool::new(false),
    )
}

pub(crate) fn checkout_files(root: &Path, files: &Snapshot) -> Result<(), String> {
    fs::create_dir_all(root.parent().ok_or("missing checkout parent")?).map_err(io_error)?;
    fs::create_dir(root).map_err(io_error)?;
    if let Err(error) = materialize(root, files) {
        let _ = fs::remove_dir_all(root);
        return Err(error);
    }
    Ok(())
}

/// Per-session pin and publication authority. The ordinary controller routes
/// these operations alongside its existing file, context and delegation tools.
pub struct LimbSession<'a> {
    pub store: &'a LimbStore,
    pub policy: LimbPolicy,
    pub remote: Option<&'a SshComputer>,
    execution: Option<&'a SshComputer>,
    checks: &'a [(&'a str, &'a str)],
}

impl<'a> LimbSession<'a> {
    pub fn new(store: &'a LimbStore, policy: LimbPolicy, remote: Option<&'a SshComputer>) -> Self {
        Self { store, policy, remote, execution: remote, checks: &[] }
    }
    /// Trusted operator-supplied smoke tests, additional to package tests.
    pub(crate) fn with_checks(mut self, checks: &'a [(&'a str, &'a str)]) -> Self {
        self.checks = checks;
        self
    }
    pub(crate) fn with_execution(mut self, execution: Option<&'a SshComputer>) -> Self {
        self.execution = execution;
        self
    }
}

impl LimbSession<'_> {
    pub(crate) fn execution_host(&self) -> Option<&Path> {
        self.execution.map(Computer::root)
    }

    pub(crate) fn check_workspace(&self, computer: &dyn Computer) -> Result<Value, String> {
        let files = self.store.files(&self.policy.revision)?;
        if self.remote.is_some_and(|worker| worker.root() != computer.root()) {
            return Err("limb workspace must match its remote computer".into());
        }
        if computer.root().is_absolute()
            && (self.store.root.starts_with(computer.root())
                || computer.root().starts_with(&self.store.root))
        {
            return Err("workspace and durable capability repository must be separate".into());
        }
        Ok(
            json!({"source_paths":files.len(),"cargo_manifests":files.keys().filter(|path| Path::new(path).file_name().is_some_and(|name| name == "Cargo.toml")).count()}),
        )
    }

    pub(crate) fn tools(
        &self,
        caps: &std::collections::HashSet<crate::tools::Capability>,
    ) -> Vec<crate::tools::ToolSpec> {
        use crate::tools::{Capability::*, ToolSpec};
        let selector = json!({"manifest":{"type":"string"},"package":{"type":"string"},"bin":{"type":"string"},"args":{"type":"array","items":{"type":"string"}}});
        let mut tools = vec![];
        let mut add = |name: &str, description: &str, cap, properties: Value, required: &[&str]| {
            tools.push(ToolSpec { name:name.into(), description:description.into(), required_capability:cap,
                input_schema:json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}) });
        };
        if caps.contains(&ReadFile) {
            add(
                "limb_file",
                "List all retained source paths or read a file in the pinned Git revision.",
                ReadFile,
                json!({"path":{"type":"string"}}),
                &[],
            );
        }
        if caps.contains(&RunRetained) {
            add("limb_run","Build an executable from the pinned retained source tree and run it in the session workspace. Relative input/output paths refer to the workspace root. Choose Cargo manifest, package and binary as needed.",RunRetained,selector.clone(),&[]);
        }
        if caps.contains(&WriteFile) && caps.contains(&ReadFile) {
            add("limb_checkout","Copy the pinned source tree into a new workspace directory for temporary use or development.",WriteFile,json!({"path":{"type":"string"}}),&["path"]);
        }
        if self.policy.generated_code && caps.contains(&RunGeneratedCode) {
            let mut props = selector.clone();
            props["path"] = json!({"type":"string"});
            props["operation"] = json!({"type":"string","enum":["build","test","run"]});
            add("cargo","Build or test Cargo source at path, or run its executable with the session workspace root as its working directory. Relative input/output arguments refer to the workspace root. The lockfile is resolved offline and written if needed.",RunGeneratedCode,props.clone(),&["operation"]);
            if self.policy.morph && caps.contains(&Publish) {
                add("publish","Test and retain the complete source tree at a workspace-relative path as the next Git revision, replacing the previous tree. Every ordinary file under path (including data) is retained. Use a dedicated source directory away from inputs and outputs. Publishing the workspace root requires confirm_workspace_root=true. Omitted inherited Cargo manifests require allow_removals=true. All Cargo workspaces in the tree are tested.",Publish,
                    json!({"path":{"type":"string"},"manifest":{"type":"string"},"confirm_workspace_root":{"type":"boolean"},"allow_removals":{"type":"boolean"}}),&[]);
            }
        }
        tools
    }

    pub(crate) fn dispatch(
        &mut self,
        computer: &dyn Computer,
        caps: &std::collections::HashSet<crate::tools::Capability>,
        name: &str,
        args: &Value,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        if !self.tools(caps).iter().any(|tool| tool.name == name) {
            return Err(format!("limb authority denies {name}"));
        }
        let path = match args.get("path") {
            Some(path) => path.as_str().ok_or("path must be a string")?,
            None => ".",
        };
        let selection = || -> Result<CargoRequest, String> {
            let mut value = args.clone();
            let object = value.as_object_mut().ok_or("expected object")?;
            object.remove("path");
            object.remove("operation");
            if name == "publish" {
                object.remove("confirm_workspace_root");
                object.remove("allow_removals");
            }
            serde_json::from_value(value).map_err(|e| e.to_string())
        };
        let local_path = || {
            LocalComputer::new(computer.root())
                .map_err(io_error)?
                .safe_resolve(path)
                .map_err(|e| e.to_string())
        };
        match name {
            "limb_file" => {
                let files = self.store.files(&self.policy.revision)?;
                if let Some(path) = args["path"].as_str() {
                    let file = files.get(path).ok_or("retained file missing")?;
                    let content = std::str::from_utf8(&file.bytes).map_err(|e| e.to_string())?;
                    if content.len() > 8192 {
                        return Err(
                            "retained text exceeds display limit; checkout to read line ranges"
                                .into(),
                        );
                    }
                    Ok(content.to_owned())
                } else {
                    let paths = files.keys().cloned().collect::<Vec<_>>().join("\n");
                    if paths.len() > 8192 {
                        return Err(
                            "retained list exceeds display limit; checkout to inspect directories"
                                .into(),
                        );
                    }
                    Ok(paths)
                }
            }
            "limb_checkout" => {
                let files = self.store.files(&self.policy.revision)?;
                match self.remote {
                    Some(worker) => {
                        worker.checkout(path, &files, timeout, cancel).map_err(|e| e.to_string())?
                    }
                    None => checkout_files(&local_path()?, &files)?,
                }
                Ok(format!("Checked out {} to {path}", self.policy.revision))
            }
            "limb_run" => {
                let request = selection()?;
                let proof = if self.remote.is_some() && self.execution.is_none() {
                    // The historical lesson may use a separate trusted local executor.
                    self.store.invoke(&self.policy.revision, &request, None, timeout, cancel)?
                } else {
                    self.store.invoke_in_workspace(
                        &self.policy.revision,
                        &request,
                        computer.root(),
                        self.execution,
                        timeout,
                        cancel,
                    )?
                };
                Ok(proof.to_string())
            }
            "cargo" => {
                let operation = args["operation"].as_str().ok_or("missing operation")?;
                let request = selection()?;
                let evidence = match self.remote {
                    Some(worker) => worker
                        .cargo(path, operation, &request, timeout, cancel)
                        .map_err(|e| e.to_string())?,
                    None => execute_package(
                        &local_path()?,
                        computer.root(),
                        None,
                        &request,
                        operation,
                        timeout,
                        cancel,
                    )?,
                };
                Ok(evidence.to_string())
            }
            "publish" => {
                let flag = |name| match args.get(name) {
                    None => Ok(false),
                    Some(value) => {
                        value.as_bool().ok_or_else(|| format!("{name} must be a boolean"))
                    }
                };
                let confirm_workspace_root = flag("confirm_workspace_root")?;
                let allow_removals = flag("allow_removals")?;
                if relative(path)?.components().all(|part| part == Component::CurDir)
                    && !confirm_workspace_root
                {
                    return Err("Publishing the entire workspace includes its task inputs and outputs. Select a dedicated source directory or explicitly set confirm_workspace_root=true.".into());
                }
                let request = selection()?;
                let revision = match self.remote {
                    Some(worker) => self.store.publish_remote(
                        &self.policy,
                        worker,
                        path,
                        &request,
                        self.checks,
                        timeout,
                        cancel,
                        allow_removals,
                    )?,
                    None => self.store.publish_candidate_with_removals(
                        &self.policy,
                        &local_path()?,
                        &request,
                        self.checks,
                        timeout,
                        cancel,
                        allow_removals,
                    )?,
                };
                self.policy.revision = revision.clone();
                Ok(format!("Tested and retained {revision}. The session now uses this revision."))
            }
            _ => Err("unknown limb operation".into()),
        }
    }
}
