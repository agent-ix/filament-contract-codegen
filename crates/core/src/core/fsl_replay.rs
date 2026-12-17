//! FSL-owned admitted replay API types exposed to lower codegen crates.

pub use fsl_replay::{
    acquire_checked_closure, call_site, compile_admitted, compile_package, encode_refinement_query,
    encode_smt_query, read_native_run_result_bounded, settle_smt_proof_with_evidence,
    AdmittedComposite, AdmittedCompositeForm, AdmittedContext, AdmittedLookupRefusal,
    AdmittedRefusal, AdmittedUnionMember, ApplicationBeginRefusal, ApplicationEnvironment,
    CallSiteContext, CallSiteRefusal, CallSiteUnit, CallableLookupRefusal, CallableSelection,
    CallerLimits, CertificateCheckLimits, CertificateRequest, Certification,
    CheckedClosureCompilation, ClauseEvaluation, ClauseName, ClauseRefusal, ClosureOwnerRefusal,
    CompileRequest, CompileUnit, CrossCheck, CrossCheckRun, CrossCheckVerdict, DeclineCode,
    DependencyInput, DisagreementCause, DocumentRef, EmittedUnit, FrameReplayResult, Identifier,
    IncompleteCause, InconclusiveCause, InvocationDocumentRef, ModelCheckSettlementError,
    NativeRunLimits, NativeRunReadError, NativeRunResult, NestedCallOccurrence, NestedCallSite,
    NestedCallSiteRefusal, NodeKey, NominalDeclaration, NominalDeclarationForm,
    NominalDeclarationMember, NominalDeclarationRefusal, OperatorParityResult, ProofBasis,
    ProofFormat, ProofRefusalCause, QualifiedName, QueryPart, Refinement, RefinementQueryKind,
    RefinementQueryRequest, RefinementQuerySubject, RefinementSmtCertificate, RefinementUniverse,
    Refusal, RefutedQuery, ReplayLimits, ReplayRefusal, ReplayResult, ScalarSmtQuery,
    SelectionRefusal, SmtEncodingLimits, SmtEncodingRefusal, SmtProofBasis, SmtProofCertificate,
    SmtProofCheck, SmtProofOutcome, SmtProofSettlement, SmtQueryKind, SnapshotValue, SolverStatus,
    SourceIdentity, StageLimits, StateClauseReplayResult, Std001Code, SuppliedLibrary,
    TerminalValue, UnavailabilityCause, WitnessField, WitnessSettlement, WitnessSlot, WitnessValue,
};
