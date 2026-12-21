# 3 · State and context

**How can a session outlive its immediate context and a capability outlive its computer?** In 85 minutes you will reconstruct a session without repeating its actions, then rebuild a program from a retained revision.

## Look at two kinds of history · 10 minutes

```sh
cargo run --locked -- demo 3
cargo test --locked --test session3_test
```

The scripted model searches for `PORT`, selects step 1 with `context` and proposes a final. Expect `Replayed 15 events. Session matches.` Three turns produced fifteen events. Count the facts below to explain why.

```mermaid
flowchart LR
    C[Controller] -->|checked request| A[Action environment]
    A -->|observation| C
    subgraph H[History and context]
        J[JSONL journal] -->|replay| S[Session]
        S --> V[Bounded view]
    end
    C -->|append| J
    V -->|messages| M[Model]
    M -->|decision| C
    G[Git repository] -->|pinned source| A
```

## Reconstruct the run · 25 minutes

The first record binds the task, identity, model, authority, acceptance conditions, deadline and budget. Each successful action adds five records. The accepted answer adds four.

```text
task
model_request → usage → model_decision → tool_call → tool_result
model_request → usage → model_decision → tool_call → tool_result
model_request → usage → model_decision → final
```

Read [`Driver::drive`](../src/controller.rs) beside [`replay_session`](../src/store.rs). The controller charges before asking. It records an intent before dispatch. The result can be a denial. Only `final` marks accepted completion. Replay pairs records and reconstructs turns without touching the model or workspace.

In [`test_interrupted_session_resumption`](../tests/session3_test.rs), follow the prefix through the first result. The test reopens that history with the same fixture contract and consumes one more decision. Changing the budget causes refusal. Now stop just after `tool_call`. A write might already have happened. The [pending-effect test](../tests/redesign_test.rs) checks that recovery fails closed. Inspect external evidence before authorizing a new session.

Resume is a Rust API exercise. Preserve the workspace, replay a complete version 2 prefix, and pass the resulting running session to the same entry point with its matching store, model and grants. Interrupted delegation requires reconciliation. Legacy logs are available through `JsonlStore::read_events` for inspection.

## Choose a view · 15 minutes

[`build_messages`](../src/context.rs) regenerates authority, task, budget and acceptance on each request. By default the latest three turns are shown in detail, with a short index of earlier actions. A `context` request can select up to two earlier steps alongside the latest result. This choice persists until replaced and leaves the journal untouched.

```sh
cargo test --locked --test redesign_test context_selection_keeps_latest_observation_without_rewriting_history
```

Change the selected step in a scratch copy. Check which observation disappears and which always stays. The tool changes visibility. It cannot grant an extra turn.

## Replace the workspace · 35 minutes

Four things have separate lifetimes. Configuration chooses permissions and a revision. A session owns one objective and its history. A workspace contains changing files. A computer supplies processes and OS privileges. Keep the Git repository and journal on the controller when replacing the workspace.

Run these in one shell with a fresh directory. The trusted local exercise replaces directories on the same host.

```sh
study=$(mktemp -d)
cargo run --locked -- limbs --durable "$study"
repo="$study/limbs"
rev=$(git --git-dir="$repo" rev-parse HEAD)
git --git-dir="$repo" ls-tree -r --name-only "$rev"
git --git-dir="$repo" show "$rev:README.md"
cargo run --locked -- invoke "$repo" "$rev" 30,10
```

A **limb** is a reusable Cargo package with its interface, tests and dependencies. The [demonstration](../src/limbs.rs) retains six files. Inspect the [root manifest](../fixtures/reconcile/Cargo.toml) to see how `reconcile` imports `arithmetic` by path. Git stores the source. Cargo reconstructs the executable.

Find `source_revision`, `dependencies`, `lock_sha256`, `binary_sha256` and `stdout` in the invocation record. Expect `-20`. The revision identifies source and the binary digest identifies this build. A fresh build can have a different digest. No previous model transcript is needed by `invoke`.

**Checkpoint.** Explain why replay uses the journal while reuse starts with a Git commit. Try passing `HEAD` in place of the full ID. Why refuse a moving reference? Keep the directory for [long work and proof](04-long-work-and-proof.md).

[Rust companion · event parsing, lifetimes and Cargo](rust-companion-guide.md#lab-3)
