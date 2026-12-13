//! Kani output reading, process execution, and terminal classification.
pub mod classify;
pub mod output;
pub mod run;
pub mod terminal;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use filament_codegen_kani_gen::kani::{abi, generate, identity, tractability};
