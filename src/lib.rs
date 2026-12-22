//! A teaching harness with one controller and four cumulative labs.
//!
//! Start with [`controller::run`], [`types::Decision`] and [`model::FakeModel`].
//! Open [`tools`] and [`computer`] for the action boundary. The local backend
//! assumes trusted fixtures. [`ssh`] transports requests to an independently
//! isolated worker. [`process`] bounds captured output and process duration.
//!
//! [`store::replay_session`] reconstructs recorded state. [`context`] selects
//! a bounded view for the next turn. [`controller::run_with_verification`]
//! checks completion and coordinates independent child sessions.
//! [`limbs`] retains and rebuilds ordinary Cargo source trees under a session policy.
//! [`eval`] exercises ten offline scenarios.

pub mod computer;
pub mod context;
pub mod controller;
mod delegation;
pub mod eval;
mod limb_example;
pub mod limbs;
pub mod model;
pub mod plan;
pub mod process;
pub mod resources;
pub mod ssh;
pub mod store;
pub mod tools;
pub mod types;
