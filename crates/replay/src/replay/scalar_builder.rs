//! Checked scalar plans. Execution and the FSL facade call belong to the driver.

use filament_contract_model::{
    CheckedPackageReadLimits, CheckedPackageV2, CheckedScalarOperandChild,
};
use filament_exact::{Integer, IntegerInterval};
use fsl_foundation::budget::OutputAdmission;
use fsl_package::ObligationIdentity;
use fsl_replay::{
    Domain, NativeOutcome, OperandIdentity, OperatorClaim, OperatorIdentity, OperatorParityReport,
    ParityArgument, ParityPreimage, ReplayRequestWire, ScalarOperand, ScalarOperation,
};
use fsl_replay_base::{
    bounds::ReplayLimits,
    target::RequestTargetWire,
    witness::{
        value::{QuantityMagnitude, WitnessSlot},
        ReplaySource,
    },
};
use ix_trace_rs::implements;

use super::{
    composite_builder::{
        origin, wire_node, CompositeBuildError, ContextComparisonRefusal, OriginalReplayContext,
    },
    function::{LockedSource, ReplayInputs},
    scalar::decode_scalar_falsification,
    witness::DecodeFailure,
};
use crate::core::{
    artifact::Artifact,
    scalar_authority::{ScalarAuthorityError, ScalarReplayBody},
};
use crate::kani::identity::{KaniScalarObligationHarness, ScalarObligationIdentity};
use crate::kani::terminal::ScalarSettlement;

const MAX_CONTEXT_COMPARISON_NESTING: usize = 128;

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
    /// Owner-funded comparison of actual facade context was refused.
    ContextFunding(ContextComparisonRefusal),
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
        original_source: &LockedSource,
        inputs: ReplayInputs,
        function: &str,
        read_limits: CheckedPackageReadLimits,
    ) -> Result<Self, ScalarBuildError> {
        OriginalReplayContext::new(
            original,
            raw_package,
            original_source,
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
            if original_package.as_ref() != self.context.original.as_ref() {
                return Err(ScalarBuildError::BodyMismatch);
            }
        }
        // A harness built outside routed generation retains no artifact package to compare.
        if (available || harness.retains_artifact_package())
            && !harness.matches_artifact_package(artifacts)
        {
            return Err(refuse(ScalarBuildError::Artifacts));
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
        let node = wire_node(original_package, &body.node).map_err(context_error)?;
        let occurrence = origin(&body.occurrence);
        let operands = body
            .operands
            .iter()
            .zip(&values)
            .map(|(operand, value)| {
                let range = IntegerInterval::spanning(
                    Integer::from(operand.range.lower),
                    Integer::from(operand.range.upper),
                );
                let identity = match &operand.child {
                    CheckedScalarOperandChild::GraphChild(child) => OperandIdentity::GraphChild(
                        wire_node(original_package, child).map_err(context_error)?,
                    ),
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
                        OperandIdentity::InlineLiteral
                    }
                };
                Ok(ScalarOperand {
                    value: *value,
                    range,
                    identity,
                })
            })
            .collect::<Result<Vec<_>, ScalarBuildError>>()?;
        let operation = match (identity.operation_identity.as_str(), operands.as_slice()) {
            ("filament.op.integer.add", [left, right]) => ScalarOperation::Add {
                left: left.clone(),
                right: right.clone(),
            },
            ("filament.op.integer.sub", [left, right]) => ScalarOperation::Subtract {
                left: left.clone(),
                right: right.clone(),
            },
            ("filament.op.integer.mul", [left, right]) => ScalarOperation::Multiply {
                left: left.clone(),
                right: right.clone(),
            },
            ("filament.op.integer.negate", [operand]) => ScalarOperation::Negate {
                operand: operand.clone(),
            },
            _ => return Err(ScalarBuildError::Operation),
        };
        let preimage = ParityPreimage {
            node: node.clone(),
            occurrence: occurrence.clone(),
            obligation_kind: body.kind.as_str().to_owned(),
            arguments: operands
                .iter()
                .map(|operand| ParityArgument {
                    identity: operand.identity.clone(),
                    domain: Domain::Range(operand.range.clone()),
                })
                .collect(),
        };
        let obligation =
            fsl_replay::parity_obligation(&preimage).map_err(ScalarBuildError::Identity)?;
        let wire = self.context.inputs.wire(
            self.context.raw_package.clone(),
            RequestTargetWire::function(
                self.context.selection.clone(),
                filament_semantic_value::provenance::OccurrenceKey::new(
                    node.clone(),
                    occurrence.clone(),
                ),
            ),
            ReplaySource::Input(Vec::new()),
            obligation,
            &[],
        );
        self.context
            .check_recompiled_context(&wire)
            .map_err(context_error)?;
        let staged_entries = crate::kani::run::scalar::scalar_staged_entries(harness, artifacts)
            .map_err(|_| ScalarBuildError::Staging)?;
        let limits = harness
            .original_scalar_limits()
            .map_err(|_| ScalarBuildError::Observation)?;
        if self.context.inputs.accounting_limits != limits {
            return Err(ScalarBuildError::Observation);
        }
        Ok(ScalarReplayPlan {
            wire,
            node,
            occurrence,
            kind: body.kind.as_str().to_owned(),
            operation,
            result_range: IntegerInterval::spanning(
                Integer::from(body.result_range.lower),
                Integer::from(body.result_range.upper),
            ),
            limits,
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

/// Driver-owned execution assertion, supplied independently after executing the actual staged
/// artifact. The driver is trusted to execute honestly: these fields are checked ties, not
/// cryptographic or language-level proof of execution. This is not a Kani receipt or backend proof.
#[derive(Clone, Debug)]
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
    /// Actual meter limits installed in that invocation.
    pub limits: filament_exact::ScalarLimits,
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
    limits: filament_exact::ScalarLimits,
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
    /// Original meter limits, supplied by the renderer rather than a replay budget.
    pub const fn scalar_limits(&self) -> filament_exact::ScalarLimits {
        self.limits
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
            || observed.limits != self.limits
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
            limits: self.limits,
            generated: observed.outcome,
        };
        let sent = claim.identity(self.wire.obligation_identity.clone());
        Ok(CompletedScalarReplay {
            wire: self.wire,
            claim,
            sent,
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
    replay_limits: ReplayLimits,
}
impl CompletedScalarReplay {
    /// Exact operator-level facade request; no call is performed inside CG.
    pub fn request(&self) -> (ReplayRequestWire, OperatorClaim, ReplayLimits) {
        (self.wire.clone(), self.claim.clone(), self.replay_limits)
    }
    /// Compare the entire genuine report claim before reading any terminal outcome, then return
    /// the report's result as the scalar settlement (FR-032-AC-20).
    /// # Errors
    /// Another actual-sent claim, including different native evidence or context, refuses.
    #[implements("FR-032-AC-20")]
    pub fn settlement<'r>(
        &self,
        actual_sent: &ScalarSentRequest,
        report: Option<&'r OperatorParityReport>,
        output_admission: &mut OutputAdmission,
    ) -> Result<ScalarSettlement<'r>, ScalarBuildError> {
        if actual_sent.replay_limits != self.replay_limits {
            return Err(ScalarBuildError::SentContext);
        }
        let same_wire = same_wire(&actual_sent.wire, &self.wire, output_admission)
            .map_err(ScalarBuildError::ContextFunding)?;
        if !same_wire {
            return Err(ScalarBuildError::SentContext);
        }
        let actual_claim = actual_sent
            .claim
            .identity(actual_sent.wire.obligation_identity.clone());
        let report = report.ok_or(ScalarBuildError::Report)?;
        if actual_claim != self.sent || report.claim() != &actual_claim {
            return Err(ScalarBuildError::Report);
        }
        Ok(ScalarSettlement::Parity(report.result()))
    }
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
    pub fn setup_settlement(&self) -> Option<ScalarSettlement<'static>> {
        match self {
            Self::Authority(cause) => match cause {
                ScalarAuthorityError::Operation
                | ScalarAuthorityError::Ranges
                | ScalarAuthorityError::Record => Some(ScalarSettlement::CgDefect),
                ScalarAuthorityError::Unavailable
                | ScalarAuthorityError::Occurrence
                | ScalarAuthorityError::Operands(_)
                | ScalarAuthorityError::GeneratedArtifactChanged => None,
            },
            Self::UnavailableFamily(_) => None,
            Self::Playback(_) | Self::Staging | Self::Identity(_) => {
                Some(ScalarSettlement::CgDefect)
            }
            Self::BodyMismatch
            | Self::Context(_)
            | Self::Artifacts
            | Self::Operation
            | Self::Observation
            | Self::Report
            | Self::SentContext
            | Self::ContextFunding(_) => None,
        }
    }
}

impl std::fmt::Debug for ScalarReplayPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScalarReplayPlan")
            .field("operands", &self.operands)
            .field("limits", &self.limits)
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
    pub wire: ReplayRequestWire,
    /// Actual scalar claim passed to the facade.
    pub claim: OperatorClaim,
    /// Actual final facade replay budget (not part of OperatorIdentity).
    pub replay_limits: ReplayLimits,
}

#[implements("FR-032-AC-20")]
pub fn same_wire(
    left: &ReplayRequestWire,
    right: &ReplayRequestWire,
    output_admission: &mut OutputAdmission,
) -> Result<bool, ContextComparisonRefusal> {
    // Package bytes are a cheap first binding. Charge and compare them before touching unrelated
    // caller-owned structures; mismatched package requests stop here.
    charge(output_admission, left.package.bytes().len())?;
    charge(output_admission, right.package.bytes().len())?;
    if left.package != right.package {
        return Ok(false);
    }
    // Charge each remaining actual retained shape incrementally before comparing it.
    charge_wire(left, output_admission)?;
    charge_wire(right, output_admission)?;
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
        accounting_limits,
        stage_limits,
        supplied_limits,
        object_environment,
        declared_domains,
        byte_provision,
        documents,
    } = left;
    Ok(profile_selections == &right.profile_selections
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
        && accounting_limits == &right.accounting_limits
        && stage_limits == &right.stage_limits
        && supplied_limits == &right.supplied_limits
        && object_environment == &right.object_environment
        && declared_domains == &right.declared_domains
        && byte_provision == &right.byte_provision
        && documents == &right.documents)
}

#[implements("FR-032-AC-20")]
fn charge_wire(
    wire: &ReplayRequestWire,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    charge(owner, std::mem::size_of::<ReplayRequestWire>())?;
    charge(owner, wire.backend.len())?;
    charge(owner, wire.profile_selections.len())?;
    for selection in &wire.profile_selections {
        charge(owner, selection.profile().len())?;
        charge(owner, selection.value().len())?;
    }
    charge(owner, wire.dependencies.len())?;
    for dependency in &wire.dependencies {
        charge(owner, std::mem::size_of_val(dependency))?;
        charge(owner, dependency.identity.len())?;
        charge(owner, dependency.sources.len())?;
        for (authority, identity) in &dependency.sources {
            charge(owner, authority.len())?;
            charge(owner, identity.len())?;
        }
        if let Some(rows) = &dependency.refinement_internals {
            charge(owner, rows.len())?;
            for row in rows {
                charge(owner, row.refinement.len())?;
                charge(owner, row.internal.len())?;
                for internal in &row.internal {
                    charge(owner, internal.len())?;
                }
            }
        }
    }
    charge(owner, wire.stage_limits.len())?;
    for (name, _) in &wire.stage_limits {
        charge(owner, name.len())?;
    }
    let environment = wire.state_environment.entries();
    charge(owner, environment.len())?;
    for (name, value) in environment {
        charge(owner, name.len())?;
        charge(owner, value.len())?;
    }
    charge(owner, wire.byte_provision.len())?;
    for (authority, identity, bytes) in &wire.byte_provision {
        charge(owner, authority.len())?;
        charge(owner, identity.len())?;
        charge(owner, bytes.len())?;
    }
    charge(owner, wire.documents.len())?;
    for document in &wire.documents {
        charge(owner, document.len())?;
    }
    for reference in [&wire.invocation, &wire.source_invocation]
        .into_iter()
        .flatten()
    {
        charge(owner, reference.authority.len())?;
        charge(owner, reference.identity.len())?;
        charge(owner, reference.revision_namespace.len())?;
        charge(owner, reference.revision.len())?;
    }
    if let Some(observation) = &wire.observation {
        charge(owner, observation.authority.len())?;
        charge(owner, observation.identity.len())?;
    }
    if let Some(environment) = &wire.object_environment {
        charge(owner, environment.identity().authority.len())?;
        charge(owner, environment.identity().identity.len())?;
    }
    if let Some(certificate) = &wire.certificate {
        charge_json_value(certificate, owner, 0)?;
    }
    charge_replay_source(&wire.source, owner)?;
    charge_request_target(&wire.replay_target, owner)?;
    charge_obligation(&wire.obligation_identity, owner)?;
    charge(owner, std::mem::size_of_val(&wire.accounting_limits))?;
    charge(owner, std::mem::size_of_val(&wire.supplied_limits))?;
    charge(owner, wire.declared_domains.len())?;
    for domain in &wire.declared_domains {
        charge_domain_key(domain.domain(), owner)?;
        charge_finite_bound(domain.bound(), owner)?;
    }
    Ok(())
}

#[implements("FR-032-AC-20")]
fn charge_request_target(
    target: &fsl_replay_base::target::RequestTargetWire,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    charge(owner, std::mem::size_of_val(target))?;
    if let Some(function) = &target.members.function {
        charge_qualified_name(function, owner)?;
    }
    if let Some(function_owner) = &target.members.function_owner {
        charge(owner, function_owner.as_str().len())?;
    }
    if let Some(frame) = &target.members.frame_operation {
        charge_qualified_name(&frame.object, owner)?;
        charge(owner, frame.operation.as_str().len())?;
    }
    if let Some(state_clause) = &target.members.state_clause {
        charge_qualified_name(state_clause, owner)?;
    }
    if let Some(occurrence) = &target.occurrence_key {
        charge_node_key(occurrence.node(), owner)?;
        charge(owner, occurrence.origin().role().as_str().len())?;
    }
    if let Some(over) = &target.over {
        charge(owner, over.population.as_str().len())?;
        charge(owner, over.key.len())?;
    }
    Ok(())
}

#[implements("FR-032-AC-20")]
fn charge_qualified_name(
    name: &fsl_foundation::QualifiedName,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    charge(owner, name.segments().len())?;
    for segment in name.segments() {
        charge(owner, segment.as_str().len())?;
    }
    Ok(())
}

#[implements("FR-032-AC-20")]
fn charge_obligation(
    identity: &ObligationIdentity,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    charge_node_key(identity.node(), owner)?;
    if let Some(model) = identity.model() {
        charge(owner, model.as_str().len())?;
    }
    if let Some(role) = identity.occurrence_role() {
        charge(owner, role.as_str().len())?;
    }
    if let Some(domains) = identity.declared_domains() {
        charge(owner, domains.len())?;
        for bound in domains {
            charge_domain_key(bound.domain(), owner)?;
            charge_finite_bound(bound.bound(), owner)?;
        }
    }
    Ok(())
}

#[implements("FR-032-AC-20")]
fn charge_domain_key(
    key: &filament_semantic_value::bound::DomainKey,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    match key {
        filament_semantic_value::bound::DomainKey::Node { node, path } => {
            charge_node_key(node, owner)?;
            charge(owner, path.len())
        }
        filament_semantic_value::bound::DomainKey::Population { member_type, .. } => {
            charge_node_key(member_type, owner)
        }
    }
}

#[implements("FR-032-AC-20")]
fn charge_finite_bound(
    bound: &fsl_foundation::bound::FiniteBound,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    use fsl_foundation::bound::FiniteBound;
    charge(owner, std::mem::size_of_val(bound))?;
    match bound {
        FiniteBound::Variants { members } => {
            charge(owner, members.len())?;
            for member in members {
                charge(owner, member.len())?;
            }
            Ok(())
        }
        FiniteBound::IntegerRange(interval) => {
            charge_integer(interval.lower(), owner)?;
            charge_integer(interval.upper(), owner)
        }
        FiniteBound::Cardinality { .. } | FiniteBound::Depth { .. } => Ok(()),
    }
}

#[implements("FR-032-AC-20")]
fn charge_node_key(
    key: &filament_exact::NodeKey,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    use filament_exact::{NodePathIter, PathSegmentView};

    #[implements("FR-032-AC-20")]
    fn charge_header(
        view: filament_exact::NodeKeyView<'_>,
        owner: &mut OutputAdmission,
    ) -> Result<(), ContextComparisonRefusal> {
        charge(owner, 1)?;
        charge(owner, view.package().len())?;
        charge(owner, std::mem::size_of::<u64>())
    }

    // Walk nested node keys iteratively so caller-owned identity depth cannot grow the Rust
    // stack. The fixed frame array keeps the funding traversal allocation-free.
    let mut frames: [Option<NodePathIter<'_>>; MAX_CONTEXT_COMPARISON_NESTING + 1] =
        std::array::from_fn(|_| None);
    charge_header(key.view(), owner)?;
    frames[0] = Some(key.view().path());
    let mut depth = 0;
    loop {
        let segment = frames[depth]
            .as_mut()
            .expect("the current traversal frame is present")
            .next();
        match segment {
            None => {
                frames[depth] = None;
                if depth == 0 {
                    return Ok(());
                }
                depth -= 1;
            }
            Some(segment) => {
                charge(owner, std::mem::size_of::<PathSegmentView<'_>>())?;
                match segment {
                    PathSegmentView::Text(text) => charge(owner, text.len())?,
                    PathSegmentView::Node(child) => {
                        if depth == MAX_CONTEXT_COMPARISON_NESTING {
                            return Err(ContextComparisonRefusal::NestingLimit {
                                maximum: MAX_CONTEXT_COMPARISON_NESTING,
                            });
                        }
                        charge_header(child, owner)?;
                        depth += 1;
                        frames[depth] = Some(child.path());
                    }
                }
            }
        }
    }
}

#[implements("FR-032-AC-20")]
fn charge_integer(
    integer: &filament_exact::Integer,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    charge(owner, integer.copy_footprint().bytes)
}

#[implements("FR-032-AC-20")]
fn charge_replay_source(
    source: &ReplaySource,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    match source {
        ReplaySource::Witness(witness) => charge(owner, witness.transcript().len()),
        ReplaySource::Input(assignments) => {
            charge(owner, assignments.len())?;
            for assignment in assignments {
                charge(owner, std::mem::size_of_val(assignment))?;
                charge_node_key(&assignment.parameter, owner)?;
                charge_witness_value(&assignment.value, owner, 0)?;
            }
            Ok(())
        }
        ReplaySource::ClaimFree | ReplaySource::ModelTrace => charge(owner, 1),
        ReplaySource::ObservedTemporal(_)
        | ReplaySource::Hybrid(_)
        | ReplaySource::ModelGraph(_)
        | ReplaySource::ProtocolAnalysis(_) => charge(owner, std::mem::size_of_val(source)),
    }
}

#[implements("FR-032-AC-20")]
fn charge_witness_value(
    value: &fsl_replay_base::witness::value::WitnessValue,
    owner: &mut OutputAdmission,
    depth: usize,
) -> Result<(), ContextComparisonRefusal> {
    use fsl_replay_base::witness::value::WitnessValue;
    if depth >= MAX_CONTEXT_COMPARISON_NESTING {
        return Err(ContextComparisonRefusal::NestingLimit {
            maximum: MAX_CONTEXT_COMPARISON_NESTING,
        });
    }
    charge(owner, std::mem::size_of_val(value))?;
    match value {
        WitnessValue::Text(text)
        | WitnessValue::Uuid(text)
        | WitnessValue::Timestamp(text)
        | WitnessValue::String(text) => charge(owner, text.len()),
        WitnessValue::Enum {
            declaration,
            member,
        } => {
            charge_node_key(declaration, owner)?;
            charge(owner, member.len())
        }
        WitnessValue::Reference {
            universe,
            object_type,
            identity,
        } => {
            charge_node_key(universe.root_type(), owner)?;
            charge(owner, object_type.owner_chain().len())?;
            for declaration in object_type.owner_chain() {
                charge(owner, declaration.package().len())?;
                charge(owner, declaration.node().len())?;
            }
            charge(owner, identity.len())
        }
        WitnessValue::ExactInteger(integer) => charge_integer(integer, owner),
        WitnessValue::Rational {
            numerator,
            denominator,
        } => {
            charge_integer(numerator, owner)?;
            charge_integer(denominator, owner)
        }
        WitnessValue::Decimal { coefficient, scale } => {
            charge_integer(coefficient, owner)?;
            charge_integer(scale, owner)
        }
        WitnessValue::Quantity { magnitude, unit } => {
            charge_quantity_magnitude(magnitude, owner)?;
            match unit {
                filament_exact::UnitId::Declared(node) => charge_node_key(node, owner),
                filament_exact::UnitId::Compound(terms) => {
                    charge(owner, terms.len())?;
                    for (node, exponent) in terms.iter() {
                        charge_node_key(node, owner)?;
                        charge_integer(exponent, owner)?;
                    }
                    Ok(())
                }
            }
        }
        WitnessValue::Option(Some(inner)) => charge_witness_value(inner, owner, depth + 1),
        WitnessValue::Record {
            declaration,
            fields,
        } => {
            charge_node_key(declaration, owner)?;
            charge(owner, fields.len())?;
            for field in fields {
                charge(owner, field.name.len())?;
                if let WitnessSlot::Present(inner) = &field.slot {
                    charge_witness_value(inner, owner, depth + 1)?;
                }
            }
            Ok(())
        }
        WitnessValue::Tuple {
            declaration,
            components,
        } => {
            charge_node_key(declaration, owner)?;
            charge(owner, components.len())?;
            for component in components {
                charge_witness_value(component, owner, depth + 1)?;
            }
            Ok(())
        }
        WitnessValue::Sequence(components)
        | WitnessValue::OrderedSet(components)
        | WitnessValue::Set(components)
        | WitnessValue::Bag(components) => {
            charge(owner, components.len())?;
            for component in components {
                charge_witness_value(component, owner, depth + 1)?;
            }
            Ok(())
        }
        WitnessValue::Union {
            declaration,
            member,
            components,
        } => {
            charge_node_key(declaration, owner)?;
            charge(owner, member.len())?;
            charge(owner, components.len())?;
            for component in components {
                charge_witness_value(component, owner, depth + 1)?;
            }
            Ok(())
        }
        WitnessValue::Boolean(_)
        | WitnessValue::Integer(_)
        | WitnessValue::Float32(_)
        | WitnessValue::Float64(_)
        | WitnessValue::Option(None) => Ok(()),
    }
}

#[implements("FR-032-AC-20")]
fn charge_quantity_magnitude(
    magnitude: &QuantityMagnitude,
    owner: &mut OutputAdmission,
) -> Result<(), ContextComparisonRefusal> {
    match magnitude {
        QuantityMagnitude::Rational {
            numerator,
            denominator,
        } => {
            charge_integer(numerator, owner)?;
            charge_integer(denominator, owner)
        }
        QuantityMagnitude::Decimal { coefficient, scale } => {
            charge_integer(coefficient, owner)?;
            charge_integer(scale, owner)
        }
    }
}

#[implements("FR-032-AC-20")]
fn charge_json_value(
    value: &serde_json::Value,
    owner: &mut OutputAdmission,
    depth: usize,
) -> Result<(), ContextComparisonRefusal> {
    if depth >= MAX_CONTEXT_COMPARISON_NESTING {
        return Err(ContextComparisonRefusal::NestingLimit {
            maximum: MAX_CONTEXT_COMPARISON_NESTING,
        });
    }
    charge(owner, 1)?;
    charge(owner, std::mem::size_of_val(value))?;
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
            Ok(())
        }
        serde_json::Value::String(text) => charge(owner, text.len()),
        serde_json::Value::Array(values) => {
            charge(owner, values.len())?;
            for value in values {
                charge_json_value(value, owner, depth + 1)?;
            }
            Ok(())
        }
        serde_json::Value::Object(values) => {
            charge(owner, values.len())?;
            for (key, value) in values {
                charge(owner, key.len())?;
                charge_json_value(value, owner, depth + 1)?;
            }
            Ok(())
        }
    }
}

#[implements("FR-032-AC-20")]
fn charge(owner: &mut OutputAdmission, units: usize) -> Result<(), ContextComparisonRefusal> {
    owner
        .admit_work(u64::try_from(units).unwrap_or(u64::MAX))
        .map_err(Into::into)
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

#[cfg(test)]
mod context_comparison_tests {
    use super::{
        charge_node_key, charge_witness_value, ContextComparisonRefusal,
        MAX_CONTEXT_COMPARISON_NESTING,
    };
    use filament_exact::{NodeKey, PathSegment};
    use fsl_foundation::budget::{OutputAdmission, OutputAdmissionFailure, OutputAdmissionLimits};
    use fsl_replay_base::witness::value::WitnessValue;
    use ix_trace_rs::trace;

    fn owner(work_units: u64) -> OutputAdmission {
        OutputAdmission::new(OutputAdmissionLimits {
            work_units,
            output_bytes: 0,
        })
    }

    #[trace("FR-032-AC-20")]
    #[test]
    fn context_value_traversal_is_bounded_before_recursing() {
        let mut value = WitnessValue::Integer(0);
        for _ in 0..=MAX_CONTEXT_COMPARISON_NESTING {
            value = WitnessValue::Option(Some(Box::new(value)));
        }
        let mut owner = owner(100_000);
        assert_eq!(
            charge_witness_value(&value, &mut owner, 0),
            Err(ContextComparisonRefusal::NestingLimit {
                maximum: MAX_CONTEXT_COMPARISON_NESTING,
            })
        );
    }

    #[trace("FR-032-AC-20")]
    #[test]
    fn context_value_tight_owner_refusal_is_preserved() {
        let mut owner = owner(0);
        assert_eq!(
            charge_witness_value(&WitnessValue::Boolean(false), &mut owner, 0),
            Err(ContextComparisonRefusal::Admission(
                OutputAdmissionFailure::Work {
                    limit: 0,
                    consumed: 0,
                    requested: std::mem::size_of::<WitnessValue>() as u64,
                }
            ))
        );
    }

    #[trace("FR-032-AC-20")]
    #[test]
    fn context_node_key_traversal_is_bounded_without_recursing() {
        let mut key = NodeKey::new("fixture", vec![PathSegment::Text("leaf".to_owned())], 0)
            .expect("base node key");
        for _ in 0..=MAX_CONTEXT_COMPARISON_NESTING {
            key =
                NodeKey::new("fixture", vec![PathSegment::Node(key)], 0).expect("nested node key");
        }
        let mut owner = owner(100_000);
        assert_eq!(
            charge_node_key(&key, &mut owner),
            Err(ContextComparisonRefusal::NestingLimit {
                maximum: MAX_CONTEXT_COMPARISON_NESTING,
            })
        );
    }
}
