//! Admission of an independently selected retained frame request/envelope pair.

use std::collections::BTreeSet;

use filament_exact::{Cancel, CancelCause, ScalarLimits};
use fsl_foundation::{SettingLimits, SettingName};
use fsl_replay::{CallerLimits, ReplayRefusal, ReplayRequestWire};
#[cfg(test)]
use fsl_replay_base::witness::WitnessPacket;
use fsl_replay_base::{
    identity::{DeclaredDomain, ProfileSelection},
    limits::AccountingLimits,
    result::ReplaySource,
    target::ReplayTarget,
    witness::{EnvelopeSource, FrameCounterexample, WitnessEnvelope},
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
    Payload,
    Anchor,
    Frame,
    PayloadOccurrence,
    Profiles,
    Accounting,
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
    /// Repeated source-keyed provision identity, including identical bytes.
    DuplicateProvision { authority: String, identity: String },
    /// Repeated state-document identity, including identical bytes.
    DuplicateState { authority: String, identity: String },
    /// Repeated native package identity, independent of outer source labels.
    DuplicatePackage(String),
    /// A source-keyed state document disagrees with its original labels.
    StateLabels { authority: String, identity: String },
    /// A recognized provision row has no identical document-channel entry.
    DocumentChannel { authority: String, identity: String },
    /// A neutral package document has no original identity.
    PackageIdentity,
    /// The native model input reader's complete refusal.
    ModelIntake(Box<fsl_semantics_model::model::normalize::ModelRefusal>),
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

#[implements("FR-024-AC-83")]
fn poll(cancel: &Cancel) -> Result<(), RetainedFrameReplayError> {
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

/// Compare literal retained members before any accounting replacement/default.
#[implements("FR-024-AC-81")]
fn compare_pair(
    request: &ReplayRequestWire,
    envelope: &WitnessEnvelope<FrameCounterexample>,
    selected: &OperationSite,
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
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    use RetainedFrameMember as M;
    let missing = RetainedFrameReplayError::Collision;
    compare_metadata_values(
        request,
        packet
            .profile_selections
            .as_deref()
            .ok_or_else(|| missing(M::Profiles))?,
        packet.run_limits.ok_or_else(|| missing(M::Accounting))?,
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
    accounting: ScalarLimits,
    domains: &[DeclaredDomain],
    backend: &str,
    source: &EnvelopeSource,
    cancel: &Cancel,
) -> Result<(), RetainedFrameReplayError> {
    use RetainedFrameMember as M;
    poll(cancel)?;
    same(accounting == request.accounting_limits, M::Accounting)?;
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

/// Admit requested settings and both raw/effective accounting without mutation.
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

/// Preserve identity domains and laziness using neutral native document intake.
#[implements("FR-024-AC-82", "FR-024-AC-83")]
fn admit_documents(
    request: &ReplayRequestWire,
    caller: &CallerLimits,
    cancel: &Cancel,
) -> Result<fsl_model_intake::ModelPackageInput, RetainedFrameReplayError> {
    use fsl_semantics::model::observation::{document_format, document_reference};
    let mut outer = BTreeSet::new();
    for (authority, identity, bytes) in &request.byte_provision {
        poll(cancel)?;
        budget(
            "replay.input_bytes",
            bytes.len() as u64,
            caller.replay.input_bytes,
        )?;
        if !outer.insert((authority.as_str(), identity.as_str())) {
            return Err(RetainedFrameReplayError::DuplicateProvision {
                authority: authority.clone(),
                identity: identity.clone(),
            });
        }
        if document_format(bytes).is_some() {
            if let Some(reference) = document_reference(bytes) {
                if reference.authority != *authority || reference.identity != *identity {
                    return Err(RetainedFrameReplayError::StateLabels {
                        authority: authority.clone(),
                        identity: identity.clone(),
                    });
                }
            }
            if !request.documents.iter().any(|document| document == bytes) {
                return Err(RetainedFrameReplayError::DocumentChannel {
                    authority: authority.clone(),
                    identity: identity.clone(),
                });
            }
        }
    }
    let mut states = BTreeSet::new();
    let mut models = fsl_model_intake::ModelPackageInput::new();
    for bytes in &request.documents {
        poll(cancel)?;
        budget(
            "replay.input_bytes",
            bytes.len() as u64,
            caller.replay.input_bytes,
        )?;
        if document_format(bytes).is_some() {
            if let Some(reference) = document_reference(bytes) {
                if !states.insert((reference.authority.clone(), reference.identity.clone())) {
                    return Err(RetainedFrameReplayError::DuplicateState {
                        authority: reference.authority,
                        identity: reference.identity,
                    });
                }
            }
            // A malformed recognized state document remains on its native channel.
            // Native admission diagnoses a selected missing/malformed observation.
            continue;
        }
        let document = fsl_model_intake::parse_neutral_document(bytes)
            .map_err(|cause| RetainedFrameReplayError::ModelIntake(Box::new(cause)))?;
        let identity = document
            .tree()
            .get("package")
            .and_then(|package| package.get("identity"))
            .and_then(serde_json::Value::as_str)
            .ok_or(RetainedFrameReplayError::PackageIdentity)?
            .to_owned();
        models
            .insert(identity, document, bytes.len() as u64)
            .map_err(|cause| RetainedFrameReplayError::DuplicatePackage(cause.0))?;
    }
    poll(cancel)?;
    Ok(models)
}

#[cfg(test)]
mod tests;
