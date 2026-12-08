//! The strategy subsystem: generated proptest strategies and tri-state harnesses (AD-004, FR-002,
//! FR-008 to FR-013).
//!
//! Typed comparison admission, constructive populations, deterministic census and numeric
//! strategy generation live here.

// Shared structured strategy diagnostics.
pub(crate) mod diagnostic;
// Shared relation model for V2 checked-clause consumers.
pub(crate) mod relation;
// Shared bounded relation census and constructive populations.
pub(crate) mod census;
pub(crate) mod population;
// Typed V2 direct-comparison admission; independent of V1 bound projections.
pub(crate) mod v2_comparison;
// V2 constructive population and complete deterministic census.
pub(crate) mod v2_population;
// Atomic V2 numeric strategy generation and campaign runner source.
pub(crate) mod v2_numeric;
// Implements: FR-011-AC-13
pub(crate) mod v2_selected_claim;
