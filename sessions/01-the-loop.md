# 1 · The loop

## Why a loop?

A language model receives a context (the text and structured messages supplied for one inference) and predicts a continuation. During that inference it does not independently open files, notice changes, or decide to run itself again. A chat user can act as the missing link: ask a question, execute a suggested command, paste the result, and ask again. An agent harness automates that interaction. The model supplies adaptable decisions; the surrounding program controls when to ask, what actions can happen, what observations return, and when to stop. Agency here is a property of the whole feedback system, not a special power of the model.

Suppose we want the port in `service.conf`. A single answer without the file may be a guess. A loop can ask to read it, receive `PORT=3000`, and then answer using that observation. It can also receive an error and try another approach. The loop does not guarantee a correct answer: the observation could be misleading, the model could misread it, and an acceptance check could be too weak.

We could let a person mediate every action, use an application-specific fixed sequence, or use a model to choose each next action. Human mediation gives direct oversight but needs attention; a fixed sequence is predictable but brittle when the task varies. The model-driven loop trades that rigidity for variable behavior and the need for independently enforced limits. This lesson builds the smallest useful version; the following sessions add authority, durable continuity, and verification.

## Specify the behavior before choosing types

A controller accepts an objective, a model interface, an action interface and limits. It returns a status and a history of decisions and observations. While running, it constructs a request from available state, charges a request, asks for a decision, and either executes an allowed action or evaluates a proposed final answer. An action result becomes an observation for a later request. The controller owns transitions and limits; the model proposes actions and answers but cannot grant itself authority. On malformed output the controller records feedback when recovery is possible; on exhausted budget or unrecoverable failure it stops. An acceptable implementation must not execute a final answer as an action, exceed its request allowance, or claim that a proposed answer is verified merely because it parses.

The functional protocol can be represented in many ways. Mini-Harness uses a typed `Decision` with `ToolCall` and `Final` variants. A *tool call* is a structured request, not the action itself. The live adapter can receive provider-native function calls; the demonstration below uses JSON decisions instead. Types make cases explicit for the controller, but do not make arguments safe or results true. A session stores the objective, status, budget and turns outside the model. Consult the [Rust companion](rust-companion-guide.md#lab-1) when enums, traits or ownership are unfamiliar.

A deterministic fake model returns a scripted sequence. It lets us test the loop without network access or unpredictable model behavior; it does not demonstrate that a model understood an observation. A live evaluation measures the combined model, prompt, tools and environment, so comparisons need repeated trials and independent checks. [ReAct](https://arxiv.org/abs/2210.03629) provides research context for interleaving reasoning and actions; this simple loop is not a reproduction of that paper's evaluation.

## Experiment: does an observation change the answer?

Hold the task and file contents constant. First ask for the port without providing the file; then use a loop that reads it before answering. Record whether each answer matches the actual file, number of requests and any failures. Repeat with changed ports and independently checked answers. A scripted fake verifies that the controller passes through the steps, but because its answer is predetermined it cannot test adaptation. A paid live comparison can test adaptation on those cases, not prove general intelligence. The following offline exercise makes that distinction visible.

**How does an LLM become an agent?** In 65 minutes you will connect two model decisions with one observation, then break the connection and see what the controller can still establish.

## Run the loop · 10 minutes

From the repository root, follow the [setup](../README.md#try-it) and run

```sh
cargo run --locked -- demo 1
cargo test --locked --test session1_test
```

The objective is to report the port in `service.conf`. Look for `PORT=3000` between the first request and the proposed answer. Who supplied that line? In chat you might read the file and paste the result. Here a few lines of Rust perform that work.

```mermaid
flowchart LR
    U[Objective] --> C[Controller]
    C -->|messages| M[Model]
    M -->|decision| C
    C -->|request| A[Action environment]
    A -->|observation| C
    C -->|accepted final| F[Answer]
```

## Trace the loop · 20 minutes

Open [`demo` in main.rs](../src/main.rs), find `number == 1` and follow `run` into [controller.rs](../src/controller.rs). Read this pseudocode first. It follows the successful path through `Driver::drive`.

```text
while requests remain
    build messages from the objective and earlier turns
    charge one request
    ask the model for one decision
    if it proposes a final answer, check it and stop on acceptance
    otherwise call the supplied tool and remember the observation
stop when the budget runs out
```

The caller supplies a tiny fake action environment. It recognizes only `file` with `op=read` and `path=service.conf`. No file on your machine is opened. Every turn belongs to a [Session](../src/types.rs), including the observation the next request can use.

The [Decision enum](../src/types.rs) makes the controller handle two cases. Try reading the JSON representations aloud.

```json
{"type":"tool_call","call_id":"read","name":"file","arguments":{"op":"read","path":"service.conf"}}
```

```json
{"type":"final","text":"The port is 3000."}
```

The first asks for an effect. The second proposes an answer. For this demonstration the controller accepts an answer without grading its meaning. A valid decision alone cannot establish that the answer is right.

## Change the experiment · 25 minutes

1. In a scratch copy of the first [controller test](../tests/session1_test.rs), change the returned observation to `status=DOWN`. Update the observation assertion and leave the scripted final unchanged. Predict which assertions pass.
2. Set the step allowance to one. The tool still runs. The model never gets the second request. Check for `BudgetExhausted` and one turn.
3. Study `test_malformed_json_recovery_without_crashing`. Replace the first invalid response with a JSON object containing a trailing comma. Check the first observation for `Syntax error`. A malformed response consumes a request and a failure, even though no tool runs.

The [fake model](../src/model.rs) consumes a queue. It receives messages but ignores their content. This explains why a wrong scripted answer can survive a changed observation. To inspect what a real model would receive, open `native_message_roles_and_invalid_arguments` in the [regression tests](../tests/redesign_test.rs).

## Swap the model · 10 minutes

Both adapters implement `Model::complete`. The inputs are a slice of messages, a slice of tool descriptions and a timeout. A completed request carries optional usage and a decoded decision or a decoding error. The live adapter also understands provider-native function calls. This first demo supplies no native functions and asks for JSON.

If you intend to use paid inference, follow [live setup](../README.md#optional-live-sessions) and run `cargo run --locked -- demo 1 --live`. The file is still fake. Compare the decisions with the script. Exact wording and turn count can vary.

**Checkpoint.** Explain why the first run takes two turns and identify the line that prevents a third. What happens when the same model asks for a real operation it was never granted? Continue to [the action boundary](02-the-action-boundary.md).

[Rust companion · enums, ownership and results](rust-companion-guide.md#lab-1)
