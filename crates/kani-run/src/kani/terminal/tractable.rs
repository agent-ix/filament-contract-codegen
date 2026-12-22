//! Pre-launch tractability refusal for the general `rt::Integer` scalar route (FR-056, IR-1530).
//!
//! The measured table of FR-056 records the general integer scalar harness as not tractable
//! (`docs/qualification/ir1530-general-route-scalar-not-tractable.md`). Generation keeps emitting
//! that harness, because host tests exercise it; the refusal is made here, before any Kani process
//! starts, for a routed scalar harness on either route (its route is read from its identity), and
//! only rows of that route apply. The refusal is opt-in: it happens only for a table the caller
//! passes, and CG ships the general-route row for that purpose. It goes through the one
//! [`TractabilityDecider`] seam and the one [`UnsupportedObligation::V2ClauseNotTractable`] arm.
//! The wall-clock ceiling stays the backstop for everything the decider lets through.

use crate::{
    kani::{
        generate::outcome::UnsupportedObligation,
        identity::ScalarIntegerRepresentation,
        run::{
            execute::{
                KaniExecutionEvidence, KaniExecutionRefusal, KaniExecutionRequest, KaniGroupRun,
                execute_kani_obligation, execute_kani_obligations,
            },
            harness::KaniExecutableHarness,
        },
        tractability::{
            ClauseFeatures, Decision, InputBound, IntegerDivisionProfile, IntegerRoute,
            OperationWidth, StaleNotTractable, TractabilityDecider,
        },
    },
    oracle::clause::interval_bits,
};
use ix_trace_rs::implements;

/// Why a decided run did not produce evidence.
#[derive(Debug)]
pub enum DecidedRunRefusal {
    /// The decider refused the harness before any Kani process started (FR-056-AC-15). The
    /// refusal is the one `UnsupportedObligation::V2ClauseNotTractable` arm, naming the node,
    /// operation id, width and the measured row with its versions.
    NotTractable {
        /// The generated artifact path.
        harness_path: String,
        /// The typed refusal.
        refusal: Box<UnsupportedObligation>,
    },
    /// A stale table row matches the scalar harness, so its measurement must be refreshed before
    /// execution. This is distinct from a current not-tractable decision.
    StaleEvidence {
        /// The generated artifact path.
        harness_path: String,
        /// The selected historical measurement.
        evidence: StaleNotTractable,
        /// CG's current generator version.
        current_generator_version: String,
        /// CG's current kernel version.
        current_kernel_version: u32,
    },
    /// The decider ran the harness and the runner refused it.
    Execution(KaniExecutionRefusal),
}

impl std::fmt::Display for DecidedRunRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotTractable {
                harness_path,
                refusal,
            } => match refusal.as_ref() {
                UnsupportedObligation::V2ClauseNotTractable {
                    operation_identity,
                    width_bits,
                    ..
                } => write!(
                    formatter,
                    "{harness_path} is a measured not-tractable Kani form: {operation_identity} at {width_bits} bits"
                ),
                other => write!(formatter, "{harness_path} is not tractable: {other:?}"),
            },
            Self::StaleEvidence {
                harness_path,
                evidence,
                current_generator_version,
                current_kernel_version,
            } => write!(
                formatter,
                "{harness_path} is blocked by stale not-tractable evidence: {} at {} bits (recorded generator {}, kernel {}; current generator {}, kernel {})",
                evidence.reason.operation_id,
                evidence.reason.width_bits,
                evidence.evidence_row.generator_version,
                evidence.evidence_row.kernel_version,
                current_generator_version,
                current_kernel_version,
            ),
            Self::Execution(refusal) => write!(formatter, "{refusal}"),
        }
    }
}

impl std::error::Error for DecidedRunRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(refusal) => Some(refusal),
            Self::NotTractable { .. } | Self::StaleEvidence { .. } => None,
        }
    }
}

/// Decide one harness. Only a routed scalar harness is asked, on its own route (`general` for the
/// `rt::Integer` carrier, `native` for the native integer carrier); every other harness is `Ok`
/// without consulting the decider. A native-route scalar harness is therefore refused only by a
/// `native` row, and the shipped table holds none.
///
/// # Errors
///
/// [`DecidedRunRefusal::NotTractable`] or [`DecidedRunRefusal::StaleEvidence`] when the decided-run
/// preflight refuses the scalar harness.
#[implements("FR-056-AC-18")]
pub fn refuse_if_not_tractable(
    harness: &KaniExecutableHarness<'_>,
    decider: &dyn TractabilityDecider,
) -> Result<(), DecidedRunRefusal> {
    let KaniExecutableHarness::Scalar(scalar) = harness else {
        return Ok(());
    };
    let identity = &scalar.identity;
    let route = match identity.integer_representation {
        ScalarIntegerRepresentation::General => IntegerRoute::General,
        ScalarIntegerRepresentation::Native => IntegerRoute::Native,
    };
    let bits = identity
        .arguments
        .iter()
        .map(|argument| interval_bits(i128::from(argument.minimum), i128::from(argument.maximum)))
        .max();
    let divisor_constant = matches!(
        identity.operation_identity.as_str(),
        "filament.op.integer.div" | "filament.op.integer.rem" | "filament.op.integer.mod"
    )
    .then(|| {
        identity
            .arguments
            .get(1)
            .is_some_and(|argument| argument.minimum == argument.maximum)
    });
    let division_profile = match identity
        .division_scalar
        .as_ref()
        .and_then(|division| division.profile.as_deref())
    {
        Some("filament.value.integer-division.truncating/v1") => {
            Some(IntegerDivisionProfile::Truncating)
        }
        Some("filament.value.integer-division.floor/v1") => Some(IntegerDivisionProfile::Floor),
        Some("filament.value.integer-division.euclidean/v1") => {
            Some(IntegerDivisionProfile::Euclidean)
        }
        None if identity.operation_identity == "filament.op.integer.mod" => {
            Some(IntegerDivisionProfile::Euclidean)
        }
        _ => None,
    };
    let features = ClauseFeatures::new(
        route,
        vec![OperationWidth {
            operation_id: identity.operation_identity.clone(),
            bits,
            divisor_constant,
            division_profile,
        }],
        identity
            .arguments
            .iter()
            .map(|argument| InputBound {
                lower: i128::from(argument.minimum),
                upper: i128::from(argument.maximum),
                boolean: false,
            })
            .collect(),
        None,
    );
    match decider.decide(&features) {
        Decision::Run => decider
            .stale_not_tractable(&features)
            .map_or(Ok(()), |evidence| {
                Err(DecidedRunRefusal::StaleEvidence {
                    harness_path: scalar.rust.path.clone(),
                    evidence,
                    current_generator_version: features.generator_version,
                    current_kernel_version: features.kernel_version,
                })
            }),
        Decision::Refuse {
            reason,
            evidence_row,
        } => Err(DecidedRunRefusal::NotTractable {
            harness_path: scalar.rust.path.clone(),
            refusal: Box::new(UnsupportedObligation::V2ClauseNotTractable {
                node_id: identity.node_id.clone(),
                operation_identity: reason.operation_id,
                width_bits: reason.width_bits,
                route,
                row: evidence_row,
            }),
        }),
    }
}

/// [`execute_kani_obligation`] after the tractability decision: a harness the decider refuses is
/// never launched.
///
/// # Errors
///
/// [`DecidedRunRefusal::NotTractable`] or [`DecidedRunRefusal::StaleEvidence`] when the preflight
/// refuses a harness, or [`DecidedRunRefusal::Execution`] when the runner refuses.
pub fn execute_kani_obligation_decided(
    request: &KaniExecutionRequest<'_>,
    decider: &dyn TractabilityDecider,
) -> Result<KaniExecutionEvidence, DecidedRunRefusal> {
    refuse_if_not_tractable(&request.harness, decider)?;
    execute_kani_obligation(request).map_err(DecidedRunRefusal::Execution)
}

/// [`execute_kani_obligations`] after the tractability decision: one refused member refuses the
/// call before any process starts, as an absent harness does.
///
/// # Errors
///
/// [`DecidedRunRefusal::NotTractable`] or [`DecidedRunRefusal::StaleEvidence`] when the preflight
/// refuses a batch member, or [`DecidedRunRefusal::Execution`] when the runner refuses.
pub fn execute_kani_obligations_decided(
    requests: &[KaniExecutionRequest<'_>],
    decider: &dyn TractabilityDecider,
) -> Result<Vec<KaniGroupRun>, DecidedRunRefusal> {
    for request in requests {
        refuse_if_not_tractable(&request.harness, decider)?;
    }
    execute_kani_obligations(requests).map_err(DecidedRunRefusal::Execution)
}
