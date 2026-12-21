# 2 · The action boundary

**How can the agent perform an action under bounded authority?** In 75 minutes you will replace the fake file with a temporary workspace, inspect one denial and run a small trusted Rust package.

## Predict the denial · 10 minutes

```sh
cargo run --locked -- demo 2
cargo test --locked --test session2_test
```

The harness seeds a real `service.conf` before handing control to the model. The script asks to read it, then requests `run_tests`. The first succeeds. The second returns `capability_missing`. The final answer still completes because the objective only asks for the port. No test process starts.

```mermaid
flowchart LR
    M[Model] -->|decision| C[Controller]
    subgraph A[Action environment]
        T[Tool registry] -->|allowed| W[Computer and workspace]
    end
    C --> T
    T -->|denial| C
    W -->|observation| C
    C -->|messages| M
```

## Follow the request · 20 minutes

Start in [`demo`](../src/main.rs). Find the initial `ReadFile` grant. The controller passes that set and a fixed computer to [`ToolRegistry`](../src/tools.rs).

| Request | Example arguments | What must be granted |
|---|---|---|
| `file` | `{"op":"list","path":"."}` or `{"op":"read","path":"service.conf"}` | `ReadFile` |
| `file` | `{"op":"write","path":"out","content":"42"}` | `WriteFile` |
| `file` | `{"op":"edit","path":"out","target":"42","replacement":"43"}` | `EditFile` |
| `search` | `{"query":"PORT"}` | `SearchText` |
| `run` | `{"args":[]}` | `RunGeneratedCode` and an enabled worker for a workspace package |
| `run_tests` | `{}` | `RunTests` and an enabled worker for the live CLI |

`visible` narrows the native catalogue. The dispatcher checks the specific operation even if the request arrived as JSON. Historical input names such as `read_file` use the same path. The file enum checks required fields. Only a unique, nonempty edit target can be replaced.

## Break one assumption · 20 minutes

In [the boundary tests](../tests/session2_test.rs), try a compact `file` request with an ungranted write. Then try reading `../outside` with read permission. The first fails in policy. The second reaches [`safe_resolve`](../src/computer.rs). Find the traversal and symlink checks. A valid string can still be an invalid path.

Try a file of multibyte text with `LocalComputer::with_limits`. The default display budget is 4,096 bytes and 100 lines, plus a marker on truncation. File contents have a separate one MiB limit. Search stops after at most 4,096 entries. A successful search is a bounded observation and can omit unreadable or oversized files.

## Execute a capability · 15 minutes

Run this reviewed package yourself. Its binary accepts a pair of integer amounts in cents.

```sh
cargo run --locked --manifest-path fixtures/reconcile/Cargo.toml -- 30,10
cargo test --locked --test redesign_test subprocess_deadline_and_output_bound
```

The [binary](../fixtures/reconcile/src/main.rs) prints `-20`. It calls a [library](../fixtures/reconcile/arithmetic/src/lib.rs) for checked subtraction. This is a useful shape for an agent-created tool. One documented input replaces a fresh reasoning task each time.

The [process supervisor](../src/process.rs) drains output and error concurrently, keeps bounded bytes and signals the Unix process group on timeout. A fixed Cargo command can still run arbitrary build scripts or tests. Local fixtures share the host identity. Path checks cannot isolate those programs.

## Optional transport · 10 minutes

Read [`SshComputer`](../src/ssh.rs). The controller chooses the host, sends JSON to a fixed worker command and decodes a bounded response. The administrator assigns the workspace and OS privileges. A transport failure can leave the outcome unknown. The next lab shows why retrying can be wrong.

Run `cargo test --locked --test redesign_test remote_worker_protocol_uses_json_stdin` for a local protocol check. See [the worker instructions](../redesign.md) for a provisioned example.

**Checkpoint.** Identify the separate decisions that allow a file read, deny a command and contain a compiled program. If the computer disappears, which results should survive? Continue to [state and context](03-state-and-context.md).

[Rust companion · traits, permissions and processes](rust-companion-guide.md#lab-2)
