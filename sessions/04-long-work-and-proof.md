# 4 · Long work and proof

## When a single thread of work is not enough

A long task can outlast the model's immediate context, include independent subtasks, and appear finished while important work remains. For example, changing a service port may require finding the setting, editing it, and checking the resulting configuration. A model saying “done” is a claim. Independently checking the file establishes whether the requested change occurred, even if the session used its last allowed request making that change. Without external checks, plausible prose can hide a failed action.

A plan is one possible coordination aid: it gives a compact place to record intended work and progress. Mandatory plans can waste requests or prematurely lock in a strategy; no plan can make long work harder to coordinate. Mini-Harness permits a model to update a checklist but does not require one or treat it as proof. Remaining authorised time, token and monetary allocations matter independently of the checklist: if the remaining budget cannot plausibly cover validation, continuing may produce an unverified claim. The controller enforces actual limits; feasibility judgments remain a matter for the agent or operator.

Delegation addresses a different problem. A child session receives a subtask and its own context, so unrelated details need not crowd the parent's working view. Independent children can reason and act concurrently, potentially reducing elapsed time. But decomposition can be wrong, work can overlap, results need integration, and parallel calls consume shared resources. Separate workspaces prevent accidental file collisions; they do not automatically reconcile conflicting edits. A child result is evidence to inspect, not authority to change the parent's environment without checks.

## Functional contract for long work

A delegation service takes a task, bounded resources, inherited authority and any selected input files; it returns a handle and later a status or result. A child must not obtain grants or a deadline beyond its parent. Reserved requests cannot simultaneously be spent by the parent; unused reservation is returned on join or successful cleanup. All children also share the root’s synchronized token and cost accounting, including outstanding inference. The parent must explicitly integrate a checked artifact, and cancellation must propagate to descendants. Failure, missing results or ambiguous effects must be visible. Acceptance tests should check isolation, resource accounting, denial of escalation, cleanup and actual artifact contents. Recursive invocation is a design choice: using the same controller for parent and child avoids a separate reasoning machinery, but still requires coordination code.

An acceptance verifier takes a proposed final result and independently checks a configured condition against evidence. It accepts or rejects with feedback; a rejection leaves the task running within its limits. It is not an oracle: a substring check can pass an invalid configuration, and tests only cover their cases. The ordinary live `run` has no task-specific external acceptance rule, so completion there is not a general correctness guarantee. For stronger assurance choose checks appropriate to the task, such as parsing the actual configuration and testing the service.

## Structure, discovery and reuse

Minimalism does not mean no structure. **Constitutional structure** fixes authority, budgets and acceptance; **enabling structure** offers optional plans, tools and delegation; **emergent structure** consists of useful procedures discovered and retained as executable packages. Bind authority early, choose strategy late, retain what works and verify it against reality. These are design principles, not proofs that specialization or planning is always harmful. Sutton's [Bitter Lesson](http://www.incompleteideas.net/IncIdeas/BitterLesson.html) motivates questioning hand-built strategy, while leaving room to test useful structure.

A morphable session can discover existing packages, develop a candidate and, subject to grants and checks, publish its source tree through the ordinary agent loop. A frozen session uses a pinned revision without publication; separately authorized scratch execution is a different permission. The reconciliation example verifies package tests and independently chosen input/output cases before publication. Ordinary publication tests the Cargo workspaces in the selected tree. Publication replaces the complete retained tree, so keep reusable source and its fixtures in a dedicated directory and include the inherited packages you want to preserve. Publishing the workspace root or omitting inherited manifest paths requires explicit acknowledgement. Working inputs and task outputs belong in the session workspace outside that directory. For a different domain, authoritative acceptance still comes from the task or a trusted verifier. The broader idea that retained capabilities reduce repeated inference or improve stability is a hypothesis; development, review, compilation and maintenance may cost more than reuse saves. There is no general evolution engine or capability registry here.

## Experiment: parallelism and proof

Run the scripted evaluation below, then compare a sequential variant with the same child tasks, permissions and total step allowance. Measure elapsed time, correct integrated artifacts, failures and total requests. The scripted delays demonstrate overlap; they do not establish live-model speedup. For live trials repeat tasks and independently grade final artifacts, including integration failures. Separately compare an unchecked final with the file condition in the demo; then design a stronger parser-based check. Passing either check demonstrates only the properties that check actually measures.

**How can one loop coordinate parallel reasoning, retain useful results and stop responsibly?** In 85 minutes you will reject a premature answer, inspect two overlapping child sessions and verify what a frozen descendant can do.

## Reject a plausible answer · 20 minutes

```sh
cargo run --locked -- demo 4
cargo test --locked --test session4_test
```

The script updates its [plan](../src/plan.rs), says “Already done.” and receives a rejection. It edits exactly one `PORT=3000` and tries again. Find both final proposals in the trace. The interactive gate accepts the second. The journal also records the independent verification outcome. In an experiment using a post-run reference, the model may terminate normally with a failed verification.

The plan still says `running`. That is intentional. A checklist helps the model coordinate work. The [acceptance criterion](../src/types.rs) independently reads the file and checks for `PORT=8080`. A substring check alone would also accept a comment containing that text. Design a stronger check for a configuration file with duplicate entries. Which input would make the existing test pass and your stronger test fail?

## Open the delegation box · 30 minutes

```mermaid
flowchart LR
    M[Model] -->|decision| C[Controller]
    C -->|messages| M
    C <-->|request and observation| A[Action environment]
    subgraph D[Delegation]
        L[Child controller A]
        R[Child controller B]
    end
    C -->|spawn| L
    C -->|spawn| R
    L -->|join| C
    R -->|join| C
    C -->|verified publication| G[Git repository]
    G -->|pinned revision| N[New frozen session]
```

```sh
cargo run --locked -- eval
cargo test --locked --test redesign_test parent_cancels_child_and_refunds_unused_reservation
cargo test --locked --test milestone2_test shared_meter_accounts_for_parent_and_children_and_enforces_preflight
```

Open the last case in [eval.rs](../src/eval.rs). Both children write `out`. Each has a separate directory, model, context and journal, so the writes do not collide. [Children](../src/delegation.rs) owns the thread handles. Follow the call back to `Control::workspace` in [controller.rs](../src/controller.rs).

| Operation | Controller responsibility |
|---|---|
| `spawn` | Reserve steps, check the requested permission subset and launch a child with a literal artifact condition |
| `status` | Report the reservation and whether the worker has finished |
| `join` | Wait, return unused steps and optionally copy a complete checked artifact with parent write permission |
| `cancel` | Signal the child and its descendants and wait for cleanup |

Work through the numbers. The parent starts with 12 steps. Two reservations of three reduce its ceiling to six. Each child uses two steps and returns one. The final parent ceiling is eight. Five parent decisions plus four child requests consume nine of the original twelve. A waiting parent holds no inference slot.

The evaluation checks positive interval overlap and the actual `alpha` and `beta` artifacts. Delays in the scripts make overlap observable. Measuring a time saving on a real model would require an equal-budget sequential run. Try moving the first join before the second spawn and predict the result.

## Retain one contribution · 25 minutes

Use the shell variables from [Lab 3](03-state-and-context.md) or start here in a fresh shell.

```sh
study=$(mktemp -d)
cargo run --locked -- limbs --durable "$study"
repo="$study/limbs"
rev=$(git --git-dir="$repo" rev-parse HEAD)
git --git-dir="$repo" show "$rev:arithmetic/src/lib.rs"
cargo run --locked -- reuse "$repo" "$rev" 30,10 --journal "$study/reuse.jsonl"
git --git-dir="$repo" rev-parse HEAD
```

Read [`demo_at`](../src/limb_example.rs). A temporary child supplies the library source. Its parent checks for a named function and joins the exact file. That weak check suffices for integration. Publication requires package tests and three controller-specified input/output pairs. A Git lease guards the expected base so competing changes require a fresh review.

Now inspect `delegation.jsonl`, `development.jsonl` and `frozen.jsonl` in the study directory. The last session tries a direct write, publication, child escalation and a temporary run. Look for four error results followed by a successful pinned invocation for `-10,-15`. The separate `reuse` command checks `30,10` against independent arithmetic and returns evidence for `-20`. Compare the last Git ID with `rev`.

A task child ends at join. A specialized descendant is a fresh session configured with the retained revision. With `morph=false` it cannot publish or change the inherited Git revision. A disposable checkout can be edited in the workspace if file permissions allow it. The default frozen profile also denies temporary execution. A separately provisioned `--scratch-ssh` workspace can allow that computation without granting publication. Local execution assumes a trusted fixture.

## Test a research claim · 10 minutes

Estimate how often reuse must succeed to repay development. Compare fresh sessions, instruction notes, a morphable package and two frozen profiles under equal total allowances. Include failed attempts, compilation, child requests and upkeep. Hold back signed inputs and a changed format. Count both expensive familiar cases and cheap wrong answers before treating cost as an unfamiliarity signal.

**Checkpoint.** A passing script demonstrates controller mechanics. What evidence would convince you that parallelism improves time to a correct result, or that retained packages save money? Use the [experiment protocol](../redesign.md) to define the comparison before collecting data.

[Rust companion · closures, ownership and joins](rust-companion-guide.md#lab-4)
