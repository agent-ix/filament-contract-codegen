//! FR-029-AC-19 to AC-27, AC-30 and FR-033-AC-8, AC-19 (TC-048 steps 5 to 10): the production
//! route of a composite equality `bounded_shadow` run. One shadow-aware entry builds FSL's parity
//! request over the original proving context from the harness's own drawn leaves and settles by
//! the run's outcome; the installed-backend half is in `composite_shadow_kani.rs`.

use super::composite_equality_agreement::fixture;
use super::composite_equality_closure::{corpus, Corpus};
use super::composite_playback_decode::{flags, harness_path, transcript_for};
use super::composite_shadow::{entry, item_of, parameter_nodes, FLAGS_EQUAL};
use super::terminal_map::synthetic_evidence;
use filament_contract_codegen::{
    generate_composite_shadow, parse_assertion_playback, proof_strength,
    reconstruct_composite_operands, refinement_state, settle_composite_shadow,
    shadow_harness_bounds, CompositeBuildError, CompositeDriverObservation, CompositeShadowError,
    CompositeShadowSettlement, DriverFalsification, KaniInconclusiveReason, KaniRunOutcome,
    KaniShadowHarness, LockedSource, ParityReport, ProofSubject, RefinementClass,
    RefinementSummary, ReplayInputs, ShadowClaim, ShadowOperand, ShadowRoute, WitnessDecodeLimits,
};
use filament_contract_codegen::{KaniExecutionEvidence, SymbolicArgumentBounds, SymbolicBounds};
use filament_contract_model::{CheckedNodeId, CheckedOccurrence, CheckedPackageReadLimits};
use filament_exact::Outcome;
use fsl_replay::{
    Certification, EqualityOperator, EqualityOutcome, IncompleteCause, InconclusiveCause,
    NativeParityObservation, ProofBasis, ReplayLimits, ReplayPackage, TerminalValue, WitnessValue,
};
use ix_trace_rs::trace;

pub(super) struct Fixture {
    pub(super) corpus: Corpus,
    pub(super) context: filament_contract_codegen::OriginalCompositeEqContext,
    pub(super) node: CheckedNodeId,
    pub(super) occurrence: CheckedOccurrence,
    pub(super) harness: KaniShadowHarness,
}

fn source() -> LockedSource {
    LockedSource {
        authority: "test".to_owned(),
        identity: "composite-agreement.native".to_owned(),
        bytes: fixture::source(fixture::BOUNDED_CASE).into_bytes(),
    }
}

fn value_limits() -> filament_exact::ValueLimits {
    filament_exact::ValueLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
    }
}

pub(super) fn value_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(value_limits(), filament_exact::Cancel::new()),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

fn copy_operands(operands: &[WitnessValue; 2]) -> [WitnessValue; 2] {
    let (bounds, storage) = value_owners();
    [
        operands[0]
            .checked_copy(&bounds, &storage)
            .expect("bounded copy of the first operand"),
        operands[1]
            .checked_copy(&bounds, &storage)
            .expect("bounded copy of the second operand"),
    ]
}

/// A fixture over a context with these replay and stage limits.
fn fixture_in(replay_limits: ReplayLimits, stage_limits: fsl_replay::StageLimits) -> Fixture {
    let corpus = corpus();
    let compiled = fixture::acquire_source(
        &fixture::source(fixture::BOUNDED_CASE),
        stage_limits.clone(),
        replay_limits,
    );
    let context = filament_contract_codegen::OriginalCompositeEqContext::new(
        corpus.package.clone(),
        ReplayPackage::read(compiled.context().package_bytes(), u64::MAX).unwrap(),
        &compiled,
        ReplayInputs {
            clocks: Default::default(),
            decode_limits: WitnessDecodeLimits {
                bytes: 1 << 20,
                values: 1024,
            },
            package_name: "composite-agreement".to_owned(),
            invocation: crate::test_invocation_ref(),
            function_observation: Some(crate::function_source_observation(
                &crate::test_invocation_ref(),
                filament_semantic_value::value_path::ObservationIdentity {
                    authority: "agent-ix".to_owned(),
                    identity: "test:pre-snapshot".to_owned(),
                },
            )),
            source: source(),
            dependencies: vec![],
            bounds: std::sync::Arc::new(filament_exact::Bounds::new(
                value_limits(),
                filament_exact::Cancel::new(),
            )),
            storage: std::sync::Arc::new(filament_exact::StorageBudget::new(
                filament_exact::StorageClass::Workspace,
                u64::MAX,
            )),
            stage_limits,
            supplied_limits: None,
            declared_domains: vec![],
            replay_limits,
        },
        "fr",
        CheckedPackageReadLimits::bounded(),
    )
    .unwrap();
    let node = super::admitted_enum_equality::application(&corpus.package, "fr");
    let occurrence = corpus
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|candidate| candidate.node_id == node)
        .unwrap()
        .occurrences[0]
        .clone();
    let claim = entry(&corpus, FLAGS_EQUAL);
    let (first, second) = parameter_nodes(&corpus, FLAGS_EQUAL);
    let mut item = item_of(&claim, "subject");
    item.left = ShadowOperand::Parameter {
        node: first,
        name: "a".to_owned(),
    };
    item.right = ShadowOperand::Parameter {
        node: second,
        name: "b".to_owned(),
    };
    let harness = generate_composite_shadow(&item).unwrap();
    Fixture {
        corpus,
        context,
        node,
        occurrence,
        harness,
    }
}

pub(super) fn fixture_default() -> Fixture {
    fixture_in(ReplayLimits::default(), fsl_replay::StageLimits::default())
}

impl Fixture {
    pub(super) fn claim(&self) -> ShadowClaim<'_> {
        ShadowClaim {
            context: &self.context,
            node: &self.node,
            occurrence: &self.occurrence,
            operator: EqualityOperator::Equal,
        }
    }

    pub(super) fn bounds(&self, harness: &KaniShadowHarness) -> Vec<fsl_replay::ProofBound> {
        let packet = self
            .context
            .parity_packet(&self.node, &self.occurrence, EqualityOperator::Equal, &[])
            .unwrap();
        let request = self
            .context
            .request_from_packet(
                packet,
                &self.node,
                &self.occurrence,
                EqualityOperator::Equal,
                &[],
            )
            .unwrap();
        shadow_harness_bounds(&harness.identity, &request, &self.corpus.package).unwrap()
    }
}

/// An edit of the evidence of a run.
type Edit<'a> = &'a dyn Fn(&mut KaniExecutionEvidence);

/// The evidence of a run of `harness`: the figures a real run records beside its outcome.
pub(super) fn evidence_of(
    harness: &KaniShadowHarness,
    outcome: KaniRunOutcome,
    checks: u32,
) -> KaniExecutionEvidence {
    let identity = &harness.identity;
    let mut evidence = synthetic_evidence(outcome, checks);
    evidence.harness_path = harness.rust.path.clone();
    evidence.shadow_size = Some(identity.size_record());
    evidence.unwind = identity.unwind;
    evidence.solver = identity.solver;
    evidence.symbolic_arguments = identity
        .leaves
        .iter()
        .map(|leaf| SymbolicArgumentBounds {
            identifier: leaf.name.clone(),
            bounds: SymbolicBounds::Integer {
                minimum: leaf.drawn.0,
                maximum: leaf.drawn.1,
            },
        })
        .collect();
    evidence
}

fn settle_with(
    fx: &Fixture,
    harness: &KaniShadowHarness,
    outcome: KaniRunOutcome,
    checks: u32,
    refinement: Option<RefinementSummary>,
) -> Result<CompositeShadowSettlement, CompositeShadowError> {
    let evidence = evidence_of(harness, outcome, checks);
    settle_composite_shadow(
        &fx.claim(),
        &filament_contract_codegen::ShadowRun {
            harness,
            evidence: &evidence,
            refinement,
        },
        None,
    )
}

fn settle(
    fx: &Fixture,
    outcome: KaniRunOutcome,
    checks: u32,
    refinement: Option<RefinementSummary>,
) -> CompositeShadowSettlement {
    settle_with(fx, &fx.harness, outcome, checks, refinement).unwrap()
}

const EXHAUSTIVE: Option<RefinementSummary> =
    Some(RefinementSummary::Agreed(RefinementClass::Exhaustive));
const SAMPLED: Option<RefinementSummary> =
    Some(RefinementSummary::Agreed(RefinementClass::Sampled));

fn proved(count: u32) -> TerminalValue {
    TerminalValue::Proved {
        basis: ProofBasis::Checks {
            success_checks: count,
        },
        certification: Certification::Certified,
    }
}

fn uncertified_proved(count: u32) -> TerminalValue {
    TerminalValue::Proved {
        basis: ProofBasis::Checks {
            success_checks: count,
        },
        certification: Certification::Uncertified,
    }
}

/// FR-029-AC-19 and FR-033-AC-8: FSL derives the claim's positions and decides coverage from the
/// bounds the harness drew. Exhaustive refinement over the declared bounds is `Proved n`; a
/// sampled one is `Tested`; a refinement ceiling is `Incomplete(ResourceExhausted)`. A zero-check
/// FSL proof record is exposed by Codegen as direct `Inconclusive(KaniVacuousProof)`.
#[trace("TC-048", "FR-029-AC-19")]
#[trace("TC-048", "FR-029-AC-23")]
#[trace("TC-048", "FR-029-AC-26")]
#[trace("TC-048", "FR-033-AC-8")]
#[test]
fn tc_048_a_verified_shadow_settles_through_fsl_by_refinement_and_coverage() {
    let fx = fixture_default();
    let verified = |checks, refinement| settle(&fx, KaniRunOutcome::Verified, checks, refinement);
    let covered = verified(5, EXHAUSTIVE);
    crate::assert_terminal_value_eq!(covered.terminal, uncertified_proved(5));
    assert_eq!(covered.route, ShadowRoute::Parity);
    let Some(ParityReport::Verified(report)) = covered.report.as_ref() else {
        panic!("the FSL verified-shadow report is retained");
    };
    crate::assert_terminal_value_eq!(report.settlement().unwrap().terminal_value(), proved(5));
    crate::assert_terminal_value_eq!(verified(5, SAMPLED).terminal, TerminalValue::Tested);
    crate::assert_terminal_value_eq!(verified(5, None).terminal, TerminalValue::Tested);
    crate::assert_terminal_value_eq!(
        verified(5, Some(RefinementSummary::ReachedCeiling)).terminal,
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    );
    for refinement in [EXHAUSTIVE, SAMPLED, None] {
        let zero = verified(0, refinement);
        crate::assert_terminal_value_eq!(
            zero.terminal,
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
            "{refinement:?}: zero checks are recorded as inconclusive"
        );
        let Some(ParityReport::Verified(report)) = zero.report.as_ref() else {
            panic!("the FSL verified-shadow report is retained");
        };
        crate::assert_terminal_value_eq!(
            report.settlement().unwrap().terminal_value(),
            proved(0),
            "{refinement:?}: preserve FSL's original report"
        );
    }
    // A ceiling wins over zero checks.
    crate::assert_terminal_value_eq!(
        verified(0, Some(RefinementSummary::ReachedCeiling)).terminal,
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    );
}

/// FR-033-AC-8: a range the harness drew inside the declared one does not cover, so an exhaustive
/// refinement over it is `Tested`, not `Proved`; the bounds are the harness's drawn ones.
#[trace("TC-048", "FR-033-AC-8")]
#[test]
fn tc_048_a_tightened_drawn_range_does_not_cover_the_declared_one() {
    let fx = fixture_default();
    let exact = fx.bounds(&fx.harness);
    assert_eq!(exact.len(), 4, "b and c of each of the two parameters");
    let mut tight = fx.harness.clone();
    let leaf = tight
        .identity
        .leaves
        .iter_mut()
        .find(|leaf| leaf.kind == filament_contract_codegen::LeafKind::Integer)
        .unwrap();
    leaf.drawn = (leaf.drawn.0, leaf.drawn.1 - 1);
    assert_ne!(
        fx.bounds(&tight),
        exact,
        "the bound follows the drawn range"
    );
    let settled =
        settle_with(&fx, &tight, KaniRunOutcome::Verified, 5, EXHAUSTIVE).expect("settles");
    crate::assert_terminal_value_eq!(settled.terminal, TerminalValue::Tested);
}

/// FR-029-AC-24: a retained refinement disagreement is `Failed` for every backend outcome, zero
/// checks and an unreadable playback included, and no operand or native setup can precede it.
#[trace("TC-048", "FR-029-AC-24")]
#[test]
fn tc_048_a_retained_disagreement_fails_every_backend_outcome() {
    let fx = fixture_default();
    let disagreed = Some(RefinementSummary::Disagreed);
    let outcomes = [
        (KaniRunOutcome::Verified, 5),
        (KaniRunOutcome::Verified, 0),
        (
            KaniRunOutcome::Falsified {
                counterexample: "not a playback".into(),
            },
            0,
        ),
        (
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 0,
                total: 1,
            },
            0,
        ),
        (
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::TimedOut,
            },
            0,
        ),
        (
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof,
            },
            0,
        ),
    ];
    for (outcome, checks) in outcomes {
        let settled = settle(&fx, outcome.clone(), checks, disagreed);
        crate::assert_terminal_value_eq!(settled.terminal, TerminalValue::Failed, "{outcome:?}");
        assert_eq!(settled.route, ShadowRoute::Parity, "{outcome:?}");
    }
    // An operand outside its declared range (`b: 12`, declared `Int[0, 2]`) does not hide it.
    let low = flags(true, 12, 1, 0);
    let falsified = KaniRunOutcome::Falsified {
        counterexample: transcript_for(
            &harness_path(&fx.harness.identity),
            &[low, flags(true, 1, 1, 0)].concat(),
        ),
    };
    crate::assert_terminal_value_eq!(
        settle(&fx, falsified.clone(), 0, disagreed).terminal,
        TerminalValue::Failed
    );
    // Without the disagreement the same playback is a CG defect of the decode, also `Failed`.
    let defect = settle(&fx, falsified, 0, None);
    crate::assert_terminal_value_eq!(defect.terminal, TerminalValue::Failed);
    assert_eq!(defect.route, ShadowRoute::DecodeDefect);
    assert!(defect.defect.is_some() && defect.report.is_none());
}

/// FR-029-AC-25: with no disagreement every shadow-inconclusive reason maps through the ordinary
/// rows, and none is coerced into verified evidence.
#[trace("TC-048", "FR-029-AC-23")]
#[trace("TC-048", "FR-029-AC-25")]
#[trace("TC-048", "FR-029-AC-30")]
#[test]
fn tc_048_a_shadow_inconclusive_outcome_maps_through_the_ordinary_rows() {
    let fx = fixture_default();
    let reason = |reason| KaniRunOutcome::Inconclusive { reason };
    let cases = [
        (
            reason(KaniInconclusiveReason::VacuousProof),
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
        ),
        (
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 0,
                total: 1,
            },
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
        ),
        (
            reason(KaniInconclusiveReason::TimedOut),
            TerminalValue::Incomplete(IncompleteCause::TimedOut),
        ),
        (
            reason(KaniInconclusiveReason::UnwindBoundExhausted),
            TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
        ),
        (
            reason(KaniInconclusiveReason::MemoryExhausted),
            TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
        ),
        (
            reason(KaniInconclusiveReason::NoVerdict),
            TerminalValue::Failed,
        ),
        (
            reason(KaniInconclusiveReason::MissingCoverSummary),
            TerminalValue::Failed,
        ),
        (
            reason(KaniInconclusiveReason::WitnessDisagreed),
            TerminalValue::Failed,
        ),
        (
            reason(KaniInconclusiveReason::FailedWithoutCounterexample),
            TerminalValue::Failed,
        ),
    ];
    for refinement in [
        None,
        EXHAUSTIVE,
        SAMPLED,
        Some(RefinementSummary::ReachedCeiling),
    ] {
        for (outcome, expected) in &cases {
            let settled = settle(&fx, outcome.clone(), 3, refinement);
            crate::assert_terminal_value(&settled.terminal, expected);
            assert_eq!(settled.route, ShadowRoute::Ordinary);
            assert!(settled.report.is_none());
        }
    }
    // The cause row: out of memory is resource exhaustion.
    let mut evidence = evidence_of(
        &fx.harness,
        reason(KaniInconclusiveReason::FailedWithoutCounterexample),
        0,
    );
    evidence.failure_cause = Some(filament_contract_codegen::KaniFailureCause::OutOfMemory);
    let settled = settle_composite_shadow(
        &fx.claim(),
        &filament_contract_codegen::ShadowRun {
            harness: &fx.harness,
            evidence: &evidence,
            refinement: None,
        },
        None,
    )
    .unwrap();
    crate::assert_terminal_value_eq!(
        settled.terminal,
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    );
    // A verified shadow never reads as the ordinary production `Proved` (FR-028-AC-17): its value
    // is FSL's, so a sampled refinement over a verified run is `Tested`.
    crate::assert_terminal_value_eq!(
        settle(&fx, KaniRunOutcome::Verified, 5, SAMPLED).terminal,
        TerminalValue::Tested
    );
}

/// FR-029-AC-27: another claim's node, operation or operands refuse with no value.
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_a_harness_of_another_claim_refuses_with_no_value() {
    let fx = fixture_default();
    let mut other_node = fx.harness.clone();
    other_node.identity.node.push('x');
    assert!(matches!(
        settle_with(&fx, &other_node, KaniRunOutcome::Verified, 5, EXHAUSTIVE),
        Err(CompositeShadowError::NodeMismatch)
    ));
    let mut other_operator = fx.harness.clone();
    other_operator.identity.composite.as_mut().unwrap().operator = "equality.not_equal".to_owned();
    assert!(matches!(
        settle_with(
            &fx,
            &other_operator,
            KaniRunOutcome::Verified,
            5,
            EXHAUSTIVE
        ),
        Err(CompositeShadowError::OperatorMismatch)
    ));
    let mut other_operand = fx.harness.clone();
    other_operand.identity.composite.as_mut().unwrap().operands[0] =
        filament_contract_codegen::OperandSource::Literal;
    assert!(matches!(
        settle_with(&fx, &other_operand, KaniRunOutcome::Verified, 5, EXHAUSTIVE),
        Err(CompositeShadowError::OperandMismatch)
    ));
    let mut production = fx.harness.clone();
    production.identity.proof_subject = ProofSubject::Production;
    assert!(matches!(
        settle_with(&fx, &production, KaniRunOutcome::Verified, 5, EXHAUSTIVE),
        Err(CompositeShadowError::NotCompositeShadow)
    ));
    // The request itself names the original operation: the other operator refuses first.
    let mut claim = fx.claim();
    claim.operator = EqualityOperator::NotEqual;
    let evidence = evidence_of(&fx.harness, KaniRunOutcome::Verified, 5);
    assert!(matches!(
        settle_composite_shadow(
            &claim,
            &filament_contract_codegen::ShadowRun {
                harness: &fx.harness,
                evidence: &evidence,
                refinement: EXHAUSTIVE,
            },
            None
        ),
        Err(CompositeShadowError::Build(_))
    ));
}

/// A size bound stops an exact run.
fn stopped() -> filament_exact::Stop {
    filament_exact::Stop::ValueLimit {
        limit: filament_exact::LimitKind::IntegerBits,
        bound: 1,
        needed: filament_exact::Needed::Exact(2),
    }
}

/// The playback of the two parameters, the lower node's entries first.
fn playback(
    fx: &Fixture,
    low: Vec<super::composite_playback_decode::E>,
    high: Vec<super::composite_playback_decode::E>,
) -> String {
    transcript_for(&harness_path(&fx.harness.identity), &[low, high].concat())
}

fn decoded(fx: &Fixture, text: &str) -> [WitnessValue; 2] {
    let parsed = parse_assertion_playback(text, "t", "ctx", text.len(), 1024).unwrap();
    let (bounds, storage) = value_owners();
    reconstruct_composite_operands(
        &fx.harness.identity,
        &parsed,
        WitnessDecodeLimits {
            bytes: 1 << 20,
            values: 1024,
        },
        &bounds,
        &storage,
    )
    .unwrap()
}

pub(super) fn authenticated(
    fx: &Fixture,
    operands: [WitnessValue; 2],
    outcome: Outcome<bool>,
) -> filament_contract_codegen::AuthenticatedCompositeArtifact {
    authenticated_in(fx, fx, operands, outcome, &fx.bounds(&fx.harness))
}

/// An artifact authenticated by `by`'s context, for the given value bounds.
fn authenticated_in(
    by: &Fixture,
    fx: &Fixture,
    operands: [WitnessValue; 2],
    outcome: Outcome<bool>,
    bounds: &[fsl_replay::ProofBound],
) -> filament_contract_codegen::AuthenticatedCompositeArtifact {
    let (copy_bounds, copy_storage) = value_owners();
    let observation_operands = [
        operands[0]
            .checked_copy(&copy_bounds, &copy_storage)
            .expect("bounded copy of the first observed operand"),
        operands[1]
            .checked_copy(&copy_bounds, &copy_storage)
            .expect("bounded copy of the second observed operand"),
    ];
    let body_packet = by
        .context
        .parity_packet(&fx.node, &fx.occurrence, EqualityOperator::Equal, bounds)
        .expect("the original checked claim independently supplies a packet");
    let body_request = by
        .context
        .request_from_packet(
            body_packet,
            &fx.node,
            &fx.occurrence,
            EqualityOperator::Equal,
            bounds,
        )
        .expect("the independent packet retains the original request body");
    let binding = by
        .context
        .retain_generated_artifact(
            &fx.corpus.oracles,
            &fx.node,
            &fx.occurrence,
            EqualityOperator::Equal,
            bounds,
            operands,
        )
        .expect("the original generation backs the claim");
    let body = body_request.preimage();
    let observation = CompositeDriverObservation {
        staged_entries: binding
            .artifacts()
            .iter()
            .map(|artifact| (artifact.path.clone(), artifact.contents.as_bytes().to_vec()))
            .collect(),
        oracle_symbol: binding.oracle_symbol().to_owned(),
        environment_symbol: binding.environment_symbol().to_owned(),
        operands: observation_operands,
        value_limits: binding.value_limits(),
        source: source(),
        package: fx.corpus.package.clone(),
        outcome,
    };
    binding.complete(&body, observation).expect("authentic")
}

fn falsified_outcome(fx: &Fixture) -> (KaniRunOutcome, [WitnessValue; 2]) {
    // The lower parameter has b = 1, the other b = 2: the operands differ on the field b.
    let text = playback(fx, flags(true, 1, 1, 0), flags(true, 2, 1, 0));
    let operands = decoded(fx, &text);
    (
        KaniRunOutcome::Falsified {
            counterexample: text,
        },
        operands,
    )
}

fn falsify(
    fx: &Fixture,
    outcome: &KaniRunOutcome,
    refinement: Option<RefinementSummary>,
    driver: Option<&DriverFalsification<'_>>,
) -> Result<CompositeShadowSettlement, CompositeShadowError> {
    let evidence = evidence_of(&fx.harness, outcome.clone(), 0);
    settle_composite_shadow(
        &fx.claim(),
        &filament_contract_codegen::ShadowRun {
            harness: &fx.harness,
            evidence: &evidence,
            refinement,
        },
        driver,
    )
}

/// FR-029-AC-20 (rows F-1 to F-7 from a CG-built request) and FR-033-AC-19: a falsified shadow
/// run is rebuilt from its playback and replayed through FSL against the authenticated artifact's
/// native observation. A shadow that calls unequal operands equal diverges from the exact
/// comparison; the shadow that agrees with it does not reproduce; nothing is `Refuted`.
#[trace("TC-048", "FR-029-AC-20")]
#[trace("TC-048", "FR-029-AC-31")]
#[trace("TC-048", "FR-033-AC-19")]
#[trace("TC-048", "FR-033-AC-7")]
#[test]
fn tc_048_a_falsified_shadow_replays_through_fsl_from_a_cg_built_request() {
    let fx = fixture_default();
    let (outcome, operands) = falsified_outcome(&fx);
    assert_ne!(operands[0], operands[1], "the playback differs on b");
    let artifact = authenticated(&fx, copy_operands(&operands), Outcome::Completed(false));
    let driver = |shadow, native: Option<NativeParityObservation>| DriverFalsification {
        artifact: &artifact,
        shadow,
        native,
    };
    let completed = |equal| {
        Some(NativeParityObservation::Completed(EqualityOutcome {
            equal,
            pair_count: None,
        }))
    };

    // F-7 divergence: the mutant shadow says equal where FSL's exact comparison says unequal.
    let lying = EqualityOutcome {
        equal: true,
        pair_count: Some(4),
    };
    let probe = falsify(&fx, &outcome, None, Some(&driver(lying, completed(false)))).unwrap();
    crate::assert_terminal_value_eq!(probe.terminal, TerminalValue::Failed);
    let exact = EqualityOutcome {
        equal: false,
        pair_count: Some(4),
    };
    assert!(!exact.equal);

    // F-7 agreement: the shadow that matches the exact comparison does not reproduce.
    let agreeing = falsify(
        &fx,
        &outcome,
        EXHAUSTIVE,
        Some(&driver(exact, completed(exact.equal))),
    )
    .unwrap();
    assert!(matches!(
        agreeing.terminal,
        TerminalValue::Inconclusive(InconclusiveCause::ScalarAgrees(_))
    ));
    // F-2: a native stop wins and is a generated-artifact fault.
    for native in [
        NativeParityObservation::Incomplete(fsl_replay::NativeCause::new("limit".into())),
        NativeParityObservation::ExecutionFault(fsl_replay::NativeCause::new("fault".into())),
    ] {
        let stopped_artifact =
            authenticated(&fx, copy_operands(&operands), Outcome::Stopped(stopped()));
        let settled = falsify(
            &fx,
            &outcome,
            EXHAUSTIVE,
            Some(&DriverFalsification {
                artifact: &stopped_artifact,
                shadow: exact,
                native: Some(native),
            }),
        )
        .unwrap();
        crate::assert_terminal_value_eq!(settled.terminal, TerminalValue::Failed);
    }

    // F-6: with sufficient limits a refinement ceiling is incomplete at its own stage.
    let ceiling = falsify(
        &fx,
        &outcome,
        Some(RefinementSummary::ReachedCeiling),
        Some(&driver(exact, completed(exact.equal))),
    )
    .unwrap();
    crate::assert_terminal_value_eq!(
        ceiling.terminal,
        TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
    );

    // F-1: a retained disagreement settles first, with no driver evidence at all.
    let disagreed = falsify(&fx, &outcome, Some(RefinementSummary::Disagreed), None).unwrap();
    crate::assert_terminal_value_eq!(disagreed.terminal, TerminalValue::Failed);

    // Nothing is a refutation.
    for settled in [&probe, &agreeing, &ceiling, &disagreed] {
        assert!(!matches!(
            settled.terminal.native_value(),
            TerminalValue::Refuted
        ));
    }
}

/// observation are tied; each failure refuses with no report and no terminal value, and a valid
/// retained disagreement is not lost to a missing observation.
#[trace("TC-048", "FR-033-AC-19")]
#[trace("TC-048", "FR-029-AC-24")]
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_the_native_observation_is_tied_to_the_authenticated_artifact() {
    let fx = fixture_default();
    let (outcome, operands) = falsified_outcome(&fx);
    let artifact = authenticated(&fx, copy_operands(&operands), Outcome::Completed(false));
    let shadow = EqualityOutcome {
        equal: false,
        pair_count: Some(3),
    };
    let observed = Some(NativeParityObservation::Completed(shadow));
    let with = |artifact, native| DriverFalsification {
        artifact,
        shadow,
        native,
    };
    assert!(matches!(
        falsify(&fx, &outcome, EXHAUSTIVE, None),
        Err(CompositeShadowError::MissingDriverEvidence)
    ));
    assert!(matches!(
        falsify(&fx, &outcome, EXHAUSTIVE, Some(&with(&artifact, None))),
        Err(CompositeShadowError::MissingNativeObservation)
    ));
    // The native run found equal operands where the authenticated artifact's run said unequal.
    let contradicting = Some(NativeParityObservation::Completed(EqualityOutcome {
        equal: true,
        pair_count: Some(3),
    }));
    assert!(matches!(
        falsify(
            &fx,
            &outcome,
            EXHAUSTIVE,
            Some(&with(&artifact, contradicting))
        ),
        Err(CompositeShadowError::NativeContradictsArtifact)
    ));
    // An artifact authenticated at other operands is another run's.
    let [first, second] = copy_operands(&operands);
    let swapped = [second, first];
    let other = authenticated(&fx, swapped, Outcome::Completed(false));
    assert!(matches!(
        falsify(
            &fx,
            &outcome,
            EXHAUSTIVE,
            Some(&with(&other, observed.clone()))
        ),
        Err(CompositeShadowError::ArtifactMismatch)
    ));
    // The same checks do not run ahead of a retained disagreement.
    let disagreed = falsify(&fx, &outcome, Some(RefinementSummary::Disagreed), None).unwrap();
    crate::assert_terminal_value_eq!(disagreed.terminal, TerminalValue::Failed);
    // The healthy driver evidence settles.
    assert!(falsify(&fx, &outcome, EXHAUSTIVE, Some(&with(&artifact, observed))).is_ok());
}

/// FR-029-AC-17 and AC-22 stay the projection: the route's refinement state agrees with the
/// strength projection for a verified run, and has one row per summary.
#[trace("TC-048", "FR-029-AC-17")]
#[test]
fn tc_048_the_route_refinement_state_agrees_with_the_strength_projection() {
    for summary in [
        None,
        EXHAUSTIVE,
        SAMPLED,
        Some(RefinementSummary::ReachedCeiling),
        Some(RefinementSummary::Disagreed),
    ] {
        let strength = proof_strength(
            ProofSubject::BoundedShadow,
            &KaniRunOutcome::Verified,
            summary,
        )
        .unwrap();
        assert_eq!(
            strength.parity_refinement(),
            Some(refinement_state(summary)),
            "{summary:?}"
        );
    }
}

/// FR-029-AC-27: the evidence is the run of the harness being settled. A verified run of another
/// harness (its path, size record, unwind bound, solver or symbolic arguments) refuses with no
/// value instead of settling `Proved` under this harness's bounds.
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_the_evidence_of_another_harness_refuses_with_no_value() {
    let fx = fixture_default();
    let run = |edit: &dyn Fn(&mut KaniExecutionEvidence)| {
        let mut evidence = evidence_of(&fx.harness, KaniRunOutcome::Verified, 5);
        edit(&mut evidence);
        settle_composite_shadow(
            &fx.claim(),
            &filament_contract_codegen::ShadowRun {
                harness: &fx.harness,
                evidence: &evidence,
                refinement: EXHAUSTIVE,
            },
            None,
        )
    };
    crate::assert_terminal_value_eq!(
        run(&|_| {}).unwrap().terminal,
        uncertified_proved(5),
        "the own run settles"
    );
    let cases: [(&str, Edit); 5] = [
        ("harness path", &|e| {
            e.harness_path = "some::other::harness".into()
        }),
        ("shadow size", &|e| {
            e.shadow_size = e.shadow_size.map(|mut size| {
                size.size += 1;
                size
            });
        }),
        ("no shadow size", &|e| e.shadow_size = None),
        ("unwind", &|e| {
            e.unwind = match e.unwind {
                filament_contract_codegen::kani::abi::KaniUnwind::Explicit(bound) => {
                    filament_contract_codegen::kani::abi::KaniUnwind::Explicit(bound + 1)
                }
                filament_contract_codegen::kani::abi::KaniUnwind::ToolchainDefault => {
                    filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1)
                }
            };
        }),
        ("symbolic arguments", &|e| e.symbolic_arguments.clear()),
    ];
    for (name, edit) in cases {
        assert!(
            matches!(run(edit), Err(CompositeShadowError::EvidenceMismatch)),
            "{name}"
        );
    }
}

/// FR-033-AC-19: the native observation is the artifact's own completed or stopped run.
#[trace("TC-048", "FR-033-AC-19")]
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_each_native_observation_pairs_only_with_its_own_artifact_outcome() {
    let fx = fixture_default();
    let (outcome, operands) = falsified_outcome(&fx);
    let exact = EqualityOutcome {
        equal: false,
        pair_count: Some(4),
    };
    let natives = || {
        [
            ("completed", NativeParityObservation::Completed(exact)),
            (
                "refused",
                NativeParityObservation::Refused(fsl_replay::Code::InvalidRequest),
            ),
            (
                "incomplete",
                NativeParityObservation::Incomplete(fsl_replay::NativeCause::new("limit".into())),
            ),
            (
                "fault",
                NativeParityObservation::ExecutionFault(fsl_replay::NativeCause::new("f".into())),
            ),
        ]
    };
    // For each artifact outcome, the native observations it may accompany.
    let table: [(&str, Outcome<bool>, &[&str]); 2] = [
        ("completed", Outcome::Completed(false), &["completed"]),
        (
            "incomplete",
            Outcome::Stopped(stopped()),
            &["incomplete", "fault"],
        ),
    ];
    for (artifact_name, artifact_outcome, allowed) in table {
        let artifact = authenticated(&fx, copy_operands(&operands), artifact_outcome);
        for (native_name, native) in natives() {
            let settled = falsify(
                &fx,
                &outcome,
                EXHAUSTIVE,
                Some(&DriverFalsification {
                    artifact: &artifact,
                    shadow: exact,
                    native: Some(native),
                }),
            );
            let tied = allowed.contains(&native_name);
            assert_eq!(
                tied,
                settled.is_ok(),
                "artifact {artifact_name} with native {native_name}: {settled:?}"
            );
            if !tied {
                assert!(matches!(
                    settled,
                    Err(CompositeShadowError::NativeContradictsArtifact)
                ));
            }
        }
    }
}

/// FR-033: the encoded-input-byte limit also applies to the full replay request. This limit
/// admits the original compilation and the witness packet, while the complete request includes
/// the package and exceeds the limit.
#[trace("TC-048", "FR-033-AC-4")]
#[test]
fn tc_048_an_original_request_over_the_input_byte_limit_is_refused() {
    let package_bytes = fixture::compile(fixture::BOUNDED_CASE)
        .package()
        .bytes()
        .len();
    let limit = u64::try_from(package_bytes).expect("fixture package size");
    let fx = fixture_in(
        ReplayLimits::default().with_input_bytes(limit),
        fsl_replay::StageLimits::default(),
    );
    let packet = fx
        .context
        .parity_packet(&fx.node, &fx.occurrence, EqualityOperator::Equal, &[])
        .unwrap();
    let refusal = fx
        .context
        .request_from_packet(
            packet,
            &fx.node,
            &fx.occurrence,
            EqualityOperator::Equal,
            &[],
        )
        .err();
    assert!(
        matches!(refusal, Some(CompositeBuildError::RequestDecode(_))),
        "{refusal:?}"
    );
}

/// FR-033-AC-19 and FR-029-AC-27: an artifact authenticated for other bounds, another stage limit
/// or other replay limits is not this claim's: each refuses with no value.
#[trace("TC-048", "FR-033-AC-19")]
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_an_artifact_of_other_bounds_limits_or_context_refuses_with_no_value() {
    let fx = fixture_default();
    let (outcome, operands) = falsified_outcome(&fx);
    let exact = EqualityOutcome {
        equal: false,
        pair_count: Some(4),
    };
    let native = NativeParityObservation::Completed(exact);
    let settle_artifact = |artifact: &filament_contract_codegen::AuthenticatedCompositeArtifact| {
        falsify(
            &fx,
            &outcome,
            EXHAUSTIVE,
            Some(&DriverFalsification {
                artifact,
                shadow: exact,
                native: Some(native.clone()),
            }),
        )
    };
    let own = authenticated(&fx, copy_operands(&operands), Outcome::Completed(false));
    assert!(
        settle_artifact(&own).is_ok(),
        "the claim's own artifact settles"
    );

    let by_bounds = authenticated_in(
        &fx,
        &fx,
        copy_operands(&operands),
        Outcome::Completed(false),
        &[],
    );
    let staged = fixture_in(
        ReplayLimits::default(),
        fsl_replay::StageLimits::default()
            .with_named("s1.input_bytes", 1 << 20)
            .unwrap(),
    );
    let by_stage = authenticated_in(
        &staged,
        &fx,
        copy_operands(&operands),
        Outcome::Completed(false),
        &fx.bounds(&fx.harness),
    );
    let narrow = fixture_in(
        ReplayLimits::default().with_input_bytes(ReplayLimits::default().input_bytes * 2),
        fsl_replay::StageLimits::default(),
    );
    let by_replay_limits = authenticated_in(
        &narrow,
        &fx,
        operands,
        Outcome::Completed(false),
        &fx.bounds(&fx.harness),
    );
    for (name, artifact, context_mismatch) in [
        ("bounds", &by_bounds, false),
        ("stage limit", &by_stage, true),
        ("replay limits", &by_replay_limits, true),
    ] {
        let settlement = settle_artifact(artifact);
        let expected_refusal = if context_mismatch {
            matches!(
                &settlement,
                Err(CompositeShadowError::Build(error))
                    if matches!(error.as_ref(), CompositeBuildError::ContextMismatch)
            )
        } else {
            matches!(&settlement, Err(CompositeShadowError::ArtifactMismatch))
        };
        assert!(expected_refusal, "{name}: {settlement:?}");
    }
}

/// FR-029-AC-24 and AC-25: a cancelled run is never shadow evidence. It takes the ordinary row
/// `Incomplete(Cancelled)` with or without a retained disagreement, through no FSL facade, for
/// both cancellation sources.
#[trace("TC-048", "FR-029-AC-24")]
#[trace("TC-048", "FR-029-AC-25")]
#[test]
fn tc_048_a_cancelled_run_takes_the_ordinary_row_even_with_a_retained_disagreement() {
    let fx = fixture_default();
    for (source, cause) in [
        (
            filament_contract_ir::kani::KaniCancellationSource::Requested,
            filament_exact::CancelCause::Requested,
        ),
        (
            filament_contract_ir::kani::KaniCancellationSource::Deadline,
            filament_exact::CancelCause::Deadline,
        ),
    ] {
        for refinement in [None, EXHAUSTIVE, Some(RefinementSummary::Disagreed)] {
            let settled = settle(&fx, KaniRunOutcome::Cancelled { source }, 0, refinement);
            crate::assert_terminal_value_eq!(
                settled.terminal,
                TerminalValue::Incomplete(crate::cancelled_cause(cause)),
                "{refinement:?}"
            );
            assert_eq!(settled.route, ShadowRoute::Ordinary);
            assert!(settled.report.is_none());
        }
    }
}

/// FR-029-AC-27: a drawn leaf range FSL cannot take as a bound refuses with the leaf and FSL's
/// cause, not as another claim's operands.
#[trace("TC-048", "FR-029-AC-27")]
#[test]
fn tc_048_an_inverted_drawn_range_names_its_leaf_and_the_cause() {
    let fx = fixture_default();
    let mut inverted = fx.harness.clone();
    let leaf = inverted
        .identity
        .leaves
        .iter_mut()
        .find(|leaf| leaf.path == "b")
        .expect("the bounded integer leaf");
    leaf.drawn = (3, 1);
    let Err(CompositeShadowError::DrawnBound { path, cause, .. }) =
        settle_with(&fx, &inverted, KaniRunOutcome::Verified, 5, EXHAUSTIVE)
    else {
        panic!("a drawn bound refusal");
    };
    assert_eq!(path, "b");
    assert!(!cause.is_empty());
}
