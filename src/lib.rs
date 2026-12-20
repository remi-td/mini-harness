//! # Mini-Harness: The Minimal Modern AI Harness
//!
//! A practical educational series and minimal, production-principled Rust implementation
//! of an agentic harness.
//!
//! > **One-Sentence Specification:**
//! > A sessionful Rust program that presents a model with bounded task context and a typed
//! > capability catalogue, validates each requested effect, executes only within a pre-provisioned
//! > computer, records normalized observations durably, and terminates under explicit budget and
//! > evidence rules.
//!
//! ---
//!
//! ## The Pedagogical Curriculum: 4 Cumulative Sessions
//!
//! The codebase is structured around four progressive milestones, corresponding to the
//! standalone guides in the `sessions/` directory:
//!
//! 1. **[Session 1: The Loop](crate::controller::run)** (`sessions/01-the-loop.md`)
//!    - *Central Question*: How does a model become an agent?
//!    - *Key Concepts*: Inversion of control, state machines, typed [`Decision`](crate::types::Decision)s,
//!      `decide -> act -> observe`, deterministic offline testing with [`FakeModel`](crate::model::FakeModel),
//!      and real-world foundation model bridge with [`OpenRouterModel`](crate::model::OpenRouterModel).
//!
//! 2. **[Session 2: The Action Boundary](crate::tools)** (`sessions/02-the-action-boundary.md`)
//!    - *Central Question*: How does an agent act without arbitrary ambient authority?
//!    - *Key Concepts*: Pre-authorized [`Capability`](crate::tools::Capability) allowlists,
//!      typed [`ToolSpec`](crate::tools::ToolSpec) contracts with JSON schema validation,
//!      isolated [`LocalComputer`](crate::computer::LocalComputer) sandboxes, path traversal
//!      defenses (`../../` rejection), output bounding (preventing context blowout), and
//!      strict ban on arbitrary shell command injection.
//!
//! 3. **[Session 3: State and Context](crate::store)** (`sessions/03-state-and-context.md`)
//!    - *Central Question*: How does an agent work beyond short chat transcripts?
//!    - *Key Concepts*: Event-sourcing over transcripts, append-only [`JsonlStore`](crate::store::JsonlStore),
//!      100% replay fidelity via [`replay_session`](crate::store::replay_session), session resumption after crashes,
//!      trust-ordered bounded context compaction ([`build_context`](crate::context::build_context)),
//!      and multi-faceted stopping rules (step limits + error threshold budgets).
//!
//! 4. **[Session 4: Long Work and Proof](crate::plan)** (`sessions/04-long-work-and-proof.md`)
//!    - *Central Question*: How do we guarantee work is complete without micromanagement?
//!    - *Key Concepts*: Typed plan checklists ([`Plan`](crate::plan::Plan)), safe bounded line mutations
//!      ([`edit_file`](crate::computer::Computer::edit_file)), evidence-based completion gates
//!      ([`AcceptanceCriteria`](crate::types::AcceptanceCriteria) rejecting unproven `Final` proposals),
//!      automated 10-task benchmark evaluation ([`run_evaluation`](crate::eval::run_evaluation)),
//!      and sub-agent self-invocation (`launch_harness`).
//!
//! ---
//!
//! ## The 7 Core Responsibilities of an Agentic Harness
//!
//! An LLM is a stateless token generator ($f(\text{context}) \to \text{tokens}$). The harness is the
//! engine of agency. Every modern harness fulfills seven fundamental responsibilities:
//!
//! ```text
//! Task + Prior Facts ───► [1. Context Construction] ───► Model Decision
//!                                                               │
//!                                 Final Answer                  │ Tool Request
//!                                      │                        ▼
//!                                      └── [2. Policy & Capability Checks]
//!                                                               │
//!                                                               ▼
//!                                      [3. Sandboxed Agent Computer]
//!                                                               │
//!                                                               ▼
//!         [4. Durable Event Store] ◄─── [5. Normalized Bounded Observation]
//!                    │                                          │
//!                    └──────────────────────────────────────────┴──► Next Turn (Loop)
//! ```
//!
//! 1. **Session State**: The task, run status, budgets, and trajectory live strictly outside the model.
//! 2. **Context Construction**: A curated, trust-ordered, bounded view of state is generated each turn.
//! 3. **Decision Protocol**: The model can either finish or request one typed tool action.
//! 4. **Tool Contract & Policy**: Arguments are schema-validated; tool permissions are code-enforced.
//! 5. **Agent Computer**: Tools operate inside a named, constrained workspace, never the ambient host.
//! 6. **Observation & Event Record**: Results are normalized, bounded, and appended to durable history.
//! 7. **Controller & Stopping Rules**: The harness owns loop termination, budgets, and verification gates.
//!
//! ---
//!
//! ## Recommended Reading Order
//!
//! To understand the harness from first principles, read the modules in this sequence:
//!
//! 1. [`types`]: The foundational domain vocabulary (`Decision`, `RunStatus`, `Budget`, `Turn`, `Event`).
//! 2. [`model`]: The model abstraction, parser, fake test harness, and OpenRouter adapter.
//! 3. [`computer`]: The physical execution sandbox and path traversal defenses.
//! 4. [`tools`]: The capability allowlist and typed tool contract registry.
//! 5. [`store`]: The append-only event store and deterministic replay engine.
//! 6. [`context`]: Trust-ordered context construction and sliding-window compaction.
//! 7. [`controller`]: The central control loops driving turns, handling errors, and verifying proof.
//! 8. [`plan`]: Structured checklist state for multi-step progress tracking.
//! 9. [`eval`]: Automated 10-task benchmark suite testing the entire harness against real failure modes.

pub mod computer;
pub mod context;
pub mod controller;
pub mod eval;
pub mod model;
pub mod plan;
pub mod store;
pub mod tools;
pub mod types;

pub mod process;

mod delegation;

pub mod limbs;

pub mod ssh;
