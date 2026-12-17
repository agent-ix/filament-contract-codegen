//! Typed handoff between Codegen's replay adapters and Driver's E-9 executor.

use fsl_model_intake::ModelPackageInput;
use fsl_replay::{FrameReplayResult, ReplayRefusal, ReplayRequestWire, StateClauseReplayResult};
use fsl_replay_base::{
    bounds::ReplayLimits,
    result::{ReplayResult, StateClauseCounterexample},
    witness::{FrameCounterexample, NoPayload, WitnessEnvelope},
};
use ix_trace_rs::implements;
#[cfg(test)]
use ix_trace_rs::trace;

use crate::kani::terminal::ReplaySettlement;

/// A validated function replay request ready for Driver's E-9 replay call.
pub struct FunctionReplayRequest {
    /// The exact request admitted and built by Codegen.
    pub(crate) wire: ReplayRequestWire,
    /// The normalized package context used to admit the request's model documents.
    pub(crate) model_packages: ModelPackageInput,
    /// The replay bounds selected by the proving run.
    pub(crate) replay_limits: ReplayLimits,
    /// The typed witness envelope that Codegen validated against the request.
    pub(crate) envelope: WitnessEnvelope<NoPayload>,
}

impl FunctionReplayRequest {
    /// Splits the prepared request into the values Driver needs to execute E-9.
    pub fn into_parts(
        self,
    ) -> (
        ReplayRequestWire,
        ModelPackageInput,
        ReplayLimits,
        WitnessEnvelope<NoPayload>,
    ) {
        (
            self.wire,
            self.model_packages,
            self.replay_limits,
            self.envelope,
        )
    }
}

/// A validated frame request ready for Driver's E-9 replay call.
pub struct FrameReplayRequest {
    /// The exact request admitted and built by Codegen.
    pub(crate) wire: ReplayRequestWire,
    /// The typed witness envelope tied to the selected frame claim.
    pub(crate) envelope: WitnessEnvelope<FrameCounterexample>,
    /// The replay bounds selected by the proving run.
    pub(crate) replay_limits: ReplayLimits,
    /// The frame harness fields that lacked a declared integer range.
    pub(crate) unranged: Vec<crate::kani::identity::StateUnrangedField>,
}

impl FrameReplayRequest {
    /// Splits the prepared request into the values Driver needs to execute E-9.
    pub fn into_parts(
        self,
    ) -> (
        ReplayRequestWire,
        WitnessEnvelope<FrameCounterexample>,
        ReplayLimits,
        Vec<crate::kani::identity::StateUnrangedField>,
    ) {
        (self.wire, self.envelope, self.replay_limits, self.unranged)
    }
}

/// A validated state-clause request ready for Driver's E-9 replay call.
pub struct StateClauseReplayRequest {
    /// The exact request admitted and built by Codegen.
    pub(crate) wire: ReplayRequestWire,
    /// The typed witness envelope tied to the selected clause claim.
    pub(crate) envelope: WitnessEnvelope<StateClauseCounterexample>,
    /// The replay bounds selected by the proving run.
    pub(crate) replay_limits: ReplayLimits,
}

impl StateClauseReplayRequest {
    /// Splits the prepared request into the values Driver needs to execute E-9.
    pub fn into_parts(
        self,
    ) -> (
        ReplayRequestWire,
        WitnessEnvelope<StateClauseCounterexample>,
        ReplayLimits,
    ) {
        (self.wire, self.envelope, self.replay_limits)
    }
}

/// The typed outcome of Driver's E-9 replay call.
#[derive(Debug)]
pub enum ReplayE9Result {
    /// The result of a function request, whose witness arm Codegen interprets as evidence.
    Function(Box<ReplayResult>),
    /// A frame result retaining FSL's checked claim and report.
    Frame(Box<FrameReplayResult>),
    /// A state-clause result retaining FSL's checked claim and report.
    StateClause(Box<StateClauseReplayResult>),
}

/// Converts the executor result into the C-09 settlement paired with the original evidence.
///
/// The caller retains and pairs the original claim independently. This conversion never derives
/// claim identity from an FSL result or report.
#[implements("FR-029-AC-16")]
pub fn replay_settlement(result: &Result<ReplayE9Result, ReplayRefusal>) -> ReplaySettlement<'_> {
    match result {
        Ok(ReplayE9Result::Function(result)) => function_settlement(result.as_ref()),
        Ok(ReplayE9Result::Frame(result)) => ReplaySettlement::from(result.as_ref()),
        Ok(ReplayE9Result::StateClause(result)) => ReplaySettlement::from(result.as_ref()),
        Err(refusal) => ReplaySettlement::Refused(refusal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FR-029's adapter preserves FSL's refusal value for the caller's C-09 pairing.
    #[trace("FR-029-AC-16", "TC-035")]
    #[test]
    fn refusal_settlement_retains_the_original_typed_refusal() {
        let refusal = ReplayRefusal::WrongModelGraphEntry;
        let outcome = Err(refusal);
        let original = outcome.as_ref().expect_err("the E-9 outcome is refused");

        match replay_settlement(&outcome) {
            ReplaySettlement::Refused(preserved) => {
                assert!(std::ptr::eq(preserved, original));
            }
            _ => panic!("the typed refusal must remain a refusal"),
        }
    }
}

fn function_settlement(result: &ReplayResult) -> ReplaySettlement<'static> {
    match result {
        ReplayResult::Witness(arm) => {
            match (arm.settlement(), arm.category(), arm.disagreement()) {
                (
                    fsl_replay_base::result::WitnessSettlement::ReproducedWithEvaluatedWitness,
                    filament_semantic_value::catalog::Category::Violation,
                    _,
                ) => ReplaySettlement::Reproduced,
                (
                    fsl_replay_base::result::WitnessSettlement::Inconclusive,
                    _,
                    Some(fsl_replay_base::result::DisagreementCause::Verdicts { proved, replayed }),
                ) => ReplaySettlement::Disagreement(
                    fsl_replay_base::result::DisagreementCause::Verdicts {
                        proved: *proved,
                        replayed: *replayed,
                    },
                ),
                (
                    fsl_replay_base::result::WitnessSettlement::Inconclusive,
                    _,
                    Some(fsl_replay_base::result::DisagreementCause::NoValue { proved, replayed }),
                ) => ReplaySettlement::Disagreement(
                    fsl_replay_base::result::DisagreementCause::NoValue {
                        proved: *proved,
                        replayed: *replayed,
                    },
                ),
                _ => ReplaySettlement::CgDefect,
            }
        }
        ReplayResult::Input(_)
        | ReplayResult::ObservedTemporal(_)
        | ReplayResult::ModelGraph(_)
        | ReplayResult::ProtocolAnalysis(_)
        | ReplayResult::Hybrid(_) => ReplaySettlement::CgDefect,
    }
}
