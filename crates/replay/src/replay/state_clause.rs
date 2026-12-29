//! Native replay of a postcondition state-clause counterexample: a Kani falsification of an
//! operation-contract harness (FR-015-AC-26) is put before FSL's `replay_state_clause` as a
//! request and an envelope built here (FR-024-AC-11 to AC-19).
//!
//! The clause's identities are not computed by this crate: [`fsl_replay::call_site`] compiles the
//! proved unit, with its domain packages and dependencies, and names the clause, so the envelope's
//! `clause_node` and `occurrence_key` are FSL's own answer for the clause name. The payload carries
//! neither identity (FSL FR-122).
//!
//! The invocation document and the two snapshot documents the replay reads are built here from the
//! decoded playback and the caller's post-state values. Each is a typed record whose bytes
//! come from [`crate::core::canonical`] and nowhere else (AD-004): this module
//! orders no member and rewrites no string.
//!
//! The package is read by the harness generator's own reader (`kani::generate::frame`): the
//! clause, its anchor, the framed object and each field's admitted model range, so replay and
//! generation cannot disagree about one package. This module adds the clause's parameter names
//! to tell the supported operation shape from an unsupported one.
//!
//! A state field of a model declaration comes from the caller's ordered field list, checked
//! against the admitted model table. An `IntRange` fitting `i64` is checked and becomes a
//! `DeclaredDomain`; a present field without one remains an integer without an assumption.

pub mod graph;
pub mod invariant;

use std::{collections::BTreeMap, fmt};

use ix_trace_rs::implements;

use filament_canonical::{Encode, FixedShape, ReadError};
use filament_contract_model::{CheckedModelFieldsError, CheckedNodeId, CheckedPackageV2};
use filament_exact::Integer;
use filament_semantic_value::bound::DomainKey;
use filament_semantic_value::catalog::InternalFault;
use fsl_foundation::bound::{DomainKind, FiniteBound, ProofBound, ProofBoundRefusal};
use fsl_foundation::{
    exec::{Exec, StorageOwner},
    InvalidQualifiedName, QualifiedName,
};
use fsl_model_intake::ModelPackageInput;
#[cfg(any(test, feature = "test-support"))]
use fsl_replay::{derive_state_clause_witness, replay_state_clause, StateClauseReplayResult};
use fsl_replay::{DerivationRefusal, ReplayRefusal, ReplayRequestWire};
use fsl_replay_base::{
    identity::DeclaredDomain,
    outcome::call_site_refusal::{CallSiteRefusal, ClauseName, OperationName},
    result::{ReplaySource, SeparatingWitnessRecord, StateClauseCounterexample},
    target::{ReplayTargetMembers, RequestTargetWire},
    witness::{
        EnvelopeSource, MalformedTranscript, WitnessEnvelope, WitnessPacket, WitnessRefusal,
        WitnessValue,
    },
};
use fsl_replay_spine::spine::call_site::{CallSiteInputs, CallSiteUnit};
use fsl_semantics::model::observation::{ClauseSelectionInput, DocumentRef};
use serde::{Deserialize, Serialize};

pub(super) fn request_exec<'a>(
    bounds: &'a filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Exec<'a> {
    Exec::route_root(
        bounds,
        StorageOwner::new(storage.clone(), "codegen.state_clause"),
    )
}

use crate::{
    core::canonical::{content_bytes, DigestError},
    core::ir::clause::ClauseGraphView,
    kani::{
        abi::{KaniBindingRole, KaniPrimitiveType},
        generate::{
            frame::{field_range, postcondition_check_text, ClauseShape},
            outcome::{BoundNotResolvedCause, StateFrameRefusal},
        },
        identity::{ObligationBinding, StateFrameIdentity, StateFrameProperty},
        output::playback::{Playback, WitnessDecodeLimits},
        terminal::ReplaySettlement,
    },
    replay::{
        e9::StateClauseReplayRequest,
        function::{render_witness, DependencyLockError, ProvidedDocument, ReplayInputs},
        witness::{decode_playback, DecodeFailure},
    },
};

/// The state object's address in the snapshots: the population that holds it, its key in that
/// population, and its object type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateObjectAddress {
    /// The population's identity.
    pub population: String,
    /// The object's key in the population.
    pub key: String,
    /// The object type's identity.
    pub object_type: String,
}

/// The two labels that identify one document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentLabel {
    /// The document's authority.
    pub authority: String,
    /// The document's identity.
    pub identity: String,
}

/// Everything one state-clause replay needs beyond the proved unit.
#[derive(Debug)]
pub struct StateClauseReplayInputs<'a> {
    /// The proving run's lock. A state-clause replay selects by the clause, so no function is
    /// named.
    pub run: ReplayInputs,
    /// The domain package documents the unit's `model` declarations select: the whole byte
    /// provision this replay is given beside the documents it builds.
    pub packages: Vec<ProvidedDocument>,
    /// The admitted package the harness was generated from.
    pub package: &'a CheckedPackageV2,
    /// The package's `state`/`state_clause` node of the clause.
    pub clause_node: &'a CheckedNodeId,
    /// The state struct's fields in the harness draw order.
    pub state_fields: Vec<String>,
    /// The operation the clause anchors.
    pub operation: OperationName,
    /// The clause's declared name.
    pub clause: ClauseName,
    /// The state object the single-`self` harness draws.
    pub object: StateObjectAddress,
    /// The invocation document's label.
    pub invocation_label: DocumentLabel,
    /// The pre snapshot's label.
    pub pre_label: DocumentLabel,
    /// The post snapshot's label.
    pub post_label: DocumentLabel,
    /// The decoded playback: the `i64` Kani bound to each state field, the symbolic pre state.
    pub playback: Vec<(String, i64)>,
    /// The post state: the `i64` of each state field after the caller ran the customer's subject
    /// natively over the pre state.
    pub post_state: Vec<(String, i64)>,
    /// The identity of the obligation the counterexample falsified.
    pub obligation_identity: fsl_package::ObligationIdentity,
}

/// Why the framed model declaration does not supply the requested field list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateClauseModelFieldsCause {
    /// The Contract IR model-fields accessor refused the object.
    Accessor(CheckedModelFieldsError),
    /// A requested field is absent from the accessor's table.
    Absent {
        /// The first absent field in caller order.
        field: String,
    },
}

/// What an operation declares beyond `self`: the parameters and the result the supported shape
/// does not have.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OperationDeclaration {
    /// The declared parameters' names, in declaration order.
    pub parameters: Vec<String>,
    /// Whether the operation declares a result.
    pub result: bool,
}

/// Why the model header of a document could not be taken from the supplied domain packages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModelError {
    /// The state object's type is not an `ix://<package identity>/<name>` address.
    NotAnAddress {
        /// The object type.
        object_type: String,
    },
    /// A supplied package is not a package document: it has no `package` identity and version.
    Unreadable,
    /// No supplied package has an identity that owns the object type.
    NoOwner {
        /// The object type.
        object_type: String,
    },
    /// More than one supplied package has an identity that owns the object type.
    Ambiguous {
        /// The object type.
        object_type: String,
    },
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnAddress { object_type } => {
                write!(
                    f,
                    "`{object_type}` is not an `ix://<package>/<name>` address"
                )
            }
            Self::Unreadable => f.write_str("a supplied package is not a package document"),
            Self::NoOwner { object_type } => {
                write!(f, "no supplied package owns `{object_type}`")
            }
            Self::Ambiguous { object_type } => {
                write!(f, "more than one supplied package owns `{object_type}`")
            }
        }
    }
}

/// Why a document could not be built or a fact it is built from could not be read.
#[derive(Debug)]
pub enum DocumentError {
    /// The document has no RFC 8785 encoding.
    Encode(DigestError),
    /// The model header could not be taken from the supplied packages.
    Model(ModelError),
    /// The clause, its anchor, its frame or its parameters are not readable from the admitted
    /// package: the harness generator's own refusal of the same node.
    Clause {
        /// The generator's refusal.
        refusal: StateFrameRefusal,
    },
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encode(cause) => cause.fmt(f),
            Self::Model(cause) => cause.fmt(f),
            Self::Clause { refusal } => write!(f, "the clause is not readable: {refusal}"),
        }
    }
}

impl std::error::Error for DocumentError {}

/// The persisted harness member that differs from the selected state-clause replay.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateClauseHarnessMember {
    /// The source clause node.
    Clause,
    /// The operation name.
    Operation,
    /// The framed object node.
    Object,
    /// The operation anchor node.
    Anchor,
    /// The frame node.
    Frame,
    /// The ordered state field names.
    StateFields,
    /// The selected clause's postcondition predicate.
    Property,
}

impl fmt::Display for StateClauseHarnessMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Clause => "clause",
            Self::Operation => "operation",
            Self::Object => "object",
            Self::Anchor => "anchor",
            Self::Frame => "frame",
            Self::StateFields => "state fields",
            Self::Property => "property",
        })
    }
}

/// Why a state-clause replay produced no result.
#[derive(Debug)]
pub enum StateClauseReplayError {
    /// The caller-owned bounds stopped checked clause reading.
    Stopped(filament_exact::Stop),
    /// The original emitted package could not be retained for replay.
    RawPackage(ReadError),
    /// The supplied harness is not an operation-contract postcondition harness.
    NotPostconditionHarness,
    /// The supplied harness is not a V2 object-type invariant harness.
    NotInvariantHarness,
    /// The harness and the selected replay inputs name different obligations or field order.
    HarnessMismatch {
        /// The member that differs.
        member: StateClauseHarnessMember,
    },
    /// The harness's FSL `ObligationIdentity` (node, model and ordinal) differs from the identity
    /// the caller supplied (FR-024-AC-65 and FR-024-AC-71).
    ObligationIdentityMismatch,
    /// The input already carries playback values; the Kani adapter requires an empty slot.
    PlaybackAlreadySupplied,
    /// The shared decoder refused the Kani playback.
    Decode(DecodeFailure),
    /// The selected assertion does not name this harness's postcondition.
    AssertionMismatch,
    /// FSL selected a clause node other than the one the harness was generated from.
    ClauseSelectionMismatch,
    /// The lock's dependency selections are not admitted.
    Dependencies(DependencyLockError),
    /// FSL could not compile the unit or find the clause in it.
    CallSite(Box<CallSiteRefusal>),
    /// FCD package documents were refused before locating or replaying the clause.
    ModelIntake(Box<fsl_semantics_model::model::normalize::ModelRefusal>),
    /// A qualified name built from the operation's identifiers is not admitted.
    Name(InvalidQualifiedName),
    /// The harness text would change the witness transcript's field boundaries.
    Transcript(MalformedTranscript),
    /// The envelope this adapter built is not one FSL admits.
    Envelope(WitnessRefusal),
    /// A document could not be built.
    Document(DocumentError),
    /// Two supplied documents declare the same two identity labels (authority, identity).
    DuplicateDocumentIdentity {
        /// The repeated labels.
        identity: DocumentRef,
    },
    /// A declared integer domain could not be paired with its finite range.
    ProofBound(ProofBoundRefusal),
    /// A node key could not be rebuilt from its own view: a nested key was missing.
    NodeKeyRebuild,
    /// The framed model declaration does not provide the requested field list.
    ModelFields {
        /// The model declaration node.
        object: CheckedNodeId,
        /// The exact accessor error or first missing field.
        cause: StateClauseModelFieldsCause,
    },
    /// The playback or the post state binds no value for a declared state field.
    MissingField {
        /// The field.
        field: String,
    },
    /// The playback or the post state binds a name the framed object does not declare as a field.
    UndeclaredField {
        /// The name.
        field: String,
    },
    /// The playback or the post state binds one state field more than once.
    DuplicateField {
        /// The field.
        field: String,
    },
    /// A playback value lies outside its field's declared integer range.
    OutOfDomain {
        /// The field.
        field: String,
    },
    /// The caller supplied a value for a field the invariant harness draws or the clause reads;
    /// only a field the invariant does not read takes a supplied value.
    UnreadValueForReadField {
        /// The field.
        field: String,
    },
    /// The caller supplied a value for a declared field that has no `i64` accessor range (a
    /// Boolean or string field, an unbounded integer, or a range wider than `i64`); no integer
    /// is written into such a field.
    UnreadFieldNotRanged {
        /// The field.
        field: String,
    },
    /// The operation declares a parameter or a result, which the invocation document this path
    /// builds does not carry.
    UnsupportedOperationShape {
        /// The operation.
        operation: OperationName,
        /// What it declares.
        declaration: OperationDeclaration,
    },
    /// A graph playback slot lies outside the domain the harness assumed.
    GraphWitnessNotInDomain,
    /// A graph playback starts from one object and targets another, which the replay of a
    /// `self, self` claim cannot express.
    GraphStartIsNotTarget,
    /// FSL refused the request or the envelope before settling a result.
    Refused(Box<ReplayRefusal>),
    /// FSL's derivation of the separating witness (FR-269) hit an internal fault.
    DerivationFault(InternalFault),
}

impl fmt::Display for StateClauseReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped(cause) => write!(f, "state-clause replay stopped: {cause:?}"),
            Self::RawPackage(cause) => cause.fmt(f),
            Self::NotPostconditionHarness => f.write_str("the harness is not a postcondition"),
            Self::NotInvariantHarness => f.write_str("the harness is not a V2 invariant"),
            Self::HarnessMismatch { member } => write!(f, "the harness's {member} differs"),
            Self::ObligationIdentityMismatch => {
                f.write_str("the harness's obligation identity differs from the supplied one")
            }
            Self::PlaybackAlreadySupplied => f.write_str("playback values were already supplied"),
            Self::Decode(cause) => write!(f, "the Kani playback did not decode: {}", cause.code),
            Self::AssertionMismatch => f.write_str("the Kani assertion differs from the harness"),
            Self::ClauseSelectionMismatch => {
                f.write_str("the selected clause differs from the harness clause")
            }
            Self::Dependencies(cause) => cause.fmt(f),
            Self::CallSite(refusal) => write!(f, "the clause was not located: {refusal}"),
            Self::ModelIntake(cause) => write!(f, "model package intake was refused: {cause:?}"),
            Self::Name(cause) => write!(f, "the operation's name is not admitted: {cause}"),
            Self::Transcript(cause) => write!(f, "the witness transcript is not admitted: {cause}"),
            Self::Envelope(cause) => write!(f, "the envelope is not admitted: {cause}"),
            Self::Document(cause) => write!(f, "a document was not built: {cause}"),
            Self::DuplicateDocumentIdentity { identity } => {
                write!(f, "two documents declare the same identity: {identity:?}")
            }
            Self::ProofBound(cause) => write!(f, "a proof bound was not built: {cause}"),
            Self::NodeKeyRebuild => f.write_str("a node key could not be rebuilt from its view"),
            Self::ModelFields { object, cause } => {
                write!(f, "model fields of {object:?} are unavailable: {cause:?}")
            }
            Self::MissingField { field } => {
                write!(f, "no value is bound for the state field `{field}`")
            }
            Self::UndeclaredField { field } => {
                write!(f, "`{field}` is not a state field of the framed object")
            }
            Self::DuplicateField { field } => {
                write!(f, "the state field `{field}` is bound more than once")
            }
            Self::OutOfDomain { field } => write!(
                f,
                "the value of the state field `{field}` is outside its declared range"
            ),
            Self::UnreadValueForReadField { field } => write!(
                f,
                "a value was supplied for `{field}`, which the invariant harness draws or the \
                 clause reads"
            ),
            Self::UnreadFieldNotRanged { field } => write!(
                f,
                "a value was supplied for `{field}`, which declares no `i64` range"
            ),
            Self::UnsupportedOperationShape {
                operation,
                declaration,
            } => write!(
                f,
                "the operation {operation} declares parameters {:?} and a result: {}; the \
                 state-clause replay supports neither",
                declaration.parameters, declaration.result
            ),
            Self::GraphWitnessNotInDomain => {
                f.write_str("a graph playback slot lies outside the harness's domain")
            }
            Self::GraphStartIsNotTarget => {
                f.write_str("the graph playback starts from one object and targets another")
            }
            Self::Refused(refusal) => write!(f, "the state-clause replay was refused: {refusal}"),
            Self::DerivationFault(fault) => {
                write!(f, "the separating witness derivation faulted: {fault:?}")
            }
        }
    }
}

impl std::error::Error for StateClauseReplayError {}

/// A state-clause replay failure, read as the settlement of a falsified run (FR-029-AC-16): the
/// failures this repository raised carry no FSL code and are defects or limits, and the FSL
/// refusals read by their walked content, as the frame path's do.
impl<'a> From<&'a StateClauseReplayError> for ReplaySettlement<'a> {
    #[implements("FR-029-AC-16")]
    fn from(error: &'a StateClauseReplayError) -> Self {
        match error {
            StateClauseReplayError::Stopped(stop) => stop.into(),
            StateClauseReplayError::NotPostconditionHarness
            | StateClauseReplayError::NotInvariantHarness
            | StateClauseReplayError::HarnessMismatch { .. }
            | StateClauseReplayError::ObligationIdentityMismatch
            | StateClauseReplayError::PlaybackAlreadySupplied
            | StateClauseReplayError::Decode(_)
            | StateClauseReplayError::AssertionMismatch
            | StateClauseReplayError::ClauseSelectionMismatch => Self::CgDefect,
            StateClauseReplayError::Dependencies(cause) => cause.into(),
            StateClauseReplayError::CallSite(refusal) => refusal.as_ref().into(),
            StateClauseReplayError::ModelIntake(_) => Self::CgDefect,
            StateClauseReplayError::RawPackage(_)
            | StateClauseReplayError::Name(_)
            | StateClauseReplayError::Transcript(_)
            | StateClauseReplayError::Envelope(_)
            | StateClauseReplayError::Document(_)
            | StateClauseReplayError::DuplicateDocumentIdentity { .. }
            | StateClauseReplayError::ProofBound(_)
            | StateClauseReplayError::NodeKeyRebuild
            | StateClauseReplayError::ModelFields { .. }
            | StateClauseReplayError::MissingField { .. }
            | StateClauseReplayError::UndeclaredField { .. }
            | StateClauseReplayError::DuplicateField { .. }
            | StateClauseReplayError::OutOfDomain { .. }
            | StateClauseReplayError::UnreadValueForReadField { .. }
            | StateClauseReplayError::UnreadFieldNotRanged { .. }
            | StateClauseReplayError::GraphWitnessNotInDomain
            | StateClauseReplayError::GraphStartIsNotTarget
            | StateClauseReplayError::UnsupportedOperationShape { .. } => Self::CgDefect,
            StateClauseReplayError::Refused(refusal) => Self::Refused(refusal),
            StateClauseReplayError::DerivationFault(_) => Self::Fault,
        }
    }
}

/// A state-clause counterexample ready to replay: FSL's request and the packet the envelope is
/// reconstructed from.
pub struct StateClauseReplay {
    /// The request supplying the package reference, byte provision and limits.
    wire: ReplayRequestWire,
    /// The normalized model packages admitted with the request.
    model_packages: ModelPackageInput,
    /// The envelope's members. `clause_node` and `occurrence_key` are the `ClauseSite`'s.
    packet: WitnessPacket<StateClauseCounterexample>,
    /// The request's single caller-owned value, deadline and cancellation bounds.
    bounds: std::sync::Arc<filament_exact::Bounds>,
    /// The same request's single caller-owned storage budget.
    storage: std::sync::Arc<filament_exact::StorageBudget>,
    /// The caller's configured replay reader bound.
    replay_limits: fsl_replay_base::bounds::ReplayLimits,
}

/// State-clause request context while Driver performs the separating-witness derivation.
pub struct StateClauseReplayPreparation {
    /// The exact request admitted and built by Codegen.
    wire: ReplayRequestWire,
    /// The normalized domain packages needed by witness derivation.
    model_packages: ModelPackageInput,
    /// The admitted initial envelope supplied to FSL's derivation call.
    envelope: WitnessEnvelope<StateClauseCounterexample>,
    /// The request's single caller-owned value, deadline and cancellation bounds.
    bounds: std::sync::Arc<filament_exact::Bounds>,
    /// The same request's single caller-owned storage budget.
    storage: std::sync::Arc<filament_exact::StorageBudget>,
    replay_limits: fsl_replay_base::bounds::ReplayLimits,
}

impl StateClauseReplayPreparation {
    /// Returns the values Driver passes to `derive_state_clause_witness`.
    pub fn derivation_parts(
        &self,
    ) -> (
        &ReplayRequestWire,
        &ModelPackageInput,
        &WitnessEnvelope<StateClauseCounterexample>,
        std::sync::Arc<filament_exact::Bounds>,
        std::sync::Arc<filament_exact::StorageBudget>,
        fsl_replay_base::bounds::ReplayLimits,
    ) {
        (
            &self.wire,
            &self.model_packages,
            &self.envelope,
            std::sync::Arc::clone(&self.bounds),
            std::sync::Arc::clone(&self.storage),
            self.replay_limits,
        )
    }

    /// Adds FSL's typed derivation result and returns the final E-9 request.
    pub fn with_derived_witness(
        self,
        derived: Result<Option<SeparatingWitnessRecord>, DerivationRefusal>,
    ) -> Result<StateClauseReplayRequest, StateClauseReplayError> {
        // Settle an observed executor stop or fault before asking the
        // caller-owned bounds to fund another copy.
        let derived = match derived {
            Err(DerivationRefusal::Replay(refusal)) => {
                return Err(StateClauseReplayError::Refused(Box::new(refusal)));
            }
            Err(DerivationRefusal::Fault(fault)) => {
                return Err(StateClauseReplayError::DerivationFault(fault));
            }
            other => other,
        };
        let mut packet = packet_from_envelope(&self.envelope, &self.bounds, &self.storage)?;
        carry_derived_witness(&mut packet, derived)?;
        let envelope =
            WitnessEnvelope::reconstruct(packet, self.replay_limits, &self.bounds, &self.storage)
                .map_err(StateClauseReplayError::Envelope)?;
        Ok(StateClauseReplayRequest {
            wire: self.wire,
            model_packages: self.model_packages,
            envelope,
            bounds: self.bounds,
            storage: self.storage,
            replay_limits: self.replay_limits,
        })
    }
}

impl StateClauseReplayInputs<'_> {
    /// Decodes a parsed falsified operation-contract harness playback into this input's symbolic
    /// pre state. `self.playback` must be empty; the caller obtains the
    /// native post state independently and then passes this input to [`StateClauseReplay::new`].
    /// The effective decode bound is the smaller of `limits` and `run.decode_limits` for each
    /// dimension, so neither supplied bound can widen the other.
    ///
    /// # Errors
    ///
    /// [`StateClauseReplayError`] when the run, harness, assertion or decoded state is not the
    /// selected postcondition.
    pub fn decode_falsification(
        &mut self,
        harness: &StateFrameIdentity,
        playback: &Playback<'_>,
        limits: WitnessDecodeLimits,
    ) -> Result<(), StateClauseReplayError> {
        let limits = WitnessDecodeLimits {
            bytes: limits.bytes.min(self.run.decode_limits.bytes),
            values: limits.values.min(self.run.decode_limits.values),
        };
        if !self.playback.is_empty() {
            return Err(StateClauseReplayError::PlaybackAlreadySupplied);
        }
        let StateFrameProperty::Postcondition {
            field,
            comparison,
            left_is_pre,
        } = &harness.property
        else {
            return Err(StateClauseReplayError::NotPostconditionHarness);
        };
        if harness.obligation != self.obligation_identity {
            return Err(StateClauseReplayError::ObligationIdentityMismatch);
        }
        let graph = ClauseGraphView::new(self.package);
        let shape = ClauseShape::read(&graph, self.clause_node).map_err(|refusal| {
            StateClauseReplayError::Document(DocumentError::Clause { refusal })
        })?;
        for (member, same) in [
            (
                StateClauseHarnessMember::Clause,
                &harness.clause == self.clause_node,
            ),
            (
                StateClauseHarnessMember::Operation,
                harness.scope.operation == self.operation.operation.as_str(),
            ),
            (
                StateClauseHarnessMember::Object,
                harness.scope.object == shape.scope.object,
            ),
            (
                StateClauseHarnessMember::Anchor,
                harness.scope.anchor == shape.scope.anchor,
            ),
            (
                StateClauseHarnessMember::Frame,
                harness.scope.frame == shape.scope.frame,
            ),
            (
                StateClauseHarnessMember::StateFields,
                harness.state_fields == self.state_fields,
            ),
        ] {
            if !same {
                return Err(StateClauseReplayError::HarnessMismatch { member });
            }
        }
        let selected_property = shape
            .postcondition_property(&graph, self.clause_node)
            .map_err(|refusal| {
                StateClauseReplayError::Document(DocumentError::Clause { refusal })
            })?;
        if harness.property != selected_property {
            return Err(StateClauseReplayError::HarnessMismatch {
                member: StateClauseHarnessMember::Property,
            });
        }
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
        .map_err(StateClauseReplayError::Decode)?;
        let expected =
            postcondition_check_text(&harness.scope.operation, field, *comparison, *left_is_pre);
        if !playback.matches_generated_postcondition(&expected) {
            return Err(StateClauseReplayError::AssertionMismatch);
        }
        self.playback = decoded
            .values
            .into_iter()
            .map(|(name, value)| {
                let WitnessValue::Integer(integer) = value else {
                    return Err(StateClauseReplayError::Decode(DecodeFailure::new(
                        "kani_witness_unsupported_value",
                        harness.harness_symbol.as_str(),
                        &name,
                    )));
                };
                let integer = i64::try_from(integer).map_err(|_| {
                    StateClauseReplayError::Decode(DecodeFailure::new(
                        "kani_witness_i64_overflow",
                        harness.harness_symbol.as_str(),
                        &name,
                    ))
                })?;
                Ok((name, integer))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(())
    }
}

impl StateClauseReplay {
    /// Returns the immutable admitted wire request.
    pub fn wire(&self) -> &ReplayRequestWire {
        &self.wire
    }

    /// Returns the immutable typed packet admitted with the wire request.
    pub fn packet(&self) -> &WitnessPacket<StateClauseCounterexample> {
        &self.packet
    }

    /// The caller's reader bound used to admit this request and envelope.
    pub fn replay_limits(&self) -> fsl_replay_base::bounds::ReplayLimits {
        self.replay_limits
    }

    /// Compiles the proved unit against its domain packages and dependencies, locates the clause
    /// in it, reads the operation's shape and the state object's fields from the admitted package,
    /// builds the invocation and snapshot documents, and builds the request and envelope members.
    ///
    /// # Errors
    ///
    /// [`StateClauseReplayError`] when the lock's dependencies are not admitted, FSL does not
    /// compile the unit or find the clause, the operation declares a parameter or a result, a
    /// state field has no playback or post-state value or its playback value is outside its range,
    /// or a document or the transcript is not admitted.
    #[implements("FR-024-AC-72", "FR-039-AC-13")]
    pub fn new(inputs: StateClauseReplayInputs<'_>) -> Result<Self, StateClauseReplayError> {
        let StateClauseReplayInputs {
            run,
            packages,
            package,
            clause_node,
            state_fields: requested_fields,
            operation,
            clause,
            object,
            invocation_label,
            pre_label,
            post_label,
            playback,
            post_state,
            obligation_identity,
        } = inputs;
        let (run, dependencies, clocks) =
            run.admit().map_err(StateClauseReplayError::Dependencies)?;
        let model_packages = crate::replay::intake::package_input(
            packages.iter().map(|package| package.bytes.as_slice()),
            &run.bounds,
            &run.storage,
        )
        .map_err(|failure| match failure {
            fsl_semantics::model::intake::ReadFailure::Refused(cause) => {
                StateClauseReplayError::ModelIntake(Box::new(cause))
            }
            fsl_semantics::model::intake::ReadFailure::Stopped(stop) => {
                StateClauseReplayError::Stopped(stop)
            }
        })?;
        let located = crate::call_site_context()
            .call_site::<fsl_package::UseEmissionBudget, _>(
                run.source.source_identity(),
                CallSiteUnit::new(
                    package.name().to_owned(),
                    &run.source.identity,
                    &run.source.bytes,
                ),
                CallSiteInputs {
                    packages: &model_packages,
                    dependencies: &dependencies,
                    clocks: &clocks,
                },
                &clause,
                &request_exec(&run.bounds, &run.storage),
            )
            .map_err(StateClauseReplayError::CallSite)?;
        let raw_package = fsl_replay_base::request::ReplayPackage::read(&located.package, u64::MAX)
            .map_err(StateClauseReplayError::RawPackage)?;
        let site = located.site;
        let clause_id = package
            .structural_key(clause_node)
            .ok_or(StateClauseReplayError::ClauseSelectionMismatch)?;
        let clause_key = fsl_package::wire_id::structural_key(clause_id, &run.bounds, &run.storage)
            .map_err(|error| match error {
                fsl_package::wire_id::WireIdError::Stopped(stop) => {
                    StateClauseReplayError::Stopped(stop)
                }
                _ => StateClauseReplayError::ClauseSelectionMismatch,
            })?;
        if clause_key != site.node {
            return Err(StateClauseReplayError::ClauseSelectionMismatch);
        }

        let graph = ClauseGraphView::new(package);
        let shape = ClauseShape::read(&graph, clause_node).map_err(|refusal| {
            StateClauseReplayError::Document(DocumentError::Clause { refusal })
        })?;
        let declaration = operation_declaration(&graph, &shape)?;
        if declaration.result || !declaration.parameters.is_empty() {
            return Err(StateClauseReplayError::UnsupportedOperationShape {
                operation,
                declaration,
            });
        }
        let fields = state_fields(&graph, &shape.scope.object, &requested_fields)?;
        let pre = bind(&fields, &playback, Side::Playback)?;
        let post = bind(&fields, &post_state, Side::PostState)?;
        let domains = declared_domains(package, &shape, &fields, &run.bounds, &run.storage)?;

        let model = model_header(&packages, &object.object_type)
            .map_err(|cause| StateClauseReplayError::Document(DocumentError::Model(cause)))?;
        let pre_snapshot = snapshot(&model, &object, &pre_label, "pre", &pre)
            .map_err(StateClauseReplayError::Document)?;
        let post_snapshot = snapshot(&model, &object, &post_label, "post", &post)
            .map_err(StateClauseReplayError::Document)?;
        let invocation_document = InvocationDocument {
            format: "filament.state.invocation/v1",
            identity: (&invocation_label).into(),
            model: model.clone(),
            context: object.object_type.clone(),
            operation: operation.operation.as_str().to_owned(),
            self_object: ObjectRef {
                population: object.population.clone(),
                key: object.key.clone(),
            },
            pre: pre_snapshot.link(&pre_label),
            post: post_snapshot.link(&post_label),
            parameters: BTreeMap::new(),
            result: None,
            created: Vec::new(),
            deleted: Vec::new(),
        };
        let invocation_encoded = encode_document(&invocation_document)
            .map_err(|cause| StateClauseReplayError::Document(DocumentError::Encode(cause)))?;
        let invocation = invocation_label.reference();

        let selected =
            QualifiedName::new(vec![site.name.clone()]).map_err(StateClauseReplayError::Name)?;
        let bindings = pre
            .iter()
            .map(|(field, value)| (field.as_str(), i128::from(*value)))
            .collect::<Vec<_>>();
        let witness = render_witness(&operation.to_string(), clause.0.as_str(), &bindings)
            .map_err(StateClauseReplayError::Transcript)?;
        let payload = StateClauseCounterexample {
            observation: ClauseSelectionInput::Invocation { invocation },
            witness: None,
        };
        let state_documents = [
            &invocation_encoded.bytes,
            &pre_snapshot.bytes,
            &post_snapshot.bytes,
        ];
        let documents = packages
            .iter()
            .map(|document| document.bytes.as_slice())
            .chain(state_documents.iter().map(|bytes| bytes.as_slice()))
            .collect::<Vec<_>>();
        ensure_unique_documents(&documents)?;
        let wire = run
            .wire(
                raw_package.clone(),
                RequestTargetWire::state_clause(selected.clone()),
                ReplaySource::Witness(witness.clone()),
                obligation_identity.clone(),
                &documents,
            )
            .map_err(StateClauseReplayError::Stopped)?;
        let packet = WitnessPacket {
            obligation_identity: Some(obligation_identity),
            occurrence_key: Some(site.occurrence),
            clause_node: Some(site.node),
            replay_target: ReplayTargetMembers::state_clause(selected),
            profile_selections: Some(Vec::new()),
            run_limits: Some(*run.bounds.limits()),
            declared_domains: Some(domains),
            backend: Some(wire.backend.clone()),
            trace_position: Some(None),
            source: Some(EnvelopeSource::Witness(witness)),
            family_payload: Some(payload),
        };
        Ok(Self {
            wire,
            model_packages,
            packet,
            bounds: std::sync::Arc::clone(&run.bounds),
            storage: std::sync::Arc::clone(&run.storage),
            replay_limits: run.replay_limits,
        })
    }

    /// Prepares the request for Driver's derivation and `fsl_replay::replay_state_clause` calls.
    ///
    /// # Errors
    ///
    /// [`StateClauseReplayError::Envelope`] when its packet is not an admitted envelope or
    /// [`StateClauseReplayError::ModelIntake`] when the provided packages cannot be normalized.
    #[implements("FR-024-AC-11")]
    pub fn prepare_e9(self) -> Result<StateClauseReplayPreparation, StateClauseReplayError> {
        let envelope = WitnessEnvelope::reconstruct(
            self.packet,
            self.replay_limits,
            &self.bounds,
            &self.storage,
        )
        .map_err(StateClauseReplayError::Envelope)?;
        Ok(StateClauseReplayPreparation {
            wire: self.wire,
            model_packages: self.model_packages,
            envelope,
            bounds: self.bounds,
            storage: self.storage,
            replay_limits: self.replay_limits,
        })
    }

    /// Test-only executor retained for integration fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replay(self) -> Result<StateClauseReplayResult, StateClauseReplayError> {
        self.replay_through(
            move |wire, packages, envelope, replay_limits, bounds, storage, cancel| {
                replay_state_clause(
                    wire,
                    packages,
                    envelope,
                    replay_limits,
                    bounds,
                    storage,
                    cancel,
                )
            },
        )
    }

    /// Test-only executor injection retained for integration fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replay_through(
        self,
        executor: impl FnOnce(
            ReplayRequestWire,
            &ModelPackageInput,
            &WitnessEnvelope<StateClauseCounterexample>,
            fsl_replay_base::bounds::ReplayLimits,
            &filament_exact::Bounds,
            &filament_exact::StorageBudget,
            &filament_exact::Cancel,
        ) -> Result<StateClauseReplayResult, ReplayRefusal>,
    ) -> Result<StateClauseReplayResult, StateClauseReplayError> {
        let preparation = self.prepare_e9()?;
        let (wire, packages, envelope, _bounds, _storage, limits) = preparation.derivation_parts();
        let derived = derive_state_clause_witness(
            wire,
            packages,
            envelope,
            limits,
            &_bounds,
            &_storage,
            _bounds.cancel(),
        );
        let request = preparation.with_derived_witness(derived)?;
        let (wire, packages, envelope, bounds, storage, limits) = request.into_parts();
        bounds.poll().map_err(StateClauseReplayError::Stopped)?;
        executor(
            wire,
            &packages,
            &envelope,
            limits,
            &bounds,
            &storage,
            bounds.cancel(),
        )
        .map_err(|refusal| StateClauseReplayError::Refused(Box::new(refusal)))
    }
}

fn packet_from_envelope(
    envelope: &WitnessEnvelope<StateClauseCounterexample>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<WitnessPacket<StateClauseCounterexample>, StateClauseReplayError> {
    let copy_value = |value: &filament_exact::Value| {
        value
            .checked_copy(bounds, storage)
            .map_err(StateClauseReplayError::Stopped)
    };
    let copy_path = |path: &filament_semantic_value::value_path::RuntimeValuePath| {
        use filament_semantic_value::value_path::{RuntimeValuePath, ValuePathStep};
        let steps = path
            .steps
            .iter()
            .map(|step| match step {
                ValuePathStep::Field(name) => Ok(ValuePathStep::Field(name.clone())),
                ValuePathStep::OptionValue => Ok(ValuePathStep::OptionValue),
                ValuePathStep::Member(name) => Ok(ValuePathStep::Member(name.clone())),
                ValuePathStep::Index(index) => Ok(ValuePathStep::Index(*index)),
                ValuePathStep::MapKey(value) => Ok(ValuePathStep::MapKey(copy_value(value)?)),
                ValuePathStep::Reference(object) => Ok(ValuePathStep::Reference(object.clone())),
            })
            .collect::<Result<Vec<_>, StateClauseReplayError>>()?;
        Ok::<_, StateClauseReplayError>(RuntimeValuePath {
            observation: path.observation.clone(),
            subject: path.subject.clone(),
            steps,
        })
    };
    let copy_witness = |record: &SeparatingWitnessRecord| {
        let operands = record
            .operands
            .as_ref()
            .map(|values| Ok([copy_value(&values[0])?, copy_value(&values[1])?]))
            .transpose()?;
        let deciding_element = match &record.deciding_element {
            fsl_replay_base::result::DecidingElement::Value(value) => {
                fsl_replay_base::result::DecidingElement::Value(copy_value(value)?)
            }
            fsl_replay_base::result::DecidingElement::Protocol(node) => {
                fsl_replay_base::result::DecidingElement::Protocol(node.clone())
            }
        };
        Ok::<_, StateClauseReplayError>(SeparatingWitnessRecord {
            quantifier: record.quantifier.clone(),
            deciding_comparison: record.deciding_comparison.clone(),
            operands,
            decision_path: record.decision_path.clone(),
            deciding_element,
            index: record.index,
            value_path: copy_path(&record.value_path)?,
            trace_position: record.trace_position.clone(),
        })
    };
    let payload = envelope.family_payload();
    let witness = payload.witness.as_ref().map(copy_witness).transpose()?;
    let replay_target =
        ReplayTargetMembers::try_from(envelope.replay_target().clone()).map_err(|_| {
            StateClauseReplayError::Envelope(WitnessRefusal::ModelSubjectHasExternalTarget)
        })?;
    let declared_domains = envelope
        .declared_domains()
        .iter()
        .map(|domain| {
            domain
                .checked_copy(bounds, storage)
                .map_err(StateClauseReplayError::Stopped)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let copy_occurrence = |occurrence: &filament_semantic_value::provenance::OccurrenceKey| {
        let node = copy_node_key(occurrence.node(), bounds, storage)?;
        let role = filament_exact::Role::construct(
            occurrence.origin().role().as_str().to_owned(),
            bounds,
            storage,
        )
        .map_err(StateClauseReplayError::Stopped)?;
        let origin =
            filament_exact::Origin::construct(role, occurrence.origin().ordinal(), bounds, storage)
                .map_err(StateClauseReplayError::Stopped)?;
        Ok::<_, StateClauseReplayError>(filament_semantic_value::provenance::OccurrenceKey::new(
            node, origin,
        ))
    };
    Ok(WitnessPacket {
        obligation_identity: Some(envelope.obligation_identity()),
        occurrence_key: Some(copy_occurrence(envelope.occurrence_key())?),
        clause_node: Some(copy_node_key(envelope.clause_node(), bounds, storage)?),
        replay_target,
        profile_selections: Some(
            envelope
                .profile_selections()
                .iter()
                .map(|profile| {
                    fsl_replay_base::identity::ProfileSelection::new(
                        profile.profile().to_owned(),
                        profile.value().to_owned(),
                    )
                })
                .collect(),
        ),
        run_limits: Some(envelope.run_limits()),
        declared_domains: Some(declared_domains),
        backend: Some(envelope.backend().as_str().to_owned()),
        trace_position: Some(envelope.trace_position().cloned()),
        source: Some(
            envelope
                .source()
                .checked_copy(bounds, storage)
                .map_err(StateClauseReplayError::Stopped)?,
        ),
        family_payload: Some(StateClauseCounterexample {
            observation: payload.observation.clone(),
            witness,
        }),
    })
}

#[implements("FR-024-AC-12")]
fn copy_node_key(
    key: &filament_exact::NodeKey,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<filament_exact::NodeKey, StateClauseReplayError> {
    use filament_exact::{NodeKeyView, PathSegment, PathSegmentView};
    enum Task<'a> {
        Enter(NodeKeyView<'a>),
        Finish(&'a str, u64, Vec<PathSegmentView<'a>>),
    }
    let mut tasks = vec![Task::Enter(key.view())];
    let mut built = Vec::new();
    while let Some(task) = tasks.pop() {
        bounds.poll().map_err(StateClauseReplayError::Stopped)?;
        match task {
            Task::Enter(view) => {
                let segments = view.path().collect::<Vec<_>>();
                tasks.push(Task::Finish(
                    view.package(),
                    view.ordinal(),
                    segments.clone(),
                ));
                for segment in segments.into_iter().rev() {
                    if let PathSegmentView::Node(child) = segment {
                        tasks.push(Task::Enter(child));
                    }
                }
            }
            Task::Finish(package, ordinal, segments) => {
                let child_count = segments
                    .iter()
                    .filter(|segment| matches!(segment, PathSegmentView::Node(_)))
                    .count();
                let start = built.len().saturating_sub(child_count);
                // `built` holds the children in segment order: the first is entered first.
                let mut children = built.split_off(start).into_iter();
                let path = segments
                    .into_iter()
                    .map(|segment| match segment {
                        PathSegmentView::Text(text) => Ok(PathSegment::Text(text.to_owned())),
                        PathSegmentView::Node(_) => children
                            .next()
                            .map(PathSegment::Node)
                            .ok_or(StateClauseReplayError::NodeKeyRebuild),
                    })
                    .collect::<Result<_, _>>()?;
                built.push(
                    filament_exact::NodeKey::construct(
                        package.to_owned(),
                        path,
                        ordinal,
                        bounds,
                        storage,
                    )
                    .map_err(StateClauseReplayError::Stopped)?,
                );
            }
        }
    }
    built.pop().ok_or(StateClauseReplayError::NodeKeyRebuild)
}

/// Stores the record FSL derived (FR-269) in the packet's payload. No record is a closed scope and
/// leaves the payload as it is. A post state out of range, a clause that holds, and an evaluation
/// FSL refused or left undefined are settled by the replay itself, which
/// reports them as an inconclusive `NoValue` disagreement with the replayed category (FR-122,
/// FR-029-AC-16), not by a catalog code, so each leaves it too. A refusal of the request ends the
/// replay as the replay's own refusal, and an internal fault as a fault.
fn carry_derived_witness(
    packet: &mut WitnessPacket<StateClauseCounterexample>,
    derived: Result<Option<SeparatingWitnessRecord>, DerivationRefusal>,
) -> Result<(), StateClauseReplayError> {
    match derived {
        Ok(Some(record)) => {
            if let Some(payload) = packet.family_payload.as_mut() {
                payload.witness = Some(record);
            }
            Ok(())
        }
        Ok(None)
        | Err(
            DerivationRefusal::RangeViolation(_)
            | DerivationRefusal::NotRefuted
            | DerivationRefusal::Refused(_)
            | DerivationRefusal::Undefined { .. }
            | DerivationRefusal::Exhausted,
        ) => Ok(()),
        Err(DerivationRefusal::Replay(refusal)) => {
            Err(StateClauseReplayError::Refused(Box::new(refusal)))
        }
        Err(DerivationRefusal::Fault(fault)) => Err(StateClauseReplayError::DerivationFault(fault)),
    }
}

// ---------------------------------------------------------------------------
// Documents
// ---------------------------------------------------------------------------

/// A document's canonical bytes from [`crate::core::canonical`].
#[derive(Debug, Eq, PartialEq)]
pub struct EncodedDocument {
    /// The RFC 8785 bytes.
    pub bytes: Vec<u8>,
}

/// Encodes `document` only through [`crate::core::canonical`].
///
/// # Errors
///
/// [`DigestError`] when `document` has no RFC 8785 encoding.
pub fn encode_document<T: Encode + ?Sized>(document: &T) -> Result<EncodedDocument, DigestError> {
    Ok(EncodedDocument {
        bytes: content_bytes(document)?,
    })
}

impl DocumentLabel {
    fn reference(&self) -> DocumentRef {
        DocumentRef {
            authority: self.authority.clone(),
            identity: self.identity.clone(),
        }
    }
}

/// The self-declared identity of a state document. FSL validates the full document shape.
fn document_identity(bytes: &[u8]) -> Option<DocumentRef> {
    #[derive(Deserialize)]
    struct IdentityRead {
        identity: IdentityMember,
    }
    let identity = serde_json::from_slice::<IdentityRead>(bytes).ok()?.identity;
    Some(DocumentRef {
        authority: identity.authority,
        identity: identity.identity,
    })
}

/// Reject repeated declared labels before request construction, regardless of document bytes.
fn ensure_unique_documents(documents: &[&[u8]]) -> Result<(), StateClauseReplayError> {
    let mut seen = Vec::new();
    for bytes in documents {
        if let Some(identity) = document_identity(bytes) {
            if seen.contains(&identity) {
                return Err(StateClauseReplayError::DuplicateDocumentIdentity { identity });
            }
            seen.push(identity);
        }
    }
    Ok(())
}

/// A document's identity member.
#[derive(Clone, Deserialize, Serialize, FixedShape)]
pub struct IdentityMember {
    authority: String,
    identity: String,
}

impl From<&DocumentLabel> for IdentityMember {
    fn from(label: &DocumentLabel) -> Self {
        Self {
            authority: label.authority.clone(),
            identity: label.identity.clone(),
        }
    }
}

/// The model header of a document: the domain package it is over.
#[derive(Clone, Serialize, FixedShape)]
struct ModelHeader {
    identity: String,
}

/// An integer value as the snapshot grammar spells it: a decimal string.
///
/// The leaf shapes below (`IntegerValue`, `SnapshotObject`, `SnapshotPopulation`, `ObjectRef`,
/// `SnapshotLink`) are written and read through one definition: the frame replay reads the
/// invocation and pre snapshot it ties to a playback with them (`replay::frame`).
#[derive(Deserialize, Serialize, FixedShape)]
pub struct IntegerValue {
    pub integer: String,
}

#[derive(Deserialize, Serialize, FixedShape)]
pub struct SnapshotObject<Value = IntegerValue> {
    pub key: String,
    #[serde(rename = "type")]
    object_type: String,
    pub fields: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize, FixedShape)]
pub struct SnapshotPopulation<Value = IntegerValue> {
    pub population: String,
    complete: bool,
    pub objects: Vec<SnapshotObject<Value>>,
}

#[derive(Serialize, FixedShape)]
struct SnapshotDocument {
    format: &'static str,
    identity: IdentityMember,
    observation: &'static str,
    model: ModelHeader,
    populations: Vec<SnapshotPopulation>,
}

/// An object named by its population and key.
#[derive(Deserialize, Serialize, FixedShape)]
pub struct ObjectRef {
    pub population: String,
    pub key: String,
}

/// A snapshot as the invocation names it, by its two identity labels (authority, identity).
#[derive(Deserialize, Serialize, FixedShape)]
pub struct SnapshotLink {
    identity: IdentityMember,
}

impl SnapshotLink {
    pub fn reference(&self) -> DocumentRef {
        DocumentRef {
            authority: self.identity.authority.clone(),
            identity: self.identity.identity.clone(),
        }
    }
}

#[derive(Serialize, FixedShape)]
struct InvocationDocument {
    format: &'static str,
    identity: IdentityMember,
    model: ModelHeader,
    context: String,
    operation: String,
    #[serde(rename = "self")]
    self_object: ObjectRef,
    pre: SnapshotLink,
    post: SnapshotLink,
    parameters: BTreeMap<String, IntegerValue>,
    result: Option<IntegerValue>,
    created: Vec<ObjectRef>,
    deleted: Vec<ObjectRef>,
}

/// An encoded snapshot.
struct Snapshot {
    bytes: Vec<u8>,
}

impl Snapshot {
    fn link(&self, label: &DocumentLabel) -> SnapshotLink {
        SnapshotLink {
            identity: label.into(),
        }
    }
}

/// The one `complete` population holding `object`, every declared field an integer.
fn populations(object: &StateObjectAddress, values: &[(String, i64)]) -> Vec<SnapshotPopulation> {
    population_with_fields(
        object,
        values
            .iter()
            .map(|(field, value)| {
                (
                    field.clone(),
                    IntegerValue {
                        integer: value.to_string(),
                    },
                )
            })
            .collect(),
    )
}

fn population_with_fields<Value>(
    object: &StateObjectAddress,
    fields: BTreeMap<String, Value>,
) -> Vec<SnapshotPopulation<Value>> {
    vec![SnapshotPopulation {
        population: object.population.clone(),
        complete: true,
        objects: vec![SnapshotObject {
            key: object.key.clone(),
            object_type: object.object_type.clone(),
            fields,
        }],
    }]
}

/// The snapshot of `object` with `values` in `observation`'s role: one `complete` population
/// holding the one object, every declared field an integer.
fn snapshot(
    model: &ModelHeader,
    object: &StateObjectAddress,
    label: &DocumentLabel,
    observation: &'static str,
    values: &[(String, i64)],
) -> Result<Snapshot, DocumentError> {
    let document = SnapshotDocument {
        format: "filament.state.snapshot/v1",
        identity: label.into(),
        observation,
        model: model.clone(),
        populations: populations(object, values),
    };
    let EncodedDocument { bytes } = encode_document(&document).map_err(DocumentError::Encode)?;
    Ok(Snapshot { bytes })
}

/// The members of a domain package document this module reads: the `package` identity and version
/// a model header names. The document itself is FSL's to validate.
#[derive(Deserialize)]
struct DomainPackageHeader {
    package: DomainPackageIdentity,
}

#[derive(Deserialize)]
struct DomainPackageIdentity {
    identity: String,
    #[serde(rename = "version")]
    _version: String,
}

/// The model header of the one supplied package whose identity owns `object_type`
/// (`ix://<identity>/<name>`). Every supplied package must declare a package identity and version.
fn model_header(
    packages: &[ProvidedDocument],
    object_type: &str,
) -> Result<ModelHeader, ModelError> {
    let owner = object_type
        .strip_prefix("ix://")
        .ok_or_else(|| ModelError::NotAnAddress {
            object_type: object_type.to_owned(),
        })?;
    let mut owners = Vec::new();
    for package in packages {
        let header = serde_json::from_slice::<DomainPackageHeader>(&package.bytes)
            .map_err(|_| ModelError::Unreadable)?;
        let identity = header.package.identity;
        if owner
            .strip_prefix(identity.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
        {
            owners.push(ModelHeader { identity });
        }
    }
    let mut owners = owners.into_iter();
    match (owners.next(), owners.next()) {
        (Some(header), None) => Ok(header),
        (None, _) => Err(ModelError::NoOwner {
            object_type: object_type.to_owned(),
        }),
        (Some(_), Some(_)) => Err(ModelError::Ambiguous {
            object_type: object_type.to_owned(),
        }),
    }
}

// ---------------------------------------------------------------------------
// State fields
// ---------------------------------------------------------------------------

/// One state field of the framed object and the inclusive range its member declares, if any.
struct StateField {
    name: String,
    range: Option<(i64, i64)>,
    boolean: bool,
}

/// Which supplied values are being bound.
#[derive(Clone, Copy)]
enum Side {
    /// The decoded playback: range-checked.
    Playback,
    /// The post state: whatever the subject ran to, not range-checked.
    PostState,
}

/// The framed object's selected model fields in caller draw order, checked against the admitted
/// table. A present field without a representable `i64` range remains unranged.
fn state_fields(
    graph: &ClauseGraphView<'_>,
    object: &CheckedNodeId,
    requested: &[String],
) -> Result<Vec<StateField>, StateClauseReplayError> {
    let fields = graph
        .package()
        .model_object_fields(object)
        .map_err(|cause| StateClauseReplayError::ModelFields {
            object: object.clone(),
            cause: StateClauseModelFieldsCause::Accessor(cause),
        })?;
    let mut resolved = Vec::with_capacity(requested.len());
    for name in requested {
        let member = fields
            .field(name)
            .ok_or_else(|| StateClauseReplayError::ModelFields {
                object: object.clone(),
                cause: StateClauseModelFieldsCause::Absent {
                    field: name.clone(),
                },
            })?;
        resolved.push(StateField {
            name: name.clone(),
            range: replay_range(graph, object, name)?,
            boolean: matches!(
                member.member_type(),
                Some(filament_contract_model::CheckedMemberType::Boolean)
            ),
        });
    }
    Ok(resolved)
}

/// The shared field reader's range or its typed refusal, with only known non-range types
/// carried without a domain. An absent field and an accessor failure cannot become unranged.
fn replay_range(
    graph: &ClauseGraphView<'_>,
    object: &CheckedNodeId,
    name: &str,
) -> Result<Option<(i64, i64)>, StateClauseReplayError> {
    match field_range(graph, object, name) {
        Ok(range) => Ok(Some(range)),
        Err(BoundNotResolvedCause::MemberAbsent { .. }) => {
            Err(StateClauseReplayError::ModelFields {
                object: object.clone(),
                cause: StateClauseModelFieldsCause::Absent {
                    field: name.to_owned(),
                },
            })
        }
        Err(BoundNotResolvedCause::ModelFieldsUnavailable { error, .. }) => {
            Err(StateClauseReplayError::ModelFields {
                object: object.clone(),
                cause: StateClauseModelFieldsCause::Accessor(error),
            })
        }
        Err(BoundNotResolvedCause::ModelMemberNotI64Range { .. }) => Ok(None),
    }
}

/// The value bound to each declared field in `values`, in declaration order. A name the object
/// does not declare and a field bound twice are refused before any field is read; on the
/// playback, a value must also lie in its field's declared range.
fn bind(
    fields: &[StateField],
    values: &[(String, i64)],
    side: Side,
) -> Result<Vec<(String, i64)>, StateClauseReplayError> {
    bind_values(fields, values, |field, value| {
        if let (Side::Playback, Some((minimum, maximum))) = (side, field.range) {
            return (minimum..=maximum).contains(&value);
        }
        true
    })
}

fn bind_values<Value: Copy>(
    fields: &[StateField],
    values: &[(String, Value)],
    admits: impl Fn(&StateField, Value) -> bool,
) -> Result<Vec<(String, Value)>, StateClauseReplayError> {
    for (position, (name, _)) in values.iter().enumerate() {
        if !fields.iter().any(|field| field.name == *name) {
            return Err(StateClauseReplayError::UndeclaredField {
                field: name.clone(),
            });
        }
        if values.iter().take(position).any(|(seen, _)| seen == name) {
            return Err(StateClauseReplayError::DuplicateField {
                field: name.clone(),
            });
        }
    }
    fields
        .iter()
        .map(|field| {
            let (_, value) = values
                .iter()
                .find(|(name, _)| *name == field.name)
                .ok_or_else(|| StateClauseReplayError::MissingField {
                    field: field.name.clone(),
                })?;
            if !admits(field, *value) {
                return Err(StateClauseReplayError::OutOfDomain {
                    field: field.name.clone(),
                });
            }
            Ok((field.name.clone(), *value))
        })
        .collect()
}

/// One `DeclaredDomain` per state field that declares a range: the range, on `self`'s parameter
/// node, at the field's child index among the framed object's members.
#[implements("FR-039-AC-13")]
fn declared_domains(
    package: &CheckedPackageV2,
    shape: &ClauseShape,
    fields: &[StateField],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Vec<DeclaredDomain>, StateClauseReplayError> {
    let unreadable = |at: &CheckedNodeId| {
        StateClauseReplayError::Document(DocumentError::Clause {
            refusal: StateFrameRefusal::MalformedClause { at: at.clone() },
        })
    };
    let Some(self_parameter) = shape.parameters.first() else {
        return Err(unreadable(&shape.scope.anchor));
    };
    let parameter_id = package
        .structural_key(self_parameter)
        .ok_or_else(|| unreadable(self_parameter))?;
    let parameter =
        fsl_package::wire_id::structural_key(parameter_id, bounds, storage).map_err(|error| {
            match error {
                fsl_package::wire_id::WireIdError::Stopped(stop) => {
                    StateClauseReplayError::Stopped(stop)
                }
                _ => unreadable(self_parameter),
            }
        })?;
    let mut domains = Vec::new();
    for (position, field) in fields.iter().enumerate() {
        let Some((minimum, maximum)) = field.range else {
            continue;
        };
        let path = u32::try_from(position).map_err(|_| unreadable(self_parameter))?;
        let bound = FiniteBound::integer_range(
            Integer::from(minimum),
            Integer::from(maximum),
            bounds,
            storage,
        )
        .map_err(|error| match error {
            fsl_foundation::bound::EmptyFiniteBound::Stopped(stop) => {
                StateClauseReplayError::Stopped(stop)
            }
            _ => unreadable(&shape.scope.object),
        })?;
        domains.push(DeclaredDomain::new(
            ProofBound::new(
                DomainKey::Node {
                    node: parameter.clone(),
                    path: vec![path],
                },
                Some(DomainKind::Integer),
                bound,
            )
            .map_err(StateClauseReplayError::ProofBound)?,
        ));
    }
    Ok(domains)
}

// ---------------------------------------------------------------------------
// The admitted package
// ---------------------------------------------------------------------------

/// What the clause's operation declares beyond `self` (FR-341: the clause binds `self` at level
/// 0, then `result` when the operation has one, then its parameters in declared order). The
/// clause's parameter nodes come from the generator's `ClauseShape`; each node's `name` and
/// `level` are read here. A parameter named `result` at level 1 is the result.
fn operation_declaration(
    graph: &ClauseGraphView<'_>,
    shape: &ClauseShape,
) -> Result<OperationDeclaration, StateClauseReplayError> {
    let mut declaration = OperationDeclaration::default();
    let declared = shape.declared_parameters(graph).map_err(|at| {
        StateClauseReplayError::Document(DocumentError::Clause {
            refusal: StateFrameRefusal::MalformedClause { at },
        })
    })?;
    for (name, level) in declared {
        if name == "result" && level == "1" {
            declaration.result = true;
        } else {
            declaration.parameters.push(name);
        }
    }
    Ok(declaration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_semantic_value::location::{ExpressionLocation, ExpressionOwner};
    use fsl_replay_base::result::SeparationRefusal;
    use ix_trace_rs::trace;

    /// A document whose members are in non-sorted source order, whose text holds characters JSON
    /// escapes and whose numbers include a large integer, a fraction and an exponent form.
    #[derive(Serialize, FixedShape)]
    struct Vector {
        zebra: &'static str,
        alpha: &'static str,
        large: i64,
        fraction: f64,
        exponent: f64,
        middle: Option<()>,
    }

    fn vector() -> Vector {
        Vector {
            zebra: "quote \" backslash \\ control \u{1} letter \u{e9}",
            alpha: "first",
            large: 9_007_199_254_740_991,
            fraction: 0.25,
            exponent: 1.0e21,
            middle: None,
        }
    }

    /// FR-024-AC-53: the builder returns the bytes `core::canonical` returns, and the
    /// bytes are RFC 8785's: members by UTF-16 code unit, JSON escapes, ES6 number spellings.
    #[trace("FR-024-AC-53", "TC-035")]
    #[test]
    fn tc_035_the_builder_returns_what_core_canonical_returns_for_the_vector() {
        let document = vector();
        let built = encode_document(&document).expect("the vector encodes");
        assert_eq!(built.bytes, content_bytes(&document).expect("bytes"));
        let expected = "{\"alpha\":\"first\",\"exponent\":1e+21,\"fraction\":0.25,\
            \"large\":9007199254740991,\"middle\":null,\
            \"zebra\":\"quote \\\" backslash \\\\ control \\u0001 letter \u{e9}\"}";
        assert_eq!(String::from_utf8(built.bytes).expect("UTF-8"), expected);
    }

    fn package(bytes: &[u8]) -> ProvidedDocument {
        ProvidedDocument {
            bytes: bytes.to_vec(),
        }
    }

    const BANK: &[u8] = br#"{"package":{"identity":"test/bank","version":"1.0.0"}}"#;

    /// The model header names the one package that owns the object type; an unreadable package, a type nobody owns,
    /// a type that is no address, a package whose identity only shares a prefix, and two owners
    /// are each their own error.
    #[trace("FR-024-AC-52", "TC-035")]
    #[test]
    fn tc_035_the_model_header_is_the_one_owner_or_a_distinct_error() {
        let bank = package(BANK);
        let header = model_header(std::slice::from_ref(&bank), "ix://test/bank/Account")
            .expect("one package owns the type");
        assert_eq!(header.identity, "test/bank");

        let error = |packages: &[ProvidedDocument], object_type: &str| {
            model_header(packages, object_type)
                .err()
                .expect("the header is refused")
        };
        let owned = "ix://test/bank/Account";
        assert_eq!(
            error(&[package(b"not json")], owned),
            ModelError::Unreadable
        );
        assert_eq!(
            error(std::slice::from_ref(&bank), "ix://other/Thing"),
            ModelError::NoOwner {
                object_type: "ix://other/Thing".to_owned()
            }
        );
        assert_eq!(
            error(std::slice::from_ref(&bank), "test/bank/Account"),
            ModelError::NotAnAddress {
                object_type: "test/bank/Account".to_owned()
            }
        );
        let prefix = package(br#"{"package":{"identity":"test/ban","version":"1.0.0"}}"#);
        assert_eq!(
            error(&[prefix], owned),
            ModelError::NoOwner {
                object_type: owned.to_owned()
            }
        );
        assert_eq!(
            error(&[bank.clone(), bank], owned),
            ModelError::Ambiguous {
                object_type: owned.to_owned()
            }
        );
    }

    /// Equal or different document bytes with identical declared labels are both refused.
    #[trace("FR-024-AC-52", "TC-035")]
    #[test]
    fn tc_035_duplicate_document_labels_refuse_before_request() {
        let first = br#"{"identity":{"authority":"a","identity":"i"},"value":1}"#;
        let changed = br#"{"identity":{"authority":"a","identity":"i"},"value":2}"#;
        for second in [first.as_slice(), changed.as_slice()] {
            let error = ensure_unique_documents(&[first.as_slice(), second])
                .expect_err("repeated labels refuse regardless of bytes");
            assert!(
                matches!(error, StateClauseReplayError::DuplicateDocumentIdentity { identity }
                    if identity.authority == "a" && identity.identity == "i")
            );
        }
    }

    /// FR-024-AC-53: the production source of this module holds no encoder, no hashing, no member
    /// sort and no escaping routine of its own, and `sha2` is not a dependency.
    #[trace("FR-024-AC-53", "TC-035")]
    #[test]
    fn tc_035_the_module_encodes_only_through_core_canonical() {
        let source = include_str!("state_clause.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("the source has a production part")
            .replace(
                "use filament_canonical::{Encode, FixedShape, ReadError};",
                "",
            );
        for banned in [
            "filament_canonical",
            "sha2::",
            "extern crate sha2",
            "Sha256::",
            ".sort",
            "sort_by",
            "escape",
            "to_vec(",
        ] {
            assert!(
                !production.contains(banned),
                "the production source names `{banned}`"
            );
        }
        let manifest = include_str!("../../Cargo.toml");
        let dependencies = manifest
            .split("[dependencies]")
            .nth(1)
            .and_then(|rest| rest.split("\n[").next())
            .expect("the manifest has a dependencies table");
        assert!(!dependencies.contains("sha2 ="));
        assert!(!dependencies.contains("sha2="));
    }

    /// FR-024-AC-12: the node the envelope is rebuilt with is the `ClauseSite` node, so a copy
    /// keeps every child in its segment.
    #[trace("FR-024-AC-12", "TC-035")]
    #[test]
    fn tc_035_a_copied_node_key_keeps_its_child_nodes_in_order() {
        use filament_exact::{NodeKey, PathSegment};
        let bounds = filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 16);
        let key = |path, ordinal| {
            NodeKey::construct("graph".to_owned(), path, ordinal, &bounds, &storage)
                .expect("a small key is admitted")
        };
        let child =
            |name: &str| PathSegment::Node(key(vec![PathSegment::Text(name.to_owned())], 0));
        let parent = key(
            vec![
                child("left"),
                PathSegment::Text("between".to_owned()),
                child("right"),
            ],
            1,
        );
        let copy = copy_node_key(&parent, &bounds, &storage).expect("the key is copied");
        assert_eq!(copy, parent);
    }

    fn packet() -> WitnessPacket<StateClauseCounterexample> {
        WitnessPacket {
            obligation_identity: None,
            occurrence_key: None,
            clause_node: None,
            replay_target: ReplayTargetMembers::default(),
            profile_selections: None,
            run_limits: None,
            declared_domains: None,
            backend: None,
            trace_position: None,
            source: None,
            family_payload: Some(StateClauseCounterexample {
                observation: ClauseSelectionInput::Invocation {
                    invocation: DocumentRef {
                        authority: "test".to_owned(),
                        identity: "invocation".to_owned(),
                    },
                },
                witness: None,
            }),
        }
    }

    /// FR-024-AC-77: no record (a closed scope), a post state out of range, a clause that holds and
    /// an evaluation FSL refused or left undefined each leave the payload's
    /// witness absent and the replay running, so the replay's own settlement stands.
    #[trace("FR-024-AC-77", "TC-035")]
    #[test]
    fn tc_035_a_closed_scope_and_every_evaluation_outcome_carry_no_record() {
        let refused = SeparationRefusal {
            code: "integer_out_of_domain".to_owned(),
            cause: "outside-domain".to_owned(),
            fields: BTreeMap::new(),
        };
        let location = ExpressionLocation::root(ExpressionOwner::Body {
            function: "f".to_owned(),
            index: 0,
        });
        for derived in [
            Ok(None),
            Err(DerivationRefusal::RangeViolation(Vec::new())),
            Err(DerivationRefusal::NotRefuted),
            Err(DerivationRefusal::Refused(refused)),
            Err(DerivationRefusal::Undefined {
                expression: location,
                cause: "division-by-zero",
                detail: None,
            }),
            Err(DerivationRefusal::Exhausted),
        ] {
            let mut packet = packet();
            carry_derived_witness(&mut packet, derived).expect("the replay goes on");
            assert!(packet.family_payload.expect("payload").witness.is_none());
        }
    }

    /// FR-024-AC-77: a refusal of the request ends the replay as the replay's own refusal, read as
    /// every FSL refusal is, and an internal fault as a fault.
    #[trace("FR-024-AC-77", "FR-029-AC-16", "TC-035")]
    #[test]
    fn tc_035_a_request_refusal_and_a_fault_end_the_replay() {
        let mut packet = packet();
        let error = carry_derived_witness(
            &mut packet,
            Err(DerivationRefusal::Replay(
                ReplayRefusal::WrongModelGraphEntry,
            )),
        )
        .expect_err("a refusal ends the replay");
        assert!(matches!(
            &error,
            StateClauseReplayError::Refused(refusal)
                if matches!(**refusal, ReplayRefusal::WrongModelGraphEntry)
        ));
        assert!(matches!(
            ReplaySettlement::from(&error),
            ReplaySettlement::Refused(ReplayRefusal::WrongModelGraphEntry)
        ));
        let fault = carry_derived_witness(
            &mut packet,
            Err(DerivationRefusal::Fault(InternalFault::new(
                "replay", "broken",
            ))),
        )
        .expect_err("a fault ends the replay");
        assert!(matches!(fault, StateClauseReplayError::DerivationFault(_)));
        assert!(matches!(
            ReplaySettlement::from(&fault),
            ReplaySettlement::Fault
        ));
    }
}
