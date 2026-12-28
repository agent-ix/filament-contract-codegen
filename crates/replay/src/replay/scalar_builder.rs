//! Checked scalar plans. Execution and the FSL facade call belong to the driver.

use filament_contract_model::{
    CheckedPackageReadLimits, CheckedPackageV2, CheckedScalarOperandChild,
};
use filament_exact::{
    Bounds, DivisionProfile, Integer, IntegerInterval, Outcome, Refusal, SemanticStop, Stop,
    StorageBudget, Undefined, ValueLimits,
};
use fsl_replay::{
    Domain, NativeOutcome, OperatorClaim, OperatorIdentity, OperatorParityReport, ParityArgument,
    ParityPreimage, ReplayRequestWire, ScalarOperand, ScalarOperation,
};
use fsl_replay_base::{bounds::ReplayLimits, result::ReplaySource, target::RequestTargetWire};
use ix_trace_rs::implements;

use super::{
    composite_builder::{origin, wire_node, CompositeBuildError, OriginalReplayContext},
    function::{LockedSource, ReplayInputs},
    scalar::decode_scalar_falsification,
    witness::DecodeFailure,
};
use crate::core::{
    artifact::Artifact,
    scalar_authority::{ScalarAuthorityError, ScalarReplayBody},
};
use crate::kani::identity::{KaniScalarObligationHarness, ScalarObligationIdentity};
use fsl_replay_base::proof_result::TerminalValue;

/// A typed pre-dispatch or report-binding refusal; this never fabricates a FSL settlement.
#[derive(Debug)]
pub enum ScalarBuildError {
    /// Generation cannot supply authentic complete positional metadata.
    Authority(ScalarAuthorityError),
    /// The supplied identity or full body changed under the original node identity.
    BodyMismatch,
    /// The independent original package/source/context does not match the proving authority.
    Context(Box<CompositeBuildError>),
    /// The request did not retain the exact generated artifact package.
    Artifacts,
    /// The original staging layout cannot be represented without a reserved/colliding path.
    Staging,
    /// Assertion playback does not match the selected scalar schema.
    Playback(DecodeFailure),
    /// A refusal on a generated family with no operator-parity route. It keeps the earlier
    /// refusal's cause and, like the absent capability itself, yields no terminal record.
    UnavailableFamily(Box<ScalarBuildError>),
    /// The FSL-owned structural mint refused the original claim.
    Identity(fsl_replay_spine::spine::call_site::value_identity::IdentityEncodeError),
    /// This generated family has no integer operator-parity observation route.
    Operation,
    /// The driver's authenticated execution assertion differs from the original staged context.
    Observation,
    /// The genuine FSL report differs from the complete actual-sent claim.
    Report,
    /// Actual facade wire or replay budget differs from the independently retained context.
    SentContext,
    /// The request's caller-owned cancellation or deadline stopped context comparison.
    Stopped(filament_exact::Stop),
}

/// Immutable original scalar source/package context, with no function-contract coercion.
#[derive(Debug)]
pub struct OriginalScalarContext {
    context: OriginalReplayContext,
}

impl OriginalScalarContext {
    /// Retain independently held source bytes, the admitted package and its same-emission raw document.
    /// Request construction requires the raw document to equal the source recompilation bytes.
    ///
    /// # Errors
    /// Refuses absent source/function or inconsistent original dependency context.
    pub fn new(
        original: CheckedPackageV2,
        raw_package: fsl_replay_base::request::ReplayPackage,
        original_acquisition: &fsl_replay::CheckedClosureCompilation,
        inputs: ReplayInputs,
        function: &str,
        read_limits: CheckedPackageReadLimits,
    ) -> Result<Self, ScalarBuildError> {
        OriginalReplayContext::new(
            original,
            raw_package,
            original_acquisition,
            inputs,
            function,
            read_limits,
        )
        .map(|context| Self { context })
        .map_err(|cause| ScalarBuildError::Context(Box::new(cause)))
    }

    /// Decode an assertion playback against the original scalar identity, authenticate its
    /// complete body and artifact package, then prepare an operator-level request. Repeated
    /// parameter draws remain separate positions; no function argument map is constructed.
    ///
    /// # Errors
    /// Returns typed missing/stale authority, playback, context or artifact refusal before replay.
    pub fn plan(
        &self,
        harness: &KaniScalarObligationHarness,
        identity: &ScalarObligationIdentity,
        body: &ScalarReplayBody,
        artifacts: &[Artifact],
        playback: &str,
    ) -> Result<ScalarReplayPlan, ScalarBuildError> {
        // Capability availability is the last setup step: an absent capability never hides an
        // earlier context, byte-ceiling, adapter or domain refusal.
        let original = match harness.scalar_replay_body() {
            Ok(original) => Some(original),
            Err(ScalarAuthorityError::Unavailable) => None,
            Err(cause) => return Err(ScalarBuildError::Authority(cause)),
        };
        // Every refusal on a family without a parity route yields no terminal record.
        let available = original.is_some();
        let refuse = |cause: ScalarBuildError| {
            if available {
                cause
            } else {
                ScalarBuildError::UnavailableFamily(Box::new(cause))
            }
        };
        if identity != &harness.identity || original.is_some_and(|retained| retained != body) {
            return Err(refuse(ScalarBuildError::BodyMismatch));
        }
        if available {
            let original_package = harness
                .scalar_original_package()
                .map_err(ScalarBuildError::Authority)?;
            self.context
                .check_original_closure(original_package)
                .map_err(|cause| match cause {
                    CompositeBuildError::ContextMismatch => ScalarBuildError::BodyMismatch,
                    CompositeBuildError::Stopped(stop) => ScalarBuildError::Stopped(stop),
                    other => ScalarBuildError::Context(Box::new(other)),
                })?;
        }
        // A harness built outside routed generation retains no artifact package to compare.
        if (available || harness.retains_artifact_package())
            && !harness.matches_artifact_package(artifacts)
        {
            return Err(refuse(ScalarBuildError::Artifacts));
        }
        if available {
            self.context
                .authenticate_original()
                .map_err(|cause| ScalarBuildError::Context(Box::new(cause)))?;
        }
        let parsed = crate::kani::output::playback::parse_assertion_playback(
            playback,
            identity.harness_symbol.as_str(),
            identity.module_symbol.as_str(),
            super::scalar::SCALAR_PLAYBACK_BYTES,
            identity.arguments.len() + identity.guard_inputs.len(),
        )
        .map_err(|cause| refuse(ScalarBuildError::Playback(DecodeFailure::from(cause))))?;
        let decoded = decode_scalar_falsification(identity, &parsed);
        if !available {
            return Err(match decoded {
                Err(failure) if failure.code != "cg_scalar_witness_operation_unsupported" => {
                    refuse(ScalarBuildError::Playback(failure))
                }
                _ => ScalarBuildError::Authority(ScalarAuthorityError::Unavailable),
            });
        }
        let values = decoded.map_err(ScalarBuildError::Playback)?;
        let original_package = harness
            .scalar_original_package()
            .map_err(ScalarBuildError::Authority)?;
        let context_error = |cause| ScalarBuildError::Context(Box::new(cause));
        let node = wire_node(
            original_package,
            &body.node,
            &self.context.inputs.bounds,
            &self.context.inputs.storage,
        )
        .map_err(context_error)?;
        let occurrence = origin(
            &body.occurrence,
            &self.context.inputs.bounds,
            &self.context.inputs.storage,
        )
        .map_err(ScalarBuildError::Stopped)?;
        let operands = body
            .operands
            .iter()
            .zip(&values)
            .map(|(operand, value)| {
                let range = IntegerInterval::construct(
                    Integer::from(operand.range.lower),
                    Integer::from(operand.range.upper),
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )
                .map_err(ScalarBuildError::Stopped)?;
                let value = *value;
                Ok(match &operand.child {
                    CheckedScalarOperandChild::GraphChild(child) => {
                        let child = wire_node(
                            original_package,
                            child,
                            &self.context.inputs.bounds,
                            &self.context.inputs.storage,
                        )
                        .map_err(context_error)?;
                        ScalarOperand::graph_child(value, range, child)
                    }
                    CheckedScalarOperandChild::InlineLiteral {
                        application,
                        occurrence,
                        ordinal,
                    } => {
                        if application != &body.node
                            || occurrence != &body.occurrence
                            || *ordinal != operand.ordinal
                        {
                            return Err(ScalarBuildError::BodyMismatch);
                        }
                        ScalarOperand::literal(
                            value,
                            &self.context.inputs.bounds,
                            &self.context.inputs.storage,
                        )
                        .map_err(ScalarBuildError::Stopped)?
                    }
                })
            })
            .collect::<Result<Vec<_>, ScalarBuildError>>()?;
        let operation = match (identity.operation_identity.as_str(), operands.as_slice()) {
            ("filament.op.integer.add", [left, right]) => ScalarOperation::Add {
                left: copy_scalar_operand(
                    left,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
                right: copy_scalar_operand(
                    right,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
            },
            ("filament.op.integer.sub", [left, right]) => ScalarOperation::Subtract {
                left: copy_scalar_operand(
                    left,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
                right: copy_scalar_operand(
                    right,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
            },
            ("filament.op.integer.mul", [left, right]) => ScalarOperation::Multiply {
                left: copy_scalar_operand(
                    left,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
                right: copy_scalar_operand(
                    right,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
            },
            ("filament.op.integer.negate", [operand]) => ScalarOperation::Negate {
                operand: copy_scalar_operand(
                    operand,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?,
            },
            (
                op @ ("filament.op.integer.div"
                | "filament.op.integer.rem"
                | "filament.op.integer.mod"),
                [left, right],
            ) => {
                let division = identity
                    .division_scalar
                    .as_ref()
                    .ok_or(ScalarBuildError::BodyMismatch)?;
                if i128::from(division.result_minimum) != body.result_range.lower
                    || i128::from(division.result_maximum) != body.result_range.upper
                {
                    return Err(ScalarBuildError::BodyMismatch);
                }
                let left = copy_scalar_operand(
                    left,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?;
                let right = copy_scalar_operand(
                    right,
                    &self.context.inputs.bounds,
                    &self.context.inputs.storage,
                )?;
                match (op, division.profile.as_deref()) {
                    ("filament.op.integer.mod", None) => ScalarOperation::Modulo { left, right },
                    ("filament.op.integer.div" | "filament.op.integer.rem", Some(law)) => {
                        let profile = DivisionProfile::ALL
                            .into_iter()
                            .find(|profile| profile.definition_identity() == law)
                            .ok_or(ScalarBuildError::BodyMismatch)?;
                        if op == "filament.op.integer.div" {
                            ScalarOperation::Divide {
                                left,
                                right,
                                profile,
                            }
                        } else {
                            ScalarOperation::Remainder {
                                left,
                                right,
                                profile,
                            }
                        }
                    }
                    _ => return Err(ScalarBuildError::BodyMismatch),
                }
            }
            _ => return Err(ScalarBuildError::Operation),
        };
        let preimage = ParityPreimage {
            node: node.clone(),
            occurrence: occurrence.clone(),
            obligation_kind: body.kind.as_str().to_owned(),
            arguments: operands
                .iter()
                .map(|operand| {
                    let copied = operand
                        .checked_copy(&self.context.inputs.bounds, &self.context.inputs.storage)
                        .map_err(ScalarBuildError::Stopped)?;
                    Ok(ParityArgument {
                        identity: copied.identity,
                        domain: Domain::Range(copied.range),
                    })
                })
                .collect::<Result<Vec<_>, ScalarBuildError>>()?,
        };
        let obligation =
            fsl_replay::parity_obligation(&preimage).map_err(ScalarBuildError::Identity)?;
        // The decoder consumes a request, so build one for admission and one to retain.
        let build_wire = || {
            self.context
                .inputs
                .wire(
                    self.context.raw_package.clone(),
                    RequestTargetWire::function(
                        self.context.selection.clone(),
                        filament_semantic_value::provenance::OccurrenceKey::new(
                            node.clone(),
                            occurrence.clone(),
                        ),
                    ),
                    ReplaySource::Input(Vec::new()),
                    obligation.clone(),
                    &[],
                )
                .map_err(ScalarBuildError::Stopped)
        };
        self.context
            .check_retained_request(build_wire()?)
            .map_err(context_error)?;
        let wire = build_wire()?;
        let staged_entries = crate::kani::run::scalar::scalar_staged_entries(harness, artifacts)
            .map_err(|_| ScalarBuildError::Staging)?;
        let value_limits = harness
            .original_scalar_limits()
            .map_err(|_| ScalarBuildError::Observation)?;
        if *self.context.inputs.bounds.limits() != value_limits {
            return Err(ScalarBuildError::Observation);
        }
        Ok(ScalarReplayPlan {
            wire,
            node,
            occurrence,
            kind: body.kind.as_str().to_owned(),
            operation,
            result_range: IntegerInterval::construct(
                Integer::from(body.result_range.lower),
                Integer::from(body.result_range.upper),
                &self.context.inputs.bounds,
                &self.context.inputs.storage,
            )
            .map_err(ScalarBuildError::Stopped)?,
            value_limits,
            replay_limits: self.context.inputs.replay_limits,
            staged_entries,
            identity: harness.identity.clone(),
            harness: harness.rust.clone(),
            record: harness.record.clone(),
            operands: values,
            original_inputs: std::sync::Arc::clone(&self.context.inputs),
            original_package: std::sync::Arc::clone(original_package),
        })
    }
}

fn copy_scalar_operand(
    operand: &ScalarOperand,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<ScalarOperand, ScalarBuildError> {
    operand
        .checked_copy(bounds, storage)
        .map_err(ScalarBuildError::Stopped)
}

/// Driver-owned execution assertion, supplied independently after executing the actual staged
/// artifact. The driver is trusted to execute honestly: these fields are checked ties, not
/// cryptographic or language-level proof of execution. This is not a Kani receipt or backend proof.
#[derive(Debug)]
pub struct ScalarDriverObservation {
    /// The complete staged artifact path/byte set actually executed, including harness and record.
    pub staged_entries: Vec<(String, Vec<u8>)>,
    /// Actual selected execution identity.
    pub identity: ScalarObligationIdentity,
    /// Actual persisted harness entry and record executed.
    pub harness: Artifact,
    /// Actual persisted proving record.
    pub record: Artifact,
    /// Actual operand vector in symbolic draw order.
    pub operands: Vec<i64>,
    /// Actual value limits installed in that invocation.
    pub value_limits: ValueLimits,
    /// Independently retained original source bytes for that invocation.
    pub source: LockedSource,
    /// Admitted original package for the invocation, including its full context.
    pub package: CheckedPackageV2,
    /// Actual typed native observation, not an expected or regenerated result.
    pub outcome: NativeOutcome,
}

/// Prepared scalar replay, before a driver has authenticated a native observation.
pub struct ScalarReplayPlan {
    wire: ReplayRequestWire,
    node: filament_exact::NodeKey,
    occurrence: filament_exact::Origin,
    kind: String,
    operation: ScalarOperation,
    result_range: IntegerInterval,
    value_limits: ValueLimits,
    replay_limits: ReplayLimits,
    staged_entries: Vec<(String, Vec<u8>)>,
    identity: ScalarObligationIdentity,
    harness: Artifact,
    record: Artifact,
    operands: Vec<i64>,
    original_inputs: std::sync::Arc<ReplayInputs>,
    original_package: std::sync::Arc<CheckedPackageV2>,
}

impl ScalarReplayPlan {
    /// The decoded vector to execute independently; repeated parameter draws stay independent.
    pub fn operands(&self) -> &[i64] {
        &self.operands
    }
    /// Exact original staged paths/bytes, including harness and record. A driver may stage
    /// these bytes, execute them, then independently capture the actual staged entries.
    pub fn staged_entries(&self) -> &[(String, Vec<u8>)] {
        &self.staged_entries
    }
    /// Original value limits, supplied by the renderer and checked against the request owner.
    pub const fn value_limits(&self) -> ValueLimits {
        self.value_limits
    }

    /// Retain the typed division-family observation for FSL's existing
    /// operator parity comparison. FSL authenticates any refusal's member and
    /// interval against the operator and domain it actually recompiled.
    #[implements("FR-057-AC-8", "FR-032-AC-26")]
    pub fn project_division_observation(&self, observed: Outcome<Integer>) -> NativeOutcome {
        if !self.operation.is_division_family() {
            return NativeOutcome::ExecutionFault;
        }
        match observed {
            Outcome::Completed(value) => NativeOutcome::Completed(value),
            Outcome::Stopped(Stop::Semantic(SemanticStop::Undefined(
                Undefined::DivisionByZero,
            ))) => NativeOutcome::Undefined,
            Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(
                Refusal::DivisionOutOfDomain { domain, member },
            ))) => NativeOutcome::DivisionOutOfDomain { domain, member },
            Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(
                Refusal::ModuloOutOfDomain { domain },
            ))) => NativeOutcome::ModuloOutOfDomain { domain },
            Outcome::Stopped(
                Stop::ValueLimit { .. } | Stop::Cancelled { .. } | Stop::Physical(_),
            ) => NativeOutcome::Incomplete,
            _ => NativeOutcome::ExecutionFault,
        }
    }
    /// Check the driver's execution assertion against every original retained tie.
    /// The caller's honest execution assertion is an explicit trust boundary. This method
    /// executes nothing and makes no FSL call; a bare native outcome cannot complete a plan.
    ///
    /// # Errors
    /// Any changed/missing staged context, identity, harness, record, operand or limit refuses.
    pub fn complete(
        self,
        observed: ScalarDriverObservation,
    ) -> Result<CompletedScalarReplay, ScalarBuildError> {
        let mut actual_entries = observed.staged_entries;
        actual_entries.sort_by(|left, right| left.0.cmp(&right.0));
        let mut expected_entries = self.staged_entries;
        expected_entries.sort_by(|left, right| left.0.cmp(&right.0));
        if actual_entries != expected_entries
            || observed.identity != self.identity
            || observed.harness != self.harness
            || observed.record != self.record
            || observed.operands != self.operands
            || observed.value_limits != self.value_limits
            || observed.source != self.original_inputs.source
            || observed.package != *self.original_package
        {
            return Err(ScalarBuildError::Observation);
        }
        let claim = OperatorClaim {
            node: self.node,
            occurrence: self.occurrence,
            obligation_kind: self.kind,
            operation: self.operation,
            result_range: self.result_range,
            limits: self.value_limits,
            generated: observed.outcome,
        };
        let sent = claim
            .identity(
                self.wire.obligation_identity.clone(),
                &self.original_inputs.bounds,
                &self.original_inputs.storage,
            )
            .map_err(ScalarBuildError::Stopped)?;
        Ok(CompletedScalarReplay {
            wire: self.wire,
            claim,
            sent,
            bounds: std::sync::Arc::clone(&self.original_inputs.bounds),
            storage: std::sync::Arc::clone(&self.original_inputs.storage),
            replay_limits: self.replay_limits,
        })
    }
}

/// Completed plan carrying a checked driver observation. The driver calls FSL, then returns
/// its genuine report for full actual-sent claim binding on every outcome.
pub struct CompletedScalarReplay {
    wire: ReplayRequestWire,
    claim: OperatorClaim,
    sent: OperatorIdentity,
    bounds: std::sync::Arc<Bounds>,
    storage: std::sync::Arc<StorageBudget>,
    replay_limits: ReplayLimits,
}
impl CompletedScalarReplay {
    /// Exact operator-level facade request; no call is performed inside CG.
    pub fn request(
        self,
    ) -> (
        ReplayRequestWire,
        OperatorClaim,
        ReplayLimits,
        VerifiedScalarSend,
    ) {
        let verified = VerifiedScalarSend {
            identity: self.sent,
        };
        (self.wire, self.claim, self.replay_limits, verified)
    }
    /// Validate the actual facade arguments while their wire is still available.
    ///
    /// The returned token retains only the checked identity; it does not keep another copy of
    /// the potentially large request wire alive while the facade runs.
    /// # Errors
    /// Another actual-sent claim, including different native evidence or context, refuses.
    #[implements("FR-032-AC-20")]
    pub fn verify_sent(
        &self,
        actual_sent: &ScalarSentRequest,
    ) -> Result<VerifiedScalarSend, ScalarBuildError> {
        if actual_sent.replay_limits != self.replay_limits {
            return Err(ScalarBuildError::SentContext);
        }
        let same_wire = same_wire(&actual_sent.wire, &self.wire, &self.bounds, &self.storage)
            .map_err(ScalarBuildError::Stopped)?;
        if !same_wire {
            return Err(ScalarBuildError::SentContext);
        }
        let actual_claim = actual_sent
            .claim
            .identity(
                actual_sent.wire.obligation_identity.clone(),
                &self.bounds,
                &self.storage,
            )
            .map_err(ScalarBuildError::Stopped)?;
        if actual_claim != self.sent {
            return Err(ScalarBuildError::Report);
        }
        Ok(VerifiedScalarSend {
            identity: actual_claim,
        })
    }

    /// Consume a previously verified send and its genuine report into the terminal result.
    /// The token carries no request wire or document storage.
    #[implements("FR-032-AC-20")]
    pub fn settlement(
        verified: VerifiedScalarSend,
        report: Option<OperatorParityReport>,
    ) -> Result<TerminalValue, ScalarBuildError> {
        let report = report.ok_or(ScalarBuildError::Report)?;
        if report.claim() != &verified.identity {
            return Err(ScalarBuildError::Report);
        }
        Ok(report.into_terminal_value())
    }
}

/// Small proof that the actual wire and claim passed `CompletedScalarReplay::verify_sent`.
pub struct VerifiedScalarSend {
    identity: OperatorIdentity,
}

impl ScalarBuildError {
    /// The settlement of a falsified run whose replay setup failed (FR-032-AC-24): `CgDefect`
    /// only for a failure CG raised on a supported scalar family; `None` for a named unavailable
    /// capability and for a binding mismatch, which must not write a record for another obligation.
    #[implements("FR-032-AC-24")]
    #[deny(
        clippy::wildcard_enum_match_arm,
        clippy::match_wildcard_for_single_variants
    )]
    pub fn setup_settlement(&self) -> Option<TerminalValue> {
        match self {
            Self::Authority(cause) => match cause {
                ScalarAuthorityError::Operation
                | ScalarAuthorityError::Ranges
                | ScalarAuthorityError::Record => Some(TerminalValue::Failed),
                ScalarAuthorityError::Unavailable
                | ScalarAuthorityError::Occurrence
                | ScalarAuthorityError::Operands(_)
                | ScalarAuthorityError::GeneratedArtifactChanged => None,
            },
            Self::UnavailableFamily(_) => None,
            Self::Playback(_) | Self::Staging | Self::Identity(_) => Some(TerminalValue::Failed),
            Self::BodyMismatch
            | Self::Context(_)
            | Self::Artifacts
            | Self::Operation
            | Self::Observation
            | Self::Report
            | Self::SentContext
            | Self::Stopped(_) => None,
        }
    }
}

impl std::fmt::Debug for ScalarReplayPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScalarReplayPlan")
            .field("operands", &self.operands)
            .field("value_limits", &self.value_limits)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Debug for CompletedScalarReplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompletedScalarReplay")
            .field("sent", &self.sent)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Display for ScalarBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "scalar replay refusal: {self:?}")
    }
}
impl std::error::Error for ScalarBuildError {}

/// The driver's actual facade arguments, captured at dispatch, independently of the returned
/// report. The driver asserts these were the actual arguments sent; CG checks every wire member
/// and replay budget against its original context, then full actual-sent/report claim identity.
/// This record is an honest-driver assertion, not an unforgeable execution receipt.
pub struct ScalarSentRequest {
    /// Actual wire passed to the public operator facade.
    pub wire: std::sync::Arc<ReplayRequestWire>,
    /// Actual scalar claim passed to the facade.
    pub claim: std::sync::Arc<OperatorClaim>,
    /// Actual final facade replay budget (not part of OperatorIdentity).
    pub replay_limits: ReplayLimits,
}

#[implements("FR-032-AC-20")]
pub fn same_wire(
    left: &ReplayRequestWire,
    right: &ReplayRequestWire,
    bounds: &filament_exact::Bounds,
    _storage: &filament_exact::StorageBudget,
) -> Result<bool, filament_exact::Stop> {
    poll_comparison(bounds)?;
    if left.package != right.package {
        return Ok(false);
    }
    // Exhaustive destructuring deliberately makes an upstream wire extension a compile error,
    // requiring its original-context tie to be considered rather than silently omitted.
    let ReplayRequestWire {
        package: _,
        profile_selections,
        dependencies,
        replay_target,
        source,
        invocation,
        observation,
        source_invocation,
        certificate,
        obligation_identity,
        backend,
        state_environment,
        value_limits,
        stage_limits,
        supplied_limits,
        object_environment,
        declared_domains,
        byte_provision,
        documents,
    } = left;
    let same = profile_selections == &right.profile_selections
        && dependencies == &right.dependencies
        && replay_target == &right.replay_target
        && same_source(source, &right.source)
        && invocation == &right.invocation
        && observation == &right.observation
        && source_invocation == &right.source_invocation
        && certificate == &right.certificate
        && obligation_identity == &right.obligation_identity
        && backend == &right.backend
        && state_environment == &right.state_environment
        && value_limits == &right.value_limits
        && stage_limits == &right.stage_limits
        && supplied_limits == &right.supplied_limits
        && object_environment == &right.object_environment
        && declared_domains == &right.declared_domains
        && byte_provision == &right.byte_provision
        && documents == &right.documents;
    poll_comparison(bounds)?;
    Ok(same)
}

fn poll_comparison(bounds: &filament_exact::Bounds) -> Result<(), filament_exact::Stop> {
    bounds.cancel().poll();
    match bounds.cancel().cause() {
        Some(cause) => Err(filament_exact::Stop::Cancelled { cause }),
        None => Ok(()),
    }
}

#[implements("FR-032-AC-20")]
fn same_source(left: &ReplaySource, right: &ReplaySource) -> bool {
    // This Codegen adapter constructs function replay from typed witness or input sources.
    // FSL intentionally keeps richer replay sources non-comparable; never treat those as equal
    // based on a partial projection or debug rendering.
    match (left, right) {
        (ReplaySource::Witness(left), ReplaySource::Witness(right)) => left == right,
        (ReplaySource::Input(left), ReplaySource::Input(right)) => left == right,
        (ReplaySource::ClaimFree, ReplaySource::ClaimFree)
        | (ReplaySource::ModelTrace, ReplaySource::ModelTrace) => true,
        _ => false,
    }
}
