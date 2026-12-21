# 1 · The loop

**How does an LLM become an agent?** In 65 minutes you will connect two model decisions with one observation, then break the connection and see what the controller can still establish.

## Run before reading · 10 minutes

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
