# Mini-Harness functional specification

A session turns an objective into a sequence of checked effects and observations. Bind authority at creation. Let the model choose strategy during execution. Keep evidence outside the mutable workspace.

The [architecture map and curriculum](README.md) introduce the four labs. This document describes the operating contract. [Worker and pilot notes](redesign.md) cover the replaceable provider and infrastructure.

## What the controller owns

| State | Owner and lifetime |
|---|---|
| Model identity, grants, computer, acceptance criteria, deadline and optional pinned revision | The caller supplies the initial configuration. The controller binds it to a session. |
| Task, counters, model decisions, observations and outcomes | One [session](src/types.rs) with an optional [JSONL journal](src/store.rs) |
| Plan, selected turns and summaries | The model can change this working view. Accumulation is the default. Historical observations remain retrievable. |
| Actual usage, estimates and reservations | The controller accounts for the session tree and enforces the authorised limits before inference. |
| Termination and verification | The loop records its reason for stopping. A trusted verifier independently records the artifact outcome. |
| Workspace files and processes | One assigned [computer](src/computer.rs). Child workspaces are disposable. |
| Retained package source and lockfile | The controller publishes to a separate bare Git repository. The operator owns backup and retention. |

A caller implementing a model, verifier or tool in Rust is trusted application code. The untrusted inputs are decisions, file contents, child contributions and program output. The example uses ordinary filesystem permissions and one trusted controller. It provides no tamper-proof storage.

## One decision cycle

[`Driver::drive`](src/controller.rs) is the common path. `run` supplies an in-memory teaching callback. `run_with_store` adds a journal to a trusted fixture callback. `run_with_verification` binds a real workspace, tool grants and optional task checks. Package development and reuse supply their own narrow handlers.

1. Refuse mismatched history or settings. Bind the initial state and absolute deadline. Stop on cancellation, exhausted resource allocation, provider context rejection or an explicitly configured emergency limit.
2. Build [role-separated messages](src/context.rs). Acquire an inference slot, reserve shared resources and persist `model_request` before invoking [`Model::complete`](src/model.rs). Settle the reservation against reported usage and preserve unknown charges. Release the slot before any join.
3. Record the decision. For an action, sync its `tool_call` intent before dispatch. The intent records an attempt. A later `tool_result` may report denial, validation failure, an observed result or an unresolved effect.
4. For a final proposal, check children and any enabled interactive acceptance gate. A rejection preserves the proposal and supplies feedback. After termination, independently verify trusted acceptance criteria where safe. The live CLI optionally compares a workspace file to an operator-owned reference.
5. Return observations to the next turn. The default live session has a 120-second deadline and an emergency request ceiling of 256. Optional token, expenditure, context and failure limits are configurable. Model requests, commands and SSH have additional timeouts. Cancellation is cooperative and a blocking operation can delay shutdown.

A malformed response or transport error consumes a request. Recoverable errors become feedback. Configuration failure, exhausted fake scripts, failed required persistence and unresolved effects stop execution. Unknown provider usage retains an estimated reservation. Steps bound request counts. The ordinary session-tree meter reuses the reservation principle from the optional paid pilot’s cross-process ledger.

## Allowed effects

The [registry](src/tools.rs) advertises a narrowed native catalogue. Legacy file and search names remain accepted as input aliases. The dispatcher checks the underlying operation independently. Arguments have operation-specific checks. This is a small explicit contract, without a general JSON Schema interpreter.

- File reads, lists, writes and unique edits resolve against a fixed workspace. Search skips symlinks, unreadable content and oversized files. Display limits are separate from accepted file sizes.
- Run passes argument values to a fixed Cargo command. Tests also execute project code. Both require trusted local inputs or a provisioned worker. The live CLI exposes these executable workspace grants only with SSH.
- Context changes only the observation projection. A model-proposed checklist can be replaced without affecting acceptance. No planning step is mandatory.
- Delegation permits at most four launches per parent to depth three. Up to four inferences overlap in one tree. A child receives a subset of grants, the inherited deadline, optional files and reserved requests. Its inference consumes the same root token and monetary allocations. Children work locally without Cargo execution or publication. Failures are counted per session. A parent can join, integrate or cancel. Cleanup signals and joins remaining children, returning unused request reservations when their consumption is known.
- Publication uses the ordinary [Cargo and Git mechanism](src/limbs.rs). A candidate needs permission to morph and execute, a known base, package tests and independent examples. A frozen session has a full commit ID and publication is denied. Delegation has a separate grant. Scratch execution has its own optional remote worker.

## Recovery contract

A version 2 task header is followed by sequential, newline-terminated JSON records with a single locked writer. Successful writes are synced. If storage fails, the live run fails and the last durable prefix determines what can be reconstructed.

[Replay](src/store.rs) requires the recorded request charge, decision, intent and correlated result in order. A proposal alone cannot complete a session. An interrupted request, intent, final check, ambiguous effect or interrupted delegation tree is unsafe to continue. Consult the external system before starting another run. Old formats can be read with `JsonlStore::read_events`. They do not authorize a version 2 continuation.

A running prefix between complete turns may continue through the same Rust entry point with matching model, session, deadline, workspace and grants. Preserve the actual files and worker assignment independently. A path or SSH alias cannot establish that its contents are unchanged. Replay reconstructs the recorded native call metadata. Provider-private state, a fake queue, processes and prior effects have separate lifetimes. [The resumption test](tests/session3_test.rs) supplies the remaining script explicitly.

## Acceptance and scope

The four [lesson guides](sessions/01-the-loop.md) progress from deterministic turns to bounded effects, replay and portable source, then parallel work and proof. `cargo test --locked` exercises these contracts. `cargo run --locked -- eval` checks ten scripted scenarios. `limbs` and `reuse` exercise a single six-file package family with a path dependency and signed integer interface.

Keep optional infrastructure outside the loop. A planner agent, retrieval index, tool server, distributed scheduler and automated evolution system are unnecessary for these examples. Evidence for better generalization, cost or reliability requires the separate pilot protocol.

## Further reading

The original curriculum drew on [ReAct](https://arxiv.org/abs/2210.03629) for reasoning and action, [SWE-agent](https://arxiv.org/abs/2405.15793) for the action interface and [Pi](https://pi.dev/docs/latest/) for session and context design.
