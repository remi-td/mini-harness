# Rust on the Go: The Mini-Harness Rust Companion Guide

> **A progressive, zero-fluff Rust curriculum for intermediate software engineers learning Rust while building an agentic AI harness.**

---

## Welcome to Rust

If you are an intermediate or senior developer coming from **Python**, **TypeScript/JavaScript**, **Go**, **Java**, or **C++**, you already know how to architect software, write unit tests, handle errors, and work with APIs. 

What you need is not an explanation of what an `if` statement is. What you need is **the Rust mental model**:
1. Why does Rust make you think about data layout and ownership?
2. How do algebraic data types (enums) make invalid states unrepresentable?
3. How does the type system replace both a garbage collector and runtime exceptions?
4. How do you read, write, and navigate idiomatic Rust code in a real production codebase?

This guide is organized into **4 incremental sessions** corresponding 1:1 with the `mini-harness` sessions. Concepts are introduced **just in time** as they appear in the code, so you are never overwhelmed with abstract rules before seeing why they exist.

---

## Table of Contents

- [The Rust Philosophy & Toolchain](#the-rust-philosophy--toolchain)
  - [The Core Philosophy](#the-core-philosophy)
  - [Essential Toolchain & Commands](#essential-toolchain--commands)
  - [Anatomy of a Rust Crate](#anatomy-of-a-rust-crate)
- [Session 1 Companion: The Loop — Types, Enums & Ownership Fundamentals](#session-1-companion-the-loop--types-enums--ownership-fundamentals)
  - [1. Data Modeling with Structs and Enums](#1-data-modeling-with-structs-and-enums)
  - [2. Exhaustive Pattern Matching & Control Flow](#2-exhaustive-pattern-matching--control-flow)
  - [3. Ownership and Borrowing 101](#3-ownership-and-borrowing-101)
  - [4. No Null, No Exceptions: `Option<T>` and `Result<T, E>`](#4-no-null-no-exceptions-optiont-and-resultt-e)
  - [5. Derive Macros and Serde Serialization](#5-derive-macros-and-serde-serialization)
  - [6. Writing Deterministic Tests in Rust](#6-writing-deterministic-tests-in-rust)
  - [7. Hands-On Checkpoint: Test-Driving Ownership & Enums](#7-hands-on-checkpoint-test-driving-ownership--enums)
- [Session 2 Companion: The Action Boundary — Traits, Dynamic Dispatch & Safe Systems](#session-2-companion-the-action-boundary--traits-dynamic-dispatch--safe-systems)
  - [1. Traits: Defining Behavior & Interfaces](#1-traits-defining-behavior--interfaces)
  - [2. Static Dispatch vs. Dynamic Dispatch (`Box<dyn Trait>`)](#2-static-dispatch-vs-dynamic-dispatch-boxdyn-trait)
  - [3. Error Propagation with the `?` Operator](#3-error-propagation-with-the--operator)
  - [4. Collections & Hashing: `HashMap` and `HashSet`](#4-collections--hashing-hashmap-and-hashset)
  - [5. Safe Filesystem Operations: `Path` vs `PathBuf`](#5-safe-filesystem-operations-path-vs-pathbuf)
  - [6. Safe Subprocess Execution with `std::process::Command`](#6-safe-subprocess-execution-with-stdprocesscommand)
  - [7. Hands-On Checkpoint: Adding a New Tool via Traits](#7-hands-on-checkpoint-adding-a-new-tool-via-traits)
- [Session 3 Companion: State and Context — I/O, Event Sourcing, Lifetimes & Combinators](#session-3-companion-state-and-context--io-event-sourcing-lifetimes--combinators)
  - [1. File I/O & Streaming: `BufReader` and `BufWriter`](#1-file-io--streaming-bufreader-and-bufwriter)
  - [2. Dynamic & Structured JSON: `serde_json::Value`](#2-dynamic--structured-json-serde_jsonvalue)
  - [3. Zero-Cost Iterators and Functional Combinators](#3-zero-cost-iterators-and-functional-combinators)
  - [4. Lifetimes Explained Without the Headache](#4-lifetimes-explained-without-the-headache)
  - [5. Event Sourcing & Defensive State Reconstruction](#5-event-sourcing--defensive-state-reconstruction)
  - [6. Hands-On Checkpoint: Iterators & Borrow Checker in Action](#6-hands-on-checkpoint-iterators--borrow-checker-in-action)
- [Session 4 Companion: Long Work and Proof — Closures, RAII, Memory & Mastery](#session-4-companion-long-work-and-proof--closures-raii-memory--mastery)
  - [1. Closures and Higher-Order Functions (`Fn`, `FnMut`, `FnOnce`)](#1-closures-and-higher-order-functions-fn-fnmut-fnonce)
  - [2. RAII (Resource Acquisition Is Initialization) & The `Drop` Trait](#2-raii-resource-acquisition-is-initialization--the-drop-trait)
  - [3. Memory Optimization: `format!` vs `write!`](#3-memory-optimization-format-vs-write)
  - [4. Code Quality & Ecosystem Tools: `clippy` and `rustfmt`](#4-code-quality--ecosystem-tools-clippy-and-rustfmt)
  - [5. The Rosetta Stone: Translating Between Languages](#5-the-rosetta-stone-translating-between-languages)
  - [6. Compiler Diagnostics Cheat Sheet](#6-compiler-diagnostics-cheat-sheet)
  - [7. Hands-On Checkpoint: Custom Verification Gate & Clippy Audit](#7-hands-on-checkpoint-custom-verification-gate--clippy-audit)

---

## The Rust Philosophy & Toolchain

### The Core Philosophy

If you boil Rust down to three central tenets, they are:

1. **Memory Safety without a Garbage Collector (GC):**  
   Languages like Python, Java, and Go use a runtime garbage collector to track heap allocations, periodically freezing or scanning memory to free unused objects. Languages like C and C++ require manual `malloc`/`free` or smart pointers, risking use-after-free, double-free, and buffer overflows.  
   **Rust achieves memory safety at compile time** via strict ownership rules tracked by the compiler (*the borrow checker*). There is zero GC pause, predictable execution, and minimal memory footprint.

2. **Fearless Concurrency & The Aliasing XOR Mutability Rule:**  
   Most concurrency bugs and memory corruption stem from one condition: **aliasing + mutation**. If multiple references can read and write to the same memory simultaneously, race conditions occur. Rust enforces a strict law:
   $$\text{A piece of data may have either: Multiple readers } (\&T) \quad\mathbf{XOR}\quad \text{Exactly one writer } (\&mut T)$$
   Never both at the same time. The compiler enforces this globally.

3. **Zero-Cost Abstractions:**  
   Bjarne Stroustrup's maxim applies deeply in Rust: *"What you don't use, you don't pay for. And further: what you do use, you couldn't hand code any better."* Iterators, closures, pattern matching, and generic types compile down to direct assembly without dynamic method dispatch or wrapper allocation overhead unless you explicitly request it.

### Essential Toolchain & Commands

The Rust ecosystem provides first-party tooling out of the box via `cargo`:

```bash
# Check syntax and types without producing a binary (very fast during development)
cargo check

# Run all automated tests in the project
cargo test

# Run tests for a specific integration test file
cargo test --test session1_test

# Run the program with CLI arguments
cargo run -- demo 1

# Run the official linter (catches anti-patterns, performance pitfalls, and bugs)
cargo clippy

# Format all code according to standard Rust style guidelines
cargo fmt
```

### Anatomy of a Rust Crate

In Rust, a package or compilation unit is called a **crate**:

```text
mini-harness/
├── Cargo.toml          # Project manifest (dependencies, metadata, editions)
├── Cargo.lock          # Exact pinned versions of all transitively built dependencies
├── src/
│   ├── lib.rs          # Library root (declares modules shared across bin and tests)
│   ├── main.rs         # Binary root (entry point: `fn main()`)
│   ├── types.rs        # Domain vocabulary and state structs
│   ├── model.rs        # Model adapters (FakeModel, OpenRouter)
│   ├── controller.rs   # The agent control loop
│   ├── tools.rs        # Tool contracts and dispatch registry
│   ├── computer.rs     # Sandboxed execution environment
│   ├── store.rs        # Event-sourcing JSONL engine
│   ├── plan.rs         # Checklist and task tracker
│   └── eval.rs         # 10-task evaluation benchmark
└── tests/              # Integration tests (each .rs file here compiles as its own binary)
    ├── session1_test.rs
    ├── session2_test.rs
    ├── session3_test.rs
    └── session4_test.rs
```

#### Modules: `mod` vs `use`
A common stumbling block for newcomers:
- `mod foo;` tells the compiler: *"There is a file named `foo.rs` or `foo/mod.rs` in this directory; compile it as a child module."* (You only declare `mod foo;` once, typically in `lib.rs` or `main.rs`).
- `use crate::foo::Bar;` brings `Bar` into your current file's local namespace so you can write `Bar` instead of `crate::foo::Bar`.

---

## Session 1 Companion: The Loop — Types, Enums & Ownership Fundamentals

In Session 1, we build the fundamental control loop:
$$\text{Task} \to \text{Model Decision} \to \text{Action} \to \text{Observation} \to \text{Next Turn}$$

Files to inspect: [`src/types.rs`](../src/types.rs), [`src/model.rs`](../src/model.rs), [`src/controller.rs`](../src/controller.rs), [`tests/session1_test.rs`](../tests/session1_test.rs).

### 1. Data Modeling with Structs and Enums

#### Structs (Product Types)
A `struct` in Rust bundles named fields together. Look at [`Budget`](../src/types.rs#L70-L79):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    pub max_steps: usize,
    pub current_step: usize,
    pub max_tool_failures: usize,
    pub failure_count: usize,
}
```

Notice:
- `pub`: In Rust, all items, fields, and functions are **private by default**. Adding `pub` makes them accessible outside this module.
- `usize`: An unsigned integer matching the pointer width of your target CPU architecture (64-bit on modern machines). It is standard for array indices, counts, and lengths.
- Methods are defined outside the struct definition in an `impl` block:

```rust
impl Budget {
    // Associated function (constructor). No `&self` parameter.
    pub fn new(max_steps: usize) -> Self {
        Self {
            max_steps,
            current_step: 0,
            max_tool_failures: 3,
            failure_count: 0,
        }
    }

    // Method taking an immutable reference to self
    pub fn is_exhausted(&self) -> bool {
        self.current_step >= self.max_steps || self.failure_count >= self.max_tool_failures
    }

    // Method taking a mutable reference to self
    pub fn increment_step(&mut self) {
        self.current_step += 1;
    }
}
```

#### Enums as Tagged Unions (Sum Types)
In C, Java, or Python, an `enum` is typically just an integer or a string constant.  
**In Rust, enums are algebraic sum types.** Each variant can hold distinct types and quantities of data!

Look at [`Decision`](../src/types.rs#L30-L49):

```rust
pub enum Decision {
    Final {
        text: String,
    },
    ToolCall {
        call_id: String,
        name: String,
        arguments: serde_json::Value,
    },
}
```

> **Why this matters for agents:**  
> A model proposal is **either** a final answer **or** a tool call. It can never be both, and it cannot have a `call_id` without being a `ToolCall`. In Python or TypeScript, developers often write a loose dictionary with optional fields (`{"text": str, "tool": Optional[dict]}`). In Rust, **invalid states are mathematically unrepresentable at the type level**.

---

### 2. Exhaustive Pattern Matching & Control Flow

Because enums hold data, you extract that data using **pattern matching** with `match`:

```rust
match decision {
    Decision::Final { text } => {
        println!("Agent concluded: {}", text);
        session.status = RunStatus::Completed;
    }
    Decision::ToolCall { name, arguments, .. } => {
        println!("Agent requested tool: {} with args {}", name, arguments);
    }
}
```

#### The Power of Exhaustiveness
In Rust, `match` statements **must be exhaustive**. If tomorrow you add a new variant to `Decision`:
```rust
pub enum Decision {
    Final { text: String },
    ToolCall { call_id: String, name: String, arguments: serde_json::Value },
    AskUser { prompt: String }, // <-- New variant
}
```
The Rust compiler will refuse to build your project and will point out every single `match` block across your codebase that needs to handle `AskUser`. You can never accidentally forget a case!

#### `if let` and `let else` for Ergonomics
If you only care about one specific variant, writing a full `match` with a wild-card `_ => ()` is noisy. Use `if let`:

```rust
// Instead of a verbose match:
if let Decision::Final { text } = &decision {
    println!("Got final: {}", text);
}
```

Or early-return with modern `let else` (introduced in Rust 1.65):
```rust
let Some(observation) = &turn.observation else {
    return; // Early return if observation was None
};
println!("Observation length: {}", observation.len());
```

---

### 3. Ownership and Borrowing 101

This is the concept that makes Rust unique. Let's demystify it completely.

#### The Three Rules of Ownership
1. **Each value in Rust has an owner** (a variable binding).
2. **There can only be one owner at a time.**
3. **When the owner goes out of scope, the value is dropped** (its memory is instantly freed).

#### Move Semantics
In Python or JavaScript, variables hold reference pointers to objects on a heap. In Rust, assigning or passing by value **transfers ownership**:

```rust
let s1 = String::from("hello");
let s2 = s1; // OWNERSHIP MOVES to s2!

// println!("{}", s1); 
// ^ ERROR: borrow of moved value: `s1`
```
`s1` no longer owns the string; `s2` does. No memory was copied—only the pointer, length, and capacity (24 bytes on the stack) were moved, and `s1` became invalid.

#### References and Borrowing (`&` vs `&mut`)
If you want a function to inspect or mutate data without stealing ownership, you **borrow** it:

```rust
fn print_session(session: &Session) {
    // We borrowed session immutably.
    println!("Session ID: {}", session.id);
} // The borrow ends here. session is still owned by the caller!

fn advance(session: &mut Session) {
    // We borrowed session mutably.
    session.budget.increment_step();
}
```

#### `String` vs `&str`
- `String`: An owned, growable, heap-allocated buffer. Like `std::string` in C++ or `StringBuilder` in Java.
- `&str` ("string slice"): An immutable borrowed view pointing to an existing sequence of UTF-8 bytes elsewhere (e.g. in binary read-only memory, or inside an existing `String`).

```rust
let greeting: &'static str = "hello"; // Hardcoded in binary (.rodata)
let owned: String = greeting.to_string(); // Allocated on heap
let slice: &str = &owned[0..4]; // Borrowed view of the first 4 bytes
```

**Rule of thumb:** In function parameters, prefer `&str` if you only need to read the string. Prefer `String` if the function needs to own and store the string.

---

### 4. No Null, No Exceptions: `Option<T>` and `Result<T, E>`

Rust has no `null`, `nil`, or `undefined`, and it does not have runtime exceptions (`throw`/`try`/`catch`).

#### `Option<T>`: Representing Optional Presence
Defined in the standard library as:
```rust
pub enum Option<T> {
    Some(T),
    None,
}
```
Look at [`Turn`](../src/types.rs#L117-L126):
```rust
pub struct Turn {
    pub step: usize,
    pub decision: Decision,
    pub observation: Option<String>, // Some("output...") for tools, None for final answer!
}
```
You cannot accidentally read `turn.observation` as a string. The compiler forces you to check whether it is `Some` or `None`.

#### `Result<T, E>`: Recoverable Errors
Defined as:
```rust
pub enum Result<T, E> {
    Ok(T),
    Err(E),
}
```
Functions that can fail return a `Result`. Look at [`parse_decision`](../src/model.rs#L98):
```rust
pub fn parse_decision(raw_output: &str) -> Result<Decision, ModelError>
```
If parsing succeeds, it returns `Ok(decision)`. If the LLM returned invalid JSON, it returns `Err(ModelError::MalformedJson(...))`.

---

### 5. Derive Macros and Serde Serialization

Above structs and enums in `src/types.rs`, you see:
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Decision { ... }
```

#### What is `#[derive(...)]`?
A derive macro instructs the compiler to automatically synthesize standard trait implementations for you at compile time:
- `Debug`: Enables formatting with `{:?}` in `println!` or logging.
- `Clone`: Generates a `.clone()` method to create an explicit deep copy.
- `Copy`: For simple stack-only types (like numbers or `RunStatus`), allows implicit bitwise copying on assignment.
- `PartialEq`, `Eq`: Implements the `==` and `!=` comparison operators.

#### Serde: Rust's Serialization Powerhouse
Serde (`serde` = **Ser**ialize / **De**serialize) is the standard serialization framework in Rust.
- `#[serde(tag = "type", rename_all = "snake_case")]`:  
  This attribute configures the JSON representation of an enum:
  - `tag = "type"`: Switches from Serde's default *external tagging* (`{"ToolCall": {...}}`) to *internal tagging* (`{"type": "...", ...}`). It places the variant identifier directly into the JSON object under a `"type"` property, creating a flat discriminated union.
  - `rename_all = "snake_case"`: Converts Rust's idiomatic `PascalCase` variant names (`Final`, `ToolCall`) into lowercase `snake_case` on the wire (`"final"`, `"tool_call"`).
    
  **Why do this?**
  1. *LLM Prompting & Priors*: Industry tool-calling standards (OpenAI's `"type": "function"`, Anthropic's `"type": "tool_use"`) use lowercase/snake_case discriminators in flat objects. Forcing models to emit `PascalCase` variants or nested wrappers significantly increases casing mismatches and formatting hallucinations.
  2. *Separation of Concerns*: Rust source code stays idiomatic (`Decision::ToolCall`), while the JSON wire protocol adheres to standard REST/JSON conventions.

  Serializes `Decision::Final { text }` as:
  ```json
  {"type": "final", "text": "..."}
  ```
  and `Decision::ToolCall { name, ... }` as:
  ```json
  {"type": "tool_call", "name": "..."}
  ```
  It handles JSON parsing, type validation, and serialization with zero boilerplate!

---

### 6. Writing Deterministic Tests in Rust

Open [`tests/session1_test.rs`](../tests/session1_test.rs). Rust includes a first-class test harness:

```rust
#[test]
fn test_budget_exhaustion_stops_run() {
    let mut model = FakeModel::new(vec![
        Decision::ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({"path": "foo"}),
        },
    ]);

    let mut session = Session::new("t1", "Loop forever", 2);
    run(&mut session, &mut model, &mut |_| "file content".to_string());

    assert_eq!(session.status, RunStatus::BudgetExhausted);
    assert_eq!(session.budget.current_step, 2);
}
```

Key testing patterns:
- Functions annotated with `#[test]` are collected by `cargo test`.
- `assert!(condition)`: Panics if condition is false.
- `assert_eq!(left, right)`: Prints clear diffs if left != right.
- `tests/` directory files are **integration tests**: they import the crate like an external user would (`use mini_harness::...`).

---

### 7. Hands-On Checkpoint: Test-Driving Ownership & Enums

To solidify your understanding of Session 1 concepts, run these quick interactive experiments:

#### Experiment A: Trigger the Compiler's Exhaustiveness Guard
Open [`src/controller.rs`](../src/controller.rs) and temporarily comment out the `Decision::Final` arm in the `match decision` statement:
```rust
match decision {
    // Decision::Final { text } => { ... }
    Decision::ToolCall { name, arguments, .. } => { ... }
}
```
Run `cargo check`. Observe the compiler error:
```text
error[E0004]: non-exhaustive patterns: `Decision::Final { .. }` not covered
```
*Takeaway:* In Rust, you can never accidentally forget a state transition when the domain model evolves.

#### Experiment B: Provoke the Borrow Checker with a Moved Value
Create a scratch snippet or mental model:
```rust
let task = String::from("Build an agent");
let session = Session::new("s1", &task, 5); // Borrows task (&task)
let owned_task = task;                     // task MOVES to owned_task!
println!("Task: {task}");                  // Try to borrow task again!
```
The compiler catches this before runtime: `borrow of moved value: task`. This guarantees that memory is never read after it has been transferred or invalidated.

---

## Session 2 Companion: The Action Boundary — Traits, Dynamic Dispatch & Safe Systems

In Session 2, we introduce safety:
$$\text{Decision} \to \text{Capability Check} \to \text{Path Normalization} \to \text{Bounded Execution}$$

Files to inspect: [`src/tools.rs`](../src/tools.rs), [`src/computer.rs`](../src/computer.rs), [`tests/session2_test.rs`](../tests/session2_test.rs).

### 1. Traits: Defining Behavior & Interfaces

A `trait` tells the Rust compiler about functionality a type must provide. It is Rust's equivalent of an interface:

```rust
pub trait Tool: Send + Sync {
    /// The unique name identifying the tool (e.g. "read_file").
    fn name(&self) -> &str;

    /// Machine-readable description for LLM prompt context.
    fn description(&self) -> &str;

    /// Required capability permission to invoke this tool.
    fn required_capability(&self) -> Capability;

    /// Validates arguments and executes the tool on the given computer.
    fn execute(&self, args: &serde_json::Value, computer: &mut Computer) -> Result<String, ToolError>;
}
```

To implement this trait for a concrete struct:
```rust
pub struct ReadFileTool;

impl Tool for ReadFileTool {
    fn name(&self) -> &str {
        "read_file"
    }

    fn required_capability(&self) -> Capability {
        Capability::ReadFile
    }

    fn execute(&self, args: &serde_json::Value, computer: &mut Computer) -> Result<String, ToolError> {
        let path = args.get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ToolError::InvalidArguments("Missing 'path'".into()))?;
        
        computer.read_file(path)
    }
}
```

---

### 2. Static Dispatch vs. Dynamic Dispatch (`Box<dyn Trait>`)

Rust offers two distinct ways to work with traits:

#### 1. Static Dispatch (Generics / Monomorphization)
```rust
fn run_tool<T: Tool>(tool: &T) { ... }
```
The compiler generates a dedicated, specialized copy of `run_tool` for each concrete type `T`. It has zero runtime overhead (inlines directly), but every item in a collection must be the *exact same type*.

#### 2. Dynamic Dispatch (`dyn Tool`)
What if you want a registry holding **different** tools (`ReadFileTool`, `WriteFileTool`, `RunTestsTool`) in a single `HashMap`?
In Rust, `dyn Tool` is an **unsized type** (a trait object). Since the compiler doesn't know how many bytes each tool takes in memory, you cannot store `dyn Tool` directly.  
Instead, you put it behind a heap pointer: `Box<dyn Tool>`.

Look at [`ToolRegistry`](../src/tools.rs#L89-L92):
```rust
pub struct ToolRegistry {
    tools: HashMap<String, Box<dyn Tool>>,
}
```
- `Box<T>`: A smart pointer that allocates `T` on the heap. When the `Box` is dropped, the heap memory is freed.
- `Box<dyn Tool>`: Contains a pointer to the tool's data on the heap **plus a vtable pointer** to its trait methods. Calling `tool.execute(...)` does a fast indirect function call through the vtable.

---

### 3. Error Propagation with the `?` Operator

Look at how `read_file` in [`src/computer.rs`](../src/computer.rs#L77-L86) handles errors:

```rust
pub fn read_file(&self, relative_path: &str) -> Result<String, ToolError> {
    let full_path = self.resolve_safe_path(relative_path)?;
    let content = std::fs::read_to_string(&full_path)
        .map_err(|e| ToolError::ExecutionFailed(format!("Failed to read '{relative_path}': {e}")))?;
    Ok(self.truncate_output(&content))
}
```

Notice the **`?` operator** at the end of `self.resolve_safe_path(relative_path)?`:
- If `resolve_safe_path` returns `Ok(path)`, `?` unwraps the path and continues execution.
- If it returns `Err(tool_err)`, `?` **immediately returns** `Err(tool_err)` from the enclosing function.

It completely eliminates nested `if (err != null)` boilerplate from Go or `try/catch` cascades from Java!

---

### 4. Collections & Hashing: `HashMap` and `HashSet`

Rust's standard library provides robust hash collections in `std::collections`:

```rust
use std::collections::{HashMap, HashSet};

// Constructing a HashSet of capabilities
let granted = HashSet::from([Capability::ReadFile, Capability::SearchText]);

// Checking membership: O(1) time
if granted.contains(&tool.required_capability()) {
    // Permission granted!
} else {
    return Err(ToolError::CapabilityMissing(...));
}
```
To be used in a `HashSet` or as a `HashMap` key, a type must implement the `Hash` and `Eq` traits. That is why `Capability` in `src/tools.rs` has:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability { ... }
```

---

### 5. Safe Filesystem Operations: `Path` vs `PathBuf`

Just as `&str` is to `String`, `&Path` is to `PathBuf`:
- `&Path`: An unsized borrowed slice representing a filesystem path.
- `PathBuf`: An owned, mutable, heap-allocated path (like `std::filesystem::path` in C++ or `pathlib.Path` in Python).

#### Path Traversal Defense (from `src/computer.rs`)
Attackers often try directory traversal by injecting `../../../../etc/passwd` into tool parameters. Here is how `mini-harness` stops this at the type level:

```rust
use std::path::{Component, Path, PathBuf};

pub fn resolve_safe_path(&self, relative: &str) -> Result<PathBuf, ToolError> {
    let rel_path = Path::new(relative);

    // Reject absolute paths or paths containing parent traversal (`..`)
    for component in rel_path.components() {
        match component {
            Component::ParentDir => {
                return Err(ToolError::PathTraversalDenied(relative.to_string()));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ToolError::PathTraversalDenied(relative.to_string()));
            }
            _ => {}
        }
    }

    Ok(self.workspace.join(rel_path))
}
```
Using `rel_path.components()` parses the path according to OS rules, preventing sneaky bypasses like `foo/bar/../../baz`.

---

### 6. Safe Subprocess Execution with `std::process::Command`

In Python or Node.js, developers often write `os.system("sh -c " + cmd)`, opening severe shell-injection vulnerabilities.  
In Rust, `std::process::Command` passes arguments as discrete strings directly to OS syscalls (`execve` on Unix), completely bypassing shell parsing:

```rust
use std::process::Command;

let output = Command::new("cargo")
    .arg("test")
    .current_dir(&self.workspace)
    .output()
    .map_err(|e| ToolError::ExecutionFailed(format!("Failed to spawn cargo: {e}")))?;

let stdout = String::from_utf8_lossy(&output.stdout);
let stderr = String::from_utf8_lossy(&output.stderr);
```
No shell injection is possible because `"test"` is an isolated argument vector element, not part of a shell command string.

---

### 7. Hands-On Checkpoint: Adding a New Tool via Traits

To experience how Rust traits and dynamic dispatch work in practice, try implementing a new mock tool:

#### Mini-Exercise: Build an `EchoTool`
Look at how [`ReadFileTool`](../src/tools.rs) implements `Tool`. Write a minimal tool struct:
```rust
pub struct EchoTool;

impl Tool for EchoTool {
    fn name(&self) -> &str { "echo" }
    fn description(&self) -> &str { "Echoes back the provided message." }
    fn required_capability(&self) -> Capability { Capability::ReadFile }

    fn execute(&self, args: &serde_json::Value, _computer: &mut Computer) -> Result<String, ToolError> {
        let msg = args.get("message")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ToolError::InvalidArguments("Missing 'message' field".into()))?;
        Ok(format!("Echo: {msg}"))
    }
}
```

#### Why `Box<dyn Tool>` is Required
Try changing `HashMap<String, Box<dyn Tool>>` to `HashMap<String, dyn Tool>`. Run `cargo check`.
Observe the compiler error:
```text
error[E0277]: the size for values of type `dyn Tool` cannot be known at compilation time
```
*Takeaway:* Trait objects have dynamic size determined at runtime. In Rust, any unsized type must live behind a pointer (`&dyn Tool` or `Box<dyn Tool>`).

---

## Session 3 Companion: State and Context — I/O, Event Sourcing, Lifetimes & Combinators

In Session 3, we add durable state:
$$\text{Event Stream (JSONL)} \longleftrightarrow \text{In-Memory Session Reconstruction}$$

Files to inspect: [`src/store.rs`](../src/store.rs), [`src/controller.rs`](../src/controller.rs), [`tests/session3_test.rs`](../tests/session3_test.rs).

### 1. File I/O & Streaming: `BufReader` and `BufWriter`

When reading or writing files in Rust:
- `std::fs::File`: The raw OS file descriptor.
- `BufReader<File>`: Adds an in-memory buffer (typically 8KB). Instead of doing an expensive OS syscall for every single byte, it reads in bulk.

Look at [`replay` in `src/store.rs`](../src/store.rs#L198-L215):
```rust
use std::fs::File;
use std::io::{BufRead, BufReader};

pub fn replay(&self) -> Result<Session, io::Error> {
    let file = File::open(&self.path)?;
    let reader = BufReader::new(file);

    for line_result in reader.lines() {
        let line = line_result?;
        if line.trim().is_empty() {
            continue;
        }
        let event: Event = serde_json::from_str(&line)?;
        // apply event to rebuild session...
    }
    ...
}
```
`reader.lines()` returns an iterator yielding lines one by one without loading a 2GB file into memory all at once.

---

### 2. Dynamic & Structured JSON: `serde_json::Value`

Sometimes you don't know the exact schema of a payload in advance (for instance, arbitrary tool arguments).  
`serde_json::Value` is a standard Rust enum representing any valid JSON structure:

```rust
pub enum Value {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Value>),
    Object(Map<String, Value>),
}
```

You can inspect and extract typed data easily:
```rust
if let Some(status_val) = event.payload.get("status") {
    // Convert dynamically into a typed enum!
    if let Ok(status) = serde_json::from_value::<RunStatus>(status_val.clone()) {
        session.status = status;
    }
}
```

---

### 3. Zero-Cost Iterators and Functional Combinators

Rust embraces functional iterator chains. Unlike Python list comprehensions or JavaScript `.map().filter()`, **Rust iterators are completely lazy and compile down to raw loops with zero intermediate allocations**:

```rust
// Find the first markdown fence marker in a string
let candidate = ["```json", "```"].iter().find_map(|marker| {
    let start = trimmed.find(marker)?;
    let after = &trimmed[start + marker.len()..];
    let end = after.rfind("```")?;
    Some(after[..end].trim())
});
```

Common iterator combinators you'll see in the harness:
- `.map(|x| ...)`: Transforms each element.
- `.filter(|x| ...)`: Keeps elements matching a predicate.
- `.find_map(|x| ...)`: Maps elements to `Option<T>` and returns the first `Some(T)`.
- `.fold(init, |acc, x| ...)`: Reduces elements into a single accumulator.
- `.is_some_and(|x| ...)`: Clean shorthand on `Option<T>` returning true if `Some` and matching condition.

---

### 4. Lifetimes Explained Without the Headache

Lifetimes are often considered the hardest part of Rust. Here is the secret:  
**A lifetime `'a` is just a compile-time name for the scope during which a reference is valid.**

The borrow checker's sole job is to guarantee:  
> *No reference may outlive the data it points to.* (Preventing dangling pointers).

Most of the time, Rust infers lifetimes automatically via **Lifetime Elision Rules**:
```rust
// You write this:
fn first_word(s: &str) -> &str { ... }

// The compiler automatically infers this:
fn first_word<'a>(s: &'a str) -> &'a str { ... }
```
This signature simply says: *"The returned string slice borrows from the input string `s`. Therefore, the returned slice cannot be used after `s` is dropped."*

You only need to write explicit lifetimes when a function takes **multiple references** and the compiler cannot guess which one is being returned:
```rust
// We tell the compiler: the returned slice points to data inside `text`
fn extract_block<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let start = text.find(marker)?;
    Some(&text[start..])
}
```

---

### 5. Event Sourcing & Defensive State Reconstruction

In Session 3, we build event sourcing: instead of writing `session.save()` overwriting a file, we append immutable `Event` records to a `.jsonl` log.

To resume an interrupted session:
```text
Event 1: Task {"goal": "fix bug"} ──► Session created (Running)
Event 2: ModelDecision { ToolCall "read_file" } ──► Turn 1 added
Event 3: ToolResult { "content": "..." } ──► Observation recorded
Event 4: Status { "status": "Completed" } ──► Status updated to Completed
```

By replaying the iterator of events, we reconstruct the exact state in memory without needing a complex relational database.

---

### 6. Hands-On Checkpoint: Iterators & Borrow Checker in Action

Test your understanding of zero-cost iterators and the borrow checker:

#### Mini-Exercise: Filter and Map an Event Stream
Write a function that extracts all successful tool observation strings from a session's history:
```rust
fn extract_observations(session: &Session) -> Vec<&str> {
    session.turns.iter()
        .filter_map(|turn| turn.observation.as_deref())
        .collect()
}
```
Notice `.as_deref()`: it converts `&Option<String>` into `Option<&str>`, allowing zero-allocation borrowing of the underlying string slice!

#### The Aliasing + Mutation Trap
What happens if you try to mutate a vector while iterating through it?
```rust
let mut numbers = vec![1, 2, 3];
for n in &numbers {
    if *n == 2 {
        numbers.push(4); // Try to mutate `numbers` while borrowed!
    }
}
```
Run `cargo check`. The compiler immediately forbids it:
```text
error[E0502]: cannot borrow `numbers` as mutable because it is also borrowed as immutable
```
*Takeaway:* In Python or C++, modifying a collection during iteration leads to silent pointer invalidation or infinite loops. In Rust, it is a compile-time error.

---

## Session 4 Companion: Long Work and Proof — Closures, RAII, Memory & Mastery

In Session 4, we enforce verification:
$$\text{Propose Completion} \to \text{Physical Acceptance Check} \to \text{Proof or Rejection}$$

Files to inspect: [`src/plan.rs`](../src/plan.rs), [`src/eval.rs`](../src/eval.rs), [`src/controller.rs`](../src/controller.rs).

### 1. Closures and Higher-Order Functions (`Fn`, `FnMut`, `FnOnce`)

A **closure** is an anonymous function that can capture variables from its enclosing environment:

```rust
let needle = "PORT = 8080";
// The closure captures `needle` by reference:
let check = |content: &str| content.contains(needle);
```

#### The Three Closure Traits
Depending on how the closure captures variables, Rust automatically implements one of three traits:
1. `FnOnce`: Consumes/moves captured variables. Can only be called once.
2. `FnMut`: Mutably borrows captured variables (`&mut`). Can mutate environment across calls.
3. `Fn`: Immutably borrows captured variables (`&`). Can be called concurrently and repeatedly.

#### Verification Callbacks as Trait Objects
In [`src/eval.rs`](../src/eval.rs#L55-L57), each benchmark task specifies an acceptance check closure:
```rust
pub struct EvalTask {
    pub id: &'static str,
    pub prompt: &'static str,
    pub verification: Box<dyn Fn(&Session, &Computer) -> Result<(), String>>,
}
```
Notice `Box<dyn Fn(...) -> Result<(), String>>`:
- It stores any arbitrary closure as a boxed function pointer.
- It enables dynamic, customizable acceptance gates per task!

---

### 2. RAII (Resource Acquisition Is Initialization) & The `Drop` Trait

In languages like Go, you write `defer file.Close()`. In Java or Python, you write `try ... finally` or `with open(...)`.  
**In Rust, cleanup is 100% automatic via RAII and the `Drop` trait.**

When a variable goes out of scope, the compiler automatically calls its `drop(&mut self)` method:

```rust
{
    let temp_dir = tempfile::tempdir().unwrap();
    // Use temp_dir.path() as an isolated workspace...
} 
// <--- Right here, temp_dir goes out of scope!
// TempDir's `Drop` implementation runs and deletes the folder from disk.
```
No temporary files are ever leaked, even if a panic or early return occurs!

---

### 3. Memory Optimization: `format!` vs `write!`

In [`src/plan.rs`](../src/plan.rs#L85-L108), we render the checklist plan:

```rust
use std::fmt::Write;

pub fn render_summary(&self) -> String {
    let mut out = String::new();
    for item in &self.items {
        // write! formats directly into `out` without allocating intermediate Strings!
        let _ = writeln!(out, "- [{}] #{} {}", status_icon, item.id, item.title);
    }
    out
}
```

> **Why `write!` over `format!`:**  
> `format!("- [{}]", icon)` allocates a brand new `String` on the heap every single iteration of the loop, then copies it into `out`.  
> `write!(out, "- [{}]", icon)` writes formatted bytes directly into `out`'s existing capacity, performing **zero intermediate heap allocations**.

---

### 4. Code Quality & Ecosystem Tools: `clippy` and `rustfmt`

The Rust community prides itself on consistent, idiom-checked code:

```bash
# Run the Rust linter
cargo clippy
```
Clippy will catch nuanced pitfalls like:
- Recommending `.is_some_and(|x| ...)` instead of `.map_or(false, |x| ...)`
- Warning against unnecessary `.clone()` calls
- Detecting potential integer overflow or dead code

```bash
# Autoformat all code
cargo fmt
```
Rust code universally follows the exact same formatting rules across the entire world, eliminating stylistic bikeshedding in code reviews.

---

### 5. The Rosetta Stone: Translating Between Languages

| Concept | Python | TypeScript / JS | Go | Rust |
|---|---|---|---|---|
| **Nullability** | `None` / `Optional[T]` | `null` / `undefined` | `nil` | `Option<T>` (`Some` / `None`) |
| **Errors** | `try / except` | `try / catch` | `val, err := ...` | `Result<T, E>` (`Ok` / `Err`) + `?` |
| **Interfaces** | Abstract Base Classes | `interface` | `interface` | `trait` (`impl Trait for Struct`) |
| **Polymorphism** | Dynamic duck typing | Structural duck typing | Interface boxing | Generics (static) or `Box<dyn Trait>` |
| **Collections** | `dict`, `set`, `list` | `Map`, `Set`, `Array` | `map[K]V`, `[]T` | `HashMap<K,V>`, `HashSet<T>`, `Vec<T>` |
| **Memory Mgmt** | Reference counting + GC | V8 Tracing GC | Tracing concurrent GC | Compile-time Ownership & Borrowing |
| **Cleanup** | `with` (context manager) | `using` (TS 5.2+) | `defer` | RAII (`Drop` trait) |
| **Strings** | `str` (immutable, UTF-8) | `string` (UTF-16) | `string` (immutable UTF-8) | `String` (owned) / `&str` (borrowed slice) |

---

### 6. Compiler Diagnostics Cheat Sheet

When the Rust compiler gives an error, don't panic! It is the most helpful compiler in computer science. Here is how to interpret the most common errors:

#### 1. "cannot borrow `*self` as mutable, as it is also borrowed as immutable"
- **Cause:** You are trying to read from a container while mutating it at the same time.
- **Fix:** Clone the data you need to read first, or finish reading before mutating.

#### 2. "borrow of moved value"
- **Cause:** You passed a variable by value to a function or assigned it, and then tried to use it again.
- **Fix:** Pass a reference (`&var`) instead, or call `.clone()` if you truly need an independent copy.

#### 3. "mismatched types: expected `String`, found `&str`"
- **Cause:** A function expects an owned `String`, but you supplied a borrowed string literal `&str`.
- **Fix:** Call `.to_string()` or `.to_owned()` on the `&str`.

#### 4. "the size for values of type `dyn Trait` cannot be known at compilation time"
- **Cause:** You tried to store a trait object directly on the stack or in a struct field.
- **Fix:** Wrap it in a pointer: `Box<dyn Trait>` or `&dyn Trait`.

---

### 7. Hands-On Checkpoint: Custom Verification Gate & Clippy Audit

Wrap up your journey with production-grade verification and linting:

#### Mini-Exercise: Write an Acceptance Verification Gate
In [`src/eval.rs`](../src/eval.rs), verification gates are boxed closures: `Box<dyn Fn(&Session, &Computer) -> Result<(), String>>`.  
Write a custom verification closure that checks whether a file `result.txt` exists in the computer workspace and contains `"PASSED"`:
```rust
let verify_passed = Box::new(|_session: &Session, computer: &Computer| -> Result<(), String> {
    let content = computer.read_file("result.txt")
        .map_err(|e| format!("Could not read result.txt: {e}"))?;
    if content.contains("PASSED") {
        Ok(())
    } else {
        Err("result.txt did not contain 'PASSED'".to_string())
    }
});
```

#### Run the Production Linter Gate
Run:
```bash
cargo clippy -- -D warnings
```
If your code passes this without warnings, congratulations! You are writing clean, idiomatic, production-ready Rust code.

---

## Conclusion & Next Steps

You now possess the foundational mental model required to read, modify, and extend `mini-harness` with confidence:
1. **Explore the code:** Check out [`src/main.rs`](../src/main.rs) and see how CLI commands dispatch into each session module.
2. **Run the benchmarks:** Execute `cargo run -- eval` to watch the 10-task verification suite grade the harness.
3. **Add your own tool:** Try creating a new struct implementing `Tool` in `src/tools.rs` (e.g. an environment variable reader or HTTP request tool) and registering it in `ToolRegistry::default()`.

## Redesign Rust practice

- Session 1: see `Message`, `Completion`, optional token counts, and the `Send` bound on `Model`. Each fake model has its own decision queue.
- Session 2: read `process.rs` for ownership of child handles, scoped threads draining pipes, and cooperative cancellation using `AtomicBool`. Read `ssh.rs` for structured transport over stdin and stdout.
- Session 3: see `JsonlStore::append` for `sync_data`, replay for correlated events, and `limbs.rs` for Cargo lockfiles, path dependencies, and Git ref updates.
- Session 4: read `delegation.rs` for owned worker state, `JoinHandle`, `Arc<AtomicBool>`, and `Drop` cleanup. The parent reserves child steps and can inspect or join the child without sharing its mutable context.
