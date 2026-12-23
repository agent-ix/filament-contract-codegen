//! Native replay subsystem.
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate self as filament_codegen_replay;
#[path = "replay/mod.rs"]
pub mod replay;

#[cfg(feature = "fixture-api")]
pub use filament_codegen_kani_gen::kani::identity::StateFrameIdentity;

#[cfg(feature = "fixture-api")]
pub use filament_codegen_kani_run::kani::output::playback::{
    parse_assertion_playback, WitnessDecodeLimits,
};
pub use replay::call_site_context;

pub use filament_codegen_core::core;
pub use filament_codegen_kani_gen::kani as kani_gen;
pub use filament_codegen_kani_run::kani as kani_run;

pub mod kani {
    pub use filament_codegen_kani_gen::kani::{abi, census, generate, identity, tractability};
    pub use filament_codegen_kani_run::kani::{classify, output, run, terminal};
}
