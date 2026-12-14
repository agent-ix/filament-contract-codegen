//! Constructive strategy generation subsystem.
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate self as filament_contract_codegen;

pub mod strategy;

pub use filament_codegen_core::core;
pub use filament_codegen_oracle::oracle;

#[cfg(test)]
pub use filament_codegen_replay::{
    parse_assertion_playback, StateFrameIdentity, WitnessDecodeLimits,
};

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
pub use filament_codegen_kani_gen::kani::generate::frame::StateFrameRoleIdentities;

#[cfg(test)]
pub use filament_codegen_replay::replay::InvocationDocumentRef;

#[cfg(test)]
#[path = "../../../tests/common/test_invocation.rs"]
mod test_invocation;
#[cfg(test)]
pub(crate) use test_invocation::test_invocation_ref;
