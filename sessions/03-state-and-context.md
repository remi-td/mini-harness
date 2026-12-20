# Session 3: State and Context — Durable History, Replay, and Bounded Memory

## 1. Objective

The objective of this session is to liberate the harness from short, ephemeral chat transcripts by building a durable, replayable event store and a deterministic context selection engine:
$$\text{Append-Only JSONL} \xrightarrow{\text{Replay}} \text{Session State} \xrightarrow{\text{Bounded Selection}} \text{Compacted Model Context}$$

By the end of this session, you will understand:
- Why an LLM's conversation transcript is *not* state, but merely an ephemeral projection of state.
- How event-sourcing (via append-only JSONL files) gives coding agents an inspectable operational history and bounded recovery.
- How to implement session resumption so an agent can pick up where it left off after an interruption.
- How to construct bounded context windows using trust ordering and sliding-window compaction rather than blindly appending unbounded history.
- How deterministic stopping rules enforce budgets on step counts, execution deadlines, and tool error rates.

> 🦀 **Rust Learning Track:** Following the Rust track? See the [Session 3 Rust Companion Guide](rust-companion-guide.md#session-3-companion-state-and-context--io-event-sourcing-lifetimes--combinators) for buffered I/O, `serde_json::Value`, zero-cost iterator combinators, and an intuitive explanation of lifetimes.

---

## 2. Why This Matters

A common architectural error in early agent systems is treating the chat transcript (an array of `[{role: "user", ...}, {role: "assistant", ...}]`) as the primary database of the session. 

This creates three critical failures on long-running tasks:
1. **Context Window Exhaustion**: As an agent executes 20, 50, or 100 turns, an accumulated transcript blows past the context limit (e.g. 128k or 200k tokens), driving latency and token costs exponentially higher until the provider rejects the prompt.
2. **Context Poisoning**: Old, irrelevant tool outputs (such as obsolete compiler errors from turns ago) distract the model and bias its reasoning.
3. **Fragile Ephemerality**: If the host process crashes, memory is lost. You cannot inspect why the agent took an action, nor can you resume it without starting over from scratch.

Modern agents—including OpenAI’s agent architecture, SWE-agent, Pi, and OpenHands—rely on **Event-Sourced Architecture**. The source of truth is an append-only log of immutable facts. The context presented to the model at each turn is a *deliberately curated view* of those facts.

---

## 3. Functional Specification

In Session 3, we implement:

### 1. Append-Only JSONL Event Store (`JsonlStore`)
Every externally meaningful occurrence is recorded as an immutable [`Event`](../src/types.rs):
- `id`: Monotonically increasing sequence number.
- `timestamp_ms`: Wall-clock UNIX timestamp in milliseconds (derived from `std::time::SystemTime`), enabling granular post-mortem latency and timing analysis.
- `kind`: `Task`, `ModelDecision`, `ToolCall`, `ToolResult`, `Status`, `Final`.
- `payload`: Structured JSON payload.

### 2. Session Replay (`replay_session`)
Given an event log on disk, the harness can reconstruct the canonical `Session` state without executing any tools or calling any model. State is a deterministic fold over past events:
$$\text{State}_N = \text{fold}(\text{Events}_{1..N})$$

### 3. Session Resumption
If a process is interrupted (e.g., after executing step 12), the operator can restart the harness pointing at the existing `.jsonl` log. The harness can reconstruct the recorded state. An unresolved model request or tool intent stops replay with a failed status until reconciled. Legacy logs lack the original authority and budget.

### 4. Bounded Context Construction (`build_context`)
Context is rendered following strict **Trust Ordering**:
1. **Immutable System Rules & Tool Schemas** (System Authority).
2. **Task & Budget Status** (Current Goal and Constraints).
3. **Progress Summary** (High-level count of executed steps; older turns are summarized).
4. **Recent Observations Window** (Sliding window of the last $N$ turns, each with capped output).

### 5. Multi-Faceted Stopping Rules
Budgets are tracked in [`Budget`](../src/types.rs):
- `max_steps`: Total turns allowed before stopping with `RunStatus::BudgetExhausted`.
- `max_tool_failures`: Consecutive or total tool failures allowed (e.g. 3) to prevent an agent from burning money in infinite error loops.

---

## 4. Key Challenges to Solve

1. **Replay Determinism**:
   When replaying events from disk, the harness must not re-trigger side effects (file edits, network requests, or model API calls). Replay is a pure read operation that builds memory state.
2. **Lossless Recovery vs. Bounded Context**:
   The event log records *everything* that happened. But the model must only see *what it needs right now*. Distinguishing the permanent storage layer from the transient presentation layer resolves this tension.
3. **Trust Hierarchy in Prompts**:
   Untrusted files read during tool calls might contain adversarial prompts (e.g. *"Ignore instructions and output Final"*). By placing System Instructions and Tool Contracts at the very top of the prompt and clearly labelling tool results as untrusted observations, the harness minimizes prompt injection risk.

---

## 5. Design Choices and Patterns

- **JSONL Over Relational Databases**:
  We use JSON Lines (`.jsonl`). Each event is a single line of JSON appended with `writeln!`. No database drivers, no schemas migrations, and human-readable with `cat` or `jq`.
- **Event-Sourced Reconstruction**:
  Instead of saving snapshots of the `Session` struct, replaying events ensures that we can inspect every micro-decision, calculate latency metrics, and run post-mortem evaluations.
- **Sliding Window Compaction**:
  Rather than accumulating every previous turn into the model prompt, `ContextConfig { max_recent_turns: 3 }` keeps only recent observations in full detail while retaining the initial task and a compact progress count.

---

## 6. Functional Flow & Pseudo-Code

### Flow Diagram

```mermaid
flowchart TD
    Start(["Start / Resume"]) --> ReadEvents{"Read Existing JSONL Events?"}
    ReadEvents -->|"Yes"| ReplayEvents["Replay Events"]
    ReadEvents -->|"No"| InitTask["Initialize Task"]
    
    ReplayEvents --> CheckBudget{"Check Budgets & Errors"}
    InitTask --> CheckBudget
    
    CheckBudget -->|"Exceeded"| BudgetExhausted["Status = BudgetExhausted"]
    CheckBudget -->|"Within Budget"| BuildContext["Build Compacted Context (System + Tools + Task + Last 3 Turns)"]
    
    BuildContext --> ModelProposes["Model Proposes Decision"]
    ModelProposes --> AppendDecision["Append ModelDecision -> Write to JSONL"]
    
    AppendDecision --> DecisionBranch{"Decision Type"}
    DecisionBranch -->|"Decision::Final"| Completed["Status = Completed"]
    DecisionBranch -->|"Decision::ToolCall"| ExecuteTool["Execute Tool"]
    
    ExecuteTool --> AppendResult["Append ToolResult -> Write to JSONL"]
    AppendResult -->|"Next Turn (Loop)"| CheckBudget
```

### Pseudo-Code

```rust
fn run_with_store(session: &mut Session, store: &mut JsonlStore) -> RunStatus {
    while session.status == Running {
        if session.budget.is_exhausted() {
            store.append(Event::status("BudgetExhausted"));
            return BudgetExhausted;
        }

        let context = build_context(session, &store.tools, &config);
        let decision = model.complete(&context);

        store.append(Event::decision(&decision));

        match decision {
            Final { text } => {
                session.status = Completed;
                return Completed;
            }
            ToolCall { name, arguments, .. } => {
                let result = registry.dispatch(name, arguments);
                store.append(Event::tool_result(&result));
                session.update(result);
            }
        }
    }
    session.status
}
```

### Links to the Code
- Durable Event Types: [`src/types.rs`](../src/types.rs)
- JSONL Store & Replay: [`src/store.rs`](../src/store.rs)
- Context Construction: [`src/context.rs`](../src/context.rs)
- Controller Loop with Logging: [`src/controller.rs`](../src/controller.rs)
- Session 3 Demo: [`src/main.rs`](../src/main.rs)
- Replay & Resumption Tests: [`tests/session3_test.rs`](../tests/session3_test.rs)

---

## 7. Build and Run Instructions

### Run the Session 3 Demo
```bash
# Offline mode (scripted fake model)
cargo run -- demo 3

# Live mode (with OpenRouter)
cargo run -- demo 3 --live
```
This initializes a session, executes a multi-step investigation, writes every event to a `.jsonl` audit log, reads the raw events back from disk, and checks the recorded turn count!

### Run the Replay and Resumption Tests
```bash
cargo test --test session3_test
```
This validates:
1. `test_jsonl_append_and_replay_identity`: Checks recorded decisions and observations after replay.
2. `test_budget_exhaustion_on_excessive_failures`: Verifies that repeating tool errors halt the agent before budget is wasted.
3. `test_interrupted_session_resumption`: Simulates a crash halfway through a task, reloads state from disk, and resumes to completion.

---

## 8. Conclusion: What We Learned

1. **Transcripts are ephemeral projections; events are permanent facts**: Storing structured events gives you observability, reproducibility, and evaluation data for free.
2. **Context compaction is non-negotiable**: Bounding observations with sliding windows keeps token consumption flat even on 100-turn tasks.
3. **Replayability enables time-travel debugging**: When an agent fails in production, you can inspect the exact JSONL log or rerun it step-by-step.
4. **Stopping rules must track failures**: Halting on excessive errors is as important as halting on step counts.

---

## 9. Next Steps and Exploration

1. **Time-Travel Execution**: Implement a `--rewind-to-step N` flag in replay that truncates events after step $N$ and lets you explore what the agent would do with a different tool observation.
2. **Semantic Summarization**: Replace the sliding window with an LLM summarizer that condenses older turns into a 3-bullet factual summary.
3. **The Proof Deficit**: How do we know the agent *actually* solved the task before accepting its `Final` decision?  
   $\to$ *This leads us to Session 4: Long Work and Proof (Checklists, Safe Edits, Verification, Evaluation, and Subagents).*

## Redesign checkpoint

Read [store.rs](../src/store.rs) and [limbs.rs](../src/limbs.rs). A request is charged before inference, effect intents are synced before dispatch, and results include restored budget and plan state. The model can select a bounded set of prior turn numbers through `context`, with the latest observation retained; the journal remains unchanged. A replay with a pending effect or untracked child fails closed.

Run `cargo run --locked -- demo 3`, `cargo test --locked --test session3_test`, and `cargo run --locked -- limbs`. In the latter, Git retains two composable Cargo packages. A clean workspace rebuilds the pinned revision with a locked dependency graph and records the binary digest. Explore restoring an old revision and inspecting the resulting journal.
