//! Kani execution and result reading subsystem.
#![forbid(unsafe_code)]
pub mod kani;

pub use filament_codegen_core::core;
pub use filament_codegen_kani_gen::kani as kani_gen;
pub use filament_codegen_oracle::oracle;
