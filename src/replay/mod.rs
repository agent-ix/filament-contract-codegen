//! The replay subsystem: decoding a Kani witness and replaying it natively (AD-004, FR-016,
//! FR-024).
//!
//! The witness decode types a Kani playback against the persisted argument bindings, and the
//! function and frame replays build FSL's replay request from the decoded values.

// Binding of FSL composite reports to their retained sent claim.
// Implements: FR-033-AC-9, FR-029-AC-28
pub(crate) mod composite;
pub(crate) mod composite_artifact;
// Original checked-package Eq construction and public verified-shadow invocation.
pub(crate) mod composite_builder;
// Playback decode and operand rebuild through a composite shadow identity's leaf bindings.
// Implements: FR-025-AC-9, FR-033-AC-2, FR-033-AC-3, FR-033-AC-4, FR-033-AC-5
pub(crate) mod composite_leaves;
// The shadow-aware production route of a composite bounded-shadow run.
// Implements: FR-029-AC-19, FR-029-AC-25, FR-029-AC-30, FR-033-AC-19
pub(crate) mod composite_shadow_route;
// Native replay of a frame counterexample.
// Implements: FR-015-AC-33
pub(crate) mod frame;
// FCD-backed model package intake for the FSL replay facade.
pub(crate) mod intake;
// The replay adapter for a function counterexample.
// Implements: FR-016
pub(crate) mod function;
// The function-contract obligation identity of the function path.
// Implements: FR-016-AC-21
pub(crate) mod obligation;
// Bounded integer scalar playback and operand-domain validation.
pub(crate) mod scalar;
pub(crate) mod scalar_builder;
// Native replay of a postcondition state-clause counterexample.
// Implements: FR-024-AC-11
pub(crate) mod state_clause;
// Joins a real Kani witness to the generator's own persisted obligation schema.
pub(crate) mod witness;
