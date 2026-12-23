//! Binding checks for the verified composite report and closed proof-strength mapping.

use filament_contract_codegen::{
    proof_strength, run_terminal_value, settle_composite_shadow, verified_shadow_terminal_value,
    CompositeReportError, KaniExecutionEvidence, KaniInconclusiveReason, KaniRunOutcome,
    ParityReport, ProofStrength, ProofSubject, RefinementClass, RefinementSummary,
    ReplaySettlement, TerminalPairError,
};
use ix_trace_rs::trace;

#[trace("TC-048")]
#[test]
fn tc_048_verified_report_is_read_only_through_the_sent_identity() {
    let fixture = super::composite_shadow_route::fixture_default();
    let evidence =
        super::composite_shadow_route::evidence_of(&fixture.harness, KaniRunOutcome::Verified, 3);
    let settled = settle_composite_shadow(
        &fixture.claim(),
        &filament_contract_codegen::ShadowRun {
            harness: &fixture.harness,
            evidence: &evidence,
            refinement: Some(RefinementSummary::Agreed(RefinementClass::Exhaustive)),
        },
        None,
    )
    .expect("the original bounded-shadow request settles");
    let Some(ParityReport::Verified(report)) = settled.report.as_ref() else {
        panic!("a verified run retains FSL's verified report");
    };
    let bound = verified_shadow_terminal_value(report.sent(), Some(report.report())).unwrap();
    crate::assert_terminal_value_eq!(
        bound.terminal_value(),
        report.settlement().unwrap().terminal_value()
    );
    assert_eq!(
        verified_shadow_terminal_value(report.sent(), None).unwrap_err(),
        CompositeReportError::MissingReport
    );
}

#[trace("TC-048")]
#[test]
fn tc_048_binding_refusals_have_distinct_display() {
    assert_eq!(
        CompositeReportError::MissingReport.to_string(),
        "composite parity report is missing"
    );
    assert_eq!(
        CompositeReportError::ClaimMismatch.to_string(),
        "composite parity report claim differs from sent claim"
    );
}

/// Every strength, built by a match with no wildcard arm, so a new row requires a test update.
fn every_strength() -> [ProofStrength; 6] {
    let all = [
        ProofStrength::ProductionProved,
        ProofStrength::ShadowProvedRefinementExhaustive,
        ProofStrength::ShadowProvedRefinementSampled,
        ProofStrength::ShadowProvedRefinementNotRun,
        ProofStrength::ShadowProvedRefinementInconclusive,
        ProofStrength::RefinementFailed,
    ];
    for strength in all {
        match strength {
            ProofStrength::ProductionProved
            | ProofStrength::ShadowProvedRefinementExhaustive
            | ProofStrength::ShadowProvedRefinementSampled
            | ProofStrength::ShadowProvedRefinementNotRun
            | ProofStrength::ShadowProvedRefinementInconclusive
            | ProofStrength::RefinementFailed => {}
        }
    }
    all
}

#[trace("FR-029-AC-17", "TC-048")]
#[test]
fn tc_048_every_strength_projects_onto_its_refinement_state() {
    let expected = [
        (ProofStrength::ProductionProved, None),
        (
            ProofStrength::ShadowProvedRefinementExhaustive,
            Some(fsl_replay::Refinement::Exhausted),
        ),
        (
            ProofStrength::ShadowProvedRefinementSampled,
            Some(fsl_replay::Refinement::NotExhausted),
        ),
        (
            ProofStrength::ShadowProvedRefinementNotRun,
            Some(fsl_replay::Refinement::NotExhausted),
        ),
        (
            ProofStrength::ShadowProvedRefinementInconclusive,
            Some(fsl_replay::Refinement::CeilingReached),
        ),
        (
            ProofStrength::RefinementFailed,
            Some(fsl_replay::Refinement::Disagreed),
        ),
    ];
    for (strength, refinement) in expected {
        assert_eq!(strength.parity_refinement(), refinement, "{strength:?}");
    }
}

#[trace("FR-029-AC-17", "TC-048")]
#[test]
fn tc_048_nonverified_shadow_outcomes_acquire_no_strength() {
    let reasons = [
        KaniInconclusiveReason::FailedWithoutCounterexample,
        KaniInconclusiveReason::NoVerdict,
        KaniInconclusiveReason::MissingCoverSummary,
        KaniInconclusiveReason::VacuousProof,
        KaniInconclusiveReason::UnwindBoundExhausted,
        KaniInconclusiveReason::TimedOut,
        KaniInconclusiveReason::WitnessDisagreed,
    ];
    let mut outcomes: Vec<KaniRunOutcome> = reasons
        .into_iter()
        .map(|reason| KaniRunOutcome::Inconclusive { reason })
        .collect();
    outcomes.push(KaniRunOutcome::CoverUnsatisfied {
        satisfied: 0,
        total: 1,
    });
    outcomes.push(KaniRunOutcome::Falsified {
        counterexample: "synthetic playback".into(),
    });
    for outcome in &outcomes {
        for refinement in [
            None,
            Some(RefinementSummary::Agreed(RefinementClass::Exhaustive)),
            Some(RefinementSummary::Agreed(RefinementClass::Sampled)),
            Some(RefinementSummary::ReachedCeiling),
        ] {
            assert_eq!(
                proof_strength(ProofSubject::BoundedShadow, outcome, refinement),
                None,
                "{outcome:?} with {refinement:?}"
            );
        }
        assert_eq!(
            proof_strength(
                ProofSubject::BoundedShadow,
                outcome,
                Some(RefinementSummary::Disagreed)
            ),
            Some(ProofStrength::RefinementFailed),
        );
    }
}

#[trace("FR-029-AC-21", "TC-040", "TC-048")]
#[test]
fn tc_040_ordinary_map_has_no_shadow_input_or_variant() {
    let _: fn(
        &KaniExecutionEvidence,
        Option<ReplaySettlement<'_>>,
    ) -> Result<fsl_replay::TerminalValue, TerminalPairError> = run_terminal_value;
    let name = |error: &TerminalPairError| match error {
        TerminalPairError::MissingSettlement => "missing_settlement",
        TerminalPairError::UnexpectedSettlement => "unexpected_settlement",
        TerminalPairError::MissingProvedCount => "missing_proved_count",
        TerminalPairError::ProvedCountOutOfRange { .. } => "proved_count_out_of_range",
        TerminalPairError::InvalidCancellation(_) => "invalid_cancellation",
    };
    assert_eq!(
        name(&TerminalPairError::MissingSettlement),
        "missing_settlement"
    );
}
