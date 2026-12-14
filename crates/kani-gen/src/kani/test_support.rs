use crate::kani::identity::ProofCeilings;

#[path = "../../../../tests/common/obligation_identity.rs"]
mod obligation_identity;
pub use obligation_identity::{clause_obligation, fixture_obligation};

#[path = "../../../../tests/common/proof_ceilings.rs"]
pub mod proof_ceilings;
