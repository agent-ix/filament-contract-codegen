//! Exact composite/structural equality oracle generation from one admitted
//! ContractPackage V1 (FR-018, FR-039).
//!
//! This is the composite/structural sibling of [`crate::oracle::scalar`]
//! (FR-014): a requested item names one checked `binary` expression node and a
//! typed equality descriptor — an operator and two operands, each either
//! `EqualityOperand::typed(source)` or `EqualityOperand::converted(source,
//! target)` — where `source`/`target` are named as V2 type node ids, not as
//! runtime `ValueType` values, because a runtime `ValueType` carries no V2
//! node id once built and this generator's ordering needs one
//! (see the module's `DescriptorKey`).
//!
//! The runtime carries no structural equality on `Value`; the FR-149 relation
//! reached through `TypeEnvironment::check_equality` and
//! `CheckedEquality::evaluate` is the only equality. This generator therefore
//! never compares two values itself: it reconstructs the record/tuple/union
//! declaration closure reachable from each operand's type, admits it through
//! `TypeEnvironment::new` (refusing per [`CompositeEqualityRefusal::Declaration`] on failure),
//! checks the descriptor through `TypeEnvironment::check_equality` (refusing
//! per [`IllTypedCauseKind`] on failure), and emits two functions per
//! surviving item: an environment constructor
//! (`Result<TypeEnvironment, EnvironmentError>`) and an oracle function
//! (`(&TypeEnvironment, &Value, &Value, &Bounds, &StorageBudget) -> Outcome<bool>`). The
//! oracle calls `TypeEnvironment::check_type` on each operand's comparison
//! type before `check_equality`, so a caller-supplied environment that does
//! not admit the descriptor's types is refused with
//! `Outcome::Refused(Refusal::CheckedInvariant)` rather than completing.
//!
//! V2 does not define a normative body for `composite_type` or
//! `collection_bounds` nodes. This generator reads exactly one encoding,
//! defined by this generator rather than by V2, and refuses anything else:
//!
//! | Form | Members |
//! |------|---------|
//! | `record` | one `binding` per field in declaration order: its `name` is the field name; a direct reference is required, while an `aggregate` with one `binding(optional, reference Option)` is optional |
//! | `tuple` | one `reference` per position, in declaration order |
//! | `union` | owner-authenticated member `binding`s, each grouping its payload type references in declaration order |
//! | `option` | one `reference` to the payload type node |
//! | `sequence` | one element `reference`, with cardinality from a separate `collection_bounds` node |
//! | `set`, `bag`, `ordered_set` | an element `reference`, then a bounds `reference` |
//! | `collection_bounds` | named `min` and `max` bindings of canonical decimal `integer` literals |
//!
//! Neither this generator nor the source it emits panics (FR-018-AC-17,
//! FR-018-AC-19). Every runtime constructor the emitted source calls to
//! rebuild a bound (`IntegerInterval::new`, `RationalDomain::new`,
//! `DecimalType::new`, `TextType::new`, `CardinalityBound::new`, and the integer
//! parse) is called only inside a `rebuild_*` helper returning
//! `Result<_, ReconstructionError>`. The per-item `ValueType` functions
//! propagate that `Result`; the environment constructor turns a failure into
//! `EnvironmentError::Reconstruction`, and the oracle function into
//! `Outcome::Refused(Refusal::CheckedInvariant)`. A runtime that tightens a
//! constructor therefore refuses; it never panics a generated oracle and never
//! widens a type. `TypeEnvironment::new`'s own refusal is the constructor's
//! `EnvironmentError::Declaration`, which preserves the complete typed FSV
//! `EnvironmentFailure`, including bounded admission stops without inventing a declaration cause.
//! Comparison types are checked during preparation. Native type-walk errors remain the owner's
//! `TypeCheckError`; a semantic `IllTyped` is retained privately and returned by the oracle as
//! the existing `GeneratedTypeCheckRejected` invariant before any equality charge.
//!
//! Model graph, identity and reachability oracles
//! (agent-ix/filament-spec-language#120), function application oracles
//! (agent-ix/filament-contract-runtime#34), and temporal/protocol oracles
//! (agent-ix/filament-spec-language#121) are out of scope; items reaching them
//! are refused with a distinct typed blocker. `Reference<T>` operands are
//! refused for the same reason: CheckedPackage V2 carries no form that yields
//! one. Quantity (`unit`/`dimension` scalar leaves) is also refused as
//! unsupported by this generator: FR-018's Inputs section closes the
//! declaration-closure vocabulary at `composite_type`, `scalar_type` and
//! `bounded_domain` nodes, and reconstructing a concrete `QuantityUnit`
//! requires walking a unit graph this generator does not read.

use crate::core::artifact::{
    Artifact, MAX_ARTIFACTS, MAX_ARTIFACT_BYTES, MAX_BUNDLE_BYTES, MAX_GENERATED_SOURCE_BYTES,
};
use crate::core::composite_authority::{
    CompositeOriginRefusal, CompositeReplayAuthority, CompositeReplayEntry, CompositeReplayOrigin,
};
use crate::core::contract_package::{
    ContractRequestPosition, PackageItem, PackageItems, PackageRequestError,
};
#[cfg(test)]
#[cfg(test)]
use crate::core::ir::checked_term::reader_context;
use crate::core::ir::checked_term::{
    aggregate_members, bound_members, literal_count, KeySpelled, Spelled,
};
use crate::core::ir::node_key::render_checked_node_id;
use crate::core::ir::scalar_bounds::{
    read_decimal_range, read_integer_range, read_rational_range, read_text_bounds,
    COLLECTION_BOUNDS_MEMBERS,
};
use crate::core::naming::unique_names;
use crate::core::profile::equality_oracle_crate_manifest;
use crate::oracle::checked_graph::{CheckedGraph as Graph, GraphBody};
use crate::oracle::claim::{ClaimDisposition, ClaimMap, OracleGenerationError, UpstreamBlocker};
use crate::oracle::direct_unsupported_form;
use ix_trace_rs::implements;

#[cfg(test)]
use filament_contract_model::ProtocolCorrelationProvenance;
use filament_contract_model::{
    ApplicationOperator, CheckedNodeId, CheckedNodeTag, CheckedPackageV2, CheckedSemanticNodeV2,
    CheckedSourceMapEntry, CheckedTerm, ContractFeatureRecordV1, ContractPackageV1,
    ContractSourceV1,
};
use filament_exact::{
    self as exact, CardinalityBound, CollectionKind, CollectionType, DecimalType, IllTypedCause,
    IntegerInterval, NodeKey, Presence, RoundingMode, TextProfile, ValueType,
};
use filament_semantic_value::declaration::{
    self as sv, CompositeDeclaration, CompositeShape, EqualityOperand, EqualitySchedule,
    FieldDeclaration, TypeEnvironment,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub mod admitted;
pub mod closure;
use closure::{RecordedDeclaration, RecordedOperandTypes};
mod resolution;
#[cfg(test)]
mod union_tests;
mod units;

/// Maximum type-graph entries searched for one equality item.
pub const COMPOSITE_EQUALITY_MAX_TYPE_NODES: u64 = 65_536;

/// Caller limits for one composite equality generation request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompositeEqualityLimits {
    /// Maximum type-graph entries searched for each requested item.
    pub max_type_nodes: u64,
    /// Maximum bytes of generated Rust source across the request.
    pub source_bytes: usize,
}

impl Default for CompositeEqualityLimits {
    fn default() -> Self {
        Self {
            max_type_nodes: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
            source_bytes: MAX_GENERATED_SOURCE_BYTES,
        }
    }
}

/// Name of the generated crate.
pub const COMPOSITE_EQUALITY_CRATE_NAME: &str = "filament-composite-equality-oracles";

/// The grammar's equality operators, mirroring
/// `filament_contract_runtime::exact::EqualityOperator`. Declaration order is
/// its rank: `Equal` before `NotEqual`, per the descriptor key.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EqualityOperatorKind {
    /// `=`.
    Equal,
    /// `!=`.
    NotEqual,
}

impl EqualityOperatorKind {
    fn to_runtime(self) -> sv::EqualityOperator {
        match self {
            Self::Equal => sv::EqualityOperator::Equal,
            Self::NotEqual => sv::EqualityOperator::NotEqual,
        }
    }

    fn identity(self) -> &'static str {
        match self {
            Self::Equal => "equality.equal",
            Self::NotEqual => "equality.not_equal",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Equal => "sv::EqualityOperator::Equal",
            Self::NotEqual => "sv::EqualityOperator::NotEqual",
        }
    }
}

/// One operand's static type, named as V2 node ids: a source type and,
/// for `convert<T>(e)`, a conversion target.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EqualityOperandDescriptor {
    /// V2 node id of the operand's static (source) type.
    pub source_type: CheckedNodeId,
    /// V2 node id of the `convert<T>` target type, when the operand is
    /// converted.
    pub conversion_target: Option<CheckedNodeId>,
}

impl EqualityOperandDescriptor {
    /// An operand of static type `source_type`.
    pub fn typed(source_type: CheckedNodeId) -> Self {
        Self {
            source_type,
            conversion_target: None,
        }
    }

    /// An operand `convert<target_type>(e)` for `e` of static type
    /// `source_type`.
    pub fn converted(source_type: CheckedNodeId, target_type: CheckedNodeId) -> Self {
        Self {
            source_type,
            conversion_target: Some(target_type),
        }
    }
}

/// One requested oracle: a checked `binary` expression node and its typed
/// equality descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompositeEqualityItem {
    /// Checked expression node to generate.
    pub node_id: CheckedNodeId,
    /// `=` or `!=`.
    pub operator: EqualityOperatorKind,
    /// Left operand descriptor.
    pub left: EqualityOperandDescriptor,
    /// Right operand descriptor.
    pub right: EqualityOperandDescriptor,
}

/// Where a claim's operation identity comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompositeOperationProvenance {
    /// The request descriptor declared it and the IR cannot confirm it.
    CallerDeclared {
        /// The missing upstream transport.
        blocked_on: UpstreamBlocker,
    },
}

/// The operation a claim-map entry is about.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CompositeOperationClaim {
    /// Stable identity of the declared operation.
    pub identity: String,
    /// Where the identity comes from.
    pub provenance: CompositeOperationProvenance,
}

/// A serializable mirror of `filament_exact::IllTypedCause`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IllTypedCauseKind {
    /// `IllTypedCause::DistinctTextProfiles`.
    DistinctTextProfiles,
    /// `IllTypedCause::DistinctEnumDeclarations`.
    DistinctEnumDeclarations,
    /// `IllTypedCause::UnorderedEnumOrdering`.
    UnorderedEnumOrdering,
    /// `IllTypedCause::IncompatibleDimensions`.
    IncompatibleDimensions,
    /// `IllTypedCause::AffineUnitArithmetic`.
    AffineUnitArithmetic,
    /// `IllTypedCause::DistinctUnits`.
    DistinctUnits,
    /// `IllTypedCause::MalformedDecimalType`.
    MalformedDecimalType,
    /// `IllTypedCause::MalformedBoundedQuantityType`.
    MalformedBoundedQuantityType,
    /// `IllTypedCause::DistinctIeeeWidths`.
    DistinctIeeeWidths,
    /// `IllTypedCause::IeeeWithExactOperand`.
    IeeeWithExactOperand,
    /// `IllTypedCause::IeeeToNonRationalExact`.
    IeeeToNonRationalExact,
    /// `IllTypedCause::TypeMismatch`.
    TypeMismatch,
    /// `IllTypedCause::OperatorIneligible`.
    OperatorIneligible,
    /// `IllTypedCause::AmbiguousLiteral`.
    AmbiguousLiteral,
}

impl TryFrom<IllTypedCause> for IllTypedCauseKind {
    type Error = OracleGenerationError;

    fn try_from(cause: IllTypedCause) -> Result<Self, Self::Error> {
        Ok(match cause {
            IllTypedCause::DistinctTextProfiles => Self::DistinctTextProfiles,
            IllTypedCause::DistinctEnumDeclarations => Self::DistinctEnumDeclarations,
            IllTypedCause::UnorderedEnumOrdering => Self::UnorderedEnumOrdering,
            IllTypedCause::IncompatibleDimensions => Self::IncompatibleDimensions,
            IllTypedCause::AffineUnitArithmetic => Self::AffineUnitArithmetic,
            IllTypedCause::DistinctUnits => Self::DistinctUnits,
            IllTypedCause::MalformedDecimalType => Self::MalformedDecimalType,
            IllTypedCause::MalformedBoundedQuantityType => Self::MalformedBoundedQuantityType,
            IllTypedCause::DistinctIeeeWidths => Self::DistinctIeeeWidths,
            IllTypedCause::IeeeWithExactOperand => Self::IeeeWithExactOperand,
            IllTypedCause::IeeeToNonRationalExact => Self::IeeeToNonRationalExact,
            IllTypedCause::TypeMismatch => Self::TypeMismatch,
            IllTypedCause::OperatorIneligible => Self::OperatorIneligible,
            IllTypedCause::AmbiguousLiteral => Self::AmbiguousLiteral,
        })
    }
}

/// A serializable mirror of `filament_contract_runtime::exact::RecursionEdges`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecursionEdgesKind {
    /// `RecursionEdges::Unnamed`.
    Unnamed,
    /// `RecursionEdges::NonEscaping`.
    NonEscaping,
}

impl TryFrom<sv::RecursionEdges> for RecursionEdgesKind {
    type Error = OracleGenerationError;

    fn try_from(edges: sv::RecursionEdges) -> Result<Self, Self::Error> {
        match edges {
            sv::RecursionEdges::Unnamed => Ok(Self::Unnamed),
            sv::RecursionEdges::NonEscaping => Ok(Self::NonEscaping),
        }
    }
}

/// A serializable mirror of `filament_semantic_value::declaration::DeclarationCause`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeclarationRefusalCause {
    /// `DeclarationCause::DuplicateKey`.
    DuplicateKey,
    /// `DeclarationCause::DuplicateMember`.
    DuplicateMember {
        /// The repeated field or attribute name.
        name: String,
    },
    /// `DeclarationCause::UnknownDeclaration`.
    UnknownDeclaration {
        /// The unresolved structural declaration key.
        key: String,
    },
    /// `DeclarationCause::Type`.
    Type {
        /// The ill-typed member's cause.
        cause: IllTypedCauseKind,
    },
    /// `DeclarationCause::Recursion`.
    Recursion {
        /// The offending subgraph.
        edges: RecursionEdgesKind,
        /// The declaration names along the cycle.
        cycle: Vec<String>,
    },
}

impl TryFrom<sv::DeclarationCause> for DeclarationRefusalCause {
    type Error = OracleGenerationError;

    fn try_from(cause: sv::DeclarationCause) -> Result<Self, Self::Error> {
        Ok(match cause {
            sv::DeclarationCause::DuplicateKey => Self::DuplicateKey,
            sv::DeclarationCause::DuplicateMember(name) => Self::DuplicateMember { name },
            sv::DeclarationCause::UnknownDeclaration(key) => Self::UnknownDeclaration {
                key: KeySpelled(&key).to_string(),
            },
            sv::DeclarationCause::Type(cause) => Self::Type {
                cause: cause.try_into()?,
            },
            sv::DeclarationCause::Recursion { edges, cycle } => Self::Recursion {
                edges: edges.try_into()?,
                cycle,
            },
            _ => return Err(OracleGenerationError::unknown_variant("DeclarationCause")),
        })
    }
}

/// Why one requested item generated no code.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum CompositeEqualityRefusal {
    /// Reached nominal identity requires a genuine admitted owner capability.
    MissingAdmittedContext {
        /// First nominal declaration reached by the charged traversal.
        type_node_id: CheckedNodeId,
    },
    /// The retained wire identity is not a well-formed structural node id.
    MalformedAdmittedWire {
        /// The identity rejected by the owner lookup.
        declaration: CheckedNodeId,
    },
    /// The owner cannot resolve a declaration or case in the selected context.
    UnknownEnum {
        /// The exact wire declaration identity requested.
        declaration: String,
        /// The requested case, if any.
        case: Option<String>,
    },
    /// The requested declaration belongs to an imported package.
    ForeignEnum {
        /// The exact wire declaration identity requested.
        declaration: String,
        /// The owning package name.
        package_name: String,
    },
    /// Admitted enum metadata disagrees with the retained IR declaration.
    EnumContextMismatch {
        /// The enum declaration whose name, ordering or cases disagree.
        declaration: CheckedNodeId,
    },
    /// The owner cannot resolve the requested nominal composite declaration.
    UnknownComposite {
        /// Exact wire declaration identity requested.
        declaration: String,
    },
    /// The requested nominal composite belongs to an imported package.
    ForeignComposite {
        /// Exact wire declaration identity requested.
        declaration: String,
        /// Owning package name.
        package_name: String,
    },
    /// The owner admitted this node as a different declaration kind.
    WrongAdmittedKind {
        /// Exact wire declaration identity requested.
        declaration: String,
    },
    /// Admitted composite form or qualified name disagrees with the retained IR.
    CompositeContextMismatch {
        /// The declaration whose owner metadata disagrees.
        declaration: CheckedNodeId,
    },
    /// Exact refusal and available source occurrences from admitted FR-330 accounting.
    PackageAccounting {
        /// Reader-provided accounting disposition.
        record: Box<ContractFeatureRecordV1>,
        /// Reader-provided source occurrences for this request position.
        occurrences: Vec<CheckedSourceMapEntry>,
    },
    /// Selected external targets require an external resolver; their identities are preserved.
    SelectedDependencyUnsupported {
        /// Ordered `(package_name, target_node_id)` pairs from the admitted closure.
        references: Vec<(Box<str>, CheckedNodeId)>,
    },
    /// The item's node id and descriptor were requested more than once;
    /// every copy is refused.
    DuplicateRequest,
    /// The expression node is not in the admitted graph.
    InvalidInput,
    /// The node is not an expression.
    NotExpression {
        /// Its family.
        node_tag: &'static str,
    },
    /// The expression form is not `binary`.
    FormMismatch {
        /// Form found.
        found: String,
    },
    /// The body is not a two-argument `binary` application.
    BodyMismatch,
    /// A reachable body refused re-validation.
    InvalidBody {
        /// The refusing node.
        body_node_id: CheckedNodeId,
    },
    /// A reachable body stopped at a validation limit.
    BodyIncomplete {
        /// The stopped node.
        body_node_id: CheckedNodeId,
    },
    /// The package's byte ceiling failed the lowering (Contract IR FR-038-AC-95).
    LoweringByteLimitExceeded {
        /// The ceiling the package was read under.
        limit: u64,
        /// The canonical byte count the encoder needed.
        consumed: u64,
    },
    /// A lowering record names a limit kind the generator does not recognize.
    LoweringLimitUnrecognised {
        /// The snake_case name of the `CheckedPackageLimit` variant.
        limit_kind: &'static str,
        /// The record's ceiling.
        limit: u64,
        /// The record's counter.
        consumed: u64,
    },
    /// A named type node id is not in the admitted graph.
    UnknownTypeNode {
        /// The unresolved node id.
        type_node_id: CheckedNodeId,
    },
    /// An unclosed type node repeats on the active resolution path.
    TypeResolutionCycle {
        /// The repeated type node.
        repeated_type_node_id: CheckedNodeId,
    },
    /// Resolving one item's type graph exceeded its search bound.
    TypeSearchLimitExceeded {
        /// The ceiling.
        limit: u64,
        /// Type-graph entries visited at refusal.
        consumed: u64,
    },
    /// A reachable node's family has no finite exact encoding this
    /// generator reads.
    Unsupported {
        /// First unsupported reachable node.
        unsupported_node_id: CheckedNodeId,
        /// Its family or form.
        node_tag: &'static str,
    },
    /// A reachable node's family awaits upstream semantics.
    BlockedOnUpstream {
        /// First blocked reachable node.
        unsupported_node_id: CheckedNodeId,
        /// Its family or form.
        node_tag: &'static str,
        /// The upstream issue.
        issue: UpstreamBlocker,
    },
    /// A reachable type has no reachable bound of the form it needs.
    MissingBound {
        /// The unbounded type.
        bounded_type: CheckedNodeId,
        /// The form needed.
        expected_form: &'static str,
    },
    /// More than one reachable bound of that form bounds the type.
    AmbiguousBound {
        /// The type.
        bounded_type: CheckedNodeId,
        /// The repeated form.
        expected_form: &'static str,
    },
    /// The bound's body is not the encoding this generator reads.
    UnreadableBound {
        /// The bound node.
        bound: CheckedNodeId,
    },
    /// The composite's body is not the encoding this generator reads.
    MalformedComposite {
        /// The composite node.
        composite: CheckedNodeId,
    },
    /// `TypeEnvironment::new` refused the reconstructed declaration closure.
    Declaration {
        /// The declaration name where the refusal originates.
        declaration: String,
        /// The typed cause.
        cause: DeclarationRefusalCause,
    },
    /// `TypeEnvironment::check_equality` refused the descriptor.
    IllTyped {
        /// The typed cause.
        cause: IllTypedCauseKind,
    },
    /// A body operand's declared type disagrees with the descriptor's for
    /// that position.
    OperandTypeMismatch {
        /// Zero-based operand position (0 = left, 1 = right).
        position: usize,
        /// Type node id the descriptor declares for that operand.
        expected: CheckedNodeId,
        /// Type node id the body operand actually names, when it names one
        /// at all.
        found: Option<CheckedNodeId>,
    },
}

fn map_refusal_nodes(
    refusal: &mut CompositeEqualityRefusal,
    source: &BTreeMap<CheckedNodeId, CheckedNodeId>,
) {
    let remap = |id: &mut CheckedNodeId| {
        if let Some(original) = source.get(id) {
            *id = original.clone();
        }
    };
    use CompositeEqualityRefusal::*;
    match refusal {
        MissingAdmittedContext { type_node_id } => remap(type_node_id),
        MalformedAdmittedWire { declaration }
        | EnumContextMismatch { declaration }
        | CompositeContextMismatch { declaration } => remap(declaration),
        InvalidBody { body_node_id } | BodyIncomplete { body_node_id } => remap(body_node_id),
        TypeResolutionCycle {
            repeated_type_node_id,
        } => remap(repeated_type_node_id),
        Unsupported {
            unsupported_node_id,
            ..
        }
        | BlockedOnUpstream {
            unsupported_node_id,
            ..
        } => remap(unsupported_node_id),
        MissingBound { bounded_type, .. } | AmbiguousBound { bounded_type, .. } => {
            remap(bounded_type)
        }
        UnreadableBound { bound } => remap(bound),
        MalformedComposite { composite } => remap(composite),
        OperandTypeMismatch {
            expected, found, ..
        } => {
            remap(expected);
            if let Some(found) = found {
                remap(found);
            }
        }
        UnknownTypeNode { .. }
        | UnknownEnum { .. }
        | ForeignEnum { .. }
        | UnknownComposite { .. }
        | ForeignComposite { .. }
        | WrongAdmittedKind { .. }
        | PackageAccounting { .. }
        | SelectedDependencyUnsupported { .. }
        | DuplicateRequest
        | InvalidInput
        | NotExpression { .. }
        | FormMismatch { .. }
        | BodyMismatch
        | LoweringByteLimitExceeded { .. }
        | LoweringLimitUnrecognised { .. }
        | TypeSearchLimitExceeded { .. }
        | Declaration { .. }
        | IllTyped { .. } => {}
    }
}

/// Traceability for one generated oracle.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GeneratedCompositeEqualityClaim {
    /// Generated environment constructor name.
    pub environment_symbol: String,
    /// Generated oracle function name.
    pub oracle_symbol: String,
    /// Exact source package name and admitted lock for this claim.
    pub contract_package_identity: ContractSourceV1,
    /// Exact requested node key.
    pub node_id: CheckedNodeId,
    /// Semantic type key of the expression node.
    pub semantic_type: CheckedNodeId,
    /// Exact source correspondence.
    pub source_map: Vec<CheckedSourceMapEntry>,
    /// Reachable claim keys.
    pub claims: Vec<CheckedNodeId>,
    /// Reachable bounded-domain keys.
    pub bounds: Vec<CheckedNodeId>,
    /// Every reached key except the root.
    pub dependencies: Vec<CheckedNodeId>,
    /// The descriptor the request supplied: operator and both operands'
    /// source and conversion-target node ids, read from the request, never
    /// from the generated source.
    pub descriptor: RecordedDescriptor,
    /// Every V2 node id whose declaration entered the reconstructed closure,
    /// ascending by structural identity.
    pub declaration_keys: Vec<CheckedNodeId>,
    /// The original owner-issued kernel declaration keys, in the corresponding
    /// `declaration_keys` order; these are distinct from the V2 composite node ids.
    pub declaration_runtime_keys: Vec<String>,
    /// The declaration closure of the item, ascending by V2 node id, read from the
    /// reconstruction the environment constructor is emitted from.
    pub declaration_closure: Vec<RecordedDeclaration>,
    /// The comparison types of both operands: an `Option` operand is recorded here,
    /// since the runtime declares no composite for it.
    pub operand_types: RecordedOperandTypes,
    /// The schedule `CheckedEquality::schedule()` selected.
    pub schedule: RecordedSchedule,
}

/// A serializable mirror of `EqualitySchedule`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedSchedule {
    /// `EqualitySchedule::Float`.
    Float,
    /// `EqualitySchedule::Text`.
    Text,
    /// `EqualitySchedule::Enum`.
    Enum,
    /// `EqualitySchedule::Quantity`.
    Quantity,
    /// `EqualitySchedule::Plan`.
    Plan,
}

impl TryFrom<EqualitySchedule> for RecordedSchedule {
    type Error = OracleGenerationError;

    fn try_from(schedule: EqualitySchedule) -> Result<Self, Self::Error> {
        match schedule {
            EqualitySchedule::Float => Ok(Self::Float),
            EqualitySchedule::Text => Ok(Self::Text),
            EqualitySchedule::Enum => Ok(Self::Enum),
            EqualitySchedule::Quantity => Ok(Self::Quantity),
            EqualitySchedule::Plan => Ok(Self::Plan),
        }
    }
}

/// The claim-map's own copy of the request descriptor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordedDescriptor {
    /// `=` or `!=`.
    pub operator: EqualityOperatorKind,
    /// Left operand's source type node id.
    pub left_source_type: CheckedNodeId,
    /// Left operand's conversion target node id, when converted.
    pub left_conversion_target: Option<CheckedNodeId>,
    /// Right operand's source type node id.
    pub right_source_type: CheckedNodeId,
    /// Right operand's conversion target node id, when converted.
    pub right_conversion_target: Option<CheckedNodeId>,
}

/// One claim-map entry per distinct requested `(node id, descriptor)`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CompositeEqualityClaim {
    /// Requested expression node.
    pub node_id: CheckedNodeId,
    /// The declared operation and its provenance.
    pub operation: CompositeOperationClaim,
    /// Outcome.
    pub result: ClaimDisposition<GeneratedCompositeEqualityClaim, CompositeEqualityRefusal>,
}

/// Generation output: the crate files and the claim map they are described
/// by.
#[derive(Clone, Debug)]
pub struct CompositeEqualityOracles {
    /// `Cargo.toml`, generated Rust, the original checked-package bytes when supplied,
    /// and `claim-map.json`, in that order.
    pub artifacts: Vec<Artifact>,
    /// Typed claim map, identical to `claim-map.json`. Items are ordered by
    /// the descriptor key. `blocked` lists the upstream gaps every entry is
    /// subject to. A `Generated` disposition means one environment
    /// constructor and one oracle function were emitted. The blockers this
    /// generator records are `FilamentSpecLanguage120`, `FilamentSpecLanguage121`,
    /// `FilamentContractRuntime34` and `OperationIdentityNotConsumed`.
    pub claim_map: ClaimMap<CompositeEqualityClaim>,
    replay_origin: Option<std::sync::Arc<CompositeReplayOrigin>>,
    replay_claim_map: Option<std::sync::Arc<ClaimMap<CompositeEqualityClaim>>>,
}

// Whole-call retained authority does not change the public generation result's equality.
impl PartialEq for CompositeEqualityOracles {
    fn eq(&self, other: &Self) -> bool {
        self.artifacts == other.artifacts && self.claim_map == other.claim_map
    }
}
impl Eq for CompositeEqualityOracles {}

impl crate::core::composite_authority::sealed::Sealed for CompositeEqualityOracles {}
impl CompositeReplayAuthority for CompositeEqualityOracles {
    fn replay_origin(
        &self,
    ) -> Result<&std::sync::Arc<CompositeReplayOrigin>, CompositeOriginRefusal> {
        let origin = self
            .replay_origin
            .as_ref()
            .ok_or(CompositeOriginRefusal::Unavailable)?;
        if self.artifacts != *origin.artifacts
            || self.replay_claim_map.as_deref() != Some(&self.claim_map)
        {
            return Err(CompositeOriginRefusal::Changed);
        }
        Ok(origin)
    }
}

/// The canonical bytes of the original checked package, as the admitted context must carry them.
#[implements("FR-018-AC-33")]
pub fn encode_original_package(
    original: &CheckedPackageV2,
) -> Result<String, OracleGenerationError> {
    let bytes = crate::core::ir::original_encoding::encode_original_package_bytes(original)
        .map_err(|_| OracleGenerationError::CheckedPackageEncoding)?;
    String::from_utf8(bytes).map_err(|_| OracleGenerationError::CheckedPackageEncoding)
}

/// Generate composite equality oracles for `items` from one admitted FR-330 package.
/// `original` is the reader-admitted source package retained before lowering. When an owner
/// context is supplied, its complete checked bytes must equal that original package before
/// any requested item is classified.
///
/// Each `positions` entry names the matching item in `requested`; accounting
/// and source occurrences are read at that exact index. A mismatch refuses
/// the whole call before publication.
///
/// Fails as a whole for generated-source or publication bounds, claim-map
/// serialization, or an unknown Contract Runtime
/// `#[non_exhaustive]` variant. Item-specific problems are refusals in the
/// claim map.
#[implements("FR-039-AC-13")]
pub fn generate_composite_equality_oracles(
    package: &ContractPackageV1,
    original: Option<&CheckedPackageV2>,
    admitted: Option<&fsl_replay_spine::admitted::AdmittedContext>,
    requested: &[ContractRequestPosition],
    positions: &[usize],
    items: &[CompositeEqualityItem],
    limits: CompositeEqualityLimits,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<CompositeEqualityOracles, OracleGenerationError> {
    if limits.max_type_nodes == u64::MAX {
        return Err(OracleGenerationError::InvalidTypeSearchBound);
    }
    let expected_package = &package.wire().package.source.name;
    let original_bytes = match original {
        Some(original) => {
            if expected_package.as_ref() != original.name()
                || package.wire().package.source.lock != *original.lock()
            {
                return Err(OracleGenerationError::ContractSourceMismatch);
            }
            Some(encode_original_package(original)?)
        }
        None => None,
    };
    if let Some(admitted) = admitted {
        let actual_package = admitted.package_name().to_string();
        if expected_package.as_ref() != actual_package {
            return Err(OracleGenerationError::ContextPackageMismatch {
                expected: expected_package.clone(),
                actual: actual_package,
            });
        }
        let bytes = original_bytes
            .as_ref()
            .ok_or(OracleGenerationError::MissingOriginalCheckedPackage)?;
        if admitted.package_bytes() != bytes.as_bytes() {
            return Err(OracleGenerationError::ContextPackageContentMismatch);
        }
    }
    let source = original.ok_or(OracleGenerationError::MissingOriginalCheckedPackage)?;
    let accounting = PackageItems::new(source, package, requested, bounds, storage)
        .map_err(OracleGenerationError::PackageRequest)?;
    if positions.len() != items.len() {
        return Err(OracleGenerationError::PackageRequest(
            PackageRequestError::ItemPositions {
                items: items.len(),
                positions: positions.len(),
            },
        ));
    }
    let graph = Graph::new(package, bounds, storage).map_err(|error| match error {
        crate::oracle::checked_graph::CheckedGraphError::Stopped(stop) => {
            OracleGenerationError::Stopped(stop)
        }
        crate::oracle::checked_graph::CheckedGraphError::Refused => {
            OracleGenerationError::InvalidPlanState
        }
    })?;
    let source_frame = fsl_package::wire_id::WireGraph::new(
        source
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
        bounds,
        storage,
    )
    .map_err(|error| match error {
        fsl_package::wire_id::WireIdError::Stopped(stop) => {
            OracleGenerationError::PackageRequest(PackageRequestError::Stopped(stop))
        }
        _ => OracleGenerationError::InvalidPlanState,
    })?;
    let source_keys = source_frame
        .keys()
        .iter()
        .cloned()
        .zip(
            source
                .resolved_graph()
                .nodes
                .iter()
                .map(|node| &node.node_id),
        )
        .collect::<BTreeMap<_, _>>();
    let source_by_output = graph
        .node_keys()
        .iter()
        .filter_map(|(id, key)| {
            source_keys
                .get(key)
                .map(|source| (id.clone(), (*source).clone()))
        })
        .collect::<BTreeMap<_, _>>();
    let output_by_source = source_by_output
        .iter()
        .map(|(output, source)| (source, output))
        .collect::<BTreeMap<_, _>>();
    let source_id = |id: &CheckedNodeId| {
        source_by_output
            .get(id)
            .cloned()
            .ok_or(OracleGenerationError::InvalidPlanState)
    };

    let structural_source_id = |id: &CheckedNodeId| {
        let key =
            fsl_package::wire_id::structural_key(id, bounds, storage).map_err(
                |error| match error {
                    fsl_package::wire_id::WireIdError::Stopped(stop) => {
                        OracleGenerationError::Stopped(stop)
                    }
                    _ => OracleGenerationError::InvalidPlanState,
                },
            )?;
        source_keys
            .get(&key)
            .map(|id| (*id).clone())
            .ok_or(OracleGenerationError::InvalidPlanState)
    };

    let mut bounds_by_type: BTreeMap<
        &CheckedNodeId,
        Vec<&CheckedSemanticNodeV2<filament_contract_model::CheckedJson>>,
    > = BTreeMap::new();
    for node in package.wire().semantic_graph.nodes.iter() {
        if CheckedNodeTag::from_wire(&node.node_tag) == Some(CheckedNodeTag::BoundedDomain) {
            bounds_by_type
                .entry(&node.semantic_type)
                .or_default()
                .push(node);
        }
    }

    // Requests are deduplicated and ordered by the descriptor key so that
    // equal requests in any order produce identical bytes (FR-018-AC-10).
    // One `(node id, descriptor)` pair requested more than once refuses
    // every copy (FR-018-AC-11); one node id under two descriptors is two
    // distinct items.
    let mut counts: BTreeMap<DescriptorKey, u32> = BTreeMap::new();
    let mut by_key: BTreeMap<DescriptorKey, (usize, &CompositeEqualityItem)> = BTreeMap::new();
    for (item, &request_index) in items.iter().zip(positions) {
        let accounted = accounting
            .bound_driver_node(request_index)
            .map_err(OracleGenerationError::PackageRequest)?;
        if accounted != &item.node_id {
            return Err(OracleGenerationError::PackageRequest(
                PackageRequestError::Identity {
                    request_index,
                    requested: item.node_id.clone(),
                    accounted: accounted.clone(),
                },
            ));
        }
        let key = DescriptorKey::of(item);
        *counts.entry(key.clone()).or_insert(0) += 1;
        by_key.entry(key).or_insert((request_index, item));
    }

    let mut rendered_source = SourceBuilder::new(limits.source_bytes)?;
    rendered_source.expected_package = Some(expected_package.clone());
    rendered_source.expected_package_bytes = original_bytes;
    let mut claims = Vec::with_capacity(by_key.len());
    // Generated claims as (claim position, key, item, checked item), rendered once every
    // generated oracle is named.
    let mut pending = Vec::new();
    for (key, (request_index, item)) in by_key {
        let duplicate = counts.get(&key).copied().unwrap_or(0) > 1;
        let result = if duplicate {
            ClaimDisposition::Refused {
                refusal: CompositeEqualityRefusal::DuplicateRequest,
            }
        } else if let Some(node_tag) = source
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == item.node_id)
            .and_then(|node| direct_unsupported_form(node, source.term(&item.node_id)))
        {
            ClaimDisposition::Refused {
                refusal: CompositeEqualityRefusal::Unsupported {
                    unsupported_node_id: item.node_id.clone(),
                    node_tag,
                },
            }
        } else {
            let accounted_item = accounting
                .at(request_index, &item.node_id)
                .map_err(OracleGenerationError::PackageRequest)?;
            match accounted_item {
                PackageItem::Refused {
                    record,
                    occurrences,
                } => ClaimDisposition::Refused {
                    refusal: CompositeEqualityRefusal::PackageAccounting {
                        record: Box::new(record.clone()),
                        occurrences: occurrences.to_vec(),
                    },
                },
                PackageItem::Lowered { closure, .. } if !closure.selected_references.is_empty() => {
                    ClaimDisposition::Refused {
                        refusal: CompositeEqualityRefusal::SelectedDependencyUnsupported {
                            references: closure
                                .selected_references
                                .into_iter()
                                .map(|reference| (reference.package, reference.node))
                                .collect(),
                        },
                    }
                }
                PackageItem::Lowered { closure, .. } => match (|| {
                    let type_id = |id: &CheckedNodeId| {
                        output_by_source
                            .get(id)
                            .map(|id| (*id).clone())
                            .ok_or_else(|| {
                                ItemCheckError::Refusal(CompositeEqualityRefusal::UnknownTypeNode {
                                    type_node_id: id.clone(),
                                })
                            })
                    };
                    let operand = |operand: &EqualityOperandDescriptor| {
                        Ok::<_, ItemCheckError>(EqualityOperandDescriptor {
                            source_type: type_id(&operand.source_type)?,
                            conversion_target: operand
                                .conversion_target
                                .as_ref()
                                .map(type_id)
                                .transpose()?,
                        })
                    };
                    let selected = CompositeEqualityItem {
                        node_id: closure.root.node_id.clone(),
                        operator: item.operator,
                        left: operand(&item.left)?,
                        right: operand(&item.right)?,
                    };
                    check_item(
                        admitted,
                        &graph,
                        &bounds_by_type,
                        closure.root,
                        &selected,
                        limits.max_type_nodes,
                        bounds,
                        storage,
                    )
                })() {
                    Ok(mut generated) => {
                        for binding in generated.composite_bindings.values_mut() {
                            binding.node = source_id(&binding.node)?;
                        }
                        for binding in &mut generated.enums {
                            binding.node = source_id(&binding.node)?;
                        }
                        generated.declaration_keys = generated
                            .declaration_keys
                            .iter()
                            .map(source_id)
                            .collect::<Result<_, _>>()?;
                        let runtime_by_node = generated
                            .composites
                            .iter()
                            .map(|declaration| {
                                let binding = generated
                                    .composite_bindings
                                    .get(&declaration.key())
                                    .ok_or(OracleGenerationError::InvalidPlanState)?;
                                Ok((&binding.node, declaration.key()))
                            })
                            .collect::<Result<BTreeMap<_, _>, OracleGenerationError>>()?;
                        let runtime_keys = generated
                            .declaration_keys
                            .iter()
                            .map(|id| {
                                runtime_by_node
                                    .get(id)
                                    .map(|key| KeySpelled(key).to_string())
                                    .ok_or(OracleGenerationError::InvalidPlanState)
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        let claim = ClaimDisposition::Generated(Box::new(
                            GeneratedCompositeEqualityClaim {
                                environment_symbol: String::new(),
                                oracle_symbol: String::new(),
                                contract_package_identity: package.wire().package.source.clone(),
                                node_id: item.node_id.clone(),
                                semantic_type: source_id(&closure.root.semantic_type)?,
                                source_map: source
                                    .source_map()
                                    .iter()
                                    .filter(|entry| entry.node_id == item.node_id)
                                    .cloned()
                                    .collect(),
                                claims: closure
                                    .claims
                                    .iter()
                                    .map(structural_source_id)
                                    .collect::<Result<_, _>>()?,
                                bounds: closure
                                    .bounds
                                    .iter()
                                    .map(structural_source_id)
                                    .collect::<Result<_, _>>()?,
                                dependencies: closure
                                    .nodes
                                    .iter()
                                    .filter(|entry| entry.node.node_id != closure.root.node_id)
                                    .map(|entry| source_id(&entry.node.node_id))
                                    .collect::<Result<_, _>>()?,
                                descriptor: recorded_descriptor(item),
                                declaration_keys: generated.declaration_keys.clone(),
                                declaration_runtime_keys: runtime_keys,
                                declaration_closure: closure::recorded_declarations(
                                    &generated.composites,
                                    &generated.composite_bindings,
                                    |id| id.clone(),
                                )
                                .ok_or(OracleGenerationError::InvalidPlanState)?,
                                operand_types: RecordedOperandTypes {
                                    left: closure::recorded_type(
                                        generated
                                            .left_target
                                            .as_ref()
                                            .unwrap_or(&generated.left_source),
                                    ),
                                    right: closure::recorded_type(
                                        generated
                                            .right_target
                                            .as_ref()
                                            .unwrap_or(&generated.right_source),
                                    ),
                                },
                                schedule: generated.checked.schedule().try_into()?,
                            },
                        ));
                        pending.push((claims.len(), key, item, generated));
                        claim
                    }
                    Err(ItemCheckError::Refusal(mut refusal)) => {
                        map_refusal_nodes(&mut refusal, &source_by_output);
                        ClaimDisposition::Refused { refusal }
                    }
                    // An RT `#[non_exhaustive]` enum yielded a variant this
                    // generator does not know: not this one item's refusal, so it
                    // aborts the whole generation (see
                    // `OracleGenerationError::UnknownRuntimeVariant`'s own doc).
                    Err(ItemCheckError::Generation(error)) => return Err(error),
                },
            }
        };
        claims.push(CompositeEqualityClaim {
            node_id: item.node_id.clone(),
            operation: CompositeOperationClaim {
                identity: item.operator.identity().to_owned(),
                provenance: CompositeOperationProvenance::CallerDeclared {
                    blocked_on: UpstreamBlocker::OperationIdentityNotConsumed,
                },
            },
            result,
        });
    }
    render_and_emit(&mut claims, &mut rendered_source, pending, render_item)?;

    let claim_map = ClaimMap {
        source: package.wire().package.source.clone(),
        blocked: vec![UpstreamBlocker::OperationIdentityNotConsumed],
        items: claims,
    };
    let mut subjects = claim_map
        .items
        .iter()
        .filter(|claim| matches!(&claim.result, ClaimDisposition::Generated(_)))
        .map(|claim| crate::core::provenance::node_subject(&claim.node_id))
        .collect::<Vec<_>>();
    subjects.extend(
        rendered_source
            .inline_composite_subjects
            .iter()
            .map(crate::core::provenance::node_subject),
    );
    let source_artifacts = rendered_source
        .finish(limits.source_bytes)?
        .into_iter()
        .map(|mut artifact| {
            if artifact.path == "src/lib.rs" {
                artifact.contents = crate::core::provenance::with_rust_header(
                    artifact.contents,
                    subjects.iter().map(String::as_str),
                );
            }
            artifact
        })
        .collect::<Vec<_>>();
    if source_artifacts.iter().fold(0usize, |total, artifact| {
        total.saturating_add(artifact.contents.len())
    }) > limits.source_bytes
    {
        return Err(source_too_large(limits.source_bytes));
    }
    let mut map_bytes = serde_json::to_vec_pretty(&claim_map)
        .map_err(|_| OracleGenerationError::ClaimMapSerialization)?;
    map_bytes.push(b'\n');
    let map_text =
        String::from_utf8(map_bytes).map_err(|_| OracleGenerationError::ClaimMapSerialization)?;
    let mut artifacts = Vec::with_capacity(source_artifacts.len() + 3);
    artifacts.push(Artifact::new(
        "Cargo.toml",
        equality_oracle_crate_manifest(COMPOSITE_EQUALITY_CRATE_NAME),
    ));
    artifacts.extend(source_artifacts);
    if let Some(bytes) = rendered_source.expected_package_bytes {
        artifacts.push(Artifact::new("checked-package.json", bytes));
    }
    artifacts.push(Artifact::new("claim-map.json", map_text));
    if artifacts.len() > MAX_ARTIFACTS {
        return Err(OracleGenerationError::ArtifactCountExceeded {
            count: artifacts.len(),
            limit: MAX_ARTIFACTS,
        });
    }
    let mut bundle_bytes = 0usize;
    for artifact in &artifacts {
        if artifact.contents.len() > MAX_ARTIFACT_BYTES {
            return Err(OracleGenerationError::ArtifactTooLarge {
                bytes: artifact.contents.len(),
                limit: MAX_ARTIFACT_BYTES,
            });
        }
        bundle_bytes = bundle_bytes.saturating_add(artifact.contents.len());
    }
    if bundle_bytes > MAX_BUNDLE_BYTES {
        return Err(OracleGenerationError::BundleTooLarge {
            bytes: bundle_bytes,
            limit: MAX_BUNDLE_BYTES,
        });
    }
    let replay_origin = original.map(|original| {
        std::sync::Arc::new(CompositeReplayOrigin {
            original: std::sync::Arc::new(original.clone()),
            artifacts: std::sync::Arc::new(artifacts.clone()),
            entries: claim_map
                .items
                .iter()
                .filter_map(|claim| {
                    let ClaimDisposition::Generated(item) = &claim.result else {
                        return None;
                    };
                    (item.descriptor.left_conversion_target.is_none()
                        && item.descriptor.right_conversion_target.is_none())
                    .then(|| CompositeReplayEntry {
                        node: claim.node_id.clone(),
                        equal: item.descriptor.operator == EqualityOperatorKind::Equal,
                        left: item.descriptor.left_source_type.clone(),
                        right: item.descriptor.right_source_type.clone(),
                        oracle: item.oracle_symbol.clone(),
                        environment: item.environment_symbol.clone(),
                    })
                })
                .collect(),
        })
    });
    let replay_claim_map = replay_origin
        .as_ref()
        .map(|_| std::sync::Arc::new(claim_map.clone()));
    Ok(CompositeEqualityOracles {
        artifacts,
        claim_map,
        replay_claim_map,
        replay_origin,
    })
}

fn recorded_descriptor(item: &CompositeEqualityItem) -> RecordedDescriptor {
    RecordedDescriptor {
        operator: item.operator,
        left_source_type: item.left.source_type.clone(),
        left_conversion_target: item.left.conversion_target.clone(),
        right_source_type: item.right.source_type.clone(),
        right_conversion_target: item.right.conversion_target.clone(),
    }
}

// ---------------------------------------------------------------------------
// Descriptor key and ordering (FR-018-AC-10, FR-018-AC-11)
// ---------------------------------------------------------------------------

/// The total order and deduplication key: the expression node's id,
/// the operator's rank, then the V2 node ids of the left operand's source
/// type and conversion target, then the right's, an absent conversion target
/// ranking before every present one. Never derived from a declaration,
/// field or rendered name.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DescriptorKey {
    node_id: CheckedNodeId,
    operator: EqualityOperatorKind,
    left_source_type: CheckedNodeId,
    left_conversion_target: Option<CheckedNodeId>,
    right_source_type: CheckedNodeId,
    right_conversion_target: Option<CheckedNodeId>,
}

impl DescriptorKey {
    fn of(item: &CompositeEqualityItem) -> Self {
        Self {
            node_id: item.node_id.clone(),
            operator: item.operator,
            left_source_type: item.left.source_type.clone(),
            left_conversion_target: item.left.conversion_target.clone(),
            right_source_type: item.right.source_type.clone(),
            right_conversion_target: item.right.conversion_target.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Per-item checking
// ---------------------------------------------------------------------------

/// A checked, admitted item ready to emit.
struct CheckedItem<'ctx> {
    checked: sv::CheckedEquality,
    left_source: ValueType,
    left_target: Option<ValueType>,
    right_source: ValueType,
    right_target: Option<ValueType>,
    /// Every reachable nominal composite declaration, ascending by `NodeKey`, the
    /// same order `TypeEnvironment::new` admitted.
    composites: Vec<CompositeDeclaration>,
    declaration_keys: Vec<CheckedNodeId>,
    enums: Vec<admitted::EnumBinding>,
    composite_bindings: BTreeMap<NodeKey, admitted::CompositeBinding<'ctx>>,
}

/// Why [`check_item`] produced no [`CheckedItem`]: a per-item refusal, or an
/// RT `#[non_exhaustive]` enum yielding a variant this generator does not
/// know, which aborts the whole generation.
enum ItemCheckError {
    Refusal(CompositeEqualityRefusal),
    Generation(OracleGenerationError),
}

impl From<CompositeEqualityRefusal> for ItemCheckError {
    fn from(refusal: CompositeEqualityRefusal) -> Self {
        Self::Refusal(refusal)
    }
}

impl From<OracleGenerationError> for ItemCheckError {
    fn from(error: OracleGenerationError) -> Self {
        Self::Generation(error)
    }
}

fn check_item<'ctx, Body: GraphBody>(
    admitted: Option<&'ctx fsl_replay_spine::admitted::AdmittedContext>,
    graph: &Graph<'_, Body>,
    bounds_by_type: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2<Body>>>,
    node: &CheckedSemanticNodeV2<Body>,
    item: &CompositeEqualityItem,
    max_type_nodes: u64,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> Result<CheckedItem<'ctx>, ItemCheckError> {
    if let Some(node_tag) = direct_unsupported_form(node, graph.term(&node.node_id)) {
        return Err(CompositeEqualityRefusal::Unsupported {
            unsupported_node_id: node.node_id.clone(),
            node_tag,
        }
        .into());
    }
    let tag = CheckedNodeTag::from_wire(&node.node_tag);
    if tag != Some(CheckedNodeTag::Expression) {
        if let Some(CheckedNodeTag::Protocol) = tag {
            return Err(unsupported_family(&node.node_id, CheckedNodeTag::Protocol).into());
        }
        return Err(CompositeEqualityRefusal::NotExpression {
            node_tag: tag.map_or("unknown", |tag| tag.as_wire()),
        }
        .into());
    }
    if &*node.semantic_form == "call" {
        return Err(CompositeEqualityRefusal::BlockedOnUpstream {
            unsupported_node_id: node.node_id.clone(),
            node_tag: "expression.call",
            issue: UpstreamBlocker::FilamentContractRuntime34,
        }
        .into());
    }
    if &*node.semantic_form != "binary" {
        return Err(CompositeEqualityRefusal::FormMismatch {
            found: node.semantic_form.to_string(),
        }
        .into());
    }
    let arguments = application_arguments(graph.term(&node.node_id))
        .filter(|arguments| arguments.len() == 2)
        .ok_or(CompositeEqualityRefusal::BodyMismatch)?;
    check_operand_types(graph, arguments, item)?;

    let mut closure = TypeClosure {
        node_keys: graph.node_keys(),
        max_type_nodes: max_type_nodes,
        ..TypeClosure::default()
    };
    let left_source = resolve_type_bounded(
        admitted,
        graph,
        bounds_by_type,
        &mut closure,
        &item.left.source_type,
        bounds,
        storage,
    )?;
    let left_target = item
        .left
        .conversion_target
        .as_ref()
        .map(|target| {
            resolve_type_bounded(
                admitted,
                graph,
                bounds_by_type,
                &mut closure,
                target,
                bounds,
                storage,
            )
        })
        .transpose()?;
    let right_source = resolve_type_bounded(
        admitted,
        graph,
        bounds_by_type,
        &mut closure,
        &item.right.source_type,
        bounds,
        storage,
    )?;
    let right_target = item
        .right
        .conversion_target
        .as_ref()
        .map(|target| {
            resolve_type_bounded(
                admitted,
                graph,
                bounds_by_type,
                &mut closure,
                target,
                bounds,
                storage,
            )
        })
        .transpose()?;

    let mut declaration_keys = closure.node_ids.clone();
    declaration_keys.sort();
    let exceeded = OracleGenerationError::Stopped;
    let copy_type = |value: &ValueType| value.checked_copy(&bounds, &storage).map_err(exceeded);
    let copy_composites = || {
        closure
            .composites
            .values()
            .map(|declaration| declaration.checked_copy(&bounds, &storage))
            .collect::<Result<Vec<_>, _>>()
            .map_err(exceeded)
    };
    let composites: Vec<CompositeDeclaration> = copy_composites()?;
    let environment = admit_environment(
        admitted,
        copy_composites()?,
        &closure.composite_bindings,
        &bounds,
        &storage,
    )?;

    let operand = |source: &ValueType, target: &Option<ValueType>| {
        let source = copy_type(source)?;
        Ok::<_, OracleGenerationError>(match target {
            Some(target) => EqualityOperand::converted(source, copy_type(target)?),
            None => EqualityOperand::typed(source),
        })
    };
    let left_operand = operand(&left_source, &left_target)?;
    let right_operand = operand(&right_source, &right_target)?;
    let checked = match environment.check_equality(
        item.operator.to_runtime(),
        left_operand,
        right_operand,
        &closure.enum_members,
        &bounds,
        &storage,
    ) {
        Ok(checked) => checked,
        Err(sv::EqualityCheckError::IllTyped(ill_typed)) => {
            return Err(CompositeEqualityRefusal::IllTyped {
                cause: ill_typed.cause.try_into()?,
            }
            .into());
        }
        Err(sv::EqualityCheckError::Stopped(stop)) => return Err(exceeded(stop).into()),
    };

    Ok(CheckedItem {
        checked,
        left_source,
        left_target,
        right_source,
        right_target,
        composites,
        declaration_keys,
        enums: closure.enums,
        composite_bindings: closure.composite_bindings,
    })
}

fn admit_environment(
    admitted: Option<&fsl_replay_spine::admitted::AdmittedContext>,
    composites: Vec<CompositeDeclaration>,
    bindings: &BTreeMap<NodeKey, admitted::CompositeBinding<'_>>,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> Result<TypeEnvironment, ItemCheckError> {
    let mut environment = units::attach_owner_units(
        TypeEnvironment::bounded(
            composites,
            std::iter::empty(),
            sv::TypeEnvironmentLimits::default(),
            bounds,
            storage,
        )
        .map_err(environment_error)?,
        admitted,
        bounds,
        storage,
    )
    .map_err(OracleGenerationError::Stopped)?;
    for (key, binding) in bindings {
        if let Some(members) = binding.declaration.union_members() {
            environment
                .seal_union_verified(
                    key.clone(),
                    binding.declaration.node().clone(),
                    members
                        .iter()
                        .map(|member| member.member().clone())
                        .collect(),
                    bounds,
                    storage,
                )
                .map_err(environment_error)?;
        }
    }
    Ok(environment)
}

fn environment_error(error: sv::EnvironmentError) -> ItemCheckError {
    let failure = match error {
        sv::EnvironmentError::Failure(failure) => failure,
        sv::EnvironmentError::Stopped(stop) => return OracleGenerationError::Stopped(stop).into(),
    };
    match failure {
        sv::EnvironmentFailure::Refused(invalid) => match invalid.cause.try_into() {
            Ok(cause) => CompositeEqualityRefusal::Declaration {
                declaration: invalid.declaration,
                cause,
            }
            .into(),
            Err(error) => ItemCheckError::Generation(error),
        },
        failure => OracleGenerationError::EnvironmentAdmission(failure).into(),
    }
}

fn unsupported_family(node_id: &CheckedNodeId, tag: CheckedNodeTag) -> CompositeEqualityRefusal {
    let blocked = |issue| CompositeEqualityRefusal::BlockedOnUpstream {
        unsupported_node_id: node_id.clone(),
        node_tag: tag.as_wire(),
        issue,
    };
    match tag {
        CheckedNodeTag::Model | CheckedNodeTag::Relation => {
            blocked(UpstreamBlocker::FilamentSpecLanguage120)
        }
        CheckedNodeTag::Function => blocked(UpstreamBlocker::FilamentContractRuntime34),
        CheckedNodeTag::State
        | CheckedNodeTag::Temporal
        | CheckedNodeTag::Protocol
        | CheckedNodeTag::TimedModel => blocked(UpstreamBlocker::FilamentSpecLanguage121),
        CheckedNodeTag::ScalarType
        | CheckedNodeTag::CompositeType
        | CheckedNodeTag::BoundedDomain
        | CheckedNodeTag::Value
        | CheckedNodeTag::Expression
        | CheckedNodeTag::Claim
        | CheckedNodeTag::Correspondence
        | CheckedNodeTag::Extension
        | CheckedNodeTag::Hybrid
        | CheckedNodeTag::Probabilistic => CompositeEqualityRefusal::Unsupported {
            unsupported_node_id: node_id.clone(),
            node_tag: tag.as_wire(),
        },
    }
}

fn application_arguments(body: Option<&CheckedTerm>) -> Option<&[CheckedTerm]> {
    application_of(body, ApplicationOperator::Binary)
}

/// The type a `binary` operand stands for, read from the admitted FSL body (FR-018). An argument
/// can reference its own checked node or carry an admitted inline scalar `literal` with its
/// checked type node id. A referenced operand's type is its node's `semantic_type`, except that an
/// `expression` with a `convert` application body is a conversion, and the operand is read through
/// it. The type is that of the conversion's first argument, followed through nested conversions
/// to the first node that is not one, which is the descriptor's `source_type`. The conversion's own
/// `result_type` is not read: whether the descriptor's conversion is admitted is the runtime's
/// `check_equality` verdict on the descriptor, never the body's. An admitted inline scalar
/// `literal` carries its own type node id; other inline terms read as no type.
///
/// This is the generator's only read of body content (FR-018's Behavior clause "disagrees with
/// its descriptor's arity or operand types"): the type used to build the runtime call always
/// comes from the descriptor, never from this value, so disagreement here is refused before
/// either operand's type is resolved.
fn operand_type_id<Body: GraphBody>(
    graph: &Graph<'_, Body>,
    term: &CheckedTerm,
) -> Option<CheckedNodeId> {
    let mut term = term;
    // Each step follows one reference to a distinct-or-repeated node; the graph's size bounds a
    // chain that does not cycle, and a cycle of conversions reads as no type.
    for _ in 0..=graph.len() {
        if let CheckedTerm::Literal { type_id, .. } = term {
            return Some(type_id.clone());
        }
        let target = read_reference(term)?;
        let node = graph.node(&target)?;
        let conversion = (&*node.node_tag == CheckedNodeTag::Expression.as_wire())
            .then(|| application_of(graph.term(&node.node_id), ApplicationOperator::Convert))
            .flatten();
        match conversion {
            Some(arguments) => term = arguments.first()?,
            None => return Some(node.semantic_type.clone()),
        }
    }
    None
}

/// The `arguments` of a node body that is an `application` of `operator`.
fn application_of(
    body: Option<&CheckedTerm>,
    expected: ApplicationOperator,
) -> Option<&[CheckedTerm]> {
    match body? {
        CheckedTerm::Application {
            operator,
            arguments,
            ..
        } if *operator == expected => Some(arguments),
        _ => None,
    }
}

/// Compare each body operand's declared type against the descriptor's for
/// that position, left then right, refusing at the first disagreement.
fn check_operand_types<Body: GraphBody>(
    graph: &Graph<'_, Body>,
    arguments: &[CheckedTerm],
    item: &CompositeEqualityItem,
) -> Result<(), CompositeEqualityRefusal> {
    let expected = [&item.left.source_type, &item.right.source_type];
    for (position, (argument, expected_type)) in arguments.iter().zip(expected).enumerate() {
        let found = operand_type_id(graph, argument);
        if found.as_ref() != Some(expected_type) {
            return Err(CompositeEqualityRefusal::OperandTypeMismatch {
                position,
                expected: expected_type.clone(),
                found,
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Type and declaration-closure reconstruction
// ---------------------------------------------------------------------------

struct TypeClosure<'ctx> {
    composites: BTreeMap<NodeKey, CompositeDeclaration>,
    in_progress: BTreeSet<NodeKey>,
    searched_type_nodes: u64,
    max_type_nodes: u64,
    enum_members: filament_semantic_value::enumeration::EnumMemberIndex,
    enums: Vec<admitted::EnumBinding>,
    composite_bindings: BTreeMap<NodeKey, admitted::CompositeBinding<'ctx>>,
    node_keys: std::sync::Arc<BTreeMap<CheckedNodeId, NodeKey>>,
    /// Every V2 node id whose declaration entered the closure, ascending.
    node_ids: Vec<CheckedNodeId>,
}

impl<'ctx> Default for TypeClosure<'ctx> {
    fn default() -> Self {
        Self {
            composites: BTreeMap::new(),
            in_progress: BTreeSet::new(),
            searched_type_nodes: 0,
            max_type_nodes: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
            node_ids: Vec::new(),
            enum_members: Default::default(),
            enums: Vec::new(),
            composite_bindings: BTreeMap::new(),
            node_keys: Default::default(),
        }
    }
}

fn lookup<'g, Body: GraphBody>(
    graph: &Graph<'g, Body>,
    node_id: &CheckedNodeId,
) -> Result<&'g CheckedSemanticNodeV2<Body>, CompositeEqualityRefusal> {
    graph
        .node(node_id)
        .ok_or_else(|| CompositeEqualityRefusal::UnknownTypeNode {
            type_node_id: node_id.clone(),
        })
}

fn read_reference(term: &CheckedTerm) -> Option<CheckedNodeId> {
    match term {
        CheckedTerm::Reference { target } => Some(target.clone()),
        _ => None,
    }
}

fn read_binding(term: &CheckedTerm) -> Option<(String, CheckedNodeId)> {
    let CheckedTerm::Binding { name, value, .. } = term else {
        return None;
    };
    Some((name.to_string(), read_reference(value)?))
}

/// A record field has either a direct type reference or the checked optional wrapper.
fn read_record_field(term: &CheckedTerm) -> Option<(String, CheckedNodeId, bool)> {
    let CheckedTerm::Binding { name, value, .. } = term else {
        return None;
    };
    if let Some(target) = read_reference(value) {
        return Some((name.to_string(), target, false));
    }
    let [optional] = aggregate_members(value.as_ref())? else {
        return None;
    };
    let (wrapper_name, target) = read_binding(optional)?;
    (wrapper_name == "optional").then_some((name.to_string(), target, true))
}

fn is_option_node<Body>(node: &CheckedSemanticNodeV2<Body>) -> bool {
    CheckedNodeTag::from_wire(&node.node_tag) == Some(CheckedNodeTag::CompositeType)
        && &*node.semantic_form == "option"
}

/// Resolve `type_id` to a `ValueType`, registering every reachable
/// nominal composite declaration into `closure`.
fn resolve_type_bounded<'ctx, Body: GraphBody>(
    admitted: Option<&'ctx fsl_replay_spine::admitted::AdmittedContext>,
    graph: &Graph<'_, Body>,
    bounds_by_type: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2<Body>>>,
    closure: &mut TypeClosure<'ctx>,
    type_id: &CheckedNodeId,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> Result<ValueType, ItemCheckError> {
    if closure.node_keys.is_empty() {
        closure.node_keys = graph.node_keys();
    }
    resolution::resolve_type(
        admitted,
        graph,
        bounds_by_type,
        closure,
        type_id,
        bounds,
        storage,
    )
}

#[cfg(test)]
fn resolve_type<'ctx, Body: GraphBody>(
    admitted: Option<&'ctx fsl_replay_spine::admitted::AdmittedContext>,
    graph: &Graph<'_, Body>,
    bounds_by_type: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2<Body>>>,
    closure: &mut TypeClosure<'ctx>,
    type_id: &CheckedNodeId,
) -> Result<ValueType, ItemCheckError> {
    let (bounds, storage) = reader_context();
    resolve_type_bounded(
        admitted,
        graph,
        bounds_by_type,
        closure,
        type_id,
        &bounds,
        &storage,
    )
}

/// Resolve a scalar type: `node` is the base `scalar_type` and `bounds` the `bounded_domain`
/// nodes that bound it for this reference (every one over the scalar, or the one the member
/// names); `type_id` is the member's type node, for refusals.
fn resolve_scalar<'ctx, Body: GraphBody>(
    admitted: Option<&'ctx fsl_replay_spine::admitted::AdmittedContext>,
    graph: &Graph<'_, Body>,
    closure: &mut TypeClosure<'ctx>,
    bounds: &[&CheckedSemanticNodeV2<Body>],
    type_id: &CheckedNodeId,
    node: &CheckedSemanticNodeV2<Body>,
    owner_bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> Result<ValueType, ItemCheckError> {
    let bound = |form: &'static str| -> Result<&[CheckedTerm], CompositeEqualityRefusal> {
        let candidates: Vec<_> = bounds
            .iter()
            .filter(|bound| &*bound.semantic_form == form)
            .collect();
        match candidates.as_slice() {
            [bound] => aggregate_members(graph.term(&bound.node_id)).ok_or_else(|| {
                CompositeEqualityRefusal::UnreadableBound {
                    bound: bound.node_id.clone(),
                }
            }),
            [] => Err(CompositeEqualityRefusal::MissingBound {
                bounded_type: type_id.clone(),
                expected_form: form,
            }),
            _ => Err(CompositeEqualityRefusal::AmbiguousBound {
                bounded_type: type_id.clone(),
                expected_form: form,
            }),
        }
    };
    match &*node.semantic_form {
        "boolean" => Ok(ValueType::Boolean),
        "integer" => {
            let candidates: Vec<_> = bounds
                .iter()
                .filter(|bound| &*bound.semantic_form == "integer_range")
                .collect();
            match candidates.as_slice() {
                [] => Ok(ValueType::Integer),
                [bound] => {
                    let members =
                        aggregate_members(graph.term(&bound.node_id)).ok_or_else(|| {
                            CompositeEqualityRefusal::UnreadableBound {
                                bound: bound.node_id.clone(),
                            }
                        })?;
                    let interval = read_integer_range(members).ok_or_else(|| {
                        CompositeEqualityRefusal::UnreadableBound {
                            bound: bound.node_id.clone(),
                        }
                    })?;
                    Ok(ValueType::Int(interval))
                }
                _ => Err(CompositeEqualityRefusal::AmbiguousBound {
                    bounded_type: type_id.clone(),
                    expected_form: "integer_range",
                }
                .into()),
            }
        }
        "rational" => {
            let members = bound("rational_range")?;
            let domain = read_rational_range(members).ok_or_else(|| {
                CompositeEqualityRefusal::UnreadableBound {
                    bound: type_id.clone(),
                }
            })?;
            Ok(ValueType::Rational(domain))
        }
        "decimal" => {
            let members = bound("decimal_range")?;
            let decimal = read_decimal_range(members).ok_or_else(|| {
                CompositeEqualityRefusal::UnreadableBound {
                    bound: type_id.clone(),
                }
            })?;
            Ok(ValueType::Decimal(decimal))
        }
        "float32" => Ok(ValueType::Float(exact::FloatType::exact(
            exact::IeeeWidth::Binary32,
        ))),
        "float64" => Ok(ValueType::Float(exact::FloatType::exact(
            exact::IeeeWidth::Binary64,
        ))),
        "text" => {
            let members = bound("text_bounds")?;
            let text_type = read_text_bounds(members).ok_or_else(|| {
                CompositeEqualityRefusal::UnreadableBound {
                    bound: type_id.clone(),
                }
            })?;
            Ok(ValueType::Text(text_type))
        }
        "enum" => admitted::resolve_enum(
            admitted::require_context(admitted, &node.node_id)?,
            closure,
            node,
            graph.term(&node.node_id),
            owner_bounds,
            storage,
        ),
        other => Err(CompositeEqualityRefusal::Unsupported {
            unsupported_node_id: type_id.clone(),
            node_tag: match other {
                "unit" | "dimension" => "quantity",
                _ => "scalar_type",
            },
        }
        .into()),
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

const SOURCE_HEADER: &str = "// @generated by filament-contract-codegen composite equality oracles. Do not edit.\n// The prepared capability retains genuine owner context and an admitted private enum index.\n// The oracle remains the implementation under test: it calls FSV checking/evaluation directly.\nuse filament_semantic_value::declaration as sv;\nuse filament_exact as exact;\n\n/// A generated numeric, text, cardinality or enum descriptor failed reconstruction.\n#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum ReconstructionError {\n    /// Canonical integer spelling failed to parse.\n    Integer,\n    /// Interval endpoints are invalid.\n    Interval,\n    /// Rational bounds are invalid.\n    Rational,\n    /// Decimal bounds are invalid.\n    Decimal,\n    /// Text bounds are invalid.\n    Text,\n    /// Cardinality endpoints are invalid.\n    Cardinality,\n    /// Genuine enum keys could not reconstruct the declared enum.\n    Enum,\n    /// Genuine composite metadata disagrees with its retained lookup recipe.\n    Composite,\n}\n\n/// A constructor failed without publishing a partial prepared capability.\n#[derive(Clone, Debug, Eq, PartialEq)]\npub enum EnvironmentError {\n    /// Reached nominal declaration requires its genuine owner capability.\n    MissingAdmittedContext {\n        /// Structural declaration identity awaiting lookup.\n        declaration: filament_contract_model::CheckedNodeId,\n    },\n    /// The immutable context does not name the original checked package.\n    ContextPackageMismatch {\n        /// Expected original package name.\n        expected_name: &'static str,\n        /// Actual context package name.\n        actual_name: String,\n    },\n    /// The admitted context differs from the complete original checked package.\n    ContextPackageContentMismatch,\n    /// Genuine lookup retained the owner's Unknown/Foreign/WrongKind distinction.\n    Lookup(fsl_replay/*cg-boundary*/::AdmittedLookupRefusal),\n    /// Semantic refusal and resource failure remain owner-typed and distinct.\n    Declaration(sv::EnvironmentFailure),\n    /// The owner stopped while admitting a descriptor.\n    Stopped(exact::Stop),\n    /// Native owner comparison-type traversal failure, retained without projection.\n    TypeCheck(sv::TypeCheckError),\n    /// A non-lookup descriptor reconstruction failed.\n    Reconstruction(ReconstructionError),\n}\n\nimpl From<ReconstructionError> for EnvironmentError {\n    fn from(cause: ReconstructionError) -> Self { Self::Reconstruction(cause) }\n}\nimpl From<exact::Stop> for EnvironmentError {\n    fn from(stop: exact::Stop) -> Self { Self::Stopped(stop) }\n}\nimpl From<sv::EnvironmentError> for EnvironmentError {\n    fn from(error: sv::EnvironmentError) -> Self {\n        match error {\n            sv::EnvironmentError::Failure(cause) => Self::Declaration(cause),\n            sv::EnvironmentError::Stopped(stop) => Self::Stopped(stop),\n        }\n    }\n}\n\n/// An opaque item-bound environment prepared from a genuine admitted context.\npub struct PreparedEqualityEnvironment<'ctx> {\n    context: Option<&'ctx fsl_replay/*cg-boundary*/::AdmittedContext>,\n    expected_name: &'static str,\n    binding: &'static str,\n    requires_context: bool,\n    environment: sv::TypeEnvironment,\n    enum_members: filament_semantic_value::enumeration::EnumMemberIndex,\n    left_source: exact::ValueType,\n    left_target: Option<exact::ValueType>,\n    right_source: exact::ValueType,\n    right_target: Option<exact::ValueType>,\n    type_refusal: Option<exact::IllTyped>,\n}\n\nfn comparison_type_refusal(\n    environment: &sv::TypeEnvironment, left: &exact::ValueType, right: &exact::ValueType,\n    bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<Option<exact::IllTyped>, EnvironmentError> {\n    for comparison in [left, right] {\n        bounds.poll()?;\n        match environment.try_check_type(comparison, bounds, storage) {\n            Ok(()) => {},\n            Err(sv::TypeCheckError::Refused(refusal)) => return Ok(Some(refusal)),\n            Err(sv::TypeCheckError::Stopped(stop)) => return Err(EnvironmentError::Stopped(stop)),\n        }\n    }\n    Ok(None)\n}\n";

/// One emitted reconstruction helper: its name, its source, and the names of the helpers its
/// source calls. A helper is emitted only when the rendered functions call it, or when an
/// emitted helper does: an unused one would be dead code under the generated crate's own
/// `-D warnings` build. A runtime constructor, or an integer parse, appears only in one of these.
struct ReconstructionHelper {
    name: &'static str,
    source: &'static str,
    calls: &'static [&'static str],
}

/// The reconstruction helpers, callees before callers.
const RECONSTRUCTION_HELPERS: &[ReconstructionHelper] = &[
    ReconstructionHelper { name: "lookup_composite_key", source: "\nfn lookup_composite_key(\n    context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>,\n    key: filament_contract_model::CheckedNodeId, qualified: &[&str], form: fsl_replay/*cg-boundary*/::AdmittedCompositeForm,\n    bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<exact::NodeKey, EnvironmentError> {\n    let context = context.ok_or(EnvironmentError::MissingAdmittedContext { declaration: key.clone() })?;\n    let admitted = context.composite_declaration(&context.wire_graph().key(&key, bounds, storage).map_err(|_| ReconstructionError::Composite)?).map_err(EnvironmentError::Lookup)?;\n    if admitted.form() != form || !admitted.qualified_name().iter()\n        .map(|part| part.as_str()).eq(qualified.iter().copied())\n    { return Err(ReconstructionError::Composite.into()); }\n    Ok(admitted.key().clone())\n}\n", calls: &[] },
    ReconstructionHelper { name: "rebuild_union", source: "\nfn rebuild_union(\n    context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, key: filament_contract_model::CheckedNodeId, qualified: &[&str],\n    payloads: Vec<Vec<exact::ValueType>>, bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<sv::CompositeShape, EnvironmentError> {\n    let actual = lookup_composite_key(context, key.clone(), qualified, fsl_replay/*cg-boundary*/::AdmittedCompositeForm::Union, bounds, storage)?;\n    let context = context.ok_or(EnvironmentError::MissingAdmittedContext { declaration: key.clone() })?;\n    let declaration = context.composite_declaration(&context.wire_graph().key(&key, bounds, storage).map_err(|_| ReconstructionError::Composite)?).map_err(EnvironmentError::Lookup)?;\n    if declaration.key() != &actual { return Err(ReconstructionError::Composite.into()); }\n    let members = declaration.union_members().ok_or(ReconstructionError::Composite)?;\n    if members.len() != payloads.len() { return Err(ReconstructionError::Composite.into()); }\n    let mut rebuilt = Vec::with_capacity(members.len());\n    for (member, payload) in members.iter().zip(payloads) {\n        bounds.poll()?;\n        if member.payload() != payload { return Err(ReconstructionError::Composite.into()); }\n        rebuilt.push(sv::UnionMemberDeclaration::resolved(exact::Identifier::construct(member.identifier().to_owned(), bounds, storage)?, payload));\n    }\n    Ok(sv::CompositeShape::Union(rebuilt))\n}\n", calls: &["lookup_composite_key"] },
    ReconstructionHelper { name: "seal_union", source: "\nfn seal_union(\n    context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, environment: &mut sv::TypeEnvironment,\n    key: exact::NodeKey, declaration_key: filament_contract_model::CheckedNodeId, bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<(), EnvironmentError> {\n    let context = context.ok_or(EnvironmentError::MissingAdmittedContext { declaration: declaration_key.clone() })?;\n    let declaration = context.composite_declaration(&context.wire_graph().key(&declaration_key, bounds, storage).map_err(|_| ReconstructionError::Composite)?).map_err(EnvironmentError::Lookup)?;\n    if declaration.key() != &key { return Err(ReconstructionError::Composite.into()); }\n    let members = declaration.union_members().ok_or(ReconstructionError::Composite)?;\n    environment.seal_union_verified(key, declaration.node().clone(), members.iter().map(|member| member.member().clone()).collect(), bounds, storage)\n        .map_err(EnvironmentError::from)\n}\n", calls: &[] },
    ReconstructionHelper { name: "lookup_enum_case", source: "\nfn lookup_enum_case<'ctx>(\n    context: Option<&'ctx fsl_replay/*cg-boundary*/::AdmittedContext>,\n    declaration: &filament_contract_model::CheckedNodeId, case: &exact::Identifier,\n    bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<&'ctx fsl_replay/*cg-boundary*/::AdmittedEnumCase, EnvironmentError> {\n    let context = context.ok_or(EnvironmentError::MissingAdmittedContext { declaration: declaration.clone() })?;\n    context.enum_case(&context.wire_graph().key(declaration, bounds, storage).map_err(|_| ReconstructionError::Enum)?, case).map_err(EnvironmentError::Lookup)\n}\n", calls: &[] },
    ReconstructionHelper { name: "rebuild_enum", source: "\nfn rebuild_enum(\n    context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>,\n    enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex,\n    key: filament_contract_model::CheckedNodeId, qualified: &[&str], ordered: bool, bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> Result<exact::ValueType, EnvironmentError> {\n    let context = context.ok_or(EnvironmentError::MissingAdmittedContext { declaration: key.clone() })?;\n    let admitted = context.enum_declaration(&context.wire_graph().key(&key, bounds, storage).map_err(|_| ReconstructionError::Enum)?).map_err(EnvironmentError::Lookup)?;\n    if admitted.is_ordered() != ordered\n        || !admitted.qualified_name().iter().map(|part| part.as_str()).eq(qualified.iter().copied())\n    { return Err(ReconstructionError::Enum.into()); }\n    let declaration = filament_semantic_value::enumeration::EnumDeclaration::new(\n        admitted.key().clone(), admitted.is_ordered(),\n        admitted.cases().iter().map(|case| case.case().as_str().to_owned()).collect(), bounds, storage,\n    )?.map_err(|_| ReconstructionError::Enum)?;\n    let mut variants = Vec::with_capacity(admitted.cases().len());\n    for case in admitted.cases() {\n        bounds.poll()?;\n        let selected = lookup_enum_case(Some(context), &key, case.case(), bounds, storage)?;\n        let value = declaration.member(selected.case().as_str(), selected.key().clone(), bounds, storage)?\n            .map_err(|_| ReconstructionError::Enum)?;\n        variants.push(value.variant());\n        enum_members.record(value, bounds, storage)?;\n    }\n    Ok(exact::ValueType::Enum(exact::EnumShape::construct(ordered, variants, bounds, storage)?))\n}\n", calls: &["lookup_enum_case"] },
    ReconstructionHelper {
        name: "rebuild_integer",
        source: "\n\
/// A canonical decimal integer literal, re-parsed from generation-time output.
fn rebuild_integer(spelling: &str, bounds: &exact::Bounds, storage: &exact::StorageBudget) -> Result<exact::Integer, exact::Stop> {
    exact::Integer::parse_canonical(spelling, bounds, storage)
}
",
        calls: &[],
    },
    ReconstructionHelper {
        name: "rebuild_interval",
        source: "\n\
/// An integer interval over two canonical integer literals.
fn rebuild_interval(lower: &str, upper: &str, bounds: &exact::Bounds, storage: &exact::StorageBudget) -> Result<exact::IntegerInterval, exact::Stop> {
    exact::IntegerInterval::construct(rebuild_integer(lower, bounds, storage)?, rebuild_integer(upper, bounds, storage)?, bounds, storage)
}
",
        calls: &["rebuild_integer"],
    },
    ReconstructionHelper {
        name: "rebuild_rational",
        source: "\n\
/// A rational domain over a numerator and a denominator interval.
fn rebuild_rational(
    numerator: exact::IntegerInterval,
    denominator: exact::IntegerInterval,
    bounds: &exact::Bounds, storage: &exact::StorageBudget,
) -> Result<exact::RationalDomain, exact::Stop> {
    exact::RationalDomain::construct(numerator, denominator, bounds, storage)
}
",
        calls: &[],
    },
    ReconstructionHelper {
        name: "rebuild_decimal",
        source: "\n\
/// A decimal type over two canonical integer literals, a scale range and a rounding mode.
fn rebuild_decimal(
    lower: &str,
    upper: &str,
    min_scale: u64,
    max_scale: u64,
    rounding: exact::RoundingMode,
    bounds: &exact::Bounds, storage: &exact::StorageBudget,
) -> Result<exact::DecimalType, EnvironmentError> {
    exact::DecimalType::from_bounds(rebuild_integer(lower, bounds, storage)?, rebuild_integer(upper, bounds, storage)?, min_scale, max_scale, rounding, bounds, storage)?
        .map_err(|_| ReconstructionError::Decimal.into())
}
",
        calls: &["rebuild_integer"],
    },
    ReconstructionHelper {
        name: "rebuild_text",
        source: "\n\
/// A text type over a length range and a profile.
fn rebuild_text(
    min: u64,
    max: u64,
    profile: exact::TextProfile,
) -> Result<exact::TextType, ReconstructionError> {
    exact::TextType::new(min, max, profile).map_err(|_| ReconstructionError::Text)
}
",
        calls: &[],
    },
    ReconstructionHelper {
        name: "rebuild_cardinality",
        source: "\n\
/// A collection cardinality bound.
fn rebuild_cardinality(
    minimum: u64,
    maximum: u64,
) -> Result<exact::CardinalityBound, ReconstructionError> {
    exact::CardinalityBound::new(minimum, maximum).map_err(|_| ReconstructionError::Cardinality)
}
",
        calls: &[],
    },
];

/// Why one item could not be rendered. Private: the public failure type is
/// [`OracleGenerationError`], which the item boundary maps this onto.
#[derive(Clone, Debug, Eq, PartialEq)]
enum RenderError {
    /// A `ValueType` family this generator never reconstructs: the item is refused as
    /// [`CompositeEqualityRefusal::Unsupported`] naming the family.
    UnsupportedValueType {
        /// The family, as the refusal's `node_tag`.
        family: &'static str,
    },
    /// A whole-call failure, an unknown runtime variant, that renders no item.
    Generation(OracleGenerationError),
}

impl From<OracleGenerationError> for RenderError {
    fn from(error: OracleGenerationError) -> Self {
        Self::Generation(error)
    }
}

/// The rendered Rust expressions of one item, before it is named.
struct RenderedItem {
    union_seals: String,
    requires_context: bool,
    composites: Vec<(CheckedNodeId, String)>,
    left_source: String,
    left_target: Option<String>,
    right_source: String,
    right_target: Option<String>,
}

impl RenderedItem {
    fn source_bytes(&self) -> usize {
        self.composites
            .iter()
            .map(|(_, source)| source.len())
            .chain([
                self.union_seals.len(),
                self.left_source.len(),
                self.left_target.as_ref().map_or(0, String::len),
                self.right_source.len(),
                self.right_target.as_ref().map_or(0, String::len),
            ])
            .fold(0usize, usize::saturating_add)
    }
}

fn render_item(generated: &CheckedItem<'_>) -> Result<RenderedItem, RenderError> {
    // Every reachable nominal composite declaration, in the same `NodeKey`
    // order `TypeEnvironment::new` admitted at generation time.
    let declared = generated.declaration_keys.iter().collect::<BTreeSet<_>>();
    if generated.composite_bindings.len() != generated.declaration_keys.len()
        || generated.composites.len() != generated.composite_bindings.len()
        || generated
            .composite_bindings
            .values()
            .any(|binding| !declared.contains(&binding.node))
    {
        return Err(OracleGenerationError::InvalidPlanState.into());
    }
    let composites = generated
        .composites
        .iter()
        .map(|declaration| {
            let binding = generated
                .composite_bindings
                .get(&declaration.key())
                .ok_or(OracleGenerationError::InvalidPlanState)?;
            Ok((
                binding.node.clone(),
                render_composite_declaration(
                    declaration,
                    &generated.enums,
                    &generated.composite_bindings,
                )?,
            ))
        })
        .collect::<Result<Vec<_>, RenderError>>()?;
    let target = |target: &Option<ValueType>| -> Result<Option<String>, RenderError> {
        target
            .as_ref()
            .map(|value| render_value_type(value, &generated.enums, &generated.composite_bindings))
            .transpose()
    };
    let mut union_seals = String::new();
    for (key, binding) in &generated.composite_bindings {
        if binding.form == fsl_replay_spine::admitted::AdmittedCompositeForm::Union {
            let handle = render_composite_key(key, &generated.composite_bindings)?;
            let declaration = render_checked_node_id(&binding.node)
                .ok_or(OracleGenerationError::InvalidPlanState)?;
            union_seals.push_str(&format!(
                "    seal_union(context, &mut environment, {handle}, {declaration}, bounds, storage)?;\n",
            ));
        }
    }
    if !union_seals.is_empty() {
        union_seals.insert_str(
            0,
            "    let _context = context;\n    let mut environment = environment;\n",
        );
    }
    Ok(RenderedItem {
        union_seals,
        requires_context: !generated.enums.is_empty() || !generated.composites.is_empty(),
        composites,
        left_source: render_value_type(
            &generated.left_source,
            &generated.enums,
            &generated.composite_bindings,
        )?,
        left_target: target(&generated.left_target)?,
        right_source: render_value_type(
            &generated.right_source,
            &generated.enums,
            &generated.composite_bindings,
        )?,
        right_target: target(&generated.right_target)?,
    })
}

/// Render every pending item, then name and emit the ones that rendered. `pending` holds, per
/// item, the position of its claim, its descriptor key, the request and what `render` reads.
///
/// Every item is rendered before any is named, so an item the render refuses never takes a number
/// from a sibling: oracles sharing an operator stem are numbered in key order among the items that
/// rendered. An unrenderable item becomes a per-item refusal on its own claim
/// ([`settle_render`]); a whole-call failure aborts.
fn render_and_emit<T>(
    claims: &mut [CompositeEqualityClaim],
    source: &mut SourceBuilder,
    pending: Vec<(usize, DescriptorKey, &CompositeEqualityItem, T)>,
    render: impl Fn(&T) -> Result<RenderedItem, RenderError>,
) -> Result<(), OracleGenerationError> {
    let mut rendered = Vec::with_capacity(pending.len());
    let mut rendered_bytes = 0usize;
    for (claim, key, item, checked) in pending {
        let result = render(&checked);
        if let Some(rendered_item) = settle_render(&mut claims[claim], result)? {
            rendered_bytes = rendered_bytes.saturating_add(rendered_item.source_bytes());
            if rendered_bytes > source.limit {
                return Err(source_too_large(source.limit));
            }
            rendered.push((claim, key, item, rendered_item));
        }
    }
    let names = unique_names(
        rendered
            .iter()
            .map(|(_, key, item, _)| (item.operator.identity().replace('.', "_"), key.clone()))
            .collect(),
    );
    for ((claim, _, item, rendered_item), symbol) in rendered.into_iter().zip(names) {
        source.item(&symbol, item, &rendered_item)?;
        if let ClaimDisposition::Generated(claim) = &mut claims[claim].result {
            claim.environment_symbol = format!("environment_{symbol}");
            claim.oracle_symbol = format!("oracle_{symbol}");
        }
    }
    Ok(())
}

/// Settle one rendered item against its claim, at the item boundary. A render that failed with
/// [`RenderError::UnsupportedValueType`] turns the item's claim into the per-item refusal
/// [`CompositeEqualityRefusal::Unsupported`], whose `node_tag` is the family and whose
/// `unsupported_node_id` is the item's expression node (a `ValueType` carries no node id, and the
/// expression node is the one every call site knows), and renders nothing; any sibling is
/// untouched. A [`RenderError::Generation`] still fails the whole call.
fn settle_render(
    claim: &mut CompositeEqualityClaim,
    rendered: Result<RenderedItem, RenderError>,
) -> Result<Option<RenderedItem>, OracleGenerationError> {
    match rendered {
        Ok(rendered) => Ok(Some(rendered)),
        Err(RenderError::UnsupportedValueType { family }) => {
            claim.result = ClaimDisposition::Refused {
                refusal: CompositeEqualityRefusal::Unsupported {
                    unsupported_node_id: claim.node_id.clone(),
                    node_tag: family,
                },
            };
            Ok(None)
        }
        Err(RenderError::Generation(error)) => Err(error),
    }
}

struct SourceBuilder {
    expected_package: Option<Box<str>>,
    expected_package_bytes: Option<String>,
    functions: String,
    modules: Vec<(String, String)>,
    module_declarations: String,
    inline_composite_subjects: BTreeSet<CheckedNodeId>,
    charged_bytes: usize,
    limit: usize,
}

#[cfg(test)]
impl Default for SourceBuilder {
    fn default() -> Self {
        Self::new(MAX_GENERATED_SOURCE_BYTES).expect("default source limit admits header")
    }
}

// Debug Rust codegen can retain temporaries from sequential statements in a
// function frame. Leave room for structural NodeKey comparison on a 512 KiB
// worker stack independently of source-byte artifact partitioning.
const MAX_DECLARATIONS_PER_FUNCTION: usize = 64;
const GENERATED_FSL_REPLAY_MARKER: &str = "fsl_replay/*cg-boundary*/::";

impl SourceBuilder {
    fn new(limit: usize) -> Result<Self, OracleGenerationError> {
        if SOURCE_HEADER.len() > limit {
            return Err(source_too_large(limit));
        }
        Ok(Self {
            expected_package: None,
            expected_package_bytes: None,
            functions: String::new(),
            modules: Vec::new(),
            module_declarations: String::new(),
            inline_composite_subjects: BTreeSet::new(),
            charged_bytes: SOURCE_HEADER.len(),
            limit,
        })
    }

    fn charge(&mut self, bytes: usize) -> Result<(), OracleGenerationError> {
        let next = self.charged_bytes.saturating_add(bytes);
        if next > self.limit {
            return Err(source_too_large(self.limit));
        }
        self.charged_bytes = next;
        Ok(())
    }

    fn append_function(&mut self, text: String) -> Result<(), OracleGenerationError> {
        self.charge(text.len())?;
        self.functions.push_str(&text);
        Ok(())
    }

    fn item(
        &mut self,
        symbol: &str,
        item: &CompositeEqualityItem,
        rendered: &RenderedItem,
    ) -> Result<(), OracleGenerationError> {
        let RenderedItem {
            union_seals,
            requires_context,
            composites,
            left_source,
            left_target,
            right_source,
            right_target,
        } = rendered;
        let optional = |target: &Option<String>| match target {
            Some(target) => format!("Some({target})"),
            None => "None".to_owned(),
        };
        let left_target = optional(left_target);
        let right_target = optional(right_target);

        let composite_bytes = composites.iter().fold(0usize, |size, (_, declaration)| {
            size.saturating_add(declaration.len() + 2)
        });
        if composites.len() <= MAX_DECLARATIONS_PER_FUNCTION
            && composite_bytes <= MAX_ARTIFACT_BYTES / 2
        {
            if composites.is_empty() {
                self.append_function(format!(
                    "\nfn composites_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, _bounds: &exact::Bounds, _storage: &exact::StorageBudget) -> Result<Vec<sv::CompositeDeclaration>, EnvironmentError> {{\n    Ok(Vec::new())\n}}\n"
                ))?;
            } else {
                self.inline_composite_subjects
                    .extend(composites.iter().map(|(id, _)| id.clone()));
                let declarations = composites
                    .iter()
                    .map(|(_, value)| format!("    declarations.push({value});\n"))
                    .collect::<String>();
                let (bounds, storage) = owner_parameters(&declarations);
                self.append_function(format!(
                    "\nfn composites_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {bounds}: &exact::Bounds, {storage}: &exact::StorageBudget) -> Result<Vec<sv::CompositeDeclaration>, EnvironmentError> {{\n    let mut declarations = Vec::with_capacity({});\n{declarations}    Ok(declarations)\n}}\n",
                    composites.len()
                ))?;
            }
        } else {
            let mut chunk_functions = String::new();
            let mut chunk = String::new();
            let mut chunk_index = 0usize;
            let mut chunk_count = 0usize;
            let mut chunk_subjects = Vec::new();
            for (key, declaration) in composites {
                if !chunk.is_empty()
                    && (chunk_count == MAX_DECLARATIONS_PER_FUNCTION
                        || chunk.len().saturating_add(declaration.len() + 26)
                            > MAX_ARTIFACT_BYTES / 2)
                {
                    self.add_composite_module(
                        symbol,
                        &crate::core::provenance::node_subject(&item.node_id),
                        chunk_index,
                        &chunk,
                        &mut chunk_functions,
                        &chunk_subjects,
                    )?;
                    chunk_index += 1;
                    chunk.clear();
                    chunk_count = 0;
                    chunk_subjects.clear();
                }
                chunk.push_str("    declarations.push(");
                chunk.push_str(declaration);
                chunk.push_str(");\n");
                chunk_count += 1;
                chunk_subjects.push(crate::core::provenance::node_subject(key));
            }
            if !chunk.is_empty() {
                self.add_composite_module(
                    symbol,
                    &crate::core::provenance::node_subject(&item.node_id),
                    chunk_index,
                    &chunk,
                    &mut chunk_functions,
                    &chunk_subjects,
                )?;
            }
            self.append_function(format!(
                "\nfn composites_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, bounds: &exact::Bounds, storage: &exact::StorageBudget) -> Result<Vec<sv::CompositeDeclaration>, EnvironmentError> {{\n    let mut declarations = Vec::new();\n    let chunks: &[fn(Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, &mut filament_semantic_value::enumeration::EnumMemberIndex, &exact::Bounds, &exact::StorageBudget) -> Result<Vec<sv::CompositeDeclaration>, EnvironmentError>] = &[\n{chunk_functions}    ];\n    for chunk in chunks {{\n        bounds.poll()?;\n        declarations.extend(chunk(_context, _enum_members, bounds, storage)?);\n    }}\n    Ok(declarations)\n}}\n"
            ))?;
        }

        let (ls_bounds, ls_storage) = owner_parameters(&left_source);
        let (lt_bounds, lt_storage) = owner_parameters(&left_target);
        let (rs_bounds, rs_storage) = owner_parameters(&right_source);
        let (rt_bounds, rt_storage) = owner_parameters(&right_target);
        self.append_function(format!(
            "\nfn left_source_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {ls_bounds}: &exact::Bounds, {ls_storage}: &exact::StorageBudget) -> Result<exact::ValueType, EnvironmentError> {{\n    Ok({left_source})\n}}\n\
             fn left_target_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {lt_bounds}: &exact::Bounds, {lt_storage}: &exact::StorageBudget) -> Result<Option<exact::ValueType>, EnvironmentError> {{\n    Ok({left_target})\n}}\n\
             fn right_source_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {rs_bounds}: &exact::Bounds, {rs_storage}: &exact::StorageBudget) -> Result<exact::ValueType, EnvironmentError> {{\n    Ok({right_source})\n}}\n\
             fn right_target_{symbol}(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {rt_bounds}: &exact::Bounds, {rt_storage}: &exact::StorageBudget) -> Result<Option<exact::ValueType>, EnvironmentError> {{\n    Ok({right_target})\n}}\n"
        ))?;

        let package = self
            .expected_package
            .clone()
            .ok_or(OracleGenerationError::InvalidPlanState)?;
        let package_name = package.as_ref();
        self.append_function(format!(
"\n/// Prepare this item's descriptors and environment from the original package context.\npub fn environment_{symbol}<'ctx>(context: Option<&'ctx fsl_replay/*cg-boundary*/::AdmittedContext>, bounds: &exact::Bounds, storage: &exact::StorageBudget) -> Result<PreparedEqualityEnvironment<'ctx>, EnvironmentError> {{\n    bounds.poll()?;\n    if let Some(context) = context {{\n    let actual = context.package_name();\n    if actual.as_str() != {package_name:?} {{\n        return Err(EnvironmentError::ContextPackageMismatch {{\n            expected_name: {package_name:?}, actual_name: actual.to_string(),\n        }});\n    }}\n    if EXPECTED_PACKAGE_BYTES != Some(context.package_bytes()) {{\n        return Err(EnvironmentError::ContextPackageContentMismatch);\n    }}\n    }}\n    let mut enum_members = filament_semantic_value::enumeration::EnumMemberIndex::default();\n    let composites = composites_{symbol}(context, &mut enum_members, bounds, storage)?;\n    let environment = sv::TypeEnvironment::bounded(composites, core::iter::empty::<sv::ObjectTypeDeclaration>(), sv::TypeEnvironmentLimits::default(), bounds, storage)?;\n    let environment = match context {{\n        Some(context) => environment.with_units(context.unit_table().checked_copy(bounds, storage)?),\n        None => environment,\n    }};\n{union_seals}    let left_source = left_source_{symbol}(context, &mut enum_members, bounds, storage)?;\n    let left_target = left_target_{symbol}(context, &mut enum_members, bounds, storage)?;\n    let right_source = right_source_{symbol}(context, &mut enum_members, bounds, storage)?;\n    let right_target = right_target_{symbol}(context, &mut enum_members, bounds, storage)?;\n    let left_comparison = match &left_target {{ Some(target) => target, None => &left_source }};\n    let right_comparison = match &right_target {{ Some(target) => target, None => &right_source }};\n    let type_refusal = comparison_type_refusal(&environment, left_comparison, right_comparison, bounds, storage)?;\n    Ok(PreparedEqualityEnvironment {{\n        context, expected_name: {package_name:?},\n        binding: {symbol:?}, requires_context: {requires_context}, environment, enum_members,\n        left_source, left_target, right_source, right_target, type_refusal,\n    }})\n}}\n", package_name = package_name))?;
        self.append_function(format!(
"\n/// Environment-checked oracle for `{operation}`.\npub fn oracle_{symbol}(\n    prepared: &PreparedEqualityEnvironment<'_>, left: &exact::Value,\n    right: &exact::Value, bounds: &exact::Bounds, storage: &exact::StorageBudget,\n) -> exact::Outcome<bool> {{\n    if let Err(stop) = bounds.poll() {{ return exact::Outcome::Stopped(stop); }}\n    let context_mismatch = match prepared.context {{\n        Some(context) => {{ let actual = context.package_name();\n            actual.as_str() != {package_name:?}\n                || EXPECTED_PACKAGE_BYTES != Some(context.package_bytes()) }},\n        None => prepared.requires_context,\n    }};\n    if prepared.binding != {symbol:?} || prepared.expected_name != {package_name:?}\n        || prepared.requires_context != {requires_context} || context_mismatch\n    {{\n        return exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(exact::Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed }})));\n    }}\n    let environment = &prepared.environment;\n    if let Some(refusal) = &prepared.type_refusal {{\n        return exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(exact::Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedTypeCheckRejected {{ cause: refusal.cause }} }})));\n    }}\n    let operand = |source: &exact::ValueType, target: Option<&exact::ValueType>| -> Result<sv::EqualityOperand, exact::Stop> {{\n        let source = source.checked_copy(bounds, storage)?;\n        Ok(match target {{\n            Some(target) => sv::EqualityOperand::converted(source, target.checked_copy(bounds, storage)?),\n            None => sv::EqualityOperand::typed(source),\n        }})\n    }};\n    let left_operand = match operand(&prepared.left_source, prepared.left_target.as_ref()) {{ Ok(value) => value, Err(stop) => return exact::Outcome::Stopped(stop) }};\n    let right_operand = match operand(&prepared.right_source, prepared.right_target.as_ref()) {{ Ok(value) => value, Err(stop) => return exact::Outcome::Stopped(stop) }};\n    let checked = match environment.check_equality({operator}, left_operand, right_operand, &prepared.enum_members, bounds, storage) {{\n        Ok(checked) => checked,\n        Err(sv::EqualityCheckError::IllTyped(error)) => return exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(exact::Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedEqualityCheckRejected {{ cause: error.cause }} }}))),\n        Err(sv::EqualityCheckError::Stopped(stop)) => return exact::Outcome::Stopped(stop),\n    }};\n    checked.evaluate(environment, left, right, bounds, storage)\n}}\n", operation = item.operator.identity(), operator = item.operator.path(), package_name = package_name))?;
        Ok(())
    }

    fn add_composite_module(
        &mut self,
        symbol: &str,
        subject: &str,
        index: usize,
        declarations: &str,
        functions: &mut String,
        composite_subjects: &[String],
    ) -> Result<(), OracleGenerationError> {
        let name = format!("composites_{symbol}_{index}");
        let module_declaration = format!("mod {name};\n");
        let (bounds, storage) = owner_parameters(declarations);
        let module_source = crate::core::provenance::with_rust_header(
            format!(
                "use super::*;\npub(super) fn declarations(_context: Option<&fsl_replay/*cg-boundary*/::AdmittedContext>, _enum_members: &mut filament_semantic_value::enumeration::EnumMemberIndex, {bounds}: &exact::Bounds, {storage}: &exact::StorageBudget) -> Result<Vec<sv::CompositeDeclaration>, EnvironmentError> {{\n    let mut declarations = Vec::new();\n{declarations}    Ok(declarations)\n}}\n"
            ),
            std::iter::once(subject).chain(composite_subjects.iter().map(String::as_str)),
        );
        self.charge(module_declaration.len().saturating_add(module_source.len()))?;
        self.module_declarations.push_str(&module_declaration);
        self.modules.push((format!("src/{name}.rs"), module_source));
        functions.push_str(&format!("        {name}::declarations,\n"));
        Ok(())
    }

    fn finish(&self, limit: usize) -> Result<Vec<Artifact>, OracleGenerationError> {
        let mut source = String::new();
        append_source(&mut source, SOURCE_HEADER, limit)?;
        let expected = if self.expected_package_bytes.is_some() {
            "\nconst EXPECTED_PACKAGE_BYTES: Option<&[u8]> = Some(include_bytes!(\"../checked-package.json\"));\n"
        } else {
            "\nconst EXPECTED_PACKAGE_BYTES: Option<&[u8]> = None;\n"
        };
        append_source(&mut source, expected, limit)?;
        append_source(&mut source, &self.module_declarations, limit)?;
        // A helper is needed when the item functions call it or a needed helper does. The table
        // lists callees first, so one pass from the last helper to the first settles the
        // transitive closure.
        let mut needed: BTreeSet<&str> = BTreeSet::new();
        for helper in RECONSTRUCTION_HELPERS.iter().rev() {
            if self.functions.contains(&format!("{}(", helper.name))
                || self
                    .modules
                    .iter()
                    .any(|(_, text)| text.contains(&format!("{}(", helper.name)))
                || needed.contains(helper.name)
            {
                needed.insert(helper.name);
                needed.extend(helper.calls);
            }
        }
        for helper in RECONSTRUCTION_HELPERS {
            if needed.contains(helper.name) {
                append_source(&mut source, helper.source, limit)?;
            }
        }
        append_source(&mut source, &self.functions, limit)?;
        let fsl_replay_path = ["fsl_replay", "::"].concat();
        let source = source.replace(GENERATED_FSL_REPLAY_MARKER, &fsl_replay_path);
        let mut total = source.len();
        let mut artifacts = vec![Artifact::new("src/lib.rs", source)];
        for (path, contents) in &self.modules {
            let contents = contents.replace(GENERATED_FSL_REPLAY_MARKER, &fsl_replay_path);
            total = total.saturating_add(contents.len());
            if total > limit {
                return Err(source_too_large(limit));
            }
            artifacts.push(Artifact::new(path, contents));
        }
        Ok(artifacts)
    }
}

fn append_source(
    source: &mut String,
    text: &str,
    limit: usize,
) -> Result<(), OracleGenerationError> {
    let needed = source.len().saturating_add(text.len());
    if needed > limit {
        return Err(source_too_large(limit));
    }
    source.push_str(text);
    Ok(())
}

fn source_too_large(limit: usize) -> OracleGenerationError {
    OracleGenerationError::SourceTooLarge {
        bytes: limit + 1,
        limit,
        setting: "cg.equality.source_bytes",
    }
}

/// Render one admitted `CompositeDeclaration` as a Rust expression of type
/// `sv::CompositeDeclaration`.
fn render_composite_declaration(
    declaration: &CompositeDeclaration,
    enums: &[admitted::EnumBinding],
    composites: &BTreeMap<NodeKey, admitted::CompositeBinding<'_>>,
) -> Result<String, RenderError> {
    let shape = match declaration.shape() {
        CompositeShape::Record(fields) => {
            let rendered: String = fields
                .iter()
                .map(|field| {
                    Ok(format!(
                        "sv::FieldDeclaration::new({:?}, {}, {}), ",
                        field.name(),
                        render_value_type(field.value_type(), enums, composites)?,
                        presence_path(field.presence())
                    ))
                })
                .collect::<Result<_, RenderError>>()?;
            format!("sv::CompositeShape::Record(vec![{rendered}])")
        }
        CompositeShape::Tuple(positions) => {
            let rendered: String = positions
                .iter()
                .map(|value_type| {
                    Ok(format!(
                        "{}, ",
                        render_value_type(value_type, enums, composites)?
                    ))
                })
                .collect::<Result<_, RenderError>>()?;
            format!("sv::CompositeShape::Tuple(vec![{rendered}])")
        }
        CompositeShape::Union(members) => {
            let binding = composites
                .get(&declaration.key())
                .ok_or(OracleGenerationError::InvalidPlanState)?;
            let qualified = binding
                .qualified
                .iter()
                .map(|part| format!("{part:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            let payloads = members
                .iter()
                .map(|member| {
                    let positions = member
                        .positions()
                        .iter()
                        .map(|position| render_value_type(position, enums, composites))
                        .collect::<Result<Vec<_>, _>>()?
                        .join(", ");
                    Ok(format!("vec![{positions}]"))
                })
                .collect::<Result<Vec<_>, RenderError>>()?
                .join(", ");
            let node = render_checked_node_id(&binding.node)
                .ok_or(OracleGenerationError::InvalidPlanState)?;
            format!("rebuild_union(_context, {node}, &[{qualified}], vec![{payloads}], bounds, storage)?")
        }
    };
    let key = render_composite_key(&declaration.key(), composites)?;
    Ok(format!(
        "sv::CompositeDeclaration::new({key}, {:?}, {shape})",
        declaration.name()
    ))
}

fn presence_path(presence: Presence) -> &'static str {
    match presence {
        Presence::Required => "exact::Presence::Required",
        Presence::Optional => "exact::Presence::Optional",
    }
}

/// Render one `ValueType` as a Rust expression of type `exact::ValueType`.
///
/// Every bound is rebuilt through an emitted `rebuild_*` helper whose `Result` the expression
/// propagates with `?`, so the expression belongs in a function returning
/// `Result<_, ReconstructionError>`.
fn render_value_type(
    value_type: &ValueType,
    enums: &[admitted::EnumBinding],
    composites: &BTreeMap<NodeKey, admitted::CompositeBinding<'_>>,
) -> Result<String, RenderError> {
    enum Task<'a> {
        Value(&'a ValueType),
        FinishOption,
        FinishCollection {
            kind: CollectionKind,
            bound: Option<CardinalityBound>,
        },
    }

    let mut rendered = String::from("{\n");
    let mut tasks = vec![Task::Value(value_type)];
    let mut values = Vec::new();
    let mut next_slot = 0usize;
    while let Some(task) = tasks.pop() {
        let expression = match task {
            Task::FinishOption => {
                let child = values
                    .pop()
                    .ok_or_else(|| OracleGenerationError::unknown_variant("ValueType"))?;
                format!("exact::ValueType::option({child}, bounds, storage)?")
            }
            Task::FinishCollection { kind, bound } => {
                let child = values
                    .pop()
                    .ok_or_else(|| OracleGenerationError::unknown_variant("ValueType"))?;
                let bound = match bound {
                    Some(bound) => format!(
                        "Some(rebuild_cardinality({}, {})?)",
                        bound.minimum(),
                        bound.maximum()
                    ),
                    None => "None".to_owned(),
                };
                format!(
                    "exact::ValueType::collection(exact::CollectionType::new({}, {child}, {bound}), bounds, storage)?",
                    collection_kind_path(kind)?
                )
            }
            Task::Value(value_type) => match value_type {
                ValueType::Boolean => "exact::ValueType::Boolean".to_owned(),
                ValueType::Integer => "exact::ValueType::Integer".to_owned(),
                ValueType::Int(interval) => {
                    format!("exact::ValueType::Int({})", render_interval(interval))
                }
                ValueType::Rational(domain) => format!(
                    "exact::ValueType::Rational(rebuild_rational({}, {}, bounds, storage)?)",
                    render_interval(domain.numerator()),
                    render_interval(domain.denominator())
                ),
                ValueType::Decimal(decimal) => {
                    format!(
                        "exact::ValueType::Decimal({})",
                        render_decimal_type(decimal)?
                    )
                }
                ValueType::Float(float) => {
                    let width = match float.width() {
                        exact::IeeeWidth::Binary32 => "exact::IeeeWidth::Binary32",
                        exact::IeeeWidth::Binary64 => "exact::IeeeWidth::Binary64",
                    };
                    format!(
                        "exact::ValueType::Float(exact::FloatType::new({width}, {}))",
                        rounding_path(float.rounding())?
                    )
                }
                ValueType::Quantity(_) => {
                    return Err(RenderError::UnsupportedValueType { family: "quantity" });
                }
                ValueType::Text(text_type) => format!(
                    "exact::ValueType::Text(rebuild_text({}, {}, {})?)",
                    text_type.min(),
                    text_type.max(),
                    profile_path(text_type.profile())?
                ),
                ValueType::Enum(shape) => {
                    let binding = enums
                        .iter()
                        .find(|binding| &binding.shape == shape)
                        .ok_or(OracleGenerationError::InvalidPlanState)?;
                    let qualified = binding
                        .qualified
                        .iter()
                        .map(|part| format!("{part:?}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let node = render_checked_node_id(&binding.node)
                        .ok_or(OracleGenerationError::InvalidPlanState)?;
                    format!(
                        "rebuild_enum(_context, _enum_members, {node}, &[{qualified}], {}, bounds, storage)?",
                        binding.ordered
                    )
                }
                ValueType::Option(payload) => {
                    tasks.push(Task::FinishOption);
                    tasks.push(Task::Value(payload));
                    continue;
                }
                ValueType::Composite(key) => {
                    format!(
                        "exact::ValueType::Composite({})",
                        render_composite_key(key, composites)?
                    )
                }
                ValueType::Collection(collection) => {
                    tasks.push(Task::FinishCollection {
                        kind: collection.kind(),
                        bound: collection.bound(),
                    });
                    tasks.push(Task::Value(collection.element()));
                    continue;
                }
                ValueType::Reference(_) => {
                    return Err(RenderError::UnsupportedValueType {
                        family: "reference",
                    });
                }
                &_ => return Err(OracleGenerationError::unknown_variant("ValueType").into()),
            },
        };
        let slot = format!("t{next_slot}");
        rendered.push_str(&format!("let {slot} = {expression};\n"));
        values.push(slot);
        next_slot += 1;
    }
    let root = values
        .pop()
        .ok_or_else(|| OracleGenerationError::unknown_variant("ValueType"))?;
    rendered.push_str(&root);
    rendered.push_str("\n}");
    Ok(rendered)
}

/// The parameter names of an emitted descriptor function's two request owners: an owner the
/// rendered `body` never names takes the unused-binding prefix, so the generated crate compiles
/// under `-D warnings`.
fn owner_parameters(body: &str) -> (&'static str, &'static str) {
    let names = |name: &str| {
        body.split(|character: char| !character.is_alphanumeric() && character != '_')
            .any(|token| token == name)
    };
    (
        if names("bounds") { "bounds" } else { "_bounds" },
        if names("storage") {
            "storage"
        } else {
            "_storage"
        },
    )
}

fn render_interval(interval: &IntegerInterval) -> String {
    format!(
        "rebuild_interval(\"{}\", \"{}\", bounds, storage)?",
        Spelled(interval.lower()),
        Spelled(interval.upper())
    )
}

fn render_decimal_type(decimal: &DecimalType) -> Result<String, OracleGenerationError> {
    Ok(format!(
        "rebuild_decimal(\"{}\", \"{}\", {}, {}, {}, bounds, storage)?",
        Spelled(decimal.lower()),
        Spelled(decimal.upper()),
        decimal.min_scale(),
        decimal.max_scale(),
        rounding_path(decimal.rounding())?
    ))
}

fn render_composite_key(
    key: &NodeKey,
    composites: &BTreeMap<NodeKey, admitted::CompositeBinding<'_>>,
) -> Result<String, RenderError> {
    let binding = composites
        .get(key)
        .ok_or(OracleGenerationError::InvalidPlanState)?;
    let qualified = binding
        .qualified
        .iter()
        .map(|part| format!("{part:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let form = match binding.form {
        fsl_replay_spine::admitted::AdmittedCompositeForm::Record => {
            "fsl_replay/*cg-boundary*/::AdmittedCompositeForm::Record"
        }
        fsl_replay_spine::admitted::AdmittedCompositeForm::Tuple => {
            "fsl_replay/*cg-boundary*/::AdmittedCompositeForm::Tuple"
        }
        fsl_replay_spine::admitted::AdmittedCompositeForm::Union => {
            "fsl_replay/*cg-boundary*/::AdmittedCompositeForm::Union"
        }
    };
    let node =
        render_checked_node_id(&binding.node).ok_or(OracleGenerationError::InvalidPlanState)?;
    Ok(format!(
        "lookup_composite_key(_context, {node}, &[{qualified}], {form}, bounds, storage)?"
    ))
}

fn collection_kind_path(kind: CollectionKind) -> Result<&'static str, OracleGenerationError> {
    match kind {
        CollectionKind::Sequence => Ok("exact::CollectionKind::Sequence"),
        CollectionKind::Set => Ok("exact::CollectionKind::Set"),
        CollectionKind::Bag => Ok("exact::CollectionKind::Bag"),
        CollectionKind::OrderedSet => Ok("exact::CollectionKind::OrderedSet"),
    }
}

fn rounding_path(rounding: RoundingMode) -> Result<&'static str, OracleGenerationError> {
    match rounding {
        RoundingMode::Exact => Ok("exact::RoundingMode::Exact"),
        RoundingMode::TowardZero => Ok("exact::RoundingMode::TowardZero"),
        RoundingMode::TowardPositive => Ok("exact::RoundingMode::TowardPositive"),
        RoundingMode::TowardNegative => Ok("exact::RoundingMode::TowardNegative"),
        RoundingMode::NearestEven => Ok("exact::RoundingMode::NearestEven"),
        RoundingMode::NearestAway => Ok("exact::RoundingMode::NearestAway"),
    }
}

fn profile_path(profile: TextProfile) -> Result<&'static str, OracleGenerationError> {
    match profile {
        TextProfile::UnicodeScalars => Ok("exact::TextProfile::UnicodeScalars"),
        TextProfile::Nfc => Ok("exact::TextProfile::Nfc"),
        TextProfile::Nfd => Ok("exact::TextProfile::Nfd"),
        TextProfile::Nfkc => Ok("exact::TextProfile::Nfkc"),
        TextProfile::Nfkd => Ok("exact::TextProfile::Nfkd"),
        TextProfile::BinaryUtf8 => Ok("exact::TextProfile::BinaryUtf8"),
    }
}

#[cfg(test)]
mod preparation_tests;

#[cfg(test)]
mod tests {
    use super::*;
    type Graph<'a> = crate::oracle::checked_graph::CheckedGraph<'a, CheckedTerm>;
    use crate::oracle::checked_graph::fixture::Node as FixtureNode;
    use filament_contract_model::{
        CheckedApplicationOperation, CheckedApplicationOperationFixture, LiteralKind,
    };
    use ix_trace_rs::trace;
    use serde_json::json;

    fn compile_test(
        request: fsl_replay_spine::spine::compile::CompileRequest<'_>,
    ) -> Result<
        filament_codegen_core::core::fsl_replay::EmittedUnit<
            fsl_replay_spine::admitted::AdmittedContext,
        >,
        filament_codegen_core::core::fsl_replay::AdmittedRefusal,
    > {
        // The large fixtures' compile needs more live storage than the generation-time reader grants.
        let (bounds, _) = reader_context();
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 30);
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.compile"),
        );
        filament_codegen_core::core::fsl_replay::compile_admitted(request, &exec)
    }

    /// The owner context carries the package's `requirement_items`, so the re-encoding that the
    /// context comparison reads must carry them too (QSL-2938).
    #[test]
    fn original_package_encoding_equals_the_admitted_context_with_requirement_items() {
        let compiled = compile_test(
            fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "one-scalar.native"),
                package_name: "one-scalar".to_owned(),
                path: "one-scalar.native",
                bytes: b"language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction t using v(x: Int[0, 9]): Int[0, 10] pure { x + 1 }\n",
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &fsl_replay_spine::spine::DependencyInput::default(),
            fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
            )
        )
        .expect("the one-operation package compiles");
        let mut evidence = filament_contract_model::CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let filament_contract_model::CheckedPackageV2ReadResult::Admitted(package) =
            CheckedPackageV2::read(
                compiled.package().bytes(),
                filament_contract_model::CheckedPackageReadLimits::bounded(),
                &evidence,
            )
        else {
            panic!("the one-operation package is admitted");
        };
        assert!(
            !package.requirement_items().is_empty(),
            "FSL emits a requirement item for the scalar operation"
        );
        let encoded = encode_original_package(&package).expect("the original package encodes");
        assert_eq!(
            compiled.context().package_bytes(),
            encoded.as_bytes(),
            "the re-encoding is the owner's context bytes"
        );
    }

    #[trace("FR-018-AC-1")]
    #[test]
    fn hybrid_family_is_unsupported_and_preserves_node_identity() {
        let node = node_id('a');
        assert_eq!(
            unsupported_family(&node, CheckedNodeTag::Hybrid),
            CompositeEqualityRefusal::Unsupported {
                unsupported_node_id: node,
                node_tag: "hybrid",
            }
        );
    }

    fn test_source(source: SourceBuilder) -> String {
        source
            .finish(MAX_GENERATED_SOURCE_BYTES)
            .expect("test source fits")
            .into_iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("library source exists")
            .contents
    }

    /// Genuine baseline nodes; private mutation tests alter bodies only after this admission.
    fn recursive_shape_nodes() -> Vec<FixtureNode> {
        let (package, _) = recursive_fixture();
        let nodes = &package.resolved_graph().nodes;
        let named = |name: &str| {
            nodes
                .iter()
                .find(|node| {
                    node.declaration.as_ref().is_some_and(|declaration| {
                        declaration
                            .qualified_name
                            .iter()
                            .map(|part| part.as_ref())
                            .eq([name])
                    })
                })
                .expect("actual recursive declaration")
        };
        let list = named("List");
        let tree = named("Tree");
        let references = |node: &CheckedSemanticNodeV2, target: &CheckedNodeId| {
            aggregate_members(package.term(&node.node_id)).is_some_and(|members| {
                members
                    .iter()
                    .any(|term| read_reference(term).as_ref() == Some(target))
            })
        };
        let option = nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == "option" && references(node, &list.node_id))
            .expect("actual optional List type");
        let sequence = nodes
            .iter()
            .find(|node| {
                node.semantic_form.as_ref() == "sequence" && references(node, &tree.node_id)
            })
            .expect("actual Tree sequence type");
        let bound = nodes
            .iter()
            .find(|node| {
                node.semantic_form.as_ref() == "collection_bounds"
                    && node.semantic_type == sequence.node_id
            })
            .expect("actual Tree cardinality");
        let integer = nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == "integer")
            .expect("actual source Integer type");
        [list, option, tree, sequence, bound, integer]
            .into_iter()
            .map(|node| FixtureNode::from_admitted(node, package.term(&node.node_id)))
            .collect()
    }

    fn fixture_nodes(package: &CheckedPackageV2) -> Vec<FixtureNode> {
        package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| FixtureNode::from_admitted(node, package.term(&node.node_id)))
            .collect()
    }

    fn fixture_members_mut(node: &mut FixtureNode) -> &mut Vec<CheckedTerm> {
        let Some(CheckedTerm::Aggregate { members, .. }) = node.body.as_mut() else {
            panic!("fixture must be an aggregate")
        };
        members
    }

    fn fixture_binding_value_mut(term: &mut CheckedTerm) -> &mut CheckedTerm {
        let CheckedTerm::Binding { value, .. } = term else {
            panic!("fixture binding")
        };
        value
    }

    fn set_fixture_binding_name(term: &mut CheckedTerm, replacement: &str) {
        let CheckedTerm::Binding { name, .. } = term else {
            panic!("fixture binding")
        };
        *name = replacement.into();
    }

    fn fixture_reference_mut(term: &mut CheckedTerm) -> &mut CheckedNodeId {
        let CheckedTerm::Reference { target } = term else {
            panic!("fixture reference")
        };
        target
    }

    fn recursive_node_id(code: char) -> CheckedNodeId {
        let position = match code {
            'a' => 0,
            'b' => 1,
            'c' => 2,
            'd' => 3,
            'e' => 4,
            'f' => 5,
            // Deliberately absent transport identities in private cycle/unknown-node controls.
            other => return node_id(other),
        };
        recursive_shape_nodes()[position].node_id.clone()
    }

    fn recursive_fixture() -> &'static (
        CheckedPackageV2,
        fsl_replay_spine::admitted::AdmittedContext,
    ) {
        static FIXTURE: std::sync::OnceLock<(
            CheckedPackageV2,
            fsl_replay_spine::admitted::AdmittedContext,
        )> = std::sync::OnceLock::new();
        FIXTURE.get_or_init(fsl_recursive_admission)
    }

    /// Compile the recursive FSpec forms through FSL's public facade and read its package.
    fn fsl_recursive_admission() -> (
        CheckedPackageV2,
        fsl_replay_spine::admitted::AdmittedContext,
    ) {
        use filament_codegen_core::core::fsl_replay::compile_admitted;
        use filament_contract_model::{
            CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2ReadResult,
        };
        use fsl_foundation::SourceIdentity;
        use fsl_replay_base::{bounds::ReplayLimits, limits::spine_limits::StageLimits};
        use fsl_replay_spine::spine::{compile::CompileRequest, DependencyInput};

        let source = concat!(
            include_str!("../../../../../tests/composite_equality_support/recursive.native"),
            "\nfunction integer_same using v(a: Integer,b: Integer): Boolean pure { a = b }\n"
        );
        let compiled = compile_test(CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: SourceIdentity::new("a", "u"),
                package_name: "recursive".to_owned(),
                path: "recursive.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ))
        .expect("FSL compiles recursive records");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let read = CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(package) = read else {
            panic!("FSL recursive package must pass Contract IR's strict reader: {read:?}")
        };
        (*package, compiled.into_parts().1)
    }

    #[trace("FR-018-AC-37", "TC-029")]
    #[test]
    fn original_encoding_preserves_final_owner_correlation_provenance() {
        let (package, context) = recursive_fixture();
        let ProtocolCorrelationProvenance::Complete(table) =
            package.protocol_correlation_provenance()
        else {
            panic!("the final owner emission carries correlation provenance");
        };
        assert!(table.is_empty(), "this source has no protocol controls");
        assert_eq!(
            encode_original_package(package)
                .expect("the admitted package encodes")
                .as_bytes(),
            context.package_bytes(),
            "the complete final emission remains the context authority"
        );
    }

    fn recursive_owner_key(name: &str) -> NodeKey {
        fsl_recursive_admission()
            .1
            .composites()
            .find(|actual| {
                actual
                    .qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq([name])
            })
            .expect("the authentic recursive source declares this record")
            .key()
            .clone()
    }

    /// Start from genuine owner-admitted numeric members. Changes below exercise only
    /// the private parser/resolver, not package/source/context authentication.
    fn numeric_tuple_component(
        base_members: bool,
        mutation: Option<&str>,
    ) -> (String, CheckedNodeId) {
        use filament_contract_model::{
            CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2ReadResult,
        };
        let source = concat!(
            "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n",
            "enum Marker { UNUSED, ALSO_UNUSED }\nrecord Point { x: Boolean; }\n",
            "tuple Pair(Int[-100,100],Text[0,16;nfc],Decimal[-100,100;0,0;nearest-even],Rational[-10,10;1,1]);\n",
            "function f using v(a: Pair,b: Pair): Boolean pure { a = b }\n",
        );
        let compiled = compile_test(fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "numeric-member.native"),
                package_name: "numeric-member".to_owned(),
                path: "numeric-member.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &fsl_replay_spine::spine::DependencyInput::default(),
            fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
        ))
        .expect("the unchanged original numeric member source compiles");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the unmodified public tuple package must admit");
        };
        let mut nodes = fixture_nodes(&package);
        let bound = |form: &str| {
            nodes
                .iter()
                .find(|node| node.semantic_form.as_ref() == form)
                .expect("original numeric/text bound")
                .clone()
        };
        let integer = bound("integer_range");
        let text = bound("text_bounds");
        let decimal = bound("decimal_range");
        let rational = bound("rational_range");
        let members = [
            if base_members {
                integer.semantic_type.clone()
            } else {
                integer.node_id.clone()
            },
            text.node_id.clone(),
            if base_members {
                decimal.semantic_type.clone()
            } else {
                decimal.node_id.clone()
            },
            if base_members {
                rational.semantic_type.clone()
            } else {
                rational.node_id.clone()
            },
        ];
        let tuple = nodes
            .iter_mut()
            .find(|node| node.semantic_form.as_ref() == "tuple")
            .expect("actual Pair");
        let root = tuple.node_id.clone();
        tuple.body = Some(CheckedTerm::Aggregate {
            members: members
                .iter()
                .map(|id| CheckedTerm::Reference { target: id.clone() })
                .collect(),
            temporal_profile: None,
        });
        if let Some(mutation) = mutation {
            let base = match mutation {
                "wrong_form" => None,
                "boolean" => Some(
                    nodes
                        .iter()
                        .find(|node| node.semantic_form.as_ref() == "boolean")
                        .unwrap()
                        .node_id
                        .clone(),
                ),
                "enum" | "record" => Some(
                    nodes
                        .iter()
                        .find(|node| {
                            node.declaration.as_ref().is_some_and(|declaration| {
                                declaration
                                    .qualified_name
                                    .iter()
                                    .map(|part| part.as_ref())
                                    .eq([if mutation == "enum" {
                                        "Marker"
                                    } else {
                                        "Point"
                                    }])
                            })
                        })
                        .unwrap()
                        .node_id
                        .clone(),
                ),
                _ => panic!("unknown private numeric member mutation"),
            };
            let bound = nodes
                .iter_mut()
                .find(|node| node.node_id == integer.node_id)
                .unwrap();
            if let Some(base) = base {
                bound.semantic_type = base;
            } else {
                bound.semantic_form = "text_bounds".into();
            }
        }
        let typed = EqualityOperandDescriptor::typed(root);
        let healthy = EqualityOperandDescriptor::typed(
            nodes
                .iter()
                .find(|node| node.semantic_form.as_ref() == "boolean")
                .unwrap()
                .node_id
                .clone(),
        );
        let operands = vec![(typed.clone(), typed), (healthy.clone(), healthy)];
        let (outcomes, source) = check_component_items_with_context(
            Some(compiled.context()),
            nodes,
            &operands,
            CompositeEqualityLimits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
        );
        match mutation {
            Some("wrong_form") => assert_eq!(
                outcomes[0],
                Err(CompositeEqualityRefusal::MissingBound {
                    bounded_type: integer.node_id.clone(),
                    expected_form: "integer_range"
                })
            ),
            Some(_) => assert_eq!(
                outcomes[0],
                Err(CompositeEqualityRefusal::Unsupported {
                    unsupported_node_id: integer.node_id.clone(),
                    node_tag: "bounded_domain"
                })
            ),
            None => assert_eq!(outcomes, vec![Ok(()), Ok(())]),
        }
        assert_eq!(outcomes[1], Ok(()));
        let artifacts = source.finish(usize::MAX).expect("private component source");
        let lib = artifacts
            .into_iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .unwrap()
            .contents;
        (lib, integer.node_id.clone())
    }

    #[trace("FR-018-AC-16", "TC-029")]
    #[test]
    fn legacy_numeric_member_alias_equivalence_is_a_private_resolution_control() {
        let (through_scalars, _) = numeric_tuple_component(true, None);
        let (through_domains, _) = numeric_tuple_component(false, None);
        assert_eq!(
            through_scalars, through_domains,
            "both private numeric member forms reconstruct identical source"
        );
        assert!(
            through_scalars.contains("exact::ValueType::Decimal(")
                && through_scalars.contains("exact::ValueType::Rational(")
        );
        for reconstruction in [
            "exact::ValueType::Int(rebuild_interval(\"-100\", \"100\", bounds, storage)?)",
            "exact::ValueType::Decimal(rebuild_decimal(\"-100\", \"100\", 0, 0, exact::RoundingMode::NearestEven, bounds, storage)?)",
            "exact::ValueType::Rational(rebuild_rational(rebuild_interval(\"-10\", \"10\", bounds, storage)?, rebuild_interval(\"1\", \"1\", bounds, storage)?, bounds, storage)?)",
        ] {
            assert!(
                through_scalars.contains(reconstruction),
                "scalar member: {reconstruction}"
            );
            assert!(
                through_domains.contains(reconstruction),
                "domain member: {reconstruction}"
            );
        }
    }

    fn assert_numeric_private_sibling_unchanged(actual: &str) {
        let (baseline, _) = numeric_tuple_component(false, None);
        for name in ["oracle_test1", "environment_test1"] {
            let marker = format!("pub fn {name}");
            let body = |source: &str| {
                source
                    .split_once(&marker)
                    .expect("healthy sibling function")
                    .1
                    .split_once("\n}\n")
                    .expect("healthy sibling closes")
                    .0
                    .to_owned()
            };
            assert_eq!(
                body(actual),
                body(&baseline),
                "{name}: independent sibling source remains identical"
            );
        }
    }

    #[trace("FR-018-AC-16", "TC-029")]
    #[test]
    fn wrong_bound_form_private_defense_keeps_exact_missing_integer_range() {
        let (lib, _) = numeric_tuple_component(false, Some("wrong_form"));
        assert_numeric_private_sibling_unchanged(&lib);
        assert!(!lib.contains("pub fn oracle_test0"));
        assert!(!lib.contains("pub fn environment_test0"));
        assert!(lib.contains("pub fn oracle_test1"));
        assert!(lib.contains("pub fn environment_test1"));
    }

    #[trace("FR-018-AC-16", "TC-029")]
    #[test]
    fn unsupported_private_bound_bases_name_the_original_bound_and_preserve_sibling() {
        for base in ["boolean", "enum", "record"] {
            let (lib, _) = numeric_tuple_component(false, Some(base));
            assert_numeric_private_sibling_unchanged(&lib);
            assert!(!lib.contains("pub fn oracle_test0"), "{base}");
            assert!(!lib.contains("pub fn environment_test0"), "{base}");
            assert!(
                lib.contains("pub fn oracle_test1"),
                "{base}: healthy sibling"
            );
            assert!(
                lib.contains("pub fn environment_test1"),
                "{base}: healthy sibling"
            );
        }
    }

    /// A deliberately inconsistent private graph exercises declaration admission only;
    /// it is not a successful source/context admission or public generator request.
    #[trace("FR-018-AC-1", "FR-018-AC-8", "TC-029")]
    #[test]
    fn duplicate_member_private_defense_retains_exact_cause_and_healthy_sibling() {
        let mut nodes = recursive_shape_nodes();
        let members = fixture_members_mut(&mut nodes[0]);
        set_fixture_binding_name(&mut members[0], "x");
        let duplicate = members[0].clone();
        members.push(duplicate);
        let list = EqualityOperandDescriptor::typed(recursive_node_id('a'));
        let tree = EqualityOperandDescriptor::typed(recursive_node_id('c'));
        let (outcomes, source) = check_nominal_items_with_limits(
            nodes,
            &[(list.clone(), list), (tree.clone(), tree)],
            CompositeEqualityLimits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
        );
        assert!(
            matches!(&outcomes[0], Err(CompositeEqualityRefusal::Declaration {
            cause: DeclarationRefusalCause::DuplicateMember { name }, ..
        }) if name == "x")
        );
        assert_eq!(outcomes[1], Ok(()));
        let artifacts = source.finish(usize::MAX).expect("healthy sibling source");
        let lib = &artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .unwrap()
            .contents;
        assert_eq!(
            lib.matches("pub fn oracle_").count(),
            1,
            "refused item has no oracle"
        );
        assert_eq!(
            lib.matches("pub fn environment_").count(),
            1,
            "refused item has no constructor"
        );
        assert!(!lib.contains("oracle_test0"));
        assert!(lib.contains("oracle_test1"));
    }

    #[trace("FR-018-AC-26", "FR-018-AC-27", "TC-029")]
    #[test]
    fn tc_029_fsl_recursive_package_uses_the_reader_shapes() {
        let (package, context) = fsl_recursive_admission();
        let (owner_bounds, owner_storage) = reader_context();
        let retained = fixture_nodes(&package);
        let nodes = &retained;
        let named = |name: &str| {
            nodes
                .iter()
                .find(|node| {
                    node.declaration.as_ref().is_some_and(|declaration| {
                        declaration.qualified_name.len() == 1
                            && declaration.qualified_name[0].as_ref() == name
                    })
                })
                .expect("named FSpec record")
        };
        let list = named("List");
        let tree = named("Tree");
        assert!(resolve_shape_with_context(
            Some(&context),
            nodes,
            &list.node_id,
            &owner_bounds,
            &owner_storage,
        )
        .is_ok());
        assert!(resolve_shape_with_context(
            Some(&context),
            nodes,
            &tree.node_id,
            &owner_bounds,
            &owner_storage,
        )
        .is_ok());
        let list_closure = resolve_shape_with_context(
            Some(&context),
            nodes,
            &list.node_id,
            &owner_bounds,
            &owner_storage,
        )
        .unwrap();
        let list_key = context
            .composite_declaration(
                &fsl_package::wire_id::structural_key(&list.node_id, &owner_bounds, &owner_storage)
                    .unwrap(),
            )
            .unwrap()
            .key()
            .clone();
        let CompositeShape::Record(fields) = list_closure.composites[&list_key].shape() else {
            panic!("FSpec List is a record")
        };
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name(), "next");
        assert_eq!(fields[0].presence(), Presence::Optional);
        assert_eq!(fields[0].value_type(), &ValueType::Composite(list_key));
        let tree_closure = resolve_shape_with_context(
            Some(&context),
            nodes,
            &tree.node_id,
            &owner_bounds,
            &owner_storage,
        )
        .unwrap();
        let tree_key = context
            .composite_declaration(
                &fsl_package::wire_id::structural_key(&tree.node_id, &owner_bounds, &owner_storage)
                    .unwrap(),
            )
            .unwrap()
            .key()
            .clone();
        let CompositeShape::Record(fields) = tree_closure.composites[&tree_key].shape() else {
            panic!("FSpec Tree is a record")
        };
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name(), "kids");
        let (bounds, storage) = reader_context();
        assert_eq!(
            fields[0].value_type(),
            &ValueType::collection(
                CollectionType::new(
                    CollectionKind::Sequence,
                    ValueType::Composite(tree_key),
                    Some(CardinalityBound::new(0, 3).unwrap()),
                ),
                &bounds,
                &storage
            )
            .expect("owner-bounded tree collection")
        );
    }

    fn record_chain_output_bytes(records: u64) -> u64 {
        // Each record emits bounded-width identity rows, source entries and field types.
        // 8 KiB per one-field record plus 1 MiB of envelope data bounds this grammar.
        records
            .checked_mul(8192)
            .and_then(|bytes| bytes.checked_add(1 << 20))
            .expect("finite fixture output bound")
    }

    fn admitted_record_chain(
        records: usize,
        optional: bool,
    ) -> (
        String,
        CheckedPackageV2,
        fsl_replay_spine::admitted::AdmittedContext,
        Vec<CheckedNodeId>,
        CheckedNodeId,
    ) {
        use filament_codegen_core::core::fsl_replay::compile_admitted;
        use filament_contract_model::{
            CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2ReadResult,
        };
        use fsl_foundation::SourceIdentity;
        use fsl_replay_base::{bounds::ReplayLimits, limits::spine_limits::StageLimits};
        use fsl_replay_spine::spine::{compile::CompileRequest, DependencyInput};
        let mut source = String::from(
            "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n",
        );
        for index in 0..records {
            let payload = if index + 1 == records {
                "Boolean".to_owned()
            } else {
                format!("Chain{}", index + 1)
            };
            let suffix = if optional { "?" } else { "" };
            source.push_str(&format!(
                "record Chain{index} {{ next: {payload}{suffix}; }}\n"
            ));
        }
        source.push_str("record Shallow { next: Boolean?; }\n");
        // Only fixture intake grows with these unchanged source bytes. CG's
        // resolution, emitted-source and traversal-stack limits stay independent.
        let source_bytes = u64::try_from(source.len()).expect("finite fixture source byte count");
        // Every token in this fixed ASCII grammar occupies at least one source
        // byte; one additional token accommodates EOF. This bounds fixture intake
        // without depending on the compiler's tokenization or changing CG work.
        let token_bound = source_bytes
            .checked_add(1)
            .expect("finite fixture token bound");
        // A one-field record has at most Declaration, RecordDeclaration, Field,
        // TypeReference and QualifiedName nodes. Eight slots per original record
        // plus 32 for the header/root/Shallow declaration bound this fixed grammar.
        let count = u64::try_from(records).expect("fixture node count fits u64");
        let syntax_nodes = count
            .checked_mul(8)
            .and_then(|n| n.checked_add(32))
            .expect("finite fixture syntax node bound");
        let output_bytes = record_chain_output_bytes(count);
        let stages = StageLimits::default()
            .with_named("emit.output_bytes", output_bytes)
            .and_then(|limits| limits.with_named("s1.input_bytes", source_bytes))
            .and_then(|limits| limits.with_named("s1.tokens", token_bound))
            .and_then(|limits| limits.with_named("s1.nodes", syntax_nodes))
            .expect("the public compiler recognizes its fixture intake settings");
        eprintln!(
            "genuine large fixture records={records}; optional={optional}; source_bytes={source_bytes}; token_bound={token_bound}; syntax_nodes={syntax_nodes}"
        );
        let admitted = compile_test(CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: SourceIdentity::new("test", "deep.native"),
                package_name: "deep".to_owned(),
                path: "deep.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            stages,
            ReplayLimits::default().with_input_bytes(source_bytes),
        ))
        .expect("the unchanged large source must compile before its identities are used");
        let bytes = admitted.package().bytes();
        // Finite fixture-read budgets for the existing large record count and its fixed grammar.
        let read_limits = CheckedPackageReadLimits {
            bytes: u64::try_from(bytes.len()).expect("retained fixture bytes fit u64"),
            nodes: count
                .checked_mul(8)
                .and_then(|value| value.checked_add(32))
                .expect("finite node bound"),
            edges: count
                .checked_mul(32)
                .and_then(|value| value.checked_add(128))
                .expect("finite edge bound"),
            occurrences: count
                .checked_mul(32)
                .and_then(|value| value.checked_add(128))
                .expect("finite occurrence bound"),
            diagnostics: count.checked_add(32).expect("finite diagnostic bound"),
        };
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let package = match CheckedPackageV2::read(bytes, read_limits, &evidence) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("large original source must pass the real IR reader: {other:?}"),
        };
        let by_name = package
            .resolved_graph()
            .nodes
            .iter()
            .filter_map(|node| {
                node.declaration.as_ref().map(|declaration| {
                    (
                        declaration
                            .qualified_name
                            .iter()
                            .map(|part| part.as_ref())
                            .collect::<Vec<_>>()
                            .join("."),
                        node.node_id.clone(),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        let ids = (0..records)
            .map(|index| {
                by_name
                    .get(&format!("Chain{index}"))
                    .expect("original chain record")
                    .clone()
            })
            .collect();
        let leaf = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == "boolean")
            .expect("original Boolean leaf")
            .node_id
            .clone();
        (source, package, admitted.into_parts().1, ids, leaf)
    }

    fn resolve_component(
        graph: &Graph<'_>,
        bounds: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2>>,
        closure: &mut TypeClosure<'static>,
        root: &CheckedNodeId,
    ) -> Result<ValueType, CompositeEqualityRefusal> {
        resolve_type(None, graph, bounds, closure, root).map_err(|error| match error {
            ItemCheckError::Refusal(refusal) => refusal,
            ItemCheckError::Generation(error) => {
                panic!("unexpected component generation failure: {error:?}")
            }
        })
    }

    fn resolve_nominal_component(
        graph: &Graph<'_>,
        bounds: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2>>,
        closure: &mut TypeClosure<'static>,
        root: &CheckedNodeId,
    ) -> Result<ValueType, CompositeEqualityRefusal> {
        resolve_type(Some(&recursive_fixture().1), graph, bounds, closure, root).map_err(|error| {
            match error {
                ItemCheckError::Refusal(refusal) => refusal,
                ItemCheckError::Generation(error) => {
                    panic!("unexpected private component error: {error:?}")
                }
            }
        })
    }

    fn resolve_shape(
        nodes: &[FixtureNode],
        type_id: &CheckedNodeId,
    ) -> Result<TypeClosure<'static>, CompositeEqualityRefusal> {
        let (bounds, storage) = reader_context();
        resolve_shape_with_context(
            Some(&recursive_fixture().1),
            nodes,
            type_id,
            &bounds,
            &storage,
        )
    }

    fn resolve_shape_with_context<'ctx>(
        context: Option<&'ctx fsl_replay_spine::admitted::AdmittedContext>,
        nodes: &[FixtureNode],
        type_id: &CheckedNodeId,
        owner_bounds: &filament_exact::Bounds,
        owner_storage: &filament_exact::StorageBudget,
    ) -> Result<TypeClosure<'ctx>, CompositeEqualityRefusal> {
        let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
        let mut bounds_by_type = BTreeMap::new();
        for node in nodes {
            if CheckedNodeTag::from_wire(&node.node_tag) == Some(CheckedNodeTag::BoundedDomain) {
                bounds_by_type
                    .entry(&node.semantic_type)
                    .or_insert_with(Vec::new)
                    .push(&node.metadata);
            }
        }
        let mut closure = TypeClosure::default();
        resolve_type_bounded(
            context,
            &graph,
            &bounds_by_type,
            &mut closure,
            type_id,
            owner_bounds,
            owner_storage,
        )
        .map_err(|error| match error {
            ItemCheckError::Refusal(refusal) => refusal,
            ItemCheckError::Generation(error) => {
                panic!("unexpected private shape generation error: {error:?}")
            }
        })?;
        Ok(closure)
    }

    fn check_nominal_items_with_limits(
        nodes: Vec<FixtureNode>,
        operands: &[(EqualityOperandDescriptor, EqualityOperandDescriptor)],
        limits: CompositeEqualityLimits,
    ) -> (Vec<Result<(), CompositeEqualityRefusal>>, SourceBuilder) {
        check_component_items_with_context(Some(&recursive_fixture().1), nodes, operands, limits)
    }

    fn check_component_items_with_context(
        context: Option<&fsl_replay_spine::admitted::AdmittedContext>,
        mut nodes: Vec<FixtureNode>,
        operands: &[(EqualityOperandDescriptor, EqualityOperandDescriptor)],
        limits: CompositeEqualityLimits,
    ) -> (Vec<Result<(), CompositeEqualityRefusal>>, SourceBuilder) {
        assert!(operands.len() <= 2, "fixture has two distinct item ids");
        let mut items = Vec::new();
        for ((left, right), (left_digit, right_digit, expression_digit)) in
            operands.iter().zip([('8', '0', '9'), ('6', '1', '7')])
        {
            let left_id = node_id(left_digit);
            let right_id = node_id(right_digit);
            let expression_id = node_id(expression_digit);
            let parameter = |id: &CheckedNodeId, source_type: &CheckedNodeId| {
                serde_json::from_value::<CheckedSemanticNodeV2>(json!({
                    "node_id": id,
                    "schema_version": "filament.checked-semantic-graph/v2",
                    "node_tag": "value",
                    "semantic_form": "parameter",
                    "semantic_type": source_type,
                    "dependencies": [],
                    "occurrences": [],
                    "body": {"term": "aggregate", "members": []},
                }))
                .map(|node| {
                    FixtureNode::new(
                        node,
                        Some(CheckedTerm::Aggregate {
                            members: Vec::new(),
                            temporal_profile: None,
                        }),
                    )
                })
                .expect("synthetic parameter")
            };
            let body = CheckedTerm::Application {
                temporal_profile: None,
                operator: ApplicationOperator::Binary,
                operation: CheckedApplicationOperation::from_test_fixture(
                    CheckedApplicationOperationFixture::default(),
                )
                .expect("synthetic equality operation"),
                result_type: left.source_type.clone(),
                arguments: vec![
                    CheckedTerm::Reference {
                        target: left_id.clone(),
                    },
                    CheckedTerm::Reference {
                        target: right_id.clone(),
                    },
                ],
            };
            let expression = FixtureNode::new(
                CheckedSemanticNodeV2 {
                    node_id: expression_id.clone(),
                    owner: None,
                    owner_model: None,
                    check_mode: None,
                    schema_version: "filament.checked-semantic-graph/v2".into(),
                    node_tag: "expression".into(),
                    semantic_form: "binary".into(),
                    semantic_type: left.source_type.clone(),
                    dependencies: vec![],
                    occurrences: vec![],
                    recursion_group: None,
                    declaration: None,
                    body: body.clone(),
                },
                Some(body),
            );
            items.push(CompositeEqualityItem {
                node_id: expression_id,
                operator: EqualityOperatorKind::Equal,
                left: left.clone(),
                right: right.clone(),
            });
            nodes.push(parameter(&left_id, &left.source_type));
            nodes.push(parameter(&right_id, &right.source_type));
            nodes.push(expression);
        }
        let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
        let mut bounds = BTreeMap::new();
        for node in &nodes {
            if CheckedNodeTag::from_wire(&node.node_tag) == Some(CheckedNodeTag::BoundedDomain) {
                bounds
                    .entry(&node.semantic_type)
                    .or_insert_with(Vec::new)
                    .push(&node.metadata);
            }
        }
        let mut source = SourceBuilder::new(limits.source_bytes).expect("synthetic source starts");
        // Private source-budget/component fixture, not an authentic source capability.
        source.expected_package = Some(match context {
            Some(context) => context.package_name().as_str().into(),
            None => "test".into(),
        });
        let (owner_bounds, storage) = reader_context();
        let outcomes = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                match check_item(
                    context,
                    &graph,
                    &bounds,
                    graph.node(&item.node_id).expect("synthetic node"),
                    item,
                    limits.max_type_nodes,
                    &owner_bounds,
                    &storage,
                ) {
                    Ok(checked) => {
                        let rendered = render_item(&checked).expect("healthy item renders");
                        source
                            .item(&format!("test{index}"), item, &rendered)
                            .expect("synthetic item source fits");
                        Ok(())
                    }
                    Err(ItemCheckError::Refusal(refusal)) => Err(refusal),
                    Err(ItemCheckError::Generation(error)) => {
                        panic!("unexpected generation failure: {error:?}")
                    }
                }
            })
            .collect();
        (outcomes, source)
    }

    fn check_nominal_component_item(
        nodes: Vec<FixtureNode>,
        type_id: CheckedNodeId,
    ) -> Result<(), CompositeEqualityRefusal> {
        let typed = EqualityOperandDescriptor::typed(type_id);
        let (mut outcomes, _) = check_nominal_items_with_limits(
            nodes,
            &[(typed.clone(), typed)],
            CompositeEqualityLimits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
        );
        outcomes.remove(0)
    }

    #[trace("FR-018-AC-24", "TC-029")]
    #[test]
    fn tc_029_unclosed_option_and_sequence_cycles_refuse_at_the_repeated_node() {
        const TEST_NAME: &str = "oracle::equality::tests::tc_029_unclosed_option_and_sequence_cycles_refuse_at_the_repeated_node";
        if let Some(form) = std::env::var_os("FILAMENT_CG_TC029_CYCLE_CHILD") {
            let form = form.to_str().expect("UTF-8 fixture form");
            let mut nodes = recursive_shape_nodes();
            let (root, repeated) = if form == "option" {
                *fixture_reference_mut(&mut fixture_members_mut(&mut nodes[1])[0]) =
                    recursive_node_id('b');
                (recursive_node_id('a'), recursive_node_id('b'))
            } else {
                *fixture_reference_mut(&mut fixture_members_mut(&mut nodes[3])[0]) =
                    recursive_node_id('d');
                (recursive_node_id('c'), recursive_node_id('d'))
            };
            assert_eq!(
                resolve_shape(&nodes, &root).err(),
                Some(CompositeEqualityRefusal::TypeResolutionCycle {
                    repeated_type_node_id: repeated.clone(),
                }),
                "{form} cycle"
            );
            assert_eq!(
                check_nominal_component_item(nodes.clone(), root).err(),
                Some(CompositeEqualityRefusal::TypeResolutionCycle {
                    repeated_type_node_id: repeated,
                }),
                "{form} item refusal"
            );
            let sibling = if form == "option" {
                recursive_node_id('c')
            } else {
                recursive_node_id('a')
            };
            assert!(resolve_shape(&nodes, &sibling).is_ok(), "{form} sibling");
            assert!(
                check_nominal_component_item(nodes, recursive_node_id('f')).is_ok(),
                "{form} healthy item"
            );
            return;
        }
        for form in ["option", "sequence"] {
            let outcome = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg(TEST_NAME)
                .env("FILAMENT_CG_TC029_CYCLE_CHILD", form)
                .output()
                .expect("subprocess starts");
            assert!(
                outcome.status.success(),
                "{form} subprocess refused or crashed ({}): {} {}",
                outcome.status,
                String::from_utf8_lossy(&outcome.stdout),
                String::from_utf8_lossy(&outcome.stderr)
            );
        }
    }

    #[trace("FR-018-AC-25", "TC-029")]
    #[test]
    fn tc_029_type_resolution_observes_the_search_bound_at_first_over_limit_entry() {
        const TEST_NAME: &str = "oracle::equality::tests::tc_029_type_resolution_observes_the_search_bound_at_first_over_limit_entry";
        if std::env::var_os("FILAMENT_CG_TC029_SEARCH_CHILD").is_none() {
            let outcome = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg(TEST_NAME)
                .env("FILAMENT_CG_TC029_SEARCH_CHILD", "1")
                .output()
                .expect("search-bound subprocess starts");
            assert!(
                outcome.status.success(),
                "search-bound subprocess failed or aborted: {} {}",
                String::from_utf8_lossy(&outcome.stdout),
                String::from_utf8_lossy(&outcome.stderr)
            );
            return;
        }
        let nodes = recursive_shape_nodes();
        let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
        let bounds = BTreeMap::from([(&nodes[4].semantic_type, vec![&nodes[4].metadata])]);
        let mut closure = TypeClosure::default();
        resolve_nominal_component(&graph, &bounds, &mut closure, &recursive_node_id('a'))
            .expect("List closes");
        assert_eq!(closure.searched_type_nodes, 3); // record, option, repeated record
        resolve_nominal_component(&graph, &bounds, &mut closure, &recursive_node_id('c'))
            .expect("Tree closes");
        assert_eq!(closure.searched_type_nodes, 7); // record, bound, sequence, repeated record
        resolve_nominal_component(&graph, &bounds, &mut closure, &recursive_node_id('a'))
            .expect("cached List");
        assert_eq!(closure.searched_type_nodes, 8); // cached roots remain in the search bound

        let count = usize::try_from(COMPOSITE_EQUALITY_MAX_TYPE_NODES).unwrap();
        let (_, original, context, mut ids, leaf) = admitted_record_chain(count, false);
        ids.push(leaf);
        let chain = fixture_nodes(&original);
        let graph: Graph<'_> = chain.iter().map(|node| (&node.node_id, node)).collect();
        let empty = BTreeMap::new();
        let mut over = TypeClosure::default();
        assert_eq!(
            resolve_type(Some(&context), &graph, &empty, &mut over, &ids[0])
                .map_err(|error| match error {
                    ItemCheckError::Refusal(cause) => cause,
                    ItemCheckError::Generation(error) => panic!("{error:?}"),
                })
                .err(),
            Some(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
                consumed: COMPOSITE_EQUALITY_MAX_TYPE_NODES + 1,
            })
        );
        let mut at_limit = TypeClosure::default();
        assert!(resolve_type(Some(&context), &graph, &empty, &mut at_limit, &ids[2]).is_ok());
        assert_eq!(
            at_limit.searched_type_nodes,
            COMPOSITE_EQUALITY_MAX_TYPE_NODES - 1
        );
        assert!(resolve_type(Some(&context), &graph, &empty, &mut at_limit, &ids[2]).is_ok());
        assert_eq!(
            at_limit.searched_type_nodes,
            COMPOSITE_EQUALITY_MAX_TYPE_NODES
        );
        let mut sibling = TypeClosure::default();
        assert_eq!(
            resolve_component(&graph, &empty, &mut sibling, &ids[count]),
            Ok(ValueType::Boolean)
        );

        // Four roots in one item (left source/target, then right source/target)
        // fit the retained type-search bound. The item must still be generated.
        let at_limit_operand = EqualityOperandDescriptor::converted(ids[4].clone(), ids[4].clone());
        let (at_limit_outcomes, at_limit_source) = check_component_items_with_context(
            Some(&context),
            chain.clone(),
            &[(at_limit_operand.clone(), at_limit_operand)],
            CompositeEqualityLimits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
        );
        // This fixture selected an unlimited source allowance above; do not
        // reapply the unrelated default while inspecting it.
        let at_limit_source = at_limit_source
            .finish(usize::MAX)
            .expect("the selected source allowance admits its output")
            .into_iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("the at-limit item emits a library")
            .contents;
        assert_eq!(at_limit_outcomes, vec![Ok(())]);
        assert!(at_limit_source.contains("pub fn oracle_test0"));

        // Both items share one synthetic lowered graph and emission pass.
        let exhausted = EqualityOperandDescriptor::typed(ids[0].clone());
        let healthy = EqualityOperandDescriptor::typed(ids[count].clone());
        let (outcomes, emitted) = check_component_items_with_context(
            Some(&context),
            chain,
            &[(exhausted.clone(), exhausted), (healthy.clone(), healthy)],
            CompositeEqualityLimits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
        );
        let emitted = test_source(emitted);
        assert_eq!(
            outcomes[0],
            Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
                consumed: COMPOSITE_EQUALITY_MAX_TYPE_NODES + 1,
            })
        );
        assert!(outcomes[1].is_ok());
        assert_eq!(emitted.matches("pub fn oracle_").count(), 1);
        assert!(!emitted.contains("pub fn oracle_test0"));
        assert!(emitted.contains("pub fn oracle_test1"));
    }

    #[trace("FR-018-AC-25", "TC-029")]
    #[test]
    fn tc_029_deep_option_resolution_and_runtime_type_operations_fit_a_small_stack() {
        const DEPTH: usize = 2_048;
        let ids: Vec<CheckedNodeId> = (0..=DEPTH)
            .map(|index| CheckedNodeId {
                package: "deep".into(),
                path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                    format!("n{index:04}").into(),
                )],
                ordinal: 0,
            })
            .collect();
        let nodes: Vec<FixtureNode> = (0..=DEPTH)
            .map(|index| {
                let (tag, form, body) = if index == DEPTH {
                    (
                        "scalar_type",
                        "boolean",
                        CheckedTerm::Aggregate {
                            members: vec![],
                            temporal_profile: None,
                        },
                    )
                } else {
                    (
                        "composite_type",
                        "option",
                        CheckedTerm::Aggregate {
                            members: vec![CheckedTerm::Reference {
                                target: ids[index + 1].clone(),
                            }],
                            temporal_profile: None,
                        },
                    )
                };
                let metadata = CheckedSemanticNodeV2 {
                    node_id: ids[index].clone(),
                    owner: None,
                    owner_model: None,
                    check_mode: None,
                    schema_version: "filament.checked-semantic-graph/v2".into(),
                    node_tag: tag.into(),
                    semantic_form: form.into(),
                    semantic_type: ids[index].clone(),
                    dependencies: vec![],
                    occurrences: vec![],
                    recursion_group: None,
                    declaration: None,
                    body: body.clone(),
                };
                FixtureNode::new(metadata, Some(body))
            })
            .collect();
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
                let mut closure = TypeClosure::default();
                let value_type = resolve_component(&graph, &BTreeMap::new(), &mut closure, &ids[0])
                    .expect("deep Option resolves within the type-node search bound");
                assert_eq!(closure.searched_type_nodes, DEPTH as u64 + 1);
                assert!(matches!(value_type, ValueType::Option(_)));
                let rendered = render_value_type(&value_type, &[], &BTreeMap::new())
                    .expect("deep Option renders");
                assert_eq!(rendered.matches("exact::ValueType::option(").count(), DEPTH);
                assert!(rendered.contains("exact::ValueType::Boolean"));
                assert!(rendered.len() < MAX_GENERATED_SOURCE_BYTES);
                drop(value_type);
            })
            .expect("small-stack worker starts")
            .join()
            .expect("deep Option operations fit the worker stack");
    }

    #[trace("FR-018-AC-29", "TC-029")]
    #[test]
    fn cycle_refusal_follows_type_node_visits_and_search_bound_refuses_at_the_boundary() {
        let mut nodes = recursive_shape_nodes();
        *fixture_reference_mut(&mut fixture_members_mut(&mut nodes[1])[0]) = recursive_node_id('b');
        let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
        let mut cycle = TypeClosure {
            max_type_nodes: 3,
            ..TypeClosure::default()
        };
        assert_eq!(
            resolve_nominal_component(
                &graph,
                &BTreeMap::new(),
                &mut cycle,
                &recursive_node_id('b')
            ),
            Err(CompositeEqualityRefusal::TypeResolutionCycle {
                repeated_type_node_id: recursive_node_id('b')
            })
        );
        assert_eq!(cycle.searched_type_nodes, 2);
        let mut denied = TypeClosure {
            max_type_nodes: 1,
            ..TypeClosure::default()
        };
        assert_eq!(
            resolve_nominal_component(
                &graph,
                &BTreeMap::new(),
                &mut denied,
                &recursive_node_id('b')
            ),
            Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: 1,
                consumed: 2
            })
        );
        let mut sibling = TypeClosure::default();
        assert_eq!(
            resolve_nominal_component(
                &graph,
                &BTreeMap::new(),
                &mut sibling,
                &recursive_node_id('f')
            ),
            Ok(ValueType::Integer)
        );

        let cyclic = EqualityOperandDescriptor::typed(recursive_node_id('b'));
        let healthy = EqualityOperandDescriptor::typed(recursive_node_id('f'));
        let requests = [(cyclic.clone(), cyclic), (healthy.clone(), healthy)];
        let (cycle_items, cycle_source) = check_nominal_items_with_limits(
            nodes.clone(),
            &requests,
            CompositeEqualityLimits {
                max_type_nodes: 3,
                ..CompositeEqualityLimits::default()
            },
        );
        assert_eq!(
            cycle_items,
            vec![
                Err(CompositeEqualityRefusal::TypeResolutionCycle {
                    repeated_type_node_id: recursive_node_id('b'),
                }),
                Ok(()),
            ]
        );
        let cycle_lib = test_source(cycle_source);
        assert!(!cycle_lib.contains("oracle_test0"));
        assert!(cycle_lib.contains("oracle_test1"));

        let mut denied_nodes = nodes;
        let mut extra = denied_nodes[1].clone();
        extra.node_id = recursive_node_id('5');
        extra.semantic_type = recursive_node_id('5');
        *fixture_reference_mut(&mut fixture_members_mut(&mut extra)[0]) = recursive_node_id('b');
        *fixture_reference_mut(&mut fixture_members_mut(&mut denied_nodes[1])[0]) =
            recursive_node_id('5');
        denied_nodes.push(extra);
        let (denied_items, denied_source) = check_nominal_items_with_limits(
            denied_nodes,
            &requests,
            CompositeEqualityLimits {
                max_type_nodes: 2,
                ..CompositeEqualityLimits::default()
            },
        );
        assert_eq!(
            denied_items,
            vec![
                Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                    limit: 2,
                    consumed: 3,
                }),
                Ok(()),
            ]
        );
        let denied_lib = test_source(denied_source);
        assert!(!denied_lib.contains("oracle_test0"));
        assert!(denied_lib.contains("oracle_test1"));
    }

    #[trace("FR-018-AC-31", "TC-029")]
    #[test]
    fn maximum_type_node_search_setting_refuses_at_its_boundary() {
        let mut closure = TypeClosure {
            max_type_nodes: u64::MAX - 1,
            searched_type_nodes: u64::MAX - 1,
            ..TypeClosure::default()
        };
        assert_eq!(
            resolve_component(
                &std::iter::empty::<(&CheckedNodeId, &FixtureNode)>().collect::<Graph<'_>>(),
                &BTreeMap::new(),
                &mut closure,
                &node_id('a')
            ),
            Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: u64::MAX - 1,
                consumed: u64::MAX,
            })
        );
    }

    #[trace("FR-018-AC-30", "TC-029")]
    #[test]
    fn source_limit_refuses_before_a_function_or_module_fragment_is_appended() {
        let limit = SOURCE_HEADER.len();
        let mut source = SourceBuilder::new(limit).expect("header fits exactly");
        source.expected_package = Some("test".into());
        assert_eq!(
            source.append_function("x".to_owned()),
            Err(OracleGenerationError::SourceTooLarge {
                bytes: limit + 1,
                limit,
                setting: "cg.equality.source_bytes",
            })
        );
        assert!(source.functions.is_empty());
        assert_eq!(source.charged_bytes, limit);
        assert_eq!(
            source.add_composite_module("test", "test", 0, "x", &mut String::new(), &[]),
            Err(OracleGenerationError::SourceTooLarge {
                bytes: limit + 1,
                limit,
                setting: "cg.equality.source_bytes",
            })
        );
        assert!(source.modules.is_empty());
        assert!(source.module_declarations.is_empty());
    }

    #[trace("TC-001", "NFR-002-AC-1", "NFR-002-AC-2")]
    #[test]
    fn extra_equality_module_has_its_own_header() {
        let mut source = SourceBuilder::default();
        source
            .add_composite_module("test", "test", 0, "", &mut String::new(), &[])
            .expect("small module fits");
        let artifacts = source
            .finish(MAX_GENERATED_SOURCE_BYTES)
            .expect("source fits");
        let module = artifacts
            .iter()
            .find(|artifact| artifact.path.starts_with("src/composites_"))
            .expect("extra module emitted");
        let header = module
            .contents
            .lines()
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(header.contains("// @generated by filament-contract-codegen"));
        assert!(header.contains("// SPDX-License-Identifier: MIT OR Apache-2.0"));
        assert!(header.contains("test"));
        assert!(!header
            .replacen("// @generated by filament-contract-codegen", "", 1)
            .contains("// @generated by filament-contract-codegen"));
        assert!(!header
            .replacen("// SPDX-License-Identifier: MIT OR Apache-2.0", "", 1)
            .contains("// SPDX-License-Identifier: MIT OR Apache-2.0"));
        assert!(!header.replace("test", "").contains("test"));
    }

    #[trace("FR-018-AC-28", "FR-018-AC-30", "FR-018-AC-33", "TC-029")]
    #[test]
    fn deep_acyclic_closure_generates_flat_compilable_source_on_a_small_stack() {
        const RECORDS: usize = 50_000;
        let (original_source, original, context, ids, leaf) = admitted_record_chain(RECORDS, true);
        let original_bytes =
            encode_original_package(&original).expect("the original checked package encodes");
        assert_eq!(original_bytes.as_bytes(), context.package_bytes());
        let root = ids[0].clone();
        let (artifacts, _root, original_bytes) = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                let nodes = fixture_nodes(&original);
                let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
                let mut default = TypeClosure::default();
                assert_eq!(
                    resolve_type(
                        Some(&context),
                        &graph,
                        &BTreeMap::new(),
                        &mut default,
                        &root
                    )
                    .map_err(|error| match error {
                        ItemCheckError::Refusal(cause) => cause,
                        ItemCheckError::Generation(error) => panic!("{error:?}"),
                    }),
                    Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                        limit: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
                        consumed: COMPOSITE_EQUALITY_MAX_TYPE_NODES + 1,
                    })
                );
                let entry_count = 2 * RECORDS as u64 + 1;
                let mut one_below = TypeClosure {
                    max_type_nodes: entry_count - 1,
                    ..TypeClosure::default()
                };
                assert_eq!(
                    resolve_type(
                        Some(&context),
                        &graph,
                        &BTreeMap::new(),
                        &mut one_below,
                        &root
                    )
                    .map_err(|error| match error {
                        ItemCheckError::Refusal(cause) => cause,
                        ItemCheckError::Generation(error) => panic!("{error:?}"),
                    }),
                    Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                        limit: entry_count - 1,
                        consumed: entry_count,
                    })
                );
                let deep = EqualityOperandDescriptor::typed(root.clone());
                let healthy = EqualityOperandDescriptor::typed(leaf.clone());
                let requests = [(deep.clone(), deep), (healthy.clone(), healthy)];
                for limit in [
                    COMPOSITE_EQUALITY_MAX_TYPE_NODES,
                    entry_count - 1,
                ] {
                    let (outcomes, source) = check_component_items_with_context(
                        Some(&context),
                        nodes.clone(),
                        &requests,
                        CompositeEqualityLimits {
                            max_type_nodes: limit,
                            source_bytes: usize::MAX,
                        },
                    );
                    assert_eq!(
                        outcomes,
                        vec![
                            Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                                limit,
                                consumed: limit + 1,
                            }),
                            Ok(()),
                        ]
                    );
                    let source = source.finish(usize::MAX).expect("sibling source");
                    let lib = source
                        .iter()
                        .find(|artifact| artifact.path == "src/lib.rs")
                        .expect("sibling library");
                    assert!(!lib.contents.contains("oracle_test0"));
                    assert!(lib.contents.contains("oracle_test1"));
                }
                let operand = EqualityOperandDescriptor::typed(root.clone());
                let (outcomes, mut source) = check_component_items_with_context(
                    Some(&context),
                    nodes,
                    &[(operand.clone(), operand)],
                    CompositeEqualityLimits {
                        max_type_nodes: entry_count + 1,
                        source_bytes: usize::MAX,
                    },
                );
                assert_eq!(outcomes, vec![Ok(())]);
                source.expected_package_bytes = Some(original_bytes.clone());
                let all = source.finish(usize::MAX).expect("complete source");
                let bytes: usize = all.iter().map(|artifact| artifact.contents.len()).sum();
                assert!(bytes > MAX_GENERATED_SOURCE_BYTES);
                assert!(matches!(
                    source.finish(MAX_GENERATED_SOURCE_BYTES),
                    Err(OracleGenerationError::SourceTooLarge {
                        limit: MAX_GENERATED_SOURCE_BYTES,
                        setting: "cg.equality.source_bytes",
                        ..
                    })
                ));
                assert_eq!(
                    source.finish(bytes - 1),
                    Err(OracleGenerationError::SourceTooLarge {
                        bytes,
                        limit: bytes - 1,
                        setting: "cg.equality.source_bytes",
                    })
                );
                let exact = source.finish(bytes).expect("exact source limit admits");
                assert!(exact
                    .iter()
                    .all(|artifact| artifact.contents.len() <= MAX_ARTIFACT_BYTES));
                assert!(exact.iter().any(|artifact| artifact.path != "src/lib.rs"));
                let claim = format!(
                    "// Subject: {}",
                    crate::core::provenance::node_subject(&node_id('9')).escape_debug()
                );
                for module in exact
                    .iter()
                    .filter(|artifact| artifact.path.starts_with("src/composites_"))
                {
                    let header = module
                        .contents
                        .lines()
                        .take_while(|line| !line.is_empty())
                        .collect::<BTreeSet<_>>();
                    assert!(
                        header.contains(claim.as_str()),
                        "{} lacks its claim subject",
                        module.path
                    );
                }
                // Genuine owner keys determine declaration order. Locate the module
                // that actually reconstructs Chain0, rather than assuming its key sorts first.
                let root_expr = render_checked_node_id(&root).expect("rendered structural identity");
                let root_lookup = format!(
                    "sv::CompositeDeclaration::new(lookup_composite_key(_context, {root_expr}, &[\"Chain0\"], {}AdmittedCompositeForm::Record, bounds, storage)?",
                    ["fsl_replay", "::"].concat()
                );
                let root_module = exact
                    .iter()
                    .find(|artifact| artifact.path.starts_with("src/composites_")
                        && artifact.contents.contains(&root_lookup))
                    .expect("an extra module reconstructs the genuine root declaration");
                let root_subject = format!(
                    "// Subject: {}",
                    crate::core::provenance::node_subject(&root).escape_debug()
                );
                assert!(
                    root_module
                        .contents
                        .lines()
                        .take_while(|line| !line.is_empty())
                        .any(|line| line == root_subject),
                    "the root's reconstruction module lacks its composite subject"
                );
                (exact, root, original_bytes)
            })
            .expect("small-stack worker starts")
            .join()
            .expect("deep generation fits 512 KiB stack");

        let scratch = crate::core::test_support::discover_scratch("oracle-equality-deep");
        std::fs::create_dir_all(scratch.join("src")).expect("scratch source directory");
        std::fs::create_dir_all(scratch.join("tests")).expect("scratch test directory");
        // The recompiling test drives the compiler, so it needs the execution owner.
        std::fs::write(
            scratch.join("Cargo.toml"),
            format!(
                "{}\n[dev-dependencies]\nfsl-foundation = {{ {} }}\n",
                equality_oracle_crate_manifest(COMPOSITE_EQUALITY_CRATE_NAME),
                crate::core::profile::FSL_FOUNDATION_DEPENDENCY_SOURCE
            ),
        )
        .expect("scratch manifest");
        std::fs::write(scratch.join("deep.native"), &original_source)
            .expect("retain exact original nominal source");
        std::fs::write(
            scratch.join("checked-package.json"),
            original_bytes.as_bytes(),
        )
        .expect("retain the authenticated original checked package");
        for artifact in &artifacts {
            std::fs::write(scratch.join(&artifact.path), &artifact.contents)
                .expect("generated source");
        }
        let test = r#"
mod generated {
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
#[test]
fn deep_matches_shallow() {
    let source = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/deep.native"));
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    // Live compile storage, which exceeds the emitted-output allowance for this fixture.
    let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 30);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.deep_compile"),
    );
    let admitted = fsl_replay::compile_admitted(
        fsl_replay::CompileRequest::new(
            fsl_replay::CompileUnit {
                source: fsl_replay::SourceIdentity::new("test", "deep.native"),
                package_name: "deep".to_owned(),
                path: "deep.native",
                bytes: source,
            },
            &fsl_replay::ModelPackageInput::new(),
            &fsl_replay::DependencyInput::default(),
            {
            let bytes = u64::try_from(source.len()).expect("finite retained source bytes");
            let tokens = bytes.checked_add(1).expect("finite byte-derived token allowance plus EOF");
            let nodes = (__RECORDS___u64).checked_mul(8).and_then(|n| n.checked_add(32))
                .expect("finite fixed-record grammar node allowance");
            fsl_replay::StageLimits::default()
                .with_named("emit.output_bytes", __OUTPUT_BYTES___u64)
                .and_then(|limits| limits.with_named("s1.input_bytes", bytes))
                .and_then(|limits| limits.with_named("s1.tokens", tokens))
                .and_then(|limits| limits.with_named("s1.nodes", nodes))
                .expect("public fixed-fixture intake settings")
            },
            fsl_replay::ReplayLimits::default().with_input_bytes(u64::try_from(source.len()).unwrap()),
        ),
        &exec,
    ).expect("same retained source must admit independently");
    assert_eq!(
        EXPECTED_PACKAGE_BYTES,
        Some(admitted.context().package_bytes()),
        "independent recompilation must reproduce the full original checked package"
    );
    std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
        let context = admitted.context();
        let key = |name: &str| context.composites().find(|declaration|
            declaration.qualified_name().iter().map(|part| part.as_str()).eq([name])
        ).expect("original source declaration").key().clone();
        let bounds = exact::Bounds::new(exact::ValueLimits {
            integer_bits: u64::MAX, decimal_digits: u64::MAX,
            scale_expansion: u64::MAX, text_input_bytes: u64::MAX,
            text_scalars: u64::MAX, normalized_scalars: u64::MAX,
            unit_edges: u64::MAX, value_occurrences: u64::MAX,
        }, exact::Cancel::new());
        let storage = exact::StorageBudget::new(exact::StorageClass::Retained, u64::MAX);
        let deep = environment_test0(Some(context), &bounds, &storage).expect("deep genuine prepared environment");
        let deep_value = deep.environment.record(key("Chain0"), vec![], &bounds, &storage).expect("absent optional field");
        let shallow_key = key("Shallow");
        let shallow = sv::TypeEnvironment::bounded(vec![sv::CompositeDeclaration::new(
            shallow_key.clone(), "Shallow", sv::CompositeShape::Record(vec![sv::FieldDeclaration::new(
                "next", exact::ValueType::Boolean, exact::Presence::Optional,
            )]),
        )], core::iter::empty::<sv::ObjectTypeDeclaration>(), sv::TypeEnvironmentLimits::default(), &bounds, &storage).expect("shallow environment");
        let shallow_value = shallow.record(shallow_key.clone(), vec![], &bounds, &storage).expect("absent optional field");
        let actual = oracle_test0(&deep, &deep_value, &deep_value, &bounds, &storage);
        let expected = shallow.check_equality(
            sv::EqualityOperator::Equal,
            sv::EqualityOperand::typed(exact::ValueType::Composite(shallow_key.clone())),
            sv::EqualityOperand::typed(exact::ValueType::Composite(shallow_key)),
            &filament_semantic_value::enumeration::EnumMemberIndex::default(),
            &bounds,
            &storage,
        ).expect("shallow equality").evaluate(&shallow, &shallow_value, &shallow_value, &bounds, &storage);
        assert_eq!(actual, expected);
        assert_eq!(actual, exact::Outcome::Completed(true));
    }).expect("runtime worker starts").join().expect("runtime fits 512 KiB");
}
}
"#;
        let test = test.replace("__RECORDS__", &RECORDS.to_string()).replace(
            "__OUTPUT_BYTES__",
            &record_chain_output_bytes(u64::try_from(RECORDS).unwrap()).to_string(),
        );
        std::fs::write(scratch.join("tests/deep.rs"), test).expect("deep agreement test");
        // Recompilation must use the same public owner cohort as generation. Cargo
        // adapts the scratch package entry while retaining those resolved dependencies.
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
            scratch.join("Cargo.lock"),
        )
        .expect("seed the generated fixture with the executing owner's cohort");
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "test",
                "--offline",
                "--quiet",
                "--test",
                "deep",
                "--",
                "--nocapture",
            ])
            .env(
                "CARGO_TARGET_DIR",
                concat!(env!("CARGO_MANIFEST_DIR"), "/target/generated-equality"),
            )
            .current_dir(&scratch)
            .output()
            .expect("generated crate test starts");
        std::fs::remove_dir_all(&scratch).expect("remove scratch crate");
        assert!(
            output.status.success(),
            "generated crate failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[trace("FR-018-AC-25", "TC-029")]
    #[test]
    fn tc_029_inline_collection_bound_is_searched_before_lookup() {
        let mut nodes = recursive_shape_nodes();
        // Inline bounds remain meaningful for set/bag forms. A sequence's bound is a separate
        // typed node, so giving it a second body reference would now be malformed first.
        nodes[3].semantic_form = "set".into();
        nodes[3].body = Some(CheckedTerm::Aggregate {
            members: vec![
                CheckedTerm::Reference {
                    target: recursive_node_id('f'),
                },
                CheckedTerm::Reference {
                    target: recursive_node_id('7'),
                },
            ],
            temporal_profile: None,
        });
        let graph: Graph<'_> = nodes.iter().map(|node| (&node.node_id, node)).collect();
        let mut at_limit = TypeClosure {
            searched_type_nodes: COMPOSITE_EQUALITY_MAX_TYPE_NODES - 2,
            ..TypeClosure::default()
        };
        assert_eq!(
            resolve_nominal_component(
                &graph,
                &BTreeMap::new(),
                &mut at_limit,
                &recursive_node_id('d')
            ),
            Err(CompositeEqualityRefusal::UnknownTypeNode {
                type_node_id: recursive_node_id('7'),
            })
        );
        assert_eq!(
            at_limit.searched_type_nodes,
            COMPOSITE_EQUALITY_MAX_TYPE_NODES
        );
        let mut over_limit = TypeClosure {
            searched_type_nodes: COMPOSITE_EQUALITY_MAX_TYPE_NODES - 1,
            ..TypeClosure::default()
        };
        assert_eq!(
            resolve_nominal_component(
                &graph,
                &BTreeMap::new(),
                &mut over_limit,
                &recursive_node_id('d')
            ),
            Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: COMPOSITE_EQUALITY_MAX_TYPE_NODES,
                consumed: COMPOSITE_EQUALITY_MAX_TYPE_NODES + 1,
            })
        );
    }

    #[trace("FR-018-AC-26", "FR-018-AC-27", "TC-029")]
    #[test]
    fn tc_029_recursive_list_and_tree_shapes_close_at_record_keys() {
        let nodes = recursive_shape_nodes();
        let list = resolve_shape(&nodes, &recursive_node_id('a')).expect("List closes");
        let list_key = recursive_owner_key("List");
        let CompositeShape::Record(list_fields) = list.composites[&list_key].shape() else {
            panic!("List is a record")
        };
        assert_eq!(list_fields.len(), 1);
        assert_eq!(list_fields[0].name(), "next");
        assert_eq!(list_fields[0].presence(), Presence::Optional);
        assert_eq!(list_fields[0].value_type(), &ValueType::Composite(list_key));

        let tree = resolve_shape(&nodes, &recursive_node_id('c')).expect("Tree closes");
        let tree_key = recursive_owner_key("Tree");
        let CompositeShape::Record(tree_fields) = tree.composites[&tree_key].shape() else {
            panic!("Tree is a record")
        };
        assert_eq!(tree_fields.len(), 1);
        assert_eq!(tree_fields[0].name(), "kids");
        assert_eq!(tree_fields[0].presence(), Presence::Required);
        let (bounds, storage) = reader_context();
        assert_eq!(
            tree_fields[0].value_type(),
            &ValueType::collection(
                CollectionType::new(
                    CollectionKind::Sequence,
                    ValueType::Composite(tree_key),
                    Some(CardinalityBound::new(0, 3).unwrap()),
                ),
                &bounds,
                &storage
            )
            .expect("owner-bounded tree collection")
        );
    }

    #[trace("FR-018-AC-26", "TC-029")]
    #[test]
    fn tc_029_optional_wrapper_malformed_shapes_refuse_without_affecting_tree() {
        for mutation in ["remove", "rename", "second", "non_option"] {
            let mut nodes = recursive_shape_nodes();
            let value = fixture_binding_value_mut(&mut fixture_members_mut(&mut nodes[0])[0]);
            let CheckedTerm::Aggregate {
                members: optional, ..
            } = value
            else {
                panic!("optional wrapper")
            };
            match mutation {
                "remove" => optional.clear(),
                "rename" => set_fixture_binding_name(&mut optional[0], "maybe"),
                "second" => {
                    let duplicate = optional[0].clone();
                    optional.push(duplicate);
                }
                "non_option" => {
                    *fixture_reference_mut(fixture_binding_value_mut(&mut optional[0])) =
                        recursive_node_id('f')
                }
                _ => unreachable!(),
            }
            assert_eq!(
                resolve_shape(&nodes, &recursive_node_id('a')).err(),
                Some(CompositeEqualityRefusal::MalformedComposite {
                    composite: recursive_node_id('a')
                }),
                "{mutation}"
            );
            assert!(
                resolve_shape(&nodes, &recursive_node_id('c')).is_ok(),
                "{mutation}: healthy Tree"
            );
        }
    }

    #[trace("FR-018-AC-26", "TC-029")]
    #[test]
    fn tc_029_direct_option_field_is_required_not_silently_optional() {
        let mut nodes = recursive_shape_nodes();
        *fixture_binding_value_mut(&mut fixture_members_mut(&mut nodes[0])[0]) =
            CheckedTerm::Reference {
                target: recursive_node_id('b'),
            };
        let closure =
            resolve_shape(&nodes, &recursive_node_id('a')).expect("direct option is valid");
        let key = recursive_owner_key("List");
        let CompositeShape::Record(fields) = closure.composites[&key].shape() else {
            panic!("List is a record")
        };
        assert_eq!(fields[0].presence(), Presence::Required);
        let (bounds, storage) = reader_context();
        assert_eq!(
            fields[0].value_type(),
            &ValueType::option(ValueType::Composite(key), &bounds, &storage)
                .expect("owner-bounded option")
        );
    }

    #[trace("FR-018-AC-27", "TC-029")]
    #[test]
    fn tc_029_sequence_bound_shape_mutants_refuse_without_affecting_list() {
        for mutation in [
            "non_sequence",
            "missing_min",
            "duplicate_max",
            "non_integer",
        ] {
            let mut nodes = recursive_shape_nodes();
            match mutation {
                "non_sequence" => nodes[4].semantic_type = recursive_node_id('f'),
                "missing_min" => {
                    fixture_members_mut(&mut nodes[4]).remove(0);
                }
                "duplicate_max" => {
                    let members = fixture_members_mut(&mut nodes[4]);
                    let duplicate = members[1].clone();
                    members.push(duplicate);
                }
                "non_integer" => {
                    let CheckedTerm::Literal { value_kind, .. } =
                        fixture_binding_value_mut(&mut fixture_members_mut(&mut nodes[4])[0])
                    else {
                        panic!("literal bound")
                    };
                    *value_kind = LiteralKind::Text;
                }
                _ => unreachable!(),
            }
            let expected = if mutation == "non_sequence" {
                CompositeEqualityRefusal::Unsupported {
                    unsupported_node_id: recursive_node_id('e'),
                    node_tag: "bounded_domain",
                }
            } else {
                CompositeEqualityRefusal::UnreadableBound {
                    bound: recursive_node_id('e'),
                }
            };
            assert_eq!(
                resolve_shape(&nodes, &recursive_node_id('c')).err(),
                Some(expected),
                "{mutation}"
            );
            assert!(
                resolve_shape(&nodes, &recursive_node_id('a')).is_ok(),
                "{mutation}: healthy List"
            );
        }
    }

    fn interval_of(lower: &str, upper: &str) -> IntegerInterval {
        read_integer_range(&[member("min", lower), member("max", upper)])
            .expect("checked integer interval")
    }

    fn member(name: &str, value: &str) -> CheckedTerm {
        CheckedTerm::Binding {
            binder: None,
            name: (name).into(),
            value: Box::new(CheckedTerm::Literal {
                type_id: node_id('1'),
                value_kind: LiteralKind::Integer,
                value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                    value
                ))
                .expect("checked json literal"),
            }),
        }
    }

    fn text_member(name: &str, value: &str) -> CheckedTerm {
        CheckedTerm::Binding {
            binder: None,
            name: (name).into(),
            value: Box::new(CheckedTerm::Literal {
                type_id: node_id('0'),
                value_kind: LiteralKind::Text,
                value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                    value
                ))
                .expect("checked json literal"),
            }),
        }
    }

    fn bare(kind: &str, value: &str) -> CheckedTerm {
        CheckedTerm::Literal {
            type_id: node_id('0'),
            value_kind: LiteralKind::from_wire(kind).expect("closed fixture kind"),
            value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                value
            ))
            .expect("checked json literal"),
        }
    }

    /// Private parser defense over binding-shaped members. Reordered integer/collection
    /// inputs here are not public reader-admitted generator inputs; intake controls are separate.
    #[trace("FR-018-AC-14", "TC-029")]
    #[test]
    fn tc_029_bound_members_are_read_from_named_bindings() {
        assert_eq!(
            read_integer_range(&[member("max", "5"), member("min", "-5")]),
            Some(interval_of("-5", "5"))
        );
        assert!(read_decimal_range(&[
            member("coefficient_min", "-100"),
            member("coefficient_max", "100"),
            member("scale_min", "0"),
            member("scale_max", "2"),
            text_member("rounding", "nearest-even"),
        ])
        .is_some());
        assert!(read_text_bounds(&[
            member("min", "0"),
            member("max", "16"),
            text_member("text_profile", "nfc"),
        ])
        .is_some());
        assert_eq!(
            bound_members(
                &[member("min", "0"), member("max", "8")],
                COLLECTION_BOUNDS_MEMBERS
            )
            .map(|[minimum, maximum]| (literal_count(minimum), literal_count(maximum))),
            Some((Some(0), Some(8)))
        );
    }

    /// Private parser defense refuses bare members without weakening the reader boundary.
    /// Integer/collection malformed shapes are already excluded before public generation.
    #[trace("FR-018-AC-14", "TC-029")]
    #[test]
    fn tc_029_bare_literal_bound_members_are_refused() {
        assert_eq!(
            read_integer_range(&[bare("integer", "-5"), bare("integer", "5")]),
            None
        );
        assert_eq!(
            read_decimal_range(&[
                member("coefficient_min", "-100"),
                member("coefficient_max", "100"),
                member("scale_min", "0"),
                member("scale_max", "2"),
                bare("text", "nearest-even"),
            ]),
            None,
            "a bare `rounding` member"
        );
        assert_eq!(
            read_text_bounds(&[member("min", "0"), member("max", "16"), bare("text", "nfc"),]),
            None,
            "a bare `text_profile` member"
        );
        assert_eq!(
            read_text_bounds(&[
                bare("integer", "0"),
                bare("integer", "16"),
                text_member("text_profile", "nfc"),
            ]),
            None,
            "bare text-bounds `min`/`max` members"
        );
        assert_eq!(
            bound_members(
                &[bare("integer", "0"), bare("integer", "8")],
                COLLECTION_BOUNDS_MEMBERS
            )
            .map(|_| ()),
            None
        );
        // A wrong name is refused as well as a wrong shape.
        assert_eq!(
            read_decimal_range(&[
                member("coefficient_min", "-100"),
                member("coefficient_max", "100"),
                member("scale_min", "0"),
                member("scale_max", "2"),
                text_member("mode", "nearest-even"),
            ]),
            None
        );
    }

    fn quantity() -> ValueType {
        let (bounds, storage) = reader_context();
        ValueType::Quantity(
            filament_semantic_value::unit::compound_unit_id(
                core::iter::empty::<(&exact::NodeKey, &exact::Integer)>(),
                filament_semantic_value::semantic_node::IDENTITY_LIMITS,
                &bounds,
                &storage,
            )
            .expect("bounded compound unit")
            .expect("the actual owner's empty compound unit is dimensionless"),
        )
    }

    fn reference() -> ValueType {
        let (bounds, storage) = reader_context();
        let original = exact::OriginalDeclarationKey::construct(
            "test".to_owned(),
            "reference".to_owned(),
            &bounds,
            &storage,
        )
        .expect("bounded original declaration");
        ValueType::Reference(
            exact::EffectiveId::construct(None, original, &bounds, &storage)
                .expect("bounded effective identity"),
        )
    }

    fn node_id(digit: char) -> CheckedNodeId {
        CheckedNodeId {
            package: "test".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                digit.to_string().into(),
            )],
            ordinal: 0,
        }
    }

    fn source_identity() -> ContractSourceV1 {
        ContractSourceV1 {
            name: "test".into(),
            lock: recursive_fixture().0.lock().clone(),
        }
    }

    /// A generated claim for the expression node `node`, as the item loop records it before
    /// rendering.
    fn generated_claim(node: char) -> CompositeEqualityClaim {
        CompositeEqualityClaim {
            node_id: node_id(node),
            operation: CompositeOperationClaim {
                identity: "equality.equal".to_owned(),
                provenance: CompositeOperationProvenance::CallerDeclared {
                    blocked_on: UpstreamBlocker::OperationIdentityNotConsumed,
                },
            },
            result: ClaimDisposition::Generated(Box::new(GeneratedCompositeEqualityClaim {
                environment_symbol: String::new(),
                oracle_symbol: String::new(),
                contract_package_identity: source_identity(),
                node_id: node_id(node),
                semantic_type: node_id('c'),
                source_map: Vec::new(),
                claims: Vec::new(),
                bounds: Vec::new(),
                dependencies: Vec::new(),
                descriptor: RecordedDescriptor {
                    operator: EqualityOperatorKind::Equal,
                    left_source_type: node_id('d'),
                    left_conversion_target: None,
                    right_source_type: node_id('d'),
                    right_conversion_target: None,
                },
                declaration_keys: Vec::new(),
                declaration_runtime_keys: Vec::new(),
                declaration_closure: Vec::new(),
                operand_types: RecordedOperandTypes {
                    left: closure::RecordedType::Boolean,
                    right: closure::RecordedType::Boolean,
                },
                schedule: RecordedSchedule::Plan,
            })),
        }
    }

    #[test]
    fn generated_claim_serializes_package_and_requested_id_without_node_ir_id() {
        let claim = generated_claim('8');
        let ClaimDisposition::Generated(generated) = &claim.result else {
            panic!("fixture must generate");
        };
        let value = serde_json::to_value(generated).expect("generated claim serializes");
        assert_eq!(
            value["contract_package_identity"],
            serde_json::json!(source_identity())
        );
        assert_eq!(value["node_id"], serde_json::json!(claim.node_id));
        assert_eq!(value["bounds"], serde_json::json!([]));
        assert_eq!(value["dependencies"], serde_json::json!([]));
        assert!(value.get("ir_id").is_none());
    }

    fn rendered_item() -> RenderedItem {
        RenderedItem {
            union_seals: String::new(),
            requires_context: false,
            composites: Vec::new(),
            left_source: "exact::ValueType::Integer".to_owned(),
            left_target: None,
            right_source: "exact::ValueType::Integer".to_owned(),
            right_target: None,
        }
    }

    /// `render_value_type` returns the typed error for `ValueType::Quantity` and for
    /// `ValueType::Reference`, directly, nested in an option, and inside a composite declaration
    /// (the second call site, beside an operand's own types). It does not panic.
    #[trace("FR-018-AC-18", "TC-029")]
    #[test]
    fn tc_029_ac18_render_value_type_refuses_quantity_and_reference_with_a_typed_error() {
        for (value_type, family) in [(quantity(), "quantity"), (reference(), "reference")] {
            let expected = Err(RenderError::UnsupportedValueType { family });
            assert_eq!(
                render_value_type(&value_type, &[], &BTreeMap::new()),
                expected
            );
            let (bounds, storage) = reader_context();
            let nested = ValueType::option(
                value_type
                    .checked_copy(&bounds, &storage)
                    .expect("owner-bounded descriptor copy"),
                &bounds,
                &storage,
            )
            .expect("owner-bounded option descriptor");
            assert_eq!(
                render_value_type(&nested, &[], &BTreeMap::new()),
                expected,
                "{family} nested in an option"
            );
            let declaration = CompositeDeclaration::new(
                recursive_owner_key("List"),
                "D",
                CompositeShape::Tuple(vec![ValueType::Integer, value_type]),
            );
            assert_eq!(
                render_composite_declaration(&declaration, &[], &BTreeMap::new()),
                expected,
                "{family} in a composite declaration"
            );
        }
    }

    /// The item boundary turns `RenderError::UnsupportedValueType` into the per-item refusal,
    /// naming the family and the item's expression node, renders no code for it, and leaves a
    /// sibling's claim unchanged; `RenderError::Generation` still fails the whole call, with the
    /// carried error, and touches no claim.
    #[trace("FR-018-AC-18", "TC-029")]
    #[test]
    fn tc_029_ac18_the_item_boundary_refuses_the_item_and_fails_the_call_on_a_generation_error() {
        for family in ["quantity", "reference"] {
            let mut item = generated_claim('1');
            let settled =
                settle_render(&mut item, Err(RenderError::UnsupportedValueType { family }));
            assert!(
                matches!(settled, Ok(None)),
                "no code is rendered for the item"
            );
            assert_eq!(
                item.result,
                ClaimDisposition::Refused {
                    refusal: CompositeEqualityRefusal::Unsupported {
                        unsupported_node_id: node_id('1'),
                        node_tag: family,
                    }
                }
            );
        }

        let mut item = generated_claim('1');
        let error = OracleGenerationError::UnknownRuntimeVariant {
            enum_name: "CollectionKind",
        };
        assert_eq!(
            settle_render(&mut item, Err(RenderError::Generation(error.clone()))).err(),
            Some(error)
        );
        assert_eq!(
            item,
            generated_claim('1'),
            "a whole-call failure refuses no item"
        );

        let mut item = generated_claim('1');
        assert!(matches!(
            settle_render(&mut item, Ok(rendered_item())),
            Ok(Some(_))
        ));
        assert_eq!(
            item,
            generated_claim('1'),
            "a rendered item stays generated"
        );
    }

    fn request(node: char) -> CompositeEqualityItem {
        CompositeEqualityItem {
            node_id: node_id(node),
            operator: EqualityOperatorKind::Equal,
            left: EqualityOperandDescriptor::typed(node_id('d')),
            right: EqualityOperandDescriptor::typed(node_id('d')),
        }
    }

    /// Run [`render_and_emit`] over two items, `1` then `2`, sharing one operator stem; an item
    /// whose flag is true fails to render with `error`.
    fn emit_two(
        fails: [bool; 2],
        error: RenderError,
    ) -> (
        Result<(), OracleGenerationError>,
        Vec<CompositeEqualityClaim>,
        String,
    ) {
        let requests = [request('1'), request('2')];
        let mut claims = vec![generated_claim('1'), generated_claim('2')];
        let admitted = compile_test(
            fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "render-boundary.native"),
                package_name: "render-boundary".to_owned(),
                path: "render-boundary.native",
                bytes: b"language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\ndimension Length;\nunit m : Length = rational(1, 1);\nfunction same using v(a: Quantity<m>, b: Quantity<m>): Boolean pure { a = b }\n",
            },
            &fsl_model_intake::ModelPackageInput::new(), &fsl_replay_spine::spine::DependencyInput::default(), fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
        )).expect("the render boundary has a genuine owner-admitted quantity unit");
        let package = admitted.context().package_name().as_str();
        for claim in &mut claims {
            let ClaimDisposition::Generated(claim) = &mut claim.result else {
                panic!("the fixture starts generated");
            };
            claim.contract_package_identity.name = package.into();
        }
        let unit = admitted
            .context()
            .units()
            .next()
            .expect("original metre unit")
            .id();
        let (bounds, storage) = reader_context();
        let environment = TypeEnvironment::bounded(
            Vec::new(),
            Vec::new(),
            sv::TypeEnvironmentLimits::default(),
            &bounds,
            &storage,
        )
        .expect("bounded scalar environment")
        .with_units(
            admitted
                .context()
                .unit_table()
                .checked_copy(&bounds, &storage)
                .expect("bounded unit table copy"),
        );
        let pending = requests
            .iter()
            .zip(fails)
            .enumerate()
            .map(|(position, (item, fails))| {
                let unsupported_quantity = fails
                    && matches!(
                        error,
                        RenderError::UnsupportedValueType { family: "quantity" }
                    );
                let value_type = if unsupported_quantity {
                    ValueType::Quantity(unit.clone())
                } else {
                    ValueType::Integer
                };
                let left_type = value_type
                    .checked_copy(&bounds, &storage)
                    .expect("left bounded type copy");
                let right_type = value_type
                    .checked_copy(&bounds, &storage)
                    .expect("right bounded type copy");
                let checked = environment
                    .check_equality(
                        item.operator.to_runtime(),
                        EqualityOperand::typed(left_type),
                        EqualityOperand::typed(right_type),
                        &filament_semantic_value::enumeration::EnumMemberIndex::default(),
                        &bounds,
                        &storage,
                    )
                    .expect("the owner admits this equality plan before rendering");
                let prepared = CheckedItem {
                    checked,
                    left_source: value_type
                        .checked_copy(&bounds, &storage)
                        .expect("bounded retained type copy"),
                    right_source: value_type,
                    left_target: None,
                    right_target: None,
                    composites: Vec::new(),
                    declaration_keys: Vec::new(),
                    enums: Vec::new(),
                    composite_bindings: BTreeMap::new(),
                };
                (
                    position,
                    DescriptorKey::of(item),
                    item,
                    (fails, unsupported_quantity, prepared),
                )
            })
            .collect();
        let mut source = SourceBuilder {
            expected_package: Some(package.into()),
            ..SourceBuilder::default()
        };
        let result = render_and_emit(
            &mut claims,
            &mut source,
            pending,
            |(fails, unsupported_quantity, checked)| {
                // Quantity's actual render error follows a valid owner-checked plan.
                // The whole-call generation error remains a deliberate boundary injection.
                let rendered = render_item(checked)?;
                if *fails {
                    assert!(
                        !unsupported_quantity,
                        "the actual quantity renderer must already refuse"
                    );
                    Err(error.clone())
                } else {
                    Ok(rendered)
                }
            },
        );
        (result, claims, test_source(source))
    }

    fn symbols(claim: &CompositeEqualityClaim) -> Option<(&str, &str)> {
        match &claim.result {
            ClaimDisposition::Generated(generated) => Some((
                generated.environment_symbol.as_str(),
                generated.oracle_symbol.as_str(),
            )),
            ClaimDisposition::Refused { .. } => None,
        }
    }

    fn unsupported(
        node: char,
        family: &'static str,
    ) -> ClaimDisposition<GeneratedCompositeEqualityClaim, CompositeEqualityRefusal> {
        ClaimDisposition::Refused {
            refusal: CompositeEqualityRefusal::Unsupported {
                unsupported_node_id: node_id(node),
                node_tag: family,
            },
        }
    }

    /// An item that fails to render is refused on its own claim, emits no code, and leaves its
    /// sibling's claim and symbols unchanged, whichever of the two fails; the sibling keeps the
    /// bare stem the refused item would otherwise have shared. A whole-call render error aborts.
    #[trace("FR-018-AC-18", "TC-029")]
    #[test]
    fn tc_029_ac18_a_render_failure_refuses_only_its_item_and_never_renames_a_sibling() {
        let quantity = RenderError::UnsupportedValueType { family: "quantity" };

        // Both render: the stem is shared, so the two are numbered in key order.
        let (result, claims, lib) = emit_two([false, false], quantity.clone());
        assert_eq!(result, Ok(()));
        assert_eq!(
            symbols(&claims[0]),
            Some(("environment_equality_equal_1", "oracle_equality_equal_1"))
        );
        assert_eq!(
            symbols(&claims[1]),
            Some(("environment_equality_equal_2", "oracle_equality_equal_2"))
        );
        assert_eq!(lib.matches("pub fn environment_").count(), 2);

        // The second fails: the first is untouched in claim, and holds the bare stem.
        let (result, claims, lib) = emit_two([false, true], quantity.clone());
        assert_eq!(result, Ok(()));
        assert_eq!(
            symbols(&claims[0]),
            Some(("environment_equality_equal", "oracle_equality_equal"))
        );
        assert_eq!(claims[1].result, unsupported('2', "quantity"));
        assert_eq!(claims[1].node_id, node_id('2'));
        assert_eq!(lib.matches("pub fn environment_").count(), 1);

        // The first fails: the second is the one that survives, under the bare stem.
        let (result, claims, lib) = emit_two([true, false], quantity.clone());
        assert_eq!(result, Ok(()));
        assert_eq!(claims[0].result, unsupported('1', "quantity"));
        assert_eq!(
            symbols(&claims[1]),
            Some(("environment_equality_equal", "oracle_equality_equal"))
        );
        assert_eq!(lib.matches("pub fn environment_").count(), 1);

        // Neither renders: both are refused, with no code.
        let (result, claims, lib) = emit_two([true, true], quantity);
        assert_eq!(result, Ok(()));
        assert_eq!(claims[0].result, unsupported('1', "quantity"));
        assert_eq!(claims[1].result, unsupported('2', "quantity"));
        assert_eq!(lib.matches("pub fn environment_").count(), 0);

        // A whole-call error aborts the call, however the other item fares.
        let error = OracleGenerationError::UnknownRuntimeVariant {
            enum_name: "TextProfile",
        };
        let (result, _, _) = emit_two([false, true], RenderError::Generation(error.clone()));
        assert_eq!(result, Err(error));
    }
}
