//! The terminal-value maps of a Kani run (FR-029) and of a Contract IR outcome (FR-030): one
//! total `match` each, from [`KaniExecutionEvidence`] or an IR [`KaniOutcome`], paired with the
//! settlement of its counterexample's replay, to FSL's FR-331 terminal value.
//!
//! The map is total over the pair, not over the outcome alone: a falsified run is a refutation
//! only once its replay reproduces it. This module defines the replay settlement as the typed
//! input the map reads, built from `fsl-replay` types only; `replay/` owns the conversion from
//! its own errors and from FSL's result into it, so `kani/` imports nothing from `replay/`
//! (AD-004). The value's category is [`TerminalValue::category`] and nothing else (AD-003 E-9):
//! no `proof_category` function exists here.

use filament_codegen_core::core::fsl_replay::{
    FrameReplayResult, OperatorParityResult, Refinement, ReplayRefusal, StateClauseReplayResult,
    Std001Code,
};
use filament_contract_ir::kani::{
    KaniCancellationSource, KaniOutcome, KaniOutcomeError, KaniOutcomeKind,
};
use filament_exact::CancelCause;
use filament_semantic_value::catalog::Category;
use fsl_foundation::Code;
use fsl_replay_base::{
    outcome::call_site_refusal::CallSiteRefusal,
    proof_result::{
        Certification, DeclineCode, InconclusiveCause, ProofBasis, ProofRefusalCause,
        TerminalValue, UnavailabilityCause,
    },
    result::{terminal_data::IncompleteCause, DisagreementCause, ReplayResult, WitnessSettlement},
};
use ix_trace_rs::implements;

use crate::kani::classify::{
    KaniInconclusiveReason, KaniPremiseStopEvidence, KaniPremiseStopPlayback, KaniRunOutcome,
    ProofStrength,
};
use crate::kani::output::report::KaniFailureCause;
use crate::kani::run::execute::KaniExecutionEvidence;

/// The settlement of a falsified run's replay, read as one of the six readings FR-029 states.
/// The driver builds it from the replay path's result or error; [`run_terminal_value`] reads it.
#[derive(Debug)]
pub enum ReplaySettlement<'a> {
    /// The replay settled `ReproducedWithEvaluatedWitness` in the `violation` category: the
    /// counterexample is a refutation.
    Reproduced,
    /// The replay settled `Inconclusive`, with FSL's typed cause.
    Disagreement(DisagreementCause),
    /// FSL's `replay`, `replay_frame` or `replay_state_clause` entry returned a refusal. A
    /// fault is `Failed`; any other refusal is `Inconclusive` carrying its catalog code.
    Refused(&'a ReplayRefusal),
    /// A refusal of the replay setup on data, reached after the run was falsified, that is not a
    /// `ReplayRefusal`: a non-fault `CallSiteRefusal` or a `DependencyLockError::Input`. The code
    /// is the one FSL's refusal value supplied.
    SetupRefused(Code),
    /// An internal fault of FSL's call-site facade (`CallSiteRefusal::Fault`).
    Fault,
    /// A failure this repository raised that carries no FSL catalog code: the replay could not
    /// be built or read, its result cannot be read as a reproduction or a disagreement, the
    /// playback lacks a state field or lies outside its declared range, or the operation has a
    /// shape the state-clause replay does not support (FR-029-AC-16), or a decoded collection
    /// precondition totality falsification awaiting independent native evaluation (FR-029-AC-11).
    /// None is a FSL data refusal,
    /// so none is `Incomplete` or `Inconclusive(ReplayRefused)`.
    CgDefect,
}

impl<'a> From<&'a CallSiteRefusal> for ReplaySettlement<'a> {
    fn from(refusal: &'a CallSiteRefusal) -> Self {
        match refusal {
            CallSiteRefusal::Fault(_) => Self::Fault,
            CallSiteRefusal::Compile { .. }
            | CallSiteRefusal::ModelIntake { .. }
            | CallSiteRefusal::DependencyInput(_)
            | CallSiteRefusal::Import { .. }
            | CallSiteRefusal::Dependency { .. }
            | CallSiteRefusal::UnknownFunction { .. }
            | CallSiteRefusal::UnknownOperation { .. }
            | CallSiteRefusal::NotAnOperationOwner { .. }
            | CallSiteRefusal::AmbiguousOperation { .. }
            | CallSiteRefusal::UnknownClause { .. }
            | CallSiteRefusal::UnknownField { .. }
            | CallSiteRefusal::UnknownPopulation { .. }
            | CallSiteRefusal::UnknownImport { .. }
            | CallSiteRefusal::UnknownImportedFunction { .. }
            | CallSiteRefusal::NotImportable { .. } => Self::SetupRefused(refusal.code()),
        }
    }
}

impl<'a> From<&'a StateClauseReplayResult> for ReplaySettlement<'a> {
    #[implements("FR-029-AC-16")]
    fn from(result: &'a StateClauseReplayResult) -> Self {
        Self::from(result.result())
    }
}

impl<'a> From<&'a FrameReplayResult> for ReplaySettlement<'a> {
    #[implements("FR-029-AC-16")]
    fn from(result: &'a FrameReplayResult) -> Self {
        Self::from(result.result())
    }
}

impl<'a> From<&'a ReplayResult> for ReplaySettlement<'a> {
    #[implements("FR-029-AC-8", "FR-029-AC-16")]
    fn from(result: &'a ReplayResult) -> Self {
        match result {
            ReplayResult::Witness(arm) => {
                match (arm.settlement(), arm.category(), arm.disagreement()) {
                    (WitnessSettlement::ReproducedWithEvaluatedWitness, Category::Violation, _) => {
                        Self::Reproduced
                    }
                    (WitnessSettlement::Inconclusive, _, Some(cause)) => {
                        Self::Disagreement(preserve_disagreement(cause))
                    }
                    (WitnessSettlement::Inconclusive, _, None)
                    | (WitnessSettlement::ReproducedWithEvaluatedWitness, _, _) => Self::CgDefect,
                }
            }
            ReplayResult::Input(_)
            | ReplayResult::ObservedTemporal(_)
            | ReplayResult::ModelGraph(_)
            | ReplayResult::ProtocolAnalysis(_)
            | ReplayResult::Hybrid(_) => Self::CgDefect,
        }
    }
}

fn preserve_disagreement(cause: &DisagreementCause) -> DisagreementCause {
    match cause {
        DisagreementCause::Failure {
            expected,
            recomputed,
        } => DisagreementCause::Failure {
            expected: expected.clone(),
            recomputed: recomputed.clone(),
        },
        DisagreementCause::Verdicts { proved, replayed } => DisagreementCause::Verdicts {
            proved: *proved,
            replayed: *replayed,
        },
        DisagreementCause::NoValue { proved, replayed } => DisagreementCause::NoValue {
            proved: *proved,
            replayed: *replayed,
        },
        DisagreementCause::Witness {
            proved,
            replayed,
            given,
            derived,
            failure,
        } => DisagreementCause::Witness {
            proved: *proved,
            replayed: *replayed,
            given: given.clone(),
            derived: derived.clone(),
            failure: failure.clone(),
        },
        DisagreementCause::HybridTrace(disagreement) => {
            DisagreementCause::HybridTrace(disagreement.clone())
        }
    }
}
impl ProofStrength {
    /// The FSL refinement state a bounded-shadow strength is evidence of (FR-029-AC-17), or
    /// `None` for `production_proved`, which keeps the ordinary production map and is never
    /// composite shadow evidence. One match with no wildcard arm: a new strength does not compile
    /// until it has a row (FR-029-AC-22). The state is the label only; the ceiling a stopped
    /// refinement reached stays in that run's own evidence (FR-028-AC-24).
    #[must_use]
    pub const fn parity_refinement(self) -> Option<Refinement> {
        match self {
            Self::ProductionProved => None,
            Self::ShadowProvedRefinementExhaustive => Some(Refinement::Exhausted),
            Self::ShadowProvedRefinementSampled | Self::ShadowProvedRefinementNotRun => {
                Some(Refinement::NotExhausted)
            }
            Self::ShadowProvedRefinementInconclusive => Some(Refinement::CeilingReached),
            Self::RefinementFailed => Some(Refinement::Disagreed),
        }
    }
}

/// A refused terminal conversion: invalid pairing or rejected IR cancellation construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminalPairError {
    /// A falsified outcome with no replay settlement: nothing says whether the counterexample
    /// reproduces.
    MissingSettlement,
    /// An outcome other than falsified with a replay settlement: only a counterexample is
    /// replayed.
    UnexpectedSettlement,
    /// A proved IR outcome lacks its retained nonzero check count.
    MissingProvedCount,
    /// IR's nonzero proof count exceeds FSL's `u32` terminal count.
    ProvedCountOutOfRange {
        /// The retained count that cannot fit FSL's terminal value.
        success_checks: usize,
    },
    /// The owning IR constructor refused cancellation execution evidence.
    InvalidCancellation(KaniOutcomeError),
    /// A stopped premise must be consumed through the Codegen-local typed terminal case.
    PremiseStopRequiresTypedTerminal,
    /// A stop marker lacks its checked locus, generated facts or decoded concrete inputs.
    IncompletePremiseStopEvidence,
}

impl std::fmt::Display for TerminalPairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSettlement => {
                f.write_str("a falsified run needs the settlement of its counterexample's replay")
            }
            Self::InvalidCancellation(error) => std::fmt::Display::fmt(error, f),
            Self::PremiseStopRequiresTypedTerminal => {
                f.write_str("a stopped premise has a Codegen-local terminal value")
            }
            Self::IncompletePremiseStopEvidence => {
                f.write_str("a stopped premise lacks checked inputs required for FSL evaluation")
            }
            Self::UnexpectedSettlement => {
                f.write_str("only a falsified run carries a replay settlement")
            }
            Self::MissingProvedCount => f.write_str("IR proof has no retained check count"),
            Self::ProvedCountOutOfRange { success_checks } => {
                write!(
                    f,
                    "IR proof check count {success_checks} exceeds FSL's u32 limit"
                )
            }
        }
    }
}

/// Codegen's terminal result, preserving a stopped premise for the FSL A8 evaluator.
#[derive(Debug)]
pub enum KaniTerminalValue {
    /// The ordinary FR-331 terminal map for every non-premise-stop outcome.
    Contract(TerminalValue),
    /// A generated premise stopped and must be evaluated by FSL using these exact facts/inputs.
    PremiseStopped {
        /// Typed stop kind, checked locus, assumptions and bounded decoded playback.
        evidence: KaniPremiseStopEvidence,
        /// Symbolic argument bounds recorded for this harness generation.
        generation_bounds: Vec<crate::kani::identity::SymbolicArgumentBounds>,
    },
}

/// The terminal map used by A8 to consume every Kani outcome.
///
/// A stopped premise is a distinct Codegen-local value. FSL A8 evaluates its rule using the
/// sealed assumption facts and decoded concrete inputs in the evidence; it is never collapsed
/// into `Failed` or a generic incomplete result.
pub fn kani_run_terminal_value(
    evidence: &KaniExecutionEvidence,
    settlement: Option<ReplaySettlement<'_>>,
) -> Result<KaniTerminalValue, TerminalPairError> {
    if let KaniRunOutcome::Inconclusive {
        reason: KaniInconclusiveReason::PremiseStopped { evidence: stop },
    } = &evidence.outcome
    {
        if stop.marker.locus.is_none()
            || stop.marker.generation_facts.is_none()
            || !matches!(stop.playback, KaniPremiseStopPlayback::Decoded(_))
        {
            return Err(TerminalPairError::IncompletePremiseStopEvidence);
        }
        if settlement.is_some() {
            return Err(TerminalPairError::UnexpectedSettlement);
        }
        return Ok(KaniTerminalValue::PremiseStopped {
            evidence: stop.clone(),
            generation_bounds: evidence.symbolic_arguments.clone(),
        });
    }
    run_terminal_value(evidence, settlement).map(KaniTerminalValue::Contract)
}

impl std::error::Error for TerminalPairError {}

/// Maps one run's evidence and, for a falsified outcome, its replay settlement to FSL's
/// terminal value (FR-029). Outcome, SUCCESS count and CBMC cause come from the same evidence.
/// A resource cause affects only failure-without-counterexample; diagnostics are not read.
///
/// A verified result is uncertified because Kani is not an independent checker. A zero-check
/// verified result, a vacuous proof and a cover-unsatisfied run map directly to an inconclusive
/// value with no proof basis or certification; no outcome maps to `Tested`.
///
/// # Errors
///
/// [`TerminalPairError`] when a falsified outcome has no settlement, or another outcome has one.
#[implements("FR-029-AC-1", "FR-029-AC-2", "FR-029-AC-25")]
pub fn run_terminal_value(
    evidence: &KaniExecutionEvidence,
    settlement: Option<ReplaySettlement<'_>>,
) -> Result<TerminalValue, TerminalPairError> {
    use KaniInconclusiveReason as Reason;
    use KaniRunOutcome::{Cancelled, CoverUnsatisfied, Falsified, Inconclusive, Verified};
    if matches!(
        &evidence.outcome,
        Inconclusive {
            reason: Reason::PremiseStopped { .. }
        }
    ) {
        return Err(TerminalPairError::PremiseStopRequiresTypedTerminal);
    }
    Ok(match (&evidence.outcome, settlement) {
        (Verified, None) if evidence.success_checks == 0 => {
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
        }
        (Verified, None) => TerminalValue::Proved {
            basis: ProofBasis::Checks {
                success_checks: evidence.success_checks,
            },
            certification: Certification::Uncertified,
        },
        (CoverUnsatisfied { .. }, None) => {
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
        }
        (
            Inconclusive {
                reason: Reason::VacuousProof,
            },
            None,
        ) => TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof),
        (
            Inconclusive {
                reason: Reason::TimedOut,
            },
            None,
        ) => TerminalValue::Incomplete(IncompleteCause::TimedOut),
        (
            Inconclusive {
                reason: Reason::UnwindBoundExhausted,
            },
            None,
        ) => TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
        (
            Inconclusive {
                reason: Reason::MemoryExhausted,
            },
            None,
        ) => TerminalValue::Incomplete(IncompleteCause::ResourceExhausted),
        (
            Inconclusive {
                reason: Reason::NoVerdict | Reason::MissingCoverSummary | Reason::WitnessDisagreed,
            },
            None,
        ) => TerminalValue::Failed,
        (
            Inconclusive {
                reason: Reason::PremiseStopped { .. },
            },
            None,
        ) => return Err(TerminalPairError::PremiseStopRequiresTypedTerminal),
        (
            Inconclusive {
                reason: Reason::FailedWithoutCounterexample,
            },
            None,
        ) => match evidence.failure_cause.as_ref() {
            Some(KaniFailureCause::OutOfMemory) => {
                TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
            }
            Some(KaniFailureCause::Timeout) => TerminalValue::Incomplete(IncompleteCause::TimedOut),
            None
            | Some(KaniFailureCause::PropertiesFailed)
            | Some(KaniFailureCause::ExitCode { .. })
            | Some(KaniFailureCause::Unknown { .. }) => TerminalValue::Failed,
        },
        (Cancelled { source }, None) => cancelled_value(*source),
        (Falsified { .. }, Some(settlement)) => settled(settlement),
        (Falsified { .. }, None) => return Err(TerminalPairError::MissingSettlement),
        (Verified | CoverUnsatisfied { .. } | Inconclusive { .. } | Cancelled { .. }, Some(_)) => {
            return Err(TerminalPairError::UnexpectedSettlement);
        }
    })
}

/// Maps one Contract IR [`KaniOutcome`] that arrived from Contract IR, using its retained
/// SUCCESS-check count and, for a `Counterexample`, its replay settlement, to FSL's terminal
/// value (FR-030).
///
/// This is not applied to an outcome derived from a run this repository executed: that run's
/// value is [`run_terminal_value`]'s (FR-030 precedence). The map reads the kind, and the `code`
/// only for `Unavailable` and `Inconclusive`, plus the `Declined` kinds, whose code is carried
/// as the STD-001 code IR issued: [`DeclineCode::Std001`], never respelled as a FSL catalog
/// code and never checked for registration (FSL records no issuer and refuses no unregistered
/// code). It never reads `source_id` or `context`. A vacuous outcome has no proof fields, and no
/// outcome maps to `Tested`.
///
/// # Errors
///
/// [`TerminalPairError`] when a `Counterexample` has no settlement, another kind has one,
/// a proved outcome has no retained count, or the retained proof count exceeds FSL's `u32` range.
#[implements("FR-030-AC-4", "FR-030-AC-5", "FR-030-AC-18")]
pub fn ir_outcome_terminal_value(
    outcome: &KaniOutcome,
    settlement: Option<ReplaySettlement<'_>>,
) -> Result<TerminalValue, TerminalPairError> {
    use KaniOutcomeKind as Kind;
    let declined = |cause| TerminalValue::Declined {
        cause,
        code: DeclineCode::Std001(outcome.code()),
    };
    Ok(match (&outcome.kind(), settlement) {
        (Kind::Proved, None) => {
            let retained_count = outcome
                .success_checks()
                .ok_or(TerminalPairError::MissingProvedCount)?;
            let success_checks = u32::try_from(retained_count).map_err(|_| {
                TerminalPairError::ProvedCountOutOfRange {
                    success_checks: retained_count,
                }
            })?;
            TerminalValue::Proved {
                basis: ProofBasis::Checks { success_checks },
                certification: Certification::Uncertified,
            }
        }
        (Kind::Counterexample, Some(settlement)) => settled(settlement),
        (Kind::Counterexample, None) => return Err(TerminalPairError::MissingSettlement),
        (Kind::Refused, None) => declined(ProofRefusalCause::Refused),
        (Kind::InvalidInput, None) => declined(ProofRefusalCause::InvalidInput),
        (Kind::IncompleteInput, None) => declined(ProofRefusalCause::IncompleteInput),
        (Kind::Unavailable, None) if outcome.code() == Std001Code::KANI_CHECKER_ABSENT => {
            TerminalValue::Unsupported(UnavailabilityCause::SolverAbsent)
        }
        // IR admits `kani_backend_absent` here. The fallback keeps this match exhaustive.
        (Kind::Unavailable, None) => TerminalValue::Unsupported(UnavailabilityCause::BackendAbsent),
        (Kind::TimedOut, None) => TerminalValue::Incomplete(IncompleteCause::TimedOut),
        (Kind::ResourceExhausted, None) => {
            TerminalValue::Incomplete(IncompleteCause::ResourceExhausted)
        }
        (Kind::Cancelled { source }, None) => cancelled_value(*source),
        (Kind::Inconclusive, None) if outcome.code() == Std001Code::KANI_VACUOUS_PROOF => {
            TerminalValue::Inconclusive(InconclusiveCause::KaniVacuousProof)
        }
        (Kind::Inconclusive, None) => TerminalValue::Failed,
        (
            Kind::Proved
            | Kind::Refused
            | Kind::InvalidInput
            | Kind::IncompleteInput
            | Kind::Unavailable
            | Kind::TimedOut
            | Kind::ResourceExhausted
            | Kind::Cancelled { .. }
            | Kind::Inconclusive,
            Some(_),
        ) => return Err(TerminalPairError::UnexpectedSettlement),
    })
}

/// The settlement of a routed scalar counterexample's operator-level replay (FR-032-AC-20).
///
/// A distinct input of the scalar pair functions, not a variant of [`ReplaySettlement`]: the
/// scalar route proves lowering parity, never a source refutation, so `Reproduced` and
/// `Inconclusive(ReplayParity)` are unrepresentable here. `replay/` builds the value. Neither
/// scalar pair function checks that a settlement belongs to the paired obligation: the driver
/// is the trusted pairing authority.
#[derive(Debug)]
pub enum ScalarSettlement<'a> {
    /// The genuine FSL operator-parity result of the driver's replay.
    Parity(&'a OperatorParityResult),
    /// A failure CG raised on a supported scalar family (FR-032-AC-24): read as `Failed`.
    CgDefect,
}

/// The value of a scalar settlement: FSL owns every `Parity` value (FR-032-AC-21).
#[deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]
fn scalar_settled(settlement: ScalarSettlement<'_>) -> TerminalValue {
    match settlement {
        ScalarSettlement::Parity(result) => match result {
            OperatorParityResult::Diverged { .. } => result.terminal_value(),
            OperatorParityResult::Agrees { .. } => result.terminal_value(),
            OperatorParityResult::GeneratedFault(_) => result.terminal_value(),
            OperatorParityResult::RefusedInput(_) => result.terminal_value(),
            OperatorParityResult::Incomplete(_) => result.terminal_value(),
            OperatorParityResult::Refused(_) => result.terminal_value(),
        },
        ScalarSettlement::CgDefect => TerminalValue::Failed,
    }
}

/// [`run_terminal_value`] for a routed scalar run (FR-032-AC-22): a `Falsified` run with a
/// settlement reads as the settlement's value; any other outcome with a settlement is refused,
/// and an outcome with none gives the ordinary entry point's value.
///
/// The settlement is not checked to belong to this evidence's obligation: the driver is the
/// trusted pairing authority.
///
/// # Errors
///
/// [`TerminalPairError`] when a falsified run has no settlement, or another outcome has one.
pub fn scalar_run_terminal_value(
    evidence: &KaniExecutionEvidence,
    settlement: Option<ScalarSettlement<'_>>,
) -> Result<TerminalValue, TerminalPairError> {
    match settlement {
        None => run_terminal_value(evidence, None),
        Some(settlement) => match evidence.outcome {
            KaniRunOutcome::Falsified { .. } => Ok(scalar_settled(settlement)),
            KaniRunOutcome::Verified
            | KaniRunOutcome::CoverUnsatisfied { .. }
            | KaniRunOutcome::Inconclusive { .. }
            | KaniRunOutcome::Cancelled { .. } => Err(TerminalPairError::UnexpectedSettlement),
        },
    }
}

/// [`ir_outcome_terminal_value`] for a routed scalar outcome (FR-032-AC-22); the same shape as
/// [`scalar_run_terminal_value`] over a `Counterexample` outcome.
///
/// The settlement is not checked to belong to this outcome's obligation: the driver is the
/// trusted pairing authority.
///
/// # Errors
///
/// [`TerminalPairError`] when a `Counterexample` has no settlement, another kind has one, or
/// the ordinary entry point refuses.
pub fn scalar_ir_outcome_terminal_value(
    outcome: &KaniOutcome,
    settlement: Option<ScalarSettlement<'_>>,
) -> Result<TerminalValue, TerminalPairError> {
    match settlement {
        None => ir_outcome_terminal_value(outcome, None),
        Some(settlement) => match outcome.kind() {
            KaniOutcomeKind::Counterexample => Ok(scalar_settled(settlement)),
            KaniOutcomeKind::Proved
            | KaniOutcomeKind::Refused
            | KaniOutcomeKind::InvalidInput
            | KaniOutcomeKind::IncompleteInput
            | KaniOutcomeKind::Unavailable
            | KaniOutcomeKind::TimedOut
            | KaniOutcomeKind::ResourceExhausted
            | KaniOutcomeKind::Cancelled { .. }
            | KaniOutcomeKind::Inconclusive => Err(TerminalPairError::UnexpectedSettlement),
        },
    }
}

/// The value of a falsified run under `settlement`: `Refuted` only for a reproduced replay.
fn settled(settlement: ReplaySettlement<'_>) -> TerminalValue {
    match settlement {
        ReplaySettlement::Reproduced => TerminalValue::Refuted,
        ReplaySettlement::Disagreement(cause) => {
            TerminalValue::Inconclusive(InconclusiveCause::ReplayParity(cause))
        }
        ReplaySettlement::Refused(refusal) => match refusal {
            ReplayRefusal::Fault(_)
            | ReplayRefusal::Admission(
                fsl_semantics_model::model::observation::AdmissionFailure::Fault(_),
            ) => TerminalValue::Failed,
            _ => TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(refusal.code())),
        },
        ReplaySettlement::SetupRefused(code) => {
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(code))
        }
        ReplaySettlement::Fault | ReplaySettlement::CgDefect => TerminalValue::Failed,
    }
}

/// Convert only the source recorded by the owning IR cancellation carrier.
fn cancelled_value(source: KaniCancellationSource) -> TerminalValue {
    let source = match source {
        KaniCancellationSource::Requested => CancelCause::Requested,
        KaniCancellationSource::Deadline => CancelCause::Deadline,
    };
    TerminalValue::Incomplete(IncompleteCause::Cancelled { source })
}

impl KaniExecutionEvidence {
    /// Construct and map the IR cancellation of this settled execution (FR-040).
    ///
    /// Non-cancelled evidence returns `None` and retains FR-029's ordinary map. Both returned
    /// values retain the launcher's stored source; this entry never reads the caller's handle.
    ///
    /// # Errors
    ///
    /// The owning IR constructor's refusal, or the FR-030 pair refusal.
    pub fn cancellation_terminal_value(
        &self,
    ) -> Result<
        Option<(KaniOutcome, fsl_replay_base::proof_result::TerminalValue)>,
        TerminalPairError,
    > {
        let KaniRunOutcome::Cancelled { source } = self.outcome else {
            return Ok(None);
        };
        let outcome = KaniOutcome::non_success(
            KaniOutcomeKind::Cancelled { source },
            filament_contract_model::std001_code!("kani_cancelled"),
            &self.harness_path,
            &self.launcher_path,
        )
        .map_err(TerminalPairError::InvalidCancellation)?;
        let terminal = ir_outcome_terminal_value(&outcome, None)?;
        Ok(Some((outcome, terminal)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-029-AC-16", "TC-035")]
    #[test]
    fn model_package_refusal_retains_the_replay_refused_terminal_category() {
        let refusal = ReplayRefusal::DomainPackages(Box::new(
            fsl_semantics_model::model::normalize::ModelRefusal::type_mismatch(
                "observed".to_owned(),
                "declared".to_owned(),
            ),
        ));
        let expected_code = refusal.code();
        let terminal = settled(ReplaySettlement::Refused(&refusal));
        assert_eq!(terminal.category(), Category::Inconclusive);
        assert!(matches!(
            terminal,
            TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(code))
                if code == expected_code
        ));
    }
}

// Method-qualified state search shares the existing subsystem boundary.
pub mod constrained;
// The pre-launch tractability refusal of the general integer scalar route (FR-056-AC-15).
pub mod tractable;
