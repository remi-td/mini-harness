# Mini-Harness

What makes a model an agent? Start with a two-turn program that reads a port number. By the fourth lesson the same loop can delegate work, check an artifact and reuse a Rust package after its original workspace disappears.

## Try it

Use a Unix host with Rust and Cargo 1.94 or later and Git. Run from this directory. The first Cargo build may download dependencies. The four scripted demos need no provider account.

```sh
cargo run --locked -- demo 1
```

```text
Session 1 with fake
1. file {"op":"read","path":"service.conf"}
   PORT=3000
2. Proposed final: The port is 3000.
Completed in 2 turns
```

Change the value returned by the fake file in [demo](src/main.rs). The scripted answer stays the same. That small disagreement motivates the rest of the course.

## Four cumulative labs

Each guide takes about 60–90 minutes. Run all four on this checkout. Find the corresponding arm of `demo` in [main.rs](src/main.rs) and the numbered integration test. The original `session-01-the-loop` through `session-04-long-work-and-proof` branches preserve earlier implementations. They use different interfaces.

| Lab | Run after `cargo run --locked --` | What to look for |
|---|---|---|
| [1 · The loop](sessions/01-the-loop.md) | `demo 1` | An observation connects two decisions |
| [2 · The action boundary](sessions/02-the-action-boundary.md) | `demo 2` | The controller denies a test run |
| [3 · State and context](sessions/03-state-and-context.md) | `demo 3` and `limbs` | Recover a session and rebuild a package |
| [4 · Long work and proof](sessions/04-long-work-and-proof.md) | `demo 4` and `eval` | Reject a claim, check an edit and join two children |

The [Rust companion](sessions/rust-companion-guide.md) explains the language as each lab needs it. The [functional specification](ai-harness-functional-spec-and-curriculum.md) collects the contracts and recovery rules.

## Architecture

```mermaid
flowchart LR
    U[Objective and limits] --> C[Controller]
    C -->|messages| M[Model]
    M -->|decision| C
    C -->|checked request| A[Action environment]
    A -->|observation| C
    C <--> H[History and context]
    C -->|accepted final| F[Answer]
```

- The [controller](src/controller.rs) owns a [session](src/types.rs), charges requests, checks deadlines and decides when a final answer counts. Independent children run this loop too.
- The [model](src/model.rs) proposes one action or a final answer. A script makes decisions reproducible. A live adapter lets the model choose after seeing each result.
- The [action environment](src/tools.rs) routes allowed operations to a [local workspace](src/computer.rs) or an [SSH worker](src/ssh.rs). [Package retention](src/limbs.rs) adds a controller-owned Git repository and Cargo execution to the same loop.
- [History](src/store.rs) records what happened. [Context](src/context.rs) selects what the next model request sees. The first demo keeps both in memory.

## Verify the offline path

```sh
cargo test --locked
cargo run --locked -- eval
cargo run --locked -- limbs
```

The ten evaluation cases check controller behavior with scripts. [The general limb tests](tests/limbs_test.rs) exercise three new domains, library composition, frozen permissions and failure cases through the ordinary controller. The package exercise separately compiles the trusted [reconciliation fixture](fixtures/reconcile), tests it, publishes it and checks a new input in a fresh directory. [Lab 3](sessions/03-state-and-context.md) shows how to keep the repository and inspect its evidence.

## Optional live sessions

Live requests can cost money and send task text and workspace observations to the provider. Set `OPENROUTER_API_KEY` in your shell or a private `.env` in the working directory. The process environment takes precedence. If the shell exports a stale key, `env -u OPENROUTER_API_KEY cargo run --locked -- ...` uses the project’s `.env` key for that invocation. `--model` overrides `OPENROUTER_MODEL` and the adapter default. Ordinary sessions track provider-reported input, output, cached tokens and cost, with unknown reports and reservations shown separately. Use `--seconds`, `--max-tokens`, `--max-cost` and `--reserve-cost` to set authorised resources. The emergency request and failure safeguards are `--max-steps` and `--max-failures`. Monetary ceilings use conservative reservations and provider price controls. Delayed billing and provider tokenization prevent exact hard-spend guarantees.

```sh
cargo run --locked -- demo 1 --live
work=$(mktemp -d)
cargo run --locked -- run "Write result.txt containing 42 and read it back" --workspace "$work"
```

`run` grants local file reads, searches, writes, edits and optional planning. Choose a disposable directory containing only data you intend to share and modify. With no workspace argument the temporary files disappear at exit. The CLI prints the separate retained journal path. Treat journals as sensitive. `--delegate` also permits task-scoped children.


### Working context and outcomes

The default `--context managed` starts with accumulated turns. The model may select historical steps, supply a summary, reset the view, list old turns or read a prior observation by byte offset. The fixed three-turn and accumulated-only experimental conditions are `--context fixed` and `--context accumulated`. The journal retains the request messages, decisions and observations regardless of the working view. Set `--context-tokens` for a conservative input-plus-output estimate based on an operator-known limit. Provider context rejection stops inference without silently dropping turns.

A trusted reference outside the workspace can independently grade a result using `--expect-file report.csv --expected-from /path/to/expected.csv`. The comparison uses normalized text lines and keeps the reference out of inference messages. The journal and CLI report the termination reason and verification separately. A verified artifact yields a successful CLI exit even if the request allocation has expired. An incorrect artifact yields a failed exit even after a normal final. The lesson's interactive acceptance gate remains available through the Rust API.

The controlled [context experiment](scripts/context-experiment.py) prepares equivalent held-out inputs and limits for all three strategies. Run it without `--live` to generate the plan. Paid runs require explicit authorization and a disposable worker.

### Ordinary sessions with retained packages

Build the worker image from the current checkout, start a disposable isolated SSH worker (see [worker setup](redesign.md)), and choose any computational task. The harness grants temporary Rust execution and, with `--morph`, optional persistent publication.

```sh
study=$(mktemp -d)
cargo run --locked -- run "Your computational objective" \
  --ssh mini-harness-worker --limbs "$study/limbs" --generated-code --morph --max-steps 24
rev=$(git --git-dir="$study/limbs" rev-parse HEAD)
# Replace the disposable worker, then start with a related objective.
cargo run --locked -- run "Your next computational objective" \
  --ssh mini-harness-worker --limbs "$study/limbs" --revision "$rev"
```

The agent can inspect the pinned source tree with `limb_file`, copy it into a new workspace directory with `limb_checkout`, and select an executable by Cargo manifest, package and binary with `limb_run`. With temporary-code authority, `cargo` can build, test and execute packages in the workspace.

A retained executable is built from a disposable copy of the pinned source using a separate Cargo target directory. Both `limb_run` and `cargo` with `operation: run` execute the selected binary from the **session workspace root**, so relative file arguments refer to working inputs and persistent output artifacts. Cargo builds and tests still use normal package source semantics. A development run records its pre-run source and executable hashes, even if it writes working files within the candidate directory. A retained run also checks its staged source after execution. For a trusted local invocation, supply `invoke --workspace <directory>` to access existing files and keep generated artifacts. On SSH, the assigned worker workspace is used automatically.

Publication takes a complete source tree selected by the agent, tests its Cargo workspaces in a disposable copy, resolves lockfiles, and advances the Git ref under a lease. This replaces the entire previous tree. Omission of inherited manifest paths requires `allow_removals: true`, and publishing the workspace root requires `confirm_workspace_root: true`. Use a dedicated source directory, check out inherited packages you want to keep, and keep task inputs and outputs outside the selected tree. Ordinary data and fixtures within it are retained verbatim. Package tests are development evidence. Independent acceptance checks remain a separate concern.

Omit `--morph` to freeze the pin. Add `--generated-code` when temporary computation is allowed. Delegation remains available through `--delegate`, with the existing isolated child workspaces and scoped artifacts. Dependencies must resolve offline on the selected computer. Source snapshots are limited to one MiB and 4,096 regular files, excluding Git internals and build-cache directories marked with `CACHEDIR.TAG`. Symlinks and special files are rejected. The build cache and binaries are disposable.

A local Cargo build has your OS permissions. Use local `invoke` and `reuse` only with trusted packages. The historical `morph` and `reuse` commands remain reconciliation lesson examples using the same controller. See [worker setup and historical results](redesign.md).
