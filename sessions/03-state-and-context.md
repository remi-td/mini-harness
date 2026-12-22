# 3 · State and context

## Continuity without human memory

Each inference sees only the messages supplied to it. A model does not automatically remember a previous request, and even a long conversation is a selected representation rather than an authoritative record of effects. Imagine the process crashes immediately after asking to write a file: a transcript may contain the request but not the result. Repeating it could duplicate an external effect; assuming it succeeded could also be wrong.

We therefore need to separate **operational history**, a record of what the controller attempted and observed, from **working context**, the information selected for the next inference. One option is to keep everything in memory: simple, but lost on a crash. Another is a mutable snapshot: compact, but it can obscure how a state was reached. An append-only event journal records transitions as they happen and can reconstruct state by replaying them. This is one form of event sourcing, a design choice rather than a requirement for agency. It costs storage and requires careful ordering, validation and recovery rules.

## Functional contract for continuity

A durable history accepts ordered task, request, decision, action and outcome records; it returns a reconstructable session or an explicit error. It must distinguish an intended effect from an observed result, reject inconsistent or incomplete records, and avoid re-executing effects during replay. If an effect may have occurred but its result is missing, automatic continuation must not guess. The journal cannot recreate files, provider-private state or processes, nor prove that an external system has not changed. Acceptance means a complete recorded prefix reconstructs the same session, while an ambiguous effect stops recovery.

A context builder accepts the current task, constraints and selected history; it returns a bounded set of messages for the next request. It must preserve the governing task and limits and supply the latest relevant observation. It does not erase the durable journal or increase a budget. A fixed recent window is simple and predictable but may omit an old important fact. Model-selected observations can recover an older detail, but selection itself costs attention and may miss the right evidence. Summaries and retrieval are other possible strategies, each with information-loss and complexity trade-offs. Mini-Harness starts with accumulated turns. The model can select earlier turns, keep a working summary, restore accumulation or retrieve a historical observation. The runtime keeps the user objective and authority visible and preserves each native tool call with its result.

The controller charges requests and tracks deadlines independently of context. Omitting a previous turn cannot refund its consumption. Reported tokens and costs are measured where available. Unknown charges retain conservative reservations. Request counts and a configured time, token or monetary allocation constrain work independently of the model’s judgment.

## What survives what?

An **agent** here is the running model-and-harness system, not necessarily a persistent artificial individual. A **session** binds an objective, limits and its history; a **workspace** holds changeable files; a **computer** provides execution and privileges. They can have different lifetimes. A journal can survive a session process, and a Git revision containing a package can survive a workspace or computer. This is executable functional knowledge: ordinary source, documentation, tests, dependencies and perhaps data. It does not change model weights and is not human autobiographical memory. Rebuilding also depends on the toolchain and available dependencies; portability must be tested, not assumed.

## Experiment: what should remain visible?

Use the same scripted history and budget with a fixed recent window, accumulated history and model-managed context. Record which observations reach the next request and whether the journal changes. The test below verifies projection deterministically. To assess task performance, repeat with live models, the same tasks and limits, independently verified answers, and report omitted facts and costs. Better performance on a few examples would not prove that selection is universally superior. The replacement exercise separately tests source retention on fresh directories, not physical host portability.

**How can a session outlive its immediate context and a capability outlive its computer?** In 85 minutes you will reconstruct a session without repeating its actions, then rebuild a program from a retained revision.

## Look at two kinds of history · 10 minutes

```sh
cargo run --locked -- demo 3
cargo test --locked --test session3_test
```

The scripted model searches for `PORT`, selects step 1 with `context` and proposes a final. Expect `Replayed 16 events. Session matches.` Three turns produced sixteen events. Count the facts below to explain why.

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

The first record binds the task, identity, model, authority, acceptance conditions, deadline and budget. Each successful action adds five records. The accepted answer adds four. Workspace sessions also record an independent verification outcome.

```text
task
model_request → usage → model_decision → tool_call → tool_result
model_request → usage → model_decision → tool_call → tool_result
model_request → usage → model_decision → final
verification
```

Read [`Driver::drive`](../src/controller.rs) beside [`replay_session`](../src/store.rs). The controller charges before asking. It records an intent before dispatch. The result can be a denial. The `final` record marks an accepted proposal. Independent verification records what was established about the artifact, even after resource exhaustion. Replay pairs records and reconstructs turns without contacting the model or workspace.

In [`test_interrupted_session_resumption`](../tests/session3_test.rs), follow the prefix through the first result. The test reopens that history with the same fixture contract and consumes one more decision. Changing the budget causes refusal. Now stop just after `tool_call`. A write might already have happened. The [pending-effect test](../tests/redesign_test.rs) checks that recovery fails closed. Inspect external evidence before authorizing a new session.

Resume is a Rust API exercise. Preserve the workspace, replay a complete version 2 prefix, and pass the resulting running session to the same entry point with its matching store, model and grants. Interrupted delegation requires reconciliation. Legacy logs are available through `JsonlStore::read_events` for inspection.

## Choose a view · 15 minutes

[`build_messages`](../src/context.rs) regenerates authority, task, budget and acceptance on each request. By default accumulated turns remain visible. A `context` request can select any earlier steps and attach a working summary. Later turns accumulate until the next selection. A historical read can retrieve a discarded observation by step and byte offset. Large observations have a visible preview and the complete collected text in the journal. Configured context allowances and provider limits still apply.

```sh
cargo test --locked --test milestone2_test three_strategies_preserve_history_and_compare_the_same_early_evidence
```

Change the selected step in a scratch copy. Check which observation disappears and whether retrieving it rewrites earlier events. Inspect a synced request intent followed by a usage record. Which resource values are actual measurements, and which are reservations?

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

A **limb** is a reusable Cargo package with its interface, tests and dependencies. The [demonstration](../src/limb_example.rs) retains a small source tree. The [general mechanism](../src/limbs.rs) retains ordinary packages, including libraries, tests, documentation and data. Cargo discovers the dependencies and executable targets from the manifests. Inspect the [root manifest](../fixtures/reconcile/Cargo.toml) to see how `reconcile` imports `arithmetic` by path. Git stores the source and lockfiles. Cargo reconstructs the executable. A fresh session can discover package documentation and select a manifest without access to earlier conversations. The execution record includes the pinned revision, resolved dependencies and the hash of the artifact actually executed.

Source, build artifacts and working data have independent lifetimes. Git retains source. Cargo builds into a temporary target directory. The executable runs with the session workspace as its current directory, where it can read new inputs and write result files. This is the ordinary process working-directory mechanism on both local and SSH computers. The source copy and build directory can disappear after each invocation; the results remain in the workspace.

Find `source_revision`, `dependencies`, `lock_sha256`, `binary_sha256` and `stdout` in the invocation record. Expect `-20`. The revision identifies source and the binary digest identifies this build. A fresh build can have a different digest. No previous model transcript is needed by `invoke`.

**Checkpoint.** Explain why replay uses the journal while reuse starts with a Git commit. Try passing `HEAD` in place of the full ID. Why refuse a moving reference? Keep the directory for [long work and proof](04-long-work-and-proof.md).

[Rust companion · event parsing, lifetimes and Cargo](rust-companion-guide.md#lab-3)
