//! Typed access to admitted V2 clause conditions and their model-owned fields.

pub mod clause;

/// Shared typed walkers for admitted checked terms.
pub mod checked_term;
/// Typed graph and operation access for state-frame clauses.
pub mod frame;
/// Fallible structural node identity conversion at the IR/FSL boundary.
pub mod node_key;
/// Re-encoding of an admitted package with every sidecar its closure carries.
pub mod original_encoding;
/// Typed scalar node and operation access.
pub mod scalar;
/// Shared scalar bound readers used by scalar and equality oracles.
pub mod scalar_bounds;
pub mod traversal;
