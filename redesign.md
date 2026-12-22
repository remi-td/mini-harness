# Workers, experiments and historical results

Read the [operating contract](ai-harness-functional-spec-and-curriculum.md) for the stable loop and [Lab 3](sessions/03-state-and-context.md) for offline retention. This page covers optional infrastructure. The historical results below were recorded before the final review.

## Pre-provisioned SSH execution

Install the same binary on the worker. Assign `MINI_HARNESS_WORKSPACE` and explicitly enable `MINI_HARNESS_RUN_GENERATED=1` only on a worker authorized for Cargo execution, including tests and package validation. The controller sends one JSON request on stdin to `mini-harness worker`. Use a dedicated account, verified host keys and a disposable workspace. Keep controller credentials, policy, journals and durable Git storage off the worker.

For a local Docker engine with OpenSSH, [worker-pilot](scripts/worker-pilot) builds the supplied image, provisions two successive containers and runs the ignored worker test on each. It generates local worker keys in ignored storage. It needs no model account. Image pulls and compilation can require network access.

```sh
scripts/worker-pilot
```

For manual use, build and start a fresh disposable worker. Use these commands only with your own isolated worker. The two `run` examples make paid requests.

```sh
scripts/container-worker build
scripts/container-worker start
export MINI_HARNESS_SSH_CONFIG="$PWD/misc/container-worker/ssh_config"
cargo run --locked -- run "Inspect the assigned files" --ssh mini-harness-worker
cargo run --locked -- run "Run the workspace package" --ssh mini-harness-worker --generated-code
scripts/container-worker stop
```

The second example requires a workspace package with a lockfile. `--run-tests` separately grants Cargo test execution. Either command can run arbitrary project code. The scripts use a network-disabled Linux container, a read-only root filesystem, a non-root worker, tmpfs and CPU, memory and process limits. The Docker proxy carries SSH to a loopback listener. See the [launcher](scripts/container-worker) and [worker configuration](scripts/worker/sshd_config).

The controller process supervises local Unix process groups, caps streams and stops on an ambiguous SSH outcome. A remote process may outlive a disconnected client. Retire a worker after such a failure. The worker and generated code share an account. Their reported results are evidence from that environment, without independent attestation against a hostile program. Use fresh workers for retained execution. Do not mix scratch and retained execution on the same machine, including through different SSH aliases.

## Retention with a live model

The historical reconciliation lesson command `morph` needs a running, clean, isolated worker and a configured provider. Its task describes the fixture and independent checks. The ordinary package mechanism can now retain arbitrary Cargo source trees. For other tasks, use the [ordinary run command with limbs](README.md#ordinary-sessions-with-retained-packages). The controller checks hashes and publishes the snapshot under a Git lease. Repeating the lesson command with the same directory starts a new session against files still on the assigned worker. Ordinary sessions can inspect or check out a pinned revision on a fresh worker.

```sh
study=$(mktemp -d)
cargo run --locked -- morph --durable "$study" --ssh mini-harness-worker
repo="$study/limbs"
rev=$(git --git-dir="$repo" rev-parse HEAD)
# Replace only your own disposable development container.
scripts/container-worker stop
scripts/container-worker start
cargo run --locked -- reuse "$repo" "$rev" 35,10 --journal "$study/held-out.jsonl" --execution-ssh mini-harness-worker
scripts/container-worker stop
```

The last model is scripted unless `--live` is supplied. For model-written packages, always choose isolated execution. Local `invoke` and the local default of `reuse` assume trusted code. A second isolated `--scratch-ssh` worker grants temporary file creation and package execution. It cannot change the controller's pinned revision.

## Provider and pilot limits

The adapter uses the provider ID configured by `--model`, `OPENROUTER_MODEL` or its default `~deepseek/deepseek-flash-latest`. It sends one native function request at a time when tools are advertised. Ordinary requests request up to 4,096 output tokens and have a timeout up to 90 seconds bounded by the session deadline. The controller optionally enforces a conservative context allowance using serialized request bytes plus output allowance. The provider enforces actual context limits and the adapter terminates the loop on a context-limit rejection. The legacy pilot retains its smaller request bound. A missing cost or token count means unknown.

[The paid pilot](scripts/live-pilot) reads the key from a private `.env`, checks the selected route price and shares a locked ledger under ignored `misc/live-pilot/`. It requires `deepseek/deepseek-v4.1-flash`. The ledger caps outstanding reservations plus settled costs at a conservative $0.80 before dispatch and limits requests to 120 across runs. Unknown charges retain their reservations. Pilot requests use 32 KiB and 2,048 output tokens. These settings apply to the legacy pilot across independent processes. Ordinary sessions now share synchronized resource accounting within a session tree and can explicitly cap total estimated token and monetary consumption. Unknown reports retain reservations and provider price controls reduce exposure. Check current authorization and remaining budget before any paid experiment.

`scripts/live-pilot` runs the live loop, file work, frozen reuse and delegation cases. Setting the SSH config adds the remote case. `--remote-only` selects generated code. `--morph-only` and `--resume-morph <durable-directory>` also stop and replace the configured disposable worker. Never use these scripts against shared infrastructure.

## Experiment protocol

Use signed integer cents with discrepancy equal to actual minus expected. Development checks are `10,15 → 5`, `10,10 → 0` and `-20,-10 → 10`. Reserve `-10,-15 → -5` and `30,10 → -20` for fresh sessions. These public examples are regression checks. Prepare new hidden cases before assessing generalization.

For empirical research, freeze model and provider versions, harness commit, package revision, OS isolation configuration, toolchain, input fixtures, validation examples, pricing date, and per-run budgets. Prepare hidden acceptance cases before development. Repeat each case across the arms below with comparable total resource allowances and record all failures.

| Arm | Prior knowledge and authority |
|---|---|
| A | Fresh stateless controller with no acquired assets |
| B | Bounded instruction notes from the development set |
| C | Morphable packages and verified publication |
| D | Pinned packages, frozen publication, separately authorized scratch execution |
| E | Same pinned packages with temporary code disabled |
| F | Equivalent pre-provisioned Freehand comparison |

Include known task families, unseen signed values, changed formats, and an unrelated family. Compare sequential and concurrent execution under equal step caps, fixed context against model-selected context, and clean replacement computers. Record correctness, provider usage (unknown where absent), actual billed costs, development and maintenance effort, latency, failures, revision changes and tool activity. Test whether familiar-task savings cover development and upkeep; test unfamiliarity detection on independently labeled changed cases, including false positives and false negatives.

## Observed offline acceptance results (20 December 2026)

| Command | Actual result |
|---|---|
| Baseline `cargo test --locked` | 17 integration tests passed |
| Baseline `cargo run --locked -- eval` | 10/10 passed, including the former simulated delegation |
| Redesigned `cargo test --locked` | 27 integration tests passed, including 10 new invariant tests |
| Redesigned `cargo run --locked -- eval` | 10/10 passed; one measured child overlap was 241 ms |
| `cargo run --locked -- demo 1` through `demo 4` | All four exited successfully |
| `cargo run --locked -- limbs --durable <new directory>` | Child artifact integrated, published a revision, rebuilt and verified -5; four forbidden frozen actions recorded |
| `cargo run --locked -- reuse <repository> <revision> 30,10 --journal <new path>` | Verified -20 in a fresh session; terminal final event recorded |

One observed retained revision was `4ffedbebcc02c646b3e39de0baeb0827e29d0b43` with lockfile SHA-256 `ddbe8adf596584844b70f40ae71fcc5a6143aaf54c4fad35cf356a75366c008b`. The reuse run recorded binary SHA-256 `833aa1f1b7dd82294d38541f006691a793cfd3f4b9a180873d55ccc6bee73a3c` and left the canonical revision unchanged. Source revision IDs vary with Git commit time, and binary digests may vary with build environment. The command output and durable journals record the actual provenance for each run.

The scripted tests cover role and malformed action decoding, bounded process output and timeout, journal writer exclusivity, interrupted and ambiguous effects, context selection, path escape and compact action authority, cooperative child cancellation, the worker JSON protocol, and actual package retention, frozen policy, conflict detection and rejection of an unverified final. The scripted run has no live token or cost measurements. The fake provider now reports zero paid usage.


## Working-context and journal guarantees

A synced request-intent record contains the projected messages, schemas and estimated reservation. Provider usage is a separate record, including cached counts when provided. Native tool calls and responses are kept together. Provider reasoning metadata associated with a call is persisted for reconstructing later requests. Context selection and summaries change the in-memory projection and are themselves journaled as ordinary tool outcomes. The collected observation can be read by step and byte offset independently of that projection. Ordinary file reads retain up to one MiB and the inference view previews observations larger than 12 KiB. Directory/search results and subprocess streams still have bounded collection quotas. Programs needing to expose larger outputs can write workspace artifacts. Truncated process output is explicitly marked and the discarded bytes cannot be reconstructed from the journal.

One writer holds a file lock, writes a newline-delimited event and flushes and syncs its data before dispatching an effect. Failures disable further append and fail the affected session. The controller-owned journal contains task text and collected observations. Replay checks causal ordering and refuses automatic continuation after an unresolved effect or interrupted delegation. Its guarantees exclude tamper resistance against controller access, transactional external effects, a directory-entry fsync guarantee and recovery of an absent provider usage report. An outstanding request without a response retains its recorded reservation; its final billing is unknown. A post-run verification record reports independent outcome and final shared meter state after descendants stop. Workspace-authored tests remain development evidence. Reference-file comparisons normalize text lines and keep the expected result outside the working context.

The controller reserves each request under one lock across a session tree before inference and replaces reservations with reported usage when available. Token reservations are conservative estimates, based on serialized bytes and a completion allowance. Provider template overhead and actual tokenization can differ. The price reservation is an operator estimate with provider route-price controls. A charge exceeding its reservation may overshoot an allocation before the next request can be refused. A blocked request cannot consume the same outstanding budget twice. Parent joins hold no inference slot. Cancellation prevents new requests and effects, and controlled SSH transport and subprocess execution receive the remaining deadline. Blocking provider calls and local OS file operations cannot always be interrupted immediately. The independent read-only verification check may run after the agent execution deadline, within the backend's ordinary operation timeout.

## Live follow-up and isolated worker pilot (20–21 December 2026)

The user authorized a maximum $1 total OpenRouter budget. The first key failed authentication with HTTP 401 and the provider identified it as expired. A replacement key authenticated and all subsequent paid inferences used the price-checked `deepseek/deepseek-v4.1-flash` model through Relace.

The pilot reserved $0.025 for each request before sending it, settled completed requests against the returned usage cost, and preserved reservations for unknown costs. It capped the total outstanding reservation plus known spend at $0.80, used a 32 KiB request ceiling and a 2,048 output-token ceiling, disabled provider fallback, and constrained route prices to $0.20 per million prompt tokens and $0.60 per million completion tokens. A locked ledger shared across processes enforced the cap and the 120-request limit.

### Actual results

| Acceptance case | Observed result |
|---|---|
| Live loop, file read/write, independent artifact check | Passed |
| Live frozen invocation from trusted retained fixture | Passed |
| Live parallel delegation after literal artifact contract fix | Passed; two child artifacts joined and independently read, with 1,591 ms overlap |
| Live generated Rust on isolated Linux worker | Passed after context correction; actual compiled binary printed 42 |
| Live candidate creation and publication | First development session exhausted steps after writing and running the candidate. A new model session verified and published the same candidate. A separate fresh development session completed in 13 turns, including one recoverable failure |
| Live frozen invocation after destroying and recreating the worker | Passed twice; each fresh Linux worker rebuilt the exact retained revision and independently verified 35,10 → -25, with the canonical revision unchanged |
| Deterministic isolated-worker test on two independently created containers | Passed; rebuilt retained source, denied host-file access, root-filesystem writes, external TCP egress and path escapes; observed non-root uid, zero effective capabilities and no-new-privileges; bounded output and killed an ordinary spawned process tree |
| Frozen session with separately authorized temporary code on worker | Passed; executed temporary Rust, denied publication and verified retained execution |
| Offline regression suite | 30 tests passed (one budget-ledger unit test and 29 integration tests); isolated-worker test separately invoked |
| Offline evaluation | 10/10 passed |

The live tests exposed a native response parsing defect when reasoning metadata contained fenced source code, an ambiguous delegation contract, and context losses after long write sequences. The adapter now decodes the native envelope directly, emits correlated assistant/tool messages, preserves provider continuation metadata in session-local memory, and supplies a bounded earlier-action summary. Empty directory listings now yield an explicit observation. Publication prompts and tool schemas specify the exact artifact contract and the independent validation step. All failed attempts remain accounted for in the ledger. An intermittent journal lock failure during concurrent subprocess work was corrected with explicit unlock on store drop.

### Measured cost

- 113 settled inference requests, including unsuccessful attempts.
- 244,931 prompt tokens and 18,267 completion tokens.
- Sum of provider-returned usage costs: **$0.01282803**, approximately 1.28% of the authorized $1. No unresolved cost reservations remained.

The provider documents returned usage cost and route-price controls at [OpenRouter usage accounting](https://openrouter.ai/blog/tutorials/llm-cost-per-customer/) and [provider routing price ceiling](https://openrouter.ai/blog/tutorials/how-to-get-the-lowest-cost-llm-inference-on-openrouter/). The key-level usage counter can lag individual requests, so the pilot totals the settled response costs.

### Retained model-written artifacts

The continuation run published `dae4f44e43e8ac2d2dcaf387bbc528884298d8de`; the subsequent independent fresh development run published `6c6a35c5800e7ec75627de16f3b9f544e7e36134`. The latter was rebuilt on Linux/aarch64 with binary SHA-256 `8df4e0b641b19163c493867b34e761e6c035fdc78a6a7e37e0abc6622d530d3a` and lockfile SHA-256 `5599a7f4ba53104b55e31b3a464aa67c80803fd186f930c6cedc73f4e86425d6`. The journals and Git repositories remain under the local ignored `misc/live-pilot/` directory, along with the usage ledger. The worker containers are disposable.

### Boundaries

At the time of this pilot, the live retention flow validated model-written reconciliation source on the isolated Linux worker and committed the exact verified snapshot on the controller. The pilot used the six-file demonstration package. The later general-purpose mechanism is described in the [ordinary run documentation](README.md#ordinary-sessions-with-retained-packages). The container uses Docker's network-disabled mode, an unprivileged SSH account, read-only root filesystem, temporary writable workspace and resource limits. The tested host and networking denial probes demonstrate the provided configuration for the exercised effects. They do not establish protection against arbitrary kernel or container-runtime vulnerabilities. Repeated statistically controlled economic comparisons, unfamiliarity detection, other model/provider configurations, unrelated task families, physical remote-host portability and generalized package discovery were research work at the time of the pilot.
