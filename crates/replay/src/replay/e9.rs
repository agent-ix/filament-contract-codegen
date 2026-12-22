//! Typed handoff between Codegen's replay adapters and Driver's E-9 executor.

use filament_exact::{Bounds, StorageBudget};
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
    /// The original request's single value/deadline/cancellation owner.
    pub(crate) bounds: std::sync::Arc<Bounds>,
    /// The original request's single storage owner.
    pub(crate) storage: std::sync::Arc<StorageBudget>,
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
        std::sync::Arc<Bounds>,
        std::sync::Arc<StorageBudget>,
        ReplayLimits,
        WitnessEnvelope<NoPayload>,
    ) {
        (
            self.wire,
            self.model_packages,
            self.bounds,
            self.storage,
            self.replay_limits,
            self.envelope,
        )
    }
}

/// A validated frame request ready for Driver's E-9 replay call.
pub struct FrameReplayRequest {
    /// The exact request admitted and built by Codegen.
    pub(crate) wire: ReplayRequestWire,
    /// The normalized model packages used to admit the request documents.
    pub(crate) model_packages: ModelPackageInput,
    /// The typed witness envelope tied to the selected frame claim.
    pub(crate) envelope: WitnessEnvelope<FrameCounterexample>,
    /// The request's single caller-owned value, deadline and cancellation bounds.
    pub(crate) bounds: std::sync::Arc<Bounds>,
    /// The same request's single caller-owned storage budget.
    pub(crate) storage: std::sync::Arc<StorageBudget>,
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
        ModelPackageInput,
        WitnessEnvelope<FrameCounterexample>,
        std::sync::Arc<Bounds>,
        std::sync::Arc<StorageBudget>,
        ReplayLimits,
        Vec<crate::kani::identity::StateUnrangedField>,
    ) {
        (
            self.wire,
            self.model_packages,
            self.envelope,
            self.bounds,
            self.storage,
            self.replay_limits,
            self.unranged,
        )
    }
}

/// A validated state-clause request ready for Driver's E-9 replay call.
pub struct StateClauseReplayRequest {
    /// The exact request admitted and built by Codegen.
    pub(crate) wire: ReplayRequestWire,
    /// The normalized model packages admitted with the request.
    pub(crate) model_packages: ModelPackageInput,
    /// The typed witness envelope tied to the selected clause claim.
    pub(crate) envelope: WitnessEnvelope<StateClauseCounterexample>,
    /// The request's single caller-owned value, deadline and cancellation bounds.
    pub(crate) bounds: std::sync::Arc<Bounds>,
    /// The same request's single caller-owned storage budget.
    pub(crate) storage: std::sync::Arc<StorageBudget>,
    /// The replay bounds selected by the proving run.
    pub(crate) replay_limits: ReplayLimits,
}

impl StateClauseReplayRequest {
    /// Splits the prepared request into the values Driver needs to execute E-9.
    pub fn into_parts(
        self,
    ) -> (
        ReplayRequestWire,
        ModelPackageInput,
        WitnessEnvelope<StateClauseCounterexample>,
        std::sync::Arc<Bounds>,
        std::sync::Arc<StorageBudget>,
        ReplayLimits,
    ) {
        (
            self.wire,
            self.model_packages,
            self.envelope,
            self.bounds,
            self.storage,
            self.replay_limits,
        )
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
        Ok(ReplayE9Result::Function(result)) => ReplaySettlement::from(result.as_ref()),
        Ok(ReplayE9Result::Frame(result)) => ReplaySettlement::from(result.as_ref()),
        Ok(ReplayE9Result::StateClause(result)) => ReplaySettlement::from(result.as_ref()),
        Err(refusal) => ReplaySettlement::Refused(refusal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_exact::ValueLimits;
    use filament_semantic_value::catalog::Category;
    use filament_semantic_value::value_path::{
        InvocationBinding, InvocationIdentity, ObservationIdentity, RuntimeValuePath,
        ValuePathStep, ValuePathSubject,
    };
    use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
    use fsl_replay::{DecidingElement, SeparatingWitnessRecord, TracePosition};
    use fsl_replay_base::result::{
        DisagreementCause, EvaluatedValue, ReplayResultVerdict, WitnessArmResult, WitnessCheck,
        WitnessFailure,
    };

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

    /// A real FSL witness disagreement remains parity inconclusive through the public adapter.
    #[trace("FR-029-AC-8", "FR-029-AC-16", "TC-035")]
    #[test]
    fn witness_disagreement_settlement_preserves_the_owned_cause() {
        let verdict = ReplayResultVerdict::from_category(Category::Violation);
        let given_record = witness_record("given", 3);
        let derived_record = witness_record("derived", 7);
        let disagreement = WitnessArmResult::settle(
            verdict,
            verdict,
            Category::Violation,
            Some(EvaluatedValue::Boolean(false)),
            WitnessCheck::Disagrees {
                given: Some(Box::new(given_record.clone())),
                derived: Some(Box::new(derived_record.clone())),
                failure: WitnessFailure::Mismatch,
            },
            Vec::new(),
            unlimited_value_limits(),
        );
        let original = ReplayResult::Witness(disagreement);
        let result = Ok(ReplayE9Result::Function(Box::new(original)));

        match replay_settlement(&result) {
            ReplaySettlement::Disagreement(DisagreementCause::Witness {
                proved,
                replayed,
                given: preserved_given,
                derived: preserved_derived,
                failure,
            }) => {
                assert_eq!(proved, verdict);
                assert_eq!(replayed, verdict);
                assert_record_eq(
                    preserved_given
                        .as_deref()
                        .expect("given record is preserved"),
                    &given_record,
                );
                assert_record_eq(
                    preserved_derived
                        .as_deref()
                        .expect("derived record is preserved"),
                    &derived_record,
                );
                assert_eq!(failure, WitnessFailure::Mismatch);
            }
            _ => panic!("the witness disagreement must remain typed and inconclusive"),
        }
    }

    fn witness_record(label: &str, index: u64) -> SeparatingWitnessRecord {
        let observation = ObservationIdentity {
            authority: "agent-ix".to_owned(),
            identity: format!("test:observation:{label}"),
        };
        SeparatingWitnessRecord {
            quantifier: None,
            deciding_comparison: None,
            operands: None,
            decision_path: None,
            deciding_element: DecidingElement::Protocol(label.to_owned()),
            index: Some(index),
            value_path: RuntimeValuePath {
                observation: observation.clone(),
                subject: ValuePathSubject::Invocation {
                    invocation: InvocationIdentity::Observation(observation),
                    binding: InvocationBinding::Parameter(label.to_owned()),
                },
                steps: vec![ValuePathStep::Index(index)],
            },
            trace_position: Some(TracePosition::new(format!("trace:{label}:{index}"))),
        }
    }

    fn assert_record_eq(actual: &SeparatingWitnessRecord, expected: &SeparatingWitnessRecord) {
        assert_eq!(actual.quantifier, expected.quantifier);
        assert_eq!(actual.deciding_comparison, expected.deciding_comparison);
        assert!(actual.operands.is_none() && expected.operands.is_none());
        assert_eq!(actual.decision_path, expected.decision_path);
        assert_eq!(actual.deciding_element, expected.deciding_element);
        assert_eq!(actual.index, expected.index);
        assert_eq!(
            path_json(&actual.value_path),
            path_json(&expected.value_path)
        );
        assert_eq!(actual.trace_position, expected.trace_position);
    }

    fn path_json(path: &RuntimeValuePath) -> serde_json::Value {
        let mut admission = OutputAdmission::new(OutputAdmissionLimits {
            projected_nodes: 1_000_000,
        });
        let bounds = filament_exact::Bounds::new(
            filament_exact::ValueLimits::default(),
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Builder, 1 << 20);
        let wire = fsl_foundation::identity_text::WireLimits::new(&bounds, &storage);
        fsl_replay::runtime_value_path_json(path, Some(&mut admission), &wire)
            .expect("runtime value path serializes")
    }

    #[trace("FR-029-AC-8", "FR-029-AC-16", "TC-035")]
    #[test]
    fn successful_function_result_settles_as_reproduced() {
        let result = ReplayResult::Witness(WitnessArmResult::settle(
            ReplayResultVerdict::from_category(Category::Violation),
            ReplayResultVerdict::from_category(Category::Violation),
            Category::Violation,
            Some(EvaluatedValue::Boolean(false)),
            WitnessCheck::Agrees(None),
            Vec::new(),
            unlimited_value_limits(),
        ));
        let result = Ok(ReplayE9Result::Function(Box::new(result)));
        assert!(matches!(
            replay_settlement(&result),
            ReplaySettlement::Reproduced
        ));
    }

    fn unlimited_value_limits() -> ValueLimits {
        let max = u64::MAX;
        ValueLimits {
            integer_bits: max,
            decimal_digits: max,
            scale_expansion: max,
            text_input_bytes: max,
            text_scalars: max,
            normalized_scalars: max,
            unit_edges: max,
            value_occurrences: max,
        }
    }
}
