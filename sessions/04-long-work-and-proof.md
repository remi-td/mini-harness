# 4 · Long work and proof

**How can one loop coordinate parallel reasoning, retain useful results and stop responsibly?** In 85 minutes you will reject a premature answer, inspect two overlapping child sessions and verify what a frozen descendant can do.

## Reject a plausible answer · 20 minutes

```sh
cargo run --locked -- demo 4
cargo test --locked --test session4_test
```

The script updates its [plan](../src/plan.rs), says “Already done.” and receives a rejection. It edits exactly one `PORT=3000` and tries again. Find both final proposals in the trace. Only the second is accepted.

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

Read [`demo_at`](../src/limbs.rs). A temporary child supplies the library source. Its parent checks for a named function and joins the exact file. That weak check suffices for integration. Publication requires package tests and three controller-specified input/output pairs. A Git lease guards the expected base so competing changes require a fresh review.

Now inspect `delegation.jsonl`, `development.jsonl` and `frozen.jsonl` in the study directory. The last session tries a direct write, publication, child escalation and a temporary run. Look for four error results followed by a successful pinned invocation for `-10,-15`. The separate `reuse` command checks `30,10` against independent arithmetic and returns evidence for `-20`. Compare the last Git ID with `rev`.

A task child ends at join. A specialized descendant is a fresh session configured with the retained revision. With `morph=false` it has no publication path or writable retained checkout. The default profile also denies temporary execution. A separately provisioned `--scratch-ssh` workspace can allow that computation without granting publication. Local execution assumes a trusted fixture.

## Test a research claim · 10 minutes

Estimate how often reuse must succeed to repay development. Compare fresh sessions, instruction notes, a morphable package and two frozen profiles under equal total allowances. Include failed attempts, compilation, child requests and upkeep. Hold back signed inputs and a changed format. Count both expensive familiar cases and cheap wrong answers before treating cost as an unfamiliarity signal.

**Checkpoint.** A passing script demonstrates controller mechanics. What evidence would convince you that parallelism improves time to a correct result, or that retained packages save money? Use the [experiment protocol](../redesign.md) to define the comparison before collecting data.

[Rust companion · closures, ownership and joins](rust-companion-guide.md#lab-4)
