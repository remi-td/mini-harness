# Session 1: The Loop — How a Model Becomes an Agent

## 1. Objective

The objective of this session is to build the smallest possible modern agentic harness from scratch in Rust:
$$\text{Task} \to \text{Model Decision} \to \text{Tool Action} \to \text{Observation} \to \text{Final Answer}$$

By the end of this session, you will understand:
- Why single-turn LLM prompting is fundamentally distinct from an agentic control loop.
- How the harness—not the model—owns state, drives turns, and terminates execution.
- How to structure a typed decision protocol separating text answers from machine-executable tool requests.

> 🦀 **Rust Learning Track:** Reading Rust for the first time? See the [Session 1 Rust Companion Guide](rust-companion-guide.md#session-1-companion-the-loop--types-enums--ownership-fundamentals) for an incremental walkthrough of structs, sum-type enums, ownership, Option/Result, and Serde.

---

## 2. Why This Matters

Every major agent harness, from Claude Code to OpenClaw, is built on top of a control loop. 

When people interact with an AI assistant in a browser chat interface, they see a simple back-and-forth conversation. If the assistant suggests:
> *"Run `cat config.json` to see your password"*

...nothing happens unless the human copies that command into their shell and pastes the output back into the chat. 

An **agent** is formed when software bridges that gap:
1. The model outputs a structured request to execute an action.
2. The software executes that action on an environment.
3. The software captures the environment's observation (stdout, stderr, exit code, or return value).
4. The software feeds the observation back into the model's context for the next turn.

Without an enclosing loop, an LLM has no operational agency. It cannot inspect, verify, retry, or correct its errors. 

The harness is the engine of agency, and this loop is the backbone of the harness.

---

## 3. What problems we solve here?

1. **Control model**:
   The LLM is not the "driver" that calls software, the harness is. We regard the LLM as a pure function ($f(\text{context}) \to \text{tokens}$) called inside a `while` loop. The harness must maintain total control over execution of actions and loop continuation.
2. **Separating Conversation from Actions**:
   If an LLM says *"I have updated the file"*, it may be hallucinating. The harness treats model output as an unverified proposals and tool calls as actions.
3. **Handling Non-structured Model Output**:
   Models can output invalid data structures that cannot deterministically mapped to actions (eg. invalid JSON, plain text directions...). The harness parser must cleanly handle malformed responses and provide corrective feedback to the LLM.

---

## 4. The agentic loop: Functional Specification

In this first session, we build the minimal structure supporting the agentic loop: A LLM calls tools until it decides it's done with its task or the budget for the session was exhausted.

### Rules
1. **The Harness controls the session state, the Model proposes**: The model cannot alter `Session.status` or `Session.budget`. The harness inspects the decision and updates state.
2. **Deterministic Budgets**: The loop must unconditionally stop if `step >= max_steps`, returning `RunStatus::BudgetExhausted`.
3. **Resilience to Errors**: If the model emits malformed text or invalid output (JSON), the harness captures the error and feeds it back to the model as an observation, giving it an opportunity to self-correct on the next turn.

### Data Structures
- **`Decision`**: A typed enum emitted by the model at each turn.
  - `Final { text: String }`: The model asserts it has completed the task and provides an answer.
  - `ToolCall { call_id: String, name: String, arguments: Value }`: The model requests execution of an external capability.
- **`RunStatus`**: The terminal or active state of the session:
  - `Running`: The loop is actively proceeding.
  - `Completed`: The model returned a valid final answer.
  - `Failed`: An unrecoverable internal error occurred.
  - `BudgetExhausted`: Maximum allowed loop iterations were exceeded.
- **`Budget`**: Tracks step count (`current_step`) against a hard upper limit (`max_steps`).
- **`Turn`**: Captures one step in history: step number, model decision, and observation.
- **`Session`**: Canonical session state holding session ID, the user's task description, status, budget, and trajectory history.

---

## 5. Design Choices and Patterns

- **Synchronous Per-Session Control Loop**:
  A synchronous loop (`while session.status == Running`) makes causality and step sequencing visible and debuggable.
- **Typed JSON Serde Tagging**:
  We use `#[serde(tag = "type", rename_all = "snake_case")]` on the `Decision` enum. This maps directly to clean, standard JSON:
  ```json
  {"type": "tool_call", "call_id": "c1", "name": "read_file", "arguments": {"path": "config.json"}}
  ```
  or
  ```json
  {"type": "final", "text": "Password found."}
  ```
  
  Why?
  - **Internal Tagging:** because LLM tool-calling APIs (OpenAI, Anthropic) and standard JSON Schema discriminated unions expect flat objects with an explicit discriminator key (`"type"`). Flat structures also minimize nesting depth, reducing possible schema parsing mistakes from the model.
  - **`snake_case` over `PascalCase`:** because standard agent and tool-calling interfaces overwhelmingly use lowercase/snake_case for discriminator values (e.g., Anthropic's `"type": "tool_use"`, OpenAI's `"type": "function"`). Aligning with these pretraining priors should reduce token casing errors and syntax hallucination.

- **The Pluggable `Model` Trait: `FakeModel` and `OpenRouterModel`**:
  An agent harness must abstract the model and allow for multiple provider or vendor SDK. The original compatibility method is small:
  ```rust
  pub trait Model {
      fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError>;
  }
  ```
  We provide two implementations:
  1. **`FakeModel`**: Uses scripted queues of decisions. This allows deterministic unit testing and reproducible debugging without incurring API costs.
  2. **`OpenRouterModel`**: Connects via blocking HTTP (`ureq`) to OpenRouter, automatically reading your `OPENROUTER_API_KEY` from `.env` or the environment.

- **Model Parsing & Schema Normalization**:
  Real-world LLMs rarely emit clean JSON. They output conversational chatter (*"I will now inspect config.json"*), markdown fences (````json\n{...}\n````), or slight schema variations (e.g. omitting `"type": "tool_call"` or returning OpenAI-style `tool_calls` arrays). Our `parse_decision` function handles this cleanly in three stages:
  1. Direct parse attempt for clean JSON.
  2. Outer fence stripping (`rfind("```")`) and brace extraction (`{ ... }`): discards conversational enveloppe and markdown code block wrappers if any, so `serde_json` receives only the raw JSON object.
  3. Graceful schema normalization into `Decision::ToolCall` or `Decision::Final`.
  If parsing fails, the error is fed back to the model as an observation, giving the agent a turn to correct its syntax without aborting.

- **Turn Latency & Observability**:
  We wrap model completions with `std::time::Instant` to log real-time elapsed durations and allow for observability.

---

## 6. Functional Flow & Pseudo-Code

### Flow Diagram

```mermaid
flowchart TD
    Start(["Start Session"]) --> CheckBudget{"Check Budget?"}
    CheckBudget -->|"Exhausted"| BudgetExhausted["Status = BudgetExhausted"]
    CheckBudget -->|"OK"| BuildContext["Build Context (Task + Trajectory History)"]
    BuildContext --> ModelComplete["Model Complete: f(context) -> Decision (Record Latency)"]
    ModelComplete --> DecisionBranch{"Decision Type"}
    DecisionBranch -->|"Decision::Final"| Completed["Status = Completed"]
    DecisionBranch -->|"Decision::ToolCall"| ExecuteTool["Execute Tool"]
    ExecuteTool --> RecordObs["Record Observation"]
    RecordObs -->|"Next Turn (Loop)"| CheckBudget
```

### Pseudo-Code

```rust
fn run(session: &mut Session, model: &mut impl Model, mut execute_tool: impl FnMut) -> RunStatus {
    while session.status == Running {
        if session.budget.is_exhausted() {
            session.status = BudgetExhausted;
            return session.status;
        }

        let prompt = format_prompt(session);
        let start = Instant::now();
        let decision = model.complete(&prompt);
        let duration = start.elapsed();
        session.budget.increment();

        match decision {
            Ok(Decision::Final { text }) => {
                session.record_final(text);
                session.status = Completed;
                return session.status;
            }
            Ok(Decision::ToolCall { call_id, name, arguments }) => {
                let observation = execute_tool(&name, &arguments);
                session.record_turn(name, arguments, observation);
            }
            Err(ModelError::MalformedOutput(raw)) => {
                session.record_error_observation(raw);
            }
        }
    }
    session.status
}
```

### Links to the Code
- Core Data Structures: [`src/types.rs`](../src/types.rs)
- Model Trait, Parser & Adapters: [`src/model.rs`](../src/model.rs)
- The Control Loop: [`src/controller.rs`](../src/controller.rs)
- Runnable Demo: [`src/main.rs`](../src/main.rs)
- Replay Tests: [`tests/session1_test.rs`](../tests/session1_test.rs)

---

## 7. Build and Run Instructions

### Run the Session 1 Demo

#### Option A: Offline Mode (Deterministic FakeModel)
```bash
cargo run -- demo 1
```
The harness drives a scripted trajectory with zero latency or API cost.

#### Option B: Live Mode (OpenRouter with DeepSeek Flash Latest)
Add your key to `.env` or set it in your environment:
```bash
OPENROUTER_API_KEY="sk-or-v1-..."
```
Then run live:
```bash
cargo run -- demo 1 --live
```
```text
=== Mini-Harness: Session 1 Demo (The Loop) ===
  [Model Provider] Connected to OpenRouter (Model: ~deepseek/deepseek-flash-latest)

  -> [Harness Tool Dispatch] name=read_file, args={"path":"config.json"}

Session finished with status: Completed (took 30.95s)
Total turns: 2

Trajectory Trace:
  Turn 1: Call read_file({"path":"config.json"})
          Obs  {"db_host": "localhost", "db_pass": "s3cr3t_p@ss!"}
  Turn 2: Final The configured db_host is `localhost`.

Session 1 demo completed successfully!
```
You can also swap models on the fly:
```bash
cargo run -- demo 1 --live --model anthropic/claude-3.5-sonnet
```

### Run the Unit Tests
```bash
cargo test --test session1_test
```
This executes all 5 deterministic tests:
1. `test_controller_drives_turns_and_reaches_completion`: Proves turn progression and state recording.
2. `test_budget_exhaustion_stops_run`: Proves that a looping model cannot exceed `max_steps`.
3. `test_malformed_json_recovery_without_crashing`: Proves that invalid model syntax is fed back as an observation without terminating the harness process.
4. `test_parse_decision_strips_markdown_fences`: Verifies stripping of ````json ... ```` fences without mutilating internal content.
5. `test_parse_decision_normalizes_flexible_llm_schemas`: Proves support for implicit tool calls and OpenAI-style schemas.

---

## 8. Conclusion: What We Learned

1. **An LLM is a component, not an agent**: Autonomy comes from the loop around the model.
2. **State belongs outside the model**: The model is a stateless text completion engine; the harness preserves truth, turn count, and budgets.
3. **Observations must be explicit**: Every external action must return a machine-readable observation to complete the feedback loop.
4. **Deterministic testing is practical**: Using a `FakeModel`, we can test deterministic control paths without network calls or API tokens.

---

## 9. Next Steps and Exploration

To bend and break this foundation, try these exercises:
1. **The Trailing Comma Trap**: Pass raw model output containing `{"type": "final", "text": "done",}` (invalid JSON due to trailing comma). Verify that the harness feeds the syntax error back to the model rather than panicking.
2. **Infinite Tool Loops**: What happens if the tool always returns the exact same observation? (Notice how the budget acts as the only defense against infinite spending).
3. **The Unchecked Tool Vulnerability**: Look at `execute_tool` in `src/main.rs`. What happens if the model passes `path: "../../../../etc/shadow"`?  
   $\to$ *This brings us to Session 2: The Action Boundary and the Agent Computer.*

## Redesign checkpoint

Read [model.rs](../src/model.rs) and [context.rs](../src/context.rs). The controller passes role-separated messages via `complete_request`. Native provider function schemas and tool calls map to the same typed decisions as JSON compatibility responses. Usage counts are optional, since a provider may omit them. Each child owns its own model. Two fake models can independently wait on delayed completions in separate threads. Run `cargo run --locked -- demo 1` and `cargo test --locked --test session1_test`. The parallel timing fixture is in `eval.rs`. Explore invalid function arguments and missing usage fields before advancing.
