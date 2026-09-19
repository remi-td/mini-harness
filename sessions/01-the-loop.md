# Session 1: The Loop — How a Model Becomes an Agent

## 1. Objective

The objective of this session is to build the smallest possible modern agentic harness from scratch in Rust:
$$\text{Task} \to \text{Model Decision} \to \text{Tool Action} \to \text{Observation} \to \text{Final Answer}$$

By the end of this session, you will understand:
- Why single-turn LLM prompting is fundamentally distinct from an agentic control loop.
- How the harness—not the model—owns state, drives turns, and terminates execution.
- How to structure a typed decision protocol separating text answers from machine-executable tool requests.
- How to test an agent deterministically without incurring API bills or non-deterministic hallucinations using a `FakeModel`.

---

## 2. Why This Matters

Every major coding agent—from Claude Code and OpenAI Codex to SWE-agent and OpenHands—is built on top of a control loop. 

When people interact with an AI assistant in a browser chat interface, they see a simple back-and-forth conversation. If the assistant suggests:
> *"Run `cat config.json` to see your password"*

...nothing happens unless the human copies that command into their shell and pastes the output back into the chat. 

An **agent** is formed when software bridges that gap:
1. The model outputs a structured request to execute an action.
2. The software executes that action on an environment.
3. The software captures the environment's observation (stdout, stderr, exit code, or return value).
4. The software feeds the observation back into the model's context for the next turn.

Without an enclosing loop, an LLM has no operational agency. It cannot inspect, verify, retry, or correct its errors. The harness is the engine of agency.

---

## 3. Functional Specification

In Session 1, we build the minimal core:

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

### Invariants & Rules
1. **The Model Proposes, The Harness Decides**: The model cannot alter `Session.status` or `Session.budget`. The harness inspects the decision and updates state.
2. **Deterministic Budgets**: The loop must unconditionally stop if `step >= max_steps`, returning `RunStatus::BudgetExhausted`.
3. **Resilience to Syntax Errors**: If the model emits malformed text or invalid JSON, the harness must **never crash**. Instead, it captures the error and feeds it back as an observation, giving the model an opportunity to self-correct on the next turn.

---

## 4. Key Challenges to Solve

1. **Reversing the Inversion of Control**:
   Novices often think of the LLM as a "driver" that calls software. In reality, the harness is the program, and the LLM is just a pure function ($f(\text{context}) \to \text{tokens}$) called inside a `while` loop. The harness must maintain total control over execution.
2. **Distinguishing Conversation from Effects**:
   If an LLM says *"I have updated the file"*, it may be hallucinating. The harness must treat model text as an unverified proposal. Only when a `ToolCall` is executed and returns an `Observation` has any real effect occurred.
3. **Handling Non-Deterministic Model Output**:
   Models can output invalid JSON, markdown wrappers (` ```json ... ``` `), or random chatter. The harness parser must cleanly handle malformed responses and provide corrective feedback.

---

## 5. Design Choices and Patterns

- **Synchronous, Single-Threaded Control Loop**:
  We avoid async runtimes (`tokio`) and background message queues in this core lesson. A synchronous loop (`while session.status == Running`) makes causality and step sequencing 100% visible and debuggable.
- **Typed JSON Serde Tagging**:
  We use `#[serde(tag = "type", rename_all = "snake_case")]` on the `Decision` enum. This maps directly to clean, standard JSON:
  ```json
  {"type": "tool_call", "call_id": "c1", "name": "read_file", "arguments": {"path": "config.json"}}
  ```
  or
  ```json
  {"type": "final", "text": "Password found."}
  ```
- **The Pluggable `Model` Trait: `FakeModel` and `OpenRouterModel`**:
  An agent harness must not be hardcoded to a single model provider or vendor SDK. We define a clean, single-method trait:
  ```rust
  pub trait Model {
      fn complete(&mut self, prompt: &str) -> Result<Decision, ModelError>;
  }
  ```
  We provide two implementations right from Session 1:
  1. **`FakeModel`**: Uses scripted queues of decisions. This is the bedrock of deterministic unit testing, continuous integration, and reproducible debugging without incurring API costs.
  2. **`OpenRouterModel`**: Connects via HTTP to OpenRouter (defaulting to **DeepSeek Flash Latest**, `~deepseek/deepseek-flash-latest`), automatically reading your `OPENROUTER_API_KEY` from `.env` or the environment. It also handles stripping markdown code fences (` ```json ... ``` `) so real-world LLMs parse reliably.


---

## 6. Functional Flow & Pseudo-Code

### Flow Diagram

```text
       ┌────────────────────────┐
       │     Start Session      │
       └───────────┬────────────┘
                   │
         ┌─────────▼────────┐
         │ Check Budget?    ├─────────► [Exhausted] ──► Status = BudgetExhausted
         └─────────┬────────┘
                   │ OK
         ┌─────────▼────────┐
         │  Build Context   │ (Task + Trajectory History)
         └─────────┬────────┘
                   │
         ┌─────────▼────────┐
         │  Model Complete  │ (f(context) -> Decision)
         └─────────┬────────┘
                   │
      ┌────────────┴────────────┐
      ▼                         ▼
[Decision::Final]      [Decision::ToolCall]
      │                         │
      │                         ▼
      │                 [Execute Tool]
      │                         │
      │                         ▼
      │                 [Record Observation]
      │                         │
      ▼                         │
Status = Completed              └─────────► Next Turn (Loop)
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
        let decision = model.complete(&prompt);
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
- Core Data Structures: [`src/types.rs`](file:///Users/remi.turpaud/Code/mini-harness/src/types.rs)
- Model Trait & Fake Model: [`src/model.rs`](file:///Users/remi.turpaud/Code/mini-harness/src/model.rs)
- The Control Loop: [`src/controller.rs`](file:///Users/remi.turpaud/Code/mini-harness/src/controller.rs)
- Runnable Demo: [`src/main.rs`](file:///Users/remi.turpaud/Code/mini-harness/src/main.rs)
- Replay Tests: [`tests/session1_test.rs`](file:///Users/remi.turpaud/Code/mini-harness/tests/session1_test.rs)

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
You can also swap models on the fly:
```bash
cargo run -- demo 1 --live --model anthropic/claude-3.5-sonnet
```
Observe the real model making tool requests and reasoning over returned observations!

### Run the Unit Tests
```bash
cargo test --test session1_test
```
This runs three deterministic tests:
1. `test_controller_drives_turns_and_reaches_completion`: Proves turn progression and state recording.
2. `test_budget_exhaustion_stops_run`: Proves that a looping model cannot exceed `max_steps`.
3. `test_malformed_json_recovery_without_crashing`: Proves that invalid model syntax is fed back as an observation without terminating the harness process.

---

## 8. Conclusion: What We Learned

1. **An LLM is a component, not an agent**: Autonomy comes from the loop around the model.
2. **State belongs outside the model**: The model is a stateless text completion engine; the harness preserves truth, turn count, and budgets.
3. **Observations must be explicit**: Every external action must return a machine-readable observation to complete the feedback loop.
4. **Deterministic testing is practical**: Using a `FakeModel`, we can test 100% of the control logic without network calls or API tokens.

---

## 9. Next Steps and Exploration

To bend and break this foundation, try these exercises:
1. **The Trailing Comma Trap**: Pass raw model output containing `{"type": "final", "text": "done",}` (invalid JSON due to trailing comma). Verify that the harness feeds the syntax error back to the model rather than panicking.
2. **Infinite Tool Loops**: What happens if the tool always returns the exact same observation? (Notice how the budget acts as the only defense against infinite spending).
3. **The Unchecked Tool Vulnerability**: Look at `execute_tool` in `src/main.rs`. What happens if the model passes `path: "../../../../etc/shadow"`?  
   $\to$ *This brings us to Session 2: The Action Boundary and the Agent Computer.*
