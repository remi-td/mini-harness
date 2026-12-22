# Rust on the go · Mini-Harness companion

Use this guide alongside the [four labs](../README.md). Each section follows a specific value through the program. The snippets are excerpts and small exercises. The linked modules contain complete implementations.

| Start here | Follow this value | Rust ideas |
|---|---|---|
| [Lab 1](#lab-1) | A proposed decision | Structs, enums, borrowing, Serde and errors |
| [Lab 2](#lab-2) | A checked file request | Traits, sets, paths and process ownership |
| [Lab 3](#lab-3) | An observation surviving a restart | I/O, iterators, lifetimes and crates |
| [Lab 4](#lab-4) | A child contribution | Closures, threads, sharing and cleanup |

## Find your way around

A Cargo package has a manifest. A crate is a compilation unit. This package has a library rooted at [lib.rs](../src/lib.rs) and a binary rooted at [main.rs](../src/main.rs). Each top-level Rust file in [tests](../tests) is a separate integration test crate. The package name contains a hyphen and the Rust import uses an underscore.

```rust
use mini_harness::types::{Decision, Session};
```

`mod types;` declares a module. `pub mod types;` also exports it. `use` brings names into scope. Within the library, `crate::types` starts at the library root.

```sh
cargo check --locked
cargo test --locked --test session1_test
cargo run --locked -- demo 1
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

Use `cargo fmt` to apply formatting to a working copy. A clean lint run checks specific patterns. Tests establish behavior under specific inputs.

## Lab 1

### Model the alternatives

Open [types.rs](../src/types.rs). A struct holds several values at once. A [Budget](../src/types.rs) carries a step ceiling, current charge, failure allowance and failure count. `usize` is an unsigned integer as wide as a pointer. The ceiling is a count, so compare with `>=` before spending another step.

```rust
let mut budget = Budget::new(2);
budget.increment_step();
assert!(!budget.is_exhausted());
budget.increment_step();
assert!(budget.is_exhausted());
```

`Budget::new` is an associated function. `increment_step(&mut self)` needs exclusive access. `is_exhausted(&self)` can inspect the same value through a shared borrow.

An enum carries exactly one variant at a time. Match a borrowed [Decision](../src/types.rs) to inspect its fields and leave the decision available for the journal.

```rust
match &decision {
    Decision::Final { text } => println!("Proposed {text}"),
    Decision::ToolCall { name, arguments, .. } => println!("{name} {arguments}"),
}
```

The `..` ignores remaining fields in that variant. Remove one arm in a scratch copy. The compiler reports a non-exhaustive match. A catch-all pattern would hide this particular omission.

### Follow ownership

```rust
let task = String::from("Report the port");
let session = Session::new("one", task, 3);
println!("{}", session.task);
```

The call moves the owned string. Using `task` again would trigger a moved-value error. Passing `task.as_str()` instead lets the constructor make its own string. `String` owns growable UTF-8 data. `&str` borrows valid UTF-8 bytes. Slicing by byte position requires a character boundary.

`Copy` permits implicit copies for small values such as `RunStatus`. `Clone` makes duplication explicit. Cloning a `String` copies its contents. Cloning an `Arc` shares the allocation. Read the type before judging the cost.

### Distinguish absence, failure and a proposal

`Turn::observation` is `Option<String>`. An accepted answer has no observation. A rejected final has feedback. Inspect it without moving the string.

```rust
if let Some(text) = turn.observation.as_deref() {
    println!("{text}");
}
```

A `Result<T, E>` distinguishes `Ok(T)` from `Err(E)`. [Model::complete](../src/model.rs) takes `&mut self`, `&[Message]`, `&[ToolSpec]` and a `Duration`. Slices borrow contiguous values without transferring ownership. A request can fail at the transport layer. A successful response can still contain a malformed decision, so `Completion` keeps usage alongside a second result.

[Serde](../src/types.rs) derives conversion code. `#[serde(tag = "type", rename_all = "snake_case")]` gives a decision its JSON discriminator. Native calls pass through the provider decoder. Both forms reach the same match.

```rust
let raw = r#"{"type":"final","text":"Done"}"#;
assert_eq!(parse_decision(raw).unwrap(), Decision::final_answer("Done"));
```

**Practice.** In [the first tests](../tests/session1_test.rs), compare `FakeModel::from_decisions` with `from_raw_outputs`. Which exercises the parser? Why does a queue need a mutable receiver?

## Lab 2

### Read a trait at the call site

The [Computer trait](../src/computer.rs) declares operations shared by the local and SSH backends. Here is a small function that works with either.

```rust
fn port_file(computer: &dyn Computer) -> Result<String, ComputerError> {
    computer.read_file("service.conf", Some(1), Some(1))
}
```

`&dyn Computer` borrows a trait object. The implementation is selected at runtime. The live CLI owns its choice in a `Box<dyn Computer>` and calls `as_ref()` to borrow it. A generic parameter such as `&impl Computer` instead lets the compiler specialize the function for a concrete type. The tool registry holds a vector of descriptions and dispatches operations by matching names.

### Decode, check, execute

```rust
let caps = HashSet::from([Capability::ReadFile, Capability::SearchText]);
assert!(caps.contains(&Capability::ReadFile));
assert!(!caps.contains(&Capability::WriteFile));
```

`HashSet` stores unique keys and requires `Eq` and `Hash`. [Capability](../src/tools.rs) derives both. A `HashMap` associates each key with a value, as in the child table. Iteration order is unspecified. The controller sorts grant names before comparing persisted authority.

Look for `serde_json::from_value` in [tools.rs](../src/tools.rs). A tagged file operation makes the required arguments explicit. `map_err` converts an error into the caller's vocabulary. `?` extracts the success value or returns an error early.

```rust
let file = computer.safe_resolve(path)?;
```

Here `computer` is a `LocalComputer`. `PathBuf` owns a path. `&Path` borrows one. `components()` identifies traversal at runtime, and `symlink_metadata` inspects links. A path value by itself carries no permission. These checks assume a stable directory tree.

### Trace the process handles

[process.rs](../src/process.rs) supplies arguments to `Command` individually and creates pipes. `take()` moves a pipe out of its `Option`, leaving `None`. Scoped threads drain both streams while the parent monitors the child. A scoped thread can borrow local data because it must finish before the scope exits.

**Practice.** Follow a `run_tests` target from [tools.rs](../src/tools.rs) to [computer.rs](../src/computer.rs). Locate the filter check, then follow a remote request into [ssh.rs](../src/ssh.rs). Explain why executing a Cargo build still requires OS isolation.

## Lab 3

### Read a journal defensively

[JsonlStore](../src/store.rs) owns a file handle and an exclusive writer lock. `write_all` handles short writes. `sync_data` asks the OS to persist file contents. The reader loads the small teaching journal, checks the final newline and parses each line. A broken final record matters because it can conceal an effect.

```rust
let events = JsonlStore::read_events(path)?;
let session = replay_session(&events)?;
```

The second function borrows a slice. The returned session owns its reconstructed data. A dynamic `serde_json::Value` carries each event payload. `serde_json::from_value::<Decision>` requires a valid typed decision. An unexpected event order also fails replay.

### Borrow just the strings you need

```rust
fn observations(session: &Session) -> Vec<&str> {
    session.turns.iter()
        .filter_map(|turn| turn.observation.as_deref())
        .collect()
}
```

`iter` borrows each turn. `filter_map` keeps the `Some` values, including error feedback. `collect` allocates a vector of borrowed slices. The text stays in the session. Lifetime elision connects the returned references to the sole borrowed input. With two borrowed inputs, spell out which one supplies the result.

```rust
fn find_text<'a>(session: &'a Session, needle: &str) -> Option<&'a str> {
    observations(session).into_iter().find(|text| text.contains(needle))
}
```

The lifetime describes a relationship. It cannot extend the owner's lifetime. Try clearing `session.turns` while planning to print one of these slices afterwards. Rust rejects the conflicting borrows.

### Read the Cargo graph

The [fixture workspace](../fixtures/reconcile/Cargo.toml) has two packages. The binary imports `arithmetic::difference` via a path dependency. The root lockfile records the resolution. Git records both packages' source files.

```sh
cargo test --locked --workspace --manifest-path fixtures/reconcile/Cargo.toml
cargo metadata --locked --offline --format-version 1 --manifest-path fixtures/reconcile/Cargo.toml
```

**Practice.** Find both manifest paths in the metadata and the edge from `reconcile` to `arithmetic`. Compare them with [Cargo execution](../src/limbs.rs). A lockfile alone cannot recover the contents of a local path dependency.

## Lab 4

### Read closures by what they do

A closure can use variables from an enclosing scope. In the first controller test, the callback appends to a vector. It can run repeatedly and requires mutable access to the captured vector.

```rust
let mut calls = Vec::new();
let mut remember = |name: &str| calls.push(name.to_owned());
remember("file");
remember("search");
assert_eq!(calls.len(), 2);
```

`FnOnce` permits consuming a capture. `FnMut` supports repeated calls through mutable access. `Fn` supports calls through a shared reference. `move` transfers captures into the closure. Its body determines which call traits it implements.

### Follow ownership across a thread

In [delegation.rs](../src/delegation.rs) each child owns its model, session, temporary workspace and journal. `Model: Send` permits moving a model to another thread. `Arc<AtomicBool>` lets controllers share a cancellation signal. A mutex guards the number of active inferences. The parent owns a `JoinHandle`. Taking it from an `Option` prevents a second join.

[Control](../src/controller.rs) releases a slot via `Drop`. The parent releases it before waiting for a child. Dropping the child table signals remaining workers and joins them. This is resource acquisition is initialization, or RAII. Cleanup runs on normal scope exit, early return and ordinary panic unwinding. A process kill can skip destructors, which is why durable recovery needs separate rules.

### Keep evidence independent

[Plan::render_summary](../src/plan.rs) uses `writeln!` with `std::fmt::Write` to append to one string. By contrast, the journal uses `std::io::Write` to write bytes to a file. Rendering a model-proposed checklist is independent of [AcceptanceCriteria::verify](../src/types.rs).

**Practice.** Modify a copy of the [verification test](../tests/session4_test.rs) to require two files with `FilesContain`. Leave one missing. Predict the failure count and check which event records rejection. Then inspect the [publication race](../tests/redesign_test.rs). Why does Rust ownership inside one process still leave a role for Git's lease?

## Compiler diagnostics at a glance

| Diagnostic | First thing to check |
|---|---|
| Borrow of moved value | Did a function take ownership when a borrow would suffice? |
| Cannot borrow as mutable | Is a shared reference used later? End its use before mutating. |
| Expected `String`, found `&str` | Does the receiver need an owned copy? Use `to_owned` when it does. |
| Size of `dyn Trait` unknown | Use a borrowed `&dyn Trait` or an owned `Box<dyn Trait>`. |
| Non-exhaustive patterns | Check which new outcome needs explicit handling. |

Return to [the course map](../README.md).
