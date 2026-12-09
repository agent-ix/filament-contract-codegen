//! The strategy subsystem: generated proptest strategies and tri-state harnesses (AD-004, FR-002,
//! FR-008 to FR-013).
//!
//! Typed comparison admission, constructive populations, deterministic census and numeric
//! strategy generation live here.

// Shared structured strategy diagnostics.
pub mod diagnostic;
// Shared relation model for V2 checked-clause consumers.
pub mod relation;
// Shared bounded relation census and constructive populations.
pub mod census;
pub mod population;
// Typed V2 direct-comparison admission; independent of V1 bound projections.
pub mod comparison;
// V2 constructive population and complete deterministic census.
pub mod numeric_population;
// Atomic V2 numeric strategy generation and campaign runner source.
pub mod numeric;
// Implements: FR-011-AC-13
pub mod selected_claim;
