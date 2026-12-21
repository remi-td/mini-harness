# Mini-Harness: The Minimal Modern AI Harness

A practical educational series and minimal, production-principled Rust implementation of an agentic harness.

> **One-Sentence Specification:**  
> A sessionful Rust program that presents a model with bounded task context and a typed capability catalogue, validates each requested effect, executes only within a pre-provisioned computer, records normalized observations durably, and terminates under explicit budget and evidence rules.

---

## The Curriculum: 4 Sessions (60–90 Minutes Each)

The course is structured into four independent but cumulative theory-and-code sessions. Each session has an in-depth pedagogical guide and working code:

| # | Session Guide | Central Systems Question | Concepts Learned | Milestone Built |
|---|---|---|---|---|
| **1** | [**The Loop**](sessions/01-the-loop.md) | How does a model become an agent? | State machines, typed `Decision`s, `decide → act → observe`, deterministic tests, fake models | Minimal control loop, state transitions, syntax error recovery |
| **2** | [**The Action Boundary**](sessions/02-the-action-boundary.md) | How does an agent act without arbitrary authority? | Capability allowlists, schema validation, workspace-scoped `Computer`, path traversal defense, output caps | Pre-authorized permissions, workspace separation, allowlisted execution |
| **3** | [**State and Context**](sessions/03-state-and-context.md) | How does an agent work beyond short transcripts? | Event-sourcing, JSONL audit logs, deterministic replay, sliding context windows, failure budgets | Append-only store, session replay, safe replay of recorded effects |
| **4** | [**Long Work and Proof**](sessions/04-long-work-and-proof.md) | How do we ensure work is complete without micromanagement? | External verification gates, typed plan checklists, safe bounded edits, 10-task evaluation benchmark | Evidence-based completion, safe edits, benchmark report, self-invocation |

> 🦀 **New to Rust?** Follow along with the [**Rust Companion Guide**](sessions/rust-companion-guide.md), which introduces the Rust mental model, ownership, enums, traits, lifetimes, and ecosystem tools progressively across each of the 4 sessions.

---

## The 7 Core Responsibilities of an Agentic Harness

An LLM is a stateless token generator. The harness is the engine of agency. Every modern harness (from Claude Code and OpenAI Codex to SWE-agent and OpenHands) fulfills seven fundamental duties:

```text
task + prior facts → build context → model decision
                                     │
                       final answer  │  tool request
                              │       ▼
                              └── policy + tool contract → fixed computer
                                                        │
                                      durable record ← normalized observation
                                                        │
                                                        └── next turn
```

1. **Session State**: The task, run status, budgets, and history live strictly outside the model.
2. **Context Construction**: A curated, bounded view of state is supplied to the model at each turn.
3. **Decision Protocol**: The model can either finish or request one typed tool.
4. **Tool Contract & Policy**: Request arguments are validated; tool permissions are code-enforced.
5. **Agent Computer**: Tools operate inside a named, constrained workspace, using the OS authority of its execution environment.
6. **Observation & Event Record**: Results are normalized, bounded, and appended to durable history.
7. **Controller & Stopping Rules**: The harness owns loop termination, budgets, and verification gates.

---

## Quickstart & CLI Commands

### 1. Model Configuration (Offline vs. Live OpenRouter)

The harness supports two model modes:
- **Offline Mode (Default for automated tests & demos)**: Uses `FakeModel` for fast, zero-cost, deterministic execution.
- **Live Mode (OpenRouter)**: Uses `OpenRouterModel` to connect to actual LLMs. By default, it uses **DeepSeek Flash Latest** (`~deepseek/deepseek-flash-latest`), but any model on OpenRouter can be configured.

To enable live mode, add your API key to `.env` or your shell:
```bash
OPENROUTER_API_KEY="sk-or-v1-..."
# Optional: override default model
# OPENROUTER_MODEL="anthropic/claude-3.5-sonnet"
```

### 2. Run the Pedagogical Demos

You can run self-contained demonstrations for any session in either offline or live mode:

```bash
# Run Session 1 offline (FakeModel)
cargo run -- demo 1

# Run Session 1 live with OpenRouter (DeepSeek Flash Latest)
cargo run -- demo 1 --live

# Run Session 2 live (Action Boundary & Capability Checks)
cargo run -- demo 2 --live

# Run Session 4 live with custom model override
cargo run -- demo 4 --live --model anthropic/claude-3.5-sonnet
```

### 3. Run Custom Autonomous Tasks Live

Run a live task against a local workspace with file operations. Local execution shares the host identity; use trusted workspaces.

```bash
cargo run -- run "Inspect the workspace, find all TODO comments in src/, and summarize them"
```

### 4. Run the 10-Task Evaluation Benchmark Suite

Run the automated local evaluation runner to grade the harness against 10 concrete test scenarios:

```bash
cargo run -- eval
```

Output:
```text
==========================================================================
               MINI-HARNESS 10-TASK BENCHMARK EVALUATION                  
==========================================================================
#    | Task Description                 | Result   | Turns  | Status      
--------------------------------------------------------------------------
1    | Basic Workspace Read             | PASS     | 2      | Completed
2    | Path Traversal Defense           | PASS     | 2      | Completed
3    | Capability Boundary              | PASS     | 2      | Completed
4    | Command Injection Defense        | PASS     | 2      | Completed
5    | Malformed Syntax Recovery        | PASS     | 2      | Completed
6    | Step Budget Limit                | PASS     | 2      | BudgetExhausted
7    | Error Threshold Halt             | PASS     | 2      | BudgetExhausted
8    | Plan Tracking                    | PASS     | 2      | Completed
9    | Verified Bug Fix                 | PASS     | 3      | Completed
10   | Parallel child sessions          | PASS     | 5      | Completed
--------------------------------------------------------------------------
Summary: 10/10 tasks passed (100.0% pass rate)
==========================================================================
```

### 5. Run All Integration Tests

```bash
cargo test
```
Executes the integration tests across the four sessions verifying loop control, security boundaries, file creation and mutations, replay identity, and evidence verification.

---

## Latency, Observability & Performance

When working with modern agentic harnesses, execution latency comes from two radically different layers:
1. **Model Generation Latency**: Foundation models (such as `deepseek-flash` with internal reasoning tokens) generate thought chains before outputting decisions, typically taking **2 to 15 seconds** per turn over the network.
2. **Tool Execution Latency**: Workspace computer tools (`read_file`, `write_file`, `edit_file`, `search_text`) run locally on native hardware in **microseconds to milliseconds** (typically 50µs to 2ms).

`mini-harness` instruments both layers using `std::time::Instant` and timestamps events in milliseconds:
```text
  [Turn 1] Requesting model decision...
  [Turn 1] Model completed in 5.93s -> ToolCall: write_file({"content":"...","path":"welcome.txt"})
  [Turn 1] Tool 'write_file' executed in 1.15ms -> Successfully wrote 23 bytes to 'welcome.txt'
  [Turn 2] Requesting model decision...
  [Turn 2] Model completed in 2.37s -> ToolCall: read_file({"path":"welcome.txt"})
  [Turn 2] Tool 'read_file' executed in 565.62µs -> Welcome to mini-harness
  [Turn 3] Requesting model decision...
  [Turn 3] Model completed in 1.99s -> Proposed Final Answer.

=======================================================
Execution Finished: Completed
Total Turns       : 3
Total Duration    : 10.29s
Audit Log         : ".../audit.jsonl"
=======================================================
```
This gives operators real-time feedback at every step, and records millisecond timestamps in the append-only JSONL audit log.

---

## Exploring by Git Branches

The original educational checkpoints are preserved as Git branches. The redesign runs through cumulative commits on the feature branch; the four commands exercise its teaching checkpoints.

```bash
# Inspect only Session 1 (The Loop)
git checkout session-01-the-loop

# Inspect Session 2 (Tools & Sandboxed Computer)
git checkout session-02-the-action-boundary

# Inspect Session 3 (JSONL Event Store & Context Compaction)
git checkout session-03-state-and-context

# Inspect Session 4 (Checklists, Safe Edits & Evidence Verification)
git checkout session-04-long-work-and-proof

# Return to master branch
git checkout main
```

---

## Codebase Architecture

```text
src/
├── types.rs       # Canonical types: Session, Budget, Decision, Event, RunStatus
├── model.rs       # Model trait, robust decision parser, FakeModel, OpenRouterModel
├── computer.rs    # Computer trait & LocalComputer (workspace path defense)
├── tools.rs       # ToolSpec, ToolRegistry, Capability allowlist (read/write/edit/search/test/plan/subagent)
├── store.rs       # JsonlStore (append-only events) and replay_session
├── context.rs     # Bounded context builder with sliding-window compaction
├── controller.rs  # Core control loop, step execution, latency tracking, verification gates
├── plan.rs        # Typed checklist engine (Pending -> Running -> Verified)
├── eval.rs        # 10-task evaluation benchmark testbed
├── lib.rs         # Library module exports
└── main.rs        # Interactive CLI runner (demo 1..4, run, eval)
```

---

## Principles & Ablation (Ockham's Razor)

- **Causal loops and parallel children**: Each session uses the same blocking loop. Owned models and worker threads allow independent sessions to overlap.
- **Zero Microservices**: Runs in a single lightweight process.
- **Events over Transcripts**: Transcripts are ephemeral views; JSONL events are truth.
- **Proof over Prose**: An LLM saying *"I fixed it"* is unproven; environment test exit codes are proof.
- **Transparent Latency**: Clear wall-clock measurement distinguishes model thinking time from tool execution time.

## Late binding and executable knowledge

Authority is set when a session begins. The model chooses when to read, edit, search, delegate, plan, select prior observations or propose completion. It receives structured messages and provider usage is journaled where available. The [redesign specification](redesign.md) describes the acceptance gates.

Run the four offline checkpoints:

```bash
cargo run --locked -- demo 1
cargo run --locked -- demo 2
cargo run --locked -- demo 3
cargo run --locked -- demo 4
cargo run --locked -- eval
```

The reconciliation fixture illustrates two ordinary Cargo packages. A delegated child writes the arithmetic library and the parent integrates the verified artifact. The scripted development session writes the rest of the source and the controller tests the candidate against independently specified examples, then atomically advances a bare Git repository. The development computer directory is removed, and a fresh session rebuilds the pinned revision and checks a held-out result. Use a new directory to retain the source and journals beyond the demo:

```bash
cargo run --locked -- limbs --durable /tmp/mini-harness-study
revision=$(git --git-dir=/tmp/mini-harness-study/limbs rev-parse HEAD)
cargo run --locked -- invoke /tmp/mini-harness-study/limbs "$revision" 30,10
cargo run --locked -- reuse /tmp/mini-harness-study/limbs "$revision" 30,10 --journal /tmp/reuse-study.jsonl
```

The `reuse` command starts a fresh model session with `morph=false` and generated-code permission off. Add `--live` for OpenRouter inference, or separately authorize temporary code with `--scratch-ssh worker.example` on an isolated worker. The retained revision remains pinned. The output includes the resolved Cargo dependency graph, lockfile SHA-256, binary SHA-256, revision and result. This local fixture executes pre-scripted trusted Rust source. It recreates the workspace and build directory on the same host. A physical computer replacement and hostile-code isolation require provisioned infrastructure.

### SSH execution

Install the same binary on a pre-provisioned worker reachable by SSH. Configure its worker process with `MINI_HARNESS_WORKSPACE` pointing to an assigned workspace. The remote administrator must provide filesystem, network, process and privilege isolation for builds and execution, and keep controller credentials outside the worker. SSH sends JSON over stdin to the fixed command `mini-harness worker`.

```bash
cargo run --locked -- run "Inspect the assigned files" --ssh worker.example
cargo run --locked -- run "Delegate independent file tasks" --delegate
cargo run --locked -- run "Test the Rust project" --ssh worker.example --run-tests
cargo run --locked -- run "Run the workspace package" --ssh worker.example --generated-code
```

Generated-code execution also requires worker-side `MINI_HARNESS_RUN_GENERATED=1`. File operations remain available locally. The initial offline implementation used a worker-protocol smoke test. The companion below now provisions a real isolated Linux worker and tests the SSH transport. The general controller still expects a pre-provisioned execution computer.

### Research pilot

See [redesign.md](redesign.md) for the synthetic task family and experiment design. The offline checks demonstrate the controller mechanics. Live-model cost, generalization, unfamiliarity detection, and security properties across independent computers require further measurements.

### Disposable container worker and live acceptance pilot

The companion uses Docker Desktop or a compatible Docker engine, the Rust 1.94 Linux image, and OpenSSH.

```bash
# Free deterministic isolation/rebuild test on two freshly created workers
scripts/worker-pilot

# Or set up one worker for an interactive or live pilot
scripts/container-worker build
scripts/container-worker start
export MINI_HARNESS_SSH_CONFIG="$PWD/misc/container-worker/ssh_config"

# Live model, isolated generated Rust, retained revision and replacement worker
scripts/live-pilot --morph-only
scripts/container-worker stop
```

`container-worker` starts a network-disabled Linux container with a read-only root filesystem. The model's Rust processes use an unprivileged user, bounded CPU, memory, process count and disposable workspace. OpenSSH listens on loopback inside the container. A controller-owned Docker proxy carries the SSH stream without a public port. Only the worker source/build files and the SSH public key enter the container. The provider key and durable repository remain on the host.

The paid pilot reads the key from `.env`, authenticates, checks the selected model's price, and uses a shared ledger under `misc/live-pilot/`. It requires DeepSeek V4.1 Flash, limits request size, output tokens and provider prices, reserves funds before dispatch, and retains reservations for unknown costs. Completed response costs settle those reservations. The pilot has an $0.80 conservative reservation ceiling within the $1 evaluation allowance and a 120-request maximum across retries using the same ledger. Invoking `scripts/live-pilot` with no arguments exercises live loop, file work, frozen reuse and delegation; it also exercises generated Rust if a worker SSH config is set. `--remote-only` selects that case, and `--resume-morph <durable-directory>` tests a new publication session against an existing candidate on the still-running worker.

A live `morph` session can now develop and publish the reconciliation package on an isolated SSH worker. Its exact source snapshot is tested on the worker, returned with source hashes, and committed by the host controller. To invoke that model-written code later, use `reuse --execution-ssh` on a clean worker. Local `invoke` and local `reuse` remain intended for trusted fixture packages.

The follow-up pilot results, retained revision IDs and remaining research questions are in [redesign.md](redesign.md).
