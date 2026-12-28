//! The routed subsystem: capability settlement and generation for routed items (AD-004, FR-019,
//! FR-022, FR-026).
//!
//! The capability settlement point and the generation arm that runs a routed backend kind live
//! here.

pub mod feasibility;
pub mod live_coverage;
pub mod verus_candidate;

// The value types settlement is written in; below both arms.
pub mod vocabulary;
// Capability settlement.
// Implements: FR-019
pub mod capability;
// The generic negotiation arm every admitted registration has.
// Implements: FR-711
pub mod generic;
// Production package access lives in the shared core; these controls exercise routed use.
#[cfg(test)]
mod contract_package_tests;
// Generation for items the driver has already settled and routed.
// Implements: FR-022
pub mod generate;

// Private orchestration controls need routed generation and Kani execution together.
#[cfg(all(test, target_os = "linux"))]
#[path = "../../../../tests/it/kani_scalar_native_private.rs"]
mod scalar_native_private;
// IR-631: the falsified-run replay join needs the same private re-sealing seam.
#[cfg(all(test, target_os = "linux"))]
#[path = "../../../../tests/it/scalar_replay_real_kani_private.rs"]
mod scalar_replay_real_kani_private;
// Solver run records and evidence mapping for FSL-authored queries.
pub mod smt;
