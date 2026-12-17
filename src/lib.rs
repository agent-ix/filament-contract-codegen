//! Deterministic Rust, property-test, proof, and evidence generation from Filament contracts.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use ix_trace_rs::implements;

// Integration fixture modules name this crate as an external dependency.
#[cfg(any(test, feature = "test-support"))]
extern crate self as filament_contract_codegen;

#[cfg(any(test, feature = "test-support"))]
/// Shared native frame capture recipe; enables no backend or production generation route.
pub mod state_frame_capture_support;

#[cfg(any(test, feature = "test-support"))]
#[path = "../tests/common/empty_model_packages.rs"]
/// Shared package-input fixture helpers for unit and downstream test-support builds.
pub mod model_packages_support;

#[cfg(any(test, feature = "test-support"))]
pub use model_packages_support::empty_model_packages;

#[cfg(any(test, feature = "test-support"))]
#[path = "../tests/checked_package_support/evidence.rs"]
/// Checked-package evidence fixtures for unit and downstream test-support builds.
pub mod checked_package_evidence;

// Private integration control needs internal generation and execution in the library test binary.
#[cfg(test)]
#[path = "../tests/it/kani_render_private.rs"]
mod kani_render_private;

#[cfg(test)]
#[path = "../tests/it/kani_graph_private.rs"]
mod kani_graph_private;

#[cfg(test)]
#[path = "../tests/common/generation_context.rs"]
mod generation_context;

#[cfg(test)]
#[path = "../tests/it/kani_graph_field_private.rs"]
mod kani_graph_field_private;

#[cfg(test)]
#[path = "../tests/it/kani_graph_domain_private.rs"]
mod kani_graph_domain_private;

#[cfg(all(test, target_os = "linux"))]
#[path = "../tests/it/kani_terminal_private.rs"]
mod kani_terminal_private;

// The leaf directory: artifact, diagnostic, identity, profile and source-map.
// `core` here is this crate's own layout module (the AD names the directory `core/`). In this
// file it shadows the extern `core` crate, so `crate::core::` is the explicit spelling.
pub use filament_codegen_core::core;
pub use filament_codegen_core::publication;
/// Roadmap tool choices and source-derived proof status for the FSL catalog.
pub mod proof_coverage;
/// Kani harness generation, execution, and output reading.
pub mod kani {
    pub use filament_codegen_kani_gen::kani::{abi, census, generate, identity, tractability};
    #[cfg(any(test, feature = "test-support"))]
    pub use filament_codegen_kani_run::kani::test_support;
    pub use filament_codegen_kani_run::kani::{classify, output, run, terminal};
}
// The oracle subsystem and its canonical operation catalog path.
pub use filament_codegen_oracle::oracle;
// The publication subsystem.

// Shared bounded child execution for proof backends and SMT solvers.
pub use filament_codegen_kani_run::kani::run::process;
// The routed subsystem.
pub use filament_codegen_routed::routed;
// CG-owned solver run evidence, implemented in the routed subsystem.
pub use routed::smt;
// One caller-owned default parser context for this process entry point.

/// Confined replay of a linked Rust function on a sealed user-source snapshot.
pub use filament_codegen_function_runner as function_runner;

/// Returns the explicit four-label invocation reference shared by test fixtures.
#[cfg(any(test, feature = "test-support"))]
pub fn test_invocation_ref() -> crate::replay::InvocationDocumentRef {
    crate::replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}

/// Builds the invocation and pre-snapshot inputs used by function replay unit fixtures.
#[cfg(any(test, feature = "test-support"))]
pub fn function_source_observation(
    invocation: &crate::replay::InvocationDocumentRef,
    identity: filament_semantic_value::value_path::ObservationIdentity,
) -> FunctionSourceObservation {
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
    FunctionSourceObservation {
        identity,
        invocation_document,
        pre_snapshot_document,
    }
}

// The replay subsystem.
pub use filament_codegen_replay::replay;
/// Coverage observations and live coverage orchestration.
pub mod evidence {
    pub use filament_codegen_oracle::evidence::*;
    pub use filament_codegen_routed::routed::live_coverage;
    pub use filament_codegen_routed::routed::live_coverage::*;
}
// The strategy subsystem.
pub use filament_codegen_strategy::strategy;

pub use strategy::census::{
    compute_census, render_boundary_constants, render_edge_constants, BoundaryCensus, CensusCase,
    CensusEdge, CensusNames, CensusRead, CensusTag, EdgeDirection, OutOfDomainCase,
    UnrepresentableEdge,
};
pub use strategy::comparison::{
    admit_v2_integer_comparison, V2ComparisonAdmission, V2ComparisonDiagnostic,
    V2ComparisonRefusal, V2IntegerOracle,
};
pub use strategy::numeric::{
    generate_v2_numeric_strategy, V2NumericBundle, V2NumericDiagnostic, V2NumericErrorCode,
    V2NumericIdentity, V2NumericPolicy, V2NumericRequest,
};
pub use strategy::numeric_population::{
    prepare_v2_numeric_population, V2NumericPopulation, V2PopulationDiagnostic,
};
pub use strategy::population::{
    render_population, side_values, Interval, PartnerRule, Population, PopulationRequest,
    PopulationSide, RenderedPopulation, SideValues, ValueSet, EXPECTATION_FIELD,
};
pub use strategy::relation::{ComparisonOperator, Domain, OperandPosition, Partner, Relation};
pub use strategy::selected_claim::{
    select_v2_claim_execution_point, V2SelectedClaimDiagnostic, V2SelectedClaimKey,
    V2SelectedClaimRequest,
};

#[cfg(any(test, feature = "test-support"))]
pub use filament_codegen_replay::replay::function::BoundedCorpusReplay;
pub use filament_codegen_replay::replay::function::BoundedCorpusReplayError;

pub use kani::generate::corpus::bounded_kani_corpus::{
    BoundedCorpusArtifacts, BoundedCorpusExpectation, BoundedCorpusFamily, BoundedCorpusRequest,
    CorpusGenerationError, CorpusProofDependencyGraph, CorpusRenderError, CorpusRenderErrorCode,
    EmittedCorpusIdentities, CORPUS_PROOF_GRAPH_SCHEMA,
};

/// Complete codegen result for one supported corpus case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedCorpusCase {
    /// Semantic family selected before lowering.
    pub family: BoundedCorpusFamily,
    /// Finite oracle prediction, distinct from a run-authenticated Kani outcome.
    pub expectation: BoundedCorpusExpectation,
    /// The exact Kani symbol whose playback is joined to this case's FSL source.
    pub harness_symbol: core::identity::HarnessSymbol,
    /// Generated roles derived from the same profile and finite input selection.
    pub artifacts: BoundedCorpusArtifacts,
}

impl From<filament_codegen_kani_gen::kani::generate::corpus::bounded_kani_corpus::BoundedCorpusCase>
    for BoundedCorpusCase
{
    fn from(
        value: filament_codegen_kani_gen::kani::generate::corpus::bounded_kani_corpus::BoundedCorpusCase,
    ) -> Self {
        Self {
            family: value.family,
            expectation: value.expectation,
            harness_symbol: value.harness_symbol,
            artifacts: value.artifacts,
        }
    }
}

impl BoundedCorpusCase {
    /// Replays one captured counterexample against this case's retained FSL package.
    #[allow(clippy::result_large_err)]
    #[implements("FR-024-AC-79")]
    #[cfg(any(test, feature = "test-support"))]
    pub fn replay_counterexample(
        &self,
        invocation: filament_semantic_value::value_path::InvocationDocumentRef,
        observation: FunctionSourceObservation,
        playback: &Playback<'_>,
        limits: WitnessDecodeLimits,
        output_owner: &mut fsl_foundation::budget::OutputAdmission,
    ) -> Result<ReplayVerdict, BoundedCorpusReplayError> {
        filament_codegen_replay::replay::function::replay_bounded_corpus_case(
            &self.artifacts,
            &self.harness_symbol,
            invocation,
            observation,
            playback,
            limits,
            output_owner,
        )
    }
}

/// Generates the complete codegen corpus case from one validated Contract IR input.
#[implements("FR-015-AC-124")]
pub fn generate_bounded_kani_corpus_case(
    ceilings: ProofCeilings,
    profile: &filament_contract_ir::kani::KaniProfile,
    dispatch: &filament_contract_ir::kani::DispatchIndex,
    input: &filament_contract_ir::kani::ValidatedFiniteInput,
    request: BoundedCorpusRequest,
    dependencies: &[ProofDependencyRequest<'_>],
    emitted: &mut EmittedCorpusIdentities,
) -> Result<BoundedCorpusCase, CorpusGenerationError> {
    filament_codegen_kani_gen::kani::generate::corpus::bounded_kani_corpus::generate_bounded_kani_corpus_case(
        ceilings,
        profile,
        dispatch,
        input,
        request,
        dependencies,
        emitted,
    )
    .map(Into::into)
}
pub use kani::generate::lower::bounded_kani_profile::{
    classify_bounded_kani_profile, BoundedKaniProfile,
};
pub use kani::generate::lower::finite_reference_graphs::{
    prepare_finite_graph_reaches, GraphLowering, GraphRequest,
};
pub use oracle::claim::{
    ClaimDisposition, ClaimMap, KaniUnsupportedReason, OracleGenerationError, UpstreamBlocker,
};
pub use oracle::scalar::{
    derive_exact_scalar_items, generate_exact_scalar_oracles, plan_exact_scalar_oracles,
    render_exact_scalar_plan, BooleanOperator, BoundForm, ClaimDerivationRefusal,
    ContractScalarError, DecimalOperator, EqualityOperandKind, ExactScalarClaim, ExactScalarItem,
    ExactScalarOperation, ExactScalarOracles, ExactScalarPlan, ExactScalarRefusal,
    GeneratedScalarClaim, IeeeArithmeticOperator, OperandRangeLimitKind, OperationClaim,
    OperationProvenance, OrderingOperandKind, QuantityOperator, RationalOperator, ScalarForm,
    EXACT_SCALAR_CRATE_NAME, SCALAR_LOWERING_SUPPORTED_TAGS, SCALAR_LOWERING_WORK_LIMIT,
};

pub use oracle::equality::{
    generate_composite_equality_oracles, CompositeEqualityClaim, CompositeEqualityItem,
    CompositeEqualityLimits, CompositeEqualityOracles, CompositeEqualityRefusal,
    CompositeOperationClaim, CompositeOperationProvenance, DeclarationRefusalCause,
    EqualityOperandDescriptor, EqualityOperatorKind, GeneratedCompositeEqualityClaim,
    IllTypedCauseKind, RecordedDescriptor, RecordedSchedule, RecursionEdgesKind,
    COMPOSITE_EQUALITY_CRATE_NAME, COMPOSITE_EQUALITY_LOWERING_WORK_LIMIT,
};

pub use oracle::equality::closure::{
    RecordedDeclaration, RecordedForm, RecordedMember, RecordedOperandTypes, RecordedPresence,
    RecordedType,
};

pub use oracle::function::owner_path::{
    apply_checked_function, checked_composite_declarations, checked_function_declarations,
    checked_function_key, select_checked_callable, selected_nested_call_site, CheckedFunctionError,
    CheckedFunctionErrorCode, CheckedFunctionResources, CheckedFunctionSource,
};

pub use oracle::function::kani_harness::{
    generate_kani_function_harness, KaniFunctionHarness, KaniFunctionRequest,
};
pub use oracle::function::{
    generate_exact_function_oracles, generate_function_schedules,
    generate_function_schedules_with_limits, CallPointKind, ExactFunctionBody, ExactFunctionClaim,
    ExactFunctionDeclaration, ExactFunctionItem, ExactFunctionOracles, ExactFunctionRefusal,
    FunctionParameter, FunctionScheduleClaim, FunctionScheduleDeclaration,
    FunctionScheduleDisposition, FunctionScheduleGeneration, FunctionScheduleItem,
    FunctionScheduleLimits, FunctionScheduleParameter, GeneratedExactFunctionClaim,
    LocationMapEntry, RecordedLocation, RecordedOrigin, RefusedFunctionBody, ScheduledFunctionBody,
    EXACT_FUNCTION_CRATE_NAME, EXACT_FUNCTION_LOWERING_WORK_LIMIT,
};

pub use oracle::function::schedule::{
    BlockId as FunctionScheduleBlockId, ControlAction as FunctionScheduleControlAction,
    ControlBlock as FunctionScheduleControlBlock, ControlEdge as FunctionScheduleControlEdge,
    EdgeCondition as FunctionScheduleEdgeCondition, Instruction as FunctionScheduleInstruction,
    LocationQueryRefusal as FunctionScheduleLocationQueryRefusal,
    LocationRecord as FunctionScheduleLocation, Occurrence as FunctionScheduleOccurrence,
    Operand as FunctionScheduleOperand, Operation as FunctionScheduleOperation,
    Schedule as FunctionBodySchedule, ScheduleRefusal as FunctionScheduleRefusal,
    ScheduledOperation as FunctionScheduledOperation, SsaSlot as FunctionScheduleSlot,
    ValueKind as FunctionScheduleValueKind, DEFAULT_GENERATION_WORK_LIMIT,
};

pub use evidence::common::BoundAnalysisState;
pub use evidence::live_coverage::{
    run_live_v2_numeric_coverage, LiveBoundCoverageError, LiveBoundCoverageLimits,
    LiveV2NumericCoverageRun,
};

pub use evidence::vacuity::{
    classify_clause, parse_llvm_coverage, ClauseCoverage, CoverageDiagnostic, CoverageErrorCode,
    LlvmCoverage, ProbeObservation, MAX_COVERAGE_BYTES,
};

pub use evidence::llvm::{
    analyze_v2_llvm_coverage, V2ClauseCoverageInput, V2CoverageAnalysis, V2_COVERAGE_FORMAT,
    V2_COVERAGE_SCHEMA,
};

#[cfg(test)]
mod source_guards {
    use std::{fs, path::Path};

    use syn::{visit::Visit, GenericArgument, ReturnType, Type};

    #[derive(Default)]
    struct StringResultReturns(Vec<String>);

    impl<'ast> Visit<'ast> for StringResultReturns {
        fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
            if function
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("test"))
            {
                return;
            }
            syn::visit::visit_item_fn(self, function);
        }

        fn visit_signature(&mut self, signature: &'ast syn::Signature) {
            if let ReturnType::Type(_, ty) = &signature.output {
                let Type::Path(result) = &**ty else {
                    syn::visit::visit_signature(self, signature);
                    return;
                };
                if result
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "Result")
                {
                    let Some(syn::PathArguments::AngleBracketed(arguments)) = result
                        .path
                        .segments
                        .last()
                        .map(|segment| &segment.arguments)
                    else {
                        syn::visit::visit_signature(self, signature);
                        return;
                    };
                    if arguments
                        .args
                        .iter()
                        .filter_map(|argument| match argument {
                            GenericArgument::Type(ty) => Some(ty),
                            _ => None,
                        })
                        .nth(1)
                        .is_some_and(is_string_type)
                    {
                        self.0.push(signature.ident.to_string());
                    }
                }
            }
            syn::visit::visit_signature(self, signature);
        }
    }

    fn is_string_type(ty: &syn::Type) -> bool {
        let syn::Type::Path(path) = ty else {
            return false;
        };
        let segments: Vec<_> = path
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        segments.as_slice() == ["String"]
            || matches!(segments.as_slice(), [root, module, name]
                if matches!(root.as_str(), "std" | "alloc" | "core")
                    && module == "string"
                    && name == "String")
    }

    fn rust_files(directory: &Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in fs::read_dir(directory).expect("read source directory") {
            let path = entry.expect("source entry").path();
            if path.is_dir() {
                rust_files(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    #[test]
    fn source_apis_do_not_return_string_errors() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&root, &mut files);
        let mut violations = Vec::new();
        for path in files {
            let source = fs::read_to_string(&path).expect("read Rust source");
            let syntax = syn::parse_file(&source).expect("source parses");
            let mut visitor = StringResultReturns::default();
            visitor.visit_file(&syntax);
            if !visitor.0.is_empty() {
                violations.push(format!("{}: {:?}", path.display(), visitor.0));
            }
        }
        assert!(
            violations.is_empty(),
            "untyped String errors: {violations:#?}"
        );
    }

    #[test]
    fn string_result_guard_recognizes_qualified_string_paths() {
        for source in [
            "fn plain() -> Result<(), String> { Ok(()) }",
            "fn standard() -> Result<(), std::string::String> { Ok(()) }",
            "fn alloc() -> Result<(), alloc::string::String> { Ok(()) }",
        ] {
            let syntax = syn::parse_file(source).expect("test source parses");
            let mut visitor = StringResultReturns::default();
            visitor.visit_file(&syntax);
            assert_eq!(visitor.0.len(), 1, "must reject {source}");
        }
    }
}

pub use crate::core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol, SymbolError};
pub use crate::core::profile::{
    EVAL_DEPENDENCY_SOURCE, EXACT_DEPENDENCY_SOURCE, FSL_PACKAGE_DEPENDENCY_SOURCE,
    FSL_REPLAY_DEPENDENCY_SOURCE, MODEL_DEPENDENCY_SOURCE, RUNTIME_DEPENDENCY_SOURCE,
    SEMANTIC_VALUE_DEPENDENCY_SOURCE, TRACE_DEPENDENCY_SOURCE,
};
pub use core::contract_package::{
    routed_contract_lowering_profile, AdmittedItemAccounting, ContractDriverResultSelection,
    ContractRequestPosition, PackageRequestError,
};
pub use core::requirement::{
    RequirementGuard, RequirementOccurrence, RequirementRecordInput, RequirementRecordMismatch,
    RequirementRecords, RoutedRequirement,
};
pub use filament_exact::ScalarLimits;
pub use kani::abi::{KaniBindingRole, KaniIntegerBounds, KaniPrimitiveType, KaniSolver};
pub use kani::census::{
    ProofDependencyEdge, ProofDependencyKind, ProofDependencyRequest, ProofDependencyState,
    ProofExecutionState, ProofReadiness,
};
pub use kani::classify::{
    classify_kani_run, parse_state_clause_falsification, proof_strength, ClassifiedRun,
    KaniInconclusiveReason, KaniRunOutcome, ProofStrength, StateClausePlaybackError,
};
pub use kani::generate::census_validation::{KaniDiagnostic, KaniErrorCode};
pub use kani::generate::enum_scalar::{
    generate_enum_scalar_harness, EnumCapability, EnumScalarHarness, EnumScalarOutcome,
    EnumScalarRefusal, EnumScalarRequest,
};
pub use kani::generate::float_scalar::{
    generate_float_scalar_harness, FloatCapability, FloatScalarHarness, FloatScalarOutcome,
    FloatScalarRefusal, FloatScalarRequest,
};
pub use kani::generate::shadow::composite::{
    check_leaf_call_order, generate_composite_shadow, generate_composite_shadow_with_budget,
    CompositeShadowItem, CompositeShadowRefusal, ShadowOperand, COMPOSITE_FAMILY,
    UNEXERCISED_COVERAGE,
};
pub use kani::generate::shadow::source_check::{
    check_shadow_source, check_straight_line, contains_loop, DrawnBound, ShadowSourceViolation,
};
pub use kani::generate::shadow::{
    generate_shadow, generate_shadows, independent_helper_check, AbstractionClaim,
    HelperCheckError, HelperCheckErrorCode, ShadowDisposition, ShadowItem, ShadowLeaf,
    ShadowRefusal, ShadowShape, SHADOW_PAIR_NODE_BUDGET,
};
pub use kani::identity::leaf_binding::{check_leaf_bindings, ConflictMember, LeafBindingRefusal};
pub use kani::identity::refinement::{
    plan_refinement, CaseCount, DomainBound, ProofSubject, RefinementBudget, RefinementClass,
    RefinementDisagreement, RefinementOutcome, RefinementPlan, RefinementPlanError,
    RefinementSummary, RefinementVersions, MAX_PLANNED_CASES,
};
pub use kani::identity::shadow::{
    AbstractionEvidence, AbstractionRecord, BackingState, CompositeIdentity, HelperMark,
    KaniShadowHarness, LeafKind, LeafRecord, OperandSource, PinnedLeaf, ProductionRead,
    RefinementObligation, ShadowIdentity, ShadowSizeRecord, SharedHelperClaim, UnexercisedCoverage,
};
pub use kani::identity::{DivisionScalarIdentity, EnumScalarIdentity, FloatScalarIdentity};
pub use kani::output::diagnostics::{
    KaniFailurePhase, KaniNoVerdictDiagnostics, KaniStreamExcerpt,
};
pub use kani::output::report::{
    KaniCheckClass, KaniCheckLocation, KaniCheckResult, KaniCheckStatus, KaniFailureCause,
    KaniReportRefusal, OtherCheckClass,
};
pub use kani::run::execute::refinement::{
    execute_kani_refinement, KaniRefinementRefusal, KaniRefinementRequest, RefinementEvidence,
};
pub use kani::run::execute::{
    execute_kani_concrete_playback, execute_kani_obligation, execute_kani_obligations,
    KaniBatchInvocation, KaniConcretePlayback, KaniConcretePlaybackOutcome, KaniExecutionEvidence,
    KaniExecutionRefusal, KaniExecutionRequest, KaniGroupRun, OUTPUT_OVER_LIMIT_CODE,
    OUTPUT_UNREAD_CODE,
};
pub use kani::run::harness::KaniExecutableHarness;
pub use kani::run::launch::CaptureStream;
pub use kani::run::scalar::{
    execute_kani_scalar_native, KaniScalarNativeError, KaniScalarNativeErrorClass,
    KaniScalarNativeReceipt, KaniScalarNativeRequest, NativeMeterObservation, ScalarOracleStopKind,
    SCALAR_NATIVE_CODE_ARTIFACT_PACKAGE, SCALAR_NATIVE_CODE_DEPENDENCY_LOCK,
    SCALAR_NATIVE_CODE_INVALID_REQUEST, SCALAR_NATIVE_CODE_KANI_EXECUTION,
    SCALAR_NATIVE_CODE_NATIVE_LAUNCH, SCALAR_NATIVE_CODE_NATIVE_RESULT,
    SCALAR_NATIVE_CODE_ORACLE_STOP, SCALAR_NATIVE_CODE_PROOF_NOT_VERIFIED,
    SCALAR_NATIVE_CODE_SNAPSHOT_CHANGED, SCALAR_NATIVE_CODE_SNAPSHOT_IO,
};
pub use kani::run::tool::{KaniInstallation, KaniTool, KaniToolError};
pub use kani::run::versions::{KaniToolVersions, KaniToolVersionsAbsence};
pub use kani::terminal::tractable::{
    execute_kani_obligation_decided, execute_kani_obligations_decided, refuse_if_not_tractable,
    DecidedRunRefusal,
};
pub use kani::terminal::{
    ir_outcome_terminal_value, run_terminal_value, scalar_ir_outcome_terminal_value,
    scalar_run_terminal_value, ReplaySettlement, ScalarSettlement, TerminalPairError,
};
pub use routed::capability::{
    negotiate_backend_provider, negotiate_backend_provider_with_context,
    negotiate_contract_package, negotiate_item, project_contract_package_incomplete,
    project_contract_package_refusal, BackendId, BackendKind, BackendProviderEnvelope, Candidates,
    ContractItemSettlement, ContractNegotiationError, ContractPackageIncompleteProjection,
    ContractPackageRefusalProjection, EnvelopeRefusal, ItemSettlement, KaniForm, KaniRequestInput,
    RequestItem, RequestedKind, BACKEND_PROVIDER_CONTRACT, CAPABILITY_VOCABULARY,
};
pub use routed::generate::{
    generate_routed, generate_routed_admitted, generate_routed_native, GenerationContexts,
    KaniGenerationContext, KindOutput, RoutedGeneration, RoutedGenerationError,
    RoutedGenerationItem, RoutedGenerationReadError, RoutedGenerationSourceError,
    RoutedItemConstructionError, RoutedItemOutput, MAX_PERSISTED_ROUTED_GENERATION_BYTES,
    MAX_PERSISTED_ROUTED_GENERATION_DEPTH, MAX_PERSISTED_ROUTED_GENERATION_ITEMS,
};
pub use routed::vocabulary::{
    BackendProfile, Candidate, CapabilityKind, Cause, Dynamics, EvidenceKind, ExtentClassification,
    ExtentDomain, FairnessKind, ItemRequirements, KaniFormFamily, KaniFormIdentity, KaniFormName,
    KaniObligationRole, KaniStateFrameRole, Mode, NegotiationDescriptor, ObligationForm,
    ProviderOrigin, Reduction, RequestedEvidence, Requirement, SettlementDisposition,
    StateGraphForm,
};

pub use crate::core::artifact::{
    Artifact, ArtifactBundle, PublicationDestinationState, PublicationDiagnostic,
    PublicationErrorCode, MAX_GENERATED_SOURCE_BYTES,
};
pub use crate::core::diagnostic::{
    GenerationDiagnostic, GenerationErrorCode, GenerationTerminalState,
};
pub use crate::core::native_integer::{
    NativeIntegerCapacityPolicy, NativeIntegerIntervalDecision, NativeIntegerOperationDecision,
    NativeIntegerSelection,
};
pub use crate::core::source_map::{SourceProbe, SourceRegion};
pub use crate::oracle::clause::{
    derive_v2_clause_descriptor, derive_v2_clause_operation_features,
    derive_v2_clause_operation_widths, generate_v2_clause_claim_map,
    generate_v2_clause_native_oracle, generate_v2_clause_oracle, interval_bits, ClauseOracleInput,
    ClauseOracleStateField, NativeClauseCapabilityReason, V2ClauseClaim, V2ClauseCoverageRegion,
    V2ClauseDescriptor, V2ClauseOracle, V2ClauseRefusal,
};
pub use core::canonical::DigestError;
pub use kani::generate::checked_rule::{
    CheckedClauseInputs, CheckedInvariantInputs, CheckedInvariantOperationLink, CheckedRuleHarness,
    CheckedRuleInputs, CheckedRuleKind, CheckedRuleRecord, SelectedCheckedRule,
};
pub use kani::generate::context::GenerationContext;
pub use kani::generate::enum_value::{
    EnumDomain, EnumDomainIdentity, EnumRustAdapter, EnumValueView, EnumValueViewRefusal,
    EnumVariantMapping,
};
pub use kani::generate::frame::{
    generate_state_frame_obligations, StateFrameObligations, StateFrameRequest,
    StateFrameRoleIdentities, StateFrameRoleIdentitiesError,
};
pub use kani::generate::negotiate::{
    negotiate_kani_native_obligations, negotiate_kani_obligations,
    negotiate_kani_obligations_with_decider, negotiate_kani_obligations_with_options,
};
pub use kani::generate::outcome::{
    BoundNotResolvedCause, CollectionUnsupportedReason, DerivedDomain, GraphAccessorRefusal,
    GraphPopulationRefusal, GraphUnsupportedReason, InvalidObligationItem,
    InvariantOperationLinkReason, KaniObligationError, KaniObligationOutcome,
    KaniObligationRequest, ModelMemberRangeReason, ObligationDisposition, ObligationItem,
    ObligationRecord, ObligationSubject, OptionNotLoweredReason, PathGuardRefusal,
    StateFrameLoweringRefusal, StateFrameRefusal, StateFrameRole, UnsupportedFrameEffect,
    UnsupportedObligation, V2ClauseControlReason, V2ClauseFunctionRefusalReason,
    MAX_OBLIGATION_ITEMS, MAX_OBLIGATION_UNWIND,
};
pub use kani::generate::rule_function::{OwnedRuleFunctionLink, RuleFunctionLink};
pub use kani::generate::typed_value::{
    admit_typed_value, AdmittedTypedValue, AdmittedTypedValueKind, DecimalRoundingMode,
    DecimalValueViewRefusal, InvariantSide, TypedValueIdentity, TypedValueKind,
    TypedValueKindIdentity, TypedValueSelection, TypedValueSelectionIdentity, TypedValueSlot,
    TypedValueView, TypedValueViewRefusal,
};
pub use kani::identity::{
    CollectionElementIdentity, CollectionIfBranch, CollectionKindIdentity,
    CollectionObjectFieldIdentity, CollectionObligationIdentity,
    CollectionOperationConditionIdentity, CollectionOperationIdentity,
    CollectionOperationValueIdentity, CollectionPreconditionIdentity, CollectionPredicateIdentity,
    EmbeddedOracle, GraphEdgeIdentity, GraphObligationIdentity, InvariantPreservationOperation,
    KaniCollectionObligationHarness, KaniGraphObligationHarness, KaniObligationHarness,
    KaniObligationIdentity, KaniScalarObligationHarness, KaniV2ClauseObligationHarness,
    ObligationBinding, ObligationKind, ScalarGuardDomain, ScalarGuardInput,
    ScalarIntegerRepresentation, ScalarObligationArgument, ScalarObligationIdentity,
    ScalarOriginalLimitsError, StateComparison, StateFieldDomain, StateFrameHarness,
    StateFrameIdentity, StateFrameProperty, StateFrameRecordError, StateFrameScope,
    StateUnrangedField, StateUnrangedReason, V2ClauseArgumentGroup, V2ClauseClaimField,
    V2ClauseElementDomain, V2ClauseObligationClaim, V2ClauseObligationIdentity,
    V2ClauseObligationRecord, V2ClauseOptionLeaf, V2ClauseParameter, V2ClauseRead,
    V2ClauseSelection, V2ClauseStateField,
};
pub use kani::output::playback::{
    parse_assertion_playback, select_counterexample, CounterexamplePlayback, Playback,
    PlaybackRefusal, PlaybackRefusalCode, WitnessDecodeLimits,
};
pub use kani::tractability::{
    ClauseFeatures, Decision, GenerationOptions, InputBound, IntegerDivisionProfile, IntegerRoute,
    NotTractable, OperationWidth, RowVerdict, StaleNotTractable, TractabilityDecider,
    TractabilityLoadError, TractabilityRow, TractabilityTable, VerusProof, WallSeconds,
    GENERATOR_VERSION, KERNEL_VERSION,
};
pub use publication::publish::{write_bundle_atomic, PublishedBundleIdentity};
pub use replay::composite::{
    composite_parity_terminal_value, verified_shadow_terminal_value, CompositeParitySettlement,
    CompositeReportError, VerifiedShadowSettlement,
};
pub use replay::composite_builder::{
    CompositeBuildError, CompositePacketMember, ContextComparisonRefusal,
    OriginalCompositeEqContext, OriginalCompositeEqReport, OriginalCompositeEqRequest,
    OriginalCompositeFalsifiedReport,
};
pub use replay::composite_leaves::{
    decode_composite_falsification, rebuild_composite_operands, reconstruct_composite_operands,
    DecodedCompositeLeaves,
};
pub use replay::composite_shadow_route::{
    refinement_state, settle_composite_shadow, shadow_harness_bounds, CompositeShadowError,
    CompositeShadowSettlement, DriverFalsification, ParityReport, ShadowClaim, ShadowRoute,
    ShadowRun,
};
pub use replay::e9::{
    replay_settlement, FrameReplayRequest, FunctionReplayRequest, ReplayE9Result,
    StateClauseReplayRequest,
};
pub use replay::frame::{
    FrameClaimMember, FrameReplay, FrameReplayError, FrameReplayInputs, PreStateFault, ScopeMember,
    SelectedFrameItem, SelectedFrameTarget, SelectedTargetMember,
};
#[cfg(any(test, feature = "test-support"))]
pub use replay::function::{
    replay_counterexample, replay_counterexample_through, replay_enum_witness,
    replay_falsification, replay_float_witness,
};
pub use replay::function::{
    DependencyLock, DependencyLockError, EvidenceFailureCause, FunctionPacketError,
    FunctionSourceObservation, LockedSource, PacketClaimMember, ProvidedDocument, ReplayClocks,
    ReplayInputs, ReplayPackage, ReplayPackageError, ReplayParameter, ReplayVerdict,
    SpineReplayError,
};
pub use replay::obligation::ObligationIdentityError;
#[cfg(any(test, feature = "test-support"))]
pub use replay::retained_frame::replay_retained_frame;
pub use replay::retained_frame::{
    prepare_retained_frame, RetainedFrameMember, RetainedFrameReplayError,
    RetainedFrameReplayRequest,
};
pub use replay::scalar::{
    decode_enum_falsification, decode_float_falsification, decode_scalar_falsification,
    EnumWitness, FloatWitness, SCALAR_PLAYBACK_BYTES,
};
pub use replay::state_clause::graph::{GraphReplayAddress, GraphReplayInputs, GraphWitness};
pub use replay::state_clause::invariant::{InvariantReplayInputs, StateClauseHarness};
pub use replay::state_clause::{
    DocumentError, DocumentLabel, ModelError, OperationDeclaration, StateClauseHarnessMember,
    StateClauseModelFieldsCause, StateClauseReplay, StateClauseReplayError,
    StateClauseReplayInputs, StateClauseReplayPreparation, StateObjectAddress,
};
pub use replay::witness::{
    decode_falsification, decode_v2_clause_falsification,
    decode_v2_clause_falsification_with_typed_values,
    settle_v2_collection_precondition_falsification, DecodeFailure,
};
pub use strategy::diagnostic::{StrategyDiagnostic, StrategyErrorCode};

/// Resource ceilings bound into each generated proof identity.
pub use kani::identity::{ProofCeilings, SymbolicArgumentBounds, SymbolicBounds};

/// The peak memory an environment provides for a bounded backend run, and the source seam.
pub use kani::run::memory::{MemoryObservation, MemoryUnit, PeakMemorySource, PeakReading};

// State-method types retain exact identity across generation, execution and conversion.
/// Original admitted scalar replay body and typed family authority.
pub use core::scalar_authority::{ScalarAuthorityError, ScalarReplayBody, ScalarReplayKind};
pub use kani::generate::outcome::constrained::{
    ConstrainedClauseSelection, ConstrainedMethodRefusal, ConstrainedMethodRequest,
    ConstrainedOperationBinding,
};
pub use kani::identity::constrained::{
    ConstrainedFieldIdentity, ConstrainedMethodIdentity, ConstrainedObligationIdentity,
    ConstrainedOperationIdentity, ConstrainedValueDomain, KaniConstrainedMethodHarness,
};
pub use kani::run::constrained::{execute_constrained_method, ConstrainedBackendEvidence};
pub use kani::terminal::constrained::{
    classify_constrained_method, constrained_terminal_value, ConstrainedBindingRefusal,
    ConstrainedMethodResult, ConstrainedMethodStatus, ConstrainedOwnerObservation,
    ConstrainedReplaySettlement, ConstraintBoundary,
};

/// Checked operator-level scalar replay construction; execution remains driver-owned.
pub use replay::scalar_builder::{
    CompletedScalarReplay, OriginalScalarContext, ScalarBuildError, ScalarDriverObservation,
    ScalarReplayPlan, ScalarSentRequest,
};

/// Independent native-only original composite artifact authentication.
pub use replay::composite_artifact::{
    AuthenticatedCompositeArtifact, CompositeDriverObservation, OriginalCompositeArtifactBinding,
};

pub use core::composite_authority::{
    CompositeOriginRefusal, CompositeReplayAuthority, CompositeReplayOrigin,
};
