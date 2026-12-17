---
id: interface_001
title: "Contract code-generation API"
type: interface
---
# [interface-001] Contract code-generation API

## Contract

```yaml
name: ContractCodegen
version: draft-codegen-v1
input:
  contract_package: public IR BoundPackage from the public IR derived executable projection decoder; no private wire or codegen input schema
  configuration: backend selection, customer bindings, output profile
operations:
  - name: source_obligation_census
    status: planned; complete producer/consumer implementation gated on IR-759 reviewed neutral correspondence
    inputs: [SourceCensusRequest borrowing the selected admitted checked package, complete owner semantic-obligation inventory, criterion and production-symbol inventories, and reviewed neutral authored correspondence]
    output: SourceObligationCensus | SourceCensusRefusal
    semantics: export separate complete obligation/entity inventories and one candidate row per distinct authored criterion-obligation-selected-source-declared-domain tuple before negotiation, generation or execution; preserve unmapped obligation/criterion/source-symbol gaps without fabricating a candidate and production gaps on complete candidate keys; no attempt, artifact or result input; missing/incomplete authority or foreign/dangling relation refuses a complete census; FR-036 and AD-005 own the planned contract
  - name: generate_bound_oracles
    inputs: [public BoundPackage reference]
    output: BoundOracleGeneration | BoundGenerationError
    semantics: complete ordered executable-clause batch over the supported Boolean and obligation-free bounded-integer comparison grammar, or explicit NoExecutable with informational references but no publishable artifact; unsupported executable content fails the entire batch
  - name: generate_bundle
    status: planned; the implemented first consumer is library-only generate_bound_oracles
    inputs: [contract package bytes, generation configuration]
    output: ArtifactBundle | DiagnosticSet
    semantics: planned multi-backend operation
  - name: generate_tristate_harness
    inputs: [typed precondition, typed postcondition, explicit bindings, minimum accepted cases, minimum rejected cases, maximum discarded cases]
    output: GeneratedArtifactBundle | HarnessDiagnosticSet
    semantics: source, request-bound campaign policy, owned execution loop, retained campaign accounting
  - name: generate_i64_strategy
    inputs: [requirement identity, constraint, campaign]
    output: GeneratedArtifactBundle | StrategyDiagnostic
    semantics: shaped cases whose expected domain is checked against runtime VerdictKind
  - name: generate_enum_strategy
    inputs: [requirement identity, customer enum path and variants, campaign]
    output: GeneratedArtifactBundle | StrategyDiagnostic
    semantics: finite shaped cases with an explicit filament-contract-runtime consumer dependency
  - name: generate_bound_strategy
    status: implemented V1 numeric/state slice; planned V2 replacement of this entry and deletion of its V1 reader in the same change under AD-004; no parallel public strategy entry
    inputs: [V1 interim public BoundPackage, full ClauseRef, population Satisfying|Violating|Broad|Boundary, campaign policy]
    planned_v2_inputs: [admitted CheckedPackageV2, checked clause id, authentic claim occurrence, population Satisfying|Violating|Broad|Boundary, campaign policy]
    output: GeneratedArtifactBundle | StrategyDiagnostic
    semantics: V1 interim behavior is bound_strategy_slice; V2 replacement admits one selected claim through IR's public clause-context typed comparison accessor, keeps its exact ordered operands and declaration domains, and uses the shared `lower_typed_integer_comparison` unit in `src/oracle` for the direct read/read and read/literal forms of integer.eq/ne/lt/le/gt/ge; it emits a complete constructive population, census and subject-free runner or one typed located refusal without artifacts; the execution point comes only through IR-1013's planned typed accessor for the accepted FSL ClauseBinding.execution_point keyed by this checked clause and authentic claim occurrence on the v2 node, never from clause kind or an independent caller field; see v2_bound_strategy_slice and FR-008 through FR-013
  - name: write_bundle_atomic
    inputs: [ArtifactBundle, destination directory]
    output: PublishedBundleIdentity | IO diagnostic
    semantics: stage and validate the complete bundle, then replace the destination directory; caller serializes destination writers; inspection/read failures return io_failed with unchanged state; failed rollback reports unknown and preserves backup/staging for recovery; post-commit cleanup failures report published; process crashes between directory renames and power-loss durability remain outside the portable rollback guarantee
  - name: analyze_coverage
    status: planned; public IR-owned bound population is available, FSL native-run-result/2 production and aggregate analysis integration remain pending
    inputs: [CG runner-owned live context under one private invocation lifetime containing original FSL native-run-result/2 wire bytes and the typed strict-reader result from those bytes, campaign execution record, generated source/map buffers used by that campaign, fresh private campaign profile output and linked campaign/LLVM export child handles, exact LLVM export captured from that export child's direct output stream and its tool/version, bound executable population, source root, runtime campaign report, caller-supplied maximum encoded-input bytes and maximum decoded-working bytes]
    output: versioned structured AnalysisOutcome including non-success diagnostics, independent FSL clause-run disposition and generated-campaign execution facts, run and LLVM producer identities, and available clause observations
    semantics: consume FSL's typed /2 reader result directly from the runner-owned original wire bytes without a CG wire parser, reserialization or /1 fallback; bind before the same CG campaign-runner invocation returns, using its original generated source/map buffers and execution record; the runner launches the campaign with fresh private profile output, launches LLVM export over only that output, and captures export bytes directly from its linked child stream, rejecting foreign profile locations, child handles, streams, pre-existing output and detached export bytes as producer_run_mismatch; the analyzer consumes the captured export and does not execute LLVM itself; the private context is non-cloneable and non-serializable, has no public constructor, and expires with that invocation; no stored or wire receipt, tracking record or digest is created; a forwarded report or copied input grants no qualification to a later process, which must run and bind afresh; wire framing and encoded expansion are bounded before allocation by the caller's maximum encoded-input bytes, and decoding, parsing and any copies by maximum decoded-working bytes, with structured refusal naming an exceeded limit; absent, foreign, expired or mismatched associations yield structured non-success retaining the typed FSL outcome and available identities; a FSL clause-run success, decisive witness or command-error envelope never authenticates execution of CG-generated Rust, source/map bytes or LLVM probes; coverage obligation succeeds only for nonempty complete exercised population with successful bound generated execution, so oracle success with an unobserved implication consequent is adverse; successful serialization is not successful coverage; IR FR-045 owns proof eligibility and credit
  - name: analyze_bound_coverage
    status: implemented phase A; full native-run analysis remains pending
    inputs: [public BoundPackage, immutable BoundOracleGeneration, complete artifact bytes, optional LLVM export bytes, source root]
    output: immutable versioned BoundCoverageAnalysis domain observations
    semantics: exact independent clause and implication census; whole-batch artifact/map binding; measured clauses or explicit unavailable states; valid informational-only population is no_executable; no runtime transport, producer execution, or assurance verdict
  - name: generate_boolean_oracle
    inputs: [OracleRequest over one typed Boolean clause]
    output: OracleArtifactBundle | GenerationDiagnostic list
    semantics: one deterministic Boolean oracle and its source map, or diagnostics with no partial bundle; the single-clause core generate_bound_oracles batches
  - name: classify_clause
    inputs: [oracle entry probe observation, independently derived expected consequent count, consequent probe observations]
    output: ClauseCoverage | CoverageDiagnostic
    semantics: bounded observation primitive classifying one clause's measured probes; never an aggregate coverage verdict, and the expected count must not be derived from source-map rows (FR-004)
  - name: parse_llvm_coverage
    inputs: [LLVM coverage JSON bytes, absolute source root]
    output: LlvmCoverage | CoverageDiagnostic
    semantics: parses an LLVM full JSON coverage export without executing any producer; parent traversal and backslashes refuse, with no suffix matching or summary fallback (FR-004)
  - name: classify_bounded_kani_profile
    status: live finite-input auxiliary under FR-015-AC-82 and AC-83; deleted by the final retirement slice (FR-015-AC-111, AD-004 step 4g)
    inputs: [KaniProfile, requested constructs, source id]
    output: CapabilityEntry list | KaniOutcome
    semantics: classifies one request through the public bounded Kani profile with no reverse Contract IR dependency; a malformed request is a typed refusal, not a disposition
  # IR-621 direct error signatures below apply only while each operation remains public; FR-015-AC-110 retires collection and FR-015-AC-111 retires graph and corpus.
  - name: prepare_bounded_collection_query
    status: live finite-input auxiliary under FR-015-AC-88 and AC-89; FR-015-AC-123 direct-result obligation ends when the collection slice deletes this operation (FR-015-AC-110)
    inputs: [KaniProfile, DispatchIndex, ValidatedFiniteInput, CollectionQuery]
    output: Result<CollectionLowering, KaniOutcome>
    semantics: CG-owned bounded collection-query lowering; bound exhaustion and profile or dispatch refusal stay IR typed non-Boolean outcomes with no partial artifact
  - name: prepare_finite_graph_reaches
    status: live finite-input auxiliary under FR-015-AC-86 and AC-87; FR-015-AC-123 direct-result obligation ends when the graph slice deletes this operation (FR-015-AC-111)
    inputs: [KaniProfile, DispatchIndex, ValidatedFiniteInput, GraphRequest]
    output: Result<GraphLowering, KaniOutcome>
    semantics: CG-owned positive-length finite reference-graph reachability over IR-validated objects and references, with sorted depth-first expansion and a bound before each new identity; malformed or exhausted requests stay IR typed non-Boolean outcomes
  - name: generate_bounded_kani_corpus_case
    status: live interim four-artifact corpus under FR-015-AC-51 to AC-58 and AC-90 to AC-94; native replay of corpus cases is dropped by the final slice (FR-015-AC-111), not planned; AD-004 step 4g retires the arms per family (arithmetic FR-015-AC-109, collection FR-015-AC-110, the latter also after step 4h) and the graph slice FR-015-AC-111 removes this public entry (ending its FR-015-AC-123 direct-result obligation), the BoundedCorpus types, the corpus replay and its generation-time KaniOutcome, each slice only after IR-858 (step 4b) and after the one V2 generator serves that family's FSL-emitted, IR-admitted cases under FR-015-AC-95 to AC-102, the graph slice also after IR-805's typed graph population prerequisite
    inputs: [KaniProfile, DispatchIndex, ValidatedFiniteInput, BoundedCorpusRequest, proof dependency census, shared EmittedCorpusIdentities]
    output: Result<BoundedCorpusCase, KaniOutcome>
    error_surface: IR-621 retired public FamilyLoweringError and BoundedCorpusError, their OutcomeConstruction variants, and replacement aliases or wrappers; terminal cancellation pairing is unchanged
    semantics: one bounded Kani corpus case and its proof dependency graph; a refusal is the direct IR typed non-Boolean KaniOutcome (its code a filament_contract_model Std001Code), constructed by the matching infallible non-success constructor; an unencodable canonical case preimage refuses as InvalidInput kani_corpus_identity_unencodable before lowering or claiming identity; a case whose identity the shared registry already holds refuses as kani_corpus_identity_collision rather than overwriting earlier artifacts; a canonical serialization failure of the case's proof graph refuses as kani_corpus_serialization_failed (NFR-005)
  - name: generate_exact_scalar_oracles
    inputs: [admitted CheckedPackageV2, ExactScalarItem list]
    output: ExactScalarOracles | OracleGenerationError
    semantics: exact scalar oracles plus a typed claim map identical to claim-map.json; per-item problems are refusals, and only a whole-generation failure is an error (FR-014)
  - name: derive_exact_scalar_items
    inputs: [admitted CheckedPackageV2, CheckedNodeId list]
    output: one ExactScalarItem | ExactScalarRefusal per node id, in input order
    semantics: builds each item's descriptor from the node's operation identity, laws, mode, operand forms and the one bound of the needed form on its result type; a node with no derivable descriptor is a typed refusal, never a guess (FR-014)
  - name: negotiate_kani_obligations
    inputs: [KaniObligationRequest]
    output: KaniObligationOutcome | KaniObligationError
    planned_state_transition_item:
      kind: StateTransition
      inputs: [borrowed admitted CheckedPackageV2, selected state/transition CheckedNodeId, actual Rust subject path]
      subject_abi: "fn(input_current: bool, state: &mut bool)"
      profile: one ordered Boolean input; canonical selected Boolean field; precondition input_current OR state_pre; postcondition state_post; unsupported profiles have a located typed disposition without a harness
      output: KaniStateTransitionHarness in KaniObligationOutcome::Emitted.state_transition_harnesses, with StateTransitionIdentity
      identity: complete admitted transition/pre/post semantic material, selected profile, actual subject binding and canonical claim/source provenance; new stable V2 module and obligation identities
      execution: KaniExecutableHarness::StateTransition through the existing bounded executor, with Boolean symbolic domains
      semantics: planned IR-1049 producer under FR-041-AC-10; typed canonical carrier only; one existing negotiation entry; independent named specification model and current compiled census/module/helper controls; no V1 identity continuity
    semantics: settles every item in request order and, only when no item is invalid, emits one harness per supported item; an invalid item returns no harness bytes (FR-015); planned: an item is also a V2 clause claim over a precondition, postcondition or invariant node of an admitted CheckedPackageV2, with an optional declared census (FR-015-AC-38 to FR-015-AC-49); an item is also a StateFrame item (IR-461; FR-015-AC-60 and FR-015-AC-68 stay planned: the comparison against generate_state_frame_role is not testable from tests/it (crate-private) and no V2 package builder exists under src/; byte identity holds by construction; the tests compare against the public entry for a clause whose roles both succeed; one state_clause postcondition node, a contract or frame role, the state struct path and fields and the item's own subject path; IR-1520, FR-015-AC-141: the role's own FSL ObligationIdentity as a required member, not read by classification), recorded with the existing ObligationDisposition and reasons plus StateFrameRefused, InvalidStatePath, InvalidStateField, InvalidStateUnwind and MixedStatePackages, by one total mapping from StateFrameRefusal, the two roles settling independently, and its harnesses returned in the state_frame_harnesses field of KaniObligationOutcome::Emitted (FR-015-AC-59 to FR-015-AC-68); IR-1520, FR-015-AC-141: the disposition comes from rendering with the item's identity, so an identity nested past 32 node levels settles the item Unsupported(RenderFailed) while the routed preflight, which reads no identity, still reports it supported; planned IR-268 collection and graph items take cardinality, integer and Boolean element, and reference-field multiplicity domains from admitted V2 model declarations and typed IR bounds; graph reachability requires a positive-length path even when start equals target, and finite model-object population still needs a typed Contract IR input; absent or unbounded domains settle by typed disposition with no harness, and FR-017 execution supplies proof verdicts (FR-015-AC-96 to FR-015-AC-102)
  - name: generate_state_frame_obligations
    inputs: [StateFrameRequest, IR-1520, FR-015-AC-137: StateFrameRoleIdentities (the FSL ObligationIdentity of the contract role and of the frame role, built by StateFrameRoleIdentities::new, which refuses two equal identities, FR-015-AC-142)]
    output: StateFrameObligations | StateFrameRefusal; an identity whose node nests more than 32 levels is refused as StateFrameRefusal::RecordSerialization (FR-015-AC-137, FR-015-AC-138)
    semantics: from one postcondition state_clause of an admitted CheckedPackageV2 over one integer field, returns one operation-contract harness and one frame-effect harness of the clause's operation, each with a scoped identity and one non-vacuity cover; every other shape is a typed refusal with no harness (FR-015-AC-26 to FR-015-AC-29); returns on the first refusal of its one clause, and the StateFrame item of negotiate_kani_obligations is how a package gets a disposition per clause (IR-461; AD-004 step 4d retires this entry as public)
  - name: generate_state_frame_role
    inputs: [StateFrameRequest, StateFrameRole (contract | frame), IR-1520, FR-015-AC-137: the role's FSL ObligationIdentity, carried unchanged into StateFrameIdentity.obligation and its record]
    output: StateFrameHarness | StateFrameRefusal; an identity whose node nests more than 32 levels is refused as StateFrameRefusal::RecordSerialization (FR-015-AC-137, FR-015-AC-138)
    semantics: IR-461 (FR-015-AC-60, FR-015-AC-68). Builds the harness of one role of the clause or returns that role's first refusal, so a clause whose roles differ gives one harness and one refusal; the StateFrame item of negotiate_kani_obligations calls it once per item, and generate_state_frame_obligations returns both roles' harnesses when both succeed and otherwise the first refusal. Not a second public generation entry: it is crate-internal, and AD-004 step 4d retires generate_state_frame_obligations as a public entry and keeps negotiate_kani_obligations as the one entry
  - name: execute_kani_obligation
    inputs: [KaniExecutionRequest, whose harness is a KaniExecutableHarness (planned StateTransition arm under FR-041-AC-10); KaniExecutionRequest::home_directory, the optional home directory of the launcher's environment, used only to redact NoVerdict diagnostics and as a grouping key (FR-017-AC-35, FR-017-AC-36)]
    output: KaniExecutionEvidence | KaniExecutionRefusal
    semantics: refuses a crate that does not contain the harness, runs the harness and reports the backend's own outcome; a `no_verdict` evidence carries the serialize-only `diagnostics` member (FR-017-AC-32 to FR-017-AC-36), and a `failed_without_counterexample` evidence whose report states an exit status carries the serialize-only `failureCause` member and, for a CBMC failure, `diagnostics` (FR-017-AC-37 to FR-017-AC-40); see kani_obligation_execution_slice (FR-017)
  - name: execute_kani_concrete_playback
    status: implemented (IR-917); separate native playback after a sealed proof
    inputs: [KaniExecutionRequest borrowing a seal-validated V2 clause harness, KaniConcretePlayback with test_name as exact libtest module::function path and appended_test as one complete Rust test function]
    output: KaniConcretePlaybackOutcome | KaniExecutionRefusal
    semantics: non-V2 harnesses refuse as ConcretePlaybackUnsupportedHarness; validate V2 sealed provenance or refuse as HarnessProvenanceMismatch, then validate one appended test inside the module and outside the proof function whose exact removal restores the unique full sealed rust artifact including header and oracle bytes, with missing or unreadable source and invalid insertions refusing as ConcretePlaybackSourceMismatch before launch; run native Kani playback over one --lib target with the proof-time -Z function-contracts option and exact test selection and the harness's bounded launcher, cancellation and owned teardown; return Completed { succeeded, exit_code, stdout, stderr, memory }, TimedOut { memory }, Cancelled { source, memory } (there is no MemoryExhausted { memory } outcome under ADR-007; an environment memory kill is Completed with succeeded false), never a proof verdict; successful exit without one intact selected pass line and exactly one compatible one-pass summary refuses as ConcretePlaybackTestNotObserved, including zero/multiple summaries or interleaved lines; Completed with unsuccessful exit alone never attributes an assertion (FR-017-AC-57 to AC-60)
  - name: execute_kani_obligations
    inputs: [list of KaniExecutionRequest, one per harness]
    output: one KaniGroupRun per launcher process (the request positions of its members and either one KaniExecutionEvidence per member or the KaniExecutionRefusal of the whole process), or one KaniExecutionRefusal for the whole call
    semantics: the batch entry (IR-277, FR-017-AC-21 to FR-017-AC-25, FR-028-AC-12). Refuses the whole call before any process starts with HarnessProvenanceMismatch for an invalid seal, HarnessNotInCrate when a harness is not in its crate, or BoundTotalityAssertionMismatch when a collection precondition artifact appears more than once or its bound assertion is inconsistent; otherwise groups the requests by option vector (harness selection removed), request timeout, launcher, crate directory and target directory (and home directory, FR-017-AC-36), runs each group in one launcher process, and splits the report per harness by its module::harness path. A group of one is the single run. Each member's evidence carries the group's argument vector, the member list with the timeout T in whole seconds (the `batch` statement) and the exit code beside the fields of a single run
  - name: kani_launch_command
    inputs: [KaniExecutionRequest]
    output: argv and Command
    semantics: the exact launch command execute_kani_obligation runs, exposed so a caller interleaving its own steps runs that command rather than a copy (FR-017)
  - name: run_launcher_with_timeout
    inputs: [Command, timeout]
    output: LaunchOutcome | io error
    semantics: the bounded launch execute_kani_obligation performs, draining stdout and stderr on their own threads and killing the process group at the timeout, when a stream is over 8 MiB or unread, and when the launcher exits on its own (FR-017)
  - name: launch_evidence
    inputs: [LaunchOutcome, exported report bytes, optional obligation kind]
    output: ClassifiedRun and exit code | KaniExecutionRefusal
    semantics: the mapping execute_kani_obligation applies from a concluded launch to evidence; a timed-out launch has no exit code and its report is not read; a launch stopped over a stream's limit or over a stream that was not read is the refusal kani_output_over_limit or kani_output_unread, never an outcome (FR-017)
  - name: classify_kani_run
    inputs: [process exit success, exported Kani report bytes, console text, optional obligation kind]
    output: ClassifiedRun (KaniRunOutcome, SUCCESS-check count and the per-check KaniCheckResult view) | KaniReportRefusal
    semantics: the classifier execute_kani_obligation uses, so a test asserting falsification routes through production classification and an inconclusive run is never read as a decided failure; the verdict is read from the report only and the console text is read only for the falsifying playback; a report it cannot read exactly is a refusal, never an outcome (FR-017)
  - name: run_terminal_value
    inputs: [the run's KaniExecutionEvidence (IR-848, FR-029: the outcome, the SUCCESS-check count and the failureCause are read from it, so the cause cannot be omitted), an optional ReplaySettlement (reproduced | disagreement carrying FSL's DisagreementCause | refused carrying a ReplayRefusal | setup refusal carrying a FSL Code | fault | CG defect), which the From impls of SpineReplayError, ReplayPackageError, FrameReplayError, StateClauseReplayError, DependencyLockError, EvidenceFailureCause, ReplayVerdict and the FSL CallSiteRefusal build; the EvidenceFailureCause impl reads a decode failure and a value outside the proof bound as a CG defect, a disagreement as its FSL cause, and a reproduction in a category other than violation as a CG defect]
    output: fsl-replay TerminalValue | TerminalPairError (MissingSettlement | UnexpectedSettlement)
    semantics: >-
      the ordinary source-predicate match has no wildcard arm; falsified is Refuted only with
      reproduced replay, and this ReplaySettlement accompanies falsified only (FR-029 AC-15).
      IR-806 composite parity takes a distinct typed same-claim settlement input. FR-029 AC-17
      (the closed strength projection, `ProofStrength::parity_refinement`), AC-21, AC-22 and AC-31
      (verified entry) are implemented; AC-19, AC-23 to AC-27 (cross-outcome disagreement priority,
      ordinary shadow-inconclusive/resource rows, vacuous category, completed Proved/Tested
      outcomes) and AC-30 remain PLANNED under IR-806 with no upstream gate, because FSL's parity
      facade is delivered; TC-048 owns the scenarios. The function takes no proof-subject or proof-strength input and TerminalPairError
      has no bounded-shadow variant; IR-806 owns those inputs and the parity route.
  - name: ir_outcome_terminal_value
    inputs: [Contract IR KaniOutcome, the SUCCESS-check count, an optional ReplaySettlement as run_terminal_value takes it]
    output: fsl-replay TerminalValue | TerminalPairError (MissingSettlement | UnexpectedSettlement)
    semantics: the one match over the pair (outcome kind, replay settlement) with no wildcard arm; a Counterexample is Refuted only with a reproduced replay, and the settlement accompanies a Counterexample only; Refused, InvalidInput and IncompleteInput are Declined carrying the outcome's Std001Code as DeclineCode::Std001, unchanged and unchecked for registration; Unavailable and Inconclusive read the code (FR-030)
  - name: composite_parity_terminal_value
    inputs: [retained CompositeIdentity of the falsified claim actually sent, optional genuine FSL CompositeParityReport]
    output: CompositeParitySettlement | CompositeReportError (MissingReport | ClaimMismatch)
    semantics: compare the full report.claim() with the retained sent identity before reading its typed result; a missing or different report has no terminal value; the private settlement stores FSL's CompositeParityResult and derives terminal_value() from that result, preserving FSL's F-row order, cause and code (FR-033 AC-9, FR-029 AC-28)
  - name: OriginalCompositeEqContext::new
    inputs: [original admitted CheckedPackageV2, original LockedSource reference, retained ReplayInputs, selected function identifier, CheckedPackageReadLimits]
    output: OriginalCompositeEqContext | CompositeBuildError
    semantics: retain immutable original inputs; require the retained ReplayInputs source to equal the original LockedSource in full and its source owner and identity to occur in the original package lock; construction does not compile or authenticate an AdmittedContext
  - name: OriginalCompositeEqContext::request
    inputs: [original CheckedNodeId, original CheckedOccurrence, EqualityOperator (Equal or NotEqual), harness ProofBound list, IR operand-projection work ceiling]
    output: immutable OriginalCompositeEqRequest | CompositeBuildError
    semantics: Eq or Ne graph-child route through IR composite_application_operands; require the requested EqualityOperator to equal the original node's structural.eq or structural.ne operation and refuse a difference with the typed OperatorMismatch before invocation (the claim carries the node's operator); require admitted original node/occurrence presence, preserve positional parameter bounds and empty literal Bounds, compute O-09 through owning parity_obligation, decode the real wire to obtain FSL stage limits, and call root fsl_replay::compile_admitted with authentic retained source, original dependency provision, decoded request stage limits and replay limits; require equality of compiled/context/original checked-package identities, preserve the original source/library-lock binding, strictly read the emitted bytes and compare the full recompiled CheckedPackageV2 with the original before retaining EmittedUnit<AdmittedContext> and exposing its context or invoking the request; projection/encoder refusal can precede context authentication because public stage-limit decoding needs the genuine O-09 wire; FSL owns selected-function body and occurrence-origin membership at invocation through its composite-site locator, with binding-checked Refused reports; imported contexts return ImportedContextUnsupported until original admitted dependency packages are retained by CG; inline operands refuse
  - name: OriginalCompositeEqRequest::admitted_context
    status: planned; package-bound enum migration under FR-018
    inputs: [immutable successfully authenticated OriginalCompositeEqRequest reference]
    output: immutable fsl_replay AdmittedContext reference borrowed from the retained EmittedUnit<AdmittedContext>
    semantics: expose only the genuine context retained after source, original lock, identity and exact full-package checks; Recompile carries AdmittedRefusal and preserves Package, Resource and Fault instead of stringifying or reclassifying a stopped compile; existing pre-invocation RequestDecode, PackageRead, PackageReadLimit, ContextMismatch and ImportedContextUnsupported boundaries remain distinct; a failed request exposes no context or partial preparation
  - name: OriginalCompositeEqRequest::settle_verified
    inputs: [retained VerifiedShadow evidence]
    output: OriginalCompositeEqReport | CompositeBuildError
    semantics: retain actual sent CompositeIdentity before calling the public FSL settle_verified_shadow facade, then feed its genuine report to verified_shadow_terminal_value; the owned result exposes the report, sent identity and binding-checked settlement; no Kani, proof-strength or native observation is produced
  - name: verified_shadow_terminal_value
    inputs: [retained CompositeIdentity of the verified claim actually sent, optional genuine FSL VerifiedShadowReport]
    output: VerifiedShadowSettlement | CompositeReportError (MissingReport | ClaimMismatch)
    semantics: compare the full report.claim() with the retained sent identity before reading its typed result; a missing or different report has no terminal value; the private settlement stores FSL's VerifiedShadowResult and derives terminal_value() from that result (FR-033 AC-9)
  - name: generate_composite_equality_oracles
    status: planned admitted-context signature; existing scalar/composite closure obligations remain required
    inputs: [admitted ContractPackageV1 reference, Option borrowing a genuine root fsl_replay AdmittedContext, full ContractRequestPosition list, matching item positions, CompositeEqualityItem list, CompositeEqualityLimits]
    output: CompositeEqualityOracles | OracleGenerationError
    semantics: FR-018 defines the exact Rust signature and generated prepared-environment ABI; preserve work-setting and whole-request accounting/position checks; validate Some against package.source.package_id (original checked package, not lowered identity) before all classification, even for primitives; None permits context-free traversal and precise key-free refusals but each reached nominal reconstruction requires genuine context and otherwise returns typed MissingAdmittedContext; per-item Unknown declaration/case and Foreign lookup refusals retain owning fields; source/lock/full-original-package authentication remains mandatory on the native OriginalCompositeEqContext route before its retained context is exposed, and that route supplies Some; standalone None is not source authentication; generated preparation also takes Option and keeps private binding/index checks; no raw caller index, generated NodeKey constructor, or replacement replay evaluator is admitted; a whole-generation failure publishes no artifact
  - name: negotiate_backend_provider
    inputs: [BackendProviderEnvelope]
    output: ItemSettlement list | EnvelopeRefusal
    semantics: settles every item of the envelope in request order against a closed backend kind; an item naming a backend nothing here can settle for settles as invalid-request/unknown-backend inside the Ok list, never as one that can; the whole envelope is refused only for an unsupported contract_version or capability_vocabulary (FR-019)
  - name: BackendKind::from_descriptor
    inputs: [CG BackendDescriptor reference]
    output: Option<BackendKind>
    semantics: linked origin uses from_identity. Process origin gives Process of the exact descriptor identity, including textual kani and verus (FR-019).
  - name: BackendKind::from_identity
    inputs: [backend identity]
    output: Option<BackendKind>
    semantics: planned finite lookup maps kani to Kani, verus to Verus, and every other identity to None. Finite kind order is Kani then Verus, followed by Process as a separate category (FR-019).
  - name: RoutedGenerationItem::from_descriptor
    inputs: [request_index usize, node_id CheckedNodeId, backend Candidate, CG BackendDescriptor reference]
    output: RoutedGenerationItem | RoutedItemConstructionError (DescriptorBackendMismatch{backend, descriptor} | UnknownLinkedBackend{backend})
    semantics: checks that backend identity equals descriptor identity and derives the private kind through BackendKind::from_descriptor; backend and kind are private, request_index and node_id are public, so the driver cannot inject a hand-built Process kind or reassign the backend (FR-022)
  - name: generate_routed
    inputs: [admitted ContractPackageV1 reference, complete ContractRequestPosition list of DriverItem (node_id and ContractDriverResultSelection) or ContextRoot in lowering order, RoutedGenerationItem list (public request_index usize, public node_id CheckedNodeId, private backend Candidate and BackendKind plus bound Verus selection of original package and occurrence and FR-833 admission identity on that route), GenerationContexts (optional kani KaniGenerationContext of resource ceilings and unwind policy: explicit bounds serialize as their existing numeric value, while absent/toolchain-default serializes as the stable string `toolchain_default`; optional verus VerusGenerationContext keyed by driver request index with owner-admitted checked occurrence and full binding projection plus FR-833 target and verifier entry point; Process needs no context)]
    output: RoutedGeneration (items, one RoutedItemOutput of request_index, backend, AdmittedItemAccounting and KindOutput per routed item in ascending request_index; Verus KindOutput carries its artifact or its local refusal; rejected BackendKind list; claim_map Option<ClaimMap<ExactScalarClaim>>, Some after a Kani group; oracle_artifacts Option<Vec<Artifact>>, the package-backed scalar oracle crate of that group, Some after a Kani group) | RoutedGenerationError (Package(PackageRequestError) | ContractScalar(ContractScalarError) | DuplicateRequestIndex{request_index} | BackendKindDisagrees{request_index, backend, routed, converted Option<BackendKind>} | MissingKindContext{kind} | DuplicateHarness{harness HarnessPath (module ModuleSymbol, harness HarnessSymbol)} | KaniRecordCountMismatch{records usize, items usize} | KaniDuplicatePositionOutOfRange{first_index usize, items usize} | Kani(KaniObligationError))
    semantics: validates the full lowering-position/accounting correspondence once, retains each routed position's admitted record and source occurrences, and runs the selected backend-kind generation arm without re-settling or re-routing; an IR-refused position yields PackageRefused before backend generation; the Kani arm generates scalar claims from the admitted package and caller-selected FR-049 result occurrence, then runs negotiate_kani_obligations over its lowered items in ascending request_index, rewrites every record index to the driver's request index and joins harnesses by harness_symbol through route_records; no FR-019 Disposition is constructed (FR-022, FR-039)
    verus: the closed-kind arm reads the original request index and occurrence-bound context and calls FR-059 in Postcondition mode. Missing context, missing full bindings, and mismatched context yield distinct local refusals (FR-022).
  - name: generate_exact_function_oracles
    inputs: [admitted ContractPackageV1, complete ContractRequestPosition list, function-position usize list aligned with ExactFunctionDeclaration list, ExactFunctionDeclaration list, item-position usize list aligned with ExactFunctionItem list, ExactFunctionItem list]
    output: ExactFunctionOracles | OracleGenerationError
    semantics: function-application oracles over the declared functions selected from one admitted FR-330 package, plus a typed claim map; exact request-position accounting is checked before generation, per-item problems are refusals, and only a whole-generation failure is an error (FR-021, FR-039)
  - name: generate_verus_operation_contract
    status: planned under FR-059
    inputs: [VerusGenerationRequest with VerusEmissionKind, checked occurrence and bound Rust function, original item identity, full occurrence-bound abstraction projection from FSL FR-307 for Postcondition, optional explicit checked operation-precondition occurrence and its full owner export, and the original owner-admitted FR-833 library target and verifier entry point for routed use]
    output: VerusArtifact | typed item-local refusal
    semantics: Postcondition emits the exact selected implementation postcondition and representation obligations on the named Rust method. An explicitly supplied checked operation precondition is emitted from its own same-owner occurrence and binding projection as a separate authored requires; absence emits no authored precondition. RustLoopInvariant is an explicitly excluded local mode over a real checked invariant occurrence and bound function. That mode refuses before loop lookup, with no native request option (FR-022, FR-059).
  - name: execute_verus_operation_contract
    status: planned under FR-059
    inputs: [VerusExecutionRequest with associated generated VerusArtifact, original admitted library target and verifier entry point, caller deadline, process limits and cancellation]
    output: VerusExecutionEvidence | typed execution refusal
    semantics: after generation use bounded selection and pre-run probes of the same admitted entry point before verifying the exact associated artifact and method. Preserve the probe and verification phases, both versions on mismatch, actual Rust toolchain, options, and outcome as typed evidence. Closed adapter terminal dispatch passes only that evidence or typed refusal via Driver into FSL settlement (FR-026, FR-059).
  - name: decode_falsification
    inputs: [harness symbol, module symbol, ObligationBinding list, Kani playback transcript]
    output: named fsl-replay WitnessValue list | DecodeFailure (code, source_id, context)
    semantics: selects the one assertion playback block of a Kani run and types its concrete bytes with the harness's persisted obligation schema position for position with its kani::any() calls, refusing on a non-argument binding, transcript, harness-identity or decode mismatch (FR-016)
  - name: replay_falsification
    inputs: [harness symbol, check text, named fsl-replay WitnessValue list, ReplayParameter list (argument name, node id), a function from the witness ReplaySource to the complete ReplayRequestWire]
    output: the fsl-replay WitnessArmResult | SpineReplayError (UnboundArgument{argument} | FieldDelimiter | Transcript(MalformedTranscript) | Refused(ReplayRefusal) | WrongArm)
    semantics: builds the backend-witness transcript keyed by parameter node id and calls fsl_replay::replay, returning FSL's own settlement; a Boolean value is replayed as 1 or 0 (FR-016)
  - name: ReplayPackage::new
    inputs: [ReplayInputs (proved unit LockedSource, DependencyLock list, accounting and stage limits, ReplayClocks (program and dependency clock rows)), function name]
    output: ReplayPackage | ReplayPackageError (InvalidFunction{function} | Dependencies(DependencyLockError: Input(DependencyInputRefusal) | Clock(InvalidClock; FR-016-AC-31), where a repeated dependency identity is FSL's DuplicateIdentity refusal from DependencyInput::new, FR-016-AC-24) | CallSite(CallSiteRefusal))
    semantics: compiles the proved unit, together with the lock's dependency selections as its dependency input, through fsl_replay::call_site and keeps the package id and each parameter's node id; ReplayPackage::request builds the complete ReplayRequestWire from the same lock, filling package.dependencies with one `DependencyEntryWire { identity, sources }` per lock dependency selection in ascending identity order, preserving the exact selected source references without a dependency `package_id` wire field; the byte provision supplies the unit and selected dependency source bytes named by those references; before FSL dispatch CG compares every request dependency identity and complete sources list with the independently admitted package/dependency selection and returns a typed mismatch for any difference; FSL refuses a request naming a dependency the unit does not import (FR-016)
  - name: ReplayPackage::obligation_identity
    inputs: [ReplayPackage, KaniObligationIdentity (the harness replayed)]
    output: fsl-replay ObligationIdentity | ObligationIdentityError (UnboundArgument{argument} | UnboundParameter{parameter} | UnboundedDomain{argument} | BoundedBoolean{argument} | Digest(DigestError: the encoder refused the preimage))
    semantics: legacy V1 helper for the ADR-013 O-09 function-contract obligation identity: SHA-256 over the RFC 8785 encoding, made by filament-canonical in core::canonical, of the FunctionSite's function node id and declaration occurrence key, the harness's ObligationKind and the arguments (parameter node id and declared domain) ascending by identifier; the arguments must be exactly the function's parameters, each bound. This CG-minted spelling is interim and does not supply the active producer-issued identity required by FR-016-AC-26 to FR-016-AC-28 (AD-003 E-1)
  - name: ReplayPackage::request
    inputs: [ReplayPackage, KaniObligationIdentity (the harness replayed), ReplaySource]
    output: the complete fsl-replay ReplayRequestWire | ObligationIdentityError
    semantics: builds the request whose obligation_identity slot is ReplayPackage::obligation_identity of that harness, so a slot that is not that identity is not representable (FR-016-AC-26)
  - name: FrameReplay::new
    inputs: [FrameReplayInputs (proving-run ReplayInputs, independently selected CG frame item with admitted package_id, request_index and complete frame occurrence, optional driver-supplied typed fsl-replay OperationSite.frame_operation target with its package_id/request_index/occurrence association, domain package ProvidedDocuments, invocation and snapshot ProvidedDocuments, fsl-replay OperationName as locator, invocation DocumentRef, ClaimedChange, the falsified harness's StateFrameIdentity, parsed Playback from the falsified outcome's complete counterexample text, requested decode limits; no obligation identity and no transcript)]
    output: FrameReplay (request ReplayRequestWire, envelope WitnessPacket) | FrameReplayError (Dependencies | CallSite(CallSiteRefusal) | ClaimMismatch (missing or mismatched selected target, package_id, request_index or frame occurrence) | Name | Transcript | Envelope | Refused | NotAFrame | FieldSetMismatch | Decode(DecodeFailure) | OutOfDomain | PreState(PreStateFault) | ScopeMismatch | Identity; IR-1520, FR-024-AC-73: ObligationIdentityMismatch)
    semantics: checks the driver's target association against the independently selected CG item and its exact target value against FSL's OperationSite.frame_operation for the proved unit, refusing any mismatch before request or packet construction without a name-only fallback; checks the harness is a frame over exactly its state fields scoped to the requested operation, rechecks parsed Playback source length and value count under the component-wise minimum of requested and proving-run decode limits, decodes the playback against the harness's state_fields, checks each decoded value against its declared range, compiles the proved unit with its domain packages and dependencies through fsl_replay::call_site selected by the operation's name, checks the harness's anchor and frame against the answer and the decoded pre state against the pre snapshot the invocation names, then builds the frame counterexample payload from the answer (anchor, frame, frame occurrence) and the obligation identity minted from the answer and the harness (IR-1520, FR-024-AC-73: it first compares the minted identity with the harness's obligation member and refuses a difference with ObligationIdentityMismatch); the frame packet and request carry the supplied and checked FSL target unchanged; the envelope's clause_node is the payload's frame node and its occurrence_key the payload's frame occurrence; FrameReplay::replay reconstructs the envelope and calls fsl_replay::replay_frame, returning FSL's result (FR-015, FR-024-AC-48 to FR-024-AC-51, FR-024-AC-54 to FR-024-AC-56)
  - name: StateClauseReplay::new
    inputs: [StateClauseReplayInputs (proving-run ReplayInputs, domain package ProvidedDocuments, the admitted package and the clause's node, fsl-replay OperationName and clause name, the state object's address, three document identity labels, the decoded playback, the post-state values, the obligation identity)]
    output: StateClauseReplay (request ReplayRequestWire, envelope WitnessPacket; replay and replay_through return FSL's StateClauseReplayResult) | StateClauseReplayError (Dependencies | CallSite(CallSiteRefusal) | Name | Transcript | Envelope | Document(DocumentError: Encode | Model(ModelError) | Clause{refusal StateFrameRefusal}) | MissingField{field} | UndeclaredField{field} | DuplicateField{field} | OutOfDomain{field} | UnsupportedOperationShape{operation, declaration} | Refused)
    semantics: builds the invocation and snapshot documents from the playback and the post-state values through core::canonical, locates the clause through fsl_replay::call_site selected by ClauseName, and builds the Witness-arm envelope whose clause_node and occurrence_key are the ClauseSite's; replay_through hands the request and envelope to a caller-supplied executor and replay uses fsl_replay::replay_state_clause (FR-024-AC-11 to AC-19; results settle per FR-029-AC-16)
  - name: StateClauseReplay::new_invariant
    inputs: [InvariantReplayInputs (proving-run ReplayInputs, domain package ProvidedDocuments, the admitted package, the invariant's clause node and the model object declaration node, the harness's drawn state_fields in draw order, unread_values (Vec<(String, i64)>: name and i64 value of each declared field the invariant does not read, as playback is; new public member, IR-1512), fsl-replay clause name, the self object's address, the caller's SelectedAnchor, the current snapshot's identity labels, the decoded playback, the obligation identity)]
    output: StateClauseReplay (request ReplayRequestWire, envelope WitnessPacket; replay and replay_through return FSL's StateClauseReplayResult) | StateClauseReplayError (Dependencies | CallSite(CallSiteRefusal) | ClauseSelectionMismatch | Name | Transcript | Envelope | Document | DuplicateDocumentIdentity | ModelFields | MissingField{field} | UndeclaredField{field} | DuplicateField{field} | OutOfDomain{field} | UnreadValueForReadField{field} (IR-1512) | UnreadFieldNotRanged{field} (IR-1512) | Refused)
    semantics: locates the invariant through fsl_replay::call_site selected by ClauseName, binds every declared field of the object (each drawn field from the playback, each unread declared field from unread_values; a declared field neither drawn nor supplied is MissingField, and a supplied name that is drawn or read, undeclared, repeated or outside the accessor range (a supplied value for a field with no i64 accessor range is UnreadFieldNotRanged; OutOfDomain is for a real i64 range) is refused before any document is built, the supplied entries checked in order and each against drawn-or-read, undeclared, repeated, unranged, then range, and MissingField last: the first failing check is returned), builds the one current snapshot through core::canonical with the caller's anchor, and builds the Witness-arm envelope whose observation is ClauseSelectionInput::Current with the same anchor and whose clause_node and occurrence_key are the ClauseSite's; the transcript's operation name is the anchor's name and the payload's witness record is none; CG never infers the anchor (FR-024-AC-57 to FR-024-AC-64, FR-024-AC-69, FR-024-AC-70)
  - name: InvariantReplayInputs::decode_falsification
    inputs: [mutable InvariantReplayInputs whose playback is empty, StateClauseHarness (V2Clause | StateFrame), parsed Playback from the falsified outcome's complete counterexample text, requested WitnessDecodeLimits]
    output: Result<(), StateClauseReplayError (PlaybackAlreadySupplied | NotInvariantHarness | ObligationIdentityMismatch | HarnessMismatch{member} | Decode(DecodeFailure) | AssertionMismatch)>; on success the inputs hold the ordered named i64 value of each drawn field
    semantics: accepts only a scalar V2 invariant harness whose clause node, declaring object and drawn field order are the inputs' and whose obligation equals the inputs' `obligation_identity` (FR-024-AC-65, FR-024-AC-66); decodes the playback under the component-wise minimum of the requested and proving-run decode limits against the harness's state_fields through the shared decoder, and requires the failed check to be the generated invariant assertion (FR-024-AC-61, FR-024-AC-62)
  - name: parse_state_clause_falsification
    status: planned CG production entry in kani/classify.rs for AD-004 step 5 L-6; exported at the crate root with its typed error
    inputs: [KaniRunOutcome, harness symbol, module symbol, requested WitnessDecodeLimits, run WitnessDecodeLimits]
    output: borrowed Playback | StateClausePlaybackError (NotFalsified | Refused(PlaybackRefusal))
    semantics: requires KaniRunOutcome::Falsified before reading any text, otherwise returns NotFalsified; the old StateClauseReplayError::NotFalsified becomes unreachable and is retired with the typed replay signature, and its existing non-falsified-run test moves to this helper; computes effective bytes=min(requested.bytes, run.bytes) and values=min(requested.values, run.values), then calls kani/output/playback.rs::parse_assertion_playback exactly once with the falsified outcome's complete counterexample text, harness/module identities and effective bounds; maps its typed refusal to Refused and never substitutes select_counterexample or a shortened block, preserving multiple-assertion refusal and complete-text source_len; the one WitnessDecodeLimits type lives in kani/output/playback.rs and keeps its crate-root re-export, so classifier imports output but output imports neither classifier nor replay; TC-026 exercises the production helper's non-falsified, byte and value refusals before typed replay decoding (AD-004 L-6; FR-016-AC-6)
  - name: StateClauseReplayInputs::decode_falsification
    status: planned typed-playback boundary under AD-004 step 5 L-6
    inputs: [mutable StateClauseReplayInputs whose playback values are empty, the falsified postcondition harness's StateFrameIdentity, parsed Playback from parse_state_clause_falsification, requested WitnessDecodeLimits]
    output: Result<(), StateClauseReplayError (PlaybackAlreadySupplied | NotPostconditionHarness | HarnessMismatch{member} | Document(DocumentError::Clause) | Decode(DecodeFailure) | AssertionMismatch; IR-1520, FR-024-AC-71: ObligationIdentityMismatch)>; on success the borrowed StateClauseReplayInputs holds ordered named i64 pre-state values
    semantics: independently recomputes effective bytes=min(requested.bytes, self.run.decode_limits.bytes) and values=min(requested.values, self.run.decode_limits.values) before decode_playback, even if a caller supplies Playback parsed under wider bounds; checks the harness against the selected clause, operation, object, anchor, frame, generated postcondition property and state-field draw order, and explicitly requires Playback's module::harness path to equal StateFrameIdentity's path through decode_playback (mismatch remains Decode with cg_witness_harness_identity_mismatch); it decodes the already-parsed entries under its recomputed bounds and verifies the generated assertion before populating pre-state values; it accepts no KaniRunOutcome or raw transcript and never invokes the output parser; TC-026 retains byte/value limit and harness-mismatch evidence for this public method (AD-004 L-6; FR-016-AC-6; FR-024-AC-11 to AC-19)
  - name: replay_counterexample
    inputs: [KaniObligationIdentity, parsed Playback from kani/output/playback.rs, ReplayPackage]
    output: ReplayVerdict (Reproduced | EvidenceFailure(Decode(DecodeFailure) | Domain | Verdict, which carries FSL's DisagreementCause when the settlement is inconclusive)) | SpineReplayError (the replay_falsification variants | Identity(ObligationIdentityError))
    semantics: the caller must parse the complete retained transcript once through kani/output/playback.rs under byte and value bounds, which preserves its source_len and refuses malformed or multiple assertions; replay independently checks the parsed source byte length, value count and harness identity against the package's proving-run bounds and identity, checks every integer value against its argument's declared bounds before any native replay, builds the O-09 obligation identity of the harness (ReplayPackage::obligation_identity), replays natively, and reports a decode, domain or verdict mismatch as the one EvidenceFailure verdict, never as a clause success or failure; Boolean and i64 values only (FR-016); the later filament-driver production intake is IR-1106
  - name: replay_counterexample_through
    inputs: [KaniObligationIdentity, parsed Playback, ReplayPackage, an executor from the built ReplayRequestWire to a fsl-replay ReplayResult or ReplayRefusal]
    output: as replay_counterexample
    semantics: replay_counterexample with the request handed to the caller's executor, which ends in fsl_replay::replay, so a caller can observe the request FSL receives; kept public because the harness fixtures that build a KaniObligationIdentity and its playback live in the integration tests (FR-016-AC-26)
  - name: bound_strategy::census::compute_census
    inputs: [Relation, Domain]
    output: BoundaryCensus | StrategyDiagnostic
    semantics: the Boundary census for one relation over its domain, with the untagged out-of-domain and unrepresentable-edge arrays; fails only for a reversed domain, and a single-tagged census is still returned so its refusal is reported by the census (FR-010)
  - name: bound_strategy::census::render_edge_constants
    inputs: [BoundaryCensus, CensusNames]
    output: rendered Rust source | StrategyDiagnostic
    semantics: renders the untagged out-of-domain and unrepresentable-edge constants that every bundle for a non-refused population request carries (FR-010)
  - name: bound_strategy::census::render_boundary_constants
    inputs: [BoundaryCensus, CensusNames]
    output: rendered Rust source | StrategyDiagnostic
    semantics: renders the tagged in-domain census with the edge constants; refuses UnsupportedCampaignConstraint when the in-domain census is single-tagged (FR-010)
  - name: bound_strategy::population::side_values
    inputs: [Relation, Domain, PopulationSide]
    output: SideValues | StrategyDiagnostic
    semantics: the constructive valuations of one side of a relation over its domain; an empty side refuses EmptyPopulation with terminal state unsupported (FR-009, FR-012)
  - name: bound_strategy::population::render_population
    inputs: [PopulationRequest]
    output: RenderedPopulation | StrategyDiagnostic
    semantics: renders the requested Satisfying, Violating or Broad population; refuses a wrong or non-unique identifier set, the first empty requested side, and source that does not parse or exceeds the source limit (FR-009, FR-012)
  - name: cli_generate
    status: planned; no executable CLI is provided by this library candidate
    inputs: [serialized package path, destination, backend flags]
    output: stable exit status, diagnostics, and published bundle identity
    semantics: equivalent to the library API and never edits developer-owned regions
artifact_bundle:
  scope: planned multi-backend generate_bundle; implemented bound-oracle batches contain only oracle source and source maps
  required:
    - executable Rust oracles
    - tri-state harnesses
    - shaped proptest strategies
    - Kani obligations and proof dependency graph
    - coverage source map and vacuity map
    - diagnostics
diagnostics:
  bound_batch_errors: typed ResourceLimitExceeded, Clause(full ClauseRef plus existing lower-level diagnostics and exact rejected IR source spans for expression failures), or Bundle(existing publication diagnostic); no partial artifacts
  no_executable: separate successful non-artifact result for valid empty or informational-only populations, not a terminal-state claim
  terminal_states: [generated, unsupported, invalid-input, backend-unavailable, io-failed, inconclusive]
  implemented_mapping:
    generated: successful supported Boolean-root lowering, including obligation-free bounded-integer comparisons over direct input and state scalar observations
    unsupported: unsupported expression, dependency, obligation, saturating arithmetic (UnsupportedSaturatingArithmetic), or bounded resource
    invalid-input: non-Boolean root or generated-name collision
    inconclusive: internal syntax, serialization, or generator-mode invariant failure; the latter uses the stable GenerationErrorCode::InternalInvariantViolation code and produces no artifact
    backend-unavailable: reserved for external backends
    io-failed: reserved for atomic publication
  rule: no non-generated state may be converted into a complete artifact claim
  fields: [stable code, terminal state, stable input path, exact IR source span required for NonBooleanRoot/UnsupportedExpression/UnsupportedDependency/UnsupportedObligations/UnsupportedSaturatingArithmetic and absent for non-expression failures, optional preserved lower-level generation code, human detail]
oracle_slice:
  schemas: generated Rust and source-map outputs each identify and validate against their own versioned schema
  source_limit: 1048576 bytes per clause, enforced during rendering
  artifact_names: readable names built from the requirement, revision and clause names, used bare when one clause holds the name; clauses sharing a name are suffixed `_{n}`, numbered from 1 in ascending full-identity order; with per-clause source-map paths
  supported_expression_grammar: Boolean literals, Boolean direct value references, Boolean not/operators, bounded i64 literals, bounded i64 direct input/state value references, all six comparisons with a Boolean clause root, and integer add, subtract, multiply, divide and remainder over a `reject` integer type, whose meaning and outcomes FR-031 states (a native oracle with any arithmetic node returns `Outcome<bool>`, and one with none returns `bool`)
  integer_representation_boundary: an IR integer declaration or literal may be i128, but this V1 oracle and its generated dependencies require every endpoint and literal to fit i64; the first out-of-range expression refuses as UnsupportedExpression at its source span, with no generated source (FR-031-AC-28)
  dependency_types: Boolean dependencies render as bool; bounded-integer dependencies render as i64; current/pre/post observations remain distinct parameters
  undefined_result_boundary: a typed expression carrying a definedness obligation other than a discharged non-zero divisor or checked range refuses before rendering; numeric negation and every add, subtract, multiply, divide or remainder node over a `saturate` integer type are unsupported; an add, subtract, multiply, divide or remainder node over a `reject` integer type is rendered as an exact-kernel (`filament-exact`) operation whose refused or undefined outcome is the oracle's outcome (FR-031), so no checked result is unwrapped or defaulted into bool
  refusal_locus: NonBooleanRoot carries the clause-root SourceSpan; UnsupportedExpression, UnsupportedDependency and UnsupportedSaturatingArithmetic carry the first rejected expression node's SourceSpan in authored preorder (the last is a refusal whose message names the missing runtime saturating operation, FR-031); UnsupportedObligations carries the first retained obligation's SourceSpan in IR order; none produces a partial artifact
  invalid_generated_syntax: generate_boolean_oracle's GenerationErrorCode::InvalidGeneratedSyntax means generated source that did not parse, or whose rendered lines did not match its own source map (the missing-line case of NFR-005); the stable code is unchanged and no artifact is produced
harness_strategy_slice:
  output: generated Rust artifact
  campaign_policy: minimum accepted, minimum rejected, and maximum explicit-discard invocation counts are caller-supplied, rendered once as generated constants, and bound into deterministic request identity; zero is the valid rejected floor for a declared total precondition
  campaign_execution: the public generated runner is the campaign-level entry point; it owns the proptest loop, creates observations, records every explicit discard, invokes the private verdict adapter, and always classifies retained accounting as passed, below an accepted/rejected floor, above the explicit-discard ceiling, exhausted, or failed
  accounting_unit: accepted, rejected, and failed count adapter invocations; discarded counts explicit discards that do not invoke the adapter; attempted equals accepted plus rejected plus discarded, including global-reject retries and shrink replays rather than distinct generated values, and supplies the exact denominator for rejected/attempted and discarded/attempted rates
  discard_boundary: a precondition rejection returned by the test closure is a proptest global reject recorded in rejected, while the generated discarded constructor is a separate explicit-discard channel recorded in discarded; the caller-owned max_global_rejects setting governs framework search exhaustion and the generated policy governs the retained invocation counters
  campaign_conclusion: policy applies to the complete supplied report including prior invocations/discards; completed searches enforce the discard ceiling then accepted/rejected floors; every framework Abort returns Exhausted with its reason, summary, and optional boxed policy failure, including all-rejected and zero-attempt aborted searches; a completed fresh zero-case campaign returns BelowAcceptedFloor, and explicit discards above the requested ceiling produce a distinct typed result
  expected_domain: generated integer cases expose executable accepted/rejected verdict checks; generated enum populations contain declared admissible members only and execute their admission expectation; generated Boolean campaign constructors bind accepted, rejected, or explicit-discarded disposition to the exact values consumed by the owned runner
  generated_crate_lints: generated crate roots deny missing documentation and compile under denied warnings
  source_limit: harness and strategy Rust are rejected above 1048576 bytes before bundling
  artifact_names: readable names built from the request's requirement, revision and clause names
bound_strategy_slice:
  requirements: [FR-008, FR-009, FR-010, FR-011, FR-012, FR-013, NFR-004]
  depends_on: FR-014 bounded-integer comparison oracles; filament-contract-ir FR-012 through FR-015 and FR-023; filament-contract-runtime FR-001, FR-003, FR-004 and interface-001
  terms: the domain of a read is the inclusive minimum..=maximum of its integer declaration, not the IR IntegerType.domain representation field (filament-contract-ir FR-013); a read is one value-reference operand identified by declaration SymbolName and observation current, pre, or post (filament-contract-ir FR-014); the primary read is the left operand when it is a read, otherwise the right; the partner read is the other operand when both are reads
  admission: first the same admission generate_bound_oracles applies; then clause kind Precondition, Postcondition, or Invariant at any anchor the IR accepts; then a root of exactly one Compare whose operands are each an integer read or an IntegerLiteral, with at least one read, not the same read twice, and not Current mixed with Pre or Post of one declaration
  refusals: new variants of the existing StrategyErrorCode, checked in order UnknownClause (invalid-input), UnsupportedClause (preserves the oracle's code, terminal state, and span), UnsupportedClauseKind (unsupported), UnsupportedRelation (unsupported); then per population EmptyPopulation (unsupported) and UnsupportedCampaignConstraint (unsupported); each carries the full ClauseRef; UnsupportedClause carries the oracle diagnostic's span and UnsupportedRelation the first offending node's SourceSpan in authored preorder, per the oracle refusal locus, while UnknownClause, UnsupportedClauseKind, EmptyPopulation, and UnsupportedCampaignConstraint carry no span; a literal-only Compare and a Boolean or Text comparison refuse as UnsupportedRelation; no partial bundle or artifact; UnknownClause adds invalid-input for an unknown strategy ClauseRef to implemented_mapping, and UnsupportedClause keeps the oracle's terminal state, including invalid-input for a non-Boolean root
  domains: inclusive IntegerType minimum/maximum; both operands of one Compare share one IntegerType; no caller-supplied range
  cases: a complete valuation of the clause's reads, including Post reads; the tag is the value the generated oracle returns for it and claims nothing about any other clause
  populations: Satisfying and Violating are constructed directly (interval draws and primary-dependent partner draws, 128-bit checked size and index arithmetic); Broad holds both with side-preserving tags and requires both sides non-empty; no filter, assume, reject, or discard
  census: Boundary is a generated constant in-domain census of primary edges min, min+1, max-1, max and literal edges k-1, k, k+1, each paired with partners v-1, v, v+1 in domain, tagged Holds or Violated, ordered by primary then partner, deduplicated, refused when single-tagged
  out_of_domain: every bundle generated for a non-refused population request carries a generated constant array of untagged out-of-domain edge cases for consumer domain-admission tests; the codegen runner never evaluates them and no counter records them
  unrepresentable_edges: edge values outside i64 are listed in a generated constant array by read, edge, and direction, never clamped or wrapped
  runner: subject-free oracle conformance; the oracle result maps by clause kind (Precondition false to RejectedPrecondition, Postcondition false to FailedPostcondition, Invariant false to FailedPostcondition with an Invariant observation, true to Passed); verdicts are built through runtime construct_verdict with the IR ExecutionPoint's serialized name and recorded through runtime record_campaign_verdict, so counters follow filament-contract-runtime FR-004; the runtime adapt_to_proptest operations are deliberately not used, and rejected preconditions stay counted only in rejected, never as successful evidence; a verdict equal to the tag's prediction returns a passing proptest result, otherwise ConformanceMismatch; never a global reject or explicit discard; the census runner evaluates each in-domain census case once in order without shrinking; a false invariant uses the failure detail the runtime provides for a contract clause until filament-contract-runtime specifies one; an identity mismatch from recording fails the campaign; FR-002 floors, ceiling, and Exhausted conclusions apply unchanged, and a proptest failure concludes ConformanceMismatch after the discard-ceiling check, never Failed
  rates: the bound-strategy summary alone exposes discard_rate() and rejection_rate(), each Some((numerator, attempted)), or None at zero attempted or when the report snapshot is at_limit (filament-contract-runtime FR-004); a public generated summary_from_snapshot operation exposes this calculation without inventing a resumable report or local counter format; the harness summary is unchanged
  shrinking: partner values derive from the current primary value at every step; tags never change; Broad never shrinks across sides; shrink replays count in attempted
  consumer: case types expose one i64 field per read named by the generated oracle's dependency parameter identifier, plus constant IR declaration SymbolName and observation-name (current, pre, post; input declarations are always current) strings, where a filament-spec-language field projection's SymbolName is SL's deterministic field alias mapped back through SL FR-034 read correspondence; generated code depends only on proptest, filament-contract-runtime, and core/std; no serialized case, census, or summary format and no new schemas/ file; the generated header states the full ClauseRef
  out_of_scope: Boolean connectives over comparisons; Boolean literal, reference, and negation roots; a Compare of one read with itself; Current mixed with Pre or Post of one declaration; arithmetic, negation, and definedness obligations: relation admission accepts only integer reads and literals as comparison operands, so an arithmetic operand is refused as UnsupportedRelation when its oracle generates, and oracle admission refuses negation, an undischarged obligation and, from FR-031, divide, remainder and `saturate` arithmetic, so no admitted clause has an overflow edge; a numeric subject harness where an operation produces the post-state; StatePinned and NoEvent campaigns, which stay on the caller-constraint generate_i64_strategy API
v2_bound_strategy_slice:
  status: planned replacement, not a simultaneous supported V1 and V2 strategy path
  selection: one admitted CheckedPackageV2, checked clause id and authentic claim occurrence; IR's public clause-context comparison accessor supplies operator, ordered operands, declaration provenance, observation and exact inclusive bounds
  execution_point: one filament-contract-ir-owned ExecutionPoint obtained through IR-1013's planned typed CheckedPackageV2 accessor keyed by this selected checked clause and authentic claim occurrence from the accepted FSL ClauseBinding on the v2 node; absence refuses as MissingExecutionPoint, and a generated harness or verdict point differing from that selected binding refuses as ExecutionPointMismatch, with no artifact; no caller-supplied point or clause-kind default
  comparison_oracle: one selected-claim oracle takes only the accessor's typed comparison result; it shares FR-014's internal `lower_typed_integer_comparison` function in `src/oracle` for ordered direct read/read and read/literal integer.eq/ne/lt/le/gt/ge forms, including FR-014-AC-35's planned integer eq/ne derivation; no second evaluator, V1 BoundPackage, V1 bound oracle or V1-to-V2 adapter
  refusal: one typed located first refusal for the selected claim, with no partial strategy, census, runner or source; a refused sibling claim does not poison a valid selected claim
  verification: FR-008-AC-1 through FR-008-AC-10 and the V2 criteria of FR-009 through FR-013 and NFR-004 retain their own admission, constructive population, campaign and evidence obligations
kani_obligation_execution_slice:
  requirements: [FR-017]
  scope: running FR-015 harnesses, one per call (`execute_kani_obligation`) or many in one call (`execute_kani_obligations`, which forms groups of harnesses that share one launcher process; a batch is the caller's list, a group is one process); FR-015 generation, and the FR-014 oracles it embeds, have no slice of their own yet and are governed by their requirements alone
  refusals: a refusal when the crate's library source does not contain the harness source byte for byte (`HarnessNotInCrate`; in a batch it refuses the whole call before any process starts), a refusal for ambiguous placement or inconsistent bound assertion of a collection precondition artifact (`BoundTotalityAssertionMismatch`; all execution entries refuse before launch), a tool refusal naming a launcher that cannot be started and its path, and, after the run, a report refusal (`KaniExecutionRefusal::Report`) when the exported report is absent after a successful exit, unreadable, over the read bound, malformed, of another schema version, holding other than one harness result in a single run, or contradicting itself (a success harness that lists a failed, errored, undetermined or unknown check). The first three run nothing; a report refusal is never an outcome. A launcher stream over 8 MiB per harness is `OutputOverLimit` (stable code `kani_output_over_limit`, naming the stream, the limit and the harness count) and one that was not read (a capture thread panicked, or a poll or read failed) is `OutputUnread` (`kani_output_unread`); each stops the run and kills the process group. A group refused in a batch (its process is the unit, other groups keep their results, no member of it is classified): `BatchTimedOut` (the outer bound of N times T elapsed), a batch report that `HarnessMissing`, `HarnessDuplicated` or `HarnessUnrequested` (typed `KaniReportRefusal` causes), a missing report after a clean exit (`Report(Missing)`), and `PlaybackForNonMember` (a console block headed for a path that is not a member; a member's several counterexample blocks are not this, it takes the first)
  outcomes: `verified`, `falsified` with the concrete playback verbatim, `cover_unsatisfied` with satisfied and total counts, and `inconclusive` with one of `failed_without_counterexample`, `no_verdict`, `missing_cover_summary`, `vacuous_proof`, `unwind_bound_exhausted`, `timed_out`. Success is never defaulted: without a report that lists at least one successful check and every cover satisfied, a successful run is not `verified`. A run is given a caller-declared wall-clock budget on every request; one that has not concluded when the budget elapses is killed, along with every process in the launcher's own process group (the launcher leads it; a descendant that left the group, for example through `setsid`, is not guaranteed reached, only that the caller is never made to wait for it), and reported `inconclusive`/`timed_out` rather than left running
  evidence: the kind, harness path, launcher path, complete argument vector (including the harness identity's ordered options), unwind bound, solver kind, exit code, outcome, SUCCESS-check count and the per-check view (id, class, source file and line, status); for a member of a group of more than one harness, the argument vector is the group's complete vector and the evidence also carries the `batch` statement (`KaniBatchInvocation`: the members' `module::harness` paths in request order and the request timeout T in whole seconds, rounded up), which is absent from a single run's wire form. `launch_evidence` returns `KaniExecutionRefusal`. This repository retains none of it and computes no aggregate verdict
  no_verdict_diagnostics: (FR-017-AC-32 to FR-017-AC-37) the run-diagnostics record (type `KaniNoVerdictDiagnostics`, member `diagnostics`, both kept under their names) is attached to the evidence of an `inconclusive`/`no_verdict` run and to the `failed_without_counterexample` evidence whose `failureCause` is `timeout`, `out_of_memory`, `exit_code` or `unknown`, and to no other evidence: `diagnostics { phase, stdout { text, omittedBytes }, stderr { text, omittedBytes } }`; `phase` is a `KaniFailurePhase`, one of `launcher`, `compile`, `backend`, `solver` and `unknown`, derived per member from Kani's console markers (always `unknown` when the run exported a report, as every `failed_without_counterexample` run did) and never an input to classification; each `text` is the redacted tail of that stream, at most 8192 bytes, and `omittedBytes` the redacted bytes before it; redaction uses the request's crate, target and `home_directory`, never the process environment; the record is serialize-only
  failed_without_counterexample_cause: (FR-017-AC-37 to FR-017-AC-40) the evidence of an `inconclusive`/`failed_without_counterexample` run, and only that evidence, carries `failureCause` when the report's one `error_details` entry naming the harness states an `exit_status`; `failureCause` is a `KaniFailureCause`, serialized as `{ kind }` with `kind` one of `properties_failed`, `timeout` and `out_of_memory`, as `{ kind: "exit_code", code }` for `exit_code_<n>` with n a canonical signed 32-bit decimal, and as `{ kind: "unknown", exitStatus }` (escape-stripped, redacted like an excerpt, at most 64 bytes) for any other string; an `exit_status` that is neither null nor a string decoding to Unicode text (a number, a lone surrogate escape) keeps refusing the report as malformed; a `timeout`, `out_of_memory`, `exit_code` or `unknown` cause also carries `diagnostics` (phase `unknown`), a `properties_failed` cause does not; the cause is read in `src/kani/output/report.rs`, is serialize-only, never feeds classification, refusal or the batch timeout rule, and only the FR-029 terminal map and the scalar native run read it (the run's `proof_failure_class` and its rejection verdict `falsified_verdict`, which also requires a failed non-cover check in the evidence; IR-848 for the terminal map: `out_of_memory` gives `Incomplete(ResourceExhausted)`, `timeout` gives `Incomplete(TimedOut)`, any other cause or none gives `Failed`), and an unknown exit status is never a refusal
  outcome_source: the outcome is read from the report Kani exports under `-Z unstable-options --export-json`, in `src/kani/output/report.rs`, which returns a typed report; a report that is absent after a successful exit, unreadable, over the read bound, of another schema version, malformed, of an unknown check status or holding other than one harness result, or stating success while listing a failed, errored, undetermined or unknown check (`Inconsistent`) is a typed KaniReportRefusal, never an outcome; the report carries no concrete playback, so a falsifying playback block is taken from the console as a payload only and passed through verbatim to the FR-016 witness join
coverage_analysis_slice:
  implementation_boundary: parse_llvm_coverage, LlvmCoverage.observe, and classify_clause remain unbound observation primitives; the separate bound observation API performs no native-qualified aggregate analysis, campaign binding, or obligation discharge
  bound_observation_boundary: analyze_bound_coverage emits the strict codegen.bound-coverage-observations/v1 domain schema from a complete immutable generated bundle plus independently validated BoundPackage; no campaign binding, native execution, or obligation discharge
  bound_observation_output: complete ordered full-ClauseRef observations with independent typed implication census; computation state complete/incomplete/invalid_input/unsupported/no_executable; global refusal emits no clause observations and population not_emitted; null means unavailable, never measured zero; at most 16 MiB serialized bytes
  bound_source_root: at most 4096 UTF-8 bytes before normalization; the accepted canonical absolute root is retained in the report as the mapping configuration; root aliases use existing LLVM parser normalization, not filesystem resolution
  bound_count_consistency: within exact loop-free generated Boolean source, every measured consequent count is at most its owning oracle evaluation count; greater counts are retained with inconsistent_observation and no classification, never upgraded to exercised; the unbound primitive remains unchanged
  expected_population: immutable IR-owned executable clauses with typed expression, clause kind, execution anchor, declarations, dependencies and spans; exact artifact and map population equality; empty executable population is not_computed
  source_map: exactly one clause envelope carrying expectedConsequents counted independently from typed IR, one oracle_evaluation entry probe, and every implication_consequent entry probe
  probes: one-based single-line UTF-8 byte columns with exclusive end; function-declaration entry token for evaluation and first expression token for each consequent; probes are required for semantic roles and forbidden on clause envelopes
  llvm_export: full JSON export with type llvm.coverage.json.export, exact version 3.0.1, file segments present, and exactly one lexically normalized filename matching the generated artifact path under the caller-declared source root
  input_bounds: at most 16 MiB raw export before deserialization, 4096 files and 250000 segments across the export; strictly ordered nonzero coordinates and exactly six typed tuple fields; final transition has no inferred infinite extent
  path_semantics: normalize dot and repeated-separator aliases, reject parent traversal and backslashes, strip exact absolute package-root boundary; external absolute dependency paths cannot match generated paths; reject duplicate eligible normalized filenames
  segment_semantics: a single count-bearing non-gap active span must contain the entire entry-token probe; measured zero is distinct from unavailable data; no partial intersection or summary fallback
  classification:
    unexecuted: measured zero evaluation and no positive consequent observations
    vacuous: positive evaluation with a nonempty expected implication population and zero positive consequents
    partially_exercised: positive evaluation with a proper nonempty subset of expected consequents observed
    exercised: positive evaluation with every expected consequent observed, including the independently known empty implication set
    unavailable: no measured classification when input or a complete probe observation is absent
    inconsistent: positive consequent observation with zero oracle evaluation is rejected
  campaign_report: the analyzer consumes the filament-contract-runtime CampaignReport type so its complete counter set and failed-is-a-subset-of-accepted invariant are not restated by a caller-owned lookalike
  test_outcomes: [passed, failed, aborted, not_computed]
  independent_facts: accepted, rejected, failed, and discarded runtime counts plus test outcome are retained verbatim and never used to upgrade coverage classification
  accounting: failed postconditions prohibit passed execution; positive oracle coverage with zero invocations is inconsistent when the generated campaign is declared the only execution source
  revision: for V1 compare IR and source-map u64 revision to runtime RevisionId using the canonical decimal string without leading zeroes; for V2 compare FR-011 canonical structural qocc2_ and qpkg2_ renderings of the FSL driver-bound FR-331 claim occurrence and CheckedPackageV2 name plus complete lock matched to the process FR-331 request owner when a process frame exists, or from the linked driver's one E4-emitted/E5-admitted package in generated map and runtime RequirementId/RevisionId, using exact canonical text or typed fields without u64 conversion or digest-only matching
  invalid_input: stable non-success analysis outcome retains available diagnostics without fabricated measured classifications
  default_gate: every executable clause exercised and native execution passed; adverse or unavailable coverage cannot discharge obligation; no automated human sufficiency or exception decision
  fsl_native_result: the planned analyze_coverage entry accepts only the FSL strict reader's typed clause-run or command-error native-run-result/2 variant, or a located wire refusal; clause-run stage/category/truth, basis and optional witness remain FSL semantic facts, separate from CG generated-campaign execution, CampaignReport counts and LLVM observations (FR-004)
  fsl_result_refusals: missing or non-/2 format and malformed or mixed clause-run/command-error shape remain located FSL reader refusals; a valid command-error variant retains stage/code/optional cause/message/details and unavailable basis as non-success; no content sniffing, /1 fallback, message parsing or invented witness member
  fsl_result_gate: CG's campaign runner binds within the same live invocation using its original FSL wire bytes and FSL's strict-reader typed result, campaign execution record, generated source/map buffers, fresh private campaign profile output, and exact LLVM export/tool/version captured from the linked LLVM child handle's direct output stream; detached or foreign-run profiles, handles, streams or export bytes refuse as producer_run_mismatch even when source/map and tool/version match; the private non-cloneable non-serializable context borrows one invocation lifetime without a registry, serialized run key, second receipt or tracking record; malformed same-run associations refuse before measured classification and name the mismatch while retaining the FSL outcome; forwarded reports and copied inputs never inherit qualification, and a later process must run and bind afresh; caller-supplied encoded-input and decoded-working-byte limits refuse before over-limit allocation and name the exceeded limit; even a bound run does not promote FSL success, adverse result or command error to generated-campaign execution or coverage; the V2 requirement/revision source is resolved by FR-011 OQ-2 and does not authenticate the same-run producer chain
compatibility:
  generated_runtime_dependency: filament-contract-runtime, proptest, plus declared customer types only
  licensing: crate AGPL-3.0-or-later; emitted Rust carries the MIT OR Apache-2.0 SPDX identity required by NFR-002
  publication: disabled through the human v0.1 source-release decision
source_obligation_producer_slice:
  status: planned (IR-747 specification, IR-740 implementation); complete conformance gated on IR-759
  authority: borrowed owner types; IR-759 exact neutral correspondence type/placement pending upstream review, never a CG copied schema or invented API
  census_types: SourceCensusRequest, SourceObligationCensus, SourceCensusRefusal, MissingMapping (planned public CG types)
  population: separate complete selected obligation and criterion/module/function inventories, explicit distinct authored candidate tuples and symbol projection links, typed obligation/criterion/source-symbol and candidate-production mapping gaps
  missing_mapping_reasons: absent criterion/source correspondence or zero-mapping entity remains an inventory/gap record without a fabricated candidate; absent production correspondence or authored no-function retains an existing complete-key candidate with its production gap
  census_refusals: missing authoritative input, incomplete authoritative inventory, foreign selected inventory relation, dangling relation endpoint; retain offending input/relation, no complete census
  identity: owning criterion, semantic obligation, source identity at the selected source state and declared domain form each complete candidate key (IR FR-045/AD-008); shared obligation does not collapse distinct tuples; symbol projection links do not mint duplicate tuples; method, subject, profile, artifact, run and attempt belong only to producer facts
  capability_type: SourceCapabilityFact (candidate association, producer, stage, capability, actual disposition and typed reason; unsupported requires no artifact, attempt run or outcome)
  pre_execution_type: SourcePreExecutionRefusal (complete candidate/attempt association, producer, stage, original typed cause; absent executed run/outcome stays absent; a generated artifact may be retained without inventing a run)
  execution_type: SourceExecutionFact (complete candidate association, attempt identity, actual typed artifact identity, actual typed run identity, method, actual source/profile, proof subject, declared domain and effective bounds, assumptions, terminal state/reason, claim-bound load-bearing check, production reachability, production/shadow subject and separately executed refinement scope/samples/assumptions)
  execution_identity_states: actual producer-owned typed artifact/run identities or explicit typed missing-identity reasons, separately from attempt identity; wrong or mismatched identities preserved as received for IR joining, never inferred from a path/subject/transcript or repaired by CG
  observation_states: explicit observed value or typed missing reason; zero is a measured value only when supplied; unfamiliar producer state retains its received identity as unclassified
  result_records: preserve duplicates and actual wrong/missing/mismatched artifact/run/source/profile/subject/domain associations for IR evaluation; no inferred positive check/reachability/refinement and no inventory or candidate-tuple mutation
  ownership: CG exports facts; IR FR-045/AD-008 decide eligibility, evidence joins, credit and projections; this export has no qualified-proof flag or accounting totals
  consumer: borrow CG types in an adapter above CG and IR over the reviewed IR-owned neutral input port; IR root acquires no CG dependency and the cycle-free model acquires no FSL/CG/IR-root dependency
open_design_gates:
  source_obligation_correspondence: IR-759 must deliver the reviewed typed selected criterion-to-semantic-occurrence-to-production-symbol correspondence; exact type and port placement remain upstream-owned; IR-740 cannot claim complete implementation until it exists
  native_campaign_transport: the runtime exposes CampaignSnapshot and an optional snapshot-json decoder; this codegen package does not yet consume that feature, and structural decoding cannot authenticate native execution; no Display parsing, fake verdict replay, or private counter lookalike may substitute
  serialized_package_cli: the public IR derived-projection decoder now supplies BoundPackage; cli_generate remains unimplemented, and normal projection production remains the authoritative frontend/model lane rather than a codegen-owned authored sidecar
```

## Features

The interface's features in declaration order: every operation the contract above declares, one row each.

IR-598 / FR-015-AC-109 retired the finite-input checked-arithmetic auxiliary and
its request/result types. The collection auxiliary remains public until FR-015-AC-110;
the graph auxiliary and corpus API remain public until FR-015-AC-111.
FR-015-AC-123's direct-result obligation applies to each operation only while
it exists; retirement creates no replacement alias or wrapper.

| Feature | Kind |
|---|---|
| source_obligation_census | operation |
| generate_bound_oracles | operation |
| generate_bundle | operation |
| generate_tristate_harness | operation |
| generate_i64_strategy | operation |
| generate_enum_strategy | operation |
| generate_bound_strategy | operation |
| write_bundle_atomic | operation |
| analyze_coverage | operation |
| analyze_bound_coverage | operation |
| generate_boolean_oracle | operation |
| classify_clause | operation |
| parse_llvm_coverage | operation |
| classify_bounded_kani_profile | operation |
| prepare_bounded_collection_query | operation |
| prepare_finite_graph_reaches | operation |
| generate_bounded_kani_corpus_case | operation |
| generate_exact_scalar_oracles | operation |
| derive_exact_scalar_items | operation |
| negotiate_kani_obligations | operation |
| execute_kani_obligation | operation |
| execute_kani_concrete_playback | operation |
| execute_kani_obligations | operation |
| kani_launch_command | operation |
| run_launcher_with_timeout | operation |
| launch_evidence | operation |
| classify_kani_run | operation |
| run_terminal_value | operation |
| ir_outcome_terminal_value | operation |
| composite_parity_terminal_value | operation |
| verified_shadow_terminal_value | operation |
| generate_composite_equality_oracles | operation |
| negotiate_backend_provider | operation |
| generate_routed | operation |
| generate_exact_function_oracles | operation |
| decode_falsification | operation |
| replay_falsification | operation |
| bound_strategy::census::compute_census | operation |
| bound_strategy::census::render_edge_constants | operation |
| bound_strategy::census::render_boundary_constants | operation |
| bound_strategy::population::side_values | operation |
| bound_strategy::population::render_population | operation |
| cli_generate | operation |

## Open items

- Production negotiation, routed generation, oracle and Kani consumers are
  planned to take the one admitted FR-330 `ContractPackage` under
  [FR-039](./FR-039-contract-package-consumption.md). The operation entries
  above describe current public signatures where they still take
  `CheckedPackageV2` or `BoundPackage`; those signatures do not define a
  second production semantic authority after this transition. Contract IR's
  strict reader owns wire admission and selected dependency validation.

- `source_obligation_census` and its separate producer-fact vocabulary are Planned
  under [FR-036](../../evidence/functional/FR-036-source-obligation-census.md).
  [AD-005](../../assurance/AD-005-source-obligation-producer.md) records current
  authoritative inputs and IR-759's missing neutral correspondence. Complete
  producer/consumer conformance is Gated on that upstream contract; no direct
  IR-to-CG dependency or replacement upstream schema is declared.

- `generate_bundle`, `analyze_coverage` and `cli_generate` are declared `status: planned`. Criteria
  for their semantics belong with the requirement that implements them, once one exists.
- The remaining prose fields this contract's slices carry — admission order, refusal vocabulary,
  domain and campaign rules, and so on — are the executable half of the FR that owns each slice
  (FR-008 through FR-013 for `bound_strategy_slice`, FR-017 for
  `kani_obligation_execution_slice`, and so on) and are backed there rather than restated here.
