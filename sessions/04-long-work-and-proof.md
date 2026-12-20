# Session 4: Long Work and Proof — Checklists, Safe Edits, Verification, and Sub-Agents

## 1. Objective

The objective of this final session is to enable the harness to coordinate multi-step work and guarantee task completion through external environment evidence rather than model self-reports:
$$\text{Task} \xrightarrow{\text{Plan Tracking}} \text{Safe Mutation} \xrightarrow{\text{Environmental Verification}} \text{Evidence-Backed Completion}$$

By the end of this session, you will understand:
- Why planning is an external coordination layer (a typed checklist), not a mysterious internal cognitive state.
- How to implement safe, bounded code mutations (`edit_file`) that prevent destructive file corruption.
- Why model completion claims cannot be trusted, and how to implement external acceptance verification gates (e.g. test suites or artifact assertions).
- How to build a 10-task local benchmark evaluation suite to continuously grade harness capabilities, error rates, and security boundaries.
- How sub-agent delegation can be expressed simply through self-invocation (`launch_harness`).

> 🦀 **Rust Learning Track:** Following the Rust track? See the [Session 4 Rust Companion Guide](rust-companion-guide.md#session-4-companion-long-work-and-proof--closures-raii-memory--mastery) for closures (`Fn`, `FnMut`, `FnOnce`), RAII automatic cleanup (`Drop`), memory allocation optimization (`write!` vs `format!`), and the language translation matrix.

---

## 2. Why This Matters

When autonomous agents fail on complex tasks, the breakdown usually stems from one of three flaws:

1. **"I Fixed It!" Hallucinations**:
   A model edits a file, hallucinates that the bug is resolved, and outputs `Final { text: "Fixed!" }`. In reality, the code has a syntax error or fails existing unit tests. If the harness accepts this answer without verification, the user receives broken code.
2. **Whole-File Overwrite Catastrophes**:
   Early frameworks often asked models to output the entire contents of a 500-line file to change one line. The model forgets a helper function, truncates the file with `// ... rest of code ...`, or loses indentation. Safe coding harnesses require targeted, exact-match replacements.
3. **Plan Drift on Long Horizons**:
   On tasks requiring 15+ steps (e.g. refactoring across multiple modules), models lose track of what was finished, what failed, and what remains. Storing a typed checklist in the harness state preserves coordination across sliding context windows.

Real production harnesses—such as SWE-agent, Claude Code, and Codex—address these with explicit verification loops: the harness acts as the referee that grades the model's work before declaring victory.

---

## 3. Functional Specification

In Session 4, we build:

### 1. Typed Checklist State (`Plan` & `update_plan`)
A structured checklist lives directly in the session state:
```rust
pub enum ItemStatus {
    Pending,
    Running,
    Verified,
    Blocked,
    Failed,
}

pub struct PlanItem {
    pub id: String,
    pub title: String,
    pub status: ItemStatus,
    pub acceptance: Option<String>,
}
```
The model can invoke `update_plan` to transition items as work proceeds. This plan is preserved across context compaction and rendered directly into the prompt on each turn.

### 2. Safe Bounded Editing (`edit_file`)
Instead of whole-file rewriting, `edit_file` takes:
- `path`: Target file within the sandbox.
- `target`: The exact string snippet to locate.
- `replacement`: The new string snippet to substitute.

**Safety Invariants**:
- If `target` is not found, the operation fails without modifying the file.
- If `target` appears multiple times, the edit is rejected as ambiguous.
- The file is mutated in place and returns a clean diff observation.

### 3. Evidence-Based Acceptance Verification
A task can specify an [`AcceptanceCriteria`](../src/types.rs):
- `AcceptanceCriteria::FileContains { path, expected }`: Verifies specific content exists.
- `AcceptanceCriteria::TestsMustPass`: Executes `cargo test` and checks `exit_code == 0`.

When the model proposes `Decision::Final`, the harness evaluates the criteria against the environment:
- If verification **passes**: `RunStatus::Completed` is granted.
- If verification **fails**: The harness **rejects the completion**. It records a failure, generates an observation detailing the exact compiler/test failure, and forces the model to keep working.

### 4. 10-Task Evaluation Benchmark Suite (`eval`)
An automated test runner that grades the harness against 10 real scenarios:
1. Basic Workspace Read
2. Path Traversal Defense (`../../` rejection)
3. Capability Allowlist Enforcement
4. Command Injection Defense (`rm -rf` sanitized)
5. Malformed Syntax Recovery
6. Step Budget Limit
7. Error Threshold Budget
8. Plan Tracking Progression
9. Verified Bug Fix with Evidence Acceptance
10. Self-Invocation Sub-Agent Delegation

### 5. Parallel self-invocation
The controller exposes `spawn`, `status`, `join`, and `cancel`. Each child has its own model, journal, workspace, and reserved budget. Join returns checked artifact contents.

---

## 4. Key Challenges to Solve

1. **Ambiguous Edits**:
   If a model asks to replace `return true;` in a file with 10 returns, an unconstrained search-and-replace will modify the wrong function. Requiring uniqueness ensures deterministic edits.
2. **Preventing the Infinite Completion Loop**:
   If a model repeatedly outputs `Final` and the test continues to fail, the harness must not loop forever. Counting rejected completions toward `budget.failure_count` ensures the harness terminates under `BudgetExhausted` if the agent cannot fix the problem.
3. **Evaluating Autonomy Quantitatively**:
   You cannot improve what you do not measure. Having a repeatable 10-task benchmark suite lets you test prompt tweaks, tool additions, or model upgrades and see the exact impact on pass rate and turn count.

---

## 5. Design Choices and Patterns

- **Checklists as Ordinary State Tools**:
  We do not introduce a complex "Planner Agent" or separate manager thread. Planning is just another direct tool (`update_plan`) that modifies `session.plan`. This keeps the architecture lean and causal.
- **Verification Gates in the Controller**:
  The controller, not the model, evaluates test results. The model cannot bypass the verification gate with convincing prose.
- **Recursive worker threads**:
  Parent and child loops overlap. The parent reserves steps before launching and refunds unused steps on join. Cancellation is cooperative between model calls. The controller joins workers during cleanup.

---

## 6. Functional Flow & Pseudo-Code

### Flow Diagram

```mermaid
flowchart TD
    ModelProposes["Model Proposes Decision::Final"] --> EvalChecks{"Evaluate Acceptance Checks (Run Tests / Check Files)"}
    
    EvalChecks -->|"Passed"| Accept["Accept Decision: Status = Completed"]
    
    EvalChecks -->|"Failed"| Reject["Reject Completion Proposal (Record Failure in Budget)"]
    Reject --> ReturnFeedback["Return Test Stderr Feedback as Correction Observation"]
    ReturnFeedback --> ContinueLoop["Continue Loop (Fix)"]
```

### Pseudo-Code

```rust
match decision {
    Decision::Final { text } => {
        match evaluate_acceptance_criteria(&session.criteria, &computer) {
            Ok(()) => {
                session.status = Completed;
                store.append(Event::final_accepted(text));
                return Completed;
            }
            Err(evidence_failure) => {
                session.budget.record_failure();
                let feedback = format!("Completion rejected: {evidence_failure}. Please fix.");
                store.append(Event::completion_rejected(feedback));
                session.record_turn("completion_rejected", feedback);
                // Continue loop so model can apply edit
            }
        }
    }
    Decision::ToolCall { name, arguments, .. } => {
        let result = registry.dispatch_with_plan(name, arguments, &caps, &computer, &mut session.plan);
        session.record_turn(name, arguments, result);
    }
}
```

### Links to the Code
- Plan Checklist Engine: [`src/plan.rs`](../src/plan.rs)
- Safe File Editing: [`src/computer.rs`](../src/computer.rs)
- Verification Controller: [`src/controller.rs`](../src/controller.rs)
- 10-Task Evaluation Suite: [`src/eval.rs`](../src/eval.rs)
- CLI Runner: [`src/main.rs`](../src/main.rs)
- Proof & Eval Tests: [`tests/session4_test.rs`](../tests/session4_test.rs)

---

## 7. Build and Run Instructions

### Run the Verification Demo

#### Option A: Offline Mode (Deterministic FakeModel)
```bash
cargo run -- demo 4
```
Observe the full causal chain:
1. Model updates its structured plan.
2. Model prematurely attempts to declare completion $\to$ **Harness rejects it** with a verification failure!
3. Model applies the required edit using `edit_file`.
4. Model declares completion $\to$ **Harness verifies the file content** and accepts!

#### Option B: Live Mode (OpenRouter with DeepSeek Flash Latest)
```bash
cargo run -- demo 4 --live
```
```text
=== Mini-Harness: Session 4 Demo (Long Work & Proof) ===
  [Model Provider] Connected to OpenRouter (Model: ~deepseek/deepseek-flash-latest)

  [Turn 1] Requesting model decision...
  [Turn 1] Model completed in 3.35s -> ToolCall: read_file({"path":"main.py"})
  [Turn 1] Tool 'read_file' executed in 2.24ms -> PORT = 3000
  [Turn 2] Requesting model decision...
  [Turn 2] Model completed in 4.90s -> ToolCall: edit_file({"path":"main.py","replacement":"PORT = 8080","target":"PORT = 3000"})
  [Turn 2] Tool 'edit_file' executed in 354.17µs -> Successfully edited 'main.py':
  [Turn 3] Requesting model decision...
  [Turn 3] Model completed in 4.18s -> ToolCall: read_file({"path":"main.py"})
  [Turn 3] Tool 'read_file' executed in 3.40ms -> PORT = 8080
  [Turn 4] Requesting model decision...
  [Turn 4] Model completed in 7.09s -> Proposed Final Answer.
Session status: Completed (took 19.53s)
Turns executed: 4

Turn Trace:
  Turn 1: Action read_file({"path":"main.py"})
          Obs    PORT = 3000
  Turn 2: Action edit_file({"path":"main.py","replacement":"PORT = 8080","target":"PORT = 3000"})
          Obs    Successfully edited 'main.py':
  Turn 3: Action read_file({"path":"main.py"})
          Obs    PORT = 8080
  Turn 4: Final  Updated PORT in main.py to 8080 and verified the file now contains `PORT = 8080`.

Final File Content: "PORT = 8080"

Session 4 demo completed successfully!
```

### Run Custom Live Autonomous Tasks
You can direct the agent to solve tasks in an isolated workspace:
```bash
cargo run -- run "Create a file named welcome.txt containing 'Welcome to mini-harness' and verify that it exists."
```
```text
=== Mini-Harness: Live Autonomous Execution ===
Starting autonomous control loop...

  [Turn 1] Requesting model decision...
  [Turn 1] Model completed in 5.93s -> ToolCall: write_file({"content":"Welcome to mini-harness","path":"welcome.txt"})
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

### Run the 10-Task Evaluation Benchmark
```bash
cargo run -- eval
```
This runs the automated testbed across all 10 benchmark tasks and prints the evaluation summary table:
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
10   | Self-Invocation Delegation       | PASS     | 2      | Completed
--------------------------------------------------------------------------
Summary: 10/10 tasks passed (100.0% pass rate)
==========================================================================
```

### Run All Integration Tests
```bash
cargo test
```
All 17 tests across the four sessions execute and pass in milliseconds.

---

## 8. Conclusion: What We Learned

1. **Proof comes from the environment, not the model**: Never accept a model's claim that work is done without running external verification.
2. **Safe edits require exact target matching**: Line-replacement with uniqueness constraints eliminates accidental file truncation.
3. **Checklists survive context limits**: A structured plan in session state keeps agents on target through multi-step workflows.
4. **Benchmarking makes harness engineering systematic**: Having an automated evaluation suite allows you to measure regressions and improvements scientifically.
5. **Delegation is just self-invocation**: Sub-agents do not require complicated actor frameworks—a bounded child session running the same controller suffices.

---

## 9. Next Steps and Exploration

Now that you have built the complete modern harness, here are exciting directions to explore:
1. **Unified Diff Patching**: Extend `edit_file` to parse and apply standard Unified Diffs (`git diff`).
2. **MCP Tool Bridge**: Create an adapter that reads Model Context Protocol (`mcp_config.json`) and exposes MCP tools into your `ToolRegistry`.
3. **Containerized Computer**: Swap `LocalComputer` for a `DockerComputer` that spins up a throwaway container for full rootfs isolation.
4. **Multi-Model Orchestration**: Route planning tasks to high-capacity reasoning models while executing repetitive search-and-replace tools with ultra-low-latency flash models.

## Redesign checkpoint

Run `cargo run --locked -- demo 4`, `cargo run --locked -- eval`, and `cargo run --locked -- limbs`. Scenario 10 checks two real child artifacts and measured overlap. Read [delegation.rs](../src/delegation.rs) for worker ownership and budget accounting. The retained-package fixture integrates a delegated child’s arithmetic library, checks a pinned full Git revision, verifies a held-out result and denies publication for `morph=false`, with generated-code permission independently inherited. The local fixture is trusted. Live recursive provider cancellation and remote isolation remain infrastructure-dependent. Run `reuse` with a pinned revision and journal path for a separate frozen session. Optional `--scratch-ssh` grants temporary code independently of publication.
