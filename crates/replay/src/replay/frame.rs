//! Native replay of a frame counterexample: a Kani falsification of an operation's frame is put
//! before FSL's `replay_frame` as a request and an envelope built here.
//!
//! The driver supplies its selected CG frame item and FSL's typed frame target. This adapter
//! compares their package, request, and complete occurrence association with the checked package
//! and operation site that [`fsl_replay::call_site`] locates for the proved unit. The target is
//! copied into the packet and request; the packet retains the selected frame occurrence.
//!
//! The obligation identity comes from FSL's selected producer claim. The witness is the real playback:
//! decoded against the harness's `state_fields` by the one decoder and rendered by the one adapter
//! rendering function. The harness is tied to the replay by checks, not by the identity: the
//! property is a frame over exactly the state fields, the scope names the operation, anchor and
//! frame the call site names, every decoded value is in its field's range, and the pre snapshot
//! the invocation names holds the decoded values once producer identity is available.
//!
//! The envelope's `declared_domains` is empty until QSL-345 settles the declared-domain key and
//! refuses an empty declaration; no key shape is adopted here before then (FR-024-AC-29).

use std::{collections::BTreeMap, fmt};

mod typed;

use filament_contract_model::{CheckedPackageLockV2, CheckedPackageV2, ContractSourceV1};
use filament_exact::NodeKey;
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_foundation::InvalidQualifiedName;
use fsl_package::ObligationIdentity;
#[cfg(any(test, feature = "test-support"))]
use fsl_replay::FrameReplayResult;
use fsl_replay::{decode_replay_request, ReplayRefusal, ReplayRequestWire};
use fsl_replay_base::{
    bounds::ReplayLimits,
    outcome::call_site_refusal::{CallSiteRefusal, OperationName},
    result::ReplaySource,
    target::{FrameOperation, ReplayTargetMembers, RequestTargetWire},
    witness::{
        ClaimedChange, EnvelopeSource, FrameCounterexample, MalformedTranscript, WitnessEnvelope,
        WitnessPacket, WitnessRefusal, WitnessValue,
    },
};
use fsl_replay_spine::spine::call_site::OperationSite;
use fsl_semantics::model::observation::DocumentRef;
use ix_trace_rs::implements;
use serde::Deserialize;

use crate::{
    kani::{
        abi::{KaniBindingRole, KaniPrimitiveType},
        generate::typed_value::TypedValueIdentity,
        identity::{ObligationBinding, StateFrameIdentity, StateFrameProperty, StateUnrangedField},
        output::playback::{Playback, WitnessDecodeLimits},
        terminal::ReplaySettlement,
    },
    replay::{
        e9::FrameReplayRequest,
        function::{render_witness, DependencyLockError, ProvidedDocument, ReplayInputs},
        obligation::{frame_identity, frame_kind, ObligationIdentityError},
        state_clause::{IntegerValue, ObjectRef, SnapshotLink, SnapshotPopulation},
        witness::{decode_playback, DecodeFailure},
    },
};

/// Everything one frame replay needs beyond the proved unit. It names no obligation identity or
/// witness transcript: the former must come from FSL, while the latter uses parsed playback.
#[derive(Clone, Debug)]
pub struct FrameReplayInputs<'a> {
    /// The proving run's lock. A frame replay selects by the operation, so no function is named.
    pub run: ReplayInputs,
    /// The domain package documents the unit's `model` declarations select.
    pub packages: Vec<ProvidedDocument>,
    /// The invocation document and its pre and post snapshots.
    pub state_documents: Vec<ProvidedDocument>,
    /// The operation whose frame the counterexample refutes.
    pub operation: OperationName,
    /// The independently selected admitted CG frame item.
    pub selected_item: SelectedFrameItem<'a>,
    /// The driver's FSL target and its association to that item.
    pub selected_target: Option<SelectedFrameTarget>,
    /// The `filament.state.invocation/v1` document.
    pub invocation: DocumentRef,
    /// The change the counterexample claims.
    pub change: ClaimedChange,
    /// The identity of the falsified frame harness, as the generator persisted it.
    pub harness: StateFrameIdentity,
    /// The bounded parse of the falsified run's complete retained backend output.
    pub playback: Playback<'a>,
    /// The caller's requested decode bounds; replay narrows them by the proving run's bounds.
    pub requested_decode_limits: WitnessDecodeLimits,
}

/// An admitted CG package and the driver's selected frame request.
#[derive(Clone, Copy, Debug)]
pub struct SelectedFrameItem<'a> {
    /// The admitted package that owns the selected item.
    pub package: &'a CheckedPackageV2,
    /// The selected item's request position.
    pub request_index: usize,
    /// The complete occurrence retained for the selected frame.
    pub occurrence: &'a OccurrenceKey,
}

/// A FSL frame target associated with one CG request position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectedFrameTarget {
    /// The exact FSL target, including its declaring owner.
    pub operation: FrameOperation,
    /// The admitted CG package identity to which the target was attached.
    pub package_id: ContractSourceV1,
    /// The request position to which the target was attached.
    pub request_index: usize,
    /// The complete selected frame occurrence.
    pub occurrence: OccurrenceKey,
}

#[derive(Deserialize)]
struct LocatedPackageIdentity {
    name: Box<str>,
    lock: CheckedPackageLockV2,
}

/// The selected target member that failed to bind to the selected CG item or FSL site.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectedTargetMember {
    /// No target was supplied.
    Missing,
    /// The attached package differs from the admitted CG package.
    Package,
    /// The attached request position differs from the selected item.
    RequestIndex,
    /// The selected occurrence differs from the located FSL frame occurrence.
    ItemOccurrence,
    /// The attached occurrence differs from the selected item.
    TargetOccurrence,
    /// The target's declaring object differs from FSL's declaring object.
    DeclaringOwner,
    /// The target's operation differs from FSL's operation.
    Operation,
}

impl fmt::Display for SelectedTargetMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "missing target",
            Self::Package => "package identity",
            Self::RequestIndex => "request index",
            Self::ItemOccurrence => "selected item occurrence",
            Self::TargetOccurrence => "target occurrence",
            Self::DeclaringOwner => "declaring owner",
            Self::Operation => "operation",
        })
    }
}

#[ix_trace_rs::string_edge]
fn selected_target_mismatch(
    item: &SelectedFrameItem<'_>,
    located: &LocatedPackageIdentity,
    target: &SelectedFrameTarget,
    site: &OperationSite,
) -> Option<SelectedTargetMember> {
    let package_id = ContractSourceV1 {
        name: item.package.name().into(),
        lock: item.package.lock().clone(),
    };
    if package_id.name != located.name || package_id.lock != located.lock {
        return Some(SelectedTargetMember::Package);
    }
    if target.package_id != package_id {
        return Some(SelectedTargetMember::Package);
    }
    if target.request_index != item.request_index {
        return Some(SelectedTargetMember::RequestIndex);
    }
    if item.occurrence != &site.frame_occurrence {
        return Some(SelectedTargetMember::ItemOccurrence);
    }
    if target.occurrence != *item.occurrence {
        return Some(SelectedTargetMember::TargetOccurrence);
    }
    if target.operation.object != site.frame_operation.object {
        return Some(SelectedTargetMember::DeclaringOwner);
    }
    if target.operation.operation != site.frame_operation.operation {
        return Some(SelectedTargetMember::Operation);
    }
    None
}

/// The member of the harness's scope that is not the one the replay names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScopeMember {
    /// The operation's name.
    Operation,
    /// The operation's `operation_anchor` node.
    Anchor,
    /// The operation's `frame` node.
    Frame,
}

/// A frame packet or request member that disagrees with FSL's selected claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameClaimMember {
    /// The request's obligation identity.
    RequestIdentity,
    /// The envelope's obligation identity.
    EnvelopeIdentity,
    /// The envelope's frame node.
    EnvelopeFrame,
    /// The envelope's frame occurrence.
    EnvelopeOccurrence,
    /// The payload's frame node.
    PayloadFrame,
    /// The payload's frame occurrence.
    PayloadOccurrence,
}

impl fmt::Display for FrameClaimMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::RequestIdentity => "request obligation identity",
            Self::EnvelopeIdentity => "envelope obligation identity",
            Self::EnvelopeFrame => "envelope frame node",
            Self::EnvelopeOccurrence => "envelope frame occurrence",
            Self::PayloadFrame => "payload frame node",
            Self::PayloadOccurrence => "payload frame occurrence",
        })
    }
}

impl fmt::Display for ScopeMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Operation => "operation",
            Self::Anchor => "anchor",
            Self::Frame => "frame",
        })
    }
}

/// Why the decoded pre state is not the pre snapshot the invocation names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreStateFault {
    /// The invocation document is not among the provided documents.
    InvocationNotProvided,
    /// The invocation document is not JSON of the shape `state_clause` writes, or does not
    /// address its state object by population and key or name its pre snapshot.
    InvocationUnreadable,
    /// The pre snapshot the invocation names is not among the provided documents.
    PreNotProvided {
        /// The two labels (authority, identity) the invocation names.
        reference: DocumentRef,
    },
    /// The pre snapshot is not JSON.
    PreUnreadable,
    /// The pre snapshot holds no such object in a population of that name.
    ObjectMissing {
        /// The population the invocation's `self` names.
        population: String,
        /// The object key the invocation's `self` names.
        key: String,
    },
    /// The object holds no value for the state field.
    FieldMissing {
        /// The state field.
        field: String,
    },
    /// The object's value for the state field is no `i64` integer.
    FieldNotInteger {
        /// The state field.
        field: String,
    },
    /// The snapshot's value is not the one the playback decoded.
    Differs {
        /// The state field.
        field: String,
        /// The value the playback decoded.
        decoded: i64,
        /// The value the pre snapshot holds.
        snapshot: i64,
    },
}

impl fmt::Display for PreStateFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvocationNotProvided => f.write_str("the invocation is not a provided document"),
            Self::InvocationUnreadable => {
                f.write_str("the invocation is not a readable invocation document")
            }
            Self::PreNotProvided { reference } => {
                write!(
                    f,
                    "the pre snapshot {reference:?} is not a provided document"
                )
            }
            Self::PreUnreadable => f.write_str("the pre snapshot is not readable JSON"),
            Self::ObjectMissing { population, key } => {
                write!(
                    f,
                    "the pre snapshot holds no object `{key}` of `{population}`"
                )
            }
            Self::FieldMissing { field } => {
                write!(f, "the pre snapshot's object holds no value for `{field}`")
            }
            Self::FieldNotInteger { field } => {
                write!(f, "the pre snapshot's `{field}` is not an `i64` integer")
            }
            Self::Differs {
                field,
                decoded,
                snapshot,
            } => write!(
                f,
                "the playback decoded `{field}` as {decoded} and the pre snapshot holds {snapshot}"
            ),
        }
    }
}

/// Why a frame replay produced no result.
#[derive(Debug)]
pub enum FrameReplayError {
    /// The original emitted package could not be retained for replay.
    RawPackage(filament_canonical::ReadError),
    /// The selected frame target does not bind to the admitted CG item and located FSL site.
    SelectedTarget(SelectedTargetMember),
    /// The lock's dependency selections are not admitted.
    Dependencies(DependencyLockError),
    /// FSL could not compile the unit or find the operation's frame in it.
    CallSite(Box<CallSiteRefusal>),
    /// FCD package documents were refused before locating or replaying the frame.
    ModelIntake(Box<fsl_semantics_model::model::normalize::ModelRefusal>),
    /// A qualified name built from the operation's identifiers is not admitted.
    Name(InvalidQualifiedName),
    /// The harness text would change the witness transcript's field boundaries.
    Transcript(MalformedTranscript),
    /// The envelope this adapter built is not one FSL admits.
    Envelope(WitnessRefusal),
    /// FSL refused the request or the envelope before settling a result. The persisted unranged
    /// fields are context, not a claim that any one of them caused FSL's refusal.
    Refused {
        /// FSL's original refusal and catalog code.
        refusal: Box<ReplayRefusal>,
        /// Fields the harness drew without an `i64` domain, with their persisted reasons.
        unranged: Vec<StateUnrangedField>,
    },
    /// The harness's property is not a frame.
    NotAFrame,
    /// The harness's granted and checked fields are not exactly its state fields.
    FieldSetMismatch {
        /// Every field the harness draws, in draw order.
        state_fields: Vec<String>,
        /// The fields the frame grants.
        granted: Vec<String>,
        /// The fields the frame checks unchanged.
        checked: Vec<String>,
    },
    /// The playback does not decode against the harness.
    Decode(DecodeFailure),
    /// The retained typed views differ from the independently selected views.
    TypedValueIdentityMismatch,
    /// A typed playback value differs from the invocation's framed state or argument.
    TypedObservationMismatch {
        /// The authored model field or parameter name.
        name: String,
        /// Whether this slot is an operation argument.
        parameter: bool,
    },
    /// A decoded value lies outside its state field's declared range.
    OutOfDomain {
        /// The state field.
        field: String,
        /// The decoded value.
        value: i64,
    },
    /// The decoded pre state is not the pre snapshot the invocation names.
    PreState(PreStateFault),
    /// The harness's scope is not the operation, anchor and frame the replay names.
    ScopeMismatch {
        /// The member that differs.
        member: ScopeMember,
        /// What the harness's scope holds.
        harness: String,
        /// What the replay names.
        named: String,
    },
    /// The frame obligation has no identity.
    Identity(ObligationIdentityError),
    /// A request or packet member no longer names FSL's selected frame claim.
    ClaimMismatch(FrameClaimMember),
    /// The harness's FSL `ObligationIdentity` (node, model and ordinal) differs from the identity
    /// minted from FSL's selected operation site (FR-024-AC-73).
    ObligationIdentityMismatch,
}

impl fmt::Display for FrameReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RawPackage(cause) => cause.fmt(f),
            Self::SelectedTarget(member) => write!(f, "selected frame target: {member}"),
            Self::Dependencies(cause) => cause.fmt(f),
            Self::CallSite(refusal) => write!(f, "the operation was not located: {refusal}"),
            Self::ModelIntake(cause) => write!(f, "model package intake was refused: {cause:?}"),
            Self::Name(cause) => write!(f, "the operation's name is not admitted: {cause}"),
            Self::Transcript(cause) => write!(f, "the witness transcript is not admitted: {cause}"),
            Self::Envelope(cause) => write!(f, "the envelope is not admitted: {cause}"),
            Self::Refused { refusal, unranged } => write!(
                f,
                "the frame replay was refused: {refusal}; harness unranged fields: {unranged:?}"
            ),
            Self::NotAFrame => f.write_str("the harness's property is not a frame"),
            Self::FieldSetMismatch {
                state_fields,
                granted,
                checked,
            } => write!(
                f,
                "the frame grants {granted:?} and checks {checked:?}, not the state fields \
                 {state_fields:?}"
            ),
            Self::Decode(cause) => write!(
                f,
                "the playback does not decode against the harness: {} ({}: {})",
                cause.code, cause.source_id, cause.context
            ),
            Self::TypedValueIdentityMismatch => f.write_str(
                "the frame's retained typed views differ from those of the selected rule",
            ),
            Self::TypedObservationMismatch { name, parameter } => {
                let slot = if *parameter {
                    "parameter"
                } else {
                    "pre-state field"
                };
                write!(
                    f,
                    "the playback's {slot} `{name}` differs from the invocation"
                )
            }
            Self::OutOfDomain { field, value } => {
                write!(
                    f,
                    "the decoded `{field}` = {value} is outside its declared range"
                )
            }
            Self::PreState(fault) => {
                write!(f, "the pre state is not tied to the invocation: {fault}")
            }
            Self::ScopeMismatch {
                member,
                harness,
                named,
            } => write!(
                f,
                "the harness's {member} is `{harness}` and the replay names `{named}`"
            ),
            Self::Identity(cause) => write!(f, "the frame obligation has no identity: {cause}"),
            Self::ClaimMismatch(member) => {
                write!(f, "the {member} differs from FSL's selected frame claim")
            }
            Self::ObligationIdentityMismatch => f.write_str(
                "the harness's obligation identity differs from the one FSL's selected site mints",
            ),
        }
    }
}

impl std::error::Error for FrameReplayError {}

/// A frame replay failure, read as the settlement of a falsified run (FR-029): the failures this
/// repository raised carry no FSL code and are defects, and the FSL refusals read by their walked
/// content.
impl<'a> From<&'a FrameReplayError> for ReplaySettlement<'a> {
    fn from(error: &'a FrameReplayError) -> Self {
        match error {
            FrameReplayError::SelectedTarget(_) => Self::CgDefect,
            FrameReplayError::Dependencies(cause) => cause.into(),
            FrameReplayError::CallSite(refusal) => refusal.as_ref().into(),
            FrameReplayError::ModelIntake(_) => Self::CgDefect,
            FrameReplayError::RawPackage(_)
            | FrameReplayError::Name(_)
            | FrameReplayError::Transcript(_)
            | FrameReplayError::Envelope(_)
            | FrameReplayError::NotAFrame
            | FrameReplayError::FieldSetMismatch { .. }
            | FrameReplayError::Decode(_)
            | FrameReplayError::TypedValueIdentityMismatch
            | FrameReplayError::TypedObservationMismatch { .. }
            | FrameReplayError::OutOfDomain { .. }
            | FrameReplayError::PreState(_)
            | FrameReplayError::ScopeMismatch { .. }
            | FrameReplayError::Identity(_)
            | FrameReplayError::ClaimMismatch(_)
            | FrameReplayError::ObligationIdentityMismatch => Self::CgDefect,
            FrameReplayError::Refused { refusal, .. } => Self::Refused(refusal),
        }
    }
}

/// A frame counterexample ready to replay: FSL's request and the packet the envelope is
/// reconstructed from.
pub struct FrameReplay {
    /// The request supplying the package reference, byte provision and limits.
    pub wire: ReplayRequestWire,
    /// The envelope's members. `clause_node` is the payload's frame node and `occurrence_key`
    /// its frame occurrence.
    pub packet: WitnessPacket<FrameCounterexample>,
    /// FSL's independently selected claim, retained against later packet or request changes.
    selected: SelectedFrameClaim,
    /// The caller's configured replay reader bound.
    replay_limits: ReplayLimits,
    /// Persisted context for FSL refusals; an unranged field is not necessarily their cause.
    unranged: Vec<StateUnrangedField>,
}

struct SelectedFrameClaim {
    identity: ObligationIdentity,
    frame: NodeKey,
    occurrence: OccurrenceKey,
}

/// A frame harness is a frame over its state only when its granted and checked fields, taken
/// together, are exactly its state fields: a field neither granted nor checked, one both granted
/// and checked and one named though the harness does not draw it each refuse. A state field
/// listed twice is refused by the decoder (`cg_witness_schema_duplicate_binding`) and by
/// `StateFrameIdentity::from_record`.
fn field_set_matches(harness: &StateFrameIdentity) -> Result<(), FrameReplayError> {
    let StateFrameProperty::Frame { granted, checked } = &harness.property else {
        return Err(FrameReplayError::NotAFrame);
    };
    let mut named = granted.iter().chain(checked).collect::<Vec<_>>();
    named.sort();
    let mut drawn = harness.state_fields.iter().collect::<Vec<_>>();
    drawn.sort();
    if named == drawn {
        Ok(())
    } else {
        Err(FrameReplayError::FieldSetMismatch {
            state_fields: harness.state_fields.clone(),
            granted: granted.clone(),
            checked: checked.clone(),
        })
    }
}

/// The values the playback decodes to, one `i64` per state field in draw order, each inside its
/// declared range, with the check text the decode names. A field with no declared range is
/// decoded and not range-checked.
fn decoded_state(
    harness: &StateFrameIdentity,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<(String, Vec<(String, i64)>), FrameReplayError> {
    let bindings = harness
        .state_fields
        .iter()
        .map(|field| ObligationBinding {
            identifier: field.clone(),
            role: KaniBindingRole::Argument,
            primitive_type: KaniPrimitiveType::I64,
            integer_bounds: None,
            dependencies: Vec::new(),
        })
        .collect::<Vec<_>>();
    let decoded = decode_playback(
        harness.harness_symbol.as_str(),
        harness.module_symbol.as_str(),
        &bindings,
        playback,
        limits,
    )
    .map_err(FrameReplayError::Decode)?;
    let values = decoded
        .values
        .into_iter()
        .map(|(field, value)| {
            // Every binding above is an `i64`, so the decoder yields only integers; the Boolean
            // arm handles FSL's Boolean witness encoding explicitly.
            let integer = match value {
                WitnessValue::Integer(integer) => i64::try_from(integer).map_err(|_| {
                    FrameReplayError::Decode(DecodeFailure::new(
                        "kani_witness_i64_overflow",
                        harness.harness_symbol.as_str(),
                        &field,
                    ))
                })?,
                WitnessValue::Boolean(boolean) => i64::from(boolean),
                WitnessValue::ExactInteger(_)
                | WitnessValue::Enum { .. }
                | WitnessValue::Text(_)
                | WitnessValue::String(_)
                | WitnessValue::Uuid(_)
                | WitnessValue::Timestamp(_)
                | WitnessValue::Rational { .. }
                | WitnessValue::Decimal { .. }
                | WitnessValue::Float32(_)
                | WitnessValue::Float64(_)
                | WitnessValue::Quantity { .. }
                | WitnessValue::Reference { .. }
                | WitnessValue::Option(_)
                | WitnessValue::Record { .. }
                | WitnessValue::Tuple { .. }
                | WitnessValue::Union { .. }
                | WitnessValue::Sequence(_)
                | WitnessValue::OrderedSet(_)
                | WitnessValue::Set(_)
                | WitnessValue::Bag(_) => {
                    return Err(FrameReplayError::Decode(DecodeFailure::new(
                        "kani_witness_unsupported_value",
                        harness.harness_symbol.as_str(),
                        &field,
                    )))
                }
            };
            Ok((field, integer))
        })
        .collect::<Result<Vec<_>, FrameReplayError>>()?;
    let out_of_range = values.iter().find(|(field, value)| {
        harness
            .domains
            .iter()
            .find(|domain| domain.field == *field)
            .is_some_and(|domain| !(domain.minimum..=domain.maximum).contains(value))
    });
    match out_of_range {
        Some((field, value)) => Err(FrameReplayError::OutOfDomain {
            field: field.clone(),
            value: *value,
        }),
        None => Ok((decoded.check_text, values)),
    }
}

/// The provided document declaring the requested two identity labels (authority, identity).
fn provided<'a>(documents: &'a [ProvidedDocument], reference: &DocumentRef) -> Option<&'a [u8]> {
    documents
        .iter()
        .find(|document| {
            serde_json::from_slice::<DocumentIdentityRead>(&document.bytes)
                .is_ok_and(|read| read.identity.matches(reference))
        })
        .map(|document| document.bytes.as_slice())
}

/// The members of the invocation document this check reads, as `state_clause` writes them.
#[derive(Deserialize)]
struct InvocationRead {
    #[serde(rename = "self")]
    self_object: ObjectRef,
    pre: SnapshotLink,
}

#[derive(Deserialize)]
struct DocumentIdentityRead {
    identity: DocumentRefRead,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DocumentRefRead {
    authority: String,
    identity: String,
}

impl DocumentRefRead {
    fn matches(&self, reference: &DocumentRef) -> bool {
        self.authority == reference.authority && self.identity == reference.identity
    }
}

/// The members of a snapshot document this check reads, as `state_clause` writes them.
#[derive(Deserialize)]
struct SnapshotRead {
    populations: Vec<SnapshotPopulation>,
}

/// The fields of the state object the invocation's `self` addresses, in the pre snapshot it
/// names. This tie reads provided document values under their declared identities; it does not
/// compute or compare their digests. A document that is absent or not of the written shape is
/// this check's refusal: it cannot tie a pre state it cannot read.
fn pre_fields(
    invocation: &DocumentRef,
    documents: &[ProvidedDocument],
) -> Result<BTreeMap<String, IntegerValue>, PreStateFault> {
    let bytes = documents
        .iter()
        .find(|document| {
            serde_json::from_slice::<DocumentIdentityRead>(&document.bytes)
                .is_ok_and(|read| read.identity.matches(invocation))
        })
        .map(|document| document.bytes.as_slice())
        .ok_or(PreStateFault::InvocationNotProvided)?;
    let InvocationRead {
        self_object: ObjectRef { population, key },
        pre,
    } = serde_json::from_slice(bytes).map_err(|_| PreStateFault::InvocationUnreadable)?;
    let reference = pre.reference();
    let snapshot =
        provided(documents, &reference).ok_or(PreStateFault::PreNotProvided { reference })?;
    let SnapshotRead { populations } =
        serde_json::from_slice(snapshot).map_err(|_| PreStateFault::PreUnreadable)?;
    populations
        .into_iter()
        .filter(|candidate| candidate.population == population)
        .flat_map(|candidate| candidate.objects)
        .find(|object| object.key == key)
        .map(|object| object.fields)
        .ok_or(PreStateFault::ObjectMissing { population, key })
}

/// Checks that the pre snapshot the invocation names holds, for the object its `self` addresses,
/// the value the playback decoded for every state field. This is a check of the documents the
/// caller supplied against the run, not a document built here.
fn tie_pre_state(
    invocation: &DocumentRef,
    documents: &[ProvidedDocument],
    values: &[(String, i64)],
) -> Result<(), PreStateFault> {
    let fields = pre_fields(invocation, documents)?;
    values.iter().try_for_each(|(field, decoded)| {
        let held = fields
            .get(field)
            .ok_or_else(|| PreStateFault::FieldMissing {
                field: field.clone(),
            })?;
        let snapshot = held
            .integer
            .parse::<i64>()
            .map_err(|_| PreStateFault::FieldNotInteger {
                field: field.clone(),
            })?;
        if snapshot == *decoded {
            Ok(())
        } else {
            Err(PreStateFault::Differs {
                field: field.clone(),
                decoded: *decoded,
                snapshot,
            })
        }
    })
}

/// `member` of the harness's scope against the node the call site names.
fn same_node(
    member: ScopeMember,
    harness: &filament_contract_model::CheckedNodeId,
    keys: Option<&fsl_package::wire_id::WireGraph>,
    named: &filament_exact::NodeKey,
) -> Result<(), FrameReplayError> {
    if keys.and_then(|keys| keys.key(harness).ok()).as_ref() == Some(named) {
        Ok(())
    } else {
        Err(FrameReplayError::ScopeMismatch {
            member,
            harness: format!("{harness:?}"),
            named: named.to_string(),
        })
    }
}

impl FrameReplay {
    /// Checks the harness against the operation and its playback, compiles the proved unit
    /// against its domain packages and dependencies, locates `inputs.operation` in it, validates
    /// the selected target association, and builds the request and envelope for the claimed change.
    ///
    /// The harness's property must be a frame over exactly its state fields, its scope must name
    /// the operation requested, its playback must decode against its state fields, and every
    /// decoded value must lie in its field's declared range, all before the unit is compiled. The
    /// parsed playback must fit both the requested bounds and the proving run's bounds; the
    /// selected package, request, occurrence, and FSL target must agree before packet or request
    /// construction. The call site's anchor and frame must then be the harness's, and the pre snapshot the
    /// invocation names must hold the decoded values. The obligation identity and the witness
    /// transcript are built here from the call site, the harness and the decoded playback.
    ///
    /// # Errors
    ///
    /// [`FrameReplayError`] when a check above fails, the lock's dependencies are not admitted,
    /// FSL does not compile the unit or find the operation's frame, or the witness transcript is
    /// not admitted.
    pub fn new(inputs: FrameReplayInputs<'_>) -> Result<Self, FrameReplayError> {
        Self::new_with_typed_values(inputs, &[])
    }

    /// Prepare a typed frame replay using independently selected owner views in frame draw order.
    /// The selected views must match the proving harness before any replay values are decoded.
    #[implements("FR-015-AC-181")]
    pub fn new_with_typed_values(
        inputs: FrameReplayInputs<'_>,
        selected_values: &[TypedValueIdentity],
    ) -> Result<Self, FrameReplayError> {
        let FrameReplayInputs {
            run,
            packages,
            state_documents,
            operation,
            selected_item,
            selected_target,
            invocation,
            change,
            harness,
            playback,
            requested_decode_limits,
        } = inputs;
        let kind = frame_kind(&harness.property).ok_or(FrameReplayError::NotAFrame)?;
        if harness.typed_values != selected_values {
            return Err(FrameReplayError::TypedValueIdentityMismatch);
        }
        field_set_matches(&harness)?;
        if harness.scope.operation != operation.operation.as_str() {
            return Err(FrameReplayError::ScopeMismatch {
                member: ScopeMember::Operation,
                harness: harness.scope.operation,
                named: operation.operation.as_str().to_owned(),
            });
        }
        let limits = WitnessDecodeLimits {
            bytes: requested_decode_limits.bytes.min(run.decode_limits.bytes),
            values: requested_decode_limits.values.min(run.decode_limits.values),
        };
        let (check_text, values, typed_values) = if selected_values.is_empty() {
            let (check_text, values) = decoded_state(&harness, &playback, limits)?;
            (check_text, values, Vec::new())
        } else {
            let (check_text, typed_values) = typed::decode(
                &harness,
                selected_item.package,
                &playback,
                limits,
                run.accounting_limits.work_units,
            )?;
            (check_text, Vec::new(), typed_values)
        };
        let (run, dependencies, clocks) = run.admit().map_err(FrameReplayError::Dependencies)?;
        let replay_limits = run.replay_limits;
        let model_packages = crate::replay::intake::package_input(
            packages.iter().map(|package| package.bytes.as_slice()),
        )
        .map_err(|cause| FrameReplayError::ModelIntake(Box::new(cause)))?;
        let located = crate::call_site_context()
            .call_site::<fsl_package::UseEmissionBudget, _>(
                run.source.source_identity(),
                fsl_replay_spine::spine::call_site::CallSiteUnit::new(
                    run.package_name.clone(),
                    &run.source.identity,
                    &run.source.bytes,
                ),
                &model_packages,
                &dependencies,
                &clocks,
                &operation,
            )
            .map_err(FrameReplayError::CallSite)?;
        let keys = crate::core::ir::node_key::producer_node_keys(&located.package);
        let located_identity: LocatedPackageIdentity = serde_json::from_slice(&located.package)
            .map_err(|_| FrameReplayError::SelectedTarget(SelectedTargetMember::Package))?;
        let raw_package = fsl_replay_base::request::ReplayPackage::read(&located.package, u64::MAX)
            .map_err(FrameReplayError::RawPackage)?;
        let site = located.site;
        let selected_target = selected_target.ok_or(FrameReplayError::SelectedTarget(
            SelectedTargetMember::Missing,
        ))?;
        if let Some(member) =
            selected_target_mismatch(&selected_item, &located_identity, &selected_target, &site)
        {
            return Err(FrameReplayError::SelectedTarget(member));
        }
        same_node(
            ScopeMember::Anchor,
            &harness.scope.anchor,
            keys.as_ref(),
            &site.anchor,
        )?;
        same_node(
            ScopeMember::Frame,
            &harness.scope.frame,
            keys.as_ref(),
            &site.frame,
        )?;
        let obligation = frame_identity(&site, kind).map_err(FrameReplayError::Identity)?;
        if harness.obligation != obligation {
            return Err(FrameReplayError::ObligationIdentityMismatch);
        }
        let selected = SelectedFrameClaim {
            identity: obligation.clone(),
            frame: site.frame.clone(),
            occurrence: selected_item.occurrence.clone(),
        };
        let OperationSite { anchor, frame, .. } = site;
        let mut bindings = values
            .iter()
            .map(|(field, value)| (field.as_str(), value.to_string()))
            .collect::<Vec<_>>();
        for draw in &typed_values {
            let encoded = match &draw.value {
                WitnessValue::Integer(value) => value.to_string(),
                WitnessValue::Boolean(value) => value.to_string(),
                value => value.to_value_text().map_err(|_| {
                    FrameReplayError::Decode(DecodeFailure::new(
                        "cg_witness_value_text",
                        &draw.name,
                        harness.harness_symbol.as_str(),
                    ))
                })?,
            };
            bindings.push((&draw.name, encoded));
        }
        let witness = render_witness(&harness.harness_path().to_string(), &check_text, &bindings)
            .map_err(FrameReplayError::Transcript)?;
        let payload = FrameCounterexample {
            anchor,
            frame,
            occurrence: selected_target.occurrence,
            invocation,
            change,
        };
        let documents = packages
            .iter()
            .chain(&state_documents)
            .map(|document| document.bytes.as_slice())
            .collect::<Vec<_>>();
        let request = |source: ReplaySource| {
            run.wire(
                raw_package.clone(),
                RequestTargetWire::frame_operation(selected_target.operation.clone()),
                source,
                obligation.clone(),
                &documents,
            )
        };
        // FSL admits the request's wire shape before the pre-state tie. The tie locates its
        // documents by their declared identities; replay later performs FSL's document checks.
        let unranged = harness.unranged.clone();
        decode_replay_request(
            request(ReplaySource::Witness(witness.clone())),
            replay_limits,
        )
        .map_err(|refusal| FrameReplayError::Refused {
            refusal: Box::new(ReplayRefusal::Request(refusal)),
            unranged: unranged.clone(),
        })?;
        if selected_values.is_empty() {
            tie_pre_state(&payload.invocation, &state_documents, &values)
                .map_err(FrameReplayError::PreState)?;
        } else {
            typed::tie(&payload.invocation, &state_documents, &typed_values)?;
        }
        let wire = request(ReplaySource::Witness(witness.clone()));
        let packet = WitnessPacket {
            obligation_identity: Some(obligation),
            occurrence_key: Some(payload.occurrence.clone()),
            clause_node: Some(payload.frame.clone()),
            replay_target: ReplayTargetMembers::frame_operation(selected_target.operation),
            profile_selections: Some(Vec::new()),
            run_limits: Some(run.accounting_limits),
            declared_domains: Some(Vec::new()),
            backend: Some(wire.backend.clone()),
            trace_position: Some(None),
            source: Some(EnvelopeSource::Witness(witness)),
            family_payload: Some(payload),
        };
        Ok(Self {
            wire,
            packet,
            selected,
            replay_limits,
            unranged,
        })
    }

    /// Prepares the validated request for Driver's `fsl_replay::replay_frame` call.
    ///
    /// # Errors
    ///
    /// [`FrameReplayError::ClaimMismatch`] when a changed request or packet no longer carries
    /// FSL's selected frame claim, [`FrameReplayError::Envelope`] when the packet is no admitted
    /// envelope, and [`FrameReplayError::Refused`] when FSL refuses the request or envelope.
    #[implements("FR-015-AC-33")]
    pub fn prepare_e9(self) -> Result<FrameReplayRequest, FrameReplayError> {
        let Self {
            wire,
            packet,
            selected,
            replay_limits,
            unranged,
        } = self;
        if wire.obligation_identity != selected.identity {
            return Err(FrameReplayError::ClaimMismatch(
                FrameClaimMember::RequestIdentity,
            ));
        }
        if packet
            .obligation_identity
            .as_ref()
            .is_some_and(|identity| identity != &selected.identity)
        {
            return Err(FrameReplayError::ClaimMismatch(
                FrameClaimMember::EnvelopeIdentity,
            ));
        }
        if packet
            .clause_node
            .as_ref()
            .is_some_and(|node| node != &selected.frame)
        {
            return Err(FrameReplayError::ClaimMismatch(
                FrameClaimMember::EnvelopeFrame,
            ));
        }
        if packet
            .occurrence_key
            .as_ref()
            .is_some_and(|key| key != &selected.occurrence)
        {
            return Err(FrameReplayError::ClaimMismatch(
                FrameClaimMember::EnvelopeOccurrence,
            ));
        }
        if let Some(payload) = &packet.family_payload {
            if payload.frame != selected.frame {
                return Err(FrameReplayError::ClaimMismatch(
                    FrameClaimMember::PayloadFrame,
                ));
            }
            if payload.occurrence != selected.occurrence {
                return Err(FrameReplayError::ClaimMismatch(
                    FrameClaimMember::PayloadOccurrence,
                ));
            }
        }
        let envelope = WitnessEnvelope::reconstruct(packet, replay_limits)
            .map_err(FrameReplayError::Envelope)?;
        let model_packages =
            crate::replay::intake::package_input(wire.documents.iter().map(Vec::as_slice))
                .map_err(|cause| FrameReplayError::ModelIntake(Box::new(cause)))?;
        Ok(FrameReplayRequest {
            wire,
            model_packages,
            envelope,
            replay_limits,
            unranged,
        })
    }

    /// Test-only executor retained for integration fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replay(self) -> Result<FrameReplayResult, FrameReplayError> {
        let (wire, model_packages, envelope, replay_limits, unranged) =
            self.prepare_e9()?.into_parts();
        fsl_replay::replay_frame(wire, &model_packages, &envelope, replay_limits).map_err(
            |refusal| FrameReplayError::Refused {
                refusal: Box::new(refusal),
                unranged,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;
    /// The frame envelope's `declared_domains` is the empty list and this module builds no
    /// declared-domain value and no key for one; its header says once, and only once, that the
    /// declaration is empty until QSL-345 settles the key. The fixed per-operation transcript the
    /// module once passed to `Witness::parse` is gone.
    #[trace("FR-024-AC-25", "FR-024-AC-29", "TC-035")]
    #[test]
    fn tc_035_the_declared_domains_are_empty_and_the_header_names_fsl_345_once() {
        let source = include_str!("frame.rs");
        let (header, production) = source
            .split("#[cfg(test)]")
            .next()
            .expect("the source has a production part")
            .split_once("\n\nuse ")
            .expect("the header precedes the imports");
        for banned in ["DeclaredDomain", "DomainKey", "<<<assertion"] {
            assert!(
                !production.contains(banned) && !header.contains(banned),
                "the production source names `{banned}`"
            );
        }
        assert!(production.contains("declared_domains: Some(Vec::new())"));
        assert_eq!(header.matches("QSL-345").count(), 1);
        assert_eq!(production.matches("QSL-345").count(), 0);
    }
}
