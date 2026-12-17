//! Kani execution and result reading subsystem.
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate self as filament_contract_codegen;

#[cfg(test)]
#[path = "../../../tests/common/generation_context.rs"]
mod generation_context;

pub mod kani;

pub use filament_codegen_core::core;
pub use filament_codegen_kani_gen::kani as kani_gen;
pub use filament_codegen_oracle::oracle;

#[cfg(test)]
pub use filament_codegen_core::core::{artifact::Artifact, test_support};

#[cfg(test)]
pub use filament_codegen_kani_gen::kani::{abi, census, generate, identity, tractability};

#[cfg(test)]
pub use filament_codegen_kani_gen::kani::generate::rule_function::OwnedRuleFunctionLink;

#[cfg(test)]
pub use kani::output::playback::{parse_assertion_playback, WitnessDecodeLimits};

#[cfg(test)]
pub use filament_codegen_replay::replay::{
    frame::{
        FrameReplay, FrameReplayError, FrameReplayInputs, SelectedFrameItem, SelectedFrameTarget,
    },
    function::{DependencyLock, LockedSource, ProvidedDocument, ReplayClocks, ReplayInputs},
    state_clause::{
        invariant::InvariantReplayInputs, DocumentLabel, StateClauseReplayInputs,
        StateObjectAddress,
    },
};

#[cfg(test)]
pub use filament_codegen_kani_gen::kani::{
    generate::{
        negotiate::negotiate_kani_obligations,
        outcome::{constrained::*, *},
    },
    identity::ProofCeilings,
};

#[cfg(test)]
pub use filament_codegen_kani_gen::kani::identity::{
    constrained::KaniConstrainedMethodHarness, StateFrameIdentity,
};

#[cfg(test)]
pub use filament_codegen_replay::replay::InvocationDocumentRef;
