//! Routed generation and solver evidence subsystem.
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate self as filament_contract_codegen;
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
    #[cfg(test)]
    pub use filament_codegen_kani_run::kani::test_support;
    pub use filament_codegen_kani_run::kani::{classify, output, run, terminal};
}

#[cfg(test)]
pub use crate::core::artifact::Artifact;
#[cfg(test)]
pub use crate::core::requirement::{
    RequirementOccurrence, RequirementRecordInput, RequirementRecords, RoutedRequirement,
};
#[cfg(test)]
pub use filament_codegen_oracle::oracle::{
    equality::{CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind},
    function::{ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem, FunctionParameter},
};
#[cfg(test)]
#[path = "../../../tests/checked_package_support/evidence.rs"]
pub mod checked_package_evidence;
#[cfg(test)]
pub use crate::core::contract_package::{
    routed_contract_lowering_profile, ContractDriverResultSelection, ContractRequestPosition,
};
#[cfg(test)]
pub use filament_codegen_kani_run::kani::output::playback::WitnessDecodeLimits;
#[cfg(test)]
pub use filament_codegen_kani_run::kani::terminal::{scalar_run_terminal_value, ScalarSettlement};
#[cfg(test)]
pub use filament_codegen_replay::replay::{
    function::{LockedSource, ReplayInputs},
    scalar::SCALAR_PLAYBACK_BYTES,
    scalar_builder::{OriginalScalarContext, ScalarDriverObservation, ScalarSentRequest},
};
#[cfg(test)]
pub use routed::generate::{
    generate_routed, generate_routed_admitted, generate_routed_native, GenerationContexts,
    KaniGenerationContext, KindOutput, RoutedGeneration, RoutedGenerationError,
    RoutedGenerationItem, RoutedGenerationReadError, RoutedGenerationSourceError,
    RoutedItemConstructionError, RoutedItemOutput,
};
#[cfg(test)]
pub use routed::vocabulary::{
    BackendProfile, Candidate, CapabilityKind, Cause, Dynamics, EvidenceKind, ExtentClassification,
    ExtentDomain, FairnessKind, ItemRequirements, KaniFormFamily, KaniFormIdentity, KaniFormName,
    KaniObligationRole, KaniStateFrameRole, Mode, NegotiationDescriptor, ObligationForm,
    ProviderOrigin, Reduction, RequestedEvidence, Requirement, SettlementDisposition,
    StateGraphForm,
};

#[cfg(test)]
pub(crate) fn empty_model_packages() -> fsl_model_intake::ModelPackageInput {
    fsl_model_intake::ModelPackageInput::new()
}

#[cfg(test)]
pub(crate) fn test_invocation_ref() -> replay::InvocationDocumentRef {
    replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}

#[cfg(test)]
pub(crate) fn function_source_observation(
    invocation: &replay::InvocationDocumentRef,
    identity: filament_semantic_value::value_path::ObservationIdentity,
) -> replay::function::FunctionSourceObservation {
    let invocation_document = serde_json::json!({
        "format": "filament.state.invocation/v1",
        "identity": {
            "authority": invocation.authority,
            "identity": invocation.identity,
            "revision_namespace": invocation.revision_namespace,
            "revision": invocation.revision,
        },
        "context": "test:context",
        "operation": "test:function",
        "self": {"population": "test:population", "key": "test:self"},
        "pre": {"identity": {"authority": identity.authority, "identity": identity.identity}},
        "post": {"identity": {"authority": "agent-ix", "identity": "test:post-snapshot"}},
        "parameters": {},
        "result": null,
        "created": [],
        "deleted": [],
    })
    .to_string()
    .into_bytes();
    let pre_snapshot_document = serde_json::json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": identity.authority, "identity": identity.identity},
        "observation": "pre",
        "populations": [],
    })
    .to_string()
    .into_bytes();
    replay::function::FunctionSourceObservation {
        identity,
        invocation_document,
        pre_snapshot_document,
    }
}
