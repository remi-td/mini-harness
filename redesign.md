# Redesign target and acceptance gates

Baseline `5fff9ea`: 17 integration tests and 10 scripted scenarios passed locally with `cargo test --locked` and `cargo run --locked -- eval`. Scenario 10 fabricated delegation. Local path checks provide filesystem routing; Cargo executes with the host's OS authority. Historical JSONL omits policy and cannot guarantee full recovery.

The four 60–90 minute checkpoints retain the existing entry points. Bind authority before execution and let the model choose strategy, including optional planning and context selection.

- M1: typed provider messages, usage (unknown when absent), independent concurrent model instances.
- M2: bounded File/Search/Run against an assigned workspace, trusted local fixtures and pre-provisioned remote isolation.
- M3: durable journal and explicit unresolved effects, model-selected bounded context, Git-backed Cargo capabilities with reproducible dependencies and binary provenance.
- M4: real recursive children, aggregate limits, cancellation, independent artifact verification and pinned frozen revisions. Temporary execution is a separate permission.
- M5: executable offline exercises and a controlled experimental protocol.

Synthetic reconciliation task family: signed integer cents, paired expected/actual totals, discrepancy = actual minus expected. Development examples include positive and zero differences; held-out examples include negative amounts and discrepancies. Independent checks use literal expected numbers. Changed requirements include currency/format changes. Compare fresh stateless, instruction-based, morphable, frozen and restricted frozen sessions at equal budgets; record failures, actual token usage, wall time and lifecycle costs. No empirical economic or generalization conclusion follows from scripted fixtures.

## Implementation choices

- Each controller loop uses a typed decision protocol with a native OpenRouter function-call adapter and JSON compatibility path. The default provider request has a 4,096 output-token cap and a 64 KiB message-content ceiling. Usage fields are nullable. Four model calls can overlap in one session tree. The inherited default deadline is 120 seconds, and blocking provider requests have a bounded timeout.
- The compact File, Search and Run actions coexist with the original named tools for the lesson examples. File reads and writes have a one MiB fixture limit, and observed outputs are smaller. Local subprocesses run in a supervised Unix process group. SSH uses a single fixed worker command and JSON stdin, with OS isolation administered externally.
- New journal records persist initialization, model identity, charged requests, usage, action intents, results, policy, budget, context choices, plan, and terminal state. An exclusive file lock prevents concurrent journal writers. Legacy events remain readable with missing metadata. Replay stops on pending requests, pending effects, unresolved transport results or interrupted delegation, rather than automatically re-executing them.
- Recursive worker threads have independent models, journals and disposable directories, a maximum depth of three and up to four children per parent. The parent reserves steps before launching and refunds unused steps on join. An input snapshot and requested subset of capabilities can be supplied. Parent completion requires joining or cancelling all children. Join can integrate verified child artifacts into parent destinations using parent file authority.
- The portable capability example uses two ordinary packages and a controller-owned bare Git repository. The candidate must pass locked builds and independent output checks. Git's lease protects the ref update from stale concurrent publication. Source hashes are checked around validation and execution. Restoration copies committed files into a fresh directory, makes source files read-only, builds with Cargo, and records the dependency graph and executable hash.
- The fixture uses a session with morph enabled to publish and a restricted frozen session to deny four bypass attempts. A separate `reuse` command can invoke the same pinned revision in a new session. Temporary generated code can be authorized independently via a pre-provisioned remote scratch worker.

## Reproducible pilot

Use Rust 1.94 or later, Git, Cargo, SSH and a SHA-256 command (`shasum`). On a trusted local machine run the four lesson demos, `cargo test --locked` and `cargo run --locked -- eval`. Use a new durable directory for each experiment:

```bash
cargo run --locked -- limbs --durable /tmp/mini-harness-pilot
rev=$(git --git-dir=/tmp/mini-harness-pilot/limbs rev-parse HEAD)
cargo run --locked -- reuse /tmp/mini-harness-pilot/limbs "$rev" 30,10 --journal /tmp/mini-harness-pilot/reuse.jsonl
```

The development fixtures check `10,15 → 5` and `10,10 → 0`. The held-out session checks `-10,-15 → -5`; a separate reuse session checks `30,10 → -20`. The child arithmetic library uses checked integer subtraction. The decomposition is scripted so repeatability is independent of model availability.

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

## Known boundaries and remaining experiments

The implementation is a bounded educational prototype. The Git publication layout and verifier are specific to the reconciliation family. Arbitrary live-model publication and general package discovery need a reviewed isolation and verification workflow. Local trusted fixtures demonstrate workspace replacement on the same host, while physical computer replacement, remote SSH execution and hostile build/runtime containment require an actual provisioned worker. The local worker protocol smoke test does not establish those properties. Process-group supervision handles ordinary descendants; a hostile program requires stronger OS containment. Cancellation is cooperative around model calls and local process groups. Lost SSH connections are treated as unresolved effects; remote process cleanup depends on the worker deadline and isolation configuration.

Step reservations bound aggregate model calls; actual token usage is reported per request, and the prototype has per-request output and context limits. It does not impose a separate aggregate monetary cap. Legacy replay lacks original authority, and interrupted child trees require reconciliation rather than an automatic restart. The four existing educational branches remain unchanged; cumulative redesign commits and the four offline demos provide the updated walkthrough.

The initial offline pilot establishes the scripted control-flow, retention, provenance and denial mechanics. Its results provide no live-model quality, economic, unfamiliarity, portability across physical computers or enterprise security result. The follow-up below uses the subsequently authorized live budget and a provisioned container worker.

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

The scripted tests cover role and malformed action decoding, bounded process output and timeout, journal writer exclusivity, interrupted and ambiguous effects, context selection, path escape and compact action authority, cooperative child cancellation, the worker JSON protocol, and actual package retention, frozen policy, conflict detection and rejection of an unverified final. The pilot has no live token or cost measurements because the fake provider reports unknown usage.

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

The live retention flow now validates model-written reconciliation source on the isolated Linux worker and commits the exact verified snapshot on the controller. It remains scoped to the six-file demonstration package. The container uses Docker's network-disabled mode, an unprivileged SSH account, read-only root filesystem, temporary writable workspace and resource limits. The tested host and networking denial probes demonstrate the provided configuration for the exercised effects. They do not establish protection against arbitrary kernel or container-runtime vulnerabilities. Repeated statistically controlled economic comparisons, unfamiliarity detection, other model/provider configurations, unrelated task families, physical remote-host portability and generalized package discovery remain research work.
