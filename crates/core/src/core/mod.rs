//! The leaf of the crate: the shared primitives every other directory builds on (AD-004).
//!
//! `core` imports nothing else in this crate. The generated file and the validated bundle, the
//! generation diagnostic vocabulary, source-map records, the identity newtypes of a generated
//! harness, the shared naming helpers and the version profile live here.

/// Admission of machine operations shared by the Rust proof generators.
pub mod agreement;

// The generated file and the validated bundle every generator builds.
// Implements: FR-005
pub mod artifact;
// The one caller of filament-canonical's RFC 8785 encoder and digest.
// Implements: FR-016-AC-21
pub mod canonical;
// Typed access to one admitted FR-330 package.
// Implements: FR-039
pub mod contract_package;
// The generation diagnostic vocabulary, below every generator.
pub mod diagnostic;
// Identity newtypes of a generated harness.
pub mod identity;
// Native expressions shared by lowering and Exact agreement proofs.
pub mod machine;
// The one typed access layer for admitted V2 clause conditions.
pub mod ir;
// Bounded readable name components, unique names and symbol derivation.
// Implements: FR-022
pub mod naming;
// Selected native integer capacity and interval decisions.
pub mod native_integer;
// The version profile: the emitted oracle crate manifest, written once.
pub mod profile;
// Header identity for each generated Rust artifact.
pub mod provenance;
// One spelling for generated signed i128 literals.
pub mod rust_literal;
// Source-map records tracing generated source to a clause.
pub mod source_map;
// The driver's typed per-occurrence requirement-record input.
// Implements: FR-022
pub mod requirement;

/// The checked finite value representation for proof lowering and playback.
pub mod shape;

// Target-owned scratch allocation shared by subsystem unit tests.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub mod composite_authority;
pub mod scalar_authority;

pub mod fsl_replay;
