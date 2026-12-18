//! FR-029 and FR-030: the total maps from a Kani run outcome (FR-029) and from a Contract IR
//! outcome (FR-030), each paired with its replay settlement, to FSL's terminal value.
//!
//! The replay failures are built from the public types of this crate and of `fsl-replay`; a
//! repeated dependency identity is the refusal `ReplayPackage::new` returns for a real lock.
//! The IR outcomes are built with IR's own constructors and the `Std001Code` that `fsl-replay`
//! re-exports, so the `Declined` code arm is built through `fsl-replay` alone.

use filament_contract_codegen::{
    DecodeFailure, DependencyLock, DependencyLockError, DocumentError, EvidenceFailureCause,
    FrameReplayError, KaniExecutionEvidence, KaniFailureCause, KaniInconclusiveReason,
    KaniRunOutcome, KaniSolver, KaniTerminalValue, LockedSource, MemoryObservation, ModelError,
    ObligationIdentityError, OperationDeclaration, PreStateFault, ProofCeilings, ReplayInputs,
    ReplayPackage, ReplayPackageError, ReplaySettlement, ReplayVerdict, ScopeMember,
    SelectedTargetMember, SpineReplayError, StateClauseReplay, StateClauseReplayError,
    StateFrameRefusal, TerminalPairError, ir_outcome_terminal_value, kani_run_terminal_value,
    run_terminal_value,
};
use filament_contract_ir::kani::{KaniCancellationSource, KaniOutcome, KaniOutcomeKind};
use filament_exact::CancelCause;
use filament_semantic_value::catalog::{Category, InternalFault};
use fsl_replay::{
    AdmissionFailure, CallSiteRefusal, Certification, ClauseName, Code, DeclineCode,
    DependencyInput, DependencyInputRefusal, DisagreementCause, FieldName, FrameCounterexample,
    Identifier, ImportedFunctionName, IncompleteCause, InconclusiveCause, LibraryName,
    MalformedTranscript, OperationName, ProofBasis, ProofRefusalCause, QualifiedName, ReplayLimits,
    ReplayRefusal, ReplayResultVerdict as Verdict, ReplayTargetMembers, ScalarLimits,
    SourceIdentity, StateClauseCounterexample, Std001Code, SuppliedLibrary, TerminalValue,
    UnavailabilityCause, Witness, WitnessEnvelope, WitnessFailure, WitnessPacket, std001_code,
};
use ix_trace_rs::trace;

use crate::kani_obligations_state_frame::{emitted_fixture, native_twin::Twin};

/// Explicitly synthetic evidence for mapping tables, independent of launcher fixtures.
pub(crate) fn synthetic_evidence(
    outcome: KaniRunOutcome,
    success_checks: u32,
) -> KaniExecutionEvidence {
    KaniExecutionEvidence {
        ceilings: ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(1_073_741_824).unwrap(),
            wall_clock: std::time::Duration::from_secs(30),
        },
        memory: MemoryObservation::default(),
        symbolic_arguments: Vec::new(),
        value_clause: None,
        kind: None,
        harness_path: "synthetic::mapping".into(),
        launcher_path: "synthetic".into(),
        arguments: Vec::new(),
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        solver: KaniSolver::Cadical,
        tool_versions: filament_contract_codegen::KaniToolVersions::Unreported {
            reason: filament_contract_codegen::KaniToolVersionsAbsence::ProbeFailed,
        },
        exit_code: None,
        outcome,
        undefined_evaluation: None,
        success_checks,
        checks: Vec::new(),
        batch: None,
        diagnostics: None,
        failure_cause: None,
        proof_phase: None,
        shadow_size: None,
    }
}

/// The inconclusive reasons that use the ordinary FSL terminal map.
const REASONS: [KaniInconclusiveReason; 8] = [
    KaniInconclusiveReason::FailedWithoutCounterexample,
    KaniInconclusiveReason::NoVerdict,
    KaniInconclusiveReason::MissingCoverSummary,
    KaniInconclusiveReason::VacuousProof,
    KaniInconclusiveReason::UnwindBoundExhausted,
    KaniInconclusiveReason::MemoryExhausted,
    KaniInconclusiveReason::TimedOut,
    KaniInconclusiveReason::WitnessDisagreed,
];

fn stopped_premise() -> KaniRunOutcome {
    use filament_contract_codegen::kani::{
        classify::{KaniPremiseStopEvidence, KaniPremiseStopPlayback},
        identity::{
            KaniAssumption, KaniAssumptionList, KaniPremiseStopCause,
            KaniPremiseStopMarker, KaniPremiseStopPayloadKind,
        },
    };
    let locus = emitted_fixture(&Twin::new(), "BalanceNeverDrops").clause;
    let marker = KaniPremiseStopMarker {
        line: 17,
        cause: KaniPremiseStopCause::MeterOrStorage,
        payload_kind: KaniPremiseStopPayloadKind::Incomplete,
        assertion_message: "kani-inconclusive-stop:meter_or_storage:incomplete".to_owned(),
        locus: Some(locus),
        harness_path: Some("synthetic::mapping".to_owned()),
        generation_facts: Some(KaniAssumptionList::Entries(vec![
            KaniAssumption::EffectiveRange {
                operation_identity: "synthetic.operation".to_owned(),
                parameter_ordinal: Some(0),
                declaring_node_id: None,
                member_path: Vec::new(),
                lower: 0,
                upper: 5,
            },
        ])),
        draw_count: Some(1),
    };
    KaniRunOutcome::Inconclusive {
        reason: KaniInconclusiveReason::PremiseStopped {
            evidence: KaniPremiseStopEvidence {
                marker,
                playback: KaniPremiseStopPlayback::Decoded(vec![
                    filament_contract_codegen::kani::classify::KaniPremiseStopInput {
                        ordinal: 0,
                        value: filament_contract_codegen::kani::output::playback::RenderedValue {
                            boolean: None,
                            integer: Some(1),
                        },
                        bytes: vec![1, 0, 0, 0, 0, 0, 0, 0],
                    },
                ]),
            },
        },
    }
}

pub(crate) fn falsified() -> KaniRunOutcome {
    KaniRunOutcome::Falsified {
        counterexample: "#[test] fn kani_concrete_playback() {}".to_owned(),
    }
}

fn inconclusive(reason: KaniInconclusiveReason) -> KaniRunOutcome {
    KaniRunOutcome::Inconclusive { reason }
}

/// The outcomes that take no settlement, one per reason and one per other kind.
fn settlement_free_outcomes() -> Vec<KaniRunOutcome> {
    let mut outcomes = vec![
        KaniRunOutcome::Verified,
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1,
        },
    ];
    outcomes.extend(REASONS.map(inconclusive));
    outcomes
}

/// Both direct run-map cancellation sources preserve their exact cause and refuse replay pairs.
#[trace("FR-029-AC-15", "FR-029-AC-29", "FR-040-AC-7")]
#[test]
fn direct_cancelled_run_maps_exact_source_and_rejects_settlement() {
    for (source, exact) in [
        (KaniCancellationSource::Requested, CancelCause::Requested),
        (KaniCancellationSource::Deadline, CancelCause::Deadline),
    ] {
        let outcome = KaniRunOutcome::Cancelled { source };
        assert!(matches!(
            run_terminal_value(&synthetic_evidence(outcome.clone(), 0), None),
            Ok(TerminalValue::Incomplete(IncompleteCause::Cancelled {
                source: actual_source
            })) if actual_source == exact
        ));
        assert!(matches!(
            run_terminal_value(
                &synthetic_evidence(outcome.clone(), 0),
                Some(ReplaySettlement::Reproduced)
            ),
            Err(TerminalPairError::UnexpectedSettlement)
        ));
    }
}

#[test]
fn premise_stop_keeps_its_codegen_terminal_case_outside_ordinary_rows() {
    let outcome = stopped_premise();
    assert!(ordinary_row(&outcome, 0).is_none());
    let evidence = synthetic_evidence(outcome, 0);
    assert!(matches!(
        kani_run_terminal_value(&evidence, None),
        Ok(KaniTerminalValue::PremiseStopped { evidence: stop, .. })
            if stop.marker.locus.is_some()
                && matches!(stop.marker.generation_facts,
                    Some(filament_contract_codegen::kani::identity::KaniAssumptionList::Entries(ref entries))
                        if entries.len() == 1)
                && matches!(stop.playback,
                    filament_contract_codegen::kani::classify::KaniPremiseStopPlayback::Decoded(ref inputs)
                        if inputs.len() == 1
                            && inputs[0].value.integer == Some(1)
                            && inputs[0].bytes == [1, 0, 0, 0, 0, 0, 0, 0])
    ));
    assert!(matches!(
        run_terminal_value(&evidence, None),
        Err(TerminalPairError::PremiseStopRequiresTypedTerminal)
    ));
}

fn map_run_with_checks(
    outcome: &KaniRunOutcome,
    success_checks: u32,
    settlement: Option<ReplaySettlement<'_>>,
) -> TerminalValue {
    run_terminal_value(
        &synthetic_evidence(outcome.clone(), success_checks),
        settlement,
    )
    .expect("a well-paired outcome maps")
}

fn map_run(outcome: &KaniRunOutcome, settlement: Option<ReplaySettlement<'_>>) -> TerminalValue {
    map_run_with_checks(outcome, 3, settlement)
}

fn map_settled<'a>(settlement: impl Into<ReplaySettlement<'a>>) -> TerminalValue {
    map_run(&falsified(), Some(settlement.into()))
}

fn library(identity: &str, owner: &str) -> SuppliedLibrary {
    SuppliedLibrary {
        identity: identity.to_owned(),
        source: SourceIdentity::new("agent-ix", owner),
        path: owner.to_owned(),
        bytes: b"a dependency source".to_vec(),
    }
}

/// FSL's own refusal of a dependency input with a repeated identity.
fn duplicate_identity() -> DependencyInputRefusal {
    DependencyInput::new([library("test/units", "one"), library("test/units", "two")])
        .map(|_| ())
        .expect_err("a repeated identity is refused")
}

/// FSL's own refusal of a library under the empty identity.
fn empty_identity() -> DependencyInputRefusal {
    DependencyInput::new([library("", "one")])
        .map(|_| ())
        .expect_err("an empty identity is refused")
}

fn identifier(name: &str) -> Identifier {
    Identifier::new(name).expect("an identifier")
}

/// FSL's own refusal of two libraries sharing one source owner.
fn shared_owner() -> DependencyInputRefusal {
    DependencyInput::new([library("test/a", "one"), library("test/b", "one")])
        .map(|_| ())
        .expect_err("a shared owner is refused")
}

fn malformed() -> MalformedTranscript {
    Witness::parse("not a transcript".to_owned()).expect_err("the transcript is malformed")
}

fn non_fault_refusal() -> ReplayRefusal {
    ReplayRefusal::SourceCount(2)
}

/// `verified` with three SUCCESS checks is an uncertified `Proved` with three checks. A
/// `falsified` run with a reproduced replay is `Refuted`.
#[trace("FR-029-AC-1", "TC-040")]
#[test]
fn tc_040_verified_proves_its_checks_and_a_reproduced_falsification_refutes() {
    assert!(matches!(
        map_run(&KaniRunOutcome::Verified, None),
        TerminalValue::Proved {
            basis: ProofBasis::Checks { success_checks: 3 },
            certification: Certification::Uncertified,
        }
    ));
    assert!(matches!(
        map_run(&falsified(), Some(ReplaySettlement::Reproduced)),
        TerminalValue::Refuted
    ));
}

/// Zero-check verified, vacuous-proof and `cover-unsatisfied` outcomes map directly to
/// `Inconclusive(KaniVacuousProof)`, with no proof fields in the record.
#[trace("FR-029-AC-2", "TC-040")]
#[test]
fn tc_040_zero_check_verified_vacuous_and_unsatisfied_cover_are_inconclusive() {
    let zero_check = map_run_with_checks(&KaniRunOutcome::Verified, 0, None);
    assert!(matches!(
        zero_check,
        TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
    ));
    assert_eq!(zero_check.category(), Category::Inconclusive);
    for outcome in [
        inconclusive(KaniInconclusiveReason::VacuousProof),
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 2,
        },
    ] {
        let value = map_run(&outcome, None);
        assert!(matches!(
            value,
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
        ));
        assert_eq!(value.category(), Category::Inconclusive);
        assert!(matches!(
            value,
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
        ));
    }
}

/// Time, memory and unwind ceilings map to their corresponding incomplete resource causes.
#[trace("TC-040", "FR-029-AC-3")]
#[test]
fn tc_040_time_memory_and_unwind_limits_are_incomplete() {
    assert!(matches!(
        map_run(&inconclusive(KaniInconclusiveReason::TimedOut), None),
        TerminalValue::Incomplete(IncompleteCause::TimedOut)
    ));
    assert!(matches!(
        map_run(
            &inconclusive(KaniInconclusiveReason::UnwindBoundExhausted),
            None
        ),
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    ));
    assert!(matches!(
        map_run(&inconclusive(KaniInconclusiveReason::MemoryExhausted), None),
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    ));
}

/// The no-verdict reason maps to `Failed`.
#[trace("FR-029-AC-4", "TC-040")]
#[test]
fn tc_040_a_run_with_no_verdict_is_failed() {
    assert!(matches!(
        map_run(&inconclusive(KaniInconclusiveReason::NoVerdict), None),
        TerminalValue::Failed
    ));
}

/// The failure-without-counterexample and missing-cover-summary reasons each map to `Failed`.
#[trace("FR-029-AC-5", "TC-040")]
#[test]
fn tc_040_a_missing_counterexample_or_cover_summary_is_failed() {
    for reason in [
        KaniInconclusiveReason::FailedWithoutCounterexample,
        KaniInconclusiveReason::MissingCoverSummary,
    ] {
        assert!(matches!(
            map_run(&inconclusive(reason), None),
            TerminalValue::Failed
        ));
    }
}

/// No outcome, with any reason and any settlement, maps to `Tested`.
#[trace("FR-029-AC-6", "TC-040")]
#[test]
fn tc_040_no_outcome_maps_to_tested() {
    let mut values: Vec<TerminalValue> = settlement_free_outcomes()
        .iter()
        .map(|outcome| map_run(outcome, None))
        .collect();
    with_settlements(|settlement| values.push(map_settled(settlement)));
    assert!(values.len() > REASONS.len());
    assert!(
        values
            .iter()
            .all(|value| !matches!(value, TerminalValue::Tested)),
        "{values:?}"
    );
}

/// A pair outside the domain is a typed refusal, not a value: a falsified run needs its settlement
/// and no other outcome has one.
#[trace("FR-029-AC-15", "TC-040")]
#[test]
fn tc_040_a_settlement_accompanies_a_falsified_outcome_only() {
    assert!(matches!(
        run_terminal_value(&synthetic_evidence(falsified(), 0), None),
        Err(TerminalPairError::MissingSettlement)
    ));
    for outcome in settlement_free_outcomes() {
        assert!(
            matches!(
                run_terminal_value(
                    &synthetic_evidence(outcome.clone(), 3),
                    Some(ReplaySettlement::Reproduced)
                ),
                Err(TerminalPairError::UnexpectedSettlement)
            ),
            "{outcome:?}"
        );
    }
}

/// A replay disagreement of each cause maps to `Inconclusive(ReplayParity)` carrying that cause.
#[trace("FR-029-AC-8", "TC-040")]
#[test]
fn tc_040_a_replay_disagreement_carries_its_cause() {
    let (violation, success) = (
        Verdict::from_category(Category::Violation),
        Verdict::from_category(Category::Success),
    );
    let verdict = ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Verdict {
        settlement: fsl_replay::WitnessSettlement::Inconclusive,
        category: Category::Violation,
        disagreement: Some(DisagreementCause::Verdicts {
            proved: violation,
            replayed: success,
        }),
    });
    assert!(matches!(
        map_run(&falsified(), Some(verdict.into())),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(
            DisagreementCause::Verdicts { proved, replayed }
        )) if proved == violation && replayed == success
    ));

    let verdict = ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Verdict {
        settlement: fsl_replay::WitnessSettlement::Inconclusive,
        category: Category::Violation,
        disagreement: Some(DisagreementCause::NoValue {
            proved: violation,
            replayed: violation,
        }),
    });
    assert!(matches!(
        map_run(&falsified(), Some(verdict.into())),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(
            DisagreementCause::NoValue { proved, replayed }
        )) if proved == violation && replayed == violation
    ));

    let verdict = ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Verdict {
        settlement: fsl_replay::WitnessSettlement::Inconclusive,
        category: Category::Violation,
        disagreement: Some(DisagreementCause::Witness {
            proved: violation,
            replayed: violation,
            given: None,
            derived: None,
            failure: WitnessFailure::Mismatch,
        }),
    });
    assert!(matches!(
        map_run(&falsified(), Some(verdict.into())),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(
            DisagreementCause::Witness {
                proved,
                replayed,
                given: None,
                derived: None,
                failure: WitnessFailure::Mismatch,
            }
        )) if proved == violation && replayed == violation
    ));
}

/// A non-fault `ReplayRefusal` maps to `Inconclusive(ReplayRefused)` carrying its own code, bare
/// and as the cause of a spine replay failure.
#[trace("FR-029-AC-9", "TC-040")]
#[test]
fn tc_040_a_replay_refusal_carries_its_code() {
    let refusal = non_fault_refusal();
    assert!(matches!(
        map_run(&falsified(), Some(ReplaySettlement::Refused(&refusal))),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == refusal.code()
    ));
    let spine = SpineReplayError::Refused(Box::new(non_fault_refusal()));
    assert!(matches!(
        map_settled(&spine),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == refusal.code()
    ));
    let frame = FrameReplayError::Refused {
        refusal: Box::new(non_fault_refusal()),
        unranged: Vec::new(),
    };
    assert!(matches!(
        map_settled(&frame),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == refusal.code()
    ));

    let fault = ReplayRefusal::Fault(InternalFault::new("replay", "broken"));
    assert!(matches!(
        map_run(&falsified(), Some(ReplaySettlement::Refused(&fault))),
        TerminalValue::Failed
    ));
    let admission_fault = ReplayRefusal::Admission(AdmissionFailure::Fault(InternalFault::new(
        "admission",
        "broken",
    )));
    assert!(matches!(
        map_run(
            &falsified(),
            Some(ReplaySettlement::Refused(&admission_fault)),
        ),
        TerminalValue::Failed
    ));
}

/// Every failure this repository raises that carries no FSL catalog code maps to `Failed`, so no
/// `ReplayRefused` value carries a code no FSL refusal value supplied.
#[trace("FR-029-AC-11", "TC-040")]
#[test]
fn tc_040_each_failure_this_repository_raises_is_failed() {
    for_each_cg_failure(|settlement| {
        assert!(matches!(
            map_run(&falsified(), Some(settlement)),
            TerminalValue::Failed
        ));
    });
}

/// Hands `check` the settlement of each failure this repository raises that carries no FSL
/// catalog code.
fn for_each_cg_failure(check: impl Fn(ReplaySettlement<'_>)) {
    let spine = [
        SpineReplayError::UnboundArgument {
            argument: "x".to_owned(),
        },
        SpineReplayError::UnsupportedWitnessValue {
            argument: "x".to_owned(),
        },
        SpineReplayError::FieldDelimiter,
        SpineReplayError::Transcript(malformed()),
        SpineReplayError::WrongArm,
        SpineReplayError::Identity(ObligationIdentityError::UnboundArgument {
            argument: "x".to_owned(),
        }),
    ];
    for error in &spine {
        check(error.into());
    }

    let empty_name = QualifiedName::new(Vec::new()).expect_err("an empty qualified name");
    let envelope = WitnessEnvelope::reconstruct(
        WitnessPacket::<FrameCounterexample> {
            obligation_identity: None,
            occurrence_key: None,
            clause_node: None,
            replay_target: ReplayTargetMembers::default(),
            profile_selections: None,
            run_limits: None,
            declared_domains: None,
            backend: None,
            trace_position: None,
            source: None,
            family_payload: None,
        },
        ReplayLimits::default(),
    )
    .map(|_| ())
    .expect_err("an envelope with no members is refused");
    let frame = [
        FrameReplayError::SelectedTarget(SelectedTargetMember::Package),
        FrameReplayError::Transcript(malformed()),
        FrameReplayError::Envelope(envelope),
        FrameReplayError::Name(empty_name),
        FrameReplayError::NotAFrame,
        FrameReplayError::FieldSetMismatch {
            state_fields: vec!["a".to_owned()],
            granted: Vec::new(),
            checked: Vec::new(),
        },
        FrameReplayError::Decode(DecodeFailure {
            code: "kani_witness_arity_mismatch".to_owned(),
            source_id: String::new(),
            context: String::new(),
        }),
        FrameReplayError::OutOfDomain {
            field: "a".to_owned(),
            value: 1,
        },
        FrameReplayError::PreState(PreStateFault::InvocationUnreadable),
        FrameReplayError::ScopeMismatch {
            member: ScopeMember::Frame,
            harness: "h".to_owned(),
            named: "n".to_owned(),
        },
        FrameReplayError::Identity(ObligationIdentityError::UnboundArgument {
            argument: "a".to_owned(),
        }),
    ];
    for error in &frame {
        check(error.into());
    }

    let invalid_function = ReplayPackageError::InvalidFunction {
        function: "1x".to_owned(),
    };
    check((&invalid_function).into());

    // A playback outside the harness proof bound, and a playback that does not type against the
    // persisted bindings.
    let domain = EvidenceFailureCause::Domain {
        argument: "x".to_owned(),
    };
    let decode = EvidenceFailureCause::Decode(DecodeFailure {
        code: "cg_witness_harness_identity_mismatch".to_owned(),
        source_id: String::new(),
        context: String::new(),
    });
    for cause in [domain, decode, reproduced_without_violation()] {
        let verdict = ReplayVerdict::EvidenceFailure(cause);
        check(verdict.into());
    }
}

/// A replay reproduced in a category other than `violation`: no FSL result states it, and only
/// this crate's public `EvidenceFailureCause::Verdict` can.
fn reproduced_without_violation() -> EvidenceFailureCause {
    EvidenceFailureCause::Verdict {
        settlement: fsl_replay::WitnessSettlement::ReproducedWithEvaluatedWitness,
        category: Category::Success,
        disagreement: None,
    }
}

/// Hands `check` the settlement of each fault wrapper the run-outcome map's fault criterion names,
/// built from FSL's constructible `InternalFault`, and returns how many it handed over: the
/// call-site fault's own reading (`ReplaySettlement::Fault`), `ReplayRefusal::Fault` and
/// `ReplayRefusal::Admission(AdmissionFailure::Fault)` bare and as the cause of each replay
/// error that wraps a `ReplayRefusal`, and `CallSiteRefusal::Fault` bare and wrapped in
/// `ReplayPackageError`, `FrameReplayError` and `StateClauseReplayError`.
fn for_each_fault(check: impl Fn(ReplaySettlement<'_>)) -> usize {
    let fault = || InternalFault::new("replay", "broken");
    // `ReplayRefusal` is not `Clone`, so each wrapper gets a fresh one.
    let replay_faults: [fn() -> ReplayRefusal; 2] = [
        || ReplayRefusal::Fault(InternalFault::new("replay", "broken")),
        || {
            ReplayRefusal::Admission(AdmissionFailure::Fault(InternalFault::new(
                "admission",
                "broken",
            )))
        },
    ];
    let call_site = || CallSiteRefusal::Fault(fault());
    let mut exercised = 0;
    let mut check = |settlement: ReplaySettlement<'_>| {
        exercised += 1;
        check(settlement);
    };

    check(ReplaySettlement::Fault);
    for refusal in replay_faults {
        check(ReplaySettlement::Refused(&refusal()));
        check((&SpineReplayError::Refused(Box::new(refusal()))).into());
        check(
            (&FrameReplayError::Refused {
                refusal: Box::new(refusal()),
                unranged: Vec::new(),
            })
                .into(),
        );
        check((&StateClauseReplayError::Refused(Box::new(refusal()))).into());
    }
    let bare = call_site();
    check((&bare).into());
    check((&ReplayPackageError::CallSite(Box::new(call_site()))).into());
    check((&FrameReplayError::CallSite(Box::new(call_site()))).into());
    check((&StateClauseReplayError::CallSite(Box::new(call_site()))).into());
    exercised
}

/// The fault reading is `Failed` for every fault wrapper the criterion names, walked through the
/// whole error, and a fault is neither `Refuted` nor a refusal carrying a code.
#[trace("FR-029-AC-10", "TC-040")]
#[test]
fn tc_040_a_fault_in_any_replay_wrapper_is_failed() {
    let exercised = for_each_fault(|settlement| {
        assert!(matches!(map_settled(settlement), TerminalValue::Failed));
    });
    assert_eq!(exercised, 1 + 2 * 4 + 4, "every named wrapper is exercised");
}

/// Across every replay settlement other than reproduced, a falsified run is not `Refuted`, and a
/// reproduced replay in a category other than `violation` is not read as a reproduction either.
#[trace("FR-029-AC-12", "TC-040")]
#[test]
fn tc_040_only_a_reproduced_replay_refutes() {
    let mut exercised = 0;
    with_settlements(|settlement| {
        exercised += 1;
        assert!(!matches!(map_settled(settlement), TerminalValue::Refuted));
    });
    assert_eq!(exercised, 5, "every reading but reproduced is exercised");
    let reproduced_without_violation =
        ReplayVerdict::EvidenceFailure(reproduced_without_violation());
    assert!(!matches!(
        map_settled(reproduced_without_violation),
        TerminalValue::Refuted
    ));
    assert!(matches!(
        map_settled(ReplayVerdict::Reproduced),
        TerminalValue::Refuted
    ));
}

/// Hands `check` one settlement of each reading other than reproduced.
fn with_settlements(mut check: impl FnMut(ReplaySettlement<'_>)) {
    let refusal = non_fault_refusal();
    check(ReplaySettlement::Disagreement(DisagreementCause::NoValue {
        proved: Verdict::from_category(Category::Violation),
        replayed: Verdict::from_category(Category::Success),
    }));
    check(ReplaySettlement::Refused(&refusal));
    check(ReplaySettlement::SetupRefused(Code::InvalidPackage));
    check(ReplaySettlement::Fault);
    check(ReplaySettlement::CgDefect);
}

/// A non-fault `CallSiteRefusal` and a `DependencyLockError::Input`, each bare and wrapped in
/// `ReplayPackageError` and `FrameReplayError`, map to `Inconclusive(ReplayRefused)` carrying the
/// code FSL's refusal supplies, and never to `Declined`.
#[trace("FR-029-AC-13", "TC-040")]
#[test]
fn tc_040_a_setup_refusal_after_a_refutation_is_replay_refused_never_declined() {
    for_each_setup_refusal(|code, settlement| {
        assert!(matches!(
            map_run(&falsified(), Some(settlement)),
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
                if actual_code == code
        ));
    });
}

/// Imported function selection failures preserve FSL's distinct refusal codes; an internal
/// call-site fault still fails the run instead of becoming a replay refusal.
#[trace("FR-029-AC-10", "FR-029-AC-13", "TC-040")]
#[test]
fn imported_function_setup_refusals_keep_their_codes() {
    let package = LibraryName::new("terminal-map").expect("fixture package name");
    let selection = ImportedFunctionName {
        library: LibraryName::new("functions").expect("fixture library name"),
        function: identifier("f"),
    };
    for (refusal, expected) in [
        (
            CallSiteRefusal::UnknownImport {
                selection: selection.clone(),
                package: package.clone(),
            },
            Code::MissingImport,
        ),
        (
            CallSiteRefusal::UnknownImportedFunction {
                selection: selection.clone(),
                package: package.clone(),
            },
            Code::MissingDeclaration,
        ),
        (
            CallSiteRefusal::NotImportable { selection, package },
            Code::IllTyped,
        ),
    ] {
        assert!(
            matches!(
                map_run(&falsified(), Some((&refusal).into())),
                TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
                    if actual_code == expected
            ),
            "{refusal}"
        );
    }
    let fault = CallSiteRefusal::Fault(InternalFault::new("call_site", "broken"));
    assert!(matches!(
        map_run(&falsified(), Some((&fault).into())),
        TerminalValue::Failed
    ));
}

/// Hands `check` the code FSL's refusal supplies and the settlement of each non-fault
/// `CallSiteRefusal` and `DependencyLockError::Input`, bare and wrapped.
fn for_each_setup_refusal(check: impl Fn(Code, ReplaySettlement<'_>)) {
    let call_sites = || {
        let package = LibraryName::new("terminal-map").expect("fixture package name");
        [
            CallSiteRefusal::Compile {
                cause: None,
                selection: None,
                code: Code::InvalidIdentifier,
                message: "does not compile".to_owned(),
                region: None,
            },
            CallSiteRefusal::ModelIntake {
                cause: None,
                selection: None,
                alias: "m".to_owned(),
                code: Code::InvalidPackage,
                message: "no package".to_owned(),
            },
            CallSiteRefusal::DependencyInput(shared_owner()),
            CallSiteRefusal::Import {
                cause: None,
                selection: None,
                code: Code::StaleDependency,
                message: "unresolved".to_owned(),
            },
            CallSiteRefusal::Dependency {
                cause: None,
                selection: None,
                path: Vec::new(),
                code: Code::InvalidIdentifier,
                message: "library".to_owned(),
            },
            CallSiteRefusal::UnknownFunction {
                selection: QualifiedName::new(vec![identifier("f")]).expect("a name"),
                package: package.clone(),
            },
            CallSiteRefusal::UnknownOperation {
                selection: OperationName {
                    model: identifier("m"),
                    object: identifier("o"),
                    operation: identifier("op"),
                },
                package: package.clone(),
            },
            CallSiteRefusal::UnknownClause {
                selection: ClauseName(identifier("c")),
                package: package.clone(),
            },
            CallSiteRefusal::UnknownField {
                selection: FieldName {
                    model: identifier("m"),
                    object: identifier("o"),
                    field: identifier("f"),
                },
                package: package.clone(),
            },
            CallSiteRefusal::UnknownPopulation {
                selection: fsl_foundation::ident::PopulationRef {
                    model: identifier("m"),
                    population: identifier("p"),
                },
                package: package.clone(),
            },
        ]
    };
    for refusal in call_sites() {
        let code = refusal.code();
        check(code, (&refusal).into());
        let package = ReplayPackageError::CallSite(Box::new(refusal));
        check(code, (&package).into());
    }
    for refusal in call_sites() {
        let code = refusal.code();
        let frame = FrameReplayError::CallSite(Box::new(refusal));
        check(code, (&frame).into());
    }

    // The empty identity is the refusal whose code is not `invalid_package`, so a conversion that
    // ignores the refusal's own code cannot pass.
    let empty = empty_identity();
    assert_eq!(empty.code(), Code::InvalidIdentifier);
    for refusal in [duplicate_identity(), shared_owner(), empty] {
        let code = refusal.code();
        let lock = DependencyLockError::Input(refusal.clone());
        check(code, (&lock).into());
        let package = ReplayPackageError::Dependencies(DependencyLockError::Input(refusal.clone()));
        check(code, (&package).into());
        let frame = FrameReplayError::Dependencies(DependencyLockError::Input(refusal));
        check(code, (&frame).into());
    }
}

/// A lock whose only defect is one library identity selected twice is refused by
/// `ReplayPackage::new` with FSL's `DuplicateIdentity`, and a falsified run with that refusal is
/// `Inconclusive(ReplayRefused)` carrying `invalid_package`.
#[trace("FR-029-AC-14", "TC-040")]
#[test]
fn tc_040_a_repeated_dependency_identity_is_replay_refused_with_invalid_package() {
    let refusal = repeated_identity_refusal();
    assert!(
        matches!(
            map_settled(&refusal),
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(Code::InvalidPackage))
        ),
        "{refusal}"
    );
}

/// The refusal `ReplayPackage::new` returns for a lock whose only defect is a repeated identity,
/// checked to be FSL's `DuplicateIdentity`.
fn repeated_identity_refusal() -> ReplayPackageError {
    let unlimited = ScalarLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
        work_units: u64::MAX,
        result_units: u64::MAX,
        projection_bytes: u64::MAX,
    };
    let locked = |identity: &str| LockedSource {
        authority: "agent-ix".to_owned(),
        identity: identity.to_owned(),
        bytes: b"a source".to_vec(),
    };
    let dependency = |source: &str| DependencyLock {
        refinement_internals: None,
        identity: "test/units".to_owned(),
        source: locked(source),
    };
    let inputs = ReplayInputs {
        clocks: Default::default(),
        decode_limits: crate::unbounded_decode_limits(),
        package_name: "terminal-map".to_owned(),
        invocation: crate::test_invocation_ref(),
        function_observation: Some(crate::function_source_observation(
            &crate::test_invocation_ref(),
            filament_semantic_value::value_path::ObservationIdentity {
                authority: "agent-ix".to_owned(),
                identity: "test:pre-snapshot".to_owned(),
            },
        )),
        source: locked("unit"),
        dependencies: vec![dependency("lib-one"), dependency("lib-two")],
        accounting_limits: unlimited,
        stage_limits: Default::default(),
        supplied_limits: None,
        declared_domains: Vec::new(),
        replay_limits: ReplayLimits::default(),
    };
    let refusal = ReplayPackage::new(inputs, "f").expect_err("the repeated identity is refused");
    let ReplayPackageError::Dependencies(DependencyLockError::Input(input)) = &refusal else {
        panic!("expected a refusal from FSL's dependency input, got {refusal}");
    };
    assert!(
        matches!(input, DependencyInputRefusal::DuplicateIdentity { .. }),
        "{input}"
    );
    refusal
}

/// The state-clause replay path settles as the other replay paths do (FR-029-AC-16): a
/// reproduced result is `Refuted` and an inconclusive one `Inconclusive(ReplayParity)` carrying
/// its cause, a refusal or a call-site or dependency refusal is read by its own code, and each
/// failure this repository raises that carries no FSL code is `Failed`.
#[trace("FR-029-AC-16", "TC-040")]
#[test]
fn tc_040_the_state_clause_replay_reads_as_fr029_ac16() {
    let twin = Twin::new();
    let fixture = emitted_fixture(&twin, "BalanceNeverDrops");
    let run = |pre, post| {
        StateClauseReplay::new(twin.state_clause_inputs(
            &fixture.package,
            &fixture.clause,
            "BalanceNeverDrops",
            pre,
            post,
        ))
        .expect("the replay is built")
        .replay()
        .expect("the replay settles")
    };
    // Both directions of the result: a debiting run reproduces, a crediting run is a disagreement
    // carrying FSL's own cause.
    assert!(matches!(
        map_settled(&run((5, 0), (4, 0))),
        TerminalValue::Refuted
    ));
    let cause = DisagreementCause::Verdicts {
        proved: Verdict::from_category(Category::Violation),
        replayed: Verdict::from_category(Category::Success),
    };
    assert!(matches!(
        map_settled(&run((5, 0), (6, 0))),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(
            DisagreementCause::Verdicts { proved, replayed }
        )) if Some(proved) == cause.proved() && Some(replayed) == cause.replayed()
    ));

    // The failures this repository raises, none of which carries a FSL code.
    let empty_packet = || WitnessPacket::<StateClauseCounterexample> {
        obligation_identity: None,
        occurrence_key: None,
        clause_node: None,
        replay_target: ReplayTargetMembers::default(),
        profile_selections: None,
        run_limits: None,
        declared_domains: None,
        backend: None,
        trace_position: None,
        source: None,
        family_payload: None,
    };
    let envelope = WitnessEnvelope::reconstruct(empty_packet(), ReplayLimits::default())
        .map(|_| ())
        .expect_err("an envelope with no members is refused");
    let defects = [
        StateClauseReplayError::Name(
            QualifiedName::new(Vec::new()).expect_err("an empty qualified name"),
        ),
        StateClauseReplayError::Transcript(malformed()),
        StateClauseReplayError::Envelope(envelope),
        StateClauseReplayError::Document(DocumentError::Model(ModelError::Unreadable)),
        StateClauseReplayError::Document(DocumentError::Clause {
            refusal: StateFrameRefusal::UnwindOutOfRange { unwind: 0 },
        }),
        StateClauseReplayError::MissingField {
            field: "balance".to_owned(),
        },
        StateClauseReplayError::UndeclaredField {
            field: "ghost".to_owned(),
        },
        StateClauseReplayError::DuplicateField {
            field: "balance".to_owned(),
        },
        StateClauseReplayError::OutOfDomain {
            field: "balance".to_owned(),
        },
        StateClauseReplayError::UnreadValueForReadField {
            field: "balance".to_owned(),
        },
        StateClauseReplayError::UnreadFieldNotRanged {
            field: "audit".to_owned(),
        },
        StateClauseReplayError::UnsupportedOperationShape {
            operation: OperationName {
                model: identifier("m"),
                object: identifier("o"),
                operation: identifier("op"),
            },
            declaration: OperationDeclaration::default(),
        },
    ];
    for defect in &defects {
        assert!(matches!(map_settled(defect), TerminalValue::Failed));
    }

    // The FSL refusals, read as the frame path reads them: by their own code, never `Failed`,
    // `Incomplete` or `Declined`.
    let refusal = non_fault_refusal();
    let expected_code = refusal.code();
    assert!(matches!(
        map_settled(&StateClauseReplayError::Refused(Box::new(refusal))),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == expected_code
    ));
    let package = LibraryName::new("terminal-map").expect("fixture package name");
    let unknown = CallSiteRefusal::UnknownClause {
        selection: ClauseName(identifier("c")),
        package,
    };
    let code = unknown.code();
    assert!(matches!(
        map_settled(&StateClauseReplayError::CallSite(Box::new(unknown))),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == code
    ));
    let input = shared_owner();
    let code = input.code();
    assert!(matches!(
        map_settled(&StateClauseReplayError::Dependencies(
            DependencyLockError::Input(input)
        )),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == code
    ));
}

// FR-030: the map from a Contract IR outcome.

/// An IR outcome of `kind` carrying `code`, built by IR's own constructors.
fn ir(kind: KaniOutcomeKind, code: Std001Code) -> KaniOutcome {
    match kind {
        KaniOutcomeKind::Proved => {
            KaniOutcome::proved(1, "source", "context").expect("one proved check")
        }
        KaniOutcomeKind::Counterexample => KaniOutcome::counterexample("source", "context"),
        other => KaniOutcome::non_success(other, code, "source", "context")
            .expect("a non-success kind builds"),
    }
}

/// Every kind IR's outcome has, each with a cause code that kind could carry.
fn ir_outcomes() -> Vec<KaniOutcome> {
    use KaniOutcomeKind as Kind;
    vec![
        ir(Kind::Proved, Std001Code::KANI_PROVED),
        ir(Kind::Counterexample, Std001Code::KANI_COUNTEREXAMPLE),
        ir(Kind::Refused, Std001Code::KANI_CAPABILITY_MISSING),
        ir(Kind::InvalidInput, Std001Code::KANI_IDENTITY_INVALID),
        ir(
            Kind::IncompleteInput,
            Std001Code::KANI_POPULATION_INCOMPLETE,
        ),
        ir(Kind::Unavailable, Std001Code::KANI_CHECKER_ABSENT),
        ir(Kind::TimedOut, Std001Code::KANI_BOUND_EXHAUSTED),
        ir(Kind::ResourceExhausted, Std001Code::KANI_BOUND_EXHAUSTED),
        ir(
            Kind::Cancelled {
                source: KaniCancellationSource::Requested,
            },
            Std001Code::KANI_BOUND_EXHAUSTED,
        ),
        ir(
            Kind::Cancelled {
                source: KaniCancellationSource::Deadline,
            },
            Std001Code::KANI_BOUND_EXHAUSTED,
        ),
        ir(Kind::Inconclusive, Std001Code::KANI_VACUOUS_PROOF),
    ]
}

fn counterexample() -> KaniOutcome {
    ir(
        KaniOutcomeKind::Counterexample,
        Std001Code::KANI_COUNTEREXAMPLE,
    )
}

/// An outcome that takes no settlement, using any check count retained in IR.
fn map_ir(outcome: &KaniOutcome) -> TerminalValue {
    ir_outcome_terminal_value(outcome, None).expect("a well-paired outcome maps")
}

fn map_ir_settled<'a>(settlement: impl Into<ReplaySettlement<'a>>) -> TerminalValue {
    ir_outcome_terminal_value(&counterexample(), Some(settlement.into()))
        .expect("a counterexample with a settlement maps")
}

/// Every pair the map's input can express maps to one value: nine kinds with no settlement and a
/// counterexample with each of the six readings.
#[trace("FR-030-AC-1", "TC-041")]
#[test]
fn tc_041_every_expressible_pair_maps_to_one_value() {
    let mut values = Vec::new();
    for outcome in ir_outcomes() {
        if outcome.kind() == KaniOutcomeKind::Counterexample {
            values.push(map_ir_settled(ReplaySettlement::Reproduced));
        } else {
            values.push(map_ir(&outcome));
        }
    }
    with_settlements(|settlement| values.push(map_ir_settled(settlement)));
    // Ten source-bearing outcomes with no settlement and six counterexample readings.
    assert_eq!(values.len(), 10 + 6);
}

/// A pair outside the map's input is a typed refusal, not a value: a counterexample needs its
/// settlement and no other kind has one.
#[trace("FR-030-AC-14", "TC-041")]
#[test]
fn tc_041_a_settlement_accompanies_a_counterexample_only() {
    for outcome in ir_outcomes() {
        let bare = ir_outcome_terminal_value(&outcome, None);
        let settled = ir_outcome_terminal_value(&outcome, Some(ReplaySettlement::Reproduced));
        if outcome.kind() == KaniOutcomeKind::Counterexample {
            assert!(matches!(bare, Err(TerminalPairError::MissingSettlement)));
            assert!(matches!(settled, Ok(TerminalValue::Refuted)));
        } else {
            assert!(
                matches!(settled, Err(TerminalPairError::UnexpectedSettlement)),
                "{:?}",
                outcome.kind()
            );
            assert!(bare.is_ok(), "{:?}", outcome.kind());
        }
    }
}

/// `Refused`, `InvalidInput` and `IncompleteInput` map to `Declined` with their own cause, and the
/// outcome's STD-001 code is carried in `DeclineCode::Std001`: not respelled as a FSL catalog code
/// and not refused when STD-001 does not register it.
#[trace("FR-030-AC-2", "TC-041")]
#[test]
fn tc_041_a_refusal_before_the_run_is_declined_with_its_kind_and_ir_code() {
    use KaniOutcomeKind as Kind;
    let unregistered = std001_code!("kani_corpus_identity_collision");
    assert!(!unregistered.is_registered());
    let cases = [
        (
            Kind::Refused,
            ProofRefusalCause::Refused,
            Std001Code::KANI_CAPABILITY_MISSING,
        ),
        (
            Kind::InvalidInput,
            ProofRefusalCause::InvalidInput,
            Std001Code::KANI_IDENTITY_INVALID,
        ),
        (
            Kind::IncompleteInput,
            ProofRefusalCause::IncompleteInput,
            Std001Code::KANI_POPULATION_INCOMPLETE,
        ),
        (Kind::Refused, ProofRefusalCause::Refused, unregistered),
    ];
    for (kind, cause, code) in cases {
        assert!(matches!(
            map_ir(&ir(kind, code)),
            TerminalValue::Declined {
                cause: actual_cause,
                code: actual_code,
            }
            if actual_cause == cause && actual_code == DeclineCode::Std001(code)
        ));
    }
}

/// `TimedOut`, `ResourceExhausted` and `Cancelled` map to `Incomplete` with their own cause.
#[trace("FR-030-AC-3", "TC-041")]
#[test]
fn tc_041_a_limit_or_a_cancellation_is_incomplete_with_its_cause() {
    use KaniOutcomeKind as Kind;
    for (kind, cause) in [
        (Kind::TimedOut, IncompleteCause::TimedOut),
        (Kind::ResourceExhausted, IncompleteCause::ResourceExhausted),
        (
            Kind::Cancelled {
                source: KaniCancellationSource::Requested,
            },
            IncompleteCause::Cancelled {
                source: CancelCause::Requested,
            },
        ),
        (
            Kind::Cancelled {
                source: KaniCancellationSource::Deadline,
            },
            IncompleteCause::Cancelled {
                source: CancelCause::Deadline,
            },
        ),
    ] {
        let value = map_ir(&ir(kind, Std001Code::KANI_BOUND_EXHAUSTED));
        match cause {
            IncompleteCause::TimedOut => assert!(matches!(
                value,
                TerminalValue::Incomplete(IncompleteCause::TimedOut)
            )),
            IncompleteCause::ResourceExhausted => assert!(matches!(
                value,
                TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
            )),
            IncompleteCause::Cancelled {
                source: CancelCause::Requested,
            } => assert!(matches!(
                value,
                TerminalValue::Incomplete(IncompleteCause::Cancelled {
                    source: CancelCause::Requested
                })
            )),
            IncompleteCause::Cancelled {
                source: CancelCause::Deadline,
            } => assert!(matches!(
                value,
                TerminalValue::Incomplete(IncompleteCause::Cancelled {
                    source: CancelCause::Deadline
                })
            )),
            IncompleteCause::FamilySemanticIncomplete(_) => {
                panic!("unexpected family semantic incomplete cause")
            }
            IncompleteCause::RetainedFamilySemanticIncomplete(_) => {
                panic!("unexpected retained family semantic incomplete cause")
            }
            IncompleteCause::SharedFamilySemanticIncomplete(_) => {
                panic!("unexpected shared family semantic incomplete cause")
            }
            IncompleteCause::LimitReached {
                limit: _,
                value: _,
                required: _,
            } => panic!("unexpected limit reached cause"),
            IncompleteCause::UnresolvedDynamics => panic!("unexpected unresolved dynamics cause"),
            IncompleteCause::CertificateUnchecked => panic!("unexpected certificate cause"),
            IncompleteCause::RouteUnavailableRegionMdp => {
                panic!("unexpected unavailable region MDP cause")
            }
            IncompleteCause::PrecisionBudget { lower: _, upper: _ } => {
                panic!("unexpected precision budget cause")
            }
            IncompleteCause::IdleTailUndecided(_) => {
                panic!("unexpected undecided idle tail cause")
            }
        }
    }
}

/// `Proved` carries the transcript's SUCCESS check count and is uncertified; a `Counterexample`
/// with a reproduced replay is `Refuted`.
#[trace("FR-030-AC-1", "FR-030-AC-4", "FR-030-AC-18", "TC-041")]
#[test]
fn tc_041_a_proof_carries_its_check_count_and_a_reproduced_counterexample_refutes() {
    let proved = KaniOutcome::proved(3, "source", "context").expect("three proved checks");
    assert_eq!(proved.success_checks(), Some(3));
    assert!(matches!(
        ir_outcome_terminal_value(&proved, None),
        Ok(TerminalValue::Proved {
            basis: ProofBasis::Checks { success_checks: 3 },
            certification: Certification::Uncertified,
        })
    ));
    assert!(matches!(
        map_ir_settled(ReplaySettlement::Reproduced),
        TerminalValue::Refuted
    ));
    let zero = KaniOutcome::proved(0, "source", "context").unwrap_err();
    assert_eq!(*zero.requested_kind(), KaniOutcomeKind::Proved);
    assert_eq!(zero.requested_code(), Std001Code::KANI_PROVED);
    assert_eq!(zero.rejected_success_checks(), Some(0));
    #[cfg(target_pointer_width = "64")]
    {
        let above_qsl = u32::MAX as usize + 1;
        let proved = KaniOutcome::proved(above_qsl, "source", "context")
            .expect("IR accepts a positive count above FSL's range");
        assert!(matches!(
            ir_outcome_terminal_value(&proved, None),
            Err(TerminalPairError::ProvedCountOutOfRange { success_checks })
                if success_checks == above_qsl
        ));
    }
}

/// `Inconclusive` with `kani_vacuous_proof` maps directly to an inconclusive value with no proof
/// fields; IR refuses any other `Inconclusive` cause.
#[trace("FR-030-AC-5", "FR-030-AC-18", "TC-041")]
#[test]
fn tc_041_a_vacuous_proof_is_inconclusive_and_other_inconclusive_is_refused() {
    let outcome = |code| ir(KaniOutcomeKind::Inconclusive, code);
    assert!(matches!(
        map_ir(&outcome(Std001Code::KANI_VACUOUS_PROOF)),
        TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
    ));
    for code in [
        Std001Code::KANI_BOUND_INVALID,
        std001_code!("kani_no_interpretation"),
    ] {
        let error =
            KaniOutcome::non_success(KaniOutcomeKind::Inconclusive, code, "source", "context")
                .unwrap_err();
        assert_eq!(*error.requested_kind(), KaniOutcomeKind::Inconclusive);
        assert_eq!(error.requested_code(), code);
        assert_eq!(error.rejected_success_checks(), None);
    }
}

/// No pair maps to `Tested`.
#[trace("FR-030-AC-6", "TC-041")]
#[test]
fn tc_041_no_outcome_maps_to_tested() {
    let mut values: Vec<TerminalValue> = ir_outcomes()
        .iter()
        .filter(|outcome| outcome.kind() != KaniOutcomeKind::Counterexample)
        .map(map_ir)
        .collect();
    values.push(map_ir_settled(ReplaySettlement::Reproduced));
    with_settlements(|settlement| values.push(map_ir_settled(settlement)));
    assert_eq!(values.len(), 10 + 1 + 5);
    assert!(
        values
            .iter()
            .all(|value| !matches!(value, TerminalValue::Tested)),
        "{values:?}"
    );
}

/// The map is one `match` over the pair with no wildcard arm: inspection of the function's source.
/// The scrutinee is a two-tuple, every arm's first element names only `KaniOutcomeKind` variants
/// (no `_` and no binding), no arm's pattern or tuple element is a catch-all, and the variants the
/// arms name are all ten of the kind, so a kind IR adds fails to compile in the library.
#[trace("FR-030-AC-7", "TC-041")]
#[test]
fn tc_041_the_map_is_one_match_over_the_pair_with_no_wildcard_arm() {
    use syn::{Expr, ExprMatch, Item, Pat, visit::Visit};

    #[derive(Default)]
    struct Matches<'a>(Vec<&'a ExprMatch>);
    impl<'a> Visit<'a> for Matches<'a> {
        fn visit_expr_match(&mut self, node: &'a ExprMatch) {
            self.0.push(node);
            syn::visit::visit_expr_match(self, node);
        }
    }

    fn catch_all(pattern: &Pat) -> bool {
        match pattern {
            Pat::Wild(_) => true,
            // `None` parses as an identifier pattern; any other bare name binds everything.
            Pat::Ident(ident) => ident.subpat.is_none() && ident.ident != "None",
            Pat::Or(or) => or.cases.iter().any(catch_all),
            Pat::Tuple(tuple) => tuple.elems.iter().any(catch_all),
            Pat::Paren(paren) => catch_all(&paren.pat),
            _ => false,
        }
    }

    /// The `KaniOutcomeKind` variants a first-tuple-element pattern names, or `None` when it names
    /// anything else.
    fn kinds(pattern: &Pat, out: &mut Vec<String>) -> Option<()> {
        match pattern {
            Pat::Path(path) => {
                let segments: Vec<String> = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let [kind, variant] = segments.as_slice() else {
                    return None;
                };
                (kind == "Kind").then(|| out.push(variant.clone()))
            }
            Pat::Struct(structure) => {
                let names: Vec<_> = structure
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let [kind, variant] = names.as_slice() else {
                    return None;
                };
                (kind == "Kind").then(|| out.push(variant.clone()))
            }
            Pat::Or(or) => or.cases.iter().try_for_each(|case| kinds(case, out)),
            _ => None,
        }
    }

    let sources = crate::layout::source_files();
    let source = sources
        .get("crates/kani-run/src/kani/terminal.rs")
        .expect("the terminal map's source");
    let file = syn::parse_file(source).expect("terminal.rs parses");
    let map = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Fn(function) if function.sig.ident == "ir_outcome_terminal_value" => {
                Some(function)
            }
            _ => None,
        })
        .expect("the map is a top-level function");
    let mut found = Matches::default();
    found.visit_block(&map.block);
    let [pair_match] = found.0.as_slice() else {
        panic!("the map is exactly one match, found {}", found.0.len());
    };
    let Expr::Tuple(scrutinee) = &*pair_match.expr else {
        panic!("the match scrutinee is the pair");
    };
    assert_eq!(scrutinee.elems.len(), 2);
    let mut named = Vec::new();
    for arm in &pair_match.arms {
        assert!(!catch_all(&arm.pat), "a catch-all arm");
        let Pat::Tuple(pair) = &arm.pat else {
            panic!("every arm destructures the pair");
        };
        let first = pair.elems.first().expect("a pair has a first element");
        assert!(
            kinds(first, &mut named).is_some(),
            "an arm's kind is not a named `KaniOutcomeKind` variant"
        );
    }
    named.sort();
    named.dedup();
    let mut expected: Vec<String> = [
        "Proved",
        "Counterexample",
        "Refused",
        "InvalidInput",
        "IncompleteInput",
        "Unavailable",
        "TimedOut",
        "ResourceExhausted",
        "Cancelled",
        "Inconclusive",
    ]
    .map(str::to_owned)
    .into();
    expected.sort();
    assert_eq!(named, expected);
}

/// `Unavailable` with `kani_checker_absent` is `Unsupported(SolverAbsent)` and
/// `kani_backend_absent` is `Unsupported(BackendAbsent)`; IR refuses other causes.
#[trace("FR-030-AC-8", "TC-041")]
#[test]
fn tc_041_an_absent_solver_or_backend_is_unsupported_with_its_cause() {
    let outcome = |code| ir(KaniOutcomeKind::Unavailable, code);
    assert!(matches!(
        map_ir(&outcome(Std001Code::KANI_CHECKER_ABSENT)),
        TerminalValue::Unsupported(UnavailabilityCause::SolverAbsent)
    ));
    assert!(matches!(
        map_ir(&outcome(Std001Code::KANI_BACKEND_ABSENT)),
        TerminalValue::Unsupported(UnavailabilityCause::BackendAbsent)
    ));
    let invalid = KaniOutcome::non_success(
        KaniOutcomeKind::Unavailable,
        Std001Code::KANI_CAPABILITY_MISSING,
        "source",
        "context",
    )
    .unwrap_err();
    assert_eq!(*invalid.requested_kind(), KaniOutcomeKind::Unavailable);
    assert_eq!(
        invalid.requested_code(),
        Std001Code::KANI_CAPABILITY_MISSING
    );
    assert_eq!(invalid.rejected_success_checks(), None);
}

/// A `Counterexample` with a replay disagreement is `Inconclusive(ReplayParity)` carrying its
/// cause, and with a non-fault `ReplayRefusal` is `Inconclusive(ReplayRefused)` carrying that
/// refusal's `code()`.
#[trace("FR-030-AC-9", "TC-041")]
#[test]
fn tc_041_a_counterexample_disagreement_or_refusal_is_inconclusive_with_its_cause() {
    let result = map_ir_settled(ReplaySettlement::Disagreement(DisagreementCause::NoValue {
        proved: Verdict::from_category(Category::Violation),
        replayed: Verdict::from_category(Category::Success),
    }));
    assert!(matches!(
        result,
        TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(
            DisagreementCause::NoValue { proved, replayed }
        )) if proved == Verdict::from_category(Category::Violation)
            && replayed == Verdict::from_category(Category::Success)
    ));
    let refusal = non_fault_refusal();
    assert!(matches!(
        map_ir_settled(ReplaySettlement::Refused(&refusal)),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
            if actual_code == refusal.code()
    ));
}

/// A counterexample settles as `Failed` with a fault walked through every wrapper the run-outcome
/// map's fault criterion lists and with each failure this repository raises that carries no FSL
/// catalog code.
#[trace("FR-030-AC-10", "TC-041")]
#[test]
fn tc_041_a_counterexample_with_a_fault_or_a_cg_defect_is_failed() {
    let faults = for_each_fault(|settlement| {
        assert!(matches!(
            ir_outcome_terminal_value(&counterexample(), Some(settlement)),
            Ok(TerminalValue::Failed)
        ));
    });
    assert_eq!(faults, 1 + 2 * 4 + 4, "every named wrapper is exercised");
    for_each_cg_failure(|settlement| {
        assert!(matches!(
            ir_outcome_terminal_value(&counterexample(), Some(settlement)),
            Ok(TerminalValue::Failed)
        ));
    });
}

/// Across every replay settlement other than reproduced, a counterexample is not `Refuted`.
#[trace("FR-030-AC-11", "TC-041")]
#[test]
fn tc_041_only_a_reproduced_replay_refutes_a_counterexample() {
    let mut exercised = 0;
    with_settlements(|settlement| {
        exercised += 1;
        assert!(!matches!(
            map_ir_settled(settlement),
            TerminalValue::Refuted
        ));
    });
    assert_eq!(exercised, 5, "every reading but reproduced is exercised");
    assert!(!matches!(
        map_ir_settled(ReplayVerdict::EvidenceFailure(
            reproduced_without_violation()
        )),
        TerminalValue::Refuted
    ));
}

/// A counterexample with a non-fault `CallSiteRefusal` or a `DependencyLockError::Input`, bare and
/// wrapped, is `Inconclusive(ReplayRefused)` carrying the code FSL's refusal supplies and never
/// `Declined`.
#[trace("FR-030-AC-12", "TC-041")]
#[test]
fn tc_041_a_setup_refusal_after_a_counterexample_is_replay_refused_never_declined() {
    for_each_setup_refusal(|code, settlement| {
        let value = map_ir_settled(settlement);
        assert!(matches!(
            value,
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code))
                if actual_code == code
        ));
        assert!(!matches!(value, TerminalValue::Declined { .. }));
    });
}

/// A lock whose only defect is one repeated library identity is refused by `ReplayPackage::new`
/// with FSL's `DuplicateIdentity`, and a counterexample with that refusal is
/// `Inconclusive(ReplayRefused)` carrying `invalid_package`.
#[trace("FR-030-AC-13", "TC-041")]
#[test]
fn tc_041_a_repeated_dependency_identity_after_a_counterexample_is_replay_refused() {
    let refusal = repeated_identity_refusal();
    assert!(
        matches!(
            map_ir_settled(&refusal),
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(Code::InvalidPackage))
        ),
        "{refusal}"
    );
}

/// Explicit columns: absent, properties_failed, timeout, out_of_memory, exit_code, unknown.
/// Matching the closed cause type makes an added variant a compile error in this inventory.
fn cause_column(cause: Option<&KaniFailureCause>) -> usize {
    match cause {
        None => 0,
        Some(KaniFailureCause::PropertiesFailed) => 1,
        Some(KaniFailureCause::Timeout) => 2,
        Some(KaniFailureCause::OutOfMemory) => 3,
        Some(KaniFailureCause::ExitCode { .. }) => 4,
        Some(KaniFailureCause::Unknown { .. }) => 5,
    }
}

fn cause_probes() -> Vec<Option<KaniFailureCause>> {
    vec![
        None,
        Some(KaniFailureCause::PropertiesFailed),
        Some(KaniFailureCause::Timeout),
        Some(KaniFailureCause::OutOfMemory),
        Some(KaniFailureCause::ExitCode { code: i32::MIN }),
        Some(KaniFailureCause::ExitCode { code: 0 }),
        Some(KaniFailureCause::ExitCode { code: 64 }),
        Some(KaniFailureCause::ExitCode { code: i32::MAX }),
        Some(KaniFailureCause::Unknown {
            exit_status: "timeout out_of_memory".into(),
        }),
    ]
}

/// Independent literal specification rows; the compiler checks every outcome and reason.
fn repeated_terminal(mut make: impl FnMut() -> TerminalValue) -> [TerminalValue; 6] {
    std::array::from_fn(|_| make())
}

fn ordinary_row(outcome: &KaniRunOutcome, count: u32) -> Option<[TerminalValue; 6]> {
    use KaniInconclusiveReason as R;
    use TerminalValue::{Failed, Incomplete, Inconclusive};
    let proved = |success_checks| TerminalValue::Proved {
        basis: ProofBasis::Checks { success_checks },
        certification: Certification::Uncertified,
    };
    Some(match outcome {
        KaniRunOutcome::Verified if count == 0 => {
            repeated_terminal(|| Inconclusive(InconclusiveCause::KaniVacuousProof))
        }
        KaniRunOutcome::Verified => repeated_terminal(|| proved(count)),
        KaniRunOutcome::CoverUnsatisfied { .. } => {
            repeated_terminal(|| Inconclusive(InconclusiveCause::KaniVacuousProof))
        }
        KaniRunOutcome::Falsified { .. } => return None,
        KaniRunOutcome::Cancelled { source } => repeated_terminal(|| {
            Incomplete(IncompleteCause::Cancelled {
                source: match source {
                    KaniCancellationSource::Requested => CancelCause::Requested,
                    KaniCancellationSource::Deadline => CancelCause::Deadline,
                },
            })
        }),
        KaniRunOutcome::Inconclusive { reason } => match reason {
            R::VacuousProof => {
                repeated_terminal(|| Inconclusive(InconclusiveCause::KaniVacuousProof))
            }
            R::TimedOut => repeated_terminal(|| Incomplete(IncompleteCause::TimedOut)),
            R::UnwindBoundExhausted => {
                repeated_terminal(|| Incomplete(IncompleteCause::ResourceExhausted))
            }
            R::MemoryExhausted => {
                repeated_terminal(|| Incomplete(IncompleteCause::ResourceExhausted))
            }
            R::NoVerdict | R::MissingCoverSummary | R::WitnessDisagreed => {
                repeated_terminal(|| Failed)
            }
            R::PremiseStopped { .. } => return None,
            R::FailedWithoutCounterexample => [
                Failed,
                Failed,
                Incomplete(IncompleteCause::TimedOut),
                Incomplete(IncompleteCause::ResourceExhausted),
                Failed,
                Failed,
            ],
        },
    })
}

/// Exhaust the closed replay vocabulary independently of the run-map implementation.
fn assert_settlement_row(evidence: &KaniExecutionEvidence, settlement: ReplaySettlement<'_>) {
    match settlement {
        ReplaySettlement::Disagreement(cause) => {
            let expected_proved = cause.proved();
            let expected_replayed = cause.replayed();
            let is_verdicts = matches!(
                &cause,
                DisagreementCause::Verdicts {
                    proved: _,
                    replayed: _,
                }
            );
            let is_no_value = matches!(
                &cause,
                DisagreementCause::NoValue {
                    proved: _,
                    replayed: _,
                }
            );
            let is_witness = matches!(
                &cause,
                DisagreementCause::Witness {
                    given: None,
                    derived: None,
                    failure: WitnessFailure::Mismatch,
                    proved: _,
                    replayed: _,
                }
            );
            let projected =
                run_terminal_value(evidence, Some(ReplaySettlement::Disagreement(cause)));
            let Ok(TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(actual))) =
                projected
            else {
                panic!("expected replay parity cause");
            };
            match actual {
                DisagreementCause::Verdicts { proved, replayed } => assert!(
                    is_verdicts
                        && Some(proved) == expected_proved
                        && Some(replayed) == expected_replayed
                ),
                DisagreementCause::NoValue { proved, replayed } => assert!(
                    is_no_value
                        && Some(proved) == expected_proved
                        && Some(replayed) == expected_replayed
                ),
                DisagreementCause::Witness {
                    proved,
                    replayed,
                    given: None,
                    derived: None,
                    failure: WitnessFailure::Mismatch,
                } => assert!(
                    is_witness
                        && Some(proved) == expected_proved
                        && Some(replayed) == expected_replayed
                ),
                DisagreementCause::Witness {
                    proved: _,
                    replayed: _,
                    given: _,
                    derived: _,
                    failure: _,
                } => panic!("witness disagreement fields differ"),
                DisagreementCause::HybridTrace(_) => {
                    panic!("unexpected hybrid trace disagreement cause")
                }
                DisagreementCause::Failure { .. } => {
                    panic!("unexpected refinement failure disagreement cause")
                }
            }
        }
        ReplaySettlement::Reproduced => assert!(matches!(
            run_terminal_value(evidence, Some(ReplaySettlement::Reproduced)),
            Ok(TerminalValue::Refuted)
        )),
        ReplaySettlement::Refused(refusal) => assert!(matches!(
            run_terminal_value(evidence, Some(ReplaySettlement::Refused(refusal))),
            Ok(TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code)))
                if actual_code == refusal.code()
        )),
        ReplaySettlement::SetupRefused(code) => assert!(matches!(
            run_terminal_value(evidence, Some(ReplaySettlement::SetupRefused(code))),
            Ok(TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code)))
                if actual_code == code
        )),
        ReplaySettlement::Fault => assert!(matches!(
            run_terminal_value(evidence, Some(ReplaySettlement::Fault)),
            Ok(TerminalValue::Failed)
        )),
        ReplaySettlement::CgDefect => assert!(matches!(
            run_terminal_value(evidence, Some(ReplaySettlement::CgDefect)),
            Ok(TerminalValue::Failed)
        )),
    }
}

/// Cross every closed outcome/reason with every cause, payload probes and varied evidence counts.
#[trace(
    "FR-029-AC-32",
    "FR-029-AC-33",
    "FR-029-AC-34",
    "FR-029-AC-35",
    "FR-029-AC-15",
    "FR-029-AC-37",
    "TC-040"
)]
#[test]
fn cause_matrix_preserves_literal_terminal_rows_and_pair_refusals() {
    let mut outcomes = settlement_free_outcomes();
    outcomes.extend([
        falsified(),
        KaniRunOutcome::Cancelled {
            source: KaniCancellationSource::Requested,
        },
        KaniRunOutcome::Cancelled {
            source: KaniCancellationSource::Deadline,
        },
    ]);
    // Compile the intentionally breaking root-exported evidence API too.
    let map: fn(
        &KaniExecutionEvidence,
        Option<ReplaySettlement<'_>>,
    ) -> Result<TerminalValue, TerminalPairError> = run_terminal_value;
    for count in [0, 7, 19] {
        for outcome in &outcomes {
            for cause in cause_probes() {
                let mut evidence = synthetic_evidence(outcome.clone(), count);
                evidence.failure_cause = cause;
                let before = evidence.clone();
                if let Some(row) = ordinary_row(outcome, count) {
                    let value = map(&evidence, None).unwrap();
                    match (&value, &row[cause_column(evidence.failure_cause.as_ref())]) {
                        (
                            TerminalValue::Proved {
                                basis:
                                    ProofBasis::Checks {
                                        success_checks: actual_checks,
                                    },
                                certification: Certification::Uncertified,
                            },
                            TerminalValue::Proved {
                                basis:
                                    ProofBasis::Checks {
                                        success_checks: expected_checks,
                                    },
                                certification: Certification::Uncertified,
                            },
                        ) if actual_checks == expected_checks => {}
                        (
                            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
                            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
                        ) => {}
                        (
                            TerminalValue::Incomplete(IncompleteCause::TimedOut),
                            TerminalValue::Incomplete(IncompleteCause::TimedOut),
                        )
                        | (
                            TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
                            TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
                        )
                        | (
                            TerminalValue::Incomplete(IncompleteCause::Cancelled {
                                source: CancelCause::Requested,
                            }),
                            TerminalValue::Incomplete(IncompleteCause::Cancelled {
                                source: CancelCause::Requested,
                            }),
                        )
                        | (
                            TerminalValue::Incomplete(IncompleteCause::Cancelled {
                                source: CancelCause::Deadline,
                            }),
                            TerminalValue::Incomplete(IncompleteCause::Cancelled {
                                source: CancelCause::Deadline,
                            }),
                        )
                        | (TerminalValue::Failed, TerminalValue::Failed) => {}
                        _ => panic!("terminal row differs for {evidence:?}"),
                    }
                    if matches!(
                        value,
                        TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
                    ) {
                        assert_eq!(value.category(), Category::Inconclusive);
                    }
                    assert!(matches!(
                        map(&evidence, Some(ReplaySettlement::Reproduced)),
                        Err(TerminalPairError::UnexpectedSettlement)
                    ));
                    with_settlements(|settlement| {
                        assert!(matches!(
                            map(&evidence, Some(settlement)),
                            Err(TerminalPairError::UnexpectedSettlement)
                        ))
                    });
                } else {
                    assert!(matches!(
                        map(&evidence, None),
                        Err(TerminalPairError::MissingSettlement)
                    ));
                    assert!(matches!(
                        map(&evidence, Some(ReplaySettlement::Reproduced)),
                        Ok(TerminalValue::Refuted)
                    ));
                    with_settlements(|settlement| assert_settlement_row(&evidence, settlement));
                    for_each_fault(|settlement| {
                        assert!(matches!(
                            map(&evidence, Some(settlement)),
                            Ok(TerminalValue::Failed)
                        ))
                    });
                    for_each_cg_failure(|settlement| {
                        assert!(matches!(
                            map(&evidence, Some(settlement)),
                            Ok(TerminalValue::Failed)
                        ))
                    });
                    for_each_setup_refusal(|code, settlement| {
                        assert!(matches!(
                            map(&evidence, Some(settlement)),
                            Ok(TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code)))
                                if actual_code == code
                        ))
                    });
                    let refusal = non_fault_refusal();
                    assert!(matches!(
                        map(&evidence, Some(ReplaySettlement::Refused(&refusal))),
                        Ok(TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(actual_code)))
                            if actual_code == refusal.code()
                    ));
                    for cause in [
                        DisagreementCause::Verdicts {
                            proved: Verdict::from_category(Category::Violation),
                            replayed: Verdict::from_category(Category::Success),
                        },
                        DisagreementCause::NoValue {
                            proved: Verdict::from_category(Category::Violation),
                            replayed: Verdict::from_category(Category::Violation),
                        },
                        DisagreementCause::Witness {
                            proved: Verdict::from_category(Category::Violation),
                            replayed: Verdict::from_category(Category::Violation),
                            given: None,
                            derived: None,
                            failure: WitnessFailure::Mismatch,
                        },
                    ] {
                        assert_settlement_row(&evidence, ReplaySettlement::Disagreement(cause));
                    }
                }
                assert_eq!(evidence, before, "terminal projection retains raw evidence");
            }
        }
    }
}

/// A clock row CG refuses (`DependencyLockError::Clock`) carries no FSL catalog code, so the
/// settlement is a failure this repository raised: `ReplaySettlement::CgDefect`, terminal `Failed`,
/// bare and wrapped in each replay path's error (FR-029-AC-16).
#[trace("FR-029-AC-16", "TC-040")]
#[test]
fn tc_040_a_refused_clock_row_settles_as_a_cg_defect() {
    let clock = || {
        DependencyLockError::Clock(fsl_replay::InvalidClock {
            clock: "unit-ms".to_owned(),
            field: "timestamp_unit",
        })
    };
    assert!(matches!(
        ReplaySettlement::from(&clock()),
        ReplaySettlement::CgDefect
    ));
    assert!(matches!(map_settled(&clock()), TerminalValue::Failed));
    assert!(matches!(
        map_settled(&ReplayPackageError::Dependencies(clock())),
        TerminalValue::Failed
    ));
    assert!(matches!(
        map_settled(&FrameReplayError::Dependencies(clock())),
        TerminalValue::Failed
    ));
    assert!(matches!(
        map_settled(&StateClauseReplayError::Dependencies(clock())),
        TerminalValue::Failed
    ));
}
