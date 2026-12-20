# The Minimal Modern AI Harness

**An ablated functional specification and four-part Rust curriculum**  
**Purpose:** teach a reader to build, inspect, and evaluate a real agentic harness in four 60–90 minute sessions.

## 1. The conclusion first

An agentic harness is **a durable control loop around a model and a bounded environment**. It gives a model a task and a limited action surface; turns its proposed action into a checked operation; returns an observation; records what happened; and stops under explicit rules.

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

The smallest useful harness therefore has seven responsibilities:

1. **Session state** — the task, run status, budgets, and history live outside the model.
2. **Context construction** — a bounded view of that state is supplied to the model.
3. **Decision protocol** — the model can either finish or request one typed tool.
4. **Tool contract and policy** — request names and arguments are validated; the capability set is deterministic.
5. **Agent computer** — tools operate on a named, constrained execution environment, not an ambient host.
6. **Observation and event record** — results are normalized, bounded, and appended to durable history.
7. **Controller and stopping rules** — the harness, not the model, owns retries, budgets, and termination.

Everything else is an optimization, a product feature, or a specialization.

## 2. What the word “harness” means—and what it does not

There is no single standards-body definition. Public documentation for Codex, Claude Code, Pi, SWE-agent, and OpenHands nevertheless converges on the same practical boundary: a runtime coordinates a model session, tools, state, and an execution environment. The model proposes; the harness governs and records; the environment performs effects.

| Thing | Job | Why it is not the harness by itself |
|---|---|---|
| LLM | Proposes text, plans, and tool calls | It has no enforceable authority or durable operational state.
| Tool | Performs one bounded operation | It does not select work, build context, or decide when to stop.
| Computer / sandbox | Supplies files, processes, identity, and network rules | It executes, but does not run the decision loop.
| CLI / IDE / web UI | Starts work and presents progress | It is a product surface, not the control system.
| Harness | Coordinates all four under deterministic limits | This is the object the course builds.

This is consistent with [OpenAI’s public agents architecture](https://developers.openai.com/api/docs/guides/agents-api/architecture), [Pi’s session and extension model](https://pi.dev/docs/latest/), [SWE-agent’s agent–computer interface](https://arxiv.org/abs/2405.15793), and [OpenHands’ controller/event architecture](https://docs.openhands.dev/sdk/).

## 3. Ablation: what survives Ockham’s razor

The table distinguishes what is essential to *be a harness* from what is valuable in mature products but unnecessary in the teaching core.

| Candidate feature | Verdict | Reason |
|---|---|---|
| Repeated model → action → observation loop | **Required** | Without feedback from the environment, this is a one-shot assistant, not an operational agent runtime. [ReAct](https://arxiv.org/abs/2210.03629) is the clearest research articulation. |
| Typed final/action decision | **Required** | The harness needs a machine-checkable boundary between a reply and an effect. Provider function calling or strict JSON is enough. |
| Small tool catalogue with schemas | **Required** | Tool use needs names, arguments, validation, and normal results. A giant shell is not a substitute. [Toolformer](https://proceedings.neurips.cc/paper/2023/hash/d842425e4bf79ba039352da0f658a906-Abstract-Conference.html) motivates explicit tool interfaces. |
| Deterministic allowlist/capability policy | **Required once effects exist** | Prompts are advice, not enforcement. The allowed surface must be code, not an operator following every low-level step. |
| A fixed agent computer or equivalent execution boundary | **Required for autonomous code/process work** | A tool surface alone cannot contain a buggy executor; a sandbox alone is too broad if it offers a generic shell. For read-only synthetic exercises, a fake computer suffices. |
| Durable event record | **Required for a modern, inspectable harness** | It enables debugging, evaluation, recovery, and evidence. JSONL is sufficient; a database is not. |
| Bounded context selection | **Required in practice** | Transcript accumulation fails on long work. The initial policy may be simple and deterministic. |
| Explicit budget and terminal states | **Required** | An LLM cannot be trusted to know when cost, time, or retries should end. |
| Planner model / plan-before-action ritual | **Optional** | A simple task needs no plan. For longer work, a typed checklist is useful durable state, but it is not a separate agent. |
| Interactive approval for each tool call | **Challenged / optional** | Useful for exceptional, high-impact changes; unsuitable as routine policy for unattended work. Use pre-authorized capabilities plus a bounded computer by default. |
| Free-form chain-of-thought logging | **Obsolete as a control mechanism** | It is neither a reliable state store nor evidence. Record decisions, tool calls, observations, and verified facts instead. |
| Memory, RAG, or skills | **Optional** | They improve reuse across tasks but add retrieval, provenance, and evaluation problems. The event log is the prerequisite. |
| MCP, hooks, plugins, IDE, web UI | **Optional integration** | They are extension/product interfaces, not the core loop. [MCP tools](https://modelcontextprotocol.io/specification/2025-06-18/server/tools) can be adapted after direct tools work. |
| Multi-agent manager, shared task board, worker pool | **Not needed** | More loops do not repair a weak loop. They add coordination, security, cancellation, and cost problems. |
| Self-invocation | **Optional tool** | A harness can launch itself with a bounded goal. That is sufficient delegation; it does not justify a special multi-agent subsystem. |
| Vector database, database, queue, microservices | **Remove** | They solve scale or product concerns, not the educational problem. One process and JSONL make causality visible. |

### Important qualification on “required”

“Required” means required by the point at which the agent is allowed to cause effects in a real environment. The first lesson intentionally substitutes a fake model and fake tools so the loop can be tested without credentials or risk. That is a faithful implementation technique, not a weaker conceptual design.

### What remains genuinely ambiguous

- **The word “harness.”** It is an industry term, not a standardized interface. Some products call the same boundary an agent runtime, controller, or orchestration layer. The course uses “harness” for the smallest end-to-end control loop.
- **How strong the computer boundary must be.** A local disposable worktree is enough to teach the contract; a container is appropriate for many code tasks; hostile code may require a microVM or VM. This is a threat-model decision, not a universal property of the loop.
- **When a final answer is sufficient.** A factual research task may end in a model response; a code-change task should require a test or artifact check. Completion policy is task-specific but must be explicit.
- **Whether a checklist pays for itself.** It usually does for multi-step or resumable work, but it can slow simple tasks. The spec makes it an optional state layer, evaluated against the task class.

## 4. The reduced functional specification

### 4.1 Operating model

One Rust binary runs one task session at a time. It has one model adapter, an in-process registry of direct tools, one JSONL history file, and one session-specific workspace/computer. Modules are logical boundaries, not services.

```text
micro-harness/
  controller       owns the loop and stopping rules
  state            owns typed session state and events
  context          renders a bounded model request
  model            converts one provider (or fake) response into a Decision
  tools            validates and dispatches direct tools
  computer         executes approved work in the session environment
  store            appends/replays JSONL events
  main             a small CLI
```

### 4.2 Canonical state

The model never owns canonical state. The transcript is an input artifact; the append-only event log is the source from which state can be reconstructed.

```rust
struct Session {
    id: SessionId,
    task: String,
    status: RunStatus, // Running | Completed | Failed | Cancelled | BudgetExhausted
    turn: u32,
    budget: Budget,    // max_steps, deadline, max_tool_failures
    computer: ComputerHandle,
}

enum Decision {
    Final { text: String },
    ToolCall { call_id: CallId, name: ToolName, arguments: Value },
}

struct ToolSpec {
    name: ToolName,
    input_schema: Value,
    capability: Capability,
}

struct ToolResult {
    call_id: CallId,
    outcome: Result<Observation, ToolError>,
    elapsed_ms: u64,
}

enum EventKind { Task, ModelDecision, ToolCall, ToolResult, Status, Final }
struct Event { id: EventId, kind: EventKind, payload: Value }
```

An event must describe an externally meaningful fact: a requested tool, a policy denial, an execution result, a status transition, or a final answer. It should not treat model self-description as proof that work happened.

### 4.3 The tool and computer boundary

Start with three direct tools:

```text
read_file(path, start_line?, end_line?) → text + truncation flag
search_text(query, path?)               → bounded matches
run_tests(target?)                      → exit code + bounded stdout/stderr
```

The tool registry supplies only the tools granted to the session. Arguments are validated before an executor receives them. Paths resolve below the workspace root; outputs have size limits; `run_tests` is a fixed allowlisted command in the first iteration—not a general shell.

For autonomous work, the workspace is a **session computer**: an ephemeral disposable working copy or container, fixed when the session begins. The model cannot choose its image, mounts, identity, network, or host. A suitable course target is `/work`, non-root, no ambient credentials, no egress, and CPU/memory/process/time/output limits. Containers are helpful isolation, not a universal security guarantee; use a VM/microVM when the threat model requires it. Anthropic’s [sandbox guide](https://platform.claude.com/docs/en/managed-agents/self-hosted-sandboxes) and [security guidance](https://platform.claude.com/docs/en/managed-agents/self-hosted-sandboxes-security) support this separation.

The two enforcement layers answer different questions:

| Layer | Enforces |
|---|---|
| Capability policy | Whether this session may invoke `read_file`, `run_tests`, or a bounded edit with these arguments. |
| Agent computer | What any permitted process can reach even if a tool has a defect. |

No per-call approval is part of the normal loop. A request outside the profile returns `capability_missing`; an operator changes the immutable profile for a later session if appropriate.

### 4.4 Controller algorithm

```rust
fn run(session: &mut Session) -> FinalResult {
    while session.status == Running {
        if session.budget.is_exhausted() {
            return stop(session, BudgetExhausted);
        }

        let request = build_context(session, load_recent_events(session));
        let decision = parse_decision(model.complete(request));
        append(ModelDecision(decision));

        match decision {
            Final { text } => return finish(session, text),
            ToolCall { call_id, name, arguments } => {
                let result = registry.lookup(name)
                    .and_then(|tool| validate(arguments, tool.input_schema))
                    .and_then(|call| policy.permit(session, tool, call))
                    .map_or_else(ToolResult::denied_or_invalid,
                                 |call| computer.execute(tool, call));
                append(ToolCall { call_id, name });
                append(ToolResult(result));
                session = replay_session_from_log();
            }
        }
    }
    stop(session, Failed)
}
```

The important invariant is not the exact syntax: the controller owns the loop, all effects flow through the policy and fixed computer, errors return as observations, and every transition is recorded.

### 4.5 Context policy

For each turn, render only:

1. immutable system/capability rules and available tools;
2. the task and current terminal/budget state;
3. a deterministic progress summary made from verified events;
4. recent relevant observations, each capped;
5. explicitly selected file excerpts.

Do not blindly replay an ever-growing transcript. Do not put untrusted file contents in a position of higher authority than the system policy. A repository map, semantic retrieval, and model-written summaries may come later. The lesson from [Aider’s repository map](https://aider.chat/docs/repomap.html) and [Pi compaction](https://pi.dev/docs/latest/compaction) is selection, not indiscriminate accumulation.

### 4.6 Completion and evidence

The model can propose a final response. The harness decides whether to accept it only under its terminal policy: for example, no active tool call, no exceeded budget, and—when the task declares it—a deterministic acceptance check such as a test exit code or expected artifact. This separation becomes more important as model horizons lengthen: longer runs need externally evidenced state, checkpoints, and resumption, not more micromanagement of each local thought.

## 5. Minimal extensions, deliberately deferred

### Typed checklist (useful, not fundamental)

For a task with several dependent steps, add a small durable checklist. It is an ordinary state update tool, not a planner agent and not a prerequisite to action.

```text
Pending → Running → Verified
                  ↘ Blocked / Failed
```

An item names an objective, an acceptance condition, and event references as evidence. Simple one- or two-action tasks use no plan at all. The checklist is worth teaching because it survives context compaction and makes long work inspectable; it is not the definition of an agent.

### Self-invocation (the whole sub-agent story)

If delegation is needed, expose spawn, status, join, and cancel. A worker thread executes the same controller with a new session, independent model, journal and workspace, inherited capabilities, and reserved steps. The parent receives the checked artifact on join.

This is cleaner than introducing a manager/worker framework. Start sequentially; add concurrency only for genuinely independent work. The relevant controls—budget inheritance, isolation, cancellation, and artifact validation—belong in the launch tool’s contract.

### Memory, skills, extensions, and UI

All are later layers over the same event-and-tool core. Build them only if evaluation shows a concrete need. The harness should remain understandable when they are removed.

## 6. Four sessions: read and code in 60–90 minutes each

Each session ends with a working, testable program. The code is intentionally staged so a learner encounters one new systems idea at a time.

| Session | Central question | Concepts learned | Function built | Evidence of completion |
|---|---|---|---|---|
| **1. The loop** | How does a model become an agent? | State machine; `decide → act → observe`; typed decisions; deterministic tests; model versus harness roles. | A Rust CLI with a **fake model** and fake `read_file`: it performs `task → tool call → observation → final`. | A unit test replays a predefined trajectory and proves the controller, not the model, drove the turns. |
| **2. The action boundary** | How does an agent act without getting arbitrary authority? | Tool schemas; validation; normalization of errors; capability allowlist; policy versus prompt; agent computer as an execution boundary. | Real `read_file`, `search_text`, and fixed `run_tests` tools, rooted in a disposable `/work`; return `capability_missing` for absent tools. | Tests reject `../../` traversal, malformed arguments, arbitrary commands, and a denied capability; normal tool output is bounded. |
| **3. State and context** | How can an agent work beyond one short transcript? | Append-only events; replay; context selection; trust ordering; budgets, retries, and resumability; evidence versus self-report. | JSONL event store, `replay_session`, fixed or model-selected context view, step/failure limits, and refuse unresolved effects. | A fixture demonstrates the same outcome before/after replay and deterministic stop after budget exhaustion. |
| **4. Long work and proof** | How does a harness manage a multi-step task without micromanaging the model? | Typed checklist as optional state; acceptance conditions; external verification; safe bounded edits; evaluation; self-invocation as delegation. | `update_plan` plus one bounded `edit_file` tool and test-after-edit acceptance; a 10-task local evaluation runner. Add concurrent child controllers and demonstrate pinned package retention. | The agent completes a small bug fix only when diff + test evidence verify it; the evaluation report exposes pass rate, tool count, denials, and failures. |

### Session 1 — The loop (75 minutes)

**Build:** `Session`, `Decision`, `FakeModel`, one fake tool, and `controller::run`.

**Key lessons:** An LLM call is not an agent. The loop, observation, and terminal condition are. A fake model is an advantage: it makes the control flow completely testable before any API or prompt concerns obscure it.

**Suggested exercise:** Modify the fake model to emit malformed JSON. Make the parser return a visible error event rather than crash.

**Reading:** [ReAct](https://arxiv.org/abs/2210.03629), [Mini-SWE-agent](https://github.com/SWE-agent/mini-swe-agent).

### Session 2 — The action boundary (90 minutes)

**Build:** `ToolSpec`, argument validation, registry, `Capability`, workspace path checks, and the small local computer adapter.

**Key lessons:** Tools are an API, not prose. The harness enforces authority through its available tools *and* its computer boundary. Routine human approval is not a scalable policy engine.

**Suggested exercise:** Attempt a path escape and an unsupported `shell` call; keep both in the trajectory as denied observations.

**Reading:** [SWE-agent](https://arxiv.org/abs/2405.15793), [Anthropic sandbox security](https://platform.claude.com/docs/en/managed-agents/self-hosted-sandboxes-security), [MCP tool schema](https://modelcontextprotocol.io/specification/2025-06-18/server/tools).

### Session 3 — State and context (75 minutes)

**Build:** JSONL `Event` append/replay, fixed context renderer, progress summary, output caps, and stopping rules.

**Key lessons:** The transcript is not state; it is one rendering of state. Durable, bounded events make an agent inspectable and resumable. Context is selected evidence, not all accumulated text.

**Suggested exercise:** Interrupt a run after `run_tests`; rebuild its session from JSONL and continue with precisely the same next context.

**Reading:** [Pi sessions](https://pi.dev/docs/latest/sessions), [Pi compaction](https://pi.dev/docs/latest/compaction), [OpenHands SDK](https://docs.openhands.dev/sdk/).

### Session 4 — Long work and proof (90 minutes)

**Build:** optional typed plan state, `edit_file` restricted to `/work`, diff artifact, fixed test-after-edit, and a small local evaluation suite.

**Key lessons:** Planning is useful external coordination state, not magical cognition. Completion should be evidenced by the environment. Longer-horizon models reduce the need for scripted chains but increase the need for checkpoints, resource governance, and verification.

**Suggested exercise:** Have the same harness launch a child session to investigate a failing test, then require the parent to verify the child’s returned artifact before editing. This is a stretch exercise, not a new architecture.

**Reading:** [OpenAI’s agents architecture](https://developers.openai.com/api/docs/guides/agents-api/architecture), [Claude Code subagents](https://code.claude.com/docs/en/sub-agents), [Aider repository map](https://aider.chat/docs/repomap.html).

## 7. What a learner has after four sessions

They have not recreated Codex or Claude Code. They have a smaller and more valuable thing: a complete, visible causal chain from task to model decision to bounded effect to recorded evidence. They can then recognize mature-harness additions—MCP, memory, IDE integration, browser use, background work, parallel agents—as consciously chosen layers rather than mysterious ingredients.

## 8. Reference map

| Topic | Primary reference |
|---|---|
| Agent loop | [ReAct](https://arxiv.org/abs/2210.03629) |
| Tool interfaces | [Toolformer](https://proceedings.neurips.cc/paper/2023/hash/d842425e4bf79ba039352da0f658a906-Abstract-Conference.html), [MCP tools specification](https://modelcontextprotocol.io/specification/2025-06-18/server/tools) |
| Agent–computer interface | [SWE-agent](https://arxiv.org/abs/2405.15793) |
| Sessionful harness architecture | [OpenAI agents architecture](https://developers.openai.com/api/docs/guides/agents-api/architecture), [Pi documentation](https://pi.dev/docs/latest/) |
| Sandboxing | [Anthropic self-hosted sandboxes](https://platform.claude.com/docs/en/managed-agents/self-hosted-sandboxes), [security model](https://platform.claude.com/docs/en/managed-agents/self-hosted-sandboxes-security) |
| Event/controller architecture | [OpenHands SDK](https://docs.openhands.dev/sdk/) |
| Context selection | [Aider repository map](https://aider.chat/docs/repomap.html), [Pi compaction](https://pi.dev/docs/latest/compaction) |
| Delegation as an extension | [Claude Code subagents](https://code.claude.com/docs/en/sub-agents) |

## 9. One-sentence specification

> Build a sessionful Rust program that presents a model with bounded task context and a small typed capability catalogue, validates each requested effect, executes only within a pre-provisioned computer, records normalized observations durably, and terminates under explicit budget and evidence rules.

## Revised architecture and acceptance

See [redesign.md](redesign.md) for the revised milestone gates and empirical pilot. Session and computer lifetimes are independent of durable capability revisions. Session 1 adds structured message requests and usage, Session 2 bounds process execution and supports a pre-provisioned SSH worker, Session 3 journals charged requests and effect intents and materializes retained Git source, and Session 4 demonstrates recursive concurrent workers, explicit artifact checks, and pinned frozen invocation. Local fixtures use trusted code; remote isolation must be supplied by the administrator.
