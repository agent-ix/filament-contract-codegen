//! The replay adapter: a decoded Kani falsification goes to FSL's layer-6 `replay` facade, and
//! FSL's own verdict comes back.
//!
//! This module builds the backend-witness transcript in the grammar `fsl-replay` admits from the
//! typed values [`decode_falsification`]
//! returns, binds each value to its parameter by
//! the parameter's node id, and calls [`fsl_replay::replay()`]. The executor recompiles the
//! request's identity-labelled source and evaluates the selected function itself, so the verdict
//! is FSL's, not a value this crate supplies.

use std::{collections::BTreeMap, fmt};

use filament_exact::{Bounds, Identifier, NodeKey, Stop, StorageBudget};
use filament_semantic_value::provenance::OccurrenceKey;
use filament_semantic_value::value_path::InvocationDocumentRef;
use filament_semantic_value::{
    catalog::Category, supplied_stop::SuppliedLimits, value_path::ObservationIdentity,
};
use fsl_foundation::QualifiedName;
#[cfg(any(test, feature = "test-support"))]
use fsl_eval::context::{EvalContext, StorageSettings};
#[cfg(any(test, feature = "test-support"))]
use fsl_foundation::budget::OutputAdmission;
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_foundation::node_wire::NodeWireError;
use fsl_foundation::{BackendId, SourceIdentity};
use fsl_package::{ClockConfiguration, ObligationIdentity};
#[cfg(any(test, feature = "test-support"))]
use fsl_replay::WitnessArmResult;
#[cfg(any(test, feature = "test-support"))]
use fsl_replay::replay;
use fsl_replay::{
    decode_replay_request, witness_entry_name, ReplayRefusal, ReplayRequestWire, StageLimits,
    StateEnvironment, Witness,
};
#[cfg(any(test, feature = "test-support"))]
use fsl_replay_base::result::EvaluatedValue;
use fsl_replay_base::{
    bounds::ReplayLimits,
    identity::DeclaredDomain,
    limits::spine_limits::StageLimitsExt,
    outcome::{call_site_refusal::CallSiteRefusal, front_end_refusal::DependencyInputRefusal},
    request::{DependencyEntryWire, ReplayPackage as FslReplayPackage},
    result::{DisagreementCause, ReplayResult, ReplaySource, WitnessSettlement},
    shared_wire::request_clocks::{InvalidClock, RequestClocks},
    target::{ReplayTarget, ReplayTargetMembers, RequestTargetWire},
    witness::{
        CanonicalAssignment, EnvelopeSource, MalformedTranscript, NoPayload, WitnessEnvelope,
        WitnessPacket, WitnessRefusal, WitnessValue,
    },
};
use fsl_replay_spine::spine::{
    call_site::{CallSite, CallSiteInputs, CallSiteUnit, FunctionSite, ValueParitySite},
    DependencyInput, SuppliedLibrary,
};
use ix_trace_rs::implements;

#[cfg(any(test, feature = "test-support"))]
use crate::{
    kani::generate::corpus::bounded_kani_corpus::{BoundedCorpusArtifacts, BoundedCorpusCase},
    replay::witness::decode_playback,
};
use crate::{
    kani::identity::{KaniObligationHarness, KaniObligationIdentity},
    kani::output::playback::{Playback, WitnessDecodeLimits},
    kani::terminal::ReplaySettlement,
    replay::{
        e9::FunctionReplayRequest,
        obligation::{ObligationIdentityError, contract_arguments, function_contract_identity},
        witness::{DecodeFailure, decode_falsification, first_out_of_domain},
    },
};

#[cfg(test)]
use crate::replay::witness::unbounded_decode_limits;

#[cfg(test)]
#[path = "../../../../tests/common/test_invocation.rs"]
mod test_invocation;

#[cfg(test)]
fn test_output_owner() -> OutputAdmission {
    OutputAdmission::new(fsl_foundation::budget::OutputAdmissionLimits {
        projected_nodes: 1_000_000,
    })
}

/// The Kani identity of a harness whose claim is a selected FSL function's Boolean result.
///
/// Unlike [`KaniObligationIdentity`], this carries no clause or source-span fields: FSL's
/// [`fsl_replay::CallSiteContext::call_site`] supplies the function node and declaration occurrence used for the typed replay
/// identity. `module_symbol` is absent for a top-level harness, as the bounded corpus emits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayHarnessIdentity {
    /// Optional Rust module containing the harness.
    pub module_symbol: Option<crate::core::identity::ModuleSymbol>,
    /// Kani harness function symbol.
    pub harness_symbol: crate::core::identity::HarnessSymbol,
    /// Argument bindings in the order Kani's harness draws them.
    pub arguments: Vec<crate::kani::identity::ObligationBinding>,
    package_name: String,
    package_bytes: Vec<u8>,
    source_identity: SourceIdentity,
    invocation: InvocationDocumentRef,
    function: NodeKey,
    declaration: OccurrenceKey,
}

impl ReplayHarnessIdentity {
    #[cfg(any(test, feature = "test-support"))]
    fn qualified_harness(&self) -> String {
        self.module_symbol.as_ref().map_or_else(
            || self.harness_symbol.to_string(),
            |module| format!("{module}::{}", self.harness_symbol),
        )
    }

    #[implements("FR-024-AC-79")]
    pub fn matches_package(&self, package: &ReplayPackage) -> bool {
        self.package_name == package.inputs.package_name
            && self.package_bytes == package.site.package
            && self.source_identity == package.inputs.source.source_identity()
            && self.invocation == package.inputs.invocation
            && self.function == package.site.site.function
            && self.declaration == package.site.site.declaration
    }
}

/// The request's `backend` member: the identity of the backend that found the counterexample.
/// FSL records it and does not interpret it (AD-002); the only backend this crate runs is Kani.
const BACKEND_IDENTITY: &str = "kani";

/// One parameter of the function the replay selects: the harness argument name a decoded value
/// carries, and the parameter's structural node identity spelled as FSL names a witness entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayParameter<'a> {
    /// The harness argument identifier the decoded value is named by.
    pub argument: &'a str,
    /// The parameter's witness entry name: `witness_entry_name` of its node id in the proved
    /// package. `parameters` slices list these in ascending node id order, the order FSL requires
    /// of a function witness's entries.
    pub node_id: &'a str,
}

/// Why a falsification produced no replay verdict.
#[derive(Debug)]
pub enum SpineReplayError {
    /// A request-local bounded copy stopped.
    Stopped(Stop),
    /// The typed playback could not be decoded.
    Decode(DecodeFailure),
    /// A decoded argument lies outside its declared proof domain.
    Domain {
        /// The argument that failed the domain check.
        argument: String,
    },
    /// A decoded value names an argument no [`ReplayParameter`] binds.
    UnboundArgument {
        /// The decoded value's name.
        argument: String,
    },
    /// The selected scalar Kani harness cannot transcribe this FSL value into its witness text.
    UnsupportedWitnessValue {
        /// The decoded argument's name.
        argument: String,
    },
    /// The harness or check text would change the transcript's field boundaries.
    FieldDelimiter,
    /// The transcript this adapter built is not one `fsl-replay` admits.
    Transcript(MalformedTranscript),
    /// The FSL executor refused the request before settling a verdict.
    Refused(Box<ReplayRefusal>),
    /// A witness-sourced request settled on the input arm.
    WrongArm,
    /// An input-sourced function evaluation returned no Boolean value.
    NoInputValue,
    /// The typed harness identity was created from a different FSL package/site.
    PackageIdentity,
    /// The harness has no function-contract obligation identity.
    Identity(ObligationIdentityError),
    /// The producer packet did not admit or bind to the selected function claim.
    Packet(FunctionPacketError),
    /// The replay request changed an admitted dependency identity or source selection.
    DependencySelectionMismatch(DependencySelectionMismatch),
}

impl fmt::Display for SpineReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped(cause) => write!(f, "the replay request owner stopped: {cause:?}"),
            Self::Decode(cause) => write!(f, "the Kani playback did not decode: {}", cause.code),
            Self::Domain { argument } => {
                write!(
                    f,
                    "the value of `{argument}` is outside its declared domain"
                )
            }
            Self::UnboundArgument { argument } => {
                write!(
                    f,
                    "no replay parameter is bound to the harness argument `{argument}`"
                )
            }
            Self::UnsupportedWitnessValue { argument } => {
                write!(
                    f,
                    "the harness argument `{argument}` is not an integer or Boolean"
                )
            }
            Self::FieldDelimiter => {
                f.write_str("the harness or check text contains a transcript delimiter")
            }
            Self::Transcript(cause) => write!(f, "the witness transcript is not admitted: {cause}"),
            Self::Refused(refusal) => write!(f, "the replay was refused: {refusal}"),
            Self::WrongArm => f.write_str("a witness-sourced request settled on the input arm"),
            Self::NoInputValue => f.write_str("the FSL input evaluation returned no Boolean value"),
            Self::PackageIdentity => {
                f.write_str("the harness identity belongs to another FSL package")
            }
            Self::Identity(cause) => write!(f, "the obligation identity was not built: {cause}"),
            Self::Packet(cause) => write!(f, "the producer packet was refused: {cause:?}"),
            Self::DependencySelectionMismatch(cause) => cause.fmt(f),
        }
    }
}

impl std::error::Error for SpineReplayError {}

impl From<ReplayRefusal> for SpineReplayError {
    fn from(refusal: ReplayRefusal) -> Self {
        Self::Refused(Box::new(refusal))
    }
}

impl From<MalformedTranscript> for SpineReplayError {
    fn from(cause: MalformedTranscript) -> Self {
        Self::Transcript(cause)
    }
}

#[cfg(any(test, feature = "test-support"))]
fn replay_with_intake(
    wire: ReplayRequestWire,
    replay_limits: ReplayLimits,
    bounds: &Bounds,
    storage: &StorageBudget,
    output_owner: &mut OutputAdmission,
) -> Result<ReplayResult, SpineReplayError> {
    let packages = match crate::replay::intake::package_input(
        wire.documents.iter().map(Vec::as_slice),
        bounds,
        storage,
    ) {
        Ok(packages) => packages,
        Err(fsl_model_intake::ReadFailure::Refused(cause)) => {
            return Err(SpineReplayError::Refused(Box::new(
                ReplayRefusal::DomainPackages(Box::new(cause)),
            )));
        }
        Err(fsl_model_intake::ReadFailure::Stopped(stop)) => {
            return Err(SpineReplayError::Stopped(stop));
        }
    };
    let mut context = route_eval_context(bounds);
    replay(fsl_replay::ReplayJob::new(
        decode_replay_request(wire, replay_limits),
        &packages,
        replay_limits,
        &mut context,
        output_owner,
        storage,
    ))
    .map_err(|refusal| SpineReplayError::Refused(Box::new(refusal)))
}

#[cfg(any(test, feature = "test-support"))]
fn route_eval_context(bounds: &Bounds) -> EvalContext<'_> {
    EvalContext::route_root(
        bounds,
        Default::default(),
        StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    )
}

/// Replays one decoded falsification through [`fsl_replay::replay()`].
///
/// `harness` and `check_text` fill the transcript's harness and check fields; `values` are the
/// decoded arguments, and `parameters` bind each argument name to its node id. A Boolean value
/// is replayed as the integer `1` or `0`, the encoding FSL admits for a Boolean parameter.
/// `request` receives the witness source and returns the complete request, whose package
/// reference, selection and limits are the proving run's.
///
/// # Errors
///
/// [`SpineReplayError`] when a value has no parameter, the transcript is not admitted, or the
/// executor refuses the request.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_falsification(
    harness: &str,
    check_text: &str,
    values: &[(String, WitnessValue)],
    parameters: &[ReplayParameter<'_>],
    request: impl FnOnce(ReplaySource) -> ReplayRequestWire,
    replay_limits: ReplayLimits,
    bounds: &Bounds,
    storage: &StorageBudget,
    output_owner: &mut OutputAdmission,
) -> Result<WitnessArmResult, SpineReplayError> {
    replay_falsification_through(
        harness,
        check_text,
        values,
        parameters,
        bounds,
        storage,
        |source| Ok(request(source.into())),
        &mut |wire| replay_with_intake(wire, replay_limits, bounds, storage, output_owner),
    )
}

/// The one function that renders a backend-witness transcript (FR-024-AC-2): the assertion block
/// `fsl-replay` admits, built from decoded values only and never from backend-native text. Each
/// binding is a name (a parameter node id, or a state field) and the integer decoded for it.
/// Every transcript this crate passes to [`Witness::parse`] comes from here.
///
/// # Errors
///
/// [`MalformedTranscript`] when `fsl-replay` does not admit the rendered block, as when a field
/// holds a delimiter.
pub fn render_witness<T: fmt::Display>(
    harness: &str,
    check_text: &str,
    bindings: &[(&str, T)],
) -> Result<Witness, MalformedTranscript> {
    let bindings = bindings
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>();
    Witness::parse(format!(
        "<<<assertion|{harness}|{check_text}|{}>>>",
        bindings.join(";")
    ))
}

/// What executes a built request: [`fsl_replay::replay()`], or a caller's wrapper around it.
#[cfg(any(test, feature = "test-support"))]
type Execute<'a> = &'a mut dyn FnMut(ReplayRequestWire) -> Result<ReplayResult, SpineReplayError>;

// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
fn replay_falsification_through(
    harness: &str,
    check_text: &str,
    values: &[(String, WitnessValue)],
    parameters: &[ReplayParameter<'_>],
    bounds: &Bounds,
    storage: &StorageBudget,
    request: impl FnOnce(EnvelopeSource) -> Result<ReplayRequestWire, SpineReplayError>,
    execute: Execute<'_>,
) -> Result<WitnessArmResult, SpineReplayError> {
    let witness = falsification_witness(harness, check_text, values, parameters, bounds, storage)?;
    let request = request(EnvelopeSource::Witness(witness))?;
    bounds.poll().map_err(SpineReplayError::Stopped)?;
    match execute(request) {
        Ok(ReplayResult::Witness(result)) => Ok(result),
        Ok(
            ReplayResult::Input(_)
            | ReplayResult::ObservedTemporal(_)
            | ReplayResult::ModelGraph(_)
            | ReplayResult::ProtocolAnalysis(_)
            | ReplayResult::Hybrid(_),
        ) => Err(SpineReplayError::WrongArm),
        Err(refusal) => Err(refusal),
    }
}

#[allow(clippy::result_large_err)]
fn falsification_witness(
    harness: &str,
    check_text: &str,
    values: &[(String, WitnessValue)],
    parameters: &[ReplayParameter<'_>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Witness, SpineReplayError> {
    if [harness, check_text]
        .iter()
        .any(|field| field.contains(['|', '<', '>']))
    {
        return Err(SpineReplayError::FieldDelimiter);
    }
    let mut bindings = values
        .iter()
        .map(|(argument, value)| {
            let position = parameters
                .iter()
                .position(|parameter| parameter.argument == argument)
                .ok_or_else(|| SpineReplayError::UnboundArgument {
                    argument: argument.clone(),
                })?;
            let parameter = &parameters[position];
            let text = match value {
                WitnessValue::Integer(integer) => integer.to_string(),
                WitnessValue::Boolean(boolean) => i128::from(*boolean).to_string(),
                // A declared enum member travels as FSL's canonical witness value text, which
                // the executor reads back against the parameter's own declaration.
                WitnessValue::Enum { .. } => {
                    value.to_value_text(bounds, storage).map_err(|_| {
                        SpineReplayError::UnsupportedWitnessValue {
                            argument: argument.clone(),
                        }
                    })?
                }
                WitnessValue::ExactInteger(_)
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
                    return Err(SpineReplayError::UnsupportedWitnessValue {
                        argument: argument.clone(),
                    });
                }
            };
            Ok((position, parameter.node_id, text))
        })
        .collect::<Result<Vec<_>, SpineReplayError>>()?;
    // FSL joins function witness entries by parameter node id and requires ascending id order,
    // which `parameters` lists; the entry names' text order is not that order.
    bindings.sort_unstable_by_key(|binding| binding.0);
    let bindings = bindings
        .into_iter()
        .map(|(_, name, text)| (name, text))
        .collect::<Vec<_>>();
    Ok(render_witness(harness, check_text, &bindings)?)
}

/// One raw document supplied to frame or state-clause replay. Its identity is declared in its bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProvidedDocument {
    /// The document's bytes.
    pub bytes: Vec<u8>,
}

/// One source file of a proved package: the source reference its lock records and the bytes the
/// replay recompiles.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LockedSource {
    /// The source reference's authority.
    pub authority: String,
    /// The source reference's identity.
    pub identity: String,
    /// The file's bytes, bound to its source identity in the request.
    pub bytes: Vec<u8>,
}

impl LockedSource {
    pub fn source_identity(&self) -> SourceIdentity {
        SourceIdentity::new(&self.authority, &self.identity)
    }

    pub fn wire(&self) -> (String, String) {
        (self.authority.clone(), self.identity.clone())
    }
}

/// One entry of the proved package lock's `dependency_selections`, with the dependency's own lock
/// source. FSL compiles a library from exactly one source unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyLock {
    /// The library identity.
    pub identity: String,
    /// The dependency's lock source.
    pub source: LockedSource,
    /// Original optional internal-step rows from this dependency lock.
    pub refinement_internals: Option<Vec<filament_contract_model::CheckedRefinementInternal>>,
}

/// Everything about the proving run a replay request repeats.
///
/// Replay inputs cannot silently acquire decode bounds (FR-016-AC-6, TC-026):
///
/// ```compile_fail
/// let _ = filament_contract_codegen::ReplayInputs::default();
/// ```
#[derive(Debug)]
pub struct ReplayInputs {
    /// Required limits for decoding the retained Kani witness.
    pub decode_limits: WitnessDecodeLimits,
    /// The originating checked package's manifest library name.
    pub package_name: String,
    /// The proved unit's source.
    pub source: LockedSource,
    /// The caller-selected invocation document for this function replay. This is passed through
    /// unchanged; it is not inferred from the function name, source identity or witness.
    pub invocation: InvocationDocumentRef,
    /// The independently selected pre-call observation and its source documents, required for
    /// function targets and omitted for other replay targets.
    pub function_observation: Option<FunctionSourceObservation>,
    /// The proved package lock's dependency selections, each with its own source.
    pub dependencies: Vec<DependencyLock>,
    /// The caller-owned value, deadline and cancellation bounds for this replay request.
    pub bounds: std::sync::Arc<Bounds>,
    /// The same request's caller-owned storage budget.
    pub storage: std::sync::Arc<StorageBudget>,
    /// The proving run's original stage limits, admitted by FSL.
    pub stage_limits: StageLimits,
    /// The configured supplied-value ceilings. Absence selects FSL's published defaults.
    pub supplied_limits: Option<SuppliedLimits>,
    /// The proving run's declared finite domains, keyed by their original proof positions.
    pub declared_domains: Vec<DeclaredDomain>,
    /// The configured reader bound for the replay request and envelopes.
    pub replay_limits: ReplayLimits,
    /// The clock selections the proving package recorded; FSL replays under these, never an empty
    /// selection (FR-016-AC-31).
    pub clocks: ReplayClocks,
}

/// Source documents that bind a function replay's selected invocation to its pre snapshot.
#[derive(Clone, Debug)]
pub struct FunctionSourceObservation {
    /// The request-selected identity of the pre-call snapshot.
    pub identity: ObservationIdentity,
    /// The admitted `filament.state.invocation/v1` document.
    pub invocation_document: Vec<u8>,
    /// The admitted `filament.state.snapshot/v1` pre document.
    pub pre_snapshot_document: Vec<u8>,
}

/// The clock selections a proving package recorded, in FSL's two namespaces. The program rows serve
/// the proved unit's own source ([`ReplayInputs::source`]); the dependency rows serve library
/// sources. An empty value is the selection of a package with no clocked unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayClocks {
    /// The package's `temporal_bindings` rows, by clock name.
    pub program: BTreeMap<String, ClockConfiguration>,
    /// The lock's `dependency_clock_selections` rows, by clock name.
    pub dependencies: BTreeMap<String, ClockConfiguration>,
}

impl ReplayClocks {
    /// The one place a replay request's clock selection is built: FSL's `RequestClocks::for_replay`
    /// with `program_source` as the proved unit's source.
    pub fn request(
        &self,
        program_source: (String, String),
    ) -> Result<RequestClocks, DependencyLockError> {
        RequestClocks::for_replay(
            program_source,
            self.program.clone(),
            self.dependencies.clone(),
        )
        .map_err(DependencyLockError::Clock)
    }
}

/// Why a lock's dependency selections are not a dependency input FSL admits.
#[derive(Debug)]
pub enum DependencyLockError {
    /// The selections are no dependency input FSL's `DependencyInput::new` admits: a library
    /// under an empty identity, a repeated identity or two libraries sharing a source owner.
    /// A library sharing the unit's owner is refused later, by the call site, as
    /// [`ReplayPackageError::CallSite`].
    Input(DependencyInputRefusal),
    /// A clock row the proving package recorded is no well-formed clock configuration (FR-016-AC-31).
    Clock(InvalidClock),
}

impl fmt::Display for DependencyLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(refusal) => {
                write!(
                    f,
                    "the lock's dependencies are no dependency input: {refusal}"
                )
            }
            Self::Clock(cause) => write!(f, "the lock's clock selection is not admitted: {cause}"),
        }
    }
}

impl std::error::Error for DependencyLockError {}

/// Why a [`ReplayPackage`] could not be built.
#[derive(Debug)]
pub enum ReplayPackageError {
    /// The request owner stopped while preparing the selected call site.
    Stopped(Stop),
    /// The selected function's name is not a valid identifier.
    InvalidFunction {
        /// The rejected name.
        function: String,
    },
    /// The lock's dependency selections are not admitted.
    Dependencies(DependencyLockError),
    /// FSL could not compile the unit against its dependencies or locate the function in it.
    CallSite(Box<CallSiteRefusal>),
    /// FSL could not spell an admitted parameter's structural witness entry name.
    WitnessEntryName(Stop),
    /// The producer package could not be retained as a complete raw replay document.
    RawPackage(filament_canonical::ReadError),
}

impl fmt::Display for ReplayPackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped(cause) => write!(f, "the replay package owner stopped: {cause:?}"),
            Self::InvalidFunction { function } => {
                write!(f, "`{function}` is not a valid function identifier")
            }
            Self::Dependencies(cause) => cause.fmt(f),
            Self::CallSite(refusal) => write!(f, "the call site was not located: {refusal}"),
            Self::WitnessEntryName(cause) => write!(f, "the witness entry name failed: {cause:?}"),
            Self::RawPackage(cause) => cause.fmt(f),
        }
    }
}

impl std::error::Error for ReplayPackageError {}

impl ReplayInputs {
    /// The lock with its dependencies in the ascending identity order the request carries, and the
    /// dependency input the same selections make. FSL's `DependencyInput::new` refuses an empty,
    /// repeated or shared-owner selection; this adapter checks none of those itself.
    pub fn admit(mut self) -> Result<(Self, DependencyInput, RequestClocks), DependencyLockError> {
        self.dependencies
            .sort_by(|left, right| left.identity.cmp(&right.identity));
        let libraries = self
            .dependencies
            .iter()
            .map(|dependency| SuppliedLibrary {
                identity: dependency.identity.clone(),
                source: dependency.source.source_identity(),
                path: dependency.source.identity.clone(),
                bytes: dependency.source.bytes.clone(),
            })
            .collect::<Vec<_>>();
        let input = DependencyInput::new(libraries).map_err(DependencyLockError::Input)?;
        let clocks = self.clocks.request(self.source.wire())?;
        Ok((self, input, clocks))
    }

    /// The request FSL replays: this lock's structural package reference, selecting
    /// `selected`, replaying `source`, with `documents` provided beside the unit's and the
    /// dependencies' sources.
    #[implements("FR-024-AC-79")]
    pub fn wire(
        &self,
        package: FslReplayPackage,
        replay_target: RequestTargetWire,
        source: ReplaySource,
        obligation_identity: ObligationIdentity,
        documents: &[&[u8]],
    ) -> Result<ReplayRequestWire, Stop> {
        let is_function_target = replay_target.members.function.is_some();
        let invocation = replay_target
            .members
            .function
            .as_ref()
            .map(|_| self.invocation.clone());
        let source_invocation =
            if matches!(&source, ReplaySource::Witness(_) | ReplaySource::Input(_)) {
                invocation.clone()
            } else {
                None
            };
        let observation = replay_target.members.function.as_ref().and_then(|_| {
            self.function_observation
                .as_ref()
                .map(|evidence| evidence.identity.clone())
        });
        let dependencies = self
            .dependencies
            .iter()
            .map(|dependency| DependencyEntryWire {
                identity: dependency.identity.clone(),
                sources: vec![dependency.source.wire()],
                refinement_internals: dependency.refinement_internals.clone(),
            })
            .collect();
        // One entry per source identity. FSL binds these bytes to the exact source lock.
        let sources = std::iter::once(&self.source)
            .chain(
                self.dependencies
                    .iter()
                    .map(|dependency| &dependency.source),
            )
            .map(|file| {
                (
                    file.authority.clone(),
                    file.identity.clone(),
                    file.bytes.clone(),
                )
            });
        let byte_provision = sources.collect();
        let declared_domains = self
            .declared_domains
            .iter()
            .map(|domain| domain.checked_copy(&self.bounds, &self.storage))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ReplayRequestWire {
            package,
            profile_selections: Vec::new(),
            dependencies,
            replay_target,
            source: std::sync::Arc::new(source),
            invocation,
            observation,
            source_invocation,
            certificate: None,
            obligation_identity,
            backend: BACKEND_IDENTITY.to_owned(),
            state_environment: StateEnvironment::new(Vec::new()),
            value_limits: *self.bounds.limits(),
            stage_limits: self.stage_limits.to_wire(),
            supplied_limits: self.supplied_limits,
            declared_domains,
            byte_provision,
            documents: documents
                .iter()
                .map(|bytes| bytes.to_vec())
                .chain(
                    is_function_target
                        .then(|| {
                            self.function_observation.as_ref().map(|evidence| {
                                [
                                    evidence.invocation_document.clone(),
                                    evidence.pre_snapshot_document.clone(),
                                ]
                            })
                        })
                        .into_iter()
                        .flatten()
                        .flatten(),
                )
                .collect(),
            // No Reference parameter is replayed on this path, so no object environment is supplied.
            object_environment: None,
        })
    }
}

/// A compiled proving-run package: FSL's selected function and parameter identities joined to
/// the lock the request repeats.
#[derive(Debug)]
pub struct ReplayPackage {
    inputs: ReplayInputs,
    /// The exact source refs FSL admitted for each dependency, retained apart from request creation.
    selected_dependencies: Vec<DependencyEntryWire>,
    selection: QualifiedName,
    site: CallSite<FunctionSite>,
    raw_package: FslReplayPackage,
    /// Each parameter's name and witness entry name, in ascending node id order.
    parameters: Vec<(String, String)>,
    kani_binding: Option<KaniProofBinding>,
}

/// The first request dependency that differs from the source selection FSL admitted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencySelectionMismatch {
    /// Position in the ascending dependency selection; a missing or extra entry has one absent side.
    pub position: usize,
    /// The admitted library identity and complete ordered source references, when present.
    pub expected: Option<DependencyEntryWire>,
    /// The request's library identity and complete ordered source references, when present.
    pub actual: Option<DependencyEntryWire>,
}

impl fmt::Display for DependencySelectionMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "replay dependency selection differs at position {}",
            self.position
        )
    }
}

impl std::error::Error for DependencySelectionMismatch {}

/// The retained proving-run identity and the FSL site selected for its hand-mirrored replay.
#[derive(Clone, Debug)]
struct KaniProofBinding {
    identity: KaniObligationIdentity,
    package_name: String,
    package_bytes: Vec<u8>,
    source_identity: SourceIdentity,
    invocation: InvocationDocumentRef,
    function: NodeKey,
    declaration: OccurrenceKey,
}

/// Which independently selected function-claim member a producer packet failed to match.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PacketClaimMember {
    /// The packet selected another function.
    Target,
    /// The packet selected another occurrence of the function.
    Occurrence,
    /// The packet named another subject node.
    Subject,
    /// The packet's profile selections differ from the request context.
    Profiles,
    /// The packet's value limits differ from the proving run.
    ValueLimits,
    /// The packet's declared domains differ from the proving run.
    Domains,
    /// The packet names a different backend producer.
    Backend,
    /// The packet's source arm is not the one this request path requires.
    SourceArm,
    /// The packet named another obligation.
    Obligation,
}

/// A producer packet did not admit or bind to the function claim selected for replay.
#[derive(Debug)]
pub enum FunctionPacketError {
    /// The request owner stopped while copying packet data into wire form.
    Stopped(Stop),
    /// FSL refused the packet before a request existed.
    Admission(WitnessRefusal),
    /// An admitted packet belongs to another claim.
    ClaimMismatch(PacketClaimMember),
    /// The supplied Kani identity differs from the identity retained with this FSL twin.
    ProvingRunMismatch,
    /// The selected Kani identity did not bind to this function package.
    Identity(ObligationIdentityError),
    /// This selected function has no non-Boolean value-parity claim.
    NoValueParityClaim,
}

impl fmt::Display for FunctionPacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped(cause) => write!(f, "the packet request owner stopped: {cause:?}"),
            Self::Admission(cause) => write!(f, "FSL refused the producer packet: {cause}"),
            Self::ClaimMismatch(member) => {
                write!(
                    f,
                    "the producer packet does not match the selected claim: {member:?}"
                )
            }
            Self::ProvingRunMismatch => {
                f.write_str("the Kani proving-run identity differs from this FSL twin")
            }
            Self::Identity(cause) => write!(f, "the selected claim identity failed: {cause}"),
            Self::NoValueParityClaim => {
                f.write_str("the selected function has no value-parity claim")
            }
        }
    }
}

impl std::error::Error for FunctionPacketError {}

/// The producer arm a function request path requires of its admitted packet.
#[derive(Clone, Copy)]
enum FunctionPacketArm {
    Witness,
    Input,
}

impl ReplayPackage {
    /// Compiles `inputs.source` against the lock's dependencies and locates `function` in it.
    /// A dependency the unit imports is compiled from its lock source; one the unit does not
    /// import changes nothing.
    ///
    /// # Errors
    ///
    /// [`ReplayPackageError`] when the function name is not an identifier, a dependency identity
    /// repeats, the dependencies are no dependency input, or FSL does not compile the unit or
    /// find the function.
    pub fn new(inputs: ReplayInputs, function: &str) -> Result<Self, ReplayPackageError> {
        let (inputs, dependency_input, clocks) =
            inputs.admit().map_err(ReplayPackageError::Dependencies)?;
        let invalid = || ReplayPackageError::InvalidFunction {
            function: function.to_owned(),
        };
        let identifier =
            Identifier::construct(function.to_owned(), &inputs.bounds, &inputs.storage)
                .map_err(ReplayPackageError::Stopped)?;
        let selection = QualifiedName::new(vec![identifier]).map_err(|_| invalid())?;
        let source = &inputs.source;
        let packages = fsl_model_intake::ModelPackageInput::new();
        let storage_owner =
            StorageOwner::new(inputs.storage.as_ref().clone(), "filament.codegen.function");
        let exec = Exec::route_root(&inputs.bounds, storage_owner);
        let site = crate::call_site_context()
            .call_site::<fsl_package::UseEmissionBudget, _>(
                source.source_identity(),
                CallSiteUnit::new(inputs.package_name.clone(), &source.identity, &source.bytes),
                CallSiteInputs {
                    packages: &packages,
                    dependencies: &dependency_input,
                    clocks: &clocks,
                },
                &selection,
                &exec,
            )
            .map_err(ReplayPackageError::CallSite)?;
        // `DependencyInput::new` and `call_site` admitted these sources before a replay
        // request exists. Keep their identity and order independently of `inputs.wire`.
        let selected_dependencies = inputs
            .dependencies
            .iter()
            .map(|dependency| DependencyEntryWire {
                identity: dependency.identity.clone(),
                sources: vec![dependency.source.wire()],
                refinement_internals: dependency.refinement_internals.clone(),
            })
            .collect();
        let mut ordered = site.site.parameters.iter().collect::<Vec<_>>();
        ordered.sort_unstable_by(|left, right| left.1.cmp(&right.1));
        let parameters = ordered
            .into_iter()
            .map(|(name, node)| {
                let entry_name = witness_entry_name(node, &inputs.bounds, &inputs.storage)
                    .map_err(ReplayPackageError::WitnessEntryName)?;
                Ok((name.as_str().to_owned(), entry_name))
            })
            .collect::<Result<Vec<_>, ReplayPackageError>>()?;
        let raw_package = FslReplayPackage::read(&site.package, u64::MAX)
            .map_err(ReplayPackageError::RawPackage)?;
        Ok(Self {
            inputs,
            raw_package,
            selected_dependencies,
            selection,
            site,
            parameters,
            kani_binding: None,
        })
    }

    /// Check each request dependency against the exact source selection admitted with this
    /// package. A changed source under the same library identity is a mismatch as well.
    ///
    /// # Errors
    ///
    /// Returns a dependency selection mismatch at the first missing, extra, reordered, or unequal entry.
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn check_dependency_selection(
        &self,
        request: &ReplayRequestWire,
    ) -> Result<(), DependencySelectionMismatch> {
        for position in 0..self
            .selected_dependencies
            .len()
            .max(request.dependencies.len())
        {
            let expected = self.selected_dependencies.get(position);
            let actual = request.dependencies.get(position);
            if expected != actual {
                return Err(DependencySelectionMismatch {
                    position,
                    expected: expected.cloned(),
                    actual: actual.cloned(),
                });
            }
        }
        Ok(())
    }

    /// Dispatch a request only when its dependency identity and complete source references
    /// still equal the independently admitted selection. The executor is never called on a
    /// mismatch, including a valid alternate source under the same library name.
    ///
    /// # Errors
    ///
    /// [`SpineReplayError::DependencySelectionMismatch`] before dispatch, or
    /// [`SpineReplayError::Refused`] if the executor refuses the admitted request.
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn replay_request_through<E>(
        &self,
        request: ReplayRequestWire,
        mut execute: impl FnMut(ReplayRequestWire) -> Result<ReplayResult, E>,
    ) -> Result<ReplayResult, SpineReplayError>
    where
        E: Into<SpineReplayError>,
    {
        self.check_dependency_selection(&request)
            .map_err(SpineReplayError::DependencySelectionMismatch)?;
        execute(request).map_err(Into::into)
    }

    /// Retains the independent Kani proving-run identity beside this selected FSL twin before
    /// any playback is decoded. The caller is responsible for pairing the hand-mirrored FSL
    /// source with the proof it represents; subsequent replays refuse another identity or site.
    ///
    /// # Errors
    ///
    /// [`ObligationIdentityError`] when the proof arguments do not bind this FSL function.
    pub fn with_kani_identity(
        mut self,
        identity: &KaniObligationIdentity,
    ) -> Result<Self, ObligationIdentityError> {
        self.obligation_identity(identity)?;
        self.kani_binding = Some(KaniProofBinding {
            identity: identity.clone(),
            package_name: self.inputs.package_name.clone(),
            package_bytes: self.site.package.clone(),
            source_identity: self.inputs.source.source_identity(),
            invocation: self.inputs.invocation.clone(),
            function: self.site.site.function.clone(),
            declaration: self.site.site.declaration.clone(),
        });
        Ok(self)
    }

    #[implements("FR-024-AC-79")]
    fn matches_kani_identity(&self, identity: &KaniObligationIdentity) -> bool {
        self.kani_binding.as_ref().is_some_and(|binding| {
            &binding.identity == identity
                && binding.package_name == self.inputs.package_name
                && binding.package_bytes == self.site.package
                && binding.source_identity == self.inputs.source.source_identity()
                && binding.invocation == self.inputs.invocation
                && binding.function == self.site.site.function
                && binding.declaration == self.site.site.declaration
        })
    }

    /// The parameters of the selected function, each with its node id.
    pub fn parameters(&self) -> Vec<ReplayParameter<'_>> {
        self.parameters
            .iter()
            .map(|(argument, node_id)| ReplayParameter { argument, node_id })
            .collect()
    }

    /// Binds one real Kani harness identity to this package's FSL-selected function site.
    ///
    /// The returned identity retains FSL's package, function and declaration identities. Passing
    /// it to a different package is rejected by [`replay_harness_counterexample`].
    #[implements("FR-024-AC-79")]
    pub fn harness_identity(
        &self,
        module_symbol: Option<crate::core::identity::ModuleSymbol>,
        harness_symbol: crate::core::identity::HarnessSymbol,
        arguments: Vec<crate::kani::identity::ObligationBinding>,
    ) -> Result<ReplayHarnessIdentity, ObligationIdentityError> {
        self.obligation_identity_for(
            crate::kani::identity::ObligationKind::Postcondition,
            &arguments,
        )?;
        Ok(ReplayHarnessIdentity {
            module_symbol,
            harness_symbol,
            arguments,
            package_name: self.inputs.package_name.clone(),
            package_bytes: self.site.package.clone(),
            source_identity: self.inputs.source.source_identity(),
            invocation: self.inputs.invocation.clone(),
            function: self.site.site.function.clone(),
            declaration: self.site.site.declaration.clone(),
        })
    }

    pub fn source_matches(&self, source: &[u8]) -> bool {
        self.inputs.source.bytes.as_slice() == source
    }

    /// Builds the typed E-9 request from one generated harness and decoded falsification without
    /// executing FSL. The complete generated identity, including its clause, source span and
    /// ordered oracles, must equal the identity retained with this selected package.
    ///
    /// # Errors
    ///
    /// [`SpineReplayError`] when the proving-run binding, playback, witness, request, or model
    /// package intake is not admitted.
    #[implements("FR-024-AC-79")]
    #[allow(clippy::result_large_err)]
    pub fn prepare_counterexample(
        &self,
        harness: &KaniObligationHarness,
        playback: &Playback<'_>,
    ) -> Result<FunctionReplayRequest, SpineReplayError> {
        let identity = &harness.identity;
        if !self.matches_kani_identity(identity) {
            return Err(SpineReplayError::PackageIdentity);
        }
        let obligation = self
            .obligation_identity(identity)
            .map_err(SpineReplayError::Identity)?;
        let values = decode_falsification(
            identity.harness_symbol.as_str(),
            identity.module_symbol.as_str(),
            &identity.arguments,
            playback,
            self.inputs.decode_limits,
        )
        .map_err(SpineReplayError::Decode)?;
        if let Some(argument) = first_out_of_domain(&identity.arguments, &values) {
            return Err(SpineReplayError::Domain {
                argument: argument.to_owned(),
            });
        }
        let harness = identity.harness_path().to_string();
        let witness = falsification_witness(
            &harness,
            identity.clause.clause().as_str(),
            &values,
            &self.parameters(),
            &self.inputs.bounds,
            &self.inputs.storage,
        )?;
        let packet = backend_function_packet(
            self,
            obligation.clone(),
            self.site.site.function.clone(),
            self.site.site.declaration.clone(),
            EnvelopeSource::Witness(witness),
        )
        .map_err(SpineReplayError::Stopped)?;
        let envelope = WitnessEnvelope::reconstruct(
            packet,
            self.inputs.replay_limits,
            &self.inputs.bounds,
            &self.inputs.storage,
        )
        .map_err(|cause| SpineReplayError::Packet(FunctionPacketError::Admission(cause)))?;
        let wire = self
            .request_from_envelope_for_arm(&envelope, obligation, FunctionPacketArm::Witness)
            .map_err(SpineReplayError::Packet)?;
        decode_replay_request(
            self.request_from_envelope(&envelope)
                .map_err(SpineReplayError::Packet)?,
            self.inputs.replay_limits,
        )
        .map_err(|refusal| SpineReplayError::Refused(Box::new(ReplayRefusal::Request(refusal))))?;
        let model_packages = crate::replay::intake::package_input(
            wire.documents.iter().map(Vec::as_slice),
            &self.inputs.bounds,
            &self.inputs.storage,
        )
        .map_err(|cause| match cause {
            fsl_model_intake::ReadFailure::Refused(refusal) => SpineReplayError::Refused(Box::new(
                ReplayRefusal::DomainPackages(Box::new(refusal)),
            )),
            fsl_model_intake::ReadFailure::Stopped(stop) => SpineReplayError::Stopped(stop),
        })?;
        Ok(FunctionReplayRequest {
            wire,
            model_packages,
            bounds: std::sync::Arc::clone(&self.inputs.bounds),
            storage: std::sync::Arc::clone(&self.inputs.storage),
            replay_limits: self.inputs.replay_limits,
            envelope,
        })
    }

    /// Evaluates this selected Boolean function as a FSL semantic oracle.
    ///
    /// This uses the `Input` arm only to check the renderer's function result. It is not backend
    /// or counterexample evidence; corpus counterexamples must use
    /// [`replay_harness_counterexample`] and its `Witness` arm.
    #[cfg(any(test, feature = "test-support"))]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn evaluate_boolean_function(
        &self,
        identity: &ReplayHarnessIdentity,
        output_owner: &mut OutputAdmission,
    ) -> Result<bool, SpineReplayError> {
        if !identity.matches_package(self) {
            return Err(SpineReplayError::PackageIdentity);
        }
        let obligation = self
            .obligation_identity_for(
                crate::kani::identity::ObligationKind::Postcondition,
                &identity.arguments,
            )
            .map_err(SpineReplayError::Identity)?;
        match self.replay_request_through(
            self.request_for_input_oracle(obligation)
                .map_err(SpineReplayError::Stopped)?,
            |request| {
                replay_with_intake(
                    request,
                    self.inputs.replay_limits,
                    &self.inputs.bounds,
                    &self.inputs.storage,
                    output_owner,
                )
            },
        )? {
            ReplayResult::Input(result) => match result.value() {
                Some(EvaluatedValue::Boolean(value)) => Ok(value),
                None => Err(SpineReplayError::NoInputValue),
            },
            ReplayResult::Witness(_)
            | ReplayResult::ObservedTemporal(_)
            | ReplayResult::ModelGraph(_)
            | ReplayResult::ProtocolAnalysis(_)
            | ReplayResult::Hybrid(_) => Err(SpineReplayError::WrongArm),
        }
    }

    /// Evaluates the selected function over positional `arguments` through the owner's `Input`
    /// arm and returns its Boolean result. This is semantic evaluation by FSL, not backend
    /// evidence: the arguments name the function's parameters in declaration order, and an enum
    /// argument is a [`WitnessValue::Enum`] the executor checks against the parameter's own
    /// declaration.
    ///
    /// # Errors
    ///
    /// [`SpineReplayError`] when an argument has no parameter, the executor refuses the request,
    /// or the evaluation returns no Boolean.
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn evaluate_boolean_over(
        &self,
        arguments: Vec<WitnessValue>,
        output_owner: &mut OutputAdmission,
    ) -> Result<bool, SpineReplayError> {
        let mut declared = self.site.site.parameters.iter().collect::<Vec<_>>();
        declared.sort_unstable_by(|left, right| left.1.cmp(&right.1));
        if declared.len() != arguments.len() {
            return Err(SpineReplayError::UnboundArgument {
                argument: format!(
                    "{} arguments for {} parameters",
                    arguments.len(),
                    declared.len()
                ),
            });
        }
        let assignments = declared
            .into_iter()
            .zip(arguments)
            .map(|((_, node), value)| CanonicalAssignment {
                parameter: node.clone(),
                value,
            })
            .collect();
        let request = self
            .inputs
            .wire(
                self.raw_package.clone(),
                RequestTargetWire::function(
                    self.selection.clone(),
                    self.site.site.declaration.clone(),
                ),
                ReplaySource::Input(assignments),
                ObligationIdentity::new(self.site.site.function.clone(), None, 0),
                &[],
            )
            .map_err(SpineReplayError::Stopped)?;
        match self.replay_request_through(request, |request| {
            replay_with_intake(
                request,
                self.inputs.replay_limits,
                &self.inputs.bounds,
                &self.inputs.storage,
                output_owner,
            )
        })? {
            ReplayResult::Input(result) => match result.value() {
                Some(EvaluatedValue::Boolean(value)) => Ok(value),
                _ => Err(SpineReplayError::NoInputValue),
            },
            ReplayResult::Witness(_)
            | ReplayResult::ObservedTemporal(_)
            | ReplayResult::ModelGraph(_)
            | ReplayResult::ProtocolAnalysis(_)
            | ReplayResult::Hybrid(_) => Err(SpineReplayError::WrongArm),
        }
    }

    /// The complete function-contract replay request from an independently supplied producer
    /// packet. FSL admits the packet, then CG binds it to this selected function and identity.
    ///
    /// The package reference's `dependencies` are the lock's dependency selections, one entry
    /// each, and the byte provision holds the proved unit's source and every dependency source.
    ///
    /// The request's `obligation_identity` slot holds the identity
    /// [`ReplayPackage::obligation_identity`] returns for `identity`, the harness replayed, so a
    /// slot that is not that harness's identity is not representable here.
    ///
    /// # Errors
    ///
    /// [`FunctionPacketError`] when `identity` has no function-contract identity, FSL refuses
    /// the packet, the retained proving-run binding differs, or an admitted packet belongs to
    /// another selected claim.
    pub fn request(
        &self,
        identity: &KaniObligationIdentity,
        packet: WitnessPacket<NoPayload>,
    ) -> Result<ReplayRequestWire, FunctionPacketError> {
        if !self.matches_kani_identity(identity) {
            return Err(FunctionPacketError::ProvingRunMismatch);
        }
        let obligation = self
            .obligation_identity(identity)
            .map_err(FunctionPacketError::Identity)?;
        self.request_from_packet(packet, obligation)
    }

    /// Completes a backend witness packet from this checked function selection and the retained
    /// proving-run identity before [`Self::request`] admits it. The transcript is FSL's already
    /// parsed witness; it is never interpreted to choose the function or declaration occurrence.
    ///
    /// # Errors
    ///
    /// [`ObligationIdentityError`] when the harness arguments do not bind to this function.
    pub fn backend_witness_packet(
        &self,
        identity: &KaniObligationIdentity,
        witness: Witness,
    ) -> Result<WitnessPacket<NoPayload>, FunctionPacketError> {
        let obligation = self
            .obligation_identity(identity)
            .map_err(FunctionPacketError::Identity)?;
        backend_function_packet(
            self,
            obligation,
            self.site.site.function.clone(),
            self.site.site.declaration.clone(),
            EnvelopeSource::Witness(witness),
        )
        .map_err(FunctionPacketError::Stopped)
    }

    /// Completes a value-parity producer packet from FSL's checked claim for this function, the
    /// generated-code driver's provider identity and the observed canonical input assignments.
    /// The obligation identity is the one FSL minted at [`fsl_replay::CallSiteContext::call_site`]; the caller supplies none.
    ///
    /// # Errors
    ///
    /// [`FunctionPacketError::NoValueParityClaim`] if the selected function is Boolean.
    pub fn value_parity_packet(
        &self,
        generator: &BackendId,
        assignments: Vec<CanonicalAssignment>,
    ) -> Result<WitnessPacket<NoPayload>, FunctionPacketError> {
        let claim = self.value_parity_claim()?;
        Ok(function_packet(
            self,
            FunctionPacketClaim {
                obligation: claim.obligation_identity.clone(),
                subject: self.site.site.function.clone(),
                occurrence: self.site.site.declaration.clone(),
            },
            EnvelopeSource::Input(assignments),
            generator.as_str(),
            Vec::new(),
        ))
    }

    /// Builds a value-parity request only after FSL admits the producer packet and its target,
    /// declaration occurrence, subject, `Input` arm, empty declared domains and obligation match
    /// the independently selected checked function claim. The request is built from this checked
    /// package, so a packet cannot select another one. A missing packet has no request path.
    ///
    /// # Errors
    ///
    /// [`FunctionPacketError`] when FSL refuses the packet or a packet member does not match the
    /// selected claim.
    pub fn value_parity_request(
        &self,
        packet: WitnessPacket<NoPayload>,
    ) -> Result<ReplayRequestWire, FunctionPacketError> {
        let obligation = self.value_parity_claim()?.obligation_identity.clone();
        let envelope = WitnessEnvelope::reconstruct(
            packet,
            self.inputs.replay_limits,
            &self.inputs.bounds,
            &self.inputs.storage,
        )
        .map_err(FunctionPacketError::Admission)?;
        self.request_from_envelope_for_arm(&envelope, obligation, FunctionPacketArm::Input)
    }

    fn value_parity_claim(&self) -> Result<&ValueParitySite, FunctionPacketError> {
        self.site
            .site
            .value_parity
            .as_ref()
            .ok_or(FunctionPacketError::NoValueParityClaim)
    }

    fn request_from_packet(
        &self,
        packet: WitnessPacket<NoPayload>,
        obligation: ObligationIdentity,
    ) -> Result<ReplayRequestWire, FunctionPacketError> {
        let envelope = WitnessEnvelope::reconstruct(
            packet,
            self.inputs.replay_limits,
            &self.inputs.bounds,
            &self.inputs.storage,
        )
        .map_err(FunctionPacketError::Admission)?;
        self.request_from_envelope_for_arm(&envelope, obligation, FunctionPacketArm::Witness)
    }

    fn request_from_envelope_for_arm(
        &self,
        envelope: &WitnessEnvelope<NoPayload>,
        obligation: ObligationIdentity,
        arm: FunctionPacketArm,
    ) -> Result<ReplayRequestWire, FunctionPacketError> {
        if envelope.replay_target() != &ReplayTarget::function(self.selection.clone(), None) {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Target,
            ));
        }
        if envelope.occurrence_key() != &self.site.site.declaration {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Occurrence,
            ));
        }
        if envelope.clause_node() != &self.site.site.function {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Subject,
            ));
        }
        if !envelope.profile_selections().is_empty() {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Profiles,
            ));
        }
        if envelope.run_limits() != *self.inputs.bounds.limits() {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::ValueLimits,
            ));
        }
        let expected_domains = match arm {
            FunctionPacketArm::Witness => self.inputs.declared_domains.as_slice(),
            FunctionPacketArm::Input => &[],
        };
        if envelope.declared_domains() != expected_domains {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Domains,
            ));
        }
        if matches!(arm, FunctionPacketArm::Witness)
            && envelope.backend().as_str() != BACKEND_IDENTITY
        {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Backend,
            ));
        }
        let expected_source = matches!(
            (arm, envelope.source()),
            (FunctionPacketArm::Witness, EnvelopeSource::Witness(_))
                | (FunctionPacketArm::Input, EnvelopeSource::Input(_))
        );
        if !expected_source {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::SourceArm,
            ));
        }
        if envelope.obligation_identity() != obligation {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Obligation,
            ));
        }
        self.request_from_envelope(envelope)
    }

    fn request_from_envelope(
        &self,
        envelope: &WitnessEnvelope<NoPayload>,
    ) -> Result<ReplayRequestWire, FunctionPacketError> {
        let ReplayTarget::Declaration { name, .. } = envelope.replay_target() else {
            return Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Target,
            ));
        };
        let mut request = self
            .inputs
            .wire(
                self.raw_package.clone(),
                RequestTargetWire::function(name.clone(), envelope.occurrence_key().clone()),
                envelope
                    .source()
                    .checked_copy(&self.inputs.bounds, &self.inputs.storage)
                    .map_err(FunctionPacketError::Stopped)?
                    .into(),
                envelope.obligation_identity(),
                &[],
            )
            .map_err(FunctionPacketError::Stopped)?;
        if matches!(envelope.source(), EnvelopeSource::Input(_)) {
            request.backend = envelope.backend().as_str().to_owned();
            request.declared_domains = envelope
                .declared_domains()
                .iter()
                .map(|domain| domain.checked_copy(&self.inputs.bounds, &self.inputs.storage))
                .collect::<Result<Vec<_>, _>>()
                .map_err(FunctionPacketError::Stopped)?;
            request.supplied_limits = Some(self.inputs.supplied_limits.unwrap_or_default());
        }
        Ok(request)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn request_for_input_oracle(
        &self,
        obligation: ObligationIdentity,
    ) -> Result<ReplayRequestWire, Stop> {
        self.inputs.wire(
            self.raw_package.clone(),
            RequestTargetWire::function(self.selection.clone(), self.site.site.declaration.clone()),
            ReplaySource::Input(Vec::new()),
            obligation,
            &[],
        )
    }

    /// The ADR-013 O-09 function-contract obligation identity of the selected function for the
    /// harness `identity`: its kind and its arguments, each joined by identifier to the
    /// parameter node id of this package's `FunctionSite`. The function node id and its
    /// `declaration` occurrence key are the site's own, never derived here.
    ///
    /// # Errors
    ///
    /// [`ObligationIdentityError`] when a harness argument names no parameter of the function.
    pub fn obligation_identity(
        &self,
        identity: &KaniObligationIdentity,
    ) -> Result<ObligationIdentity, ObligationIdentityError> {
        self.obligation_identity_for(identity.kind, &identity.arguments)
    }

    /// The typed identity of this selected function result for one non-clause Kani harness.
    ///
    /// The selected function and declaration occurrence come from FSL's [`fsl_replay::CallSiteContext::call_site`]; each
    /// argument is joined by identifier to that site's parameter node. Corpus harnesses prove a
    /// generated Boolean case predicate, so their FSL result is replayed as a postcondition.
    ///
    /// # Errors
    ///
    /// [`ObligationIdentityError`] when a harness argument names no parameter, a parameter has no
    /// harness binding, or an argument has no finite domain.
    pub fn obligation_identity_for(
        &self,
        kind: crate::kani::identity::ObligationKind,
        bindings: &[crate::kani::identity::ObligationBinding],
    ) -> Result<ObligationIdentity, ObligationIdentityError> {
        let arguments = contract_arguments(&self.site.site.parameters, bindings)?;
        function_contract_identity(
            self.site.site.obligation_identity(),
            &self.site.site.declaration,
            kind,
            &arguments,
        )
    }
}

/// The function backend adapter completes its packet from the retained proving-run selection
/// and the decoded witness source before the packet enters the replay request boundary.
fn backend_function_packet(
    package: &ReplayPackage,
    obligation: ObligationIdentity,
    subject: NodeKey,
    occurrence: OccurrenceKey,
    source: EnvelopeSource,
) -> Result<WitnessPacket<NoPayload>, Stop> {
    let declared_domains = package
        .inputs
        .declared_domains
        .iter()
        .map(|domain| domain.checked_copy(&package.inputs.bounds, &package.inputs.storage))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(function_packet(
        package,
        FunctionPacketClaim {
            obligation,
            subject,
            occurrence,
        },
        source,
        BACKEND_IDENTITY,
        declared_domains,
    ))
}

/// The checked claim members a function producer packet repeats.
struct FunctionPacketClaim {
    obligation: ObligationIdentity,
    subject: NodeKey,
    occurrence: OccurrenceKey,
}

fn function_packet(
    package: &ReplayPackage,
    claim: FunctionPacketClaim,
    source: EnvelopeSource,
    backend: &str,
    declared_domains: Vec<DeclaredDomain>,
) -> WitnessPacket<NoPayload> {
    WitnessPacket {
        obligation_identity: Some(claim.obligation),
        occurrence_key: Some(claim.occurrence),
        clause_node: Some(claim.subject),
        replay_target: ReplayTargetMembers::function(package.selection.clone()),
        profile_selections: Some(Vec::new()),
        run_limits: Some(*package.inputs.bounds.limits()),
        declared_domains: Some(declared_domains),
        backend: Some(backend.to_owned()),
        trace_position: Some(None),
        source: Some(source),
        family_payload: Some(NoPayload),
    }
}

/// Why a retained corpus case could not be replayed against its FSL source.
#[derive(Debug)]
pub enum BoundedCorpusReplayError {
    /// The retained unit/dependency package did not compile or select the corpus function.
    Package(ReplayPackageError),
    /// The package source did not match the case's retained source bytes.
    SourceMismatch,
    /// Kani playback could not be decoded or FSL refused the witness request.
    Replay(SpineReplayError),
}

/// Replay operations for generated bounded Kani corpus cases.
#[cfg(any(test, feature = "test-support"))]
pub trait BoundedCorpusReplay {
    /// Replays one captured counterexample against the case's retained FSL package.
    #[allow(clippy::result_large_err)]
    fn replay_counterexample(
        &self,
        invocation: InvocationDocumentRef,
        observation: FunctionSourceObservation,
        playback: &Playback<'_>,
        limits: WitnessDecodeLimits,
        output_owner: &mut OutputAdmission,
    ) -> Result<ReplayVerdict, BoundedCorpusReplayError>;

    #[cfg(test)]
    fn fsl_source_matches_case_claim(&self) -> Result<bool, BoundedCorpusReplayError>;
    #[cfg(test)]
    fn fsl_identity_rejects_case(&self, other: &Self) -> Result<bool, BoundedCorpusReplayError>;
    #[cfg(test)]
    fn replay_rejects_other_case_package(
        &self,
        playback: &Playback<'_>,
        other: &Self,
    ) -> Result<bool, BoundedCorpusReplayError>;
    #[cfg(test)]
    fn replay_rejects_wrong_harness(
        &self,
        playback: &Playback<'_>,
    ) -> Result<bool, BoundedCorpusReplayError>;
}

#[cfg(any(test, feature = "test-support"))]
impl BoundedCorpusReplay for BoundedCorpusCase {
    /// Replays bounded, parsed Kani counterexample playback against this case's retained FSL package.
    ///
    /// The caller supplies the selected invocation document reference and parses the complete
    /// captured text through [`filament_codegen_kani_run::kani::output::playback::parse_assertion_playback`].
    /// The package is compiled from the generated unit and imported dependency source each time;
    /// the harness identity is then tied to FSL's selected function site. The replay checks the
    /// parsed source length and value count against `limits` before native execution.
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    #[implements("FR-024-AC-79")]
    fn replay_counterexample(
        &self,
        invocation: InvocationDocumentRef,
        observation: FunctionSourceObservation,
        playback: &Playback<'_>,
        limits: WitnessDecodeLimits,
        output_owner: &mut OutputAdmission,
    ) -> Result<ReplayVerdict, BoundedCorpusReplayError> {
        replay_bounded_corpus_case(
            &self.artifacts,
            &self.harness_symbol,
            invocation,
            observation,
            playback,
            limits,
            output_owner,
        )
    }

    #[cfg(test)]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    fn fsl_source_matches_case_claim(&self) -> Result<bool, BoundedCorpusReplayError> {
        let package = compile_corpus_fsl_package(
            &self.artifacts.fsl_source,
            &self.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        if !package.source_matches(self.artifacts.fsl_source.contents.as_bytes()) {
            return Err(BoundedCorpusReplayError::SourceMismatch);
        }
        let identity = package
            .harness_identity(None, self.harness_symbol.clone(), Vec::new())
            .map_err(|error| BoundedCorpusReplayError::Replay(SpineReplayError::Identity(error)))?;
        let expected = self.expectation.expected_assertion_holds();
        Ok(package.parameters().is_empty()
            && identity.matches_package(&package)
            && package
                .evaluate_boolean_function(&identity, &mut test_output_owner())
                .ok()
                == Some(expected))
    }

    #[cfg(test)]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    fn fsl_identity_rejects_case(&self, other: &Self) -> Result<bool, BoundedCorpusReplayError> {
        let package = compile_corpus_fsl_package(
            &self.artifacts.fsl_source,
            &self.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        let identity = package
            .harness_identity(None, self.harness_symbol.clone(), Vec::new())
            .map_err(|error| BoundedCorpusReplayError::Replay(SpineReplayError::Identity(error)))?;
        let other = compile_corpus_fsl_package(
            &other.artifacts.fsl_source,
            &other.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        Ok(!identity.matches_package(&other))
    }

    #[cfg(test)]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    fn replay_rejects_other_case_package(
        &self,
        playback: &Playback<'_>,
        other: &Self,
    ) -> Result<bool, BoundedCorpusReplayError> {
        let package = compile_corpus_fsl_package(
            &self.artifacts.fsl_source,
            &self.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        let identity = package
            .harness_identity(None, self.harness_symbol.clone(), Vec::new())
            .map_err(|error| BoundedCorpusReplayError::Replay(SpineReplayError::Identity(error)))?;
        let other = compile_corpus_fsl_package(
            &other.artifacts.fsl_source,
            &other.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        replay_harness_counterexample(&identity, playback, &other, &mut test_output_owner())
            .map(|verdict| {
                matches!(
                    verdict,
                    ReplayVerdict::EvidenceFailure(EvidenceFailureCause::PackageIdentity)
                )
            })
            .map_err(BoundedCorpusReplayError::Replay)
    }

    #[cfg(test)]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    fn replay_rejects_wrong_harness(
        &self,
        playback: &Playback<'_>,
    ) -> Result<bool, BoundedCorpusReplayError> {
        let package = compile_corpus_fsl_package(
            &self.artifacts.fsl_source,
            &self.artifacts.fsl_dependency,
            unbounded_decode_limits(),
            tests::test_invocation_ref(),
            tests::test_function_observation(&tests::test_invocation_ref()),
        )
        .map_err(BoundedCorpusReplayError::Package)?;
        let Ok(harness) = crate::core::identity::HarnessSymbol::try_from("another_harness") else {
            return Ok(false);
        };
        let identity = package
            .harness_identity(None, harness, Vec::new())
            .map_err(|error| BoundedCorpusReplayError::Replay(SpineReplayError::Identity(error)))?;
        replay_harness_counterexample(&identity, playback, &package, &mut test_output_owner())
            .map(|verdict| {
                matches!(
                    verdict,
                    ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Decode(_))
                )
            })
            .map_err(BoundedCorpusReplayError::Replay)
    }
}

/// Replays a generated bounded corpus case from the public artifact and harness records.
///
/// This entry point lets the facade retain its original owned case type while the replay
/// implementation remains in this crate.
#[allow(clippy::result_large_err)]
#[implements("FR-024-AC-79")]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_bounded_corpus_case(
    artifacts: &BoundedCorpusArtifacts,
    harness_symbol: &crate::core::identity::HarnessSymbol,
    invocation: InvocationDocumentRef,
    observation: FunctionSourceObservation,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
    output_owner: &mut OutputAdmission,
) -> Result<ReplayVerdict, BoundedCorpusReplayError> {
    let package = compile_corpus_fsl_package(
        &artifacts.fsl_source,
        &artifacts.fsl_dependency,
        limits,
        invocation,
        observation,
    )
    .map_err(BoundedCorpusReplayError::Package)?;
    if !package.source_matches(artifacts.fsl_source.contents.as_bytes()) {
        return Err(BoundedCorpusReplayError::SourceMismatch);
    }
    let identity = package
        .harness_identity(None, harness_symbol.clone(), Vec::new())
        .map_err(|error| BoundedCorpusReplayError::Replay(SpineReplayError::Identity(error)))?;
    replay_harness_counterexample(&identity, playback, &package, output_owner)
        .map_err(BoundedCorpusReplayError::Replay)
}

#[implements("FR-024-AC-79")]
#[cfg(any(test, feature = "test-support"))]
fn compile_corpus_fsl_package(
    source: &crate::core::artifact::Artifact,
    dependency: &crate::core::artifact::Artifact,
    decode_limits: WitnessDecodeLimits,
    invocation: InvocationDocumentRef,
    function_observation: FunctionSourceObservation,
) -> Result<ReplayPackage, ReplayPackageError> {
    use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass, ValueLimits};
    use fsl_replay_base::bounds::ReplayLimits;
    use std::collections::BTreeMap;

    // The producer imports the dependency under this library name in its FSL source.
    const DEPENDENCY_NAME: &str = "ir-453/corpus-dependency";
    // The corpus producer assigns one name to its shared generated source unit.
    const PACKAGE_NAME: &str = "ir-453-corpus";
    let maximum = u64::MAX;
    let dependency_source = LockedSource {
        authority: "agent-ix".to_owned(),
        identity: DEPENDENCY_NAME.to_owned(),
        bytes: dependency.contents.as_bytes().to_vec(),
    };
    let function = "corpus_case";
    ReplayPackage::new(
        ReplayInputs {
            clocks: Default::default(),
            decode_limits,
            package_name: PACKAGE_NAME.to_owned(),
            invocation,
            function_observation: Some(function_observation),
            source: LockedSource {
                authority: "agent-ix".to_owned(),
                identity: source.path.clone(),
                bytes: source.contents.as_bytes().to_vec(),
            },
            dependencies: vec![DependencyLock {
                refinement_internals: None,
                identity: DEPENDENCY_NAME.to_owned(),
                source: dependency_source,
            }],
            bounds: std::sync::Arc::new(Bounds::new(
                ValueLimits {
                    integer_bits: maximum,
                    decimal_digits: maximum,
                    scale_expansion: maximum,
                    text_input_bytes: maximum,
                    text_scalars: maximum,
                    normalized_scalars: maximum,
                    unit_edges: maximum,
                    value_occurrences: maximum,
                },
                Cancel::new(),
            )),
            storage: std::sync::Arc::new(StorageBudget::new(StorageClass::Workspace, maximum)),
            stage_limits: StageLimits::default(),
            supplied_limits: None,
            declared_domains: Vec::new(),
            replay_limits: ReplayLimits::default(),
        },
        function,
    )
}

/// Why a counterexample is evidence failure: the backend's evidence and the native replay do not
/// establish the same typed violation.
#[derive(Debug)]
pub enum EvidenceFailureCause {
    /// The parsed playback did not decode against the obligation's schema or names another harness.
    Decode(DecodeFailure),
    /// A decoded value lies outside its argument's declared domain.
    Domain {
        /// The argument the value is bound to.
        argument: String,
    },
    /// The selected FSL package/site differs from the one that created this Kani identity.
    PackageIdentity,
    /// Native replay ran and did not settle a reproduced violation.
    Verdict {
        /// The settlement FSL reached.
        settlement: WitnessSettlement,
        /// The category FSL evaluated.
        category: Category,
        /// FSL's typed disagreement cause: present exactly when the settlement is
        /// `Inconclusive`.
        disagreement: Option<DisagreementCause>,
    },
}

/// The verdict on one backend counterexample. A counterexample that is not reproduced is never
/// a clause success or failure: it is evidence failure, whatever its cause.
#[derive(Debug)]
pub enum ReplayVerdict {
    /// Native replay reproduced the violation the backend reported.
    Reproduced,
    /// The counterexample is not valid evidence.
    EvidenceFailure(EvidenceFailureCause),
}

impl<'a> From<&'a DependencyLockError> for ReplaySettlement<'a> {
    fn from(error: &'a DependencyLockError) -> Self {
        match error {
            DependencyLockError::Input(refusal) => Self::SetupRefused(refusal.code()),
            DependencyLockError::Clock(_) => Self::CgDefect,
        }
    }
}

impl<'a> From<&'a ReplayPackageError> for ReplaySettlement<'a> {
    fn from(error: &'a ReplayPackageError) -> Self {
        match error {
            ReplayPackageError::Stopped(stop) => stop.into(),
            ReplayPackageError::InvalidFunction { .. } => Self::CgDefect,
            ReplayPackageError::Dependencies(cause) => cause.into(),
            ReplayPackageError::CallSite(refusal) => refusal.as_ref().into(),
            ReplayPackageError::WitnessEntryName(_) | ReplayPackageError::RawPackage(_) => {
                Self::CgDefect
            }
        }
    }
}

impl<'a> From<&'a SpineReplayError> for ReplaySettlement<'a> {
    fn from(error: &'a SpineReplayError) -> Self {
        match error {
            SpineReplayError::Stopped(stop) => stop.into(),
            SpineReplayError::UnboundArgument { .. }
            | SpineReplayError::UnsupportedWitnessValue { .. }
            | SpineReplayError::FieldDelimiter
            | SpineReplayError::Transcript(_)
            | SpineReplayError::WrongArm
            | SpineReplayError::Decode(_)
            | SpineReplayError::Domain { .. }
            | SpineReplayError::Identity(_)
            | SpineReplayError::Packet(_)
            | SpineReplayError::DependencySelectionMismatch(_) => Self::CgDefect,
            SpineReplayError::NoInputValue => Self::CgDefect,
            SpineReplayError::PackageIdentity => Self::CgDefect,
            SpineReplayError::Refused(refusal) => Self::Refused(refusal),
        }
    }
}

impl<'a> From<EvidenceFailureCause> for ReplaySettlement<'a> {
    fn from(cause: EvidenceFailureCause) -> Self {
        match cause {
            // A playback that does not type against the persisted bindings, and a value outside
            // the harness proof bound, are this repository's defects.
            EvidenceFailureCause::Decode(_)
            | EvidenceFailureCause::Domain { .. }
            | EvidenceFailureCause::PackageIdentity => Self::CgDefect,
            EvidenceFailureCause::Verdict {
                disagreement: Some(cause),
                ..
            } => Self::Disagreement(cause),
            // FSL settles a disagreement with its cause. A settlement that carries none is a
            // reproduction in a category other than `violation` (FR-016-AC-13): the replay
            // agreed with the run yet evaluated no violation. It is neither a refutation nor a
            // disagreement FSL typed, and no cause is invented for it, so it reads as a defect.
            EvidenceFailureCause::Verdict {
                disagreement: None, ..
            } => Self::CgDefect,
        }
    }
}

impl<'a> From<ReplayVerdict> for ReplaySettlement<'a> {
    fn from(verdict: ReplayVerdict) -> Self {
        match verdict {
            ReplayVerdict::Reproduced => Self::Reproduced,
            ReplayVerdict::EvidenceFailure(cause) => cause.into(),
        }
    }
}

/// Decodes `playback` against the generated harness's complete identity, checks every value against its declared domain,
/// replays it natively through `package` and reports the verdict. The package must first retain
/// this exact proving-run identity with [`ReplayPackage::with_kani_identity`]. The caller parses
/// the complete captured text through [`crate::kani::output::playback::parse_assertion_playback`]; replay rechecks the
/// parsed source length and value count against the package's proving-run limits.
///
/// # Errors
///
/// [`SpineReplayError`] when the adapter cannot build an admitted request or FSL refuses it;
/// those are not verdicts on the evidence.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_counterexample(
    harness: &KaniObligationHarness,
    playback: &Playback<'_>,
    package: &ReplayPackage,
    output_owner: &mut OutputAdmission,
) -> Result<ReplayVerdict, SpineReplayError> {
    let request = match package.prepare_counterexample(harness, playback) {
        Ok(request) => request,
        Err(SpineReplayError::Decode(cause)) => {
            return Ok(ReplayVerdict::EvidenceFailure(
                EvidenceFailureCause::Decode(cause),
            ));
        }
        Err(SpineReplayError::Domain { argument }) => {
            return Ok(ReplayVerdict::EvidenceFailure(
                EvidenceFailureCause::Domain { argument },
            ));
        }
        Err(SpineReplayError::PackageIdentity) => {
            return Ok(ReplayVerdict::EvidenceFailure(
                EvidenceFailureCause::PackageIdentity,
            ));
        }
        Err(cause) => return Err(cause),
    };
    let (wire, model_packages, bounds, storage, replay_limits, _envelope) = request.into_parts();
    let mut context = route_eval_context(&bounds);
    let result = replay(fsl_replay::ReplayJob::new(
        decode_replay_request(wire, replay_limits),
        &model_packages,
        replay_limits,
        &mut context,
        output_owner,
        &storage,
    ))
    .map_err(|refusal| SpineReplayError::Refused(Box::new(refusal)))?;
    match result {
        ReplayResult::Witness(arm) => Ok(verdict_of(
            arm.settlement(),
            arm.category(),
            arm.into_disagreement(),
        )),
        ReplayResult::Input(_)
        | ReplayResult::ObservedTemporal(_)
        | ReplayResult::ModelGraph(_)
        | ReplayResult::ProtocolAnalysis(_)
        | ReplayResult::Hybrid(_) => Err(SpineReplayError::WrongArm),
    }
}

/// Replays a corpus harness's real Kani playback against the exact FSL function source retained
/// by that case. The FSL obligation identity is derived from the package's selected `FunctionSite`,
/// not from a fabricated clause identity.
///
/// # Errors
///
/// [`SpineReplayError`] when the playback cannot be decoded or FSL refuses the replay request.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_harness_counterexample(
    identity: &ReplayHarnessIdentity,
    playback: &Playback<'_>,
    package: &ReplayPackage,
    output_owner: &mut OutputAdmission,
) -> Result<ReplayVerdict, SpineReplayError> {
    replay_harness_counterexample_through(identity, playback, package, |wire| {
        replay_with_intake(
            wire,
            package.inputs.replay_limits,
            &package.inputs.bounds,
            &package.inputs.storage,
            output_owner,
        )
    })
}

/// [`replay_harness_counterexample`] with an injected executor, for recording the exact typed
/// request FSL receives in focused tests.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_harness_counterexample_through<E>(
    identity: &ReplayHarnessIdentity,
    playback: &Playback<'_>,
    package: &ReplayPackage,
    mut execute: impl FnMut(ReplayRequestWire) -> Result<ReplayResult, E>,
) -> Result<ReplayVerdict, SpineReplayError>
where
    E: Into<SpineReplayError>,
{
    if !identity.matches_package(package) {
        return Ok(ReplayVerdict::EvidenceFailure(
            EvidenceFailureCause::PackageIdentity,
        ));
    }
    let module = identity
        .module_symbol
        .as_ref()
        .map_or("", crate::core::identity::ModuleSymbol::as_str);
    let decoded = match decode_playback(
        identity.harness_symbol.as_str(),
        module,
        &identity.arguments,
        playback,
        package.inputs.decode_limits,
    ) {
        Ok(decoded) => decoded,
        Err(cause) => {
            return Ok(ReplayVerdict::EvidenceFailure(
                EvidenceFailureCause::Decode(cause),
            ));
        }
    };
    if let Some(argument) = first_out_of_domain(&identity.arguments, &decoded.values) {
        return Ok(ReplayVerdict::EvidenceFailure(
            EvidenceFailureCause::Domain {
                argument: argument.to_owned(),
            },
        ));
    }
    let obligation = package
        .obligation_identity_for(
            crate::kani::identity::ObligationKind::Postcondition,
            &identity.arguments,
        )
        .map_err(SpineReplayError::Identity)?;
    let result = replay_falsification_through(
        &identity.qualified_harness(),
        &decoded.check_text,
        &decoded.values,
        &package.parameters(),
        &package.inputs.bounds,
        &package.inputs.storage,
        |source| {
            let packet = backend_function_packet(
                package,
                obligation.clone(),
                identity.function.clone(),
                identity.declaration.clone(),
                source,
            )
            .map_err(SpineReplayError::Stopped)?;
            package
                .request_from_packet(packet, obligation)
                .map_err(SpineReplayError::Packet)
        },
        &mut |wire| package.replay_request_through(wire, &mut execute),
    )?;
    let settlement = result.settlement();
    let category = result.category();
    let disagreement = result.into_disagreement();
    Ok(verdict_of(settlement, category, disagreement))
}

/// [`replay_counterexample`] with the request handed to `execute` instead of straight to
/// [`fsl_replay::replay()`]: a caller that records or wraps the request FSL receives passes a
/// closure that ends in `fsl_replay::replay`. A different or absent retained proving-run binding
/// yields [`EvidenceFailureCause::PackageIdentity`] before decoding or invoking `execute`.
///
/// # Errors
///
/// As [`replay_counterexample`].
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_counterexample_through(
    harness: &KaniObligationHarness,
    playback: &Playback<'_>,
    package: &ReplayPackage,
    mut execute: impl FnMut(ReplayRequestWire) -> Result<ReplayResult, ReplayRefusal>,
) -> Result<ReplayVerdict, SpineReplayError> {
    let identity = &harness.identity;
    let failure = |cause| Ok(ReplayVerdict::EvidenceFailure(cause));
    if !package.matches_kani_identity(identity) {
        return failure(EvidenceFailureCause::PackageIdentity);
    }
    let values = match decode_falsification(
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        &identity.arguments,
        playback,
        package.inputs.decode_limits,
    ) {
        Ok(values) => values,
        Err(cause) => return failure(EvidenceFailureCause::Decode(cause)),
    };
    if let Some(argument) = first_out_of_domain(&identity.arguments, &values) {
        return failure(EvidenceFailureCause::Domain {
            argument: argument.to_owned(),
        });
    }
    let obligation = package
        .obligation_identity(identity)
        .map_err(SpineReplayError::Identity)?;
    let harness = identity.harness_path().to_string();
    let result = replay_falsification_through(
        &harness,
        identity.clause.clause().as_str(),
        &values,
        &package.parameters(),
        &package.inputs.bounds,
        &package.inputs.storage,
        |source| {
            let packet = backend_function_packet(
                package,
                obligation.clone(),
                package.site.site.function.clone(),
                package.site.site.declaration.clone(),
                source,
            )
            .map_err(SpineReplayError::Stopped)?;
            package
                .request_from_packet(packet, obligation.clone())
                .map_err(SpineReplayError::Packet)
        },
        &mut |wire| package.replay_request_through(wire, &mut execute),
    )?;
    let settlement = result.settlement();
    let category = result.category();
    let disagreement = result.into_disagreement();
    Ok(verdict_of(settlement, category, disagreement))
}

/// Replays a decoded enum comparison counterexample through the owner route: the selected FSL
/// function is evaluated by [`fsl_replay::replay()`] over the two declared members the witness
/// names, and its Boolean result is returned for the caller to compare with the harness's
/// expectation. `declaration` is the owner's key for the enum the operands are declared with.
///
/// # Errors
///
/// [`SpineReplayError`] when FSL refuses a member or the request, or the function result is not
/// a Boolean.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_enum_witness(
    package: &ReplayPackage,
    declaration: &NodeKey,
    witness: &crate::replay::scalar::EnumWitness,
    output_owner: &mut OutputAdmission,
) -> Result<bool, SpineReplayError> {
    let member = |name: &str| WitnessValue::Enum {
        declaration: declaration.clone(),
        member: name.to_owned(),
    };
    package.evaluate_boolean_over(
        vec![member(&witness.left_member), member(&witness.right_member)],
        output_owner,
    )
}

/// Replays a decoded float comparison counterexample through the owner route: the selected FSL
/// function is evaluated by [`fsl_replay::replay()`] over the exact bit patterns the witness names,
/// each as `WitnessValue::Float32` or `WitnessValue::Float64` bound by its parameter name, and its
/// Boolean result is returned for the caller to compare with the harness's expectation.
///
/// # Errors
///
/// [`SpineReplayError`] when a declared parameter has no witness value, FSL refuses a value or the
/// request, or the function result is not a Boolean.
// Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
#[allow(clippy::result_large_err)]
#[cfg(any(test, feature = "test-support"))]
pub fn replay_float_witness(
    package: &ReplayPackage,
    witness: &crate::replay::scalar::FloatWitness,
    output_owner: &mut OutputAdmission,
) -> Result<bool, SpineReplayError> {
    let arguments = package
        .parameters()
        .into_iter()
        .map(|parameter| {
            let (_, bits) = witness
                .operands
                .iter()
                .find(|(name, _)| name == parameter.argument)
                .ok_or_else(|| SpineReplayError::UnboundArgument {
                    argument: parameter.argument.to_owned(),
                })?;
            match witness.width.as_str() {
                "float32" => u32::try_from(*bits)
                    .map(WitnessValue::Float32)
                    .map_err(|_| SpineReplayError::UnsupportedWitnessValue {
                        argument: parameter.argument.to_owned(),
                    }),
                "float64" => Ok(WitnessValue::Float64(*bits)),
                _ => Err(SpineReplayError::UnsupportedWitnessValue {
                    argument: parameter.argument.to_owned(),
                }),
            }
        })
        .collect::<Result<Vec<_>, SpineReplayError>>()?;
    package.evaluate_boolean_over(arguments, output_owner)
}

/// The verdict one witness-arm settlement decides: only an agreement with backend evidence in
/// the `violation` category reproduces the backend's falsification; every other settlement is
/// evidence failure, carrying FSL's disagreement cause when it has one.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn verdict_of(
    settlement: WitnessSettlement,
    category: Category,
    disagreement: Option<DisagreementCause>,
) -> ReplayVerdict {
    match (settlement, category) {
        (WitnessSettlement::ReproducedWithEvaluatedWitness, Category::Violation) => {
            ReplayVerdict::Reproduced
        }
        (
            WitnessSettlement::ReproducedWithEvaluatedWitness | WitnessSettlement::Inconclusive,
            _,
        ) => ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Verdict {
            settlement,
            category,
            disagreement,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kani::generate::corpus::bounded_kani_corpus::test_support::{
        false_cases, true_false_cases,
    };
    use crate::kani::output::playback::parse_assertion_playback;
    use crate::kani::{
        abi::{KaniBindingRole, KaniIntegerBounds, KaniPrimitiveType},
        identity::ObligationBinding,
    };
    use filament_contract_model::{IntegerDomain, OverflowPolicy};
    use filament_exact::PathSegment;
    use filament_exact::{Bounds, Cancel, NodeKey, StorageBudget, StorageClass, ValueLimits};
    use filament_semantic_value::provenance::OccurrenceKey;
    use fsl_replay::{NoPayload, ReplayRequestRefusal, ReplayTargetMembers, WitnessPacket};
    use ix_trace_rs::trace;

    /// Each emitted corpus case compiles and evaluates its own retained FSL source, and its
    /// compiled package identity rejects the other case.
    #[trace("TC-023")]
    #[test]
    fn tc_023_each_corpus_case_compiles_result_and_identity() {
        let cases = true_false_cases();
        for (case, expected) in cases.iter().zip([true, false]) {
            assert_eq!(
                case.expectation.expected_assertion_holds(),
                expected,
                "fixture has the expected semantic polarity"
            );
            assert!(
                case.fsl_source_matches_case_claim()
                    .expect("the case FSL source compiles and evaluates"),
                "FSL result matches the expected semantic polarity"
            );
        }
        assert!(
            cases[0]
                .fsl_identity_rejects_case(&cases[1])
                .expect("both FSL packages compile")
        );
    }

    pub(super) use super::test_invocation::test_invocation_ref;

    const UNIT: &str = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        function f using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure { a <= b }\n";

    /// The invocation artifact names the closed identity pair. The replay request carries its revision.
    pub(super) fn test_function_observation(
        invocation: &InvocationDocumentRef,
    ) -> FunctionSourceObservation {
        let identity = ObservationIdentity {
            authority: "agent-ix".to_owned(),
            identity: "unit:pre-snapshot".to_owned(),
        };
        let invocation_document = serde_json::json!({
            "format": "filament.state.invocation/v1",
            "identity": {
                "authority": invocation.authority,
                "identity": invocation.identity,
            },
            "context": "test:context",
            "operation": "test:function",
            "self": {"population": "test:population", "key": "test:self"},
            "pre": {"identity": {"authority": identity.authority, "identity": identity.identity}},
            "post": {"identity": {"authority": "agent-ix", "identity": "unit:post-snapshot"}},
            "parameters": {},
            "result": null,
            "created": [],
            "deleted": [],
        })
        .to_string()
        .into_bytes();
        let pre_snapshot_document = serde_json::json!({
            "format": "filament.state.snapshot/v1",
            "identity": {"authority": identity.authority, "identity": identity.identity},
            "observation": "pre",
            "populations": [],
        })
        .to_string()
        .into_bytes();
        FunctionSourceObservation {
            identity,
            invocation_document,
            pre_snapshot_document,
        }
    }

    fn fixture_node(name: &str, bounds: &Bounds, storage: &StorageBudget) -> NodeKey {
        NodeKey::construct(
            "fixture".to_owned(),
            vec![PathSegment::Text(name.to_owned())],
            0,
            bounds,
            storage,
        )
        .expect("fixture node")
    }

    fn fixture_occurrence(
        node: NodeKey,
        role: &str,
        ordinal: u64,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> OccurrenceKey {
        let role = filament_exact::Role::construct(role.to_owned(), bounds, storage)
            .expect("fixture occurrence role");
        let origin = filament_exact::Origin::construct(role, ordinal, bounds, storage)
            .expect("fixture occurrence origin");
        OccurrenceKey::new(node, origin)
    }

    /// A source-bound typed identity rejects a different case package and a transcript naming
    /// another harness before any replay verdict is produced.
    #[trace("TC-023")]
    #[test]
    fn tc_023_source_replay_rejects_wrong_package_and_harness() {
        let cases = false_cases();
        let case = &cases[0];
        let transcript = format!(
            "/// Test generated for harness `{}`\n\
             /// Check for `assertion`: \"synthetic assertion\"\n\
             #[test]\n\
             fn kani_concrete_playback_synthetic() {{\n\
                 let concrete_vals: Vec<Vec<u8>> = vec![];\n\
                 kani::concrete_playback_run(concrete_vals, synthetic);\n\
             }}\n",
            case.harness_symbol.as_str()
        );
        let parsed = parse_assertion_playback(
            &transcript,
            case.harness_symbol.as_str(),
            "corpus",
            transcript.len(),
            0,
        )
        .unwrap();
        assert!(
            case.replay_rejects_other_case_package(&parsed, &cases[1])
                .unwrap()
        );
        assert!(case.replay_rejects_wrong_harness(&parsed).unwrap());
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

    fn package_from_source(source: &str, function: &str) -> ReplayPackage {
        package_named("fixture", source, function)
    }

    fn inputs_named(package_name: &str, source: &str) -> ReplayInputs {
        let limits = unlimited_value_limits();
        ReplayInputs {
            clocks: Default::default(),
            decode_limits: WitnessDecodeLimits {
                bytes: 1_048_576,
                values: 1024,
            },
            package_name: package_name.to_owned(),
            invocation: test_invocation_ref(),
            function_observation: Some(test_function_observation(&test_invocation_ref())),
            source: LockedSource {
                authority: "agent-ix".to_owned(),
                identity: "unit".to_owned(),
                bytes: source.as_bytes().to_vec(),
            },
            dependencies: Vec::new(),
            bounds: std::sync::Arc::new(Bounds::new(limits, Cancel::new())),
            storage: std::sync::Arc::new(StorageBudget::new(StorageClass::Workspace, 1 << 20)),
            stage_limits: StageLimits::default()
                .with_named("s1.input_bytes", 1 << 20)
                .unwrap(),
            supplied_limits: None,
            declared_domains: Vec::new(),
            replay_limits: ReplayLimits::default(),
        }
    }

    fn package_named(package_name: &str, source: &str, function: &str) -> ReplayPackage {
        let inputs = inputs_named(package_name, source);
        ReplayPackage::new(inputs, function)
            .unwrap_or_else(|cause| panic!("the unit must declare `{function}`: {cause}"))
    }

    fn package() -> ReplayPackage {
        package_from_source(UNIT, "f")
    }

    #[test]
    #[trace("FR-040-AC-7", "FR-029-AC-16")]
    fn replay_interruption_before_or_inside_dispatch_is_never_retried() {
        use filament_exact::CancelCause;

        for (before_dispatch, cause) in [
            (true, CancelCause::Requested),
            (false, CancelCause::Deadline),
        ] {
            let package = package();
            let parameters = package.parameters();
            let values = parameters
                .iter()
                .map(|parameter| (parameter.argument.to_owned(), WitnessValue::Integer(1)))
                .collect::<Vec<_>>();
            let bounds = &package.inputs.bounds;
            let mut dispatches = 0;
            let result = replay_falsification_through(
                "h",
                "c",
                &values,
                &parameters,
                bounds,
                &package.inputs.storage,
                |source| {
                    let wire = package
                        .inputs
                        .wire(
                            package.raw_package.clone(),
                            RequestTargetWire::function(
                                package.selection.clone(),
                                package.site.site.declaration.clone(),
                            ),
                            source.into(),
                            ObligationIdentity::new(package.site.site.function.clone(), None, 0),
                            &[],
                        )
                        .map_err(SpineReplayError::Stopped)?;
                    if before_dispatch {
                        bounds.cancel().cancel(cause);
                    }
                    Ok(wire)
                },
                &mut |_| {
                    dispatches += 1;
                    bounds.cancel().cancel(cause);
                    Err(SpineReplayError::Stopped(bounds.poll().unwrap_err()))
                },
            );
            assert!(
                matches!(result, Err(SpineReplayError::Stopped(filament_exact::Stop::Cancelled {
                cause: observed
            })) if observed == cause)
            );
            assert_eq!(dispatches, if before_dispatch { 0 } else { 1 });
        }
    }

    /// The witness-arm adapter renders a declared enum member as the transcript entry FSL's
    /// canonical value text gives it, not as an unsupported value. This checks the rendering and
    /// the refusal of other kinds only: the declaration key here is a stand-in, so FSL's reading
    /// of a real declaration is covered by the integration test
    /// `a_decoded_witness_replays_through_the_owner_route_as_the_declared_members`, which sends
    /// the owner's own declaration key through `fsl_replay::replay`.
    #[trace("TC-063", "FR-049-AC-10")]
    #[test]
    // Retain complete dependency mismatch fields inline; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    fn an_enum_witness_value_is_rendered_into_the_transcript_text() {
        let package = package_from_source(
            "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n\
             ordered enum Level { LOW, MID }\n\
             function lt using v(a: Level, b: Level): Boolean pure { a < b }\n",
            "lt",
        );
        let declaration = package.site.site.function.clone();
        let value = WitnessValue::Enum {
            declaration,
            member: "MID".to_owned(),
        };
        let values = package
            .parameters()
            .iter()
            .map(|parameter| {
                (
                    parameter.argument.to_owned(),
                    WitnessValue::Enum {
                        declaration: package.site.site.function.clone(),
                        member: "MID".to_owned(),
                    },
                )
            })
            .collect::<Vec<_>>();
        let mut seen = None;
        let outcome = replay_falsification_through(
            "h",
            "c",
            &values,
            &package.parameters(),
            &package.inputs.bounds,
            &package.inputs.storage,
            |source| {
                Ok(package
                    .inputs
                    .wire(
                        package.raw_package.clone(),
                        RequestTargetWire::function(
                            package.selection.clone(),
                            package.site.site.declaration.clone(),
                        ),
                        source.into(),
                        ObligationIdentity::new(package.site.site.function.clone(), None, 0),
                        &[],
                    )
                    .map_err(SpineReplayError::Stopped)?)
            },
            &mut |wire| {
                seen = Some(wire);
                Err(SpineReplayError::WrongArm)
            },
        );
        assert!(matches!(outcome, Err(SpineReplayError::WrongArm)));
        let seen_request = seen.expect("the request was built");
        let ReplaySource::Witness(witness) = seen_request.source.as_ref() else {
            panic!("a witness source");
        };
        let text = value
            .to_value_text(&package.inputs.bounds, &package.inputs.storage)
            .expect("the member has value text");
        assert!(
            witness.transcript().contains(&format!("={text}")),
            "{witness:?}"
        );
        let refused = replay_falsification_through(
            "h",
            "c",
            &[("a".to_owned(), WitnessValue::Text("x".to_owned()))],
            &package.parameters(),
            &package.inputs.bounds,
            &package.inputs.storage,
            |_| Err(SpineReplayError::WrongArm),
            &mut |_| Err(SpineReplayError::WrongArm),
        );
        assert!(matches!(
            refused,
            Err(SpineReplayError::UnsupportedWitnessValue { .. })
        ));
    }

    fn binding(identifier: &str) -> ObligationBinding {
        ObligationBinding {
            identifier: identifier.to_owned(),
            role: KaniBindingRole::Argument,
            primitive_type: KaniPrimitiveType::I64,
            integer_bounds: Some(KaniIntegerBounds {
                domain: IntegerDomain::Signed,
                minimum: 0,
                maximum: 9,
                overflow: OverflowPolicy::Reject,
            }),
            dependencies: Vec::new(),
        }
    }

    fn producer_packet(
        package: &ReplayPackage,
        obligation: ObligationIdentity,
    ) -> WitnessPacket<NoPayload> {
        WitnessPacket {
            obligation_identity: Some(obligation),
            occurrence_key: Some(package.site.site.declaration.clone()),
            clause_node: Some(package.site.site.function.clone()),
            replay_target: ReplayTargetMembers::function(package.selection.clone()),
            profile_selections: Some(Vec::new()),
            run_limits: Some(*package.inputs.bounds.limits()),
            declared_domains: Some(
                package
                    .inputs
                    .declared_domains
                    .iter()
                    .map(|domain| {
                        domain
                            .checked_copy(&package.inputs.bounds, &package.inputs.storage)
                            .expect("bounded fixture domain copy")
                    })
                    .collect(),
            ),
            backend: Some(BACKEND_IDENTITY.to_owned()),
            trace_position: Some(None),
            source: Some(EnvelopeSource::Witness(
                render_witness::<i128>("function_fixture", "falsified", &[])
                    .expect("the fixture witness renders"),
            )),
            family_payload: Some(NoPayload),
        }
    }

    /// A producer packet is admitted and bound to the independent function claim before
    /// request construction. Shape-valid packets for another source, package or subject refuse.
    #[trace(
        "FR-016-AC-28",
        "FR-024-AC-43",
        "FR-024-AC-46",
        "FR-024-AC-79",
        "TC-035"
    )]
    #[test]
    fn tc_035_function_request_requires_its_producer_packet() {
        let package = package();
        let obligation = package
            .obligation_identity_for(
                crate::kani::identity::ObligationKind::Postcondition,
                &[binding("a"), binding("b")],
            )
            .expect("both arguments bind");
        let packet = producer_packet(&package, obligation.clone());
        let occurrence = packet
            .occurrence_key
            .as_ref()
            .expect("the producer packet has an occurrence")
            .clone();
        let request = package
            .request_from_packet(packet, obligation.clone())
            .expect("the matching witness packet is admitted");
        assert_eq!(
            request.replay_target.occurrence_key.as_ref(),
            Some(&occurrence)
        );
        assert_eq!(
            request.invocation.as_ref(),
            Some(&package.inputs.invocation)
        );
        assert_eq!(
            request.source_invocation.as_ref(),
            Some(&package.inputs.invocation)
        );
        let readback = decode_replay_request(request, package.inputs.replay_limits)
            .expect("FSL reads the packet-backed request");
        assert_eq!(
            readback
                .replay_target()
                .and_then(ReplayTarget::occurrence_key),
            Some(&occurrence)
        );

        let mut wrong_arm = producer_packet(&package, obligation.clone());
        wrong_arm.source = Some(EnvelopeSource::Input(Vec::new()));
        assert!(matches!(
            package.request_from_packet(wrong_arm, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::SourceArm
            ))
        ));

        let mut wrong_subject = producer_packet(&package, obligation.clone());
        wrong_subject.clause_node = Some(fixture_node(
            "other",
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            package.request_from_packet(wrong_subject, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Subject
            ))
        ));

        let mut wrong_occurrence = producer_packet(&package, obligation.clone());
        wrong_occurrence.occurrence_key = Some(fixture_occurrence(
            package.site.site.function.clone(),
            "declaration",
            1,
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            package.request_from_packet(wrong_occurrence, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Occurrence
            ))
        ));

        let mut wrong_target = producer_packet(&package, obligation.clone());
        wrong_target.replay_target = ReplayTargetMembers::function(
            QualifiedName::new(vec![Identifier::construct(
                "other".to_owned(),
                &package.inputs.bounds,
                &package.inputs.storage,
            )
            .expect("valid name")])
            .expect("valid selection"),
        );
        assert!(matches!(
            package.request_from_packet(wrong_target, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Target
            ))
        ));

        let mut wrong_obligation = producer_packet(&package, obligation.clone());
        wrong_obligation.obligation_identity = Some(ObligationIdentity::new(
            fixture_node(
                "other-obligation",
                &package.inputs.bounds,
                &package.inputs.storage,
            ),
            None,
            0,
        ));
        assert!(matches!(
            package.request_from_packet(wrong_obligation, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Obligation
            ))
        ));

        let mut wrong_ordinal = producer_packet(&package, obligation.clone());
        wrong_ordinal.obligation_identity = Some(ObligationIdentity::new(
            package.site.site.function.clone(),
            None,
            1,
        ));
        assert!(matches!(
            package.request_from_packet(wrong_ordinal, obligation.clone()),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Obligation
            ))
        ));

        let mut missing_occurrence = producer_packet(&package, obligation.clone());
        missing_occurrence.occurrence_key = None;
        assert!(matches!(
            package.request_from_packet(missing_occurrence, obligation.clone()),
            Err(FunctionPacketError::Admission(
                WitnessRefusal::MissingMember("occurrence_key")
            ))
        ));
    }

    const VALUE_UNIT: &str = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        function f using v(x: Int[0, 9]): Integer pure { x + 1 }\n\
        function g using v(x: Int[0, 9]): Integer pure { x + 2 }\n";

    fn value_assignments(package: &ReplayPackage) -> Vec<CanonicalAssignment> {
        vec![CanonicalAssignment {
            parameter: package.site.site.parameters[0].1.clone(),
            value: WitnessValue::Integer(4),
        }]
    }

    /// A proving-run domain for the function's parameter, which a value-parity request must not
    /// carry.
    fn proving_run_domain(package: &ReplayPackage) -> DeclaredDomain {
        use filament_exact::Integer;
        use filament_semantic_value::bound::DomainKey;
        use fsl_foundation::bound::{DomainKind, FiniteBound, ProofBound};
        let bound = FiniteBound::integer_range(
            Integer::from(0_i64),
            Integer::from(9_i64),
            &package.inputs.bounds,
            &package.inputs.storage,
        )
        .expect("a valid range");
        let key = DomainKey::Node {
            node: package.site.site.parameters[0].1.clone(),
            path: Vec::new(),
        };
        DeclaredDomain::new(
            ProofBound::new(key, Some(DomainKind::Integer), bound).expect("a valid proof bound"),
        )
    }

    fn value_obligation(package: &ReplayPackage) -> ObligationIdentity {
        package
            .site
            .site
            .value_parity
            .as_ref()
            .expect("non-Boolean claim")
            .obligation_identity
            .clone()
    }

    /// The value-parity request carries the Input packet's declaration occurrence, target and
    /// FSL-minted obligation through typed readback and FSL's value-parity report.
    #[trace("FR-024-AC-44", "FR-024-AC-46", "TC-035")]
    #[test]
    fn tc_035_value_parity_request_binds_the_original_checked_claim() {
        use filament_exact::{Integer, Value};
        use fsl_replay::{ScalarOutcome, ValueClaim, ValueParityResult, replay_value_parity};

        let mut package = package_from_source(VALUE_UNIT, "f");
        package.inputs.declared_domains = vec![proving_run_domain(&package)];
        let obligation = value_obligation(&package);
        let generator = BackendId::new("generated-provider");
        let packet = package
            .value_parity_packet(&generator, value_assignments(&package))
            .expect("the function has a value claim");
        let envelope = WitnessEnvelope::reconstruct(
            packet,
            package.inputs.replay_limits,
            &package.inputs.bounds,
            &package.inputs.storage,
        )
        .expect("FSL admits the producer packet");
        assert_eq!(envelope.occurrence_key(), &package.site.site.declaration);
        assert!(
            matches!(envelope.source(), EnvelopeSource::Input(values) if values == &value_assignments(&package))
        );

        let wire = package
            .value_parity_request(
                package
                    .value_parity_packet(&generator, value_assignments(&package))
                    .expect("the function has a value claim"),
            )
            .expect("the selected claim binds its packet");
        assert_eq!(
            wire.replay_target.occurrence_key.as_ref(),
            Some(&package.site.site.declaration)
        );
        assert_eq!(wire.obligation_identity, obligation);
        assert_eq!(wire.backend, generator.as_str());
        assert!(wire.declared_domains.is_empty());
        assert!(!package.inputs.declared_domains.is_empty());
        let readback = decode_replay_request(
            package
                .value_parity_request(
                    package
                        .value_parity_packet(&generator, value_assignments(&package))
                        .expect("the function has a value claim"),
                )
                .expect("the selected claim binds its packet"),
            package.inputs.replay_limits,
        )
        .expect("FSL reads the packet-backed value request");
        assert_eq!(
            readback
                .replay_target()
                .and_then(ReplayTarget::occurrence_key),
            Some(&package.site.site.declaration)
        );
        assert_eq!(readback.obligation_identity(), obligation);

        let generated = ScalarOutcome::Value(Box::new(Value::Integer(Integer::from(5_i64))));
        let report = replay_value_parity(
            wire,
            &fsl_model_intake::ModelPackageInput::new(),
            ValueClaim { generated },
            package.inputs.replay_limits,
            package.inputs.bounds.cancel(),
        );
        assert_eq!(report.claim().function.as_ref(), Some(&package.selection));
        assert_eq!(report.claim().obligation, obligation);
        assert!(
            matches!(report.result(), ValueParityResult::Agrees { .. }),
            "the replay must agree with the selected scalar value: {:?}",
            report.result()
        );
    }

    /// Configured supplied ceilings reach the value-parity request and FSL's report; an omitted
    /// configuration produces the same complete object as the explicit defaults.
    #[trace("FR-024-AC-44", "TC-035")]
    #[test]
    fn tc_035_value_parity_request_carries_effective_supplied_limits() {
        let generator = BackendId::new("generated-provider");
        let defaults = SuppliedLimits::default();
        let request_with = |supplied: Option<SuppliedLimits>| {
            let mut package = package_from_source(VALUE_UNIT, "f");
            package.inputs.supplied_limits = supplied;
            let packet = package
                .value_parity_packet(&generator, value_assignments(&package))
                .expect("the function has a value claim");
            let wire = package
                .value_parity_request(packet)
                .expect("the selected claim binds its packet");
            (package, wire)
        };

        let (_, omitted) = request_with(None);
        let (_, explicit) = request_with(Some(defaults));
        assert_eq!(omitted.supplied_limits, Some(defaults));
        assert_eq!(omitted.supplied_limits, explicit.supplied_limits);

        let selected = defaults.with_numeric_magnitude_bits(defaults.numeric_magnitude_bits() + 3);
        let (package, wire) = request_with(Some(selected));
        assert_eq!(wire.supplied_limits, Some(selected));
        let readback = decode_replay_request(wire, package.inputs.replay_limits)
            .expect("FSL reads the complete supplied limits");
        assert_eq!(readback.supplied_limits(), selected);
    }

    /// Holding the selected claim fixed, another admitted packet or a changed packet member
    /// refuses with the mismatched member before any request exists.
    #[trace("FR-024-AC-44", "FR-024-AC-46", "TC-035")]
    #[test]
    fn tc_035_value_parity_refuses_packet_substitution_before_request() {
        let package = package_from_source(VALUE_UNIT, "f");
        let generator = BackendId::new("generated-provider");
        let packet = || {
            package
                .value_parity_packet(&generator, value_assignments(&package))
                .expect("the function has a value claim")
        };
        let refused = |packet: WitnessPacket<NoPayload>| package.value_parity_request(packet);

        let other = package_from_source(VALUE_UNIT, "g");
        let other_packet = other
            .value_parity_packet(&generator, value_assignments(&other))
            .expect("the second function has a value claim");
        assert_ne!(value_obligation(&package), value_obligation(&other));
        assert!(matches!(
            refused(other_packet),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Target
            ))
        ));

        let mut alternate = packet();
        alternate.occurrence_key = Some(fixture_occurrence(
            package.site.site.function.clone(),
            "declaration",
            1,
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            refused(alternate),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Occurrence
            ))
        ));

        let mut wrong_role = packet();
        wrong_role.occurrence_key = Some(fixture_occurrence(
            package.site.site.function.clone(),
            "expression",
            0,
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            refused(wrong_role),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Occurrence
            ))
        ));

        let mut wrong_node = packet();
        wrong_node.occurrence_key = Some(fixture_occurrence(
            fixture_node(
                "other-node",
                &package.inputs.bounds,
                &package.inputs.storage,
            ),
            "declaration",
            0,
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            refused(wrong_node),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Occurrence
            ))
        ));

        // `WitnessPacket` has no package member, so a foreign package is reachable only as the
        // packet that package's own checked claim produces for the same function name.
        let foreign = package_named("foreign", VALUE_UNIT, "f");
        let foreign_packet = foreign
            .value_parity_packet(&generator, value_assignments(&foreign))
            .expect("the foreign function has a value claim");
        assert!(matches!(
            refused(foreign_packet),
            Err(FunctionPacketError::ClaimMismatch(_))
        ));

        let mut wrong_subject = packet();
        wrong_subject.clause_node = Some(fixture_node(
            "other",
            &package.inputs.bounds,
            &package.inputs.storage,
        ));
        assert!(matches!(
            refused(wrong_subject),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Subject
            ))
        ));

        let mut wrong_arm = packet();
        wrong_arm.source = Some(EnvelopeSource::Witness(
            render_witness::<i128>("value_fixture", "falsified", &[])
                .expect("the fixture witness renders"),
        ));
        assert!(matches!(
            refused(wrong_arm),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::SourceArm
            ))
        ));

        let mut wrong_obligation = packet();
        wrong_obligation.obligation_identity = Some(ObligationIdentity::new(
            fixture_node(
                "other-obligation",
                &package.inputs.bounds,
                &package.inputs.storage,
            ),
            None,
            0,
        ));
        assert!(matches!(
            refused(wrong_obligation),
            Err(FunctionPacketError::ClaimMismatch(
                PacketClaimMember::Obligation
            ))
        ));

        let mut missing_occurrence = packet();
        missing_occurrence.occurrence_key = None;
        assert!(matches!(
            package.value_parity_request(missing_occurrence),
            Err(FunctionPacketError::Admission(
                WitnessRefusal::MissingMember("occurrence_key")
            ))
        ));
    }

    /// A Boolean function has no FSL value claim, so no Input packet or request exists for it,
    /// and a Witness-arm packet from the function path never builds a value-parity request.
    #[trace("FR-024-AC-44", "FR-024-AC-46", "TC-035")]
    #[test]
    fn tc_035_boolean_function_has_no_value_parity_path() {
        let boolean = package();
        let generator = BackendId::new("generated-provider");
        assert!(matches!(
            boolean.value_parity_packet(&generator, Vec::new()),
            Err(FunctionPacketError::NoValueParityClaim)
        ));
        let obligation = boolean
            .obligation_identity_for(
                crate::kani::identity::ObligationKind::Postcondition,
                &[binding("a"), binding("b")],
            )
            .expect("both arguments bind");
        assert!(matches!(
            boolean.value_parity_request(producer_packet(&boolean, obligation)),
            Err(FunctionPacketError::NoValueParityClaim)
        ));
    }

    /// The function request carries FSL's selected declaration occurrence.
    /// Packet-sourced provenance is a separate FR-024-AC-43 obligation.
    #[trace("FR-024-AC-79", "TC-035")]
    #[test]
    fn tc_035_function_request_carries_selected_site_and_occurrence() {
        let package = package();
        let obligation = package
            .obligation_identity_for(
                crate::kani::identity::ObligationKind::Postcondition,
                &[binding("a"), binding("b")],
            )
            .expect("both arguments bind");
        let request = package
            .request_for_input_oracle(obligation.clone())
            .unwrap();
        assert_eq!(
            request.replay_target.members.function.as_ref(),
            Some(&package.selection)
        );
        assert!(request.replay_target.members.frame_operation.is_none());
        assert!(request.replay_target.members.state_clause.is_none());
        assert_eq!(
            request.replay_target.occurrence_key.as_ref(),
            Some(&package.site.site.declaration)
        );
        assert_eq!(
            request.invocation.as_ref(),
            Some(&package.inputs.invocation)
        );
        assert_eq!(
            request.source_invocation.as_ref(),
            Some(&package.inputs.invocation)
        );
        decode_replay_request(request, package.inputs.replay_limits)
            .expect("FSL admits the input request with its selected invocation");
    }

    /// FSL rejects a missing function occurrence before checking provided bytes.
    #[trace("FR-024-AC-45", "TC-035")]
    #[test]
    fn tc_035_missing_function_request_occurrence_refuses_before_byte_provision() {
        let package = package();
        let obligation = package
            .obligation_identity_for(
                crate::kani::identity::ObligationKind::Postcondition,
                &[binding("a"), binding("b")],
            )
            .expect("both arguments bind");
        let request = package
            .request_for_input_oracle(obligation.clone())
            .unwrap();
        assert!(!request.byte_provision.is_empty());
        for drop_bytes in [false, true] {
            let mut missing = package
                .request_for_input_oracle(obligation.clone())
                .unwrap();
            missing.replay_target.occurrence_key = None;
            if drop_bytes {
                missing.byte_provision.clear();
            }
            let refusal = decode_replay_request(missing, package.inputs.replay_limits)
                .expect_err("missing occurrence must refuse before replay");
            assert!(matches!(
                &refusal,
                ReplayRequestRefusal::MissingOccurrenceKey
            ));
            assert_eq!(refusal.code(), fsl_foundation::Code::InvalidRuntimeInput);
            assert_eq!(refusal.cause(), Some("missing-member"));
            assert_eq!(refusal.pointer(), Some("/replay/occurrence_key"));
        }
    }

    /// Both integer-domain endpoints enter the function executor. Values immediately outside
    /// either endpoint retain the named argument and never call it.
    #[trace("TC-035", "FR-024-AC-3")]
    #[test]
    fn tc_035_function_domain_boundaries_stop_before_replay() {
        let package = package();
        let harness = crate::core::identity::HarnessSymbol::try_from("domain_check")
            .expect("valid harness symbol");
        let identity = package
            .harness_identity(None, harness, vec![binding("a"), binding("b")])
            .expect("the function binds both arguments");
        let playback = |a: i64, b: i64| {
            let entries = [a, b]
                .iter()
                .map(|value| {
                    let bytes = value
                        .to_le_bytes()
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("        // {value}\n        vec![{bytes}],\n")
                })
                .collect::<String>();
            format!(
                "/// Test generated for harness `domain_check`\n\
                 /// Check for `assertion`: \"domain check\"\n\
                 #[test]\n\
                 fn kani_concrete_playback_check_1() {{\n\
                 \x20   let concrete_vals: Vec<Vec<u8>> = vec![\n{entries}    ];\n\
                 \x20   kani::concrete_playback_run(concrete_vals, check);\n\
                 }}\n"
            )
        };
        for (argument, a, b, expected_domain_failure) in [
            ("a", 0, 9, false),
            ("a", 9, 9, false),
            ("a", -1, 9, true),
            ("a", 10, 9, true),
            ("b", 0, 0, false),
            ("b", 0, 9, false),
            ("b", 0, -1, true),
            ("b", 0, 10, true),
        ] {
            let mut calls = 0;
            let transcript = playback(a, b);
            let parsed = parse_assertion_playback(
                &transcript,
                "function-replay-test",
                "domain",
                transcript.len(),
                2,
            )
            .expect("complete playback parses");
            let result =
                replay_harness_counterexample_through(&identity, &parsed, &package, |wire| {
                    calls += 1;
                    replay_with_intake(
                        wire,
                        package.inputs.replay_limits,
                        &package.inputs.bounds,
                        &package.inputs.storage,
                        &mut test_output_owner(),
                    )
                });
            if expected_domain_failure {
                assert_eq!(calls, 0, "{argument}={a},{b} must stop before replay");
                assert!(matches!(
                    result.expect("domain failure is an evidence verdict"),
                    ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Domain {
                        argument: actual,
                    }) if actual == argument
                ));
            } else {
                assert_eq!(calls, 1, "{argument}={a},{b} must reach replay: {result:?}");
                assert!(result.is_ok(), "{argument}={a},{b}: {result:?}");
            }
        }
    }

    /// The request carries the FSL-issued identity unchanged when parameter bindings are
    /// provided in either order.
    #[trace("FR-016-AC-26", "FR-016-AC-28", "TC-026")]
    #[test]
    fn tc_026_the_identity_ignores_the_declared_order_of_the_site_parameters() {
        use crate::kani::identity::ObligationKind;

        let arguments = [binding("a"), binding("b")];
        let arguments_of = |package: &ReplayPackage| {
            contract_arguments(&package.site.site.parameters, &arguments).unwrap()
        };
        let identity = |package: &ReplayPackage, arguments: &[_]| {
            function_contract_identity(
                package.site.site.obligation_identity(),
                &package.site.site.declaration,
                ObligationKind::Postcondition,
                arguments,
            )
            .unwrap()
        };
        let original = package();
        let baseline = identity(&original, &arguments_of(&original));
        assert_eq!(&baseline, original.site.site.obligation_identity());

        let mut reordered = package();
        reordered.site.site.parameters.reverse();
        assert_ne!(
            reordered.site.site.parameters, original.site.site.parameters,
            "the site's declared order changed"
        );
        assert_eq!(baseline, identity(&reordered, &arguments_of(&reordered)));
        let mut harness_order = arguments_of(&original);
        harness_order.reverse();
        assert_eq!(baseline, identity(&original, &harness_order));

        let reordered_source = UNIT.replace(
            "(a: Int[0, 9], b: Int[0, 9])",
            "(b: Int[0, 9], a: Int[0, 9])",
        );
        assert_ne!(reordered_source, UNIT);
        let source_reordered = package_from_source(&reordered_source, "f");
        assert_ne!(
            source_reordered.site.site.parameters,
            original.site.site.parameters
        );
        assert_eq!(
            baseline,
            source_reordered
                .obligation_identity_for(ObligationKind::Postcondition, &arguments)
                .expect("the reordered source still binds both arguments")
        );
    }

    /// FSL's selected function node, rather than parameter text or source position, supplies
    /// the identity. A second function with the same parameters has another producer identity;
    /// adding a blank line and an unrelated declaration leaves the selected one unchanged.
    #[trace("FR-016-AC-27", "FR-016-AC-28", "FR-024-AC-79", "TC-026")]
    #[test]
    fn tc_026_producer_identity_tracks_the_selected_function_node() {
        let source = format!(
            "{UNIT}function g using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure {{ a <= b }}\n"
        );
        let first = package_from_source(&source, "f");
        let second = package_from_source(&source, "g");
        assert_ne!(first.site.site.function, second.site.site.function);
        assert_ne!(
            first.site.site.obligation_identity(),
            second.site.site.obligation_identity()
        );

        let edited = source.replace("function f", "// identity-neutral comment\n\nfunction f");
        let edited = format!(
            "{edited}function unrelated using v(x: Int[0, 9]): Boolean pure {{ x <= 9 }}\n"
        );
        let selected_after_edit = package_from_source(&edited, "f");
        assert_eq!(
            first.site.site.obligation_identity(),
            selected_after_edit.site.site.obligation_identity(),
            "source position and an unrelated declaration do not rekey the selected function"
        );

        let harness = first
            .harness_identity(
                None,
                crate::core::identity::HarnessSymbol::try_from("h")
                    .expect("fixture harness name is valid"),
                vec![binding("a"), binding("b")],
            )
            .expect("the fixture harness binds the selected function");
        let mut alternate_inputs = inputs_named("fixture", &source);
        alternate_inputs.invocation.identity.push_str("-other");
        let alternate = ReplayPackage::new(alternate_inputs, "f")
            .expect("the same source and function compile with a separately selected invocation");
        assert!(
            !harness.matches_package(&alternate),
            "a harness identity cannot be reused with another invocation selection"
        );
    }

    /// A reproduced settlement in any category other than `violation` is not a reproduced
    /// failure, and an inconclusive settlement never is, whatever its category.
    #[trace("FR-016-AC-13", "TC-026")]
    #[test]
    fn only_a_reproduced_violation_reproduces() {
        use WitnessSettlement::{Inconclusive, ReproducedWithEvaluatedWitness as Reproduced};
        let category: filament_semantic_value::catalog::Category = Category::Violation;
        assert!(matches!(
            verdict_of(Reproduced, category, None),
            ReplayVerdict::Reproduced
        ));
        for (settlement, category) in [
            (Reproduced, Category::Success),
            (Inconclusive, Category::Violation),
            (Inconclusive, Category::Success),
        ] {
            assert!(
                matches!(
                    verdict_of(settlement, category, None),
                    ReplayVerdict::EvidenceFailure(EvidenceFailureCause::Verdict {
                        settlement: actual_settlement,
                        category: actual_category,
                        disagreement: None,
                    }) if actual_settlement == settlement && actual_category == category
                ),
                "{settlement:?} {category:?}"
            );
        }
    }
}
