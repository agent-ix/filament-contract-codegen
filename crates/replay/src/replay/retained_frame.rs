//! Admission of an independently selected retained frame request/envelope pair.

use filament_exact::{Cancel, CancelCause, ScalarLimits};
use fsl_foundation::{SettingLimits, SettingName};
use fsl_model_intake::ModelPackageInput;
#[cfg(any(test, feature = "test-support"))]
use fsl_replay::FrameReplayResult;
use fsl_replay::{
    prepare_frame_replay_selection, CallerLimits, FrameReplayPreparationRefusal, ReplayRefusal,
    ReplayRequestWire,
};
use fsl_replay_base::{
    bounds::ReplayLimits,
    identity::{DeclaredDomain, ProfileSelection},
    limits::{spine_limits::is_replay_wire_stage_setting, AccountingLimits},
    result::ReplaySource,
    target::ReplayTarget,
    witness::{
        EnvelopeSource, FrameCounterexample, WitnessEnvelope, WitnessPacket, WitnessRefusal,
    },
};
use fsl_replay_spine::spine::call_site::OperationSite;
use ix_trace_rs::implements;

/// A retained member that disagrees with independently selected authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetainedFrameMember {
    RequestTarget,
    RequestObligation,
    EnvelopeObligation,
    EnvelopeTarget,
    Clause,
    EnvelopeOccurrence,
    Anchor,
    Frame,
    PayloadOccurrence,
    Profiles,
    Accounting,
    AccountingIdentity,
    RunLimits,
    AccountingLimits,
    Domains,
    Backend,
    TracePosition,
    Source,
}

/// Supplied-input admission failures, separate from producer replay defects.
#[derive(Debug)]
pub enum RetainedFrameReplayError {
    /// A member differs from the selected native item or the other input.
    Collision(RetainedFrameMember),
    /// A requested limit exceeds the caller's grant; neither side is clamped.
    Budget {
        setting: String,
        requested: u64,
        granted: u64,
    },
    /// An unrecognized request setting cannot select a grant.
    Setting(String),
    /// The original request-only owner's complete preparation or association refusal.
    Preparation(Box<FrameReplayPreparationRefusal>),
    /// The original native envelope reader's complete refusal.
    Envelope(WitnessRefusal),
    /// The native frame executor's complete refusal.
    Native(Box<ReplayRefusal>),
    /// The operation-local cancellation cause.
    Cancelled(CancelCause),
}

impl std::fmt::Display for RetainedFrameReplayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "retained frame intake: {self:?}")
    }
}

impl std::error::Error for RetainedFrameReplayError {}

/// Validated retained-frame inputs ready for Driver-owned E9 dispatch.
pub struct RetainedFrameReplayRequest {
    request: ReplayRequestWire,
    models: ModelPackageInput,
    envelope: WitnessEnvelope<FrameCounterexample>,
    limits: ReplayLimits,
}

/// The fixed accounting identity carried by the sole retained-frame format.
pub const ACCOUNTING_IDENTITY: &str = "filament.value.accounting/v2";

/// Identity and independent limits authenticated by the outer retained-frame record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetainedFrameBinding<'a> {
    /// The fixed identity carried by the sole supported format.
    pub accounting_identity: &'a str,
    /// The producer's original run limits, kept separate from logical accounting limits.
    pub run_limits: ScalarLimits,
    /// The original logical accounting limits from the nested replay request.
    pub accounting_limits: ScalarLimits,
}

impl RetainedFrameReplayRequest {
    /// Transfer the wire request, validated witness, models and replay limits to the dispatcher.
    pub fn into_parts(
        self,
    ) -> (
        ReplayRequestWire,
        ModelPackageInput,
        WitnessEnvelope<FrameCounterexample>,
        ReplayLimits,
    ) {
        (self.request, self.models, self.envelope, self.limits)
    }
}

impl RetainedFrameReplayError {
    /// Original native refusal, including one retained by request-only preparation.
    #[implements("FR-024-AC-82")]
    pub fn native_refusal(&self) -> Option<&ReplayRefusal> {
        match self {
            Self::Native(refusal) => Some(refusal),
            Self::Preparation(refusal) => match refusal.as_ref() {
                FrameReplayPreparationRefusal::Native(refusal) => Some(refusal),
                _ => None,
            },
            _ => None,
        }
    }

    /// Complete preparation refusal for typed selection, association and cancellation handling.
    #[implements("FR-024-AC-80", "FR-024-AC-83")]
    pub fn preparation_refusal(&self) -> Option<&FrameReplayPreparationRefusal> {
        match self {
            Self::Preparation(refusal) => Some(refusal),
            _ => None,
        }
    }
}

/// Prepare an original retained request/envelope pair with independently prepared R authority.
///
/// Native preparation borrows R unchanged under the caller's ceilings and token. Literal
/// association and metadata comparison precedes requested-budget admission. The owner transfers
/// its neutral models before the original request is moved into the single native dispatch.
///
/// # Errors
/// Original native preparation/envelope/execution refusal, typed pair collision or requested
/// limit denial, or the supplied operation's cancellation cause. No producer context is rebuilt.
#[implements(
    "FR-024-AC-80",
    "FR-024-AC-81",
    "FR-024-AC-82",
    "FR-024-AC-83",
    "FR-024-AC-84"
)]
pub fn prepare_retained_frame(
    request: ReplayRequestWire,
    packet: WitnessPacket<FrameCounterexample>,
    binding: RetainedFrameBinding<'_>,
    caller: &CallerLimits,
    cancel: &Cancel,
) -> Result<RetainedFrameReplayRequest, RetainedFrameReplayError> {
    check_accounting_identity(binding.accounting_identity)?;
    poll(cancel)?;
    let prepared = prepare_frame_replay_selection(&request, caller, cancel)
        .map_err(|refusal| RetainedFrameReplayError::Preparation(Box::new(refusal)))?;
    let envelope = WitnessEnvelope::reconstruct(packet, caller.replay)
        .map_err(RetainedFrameReplayError::Envelope)?;
    compare_pair(
        prepared.request(),
        &envelope,
        prepared.site(),
        binding,
        cancel,
    )?;
    admit_budgets(prepared.request(), caller, cancel)?;
    let models = prepared.into_model_inputs();
    poll(cancel)?;
    Ok(RetainedFrameReplayRequest {
        request,
        models,
        envelope,
        limits: caller.replay,
    })
}

/// Test-only E9 shim retained for the existing retained-frame behavior tests.
#[cfg(any(test, feature = "test-support"))]
pub fn replay_retained_frame(
    request: ReplayRequestWire,
    packet: WitnessPacket<FrameCounterexample>,
    binding: RetainedFrameBinding<'_>,
    caller: &CallerLimits,
    cancel: &Cancel,
) -> Result<FrameReplayResult, RetainedFrameReplayError> {
    let (request, models, envelope, limits) =
        prepare_retained_frame(request, packet, binding, caller, cancel)?.into_parts();
    #[cfg(test)]
    tests::before_final_poll(cancel);
    poll(cancel)?;
    #[cfg(test)]
    tests::record_dispatch();
    fsl_replay::replay_frame(request, &models, &envelope, limits)
        .map_err(|refusal| RetainedFrameReplayError::Native(Box::new(refusal)))
}

#[implements("FR-024-AC-83")]
fn poll(cancel: &Cancel) -> Result<(), RetainedFrameReplayError> {
    cancel.poll();
    match cancel.cause() {
        Some(cause) => Err(RetainedFrameReplayError::Cancelled(cause)),
        None => Ok(()),
    }
}

#[implements("FR-024-AC-81")]
fn same(admitted: bool, member: RetainedFrameMember) -> Result<(), RetainedFrameReplayError> {
    admitted
        .then_some(())
        .ok_or(RetainedFrameReplayError::Collision(member))
}

#[implements("FR-024-AC-81")]
fn check_accounting_identity(identity: &str) -> Result<(), RetainedFrameReplayError> {
    same(
        identity == ACCOUNTING_IDENTITY,
        RetainedFrameMember::AccountingIdentity,
    )
}

/// Compare literal retained members before any accounting replacement/default.
#[implements("FR-024-AC-81")]
fn compare_pair(
    request: &ReplayRequestWire,
    envelope: &WitnessEnvelope<FrameCounterexample>,
    selected: &OperationSite,
    binding: RetainedFrameBinding<'_>,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    use RetainedFrameMember as M;
    poll(cancel)?;
    let target = &request.replay_target;
    same(
        target.members.frame_operation.as_ref() == Some(&selected.frame_operation)
            && target.members.function.is_none()
            && target.members.function_owner.is_none()
            && target.members.state_clause.is_none()
            && !target.arguments
            && target.occurrence_key.is_none()
            && target.over.is_none(),
        M::RequestTarget,
    )?;
    same(
        &request.obligation_identity == selected.obligation_identity(),
        M::RequestObligation,
    )?;
    same(
        &envelope.obligation_identity() == selected.obligation_identity(),
        M::EnvelopeObligation,
    )?;
    same(
        matches!(envelope.replay_target(), ReplayTarget::FrameOperation(operation)
            if operation == &selected.frame_operation),
        M::EnvelopeTarget,
    )?;
    same(envelope.clause_node() == &selected.frame, M::Clause)?;
    same(
        envelope.occurrence_key() == &selected.frame_occurrence,
        M::EnvelopeOccurrence,
    )?;
    let payload = envelope.family_payload();
    same(payload.anchor == selected.anchor, M::Anchor)?;
    same(payload.frame == selected.frame, M::Frame)?;
    same(
        payload.occurrence == selected.frame_occurrence,
        M::PayloadOccurrence,
    )?;
    same(envelope.trace_position().is_none(), M::TracePosition)?;
    compare_metadata_values(
        request,
        envelope.profile_selections(),
        envelope.run_limits(),
        binding,
        envelope.declared_domains(),
        envelope.backend().as_str(),
        envelope.source(),
        cancel,
    )
}

#[cfg(test)]
#[implements("FR-024-AC-81")]
fn compare_metadata(
    request: &ReplayRequestWire,
    packet: &WitnessPacket<FrameCounterexample>,
    binding: RetainedFrameBinding<'_>,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    use RetainedFrameMember as M;
    check_accounting_identity(binding.accounting_identity)?;
    let missing = RetainedFrameReplayError::Collision;
    compare_metadata_values(
        request,
        packet
            .profile_selections
            .as_deref()
            .ok_or_else(|| missing(M::Profiles))?,
        packet.run_limits.ok_or_else(|| missing(M::RunLimits))?,
        binding,
        packet
            .declared_domains
            .as_deref()
            .ok_or_else(|| missing(M::Domains))?,
        packet
            .backend
            .as_deref()
            .ok_or_else(|| missing(M::Backend))?,
        packet.source.as_ref().ok_or_else(|| missing(M::Source))?,
        cancel,
    )
}

#[implements("FR-024-AC-81")]
fn compare_metadata_values(
    request: &ReplayRequestWire,
    profiles: &[ProfileSelection],
    packet_run_limits: ScalarLimits,
    binding: RetainedFrameBinding<'_>,
    domains: &[DeclaredDomain],
    backend: &str,
    source: &EnvelopeSource,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    use RetainedFrameMember as M;
    poll(cancel)?;
    same(binding.run_limits == packet_run_limits, M::RunLimits)?;
    same(
        binding.accounting_limits == request.accounting_limits,
        M::AccountingLimits,
    )?;
    same(
        binding.run_limits == binding.accounting_limits,
        M::Accounting,
    )?;
    same(backend == request.backend, M::Backend)?;
    same_rows(
        &request.profile_selections,
        Some(profiles),
        M::Profiles,
        cancel,
    )?;
    same_rows(&request.declared_domains, Some(domains), M::Domains, cancel)?;
    match (&request.source, source) {
        (ReplaySource::Witness(left), EnvelopeSource::Witness(right)) => {
            same(left.transcript() == right.transcript(), M::Source)?;
        }
        (ReplaySource::Input(left), EnvelopeSource::Input(right)) => {
            same_rows(left, Some(right), M::Source, cancel)?;
        }
        _ => return Err(RetainedFrameReplayError::Collision(M::Source)),
    }
    poll(cancel)
}

#[implements("FR-024-AC-81", "FR-024-AC-83")]
fn same_rows<T: PartialEq>(
    request: &[T],
    packet: Option<&[T]>,
    member: RetainedFrameMember,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    let packet = packet.ok_or(RetainedFrameReplayError::Collision(member))?;
    same(request.len() == packet.len(), member)?;
    for (left, right) in request.iter().zip(packet) {
        poll(cancel)?;
        same(left == right, member)?;
    }
    Ok(())
}

/// Admit requested and defaulted frame settings and raw/effective accounting without mutation.
#[implements("FR-024-AC-83")]
fn admit_budgets(
    request: &ReplayRequestWire,
    caller: &CallerLimits,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    let stage_grants = caller.bounds();
    let accounting_grants = caller.accounting.bounds();
    for (name, requested) in &request.stage_limits {
        poll(cancel)?;
        let setting = SettingName::from_name(name)
            .ok_or_else(|| RetainedFrameReplayError::Setting(name.clone()))?;
        let granted = match setting {
            SettingName::Stage(stage) => stage_grants
                .iter()
                .find_map(|(key, value)| (*key == stage).then_some(*value)),
            SettingName::Accounting(accounting) => accounting_grants
                .iter()
                .find_map(|(key, value)| (*key == accounting).then_some(*value)),
        }
        .ok_or_else(|| RetainedFrameReplayError::Setting(name.clone()))?;
        budget(name, *requested, granted)?;
    }
    for limits in [
        request.accounting_limits,
        request.effective_accounting_limits(),
    ] {
        for (setting, requested) in AccountingLimits(limits).bounds() {
            poll(cancel)?;
            let granted = accounting_grants
                .iter()
                .find_map(|(key, value)| (*key == setting).then_some(*value))
                .ok_or_else(|| RetainedFrameReplayError::Setting(setting.name().to_owned()))?;
            budget(setting.name(), requested, granted)?;
        }
    }
    // Native frame execution recompiles with the spine limits and admits observations with
    // the observation limits. Its reader ceiling comes directly from the caller.
    let defaults = CallerLimits::default();
    for (setting, requested) in defaults
        .spine
        .bounds()
        .into_iter()
        .chain(defaults.observation.bounds())
        .filter(|(setting, _)| is_replay_wire_stage_setting(*setting))
    {
        poll(cancel)?;
        let name = setting.name();
        if !request.stage_limits.contains_key(name) {
            let granted = stage_grants
                .iter()
                .find_map(|(key, value)| (*key == setting).then_some(*value))
                .ok_or_else(|| RetainedFrameReplayError::Setting(name.to_owned()))?;
            budget(name, requested, granted)?;
        }
    }
    poll(cancel)
}

#[implements("FR-024-AC-83")]
fn budget(name: &str, requested: u64, granted: u64) -> Result<(), RetainedFrameReplayError> {
    if requested > granted {
        Err(RetainedFrameReplayError::Budget {
            setting: name.to_owned(),
            requested,
            granted,
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
