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
pub(crate) fn test_invocation_ref() -> filament_codegen_replay::replay::InvocationDocumentRef {
    filament_codegen_replay::replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}
