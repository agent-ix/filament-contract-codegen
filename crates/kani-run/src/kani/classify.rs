//! Classification of one Kani run from the report Kani exported for it (FR-017).

use filament_contract_ir::kani::{KaniCancellationSource, KaniOutcome, KaniOutcomeKind};
use filament_contract_model::Std001Code;
use serde::Serialize;

use crate::kani::{
    identity::{
        KaniPremiseStopMarker, KaniUndefinedEvaluationCause, KaniUndefinedEvaluationMarker,
        ObligationKind,
        refinement::{ProofSubject, RefinementClass, RefinementSummary},
    },
    output::{
        playback::{
            CounterexamplePlayback, Playback, PlaybackRefusal, WitnessDecodeLimits,
            parse_assertion_playback,
        },
        report::{
            KaniCheckResult, KaniHarnessReport, KaniHarnessStatus, KaniMemberReport,
            KaniReportRefusal,
        },
    },
};

#[cfg(test)]
use crate::kani::identity::{KaniPremiseStopCause, KaniPremiseStopPayloadKind};

/// Why a run proves nothing. Every variant but [`TimedOut`](Self::TimedOut) is a completed run
/// the backend printed no usable verdict for; `TimedOut` is not a completed run at all — it is
/// killed before it ever prints one.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniInconclusiveReason {
    /// Kani reported failure but printed no concrete playback for a failed property.
    FailedWithoutCounterexample,
    /// Kani exported no verdict: a build, launcher or solver failure that ended the process
    /// before a report was written, or a process that failed beside a report of success.
    NoVerdict,
    /// Kani reported success with no cover property in the report, so non-vacuity was not
    /// observed.
    MissingCoverSummary,
    /// Kani's report lists zero successful checks: no check in the obligation actually held, so
    /// a `Proved`-looking run proved nothing. This settles
    /// [`filament_contract_ir::kani::KaniOutcomeKind::Inconclusive`]'s `kani_vacuous_proof` cause
    /// for the execution path, using the check count this module itself reads from the
    /// backend's own report — never a generation-time value — so it is an execution outcome this
    /// module observed, not a generation-time classification reported as one (FR-017-CON-2).
    VacuousProof,
    /// A loop-unwinding check failed: the loop bound was exhausted before the property
    /// could be decided, so no failure is a counterexample.
    UnwindBoundExhausted,
    /// The run exceeded Codegen's product-wide 16 GiB process-group resident-memory ceiling.
    MemoryExhausted,
    /// The run did not conclude within
    /// [`ProofCeilings::wall_clock`](crate::kani::identity::ProofCeilings::wall_clock).
    /// The launcher and every
    /// process it forked were killed; no verdict, failed-check count or playback is available
    /// because none was ever printed.
    TimedOut,
    /// The witness phase of a two-phase run did not reproduce the failed checks the proof phase
    /// reported (FR-017-AC-63): the tool, not the property, is at fault, so neither phase's
    /// result is taken.
    WitnessDisagreed,
    /// A generated V2 premise stopped instead of completing or being undefined.
    PremiseStopped {
        /// Checked premise, generator facts, and bounded concrete inputs for FSL evaluation.
        evidence: KaniPremiseStopEvidence,
    },
}

/// Codegen's retained inputs for the later FSL evaluation of a stopped premise.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaniPremiseStopEvidence {
    /// Sealed generator line, typed stop kind, checked locus, and emitted assumptions.
    pub marker: KaniPremiseStopMarker,
    /// Decoded concrete input values, or the exact bounded-reader refusal.
    pub playback: KaniPremiseStopPlayback,
}

/// Decoded inputs from the failed generated stop assertion's concrete playback.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "availability", content = "inputs", rename_all = "snake_case")]
pub enum KaniPremiseStopPlayback {
    /// The bounded parser decoded every generated input.
    Decoded(Vec<KaniPremiseStopInput>),
    /// Playback was absent or malformed; a terminal stop cannot be evaluated without inputs.
    Refused {
        /// Bounded reader's typed refusal.
        code: crate::kani::output::playback::PlaybackRefusalCode,
        /// Generated harness identity supplied to the reader.
        source_id: String,
        /// Reader context, including any configured bound.
        context: String,
    },
}

/// One decoded generated input with both its typed reading and original bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaniPremiseStopInput {
    /// Draw ordinal in the generated harness.
    pub ordinal: usize,
    /// The reader's Boolean/integer interpretation, retained until binding type is joined.
    pub value: crate::kani::output::playback::RenderedValue,
    /// Original little-endian bytes from the playback.
    pub bytes: Vec<u8>,
}

/// The backend-reported outcome of one run.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum KaniRunOutcome {
    /// Every property held and every cover was satisfied, so the harness's assumptions,
    /// requires and IR bounds are jointly satisfiable.
    Verified,
    /// A property other than a loop-unwinding check failed and Kani printed a concrete
    /// counterexample for it.
    Falsified {
        /// The concrete-playback test Kani printed for the failed check, verbatim.
        counterexample: String,
    },
    /// Vacuous: no property failed, but a cover was not satisfied within the bounds. For a
    /// precondition harness the precondition is unsatisfiable; for a contract harness the
    /// requires and IR bounds are jointly unsatisfiable, so the ensures was never checked.
    CoverUnsatisfied {
        /// Satisfied cover properties.
        satisfied: u64,
        /// Total cover properties.
        total: u64,
    },
    /// The launcher stopped on the first caller-owned cancellation event it observed.
    Cancelled {
        /// Source retained at the launcher stop decision.
        source: KaniCancellationSource,
    },
    /// The run established nothing.
    Inconclusive {
        /// Why.
        reason: KaniInconclusiveReason,
    },
}

/// Why a state-clause run has no parsed falsifying playback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateClausePlaybackError {
    /// The run did not falsify a property.
    NotFalsified,
    /// The Kani output reader refused the retained playback.
    Refused(PlaybackRefusal),
}

/// Selects a falsified run and reads its playback under both caller and run bounds.
///
/// # Errors
///
/// Returns [`StateClausePlaybackError::NotFalsified`] for any other outcome or a typed
/// [`StateClausePlaybackError::Refused`] when the output reader rejects the playback.
pub fn parse_state_clause_falsification<'a>(
    outcome: &'a KaniRunOutcome,
    harness_symbol: &str,
    module_symbol: &str,
    requested: WitnessDecodeLimits,
    run: WitnessDecodeLimits,
) -> Result<Playback<'a>, StateClausePlaybackError> {
    let KaniRunOutcome::Falsified { counterexample } = outcome else {
        return Err(StateClausePlaybackError::NotFalsified);
    };
    parse_assertion_playback(
        counterexample,
        harness_symbol,
        module_symbol,
        requested.bytes.min(run.bytes),
        requested.values.min(run.values),
    )
    .map_err(StateClausePlaybackError::Refused)
}

/// A classified run: the outcome and the check count it was classified from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassifiedRun {
    /// The outcome.
    pub outcome: KaniRunOutcome,
    /// The count
    /// [`KaniExecutionEvidence::success_checks`](crate::kani::run::execute::KaniExecutionEvidence::success_checks)
    /// documents.
    pub success_checks: u32,
    /// The checks
    /// [`KaniExecutionEvidence::checks`](crate::kani::run::execute::KaniExecutionEvidence::checks)
    /// documents.
    pub checks: Vec<KaniCheckResult>,
    /// Typed checked locus when the own-item undefined-evaluation assertion failed.
    pub undefined_evaluation: Option<KaniUndefinedEvaluationEvidence>,
}

/// The checked result of a generated own-item definedness assertion.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaniUndefinedEvaluationEvidence {
    /// Innermost checked expression that returned Undefined.
    pub locus: filament_contract_model::CheckedNodeId,
    /// Typed result category asserted by the generated check.
    pub cause: KaniUndefinedEvaluationCause,
}

/// Classifies one run from the report Kani exported for it. Every generated harness, of every
/// kind, carries exactly the covers that witness its assumptions are satisfiable, so success
/// without every cover satisfied is vacuous and never `Verified`.
///
/// `report` is the exported report's bytes and `playback` is a selected, typed playback. A run that exited unsuccessfully and exported no report
/// never reached a verdict (a build, launcher or solver failure), which is
/// [`KaniInconclusiveReason::NoVerdict`]. A run that exited successfully and exported none, or
/// any report [`KaniReportRefusal`] describes, is a refusal: the run is not read as
/// inconclusive, because that would let a change in Kani's output pass as a result.
///
/// Before consulting the covers, a report listing no successful check is routed through
/// [`KaniOutcome::proved_from_checks`] -- the one implementation of "a proof backed by zero
/// checks proved nothing" that this module and `filament-contract-ir` share
/// (agent-ix/filament-contract-codegen#99). A verdict of `Inconclusive` under
/// [`KaniOutcomeKind::Inconclusive`]'s `kani_vacuous_proof` cause is not reported as-is — that
/// would violate FR-017-CON-2, which forbids reporting a generation-time classification as an
/// execution outcome — it is mapped into this module's own [`KaniInconclusiveReason::VacuousProof`].
/// The count it classifies is read from this run's own report, never from generation time.
///
/// `pub` so a test asserting "this run proves falsification" can route through the same
/// classifier production uses (IR-220), instead of re-implementing the check and misreading an
/// inconclusive run — CBMC out-of-memory among them — as a decided failure.
///
/// The general parameter precondition harness has only a non-vacuity cover, so its
/// satisfied cover is one successful check. A collection precondition additionally binds a
/// Boolean-completion assertion in its execution identity. The runner requires that exact
/// assertion to succeed before accepting a verified result.
pub fn classify_kani_run(
    exited_successfully: bool,
    report: Option<&[u8]>,
    playback: Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
) -> Result<ClassifiedRun, KaniReportRefusal> {
    classify_kani_run_with_stop_lines(exited_successfully, report, playback, kind, &[])
}

/// Classifies one run using the exact source lines reserved for generated premise-stop checks.
pub fn classify_kani_run_with_stop_lines(
    exited_successfully: bool,
    report: Option<&[u8]>,
    playback: Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
) -> Result<ClassifiedRun, KaniReportRefusal> {
    classify_kani_run_with_assertion_markers(
        exited_successfully,
        report,
        playback,
        kind,
        stop_assertion_markers,
        &[],
    )
}

/// Classifies one run using generator-sealed stop and undefined-evaluation check locations.
pub fn classify_kani_run_with_assertion_markers(
    exited_successfully: bool,
    report: Option<&[u8]>,
    playback: Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
    undefined_evaluation_markers: &[KaniUndefinedEvaluationMarker],
) -> Result<ClassifiedRun, KaniReportRefusal> {
    classify_kani_run_with_property_playback(
        exited_successfully,
        report,
        |_, _| playback,
        kind,
        stop_assertion_markers,
        undefined_evaluation_markers,
    )
}

/// Classifies one run while selecting the playback associated with its exact failed property.
pub(crate) fn classify_kani_run_with_property_playback(
    exited_successfully: bool,
    report: Option<&[u8]>,
    playback: impl FnOnce(
        &KaniHarnessReport,
        Option<&KaniPremiseStopMarker>,
    ) -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
    undefined_evaluation_markers: &[KaniUndefinedEvaluationMarker],
) -> Result<ClassifiedRun, KaniReportRefusal> {
    let Some(report) = report else {
        return if exited_successfully {
            Err(KaniReportRefusal::Missing)
        } else {
            Ok(ClassifiedRun {
                outcome: inconclusive(KaniInconclusiveReason::NoVerdict),
                success_checks: 0,
                checks: Vec::new(),
                undefined_evaluation: None,
            })
        };
    };
    let report = KaniHarnessReport::parse(report)?;
    let outcome = classify_report(
        exited_successfully,
        &report,
        playback,
        kind,
        stop_assertion_markers,
    );
    Ok(classified(
        outcome,
        report,
        kind,
        undefined_evaluation_markers,
    ))
}

/// Classifies one member of a batch from its own entry of the report Kani exported for the
/// process (FR-017-AC-22).
///
/// `process_succeeded` is the success the member may claim: the process exited 0, or it exited
/// non-zero and at least one member's entry states failure. Kani exits 1 for any failed harness
/// and for its own errors alike, so a success beside a non-zero exit is believed only when some
/// entry accounts for that exit. `playback` is the console block headed for this member's path,
/// found by the caller; it is asked for only when this member's entry names a failed property.
///
/// An entry that states failure with no checks and was stopped by Kani's own per-harness timeout
/// is inconclusive as timed out, never falsified.
pub fn classify_member(
    process_succeeded: bool,
    member: &KaniMemberReport,
    playback: impl FnOnce() -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
) -> ClassifiedRun {
    classify_member_with_stop_lines(process_succeeded, member, playback, kind, &[])
}

/// Classifies a batch member using its exact generated premise-stop check lines.
pub fn classify_member_with_stop_lines(
    process_succeeded: bool,
    member: &KaniMemberReport,
    playback: impl FnOnce() -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
) -> ClassifiedRun {
    classify_member_with_assertion_markers(
        process_succeeded,
        member,
        playback,
        kind,
        stop_assertion_markers,
        &[],
    )
}

/// Classifies a batch member using its exact generated stop and undefined check lines.
pub fn classify_member_with_assertion_markers(
    process_succeeded: bool,
    member: &KaniMemberReport,
    playback: impl FnOnce() -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
    undefined_evaluation_markers: &[KaniUndefinedEvaluationMarker],
) -> ClassifiedRun {
    let mut playback = Some(playback);
    classify_member_with_property_playback(
        process_succeeded,
        member,
        |_, _| playback.take().and_then(|playback| playback()),
        kind,
        stop_assertion_markers,
        undefined_evaluation_markers,
    )
}

/// Classifies a batch member while choosing playback against the exact failed property marker.
pub(crate) fn classify_member_with_property_playback(
    process_succeeded: bool,
    member: &KaniMemberReport,
    playback: impl FnOnce(
        &KaniHarnessReport,
        Option<&KaniPremiseStopMarker>,
    ) -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
    undefined_evaluation_markers: &[KaniUndefinedEvaluationMarker],
) -> ClassifiedRun {
    let report = member.report.clone();
    let outcome = if member.timed_out
        && report.status == KaniHarnessStatus::Failure
        && report.checks.is_empty()
    {
        inconclusive(KaniInconclusiveReason::TimedOut)
    } else {
        classify_report(
            process_succeeded,
            &report,
            playback,
            kind,
            stop_assertion_markers,
        )
    };
    classified(outcome, report, kind, undefined_evaluation_markers)
}

/// The run `outcome` was reached for, with the check count and the checks of its `report`.
fn classified(
    outcome: KaniRunOutcome,
    report: KaniHarnessReport,
    kind: Option<ObligationKind>,
    undefined_evaluation_markers: &[KaniUndefinedEvaluationMarker],
) -> ClassifiedRun {
    let success_checks =
        report
            .property_successes()
            .saturating_add(if kind == Some(ObligationKind::Precondition) {
                report.covers_satisfied()
            } else {
                0
            });
    let undefined_evaluation = matches!(outcome, KaniRunOutcome::Falsified { .. })
        .then(|| report.failed_undefined_evaluation(undefined_evaluation_markers))
        .flatten()
        .map(|marker| KaniUndefinedEvaluationEvidence {
            locus: marker.locus.clone(),
            cause: marker.cause,
        });
    ClassifiedRun {
        outcome,
        success_checks,
        checks: report.checks,
        undefined_evaluation,
    }
}

/// The classification rule (codegen#55), over the typed report only. `playback` finds the
/// falsifying playback, and is asked for only when the report names a failed property.
fn classify_report(
    exited_successfully: bool,
    report: &KaniHarnessReport,
    playback: impl FnOnce(
        &KaniHarnessReport,
        Option<&KaniPremiseStopMarker>,
    ) -> Option<CounterexamplePlayback>,
    kind: Option<ObligationKind>,
    stop_assertion_markers: &[KaniPremiseStopMarker],
) -> KaniRunOutcome {
    match report.status {
        KaniHarnessStatus::Success if exited_successfully => classify_success(report, kind),
        KaniHarnessStatus::Success => inconclusive(KaniInconclusiveReason::NoVerdict),
        KaniHarnessStatus::Failure if report.failed_unwinding() => {
            inconclusive(KaniInconclusiveReason::UnwindBoundExhausted)
        }
        KaniHarnessStatus::Failure
            if let Some(marker) = report.failed_stop_assertion(stop_assertion_markers) =>
        {
            let playback = decode_premise_stop_playback(&marker, playback(report, Some(&marker)));
            inconclusive(KaniInconclusiveReason::PremiseStopped {
                evidence: KaniPremiseStopEvidence { marker, playback },
            })
        }
        KaniHarnessStatus::Failure => match report
            .failed_property()
            .then(|| playback(report, None))
            .flatten()
        {
            Some(counterexample) => KaniRunOutcome::Falsified {
                counterexample: counterexample.test().to_owned(),
            },
            None => inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample),
        },
    }
}

fn decode_premise_stop_playback(
    marker: &KaniPremiseStopMarker,
    playback: Option<CounterexamplePlayback>,
) -> KaniPremiseStopPlayback {
    let Some(harness_path) = marker.harness_path.as_deref() else {
        return KaniPremiseStopPlayback::Refused {
            code: crate::kani::output::playback::PlaybackRefusalCode::HarnessMissing,
            source_id: String::new(),
            context: "stop marker has no harness identity".to_owned(),
        };
    };
    let Some(max_values) = marker.draw_count else {
        return KaniPremiseStopPlayback::Refused {
            code: crate::kani::output::playback::PlaybackRefusalCode::ValuesLimit,
            source_id: harness_path.to_owned(),
            context: "stop marker has no generated draw count".to_owned(),
        };
    };
    let Some((module, harness)) = harness_path.rsplit_once("::") else {
        return KaniPremiseStopPlayback::Refused {
            code: crate::kani::output::playback::PlaybackRefusalCode::HarnessMissing,
            source_id: harness_path.to_owned(),
            context: "stop marker harness identity is malformed".to_owned(),
        };
    };
    let Some(playback) = playback else {
        return KaniPremiseStopPlayback::Refused {
            code: crate::kani::output::playback::PlaybackRefusalCode::ConcreteValuesMissing,
            source_id: harness_path.to_owned(),
            context: "failed premise stop has no decoded Kani playback".to_owned(),
        };
    };
    let test = playback.test();
    // The launcher already refuses output beyond CAPTURE_LIMIT; reuse that same ceiling for this
    // second parse, and cap decoded values at the exact draw count sealed with the harness.
    match parse_assertion_playback(
        test,
        harness,
        module,
        crate::kani::run::launch::CAPTURE_LIMIT,
        max_values,
    ) {
        Ok(decoded) if decoded.entries.len() == max_values => KaniPremiseStopPlayback::Decoded(
            decoded
                .entries
                .into_iter()
                .enumerate()
                .map(|(ordinal, (value, bytes))| KaniPremiseStopInput {
                    ordinal,
                    value,
                    bytes,
                })
                .collect(),
        ),
        Ok(decoded) => KaniPremiseStopPlayback::Refused {
            code: crate::kani::output::playback::PlaybackRefusalCode::ConcreteValuesMalformed,
            source_id: harness_path.to_owned(),
            context: format!(
                "failed premise stop playback holds {} values; the sealed harness draws {max_values}",
                decoded.entries.len()
            ),
        },
        Err(refusal) => KaniPremiseStopPlayback::Refused {
            code: refusal.code,
            source_id: refusal.source_id,
            context: refusal.context,
        },
    }
}

fn classify_success(report: &KaniHarnessReport, kind: Option<ObligationKind>) -> KaniRunOutcome {
    if kind != Some(ObligationKind::Precondition) {
        let checks_outcome = KaniOutcome::proved_from_checks(
            usize::try_from(report.property_successes()).unwrap_or(usize::MAX),
            "kani_execution::classify_kani_run",
            "report_checks",
        );
        if checks_outcome.kind() == KaniOutcomeKind::Inconclusive
            && checks_outcome.code() == Std001Code::KANI_VACUOUS_PROOF
        {
            return inconclusive(KaniInconclusiveReason::VacuousProof);
        }
    }
    let (satisfied, total) = (report.covers_satisfied(), report.covers_total());
    match (satisfied, total) {
        (_, 0) => inconclusive(KaniInconclusiveReason::MissingCoverSummary),
        (satisfied, total) if satisfied == total => KaniRunOutcome::Verified,
        (satisfied, total) => KaniRunOutcome::CoverUnsatisfied {
            satisfied: u64::from(satisfied),
            total: u64::from(total),
        },
    }
}

fn inconclusive(reason: KaniInconclusiveReason) -> KaniRunOutcome {
    KaniRunOutcome::Inconclusive { reason }
}

/// How strongly a verified harness, with its refinement run if it has one, proves the production
/// subject (FR-028-AC-17). A `bounded_shadow` result is never `production_proved`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofStrength {
    /// A verified `production` harness.
    ProductionProved,
    /// A verified shadow whose refinement run was exhaustive and agreed.
    ShadowProvedRefinementExhaustive,
    /// A verified shadow whose refinement run was sampled and agreed.
    ShadowProvedRefinementSampled,
    /// A verified shadow with no refinement run.
    ShadowProvedRefinementNotRun,
    /// A verified shadow whose refinement run reached a ceiling.
    ShadowProvedRefinementInconclusive,
    /// The refinement run found a disagreement.
    RefinementFailed,
}

/// The strength of one harness's result, or none where the harness itself did not verify and
/// no refinement disagreement was found.
#[must_use]
pub fn proof_strength(
    subject: ProofSubject,
    outcome: &KaniRunOutcome,
    refinement: Option<RefinementSummary>,
) -> Option<ProofStrength> {
    if subject == ProofSubject::BoundedShadow && refinement == Some(RefinementSummary::Disagreed) {
        return Some(ProofStrength::RefinementFailed);
    }
    if !matches!(outcome, KaniRunOutcome::Verified) {
        return None;
    }
    Some(match (subject, refinement) {
        (ProofSubject::Production, _) => ProofStrength::ProductionProved,
        (ProofSubject::BoundedShadow, None) => ProofStrength::ShadowProvedRefinementNotRun,
        (ProofSubject::BoundedShadow, Some(RefinementSummary::Agreed(class))) => match class {
            RefinementClass::Exhaustive => ProofStrength::ShadowProvedRefinementExhaustive,
            RefinementClass::Sampled => ProofStrength::ShadowProvedRefinementSampled,
        },
        (ProofSubject::BoundedShadow, Some(RefinementSummary::ReachedCeiling)) => {
            ProofStrength::ShadowProvedRefinementInconclusive
        }
        (ProofSubject::BoundedShadow, Some(RefinementSummary::Disagreed)) => {
            ProofStrength::RefinementFailed
        }
    })
}

#[cfg(test)]
mod synthetic {
    use super::*;
    use crate::kani::output::playback::select_counterexample;
    use crate::kani::test_support::{COVER_NO, COVER_OK, PASSED, report};
    use ix_trace_rs::trace;

    const COVER_PLAYBACK: &str = "Concrete playback unit test for `m::h`:\n```\n/// Test generated for harness `m::h` that checks contract for `c`\n///\n/// Check for `cover`: \"contract assumptions are jointly satisfiable\"\n\n#[test]\nfn kani_concrete_playback_h_1() {\n    let concrete_vals: Vec<Vec<u8>> = vec![vec![0, 0, 0, 0, 0, 0, 0, 0]];\n    kani::concrete_playback_run(concrete_vals, h);\n}\n```\n";
    const ASSERTION_PLAYBACK: &str = "Concrete playback unit test for `m::h`:\n```\n/// Test generated for harness `m::h` that checks contract for `c`\n///\n/// Check for `assertion`: \"|post_state: &i64| *post_state <= 5\"\n\n#[test]\nfn kani_concrete_playback_h_2() {\n    let concrete_vals: Vec<Vec<u8>> = vec![\n        // 8\n        vec![8, 0, 0, 0, 0, 0, 0, 0],\n    ];\n    kani::concrete_playback_run(concrete_vals, h);\n}\n```\n";

    #[trace("FR-017-AC-4", "TC-027")]
    #[test]
    fn a_failed_generated_stop_check_is_inconclusive_only_at_its_sealed_line() {
        let failed = report("Failure", &[("Failure", "assertion")]);
        let playback = select_counterexample(ASSERTION_PLAYBACK, None);
        for cause in [
            KaniPremiseStopCause::MeterOrStorage,
            KaniPremiseStopCause::Capacity,
            KaniPremiseStopCause::Refusal,
            KaniPremiseStopCause::InternalFault,
        ] {
            let marker = KaniPremiseStopMarker {
                line: 10,
                cause,
                payload_kind: KaniPremiseStopPayloadKind::Unspecified,
                assertion_message: format!("kani-inconclusive-stop:{cause:?}"),
                locus: None,
                harness_path: Some("m::h".to_owned()),
                generation_facts: None,
                draw_count: Some(1),
            };
            let stopped = super::classify_kani_run_with_stop_lines(
                false,
                Some(&failed),
                playback.clone(),
                Some(ObligationKind::Precondition),
                &[marker.clone()],
            )
            .expect("the stop report is readable");
            let KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::PremiseStopped { evidence },
            } = stopped.outcome
            else {
                panic!("a failed generated stop is inconclusive")
            };
            assert_eq!(evidence.marker, marker);
            assert!(matches!(
                evidence.playback,
                KaniPremiseStopPlayback::Decoded(ref inputs) if inputs.len() == 1
            ));
        }

        let marker = KaniPremiseStopMarker {
            line: 10,
            cause: KaniPremiseStopCause::Capacity,
            payload_kind: KaniPremiseStopPayloadKind::Incomplete,
            assertion_message: "kani-inconclusive-stop:capacity:incomplete: site-1".to_owned(),
            locus: Some(
                serde_json::from_value(serde_json::json!({
                    "package": "stop-short-playback",
                    "path": ["site"],
                    "ordinal": 1,
                }))
                .expect("checked stop locus"),
            ),
            harness_path: Some("m::h".to_owned()),
            generation_facts: Some(crate::kani::identity::KaniAssumptionList::Entries(
                Vec::new(),
            )),
            draw_count: Some(2),
        };
        let short = super::classify_kani_run_with_stop_lines(
            false,
            Some(&failed),
            playback.clone(),
            Some(ObligationKind::Precondition),
            &[marker],
        )
        .expect("short playback is an evidence refusal, not a report parse error");
        assert!(matches!(
            short.outcome,
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::PremiseStopped {
                    evidence: KaniPremiseStopEvidence {
                        playback: KaniPremiseStopPlayback::Refused {
                            code: crate::kani::output::playback::PlaybackRefusalCode::ConcreteValuesMalformed,
                            ..
                        },
                        ..
                    }
                }
            }
        ));

        for marker in [
            &[][..],
            &[KaniPremiseStopMarker {
                line: 11,
                cause: KaniPremiseStopCause::Refusal,
                payload_kind: KaniPremiseStopPayloadKind::Unspecified,
                assertion_message: "kani-inconclusive-stop:refusal".to_owned(),
                locus: None,
                harness_path: Some("m::h".to_owned()),
                generation_facts: None,
                draw_count: Some(1),
            }][..],
        ] {
            let ordinary = super::classify_kani_run_with_stop_lines(
                false,
                Some(&failed),
                playback.clone(),
                Some(ObligationKind::Precondition),
                marker,
            )
            .expect("the ordinary assertion report is readable");
            assert!(matches!(ordinary.outcome, KaniRunOutcome::Falsified { .. }));
        }
    }

    #[trace("FR-485-AC-1", "TC-025")]
    #[test]
    fn a_failed_undefined_check_retains_only_its_sealed_checked_locus() {
        let failed = report("Failure", &[("Failure", "assertion")]);
        let playback = select_counterexample(ASSERTION_PLAYBACK, None);
        let locus: filament_contract_model::CheckedNodeId =
            serde_json::from_value(serde_json::json!({
                "package": "checked-division-control",
                "path": ["operation", "divide"],
                "ordinal": 7,
            }))
            .expect("checked operation node");
        let marker = KaniUndefinedEvaluationMarker {
            line: 10,
            locus: locus.clone(),
            cause: KaniUndefinedEvaluationCause::ClauseUndefined,
        };
        let undefined = super::classify_kani_run_with_assertion_markers(
            false,
            Some(&failed),
            playback.clone(),
            Some(ObligationKind::Precondition),
            &[],
            &[marker],
        )
        .expect("the undefined report is readable");
        assert!(matches!(
            undefined.outcome,
            KaniRunOutcome::Falsified { .. }
        ));
        assert_eq!(
            undefined.undefined_evaluation,
            Some(KaniUndefinedEvaluationEvidence {
                locus,
                cause: KaniUndefinedEvaluationCause::ClauseUndefined,
            })
        );

        let ordinary = super::classify_kani_run_with_assertion_markers(
            false,
            Some(&failed),
            playback,
            Some(ObligationKind::Precondition),
            &[],
            &[KaniUndefinedEvaluationMarker {
                line: 11,
                locus: serde_json::from_value(serde_json::json!({
                    "package": "checked-division-control",
                    "path": ["operation", "divide"],
                    "ordinal": 7,
                }))
                .expect("checked node"),
                cause: KaniUndefinedEvaluationCause::ClauseUndefined,
            }],
        )
        .expect("the ordinary assertion report is readable");
        assert!(matches!(ordinary.outcome, KaniRunOutcome::Falsified { .. }));
        assert_eq!(ordinary.undefined_evaluation, None);
    }

    fn classify_kani_run(
        exited_successfully: bool,
        report: Option<&[u8]>,
        text: &str,
        kind: Option<ObligationKind>,
    ) -> Result<ClassifiedRun, KaniReportRefusal> {
        super::classify_kani_run(
            exited_successfully,
            report,
            select_counterexample(text, None),
            kind,
        )
    }

    fn classify(
        exited_successfully: bool,
        report: Option<&[u8]>,
        text: &str,
        kind: Option<ObligationKind>,
    ) -> KaniRunOutcome {
        classify_kani_run(exited_successfully, report, text, kind)
            .expect("a readable report")
            .outcome
    }

    /// Only a successful report with every cover satisfied is verified; each other shape of run
    /// settles on its own outcome or reason.
    #[trace("FR-017-AC-4", "FR-017-AC-5", "TC-027")]
    #[test]
    fn tc_027_run_classification_never_defaults_to_verified() {
        let verified = report("Success", &[PASSED, COVER_OK]);
        assert_eq!(
            classify(true, Some(&verified), COVER_PLAYBACK, None),
            KaniRunOutcome::Verified
        );
        // A contract whose requires are jointly unsatisfiable: every check but one is reachable,
        // and the cover after the contract call is not.
        assert_eq!(
            classify(
                true,
                Some(&report(
                    "Success",
                    &[PASSED, ("Unreachable", "assertion"), COVER_NO]
                )),
                "",
                None
            ),
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 0,
                total: 1
            }
        );
        assert_eq!(
            classify(
                true,
                Some(&report("Success", &[PASSED, COVER_OK, COVER_NO])),
                "",
                None
            ),
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 1,
                total: 2
            }
        );
        // The failure's counterexample is the assertion playback, not the cover playback.
        let falsified = report("Failure", &[("Failure", "assertion"), COVER_OK]);
        assert!(matches!(
            classify(false, Some(&falsified), &format!("{COVER_PLAYBACK}{ASSERTION_PLAYBACK}"), None),
            KaniRunOutcome::Falsified { counterexample }
                if counterexample.contains("Check for `assertion`") && !counterexample.contains("Check for `cover`")
        ));
        for (success, report, text, expected) in [
            (
                false,
                Some(falsified.clone()),
                COVER_PLAYBACK,
                KaniInconclusiveReason::FailedWithoutCounterexample,
            ),
            // A failed run with no failed property is not a counterexample, whatever it printed.
            (
                false,
                Some(report(
                    "Failure",
                    &[("Undetermined", "assertion"), COVER_OK],
                )),
                ASSERTION_PLAYBACK,
                KaniInconclusiveReason::FailedWithoutCounterexample,
            ),
            // No report and a failed exit: a build or launcher failure.
            (
                false,
                None,
                "error[E0308]: mismatched types",
                KaniInconclusiveReason::NoVerdict,
            ),
            // A report of success from a process that exited unsuccessfully is not success.
            (
                false,
                Some(verified.clone()),
                "",
                KaniInconclusiveReason::NoVerdict,
            ),
            (
                true,
                Some(report("Success", &[PASSED])),
                "",
                KaniInconclusiveReason::MissingCoverSummary,
            ),
            // CBMC's own out-of-memory abort writes no report and exits unsuccessfully, with zero
            // properties ever decided (IR-220): it is never falsified.
            (
                false,
                None,
                "Runtime Convert SSA: 15.3149s\nOut of memory\n\nCBMC failed with status 6\nVERIFICATION:- FAILED\n",
                KaniInconclusiveReason::NoVerdict,
            ),
        ] {
            assert_eq!(
                classify(success, report.as_deref(), text, None),
                KaniRunOutcome::Inconclusive { reason: expected },
                "{text}"
            );
        }
    }

    /// A report listing no successful check is inconclusive under `VacuousProof`, never verified,
    /// even with every cover satisfied.
    #[trace("FR-017-AC-61", "TC-027")]
    #[test]
    fn a_report_with_no_successful_check_is_inconclusive_not_verified_even_with_every_cover_satisfied()
     {
        let vacuous = report("Success", &[COVER_OK]);
        let result = classify_kani_run(true, Some(&vacuous), "", None).unwrap();
        assert_eq!(
            result.outcome,
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof
            },
            "zero successful checks must not be Verified merely because covers were satisfied"
        );
        assert_eq!(result.success_checks, 0);
        // Checks that are not successes do not count toward the proof. (A success report that lists
        // an undetermined or unknown check is refused instead; see `output::report`.)
        assert_eq!(
            classify(
                true,
                Some(&report(
                    "Success",
                    &[("Unreachable", "assertion"), COVER_OK]
                )),
                "",
                None
            ),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof
            },
        );
        // One successful check is enough for the cover to decide.
        let proved = classify_kani_run(
            true,
            Some(&report("Success", &[PASSED, PASSED, COVER_OK])),
            "",
            None,
        )
        .unwrap();
        assert_eq!(proved.outcome, KaniRunOutcome::Verified);
        assert_eq!(proved.success_checks, 2);
    }

    /// An exhausted unwind bound is inconclusive even when Kani prints a playback and a
    /// property also failed; a succeeded unwinding check is not a failure.
    #[trace("FR-017-AC-5", "TC-027")]
    #[test]
    fn tc_027_an_exhausted_unwind_bound_is_inconclusive_not_falsified() {
        let unwound = report(
            "Failure",
            &[
                ("Failure", "unwind"),
                ("Undetermined", "assertion"),
                ("Failure", "assertion"),
                COVER_OK,
            ],
        );
        assert_eq!(
            classify(
                false,
                Some(&unwound),
                &format!("{COVER_PLAYBACK}{ASSERTION_PLAYBACK}"),
                None
            ),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::UnwindBoundExhausted
            }
        );
        let listed = report("Success", &[("Success", "unwind"), PASSED, COVER_OK]);
        assert_eq!(
            classify(true, Some(&listed), COVER_PLAYBACK, None),
            KaniRunOutcome::Verified
        );
    }

    /// A run that exits successfully but exports no report, and every report this crate cannot
    /// read exactly, is a refusal rather than an outcome: the result is never
    /// `Inconclusive` by default.
    #[trace("FR-017-AC-18", "TC-027")]
    #[test]
    fn tc_027_an_unreadable_or_missing_report_is_refused_never_inconclusive() {
        assert_eq!(
            classify_kani_run(true, None, "VERIFICATION:- SUCCESSFUL", None),
            Err(KaniReportRefusal::Missing)
        );
        for exited in [true, false] {
            assert!(matches!(
                classify_kani_run(exited, Some(b"VERIFICATION:- SUCCESSFUL"), "", None),
                Err(KaniReportRefusal::Malformed { .. })
            ));
        }
    }
}

#[cfg(test)]
mod real_capture {
    use super::*;
    use crate::kani::output::playback::select_counterexample;
    use crate::kani::output::report::{KaniCheckClass, KaniCheckLocation, KaniCheckStatus};
    use ix_trace_rs::trace;

    fn classify_kani_run(
        exited_successfully: bool,
        report: Option<&[u8]>,
        text: &str,
        kind: Option<ObligationKind>,
    ) -> Result<ClassifiedRun, KaniReportRefusal> {
        super::classify_kani_run(
            exited_successfully,
            report,
            select_counterexample(text, None),
            kind,
        )
    }

    /// A real Kani capture of one `--exact` harness: the exported report, its stdout, and
    /// whether it exited successfully.
    struct Capture {
        report: &'static str,
        stdout: &'static str,
        exited_successfully: bool,
    }

    macro_rules! capture {
        ($name:literal) => {
            Capture {
                report: include_str!(concat!(
                    "../../../../tests/fixtures/kani-report/",
                    $name,
                    ".json"
                )),
                stdout: include_str!(concat!(
                    "../../../../tests/fixtures/kani-report/",
                    $name,
                    ".stdout"
                )),
                exited_successfully: include_str!(concat!(
                    "../../../../tests/fixtures/kani-report/",
                    $name,
                    ".exit"
                ))
                .trim()
                    == "0",
            }
        };
    }

    fn classified(capture: &Capture) -> KaniRunOutcome {
        classify_kani_run(
            capture.exited_successfully,
            Some(capture.report.as_bytes()),
            capture.stdout,
            None,
        )
        .expect("a real Kani report is readable")
        .outcome
    }

    fn report(capture: &Capture) -> KaniHarnessReport {
        KaniHarnessReport::parse(capture.report.as_bytes()).expect("a real Kani report is readable")
    }

    #[trace("FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_real_kani_success_with_a_satisfied_cover_is_verified() {
        let capture = capture!("verified-satisfied-cover");
        let parsed = report(&capture);
        assert_eq!(parsed.status, KaniHarnessStatus::Success);
        assert_eq!(parsed.property_successes(), 1);
        assert_eq!((parsed.covers_satisfied(), parsed.covers_total()), (1, 1));
        assert!(!parsed.failed_property() && !parsed.failed_unwinding());
        assert_eq!(classified(&capture), KaniRunOutcome::Verified);
    }

    #[trace("FR-017-AC-5", "FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_real_kani_failure_carries_the_assertion_playback_not_the_cover_one() {
        let capture = capture!("falsified-with-playback");
        let parsed = report(&capture);
        assert_eq!(parsed.status, KaniHarnessStatus::Failure);
        assert!(parsed.failed_property() && !parsed.failed_unwinding());
        assert_eq!((parsed.covers_satisfied(), parsed.covers_total()), (1, 1));
        assert!(matches!(
            classified(&capture),
            KaniRunOutcome::Falsified { counterexample }
                if counterexample.contains("Check for `assertion`")
                    && !counterexample.contains("Check for `cover`")
                    && counterexample.contains("assertion failed: x < 5")
        ));
    }

    #[trace("FR-017-AC-5", "FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_real_kani_unwinding_failure_is_inconclusive_not_falsified() {
        let capture = capture!("unwind-exhausted");
        let parsed = report(&capture);
        assert_eq!(parsed.status, KaniHarnessStatus::Failure);
        assert!(parsed.failed_unwinding());
        assert!(
            !parsed.failed_property(),
            "the undetermined checks are not failures"
        );
        assert_eq!(
            classified(&capture),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::UnwindBoundExhausted
            }
        );
    }

    /// Kani reports a harness whose every check is unreachable as a success with zero successful
    /// checks, so it is vacuous before its cover is consulted.
    #[trace("FR-017-AC-12", "FR-017-AC-61", "TC-027")]
    #[test]
    fn tc_027_real_kani_a_run_with_no_successful_check_is_a_vacuous_proof() {
        let capture = capture!("vacuous-cover");
        let parsed = report(&capture);
        assert_eq!(parsed.status, KaniHarnessStatus::Success);
        assert_eq!(parsed.property_successes(), 0);
        assert_eq!((parsed.covers_satisfied(), parsed.covers_total()), (0, 1));
        assert_eq!(
            classified(&capture),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof
            }
        );
    }

    #[trace("FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_real_kani_partly_satisfied_covers_are_cover_unsatisfied() {
        let capture = capture!("partial-cover");
        let parsed = report(&capture);
        assert_eq!((parsed.covers_satisfied(), parsed.covers_total()), (1, 2));
        assert_eq!(
            classified(&capture),
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 1,
                total: 2
            }
        );
    }

    #[trace("FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_real_kani_success_without_a_cover_is_inconclusive() {
        let capture = capture!("no-cover");
        assert_eq!(report(&capture).covers_total(), 0);
        assert_eq!(
            classified(&capture),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::MissingCoverSummary
            }
        );
    }

    /// A run's verdict is the report's, whatever the console says: the success banner printed
    /// beside a failing report decides nothing.
    #[trace("FR-017-AC-4", "FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_the_console_banner_never_decides_the_verdict() {
        let capture = capture!("falsified-with-playback");
        let outcome = classify_kani_run(
            false,
            Some(capture.report.as_bytes()),
            "VERIFICATION:- SUCCESSFUL",
            None,
        )
        .expect("readable")
        .outcome;
        assert_eq!(
            outcome,
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::FailedWithoutCounterexample
            }
        );
        let verified = capture!("verified-satisfied-cover");
        let outcome = classify_kani_run(
            true,
            Some(verified.report.as_bytes()),
            "VERIFICATION:- FAILED",
            None,
        )
        .expect("readable")
        .outcome;
        assert_eq!(outcome, KaniRunOutcome::Verified);
    }

    fn mutated(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut report: serde_json::Value =
            serde_json::from_str(capture!("verified-satisfied-cover").report).unwrap();
        edit(&mut report);
        serde_json::to_vec(&report).unwrap()
    }

    /// A report that differs from the schema this module reads is refused with its own typed
    /// cause and never classified.
    #[trace("FR-017-AC-18", "TC-027")]
    #[test]
    fn tc_027_a_report_that_changed_shape_is_refused_not_classified() {
        let version = mutated(|report| report["metadata"]["version"] = "2.0".into());
        assert_eq!(
            KaniHarnessReport::parse(&version),
            Err(KaniReportRefusal::UnsupportedVersion {
                found: "2.0".to_owned()
            })
        );
        let status = mutated(|report| {
            report["verification_results"]["results"][0]["checks"][0]["status"] = "Proved".into();
        });
        assert!(matches!(
            KaniHarnessReport::parse(&status),
            Err(KaniReportRefusal::Malformed { .. })
        ));
        let harness_status = mutated(|report| {
            report["verification_results"]["results"][0]["status"] = "Timeout".into();
        });
        assert!(matches!(
            KaniHarnessReport::parse(&harness_status),
            Err(KaniReportRefusal::Malformed { .. })
        ));
        let renamed = mutated(|report| {
            let results = report["verification_results"].take();
            report["verification"] = results;
            report
                .as_object_mut()
                .unwrap()
                .remove("verification_results");
        });
        assert!(matches!(
            KaniHarnessReport::parse(&renamed),
            Err(KaniReportRefusal::Malformed { .. })
        ));
        assert!(matches!(
            KaniHarnessReport::parse(b"VERIFICATION:- SUCCESSFUL"),
            Err(KaniReportRefusal::Malformed { .. })
        ));
        for refusal in [&version, &status, &harness_status, &renamed] {
            let refused = classify_kani_run(true, Some(refusal), "VERIFICATION:- SUCCESSFUL", None);
            assert!(refused.is_err(), "a refused report is never a verdict");
        }
    }

    /// A report holding any number of harness results but one is refused: a run selects one
    /// `--exact` harness, so another count means the selection or the report is not what was
    /// asked for.
    #[trace("FR-017-AC-18", "TC-027")]
    #[test]
    fn tc_027_a_report_without_exactly_one_harness_is_refused() {
        let none = mutated(|report| {
            report["verification_results"]["results"] = serde_json::json!([]);
        });
        assert_eq!(
            KaniHarnessReport::parse(&none),
            Err(KaniReportRefusal::HarnessCount { found: 0 })
        );
        let two = mutated(|report| {
            let first = report["verification_results"]["results"][0].clone();
            report["verification_results"]["results"]
                .as_array_mut()
                .unwrap()
                .push(first);
        });
        assert_eq!(
            KaniHarnessReport::parse(&two),
            Err(KaniReportRefusal::HarnessCount { found: 2 })
        );
    }

    /// A report whose harness says success but which lists a check that failed, errored, was
    /// undetermined or unknown, or an unwinding assertion that failed, contradicts itself and is
    /// refused with its own cause, for every obligation kind. It is never `Verified`.
    #[trace("FR-017-AC-4", "FR-017-AC-18", "TC-027")]
    #[test]
    fn tc_027_a_success_report_listing_a_failed_check_is_refused_never_verified() {
        for status in ["Failure", "Error", "Undetermined", "Unknown"] {
            for category in ["assertion", "unwind", "cover"] {
                let report = mutated(|report| {
                    let checks = &mut report["verification_results"]["results"][0]["checks"];
                    let last = checks.as_array().unwrap().len() - 1;
                    checks[last]["status"] = status.into();
                    checks[last]["category"] = category.into();
                });
                let found = KaniHarnessReport::parse(&report);
                assert!(
                    matches!(found, Err(KaniReportRefusal::Inconsistent { .. })),
                    "{category} {status}: {found:?}"
                );
                for kind in [None, Some(ObligationKind::Precondition)] {
                    let run = classify_kani_run(true, Some(&report), "", kind);
                    assert!(
                        matches!(run, Err(KaniReportRefusal::Inconsistent { .. })),
                        "{category} {status} {kind:?}: {run:?}"
                    );
                }
            }
        }
        let held = mutated(|_| {});
        assert!(KaniHarnessReport::parse(&held).is_ok());
    }

    /// The per-check view of a real run names every check with its id, class, source location and
    /// status, so a consumer can attribute each successful check to a source line.
    #[trace("FR-017-AC-20", "TC-027")]
    #[test]
    fn tc_027_real_kani_the_per_check_view_carries_id_class_location_and_status() {
        let capture = capture!("falsified-with-playback");
        let run = classify_kani_run(
            capture.exited_successfully,
            Some(capture.report.as_bytes()),
            capture.stdout,
            None,
        )
        .unwrap();
        let at = |line| KaniCheckLocation {
            file: "src/lib.rs".to_owned(),
            line: Some(line),
        };
        assert_eq!(
            run.checks,
            [
                KaniCheckResult {
                    id: 1,
                    class: KaniCheckClass::Cover,
                    location: at(15),
                    status: KaniCheckStatus::Satisfied,
                },
                KaniCheckResult {
                    id: 2,
                    class: KaniCheckClass::from("assertion".to_owned()),
                    location: at(16),
                    status: KaniCheckStatus::Failure,
                },
            ]
        );
        let unwound = capture!("unwind-exhausted");
        let run = classify_kani_run(
            unwound.exited_successfully,
            Some(unwound.report.as_bytes()),
            unwound.stdout,
            None,
        )
        .unwrap();
        assert!(
            run.checks
                .iter()
                .any(|check| check.class == KaniCheckClass::Unwind
                    && check.status == KaniCheckStatus::Failure
                    && check.location.line == Some(24))
        );
    }

    /// A location Kani leaves unknown has no line; a line that is neither a number nor Kani's
    /// word for none is a malformed report, not a dropped location.
    #[trace("FR-017-AC-20", "TC-027")]
    #[test]
    fn tc_027_an_unknown_line_is_none_and_a_non_numeric_line_is_refused() {
        let unknown = mutated(|report| {
            report["verification_results"]["results"][0]["checks"][0]["location"]["line"] =
                "unknown".into();
        });
        let parsed = KaniHarnessReport::parse(&unknown).unwrap();
        assert_eq!(parsed.checks[0].location.line, None);
        let bad = mutated(|report| {
            report["verification_results"]["results"][0]["checks"][0]["location"]["line"] =
                "12a".into();
        });
        assert!(matches!(
            KaniHarnessReport::parse(&bad),
            Err(KaniReportRefusal::Malformed { .. })
        ));
        let no_location = mutated(|report| {
            report["verification_results"]["results"][0]["checks"][0]
                .as_object_mut()
                .unwrap()
                .remove("location");
        });
        assert!(matches!(
            KaniHarnessReport::parse(&no_location),
            Err(KaniReportRefusal::Malformed { .. })
        ));
    }

    /// A check category outside the two this module names is a property: an unknown category must
    /// still count against a proof, never be dropped.
    #[trace("FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_an_unnamed_check_category_is_a_property() {
        let report = mutated(|report| {
            report["verification_results"]["results"][0]["checks"][0]["category"] =
                "pointer_dereference".into();
            report["verification_results"]["results"][0]["checks"][0]["status"] = "Failure".into();
            report["verification_results"]["results"][0]["status"] = "Failure".into();
        });
        let parsed = KaniHarnessReport::parse(&report).unwrap();
        assert!(parsed.failed_property());
        assert_eq!(
            parsed.checks[0].class,
            KaniCheckClass::from("pointer_dereference".to_owned())
        );
    }
}
