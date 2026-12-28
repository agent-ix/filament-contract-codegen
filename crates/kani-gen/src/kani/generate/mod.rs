//! The one Kani generator: the request and result vocabulary, the negotiation entry and the
//! family lowerers.

// Dependency census validation shared with bounded corpus generation.
mod agreement;
pub mod caller_text;
pub mod census_validation;
/// The concrete resolver loan for an FSL prepared proof member.
pub mod checked_invocation;
/// Syntax emission from the shared checked proof program and Kani material.
pub mod checked_program;
pub mod checked_rule;
pub mod context;
// Admitted V2 clause lowering.
pub mod clause;
// Bounded collection claims over admitted V2 model fields.
pub mod collection;
// Symbolic graph claims at exact state-clause argument paths.
pub mod graph;
// The enum scalar comparison family (FR-049).
pub mod enum_scalar;
// The IEEE float scalar comparison family (FR-053).
pub mod float_scalar;
// The finite state-method family.
pub mod constrained;
// The bounded-Kani corpus family.
pub mod corpus;
// The state-frame family.
// Implements: FR-015 (IR-412: state-clause operation contract and frame effects).
pub mod frame;
// The Kani family lowerings over Contract IR.
pub mod lower;
// `negotiate_kani_obligations`, the one public generation entry.
pub mod negotiate;
// The request and result vocabulary every family speaks.
pub mod outcome;
// The validated harness path and the persisted per-harness record.
pub mod record;
// The single Kani input for a linked Rust implementation.
#[cfg(test)]
mod role_parity_tests;
pub mod rule_function;
// The scalar family.
pub mod scalar;
// The bounded-shadow generator and its refinement obligation (FR-028-AC-13 to AC-20).
pub mod shadow;

// Validated private descriptions and their pure renderer.
mod render;
mod spec;

// The private libtest fixture returns the existing sealed output, never a HarnessSpec.
#[cfg(any(test, feature = "test-support"))]
pub fn unsatisfiable_harness_for_test() -> crate::kani::identity::KaniScalarObligationHarness {
    render::tests::unsatisfiable_harness()
}

// A false-bound paired-run control uses the same renderer and origin sealing as production.
#[cfg(any(test, feature = "test-support"))]
pub fn false_bound_harness_for_test(
    original: &crate::kani::identity::KaniScalarObligationHarness,
    artifacts: &[crate::core::artifact::Artifact],
) -> crate::kani::identity::KaniScalarObligationHarness {
    scalar::false_bound_harness_for_test(original, artifacts)
}
