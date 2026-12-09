//! Routed generation and solver evidence subsystem.
#![forbid(unsafe_code)]
#[path = "routed/mod.rs"]
pub mod routed;

pub use filament_codegen_core::core;
pub use filament_codegen_kani_gen::kani as kani_gen;
pub use filament_codegen_kani_run::kani as kani_run;
pub use filament_codegen_oracle::oracle;
pub use filament_codegen_replay::replay;
pub use filament_codegen_strategy::strategy;

pub mod kani {
    pub use filament_codegen_kani_gen::kani::{abi, census, generate, identity, tractability};
    pub use filament_codegen_kani_run::kani::{classify, output, run, terminal};
}
