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

The offline pilot establishes the scripted control-flow, retention, provenance and denial mechanics. It provides no live-model quality, economic, unfamiliarity, portability across physical computers or enterprise security result. Those experiments remain unrun because no isolated remote computer or live evaluation budget was supplied.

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
