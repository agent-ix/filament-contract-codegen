//! The harness and identity record types of a generated Kani obligation.
//!
//! The generators build these records and the runner, the witness join and the replay read
//! them, so they live below both: a harness is run from its identity and its source text, and
//! no reader imports a generator.

use std::{num::NonZeroU64, time::Duration};

use filament_canonical::FixedShape;
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrence, ClauseRef, ContractSourceV1, DependencyIdentity, SourceSpan,
};
use ix_trace_rs::implements;
use serde::{ser::SerializeStruct, Deserialize, Serialize};

use fsl_package::ObligationIdentity;

use crate::{
    core::artifact::Artifact,
    core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol},
    core::requirement::{RequirementGuard, RequirementOccurrence},
    kani::abi::{KaniBindingRole, KaniIntegerBounds, KaniPrimitiveType, KaniSolver, KaniUnwind},
    kani::census::{ProofDependencyEdge, ProofExecutionState, ProofReadiness},
};

/// Contract IR's admitted identity for Boolean implication.
pub const BOOLEAN_IMPLIES_IDENTITY: &str = "filament.op.boolean.implies";

/// Resource ceilings bound into a proof identity (FR-028).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProofCeilings {
    /// Maximum aggregate resident memory of the backend tree, in bytes.
    pub memory_bytes: NonZeroU64,
    /// Maximum duration of one harness run.
    pub wall_clock: Duration,
}

/// The inclusive domain of one symbolic argument, recorded in execution evidence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "domain", rename_all = "snake_case")]
pub enum SymbolicBounds {
    /// Both Boolean values.
    Boolean,
    /// The inclusive integer range drawn by the harness.
    Integer {
        /// Inclusive lower bound.
        minimum: i64,
        /// Inclusive upper bound.
        maximum: i64,
    },
    /// Ordered symbolic collection with inclusive cardinality and element domains.
    Sequence {
        /// Inclusive minimum number of active elements.
        minimum_length: i64,
        /// Inclusive maximum number of active elements.
        maximum_length: i64,
        /// Domain of every active element.
        element: Box<Self>,
    },
}

/// One argument's identity and the symbolic bounds the run used.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolicArgumentBounds {
    /// Identifier of the symbolic argument.
    pub identifier: String,
    /// Its recorded domain.
    pub bounds: SymbolicBounds,
}

/// The contract role of one obligation.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, FixedShape)]
#[serde(rename_all = "snake_case")]
pub enum ObligationKind {
    /// Lowered to a `kani::proof` that the precondition is total and satisfiable in bounds.
    Precondition,
    /// Lowered to a `kani::ensures` checked by `kani::proof_for_contract`.
    Postcondition,
    /// Asserts the admitted invariant over its declared state domain without a subject call.
    Invariant,
    /// Asserts a checked Boolean expression over every declared parameter assignment.
    ValueClause,
    /// A frame's effects; generated from its operation's `state_clause` by
    /// [`generate_state_frame_obligations`](crate::kani::generate::frame::generate_state_frame_obligations),
    /// never by the clause renderer.
    Frame,
}

/// One primitive argument or result position of a harness's subject ABI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObligationBinding {
    /// Generated identifier.
    pub identifier: String,
    /// Argument or result.
    pub role: KaniBindingRole,
    /// Rust primitive.
    pub primitive_type: KaniPrimitiveType,
    /// IR integer bounds; the only source of a symbolic assumption.
    pub integer_bounds: Option<KaniIntegerBounds>,
    /// Every IR dependency bound to this position.
    pub dependencies: Vec<DependencyIdentity>,
}

/// One clause oracle embedded in a harness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedOracle {
    /// The clause.
    pub clause: ClauseRef,
    /// Its contract role.
    pub kind: ObligationKind,
    /// Oracle function symbol.
    pub symbol: String,
}

/// What a generated harness proves and how it is run.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaniObligationIdentity {
    /// Request resource ceilings the backend must run under.
    pub ceilings: ProofCeilings,
    /// Contract role.
    pub kind: ObligationKind,
    /// The obligation's clause.
    pub clause: ClauseRef,
    /// Its FSL source span.
    pub source_span: SourceSpan,
    /// The obligation's oracle followed by every assumed precondition's oracle.
    pub oracles: Vec<EmbeddedOracle>,
    /// Harness module symbol.
    pub module_symbol: ModuleSymbol,
    /// Proof function symbol.
    pub harness_symbol: HarnessSymbol,
    /// Contract function symbol, for postcondition and invariant harnesses.
    pub contract_symbol: Option<String>,
    /// Customer subject, for postcondition and invariant harnesses.
    pub subject_path: Option<String>,
    /// Symbolic arguments, ascending by identifier.
    pub arguments: Vec<ObligationBinding>,
    /// Subject results, ascending by identifier.
    pub results: Vec<ObligationBinding>,
    /// Solver.
    pub solver: KaniSolver,
    /// Loop unwind bound.
    pub unwind: KaniUnwind,
    /// Every flag passed after `cargo kani`.
    pub options: Vec<String>,
    /// The witness vector: the proof vector with `-Z concrete-playback` before `--harness` and
    /// `--concrete-playback print` last.
    pub witness_options: Vec<String>,
}

/// One generated harness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaniObligationHarness {
    /// Identity.
    pub identity: KaniObligationIdentity,
    /// Self-contained Rust source.
    pub rust: Artifact,
    /// JSON record of the identity and the Rust source path: the persisted obligation schema a
    /// witness is decoded against.
    pub record: Artifact,
}

/// The validated dependency census of a generated proof and the facts derived from it before
/// any backend run, held together so a renderer carries them without naming the census.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProofDependencySnapshot {
    /// Validated declared dependencies, sorted by proof identity.
    dependencies: Vec<ProofDependencyEdge>,
    /// Readiness derived from the declared dependencies.
    readiness: ProofReadiness,
    /// Generation records no backend execution.
    proof_execution_state: ProofExecutionState,
}

impl ProofDependencySnapshot {
    /// The validated declared dependencies, sorted by proof identity.
    pub fn dependencies(&self) -> &[ProofDependencyEdge] {
        &self.dependencies
    }

    /// The readiness derived from the declared dependencies.
    pub fn readiness(&self) -> ProofReadiness {
        self.readiness
    }

    /// The execution state recorded at generation.
    pub fn proof_execution_state(&self) -> ProofExecutionState {
        self.proof_execution_state
    }

    /// The snapshot of a proof with these dependencies that no backend has run.
    pub fn not_run(dependencies: Vec<ProofDependencyEdge>) -> Self {
        let readiness = crate::kani::census::dependency_readiness(&dependencies);
        Self {
            dependencies,
            readiness,
            proof_execution_state: ProofExecutionState::NotRun,
        }
    }
}

impl Default for ProofDependencySnapshot {
    fn default() -> Self {
        Self::not_run(Vec::new())
    }
}

/// One admitted V2 clause and the execution facts of its generated harness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V2ClauseObligationIdentity {
    /// Validated declared dependencies, sorted by proof identity.
    pub dependencies: Vec<ProofDependencyEdge>,
    /// Readiness derived from the declared dependencies.
    pub readiness: ProofReadiness,
    /// Generation records no backend execution.
    pub proof_execution_state: ProofExecutionState,
    /// Selected integer ABI; absent on the general route.
    #[serde(skip_serializing_if = "ScalarIntegerRepresentation::is_general")]
    pub integer_representation: ScalarIntegerRepresentation,
    /// Checked native capacity decisions, when selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_integer_selection: Option<crate::core::native_integer::NativeIntegerSelection>,
    /// Backend resource ceilings.
    pub ceilings: ProofCeilings,
    /// Admitted package identity.
    pub package: ContractSourceV1,
    /// Selected state-clause node.
    pub clause: CheckedNodeId,
    /// Exact selected collection and bound totality check for a collection precondition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_precondition: Option<CollectionPreconditionIdentity>,
    /// Whole admitted object state and typed operation ABI for a collection clause.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_operation: Option<CollectionOperationIdentity>,
    /// Bound operation checked by this invariant preservation harness.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preservation_operation: Option<InvariantPreservationOperation>,
    /// Exact selected pre-state constraint for invariant preservation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preservation_constraint: Option<InvariantPreservationConstraint>,
    /// Selected expression and parameter population for a value-clause proof.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_clause: Option<ValueClauseScope>,
    /// Contract role read from the checked node.
    pub kind: ObligationKind,
    /// Same-anchor preconditions the harness assumes as its `requires`, in checked order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<CheckedNodeId>,
    /// Embedded oracle symbol.
    pub oracle_symbol: String,
    /// Caller-selected subject path recorded for harness identity even when this role has no call.
    pub subject_path: String,
    /// Symbolic parameter and admitted bounds.
    pub arguments: Vec<ScalarObligationArgument>,
    /// Parameters represented by a group of physical draws or a member index.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub argument_groups: Vec<V2ClauseArgumentGroup>,
    /// Physical Boolean draws, retained when a clause has typed argument groups.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boolean_draws: Vec<String>,
    /// Drawn model state fields, separate from operation parameters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub state_fields: Vec<V2ClauseStateField>,
    /// Generated Rust module.
    pub module_symbol: ModuleSymbol,
    /// Generated proof function.
    pub harness_symbol: HarnessSymbol,
    /// Backend solver.
    pub solver: KaniSolver,
    /// Loop unwind.
    pub unwind: KaniUnwind,
    /// Exact backend options.
    pub options: Vec<String>,
    /// The witness vector: the proof vector with `-Z concrete-playback` before `--harness` and
    /// `--concrete-playback print` last.
    pub witness_options: Vec<String>,
}

/// How physical Kani draws reconstruct one admitted clause argument.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum V2ClauseArgumentGroup {
    /// One presence draw and a bounded scalar, record or tuple payload.
    Option {
        /// Original checked parameter name.
        parameter: String,
        /// Physical Boolean identifier.
        presence: String,
        /// Original structural record identity, or no declaration for a scalar payload.
        record: Option<CheckedNodeId>,
        /// Original structural tuple identity, or no declaration for a scalar or record payload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tuple: Option<CheckedNodeId>,
        /// Payload draws in declaration order when this is a record.
        payload: Vec<V2ClauseOptionLeaf>,
        /// Whether every absent payload draw is fixed to integer zero or Boolean false.
        canonical_absent: bool,
    },
    /// A nullary union parameter represented by an inclusive member index.
    Union {
        /// Original checked parameter name.
        parameter: String,
        /// Physical i64 identifier.
        draw: String,
        /// Original structural union declaration.
        declaration: CheckedNodeId,
        /// Case names in authored declaration order.
        members: Vec<String>,
        /// Checked source parameter that owns this union, when retained by a payload layout.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parameter_node_id: Option<CheckedNodeId>,
        /// Zero-based position in the checked operation's authored parameter signature.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parameter_slot: Option<usize>,
        /// Fixed member/component draws. Omitted for legacy nullary unions to preserve their
        /// serialized identity bytes and tag-only playback contract.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payloads: Option<Vec<V2ClauseUnionPayloadMember>>,
    },
}

/// One member's fixed payload slots in checked component order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V2ClauseUnionPayloadMember {
    /// Case label in authored declaration order.
    pub member: String,
    /// Payload components in checked member order.
    pub components: Vec<V2ClauseUnionPayloadComponent>,
}

/// One physical scalar draw that is active only for its owning union member.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V2ClauseUnionPayloadComponent {
    /// Zero-based component in the checked member payload.
    pub component: usize,
    /// Physical Boolean or integer identifier.
    pub draw: String,
    /// Active member's admitted scalar domain.
    pub domain: SymbolicBounds,
}

/// One payload draw of a clause Option.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V2ClauseOptionLeaf {
    /// Empty for a scalar payload, the field name for a record, or the decimal position for a tuple.
    pub path: String,
    /// Physical Boolean or integer identifier.
    pub draw: String,
    /// Active payload domain when the option is present.
    pub domain: SymbolicBounds,
}

/// Checked operation identity within a retained invariant item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvariantPreservationOperation {
    /// Operation name in checked model order.
    pub name: String,
    /// Checked node of its operation frame.
    pub frame: CheckedNodeId,
    /// Structural operation anchor used in preservation replay.
    pub anchor: fsl_foundation::node_wire::WireNodeId,
    /// The literal assertion that identifies the selected invariant's counterexample.
    pub assertion: String,
}

/// Exact state-constraint occurrence included in a preservation obligation's identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvariantPreservationConstraint {
    /// Checked clause node.
    pub node: CheckedNodeId,
    /// Exact source occurrence of the selected constraint.
    pub occurrence: CheckedOccurrence,
    /// Exact assertion message emitted when evaluating this constraint is undefined pre-call.
    pub undefined_assertion: String,
}

/// One user-program fact assumed by a bounded-code proof, keyed to checked provenance.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KaniAssumption {
    /// FR-331 effective range for one checked operation input slot.
    EffectiveRange {
        /// Canonical checked operation identity.
        operation_identity: String,
        /// Zero-based position in the checked operation signature, absent for a receiver field.
        parameter_ordinal: Option<u32>,
        /// Checked declaring object for receiver-field entries; absent for parameters.
        declaring_node_id: Option<CheckedNodeId>,
        /// Checked structural member path; empty for a scalar parameter or whole receiver field.
        member_path: Vec<String>,
        /// Inclusive lower bound.
        lower: i64,
        /// Inclusive upper bound.
        upper: i64,
    },
    /// FR-331 authored precondition at its original checked occurrence.
    AuthoredPrecondition {
        /// Canonical checked operation identity.
        operation_identity: String,
        /// Original checked expression occurrence.
        occurrence: CheckedOccurrence,
    },
    /// FR-331 selected state-constraint scope entry.
    StateConstraint {
        /// Exact selector occurrence chosen by the checked claim.
        selector: CheckedOccurrence,
    },
    /// FR-196 receiver or argument type invariant, a rule-defined premise.
    TypeInvariant {
        /// Canonical checked operation identity.
        operation_identity: String,
        /// Checked occurrence of the type invariant.
        occurrence: CheckedOccurrence,
        /// Parameter ordinal when this is an argument type invariant.
        parameter_ordinal: Option<u32>,
        /// Member path when the invariant covers one structural input member.
        member_path: Vec<String>,
        /// Receiver object selected by a preservation premise, when applicable.
        #[serde(skip_serializing_if = "Option::is_none")]
        object: Option<InvariantPreservationObject>,
    },
    /// FR-485 premise 3 / FR-196-AC-7 context invariant in the pre-state.
    ContextInvariant {
        /// Canonical checked operation identity.
        operation_identity: String,
        /// Exact checked invariant clause that supplies this context premise.
        node_id: CheckedNodeId,
        /// Checked occurrence of the admitted invariant.
        occurrence: CheckedOccurrence,
        /// Which symbolic context object this premise constrains.
        object: InvariantPreservationObject,
    },
}

/// Assumptions available to a linked proof consumer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "availability", content = "entries", rename_all = "snake_case")]
pub enum KaniAssumptionList {
    /// Every rendered assumption has exactly one typed entry in emitter order.
    Entries(Vec<KaniAssumption>),
    /// The harness family is outside the bounded-code slice.
    NoAssumptionList,
}

/// The scope of an exhaustive checked value-clause proof.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueClauseScope {
    /// Source callable that owns the selected body.
    pub declaration: CheckedNodeId,
    /// Original checked occurrence of the expression.
    pub occurrence: RequirementOccurrence,
    /// Symbolic ranges in the callable's declaration order.
    pub parameters: Vec<SymbolicArgumentBounds>,
    /// Nullary union parameter names and the members corresponding to their integer indices.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub union_members: std::collections::BTreeMap<String, Vec<String>>,
    /// What the proof covers.
    pub meaning: &'static str,
}

/// The source-backed collection field and assertion that make a precondition proof nonvacuous.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionPreconditionIdentity {
    /// The admitted collection's complete typed symbolic identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionObligationIdentity>,
    /// Unique one-based line of the Boolean-completion assertion in generated Rust.
    pub totality_assertion_line: u32,
}

/// One exact-value state slot in checked model declaration order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionObjectFieldIdentity {
    /// The actual declaring model node, including inherited fields.
    pub declaring_node_id: CheckedNodeId,
    /// Authored field name within that declaration.
    pub field_name: String,
    /// Collision-safe generated state slot.
    pub slot: String,
    /// Complete symbolic domain without a caller-selected substitute bound.
    pub bounds: SymbolicBounds,
    /// Ordering and uniqueness for a collection-valued field.
    pub collection_kind: Option<CollectionKindIdentity>,
    /// Collection kinds inside the outer field, in order from the outer element to the leaf.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nested_kinds: Vec<CollectionKindIdentity>,
}

/// One supported primitive operation parameter or result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionOperationValueIdentity {
    /// Admitted parameter node identity.
    pub node_id: CheckedNodeId,
    /// Admitted type identity.
    pub type_id: CheckedNodeId,
    /// Authored parameter name.
    pub name: String,
    /// Collision-safe generated Rust binding.
    pub binding: String,
    /// Both Boolean values or the inclusive checked integer interval.
    pub domain: CollectionElementIdentity,
}

/// Checked generator meaning of a whole-object collection condition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionOperationConditionIdentity {
    /// A validated scalar expression over bound exact fields and primitive parameters.
    Scalar {
        /// The validated generated expression, including every scalar literal and read side.
        expression: String,
    },
    /// A checked Boolean expression that evaluates bounded collection operations.
    Expression {
        /// Authored root retained for proof provenance.
        node_id: CheckedNodeId,
        /// Rust expression returning a Boolean or propagating undefined evaluation.
        expression: String,
        /// Largest single traversal over an admitted operand.
        maximum_iterations: u64,
        /// Upper bound on retained value slots in the lowered expression.
        value_slots: u64,
    },
    /// A checked collection predicate over one declaration-order field slot.
    Quantifier {
        /// Index of the exact state field in the operation context.
        field: usize,
        /// Admitted forall or exists identity.
        operation: String,
        /// Checked element predicate.
        predicate: CollectionPredicateIdentity,
    },
    /// The complete conjunction in authored operand order.
    And(Box<Self>, Box<Self>),
}

/// Complete whole-object operation context of a collection-clause harness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionOperationIdentity {
    /// Exact admitted quantifier whose body is asserted or checked for totality.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantifier_id: Option<CheckedNodeId>,
    /// Exact admitted projection selecting the collection field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_id: Option<CheckedNodeId>,
    /// Exact admitted predicate node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub predicate_id: Option<CheckedNodeId>,
    /// Checked predicate meaning retained by the generated oracle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub predicate: Option<CollectionPredicateIdentity>,
    /// Admitted operation anchor shared by sibling clauses.
    pub anchor_id: CheckedNodeId,
    /// Every admitted object field in checked declaration order.
    pub fields: Vec<CollectionObjectFieldIdentity>,
    /// Index of the clause's selected collection in `fields`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_field: Option<usize>,
    /// Operation parameters in the FR-025 subject-call order.
    pub parameters: Vec<CollectionOperationValueIdentity>,
    /// Declared result, or absence for a unit-returning subject.
    pub result: Option<CollectionOperationValueIdentity>,
    /// Every same-anchor precondition assumed before a postcondition subject call.
    pub preconditions: Vec<CheckedNodeId>,
    /// Complete authored condition, including supported non-quantifier conjuncts.
    pub condition: CollectionOperationConditionIdentity,
    /// Checked meanings of the assumed preconditions, in matching identity order.
    pub precondition_bodies: Vec<CollectionOperationConditionIdentity>,
}

/// The one message identifying a collection precondition's totality assertion in Kani output.
pub const COLLECTION_PRECONDITION_TOTALITY_MESSAGE: &str =
    "the selected precondition completes a Boolean";

/// The message of the assertion a generated graph reachability harness makes.
pub const GRAPH_ASSERTION_MESSAGE: &str =
    "the symbolic graph satisfies the admitted clause condition";

/// The one message identifying a scalar V2 invariant harness's assertion in Kani output.
pub const V2_INVARIANT_ASSERTION_MESSAGE: &str = "the V2 invariant holds for every admitted state";

/// The generated property for a Boolean value clause.
pub const V2_VALUE_CLAUSE_ASSERTION_MESSAGE: &str =
    "the checked value clause holds for every assignment in the declared parameter ranges";

/// Exact generated assertion bound to a collection precondition's Kani check location.
pub fn collection_precondition_totality_assertion() -> String {
    format!(
        "assert!(matches!(outcome, ClauseEvaluation::Completed(_)), {:?});",
        COLLECTION_PRECONDITION_TOTALITY_MESSAGE
    )
}

/// One operation parameter of a V2 clause: its declared name on the clause's operation and
/// inclusive declared domain (Boolean is `0..=1`). A parameter is identified by its checked
/// declaration, never by an identifier CG generates for the harness.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct V2ClauseParameter {
    /// The declared parameter name.
    pub name: String,
    /// Inclusive minimum.
    pub minimum: i64,
    /// Inclusive maximum.
    pub maximum: i64,
}

/// The inclusive element domain of a one-level sequence-valued state field (Boolean is `0..=1`).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct V2ClauseElementDomain {
    /// Inclusive minimum of every element.
    pub minimum: i64,
    /// Inclusive maximum of every element.
    pub maximum: i64,
}

/// One state-field read of a V2 clause: named by the declaring node id and field name, with its
/// inclusive domain; never by a generated slot or identifier.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct V2ClauseRead {
    /// Model object declaration that owns the field.
    pub declaring_node_id: CheckedNodeId,
    /// Field name in that declaration.
    pub field_name: String,
    /// Inclusive minimum: the value for a scalar field, the cardinality for a sequence field.
    pub minimum: i64,
    /// Inclusive maximum: the value for a scalar field, the cardinality for a sequence field.
    pub maximum: i64,
    /// The element domain of a one-level sequence field; `None` for a scalar field
    /// (FR-015-AC-133).
    pub element: Option<V2ClauseElementDomain>,
}

/// The parameters and state reads of one V2 clause, in the shape of a claim's record.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct V2ClauseSelection {
    /// Operation parameters.
    pub parameters: Vec<V2ClauseParameter>,
    /// State-field reads.
    pub state_reads: Vec<V2ClauseRead>,
}

impl V2ClauseSelection {
    fn sorted(mut self) -> Self {
        self.parameters.sort();
        self.state_reads.sort();
        self
    }
}

/// The source-side record of one V2 clause claim, compared field by field against the
/// independently selected clause before any harness is generated (FR-015-AC-48). None of these
/// members is part of FSL's structural [`ObligationIdentity`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct V2ClauseObligationRecord {
    /// The clause's source occurrence: node id, occurrence role and ordinal. The source span is
    /// not compared.
    pub occurrence: RequirementOccurrence,
    /// The contract role of the clause.
    pub kind: ObligationKind,
    /// Operation parameters and declared domains.
    pub parameters: Vec<V2ClauseParameter>,
    /// State-field reads. A whole-object collection clause names every object field it draws.
    pub state_reads: Vec<V2ClauseRead>,
}

/// One V2 state-clause claim: FSL's producer-issued structural identity, carried unchanged,
/// and the separate obligation record it is cross-checked against (FR-015-AC-48).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct V2ClauseObligationClaim {
    /// The producer-issued identity. CG forms no preimage, hash or replacement ordinal.
    pub obligation: ObligationIdentity,
    /// The record compared with the selected clause.
    pub record: V2ClauseObligationRecord,
}

/// The record member of a [`V2ClauseObligationClaim`] that disagrees with the selected clause.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum V2ClauseClaimField {
    /// The source occurrence.
    Occurrence,
    /// The obligation kind.
    Kind,
    /// A parameter name or declared domain.
    Parameters,
    /// A state-field read declaring node, field name or domain.
    StateReads,
}

impl V2ClauseObligationClaim {
    /// The first record member that differs from the selected clause's `selection`.
    pub fn mismatch(
        &self,
        kind: ObligationKind,
        selection: &V2ClauseSelection,
    ) -> Option<V2ClauseClaimField> {
        let record = &self.record;
        if record.kind != kind {
            return Some(V2ClauseClaimField::Kind);
        }
        let claimed = V2ClauseSelection {
            parameters: record.parameters.clone(),
            state_reads: record.state_reads.clone(),
        }
        .sorted();
        let selected = selection.clone().sorted();
        if claimed.parameters != selected.parameters {
            return Some(V2ClauseClaimField::Parameters);
        }
        (claimed.state_reads != selected.state_reads).then_some(V2ClauseClaimField::StateReads)
    }
}

/// Generated V2 clause harness, sealed against caller edits before execution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaniV2ClauseObligationHarness {
    /// Execution identity.
    pub identity: V2ClauseObligationIdentity,
    /// FSL's producer-issued structural identity, carried unchanged from the claim. It is not
    /// part of the harness identity record (FR-015-AC-47, FR-015-AC-48).
    pub obligation: ObligationIdentity,
    /// Self-contained Rust source.
    pub rust: Artifact,
    /// Persisted identity record.
    pub record: Artifact,
    generated_identity: V2ClauseObligationIdentity,
    generated_obligation: ObligationIdentity,
    generated_rust: Artifact,
    generated_record: Artifact,
    stop_assertion_markers: Vec<KaniPremiseStopMarker>,
    generated_stop_assertion_markers: Vec<KaniPremiseStopMarker>,
    undefined_evaluation_markers: Vec<KaniUndefinedEvaluationMarker>,
    generated_undefined_evaluation_markers: Vec<KaniUndefinedEvaluationMarker>,
    assumption_list: KaniAssumptionList,
    generated_assumption_list: KaniAssumptionList,
    provenance: ClauseProvenance,
    preservation_link: Option<InvariantPreservationLink>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ClauseProvenance {
    Generator,
    GeneratorWithUnionLayout,
    #[cfg(feature = "test-support")]
    TestFixture,
}

impl KaniV2ClauseObligationHarness {
    /// Construct generator-owned sealed output.
    pub(crate) fn generated(
        identity: V2ClauseObligationIdentity,
        obligation: ObligationIdentity,
        rust: Artifact,
        record: Artifact,
    ) -> Self {
        Self::seal(
            identity,
            obligation,
            rust,
            record,
            ClauseProvenance::Generator,
        )
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn generated_for_test(
        identity: V2ClauseObligationIdentity,
        obligation: ObligationIdentity,
        rust: Artifact,
        record: Artifact,
    ) -> Self {
        Self::seal(
            identity,
            obligation,
            rust,
            record,
            ClauseProvenance::TestFixture,
        )
    }

    pub(crate) fn generated_with_payload_layout(
        identity: V2ClauseObligationIdentity,
        obligation: ObligationIdentity,
        rust: Artifact,
        record: Artifact,
    ) -> Self {
        Self::seal(
            identity,
            obligation,
            rust,
            record,
            ClauseProvenance::GeneratorWithUnionLayout,
        )
    }

    fn seal(
        identity: V2ClauseObligationIdentity,
        obligation: ObligationIdentity,
        rust: Artifact,
        record: Artifact,
        provenance: ClauseProvenance,
    ) -> Self {
        let draw_count = identity
            .arguments
            .len()
            .checked_add(identity.boolean_draws.len())
            .and_then(|count| count.checked_add(identity.state_fields.len()));
        let mut stop_assertion_markers = premise_stop_markers(&rust.contents);
        for marker in &mut stop_assertion_markers {
            marker.locus = Some(identity.clause.clone());
            marker.harness_path = Some(format!(
                "{}::{}",
                identity.module_symbol, identity.harness_symbol
            ));
            marker.draw_count = draw_count;
        }

        Self {
            generated_identity: identity.clone(),
            generated_obligation: obligation.clone(),
            generated_rust: rust.clone(),
            generated_record: record.clone(),
            generated_stop_assertion_markers: stop_assertion_markers.clone(),
            stop_assertion_markers,
            undefined_evaluation_markers: Vec::new(),
            generated_undefined_evaluation_markers: Vec::new(),
            assumption_list: KaniAssumptionList::NoAssumptionList,
            generated_assumption_list: KaniAssumptionList::NoAssumptionList,
            provenance,
            preservation_link: None,
            identity,
            obligation,
            rust,
            record,
        }
    }

    pub(crate) fn with_preservation_link(mut self, link: InvariantPreservationLink) -> Self {
        self.preservation_link = Some(link);
        self
    }

    /// The retained call and draw layout for a bound preservation harness.
    pub fn preservation_link(&self) -> Option<&InvariantPreservationLink> {
        self.preservation_link.as_ref()
    }

    /// Exact generated source lines whose failed checks mean a premise stopped.
    pub fn stop_assertion_markers(&self) -> &[KaniPremiseStopMarker] {
        &self.stop_assertion_markers
    }

    /// Attach the checked clause locus to each premise stop emitted by this V2 clause harness.
    pub(crate) fn with_premise_stop_context(
        self,
        locus: CheckedNodeId,
        harness_path: String,
    ) -> Self {
        let loci = vec![locus; self.stop_assertion_markers.len()];
        self.with_premise_stop_contexts(loci, harness_path)
            .expect("one locus was supplied for every generated stop assertion")
    }

    /// Attach the checked premise identity for each generated stop assertion, in rendered order.
    /// A marker without one-to-one checked provenance stays invalid for execution.
    pub(crate) fn with_premise_stop_contexts(
        mut self,
        loci: Vec<CheckedNodeId>,
        harness_path: String,
    ) -> Option<Self> {
        if loci.len() != self.stop_assertion_markers.len() {
            return None;
        }
        let draw_count = self
            .identity
            .arguments
            .len()
            .checked_add(self.identity.boolean_draws.len())
            .and_then(|count| count.checked_add(self.identity.state_fields.len()));
        self.stop_assertion_markers =
            map_stop_marker_contexts(&self.rust.contents, loci, harness_path, draw_count)?;
        self.generated_stop_assertion_markers = self.stop_assertion_markers.clone();
        Some(self)
    }

    /// Checked expression loci for generated own-item undefined-evaluation assertions.
    pub fn undefined_evaluation_markers(&self) -> &[KaniUndefinedEvaluationMarker] {
        &self.undefined_evaluation_markers
    }

    /// Bind the checked locus to the exact generated undefined-evaluation assertion line.
    pub(crate) fn with_undefined_evaluation_locus(mut self, locus: CheckedNodeId) -> Self {
        let markers = self
            .rust
            .contents
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains("undefined-evaluation:"))
            .filter_map(|(index, _)| {
                u32::try_from(index + 1)
                    .ok()
                    .map(|line| KaniUndefinedEvaluationMarker {
                        line,
                        locus: locus.clone(),
                        cause: KaniUndefinedEvaluationCause::ClauseUndefined,
                    })
            })
            .collect::<Vec<_>>();
        self.generated_undefined_evaluation_markers = markers.clone();
        self.undefined_evaluation_markers = markers;
        self
    }

    /// The typed assumption census emitted alongside this harness.
    pub fn assumption_list(&self) -> &KaniAssumptionList {
        &self.assumption_list
    }

    /// Attach the typed list produced by the same code that emitted the assumptions.
    pub(crate) fn with_assumption_list(mut self, assumption_list: KaniAssumptionList) -> Self {
        for marker in &mut self.stop_assertion_markers {
            marker.generation_facts = Some(assumption_list.clone());
        }
        self.generated_stop_assertion_markers = self.stop_assertion_markers.clone();
        self.generated_assumption_list = assumption_list.clone();
        self.assumption_list = assumption_list;
        self
    }

    /// Whether public fields retain their generator-owned values.
    pub fn has_valid_provenance(&self) -> bool {
        self.seal_matches()
            && match self.provenance {
                ClauseProvenance::Generator => !has_union_payload_layout(&self.identity),
                ClauseProvenance::GeneratorWithUnionLayout => true,
                #[cfg(feature = "test-support")]
                ClauseProvenance::TestFixture => false,
            }
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn has_valid_fixture_seal(&self) -> bool {
        self.provenance == ClauseProvenance::TestFixture
            && !has_union_payload_layout(&self.identity)
            && self.seal_matches()
    }

    fn seal_matches(&self) -> bool {
        self.identity == self.generated_identity
            && self.obligation == self.generated_obligation
            && self.rust == self.generated_rust
            && self.record == self.generated_record
            && self.stop_assertion_markers == self.generated_stop_assertion_markers
            && self.undefined_evaluation_markers == self.generated_undefined_evaluation_markers
            && self.assumption_list == self.generated_assumption_list
            && self.stop_assertion_markers.iter().all(|marker| {
                marker.locus.is_some()
                    && marker.harness_path.is_some()
                    && marker.generation_facts.is_some()
                    && marker.draw_count.is_some()
            })
    }
}

/// Why one generated premise check is inconclusive when it fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniPremiseStopCause {
    /// The evaluator exhausted its operation or storage meter.
    MeterOrStorage,
    /// A generated operation exceeded its selected capacity or domain.
    Capacity,
    /// The evaluator refused an operation or value.
    Refusal,
    /// Oracle construction or an internal checked operation failed.
    InternalFault,
}

/// One sealed source line that maps a failed generated check to its stop cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniPremiseStopPayloadKind {
    /// The general clause evaluator returned `Outcome::Incomplete`.
    Incomplete,
    /// The general clause evaluator returned `Outcome::Refused`.
    Refused,
    /// The native clause evaluator returned a payload-free `ClauseStop`.
    NativeClauseStop,
    /// The oracle returned an internal `ClauseStop` or construction error.
    OracleStop,
    /// A marker from an older or excluded generated family has no typed payload tag.
    Unspecified,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct KaniPremiseStopMarker {
    /// One-based source line within the generated artifact.
    pub line: u32,
    /// Typed cause retained by the classifier.
    pub cause: KaniPremiseStopCause,
    /// Original generated evaluator outcome family, without fabricated runtime detail.
    pub payload_kind: KaniPremiseStopPayloadKind,
    /// Exact generated assertion message used to join the failed report check to its playback.
    pub assertion_message: String,
    /// Checked clause whose premise evaluation emitted this stop assertion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locus: Option<CheckedNodeId>,
    /// Generated `module::harness` path used to decode the failed check's playback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_path: Option<String>,
    /// Complete typed assumptions emitted by the same harness.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_facts: Option<KaniAssumptionList>,
    /// Exact number of physical input values the harness draws.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw_count: Option<usize>,
}

/// A generated undefined-evaluation assertion bound to its original checked expression node.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaniUndefinedEvaluationMarker {
    /// Exact generated Rust source line containing the assertion.
    pub line: u32,
    /// Innermost checked expression that produced the undefined evaluation.
    pub locus: CheckedNodeId,
    /// Typed result category asserted by the generated own-item check.
    pub cause: KaniUndefinedEvaluationCause,
}

/// Why the generated own-item definedness assertion failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniUndefinedEvaluationCause {
    /// The checked clause evaluator returned its typed Undefined outcome.
    ClauseUndefined,
}

fn premise_stop_markers(source: &str) -> Vec<KaniPremiseStopMarker> {
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let cause = if line.contains("kani-inconclusive-stop:meter_or_storage:") {
                KaniPremiseStopCause::MeterOrStorage
            } else if line.contains("kani-inconclusive-stop:capacity:") {
                KaniPremiseStopCause::Capacity
            } else if line.contains("kani-inconclusive-stop:refusal:") {
                KaniPremiseStopCause::Refusal
            } else if line.contains("kani-inconclusive-stop:internal_fault:") {
                KaniPremiseStopCause::InternalFault
            } else {
                return None;
            };
            let payload_kind = if line.contains(":native_clause_stop:") {
                KaniPremiseStopPayloadKind::NativeClauseStop
            } else if line.contains(":incomplete:") {
                KaniPremiseStopPayloadKind::Incomplete
            } else if line.contains(":refused:") {
                KaniPremiseStopPayloadKind::Refused
            } else if line.contains(":oracle_stop:") {
                KaniPremiseStopPayloadKind::OracleStop
            } else {
                KaniPremiseStopPayloadKind::Unspecified
            };
            let assertion_message = line
                .split_once("kani-inconclusive-stop:")?
                .1
                .split('"')
                .next()
                .map(|tail| format!("kani-inconclusive-stop:{tail}"))?;
            u32::try_from(index + 1)
                .ok()
                .map(|line| KaniPremiseStopMarker {
                    line,
                    cause,
                    payload_kind,
                    assertion_message,
                    locus: None,
                    harness_path: None,
                    generation_facts: None,
                    draw_count: None,
                })
        })
        .collect()
}

/// Join the generated stop properties to their checked premise identities in source order.
/// This is shared by the generator-owned sealing path and its mapping control.
pub(crate) fn map_stop_marker_contexts(
    source: &str,
    loci: Vec<CheckedNodeId>,
    harness_path: String,
    draw_count: Option<usize>,
) -> Option<Vec<KaniPremiseStopMarker>> {
    let mut markers = premise_stop_markers(source);
    if markers.len() != loci.len() {
        return None;
    }
    for (marker, locus) in markers.iter_mut().zip(loci) {
        marker.locus = Some(locus);
        marker.harness_path = Some(harness_path.clone());
        marker.draw_count = draw_count;
    }
    Some(markers)
}

fn has_union_payload_layout(identity: &V2ClauseObligationIdentity) -> bool {
    identity.argument_groups.iter().any(|group| {
        matches!(
            group,
            V2ClauseArgumentGroup::Union {
                payloads: Some(_),
                ..
            } | V2ClauseArgumentGroup::Union {
                parameter_node_id: Some(_),
                ..
            } | V2ClauseArgumentGroup::Union {
                parameter_slot: Some(_),
                ..
            }
        )
    })
}

/// Exact operation implementation and concrete-input layout retained for owner replay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantPreservationLink {
    /// Implementation resolved while generating this operation's proof.
    pub resolved: std::sync::Arc<filament_codegen_rule_function::ResolvedPreservationFunction>,
    /// Concrete inputs in the generated harness's draw order.
    pub inputs: Vec<InvariantPreservationInput>,
}

/// Model identity and admitted machine domain of one preservation input draw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantPreservationInput {
    /// Receiver field or operation parameter name.
    pub name: String,
    /// Record field when this is one slot of an aggregate parameter.
    pub field: Option<String>,
    /// Whether this draw is a receiver field.
    pub receiver: bool,
    /// Stable witness role for population-object inputs; operation arguments have no object role.
    pub object: Option<InvariantPreservationObject>,
    /// Kani primitive draw ABI.
    pub primitive: KaniPrimitiveType,
    /// Whether the linked input is a Boolean, including Boolean slots drawn over 0..=1.
    pub boolean: bool,
    /// Inclusive admitted bounds.
    pub bounds: (i64, i64),
}

/// A symbolic model object represented in a preservation witness.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantPreservationObject {
    /// The object whose operation is called.
    Receiver,
    /// One arbitrary other object from a conforming population.
    Other,
}

/// One symbolic scalar argument of a rendered harness. Integer claims use checked `i64`
/// bounds; a Boolean claim records its two values as the inclusive `0..=1` domain.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarObligationArgument {
    /// Generated identifier.
    pub identifier: String,
    /// Inclusive checked minimum.
    pub minimum: i64,
    /// Inclusive checked maximum.
    pub maximum: i64,
}

/// One drawn model state field and its accessor-derived inclusive domain.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V2ClauseStateField {
    /// Admitted model object declaration that owns the field.
    pub declaring_node_id: CheckedNodeId,
    /// Name of the field in the declaring model object.
    pub field_name: String,
    /// Generated symbolic identifier passed to the clause oracle.
    pub identifier: String,
    /// Inclusive checked minimum.
    pub minimum: i64,
    /// Inclusive checked maximum.
    pub maximum: i64,
}

/// Exact IR source and range used for one recursively inferred scalar operand.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InferredScalarOperand {
    /// Zero-based argument position.
    pub position: usize,
    /// Referenced expression whose interval was inferred.
    pub source_node_id: CheckedNodeId,
    /// Inclusive exact lower endpoint.
    pub lower: String,
    /// Inclusive exact upper endpoint.
    pub upper: String,
}

/// The declared domain of a parameter a path guard reads (FR-022).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "domain", rename_all = "snake_case")]
pub enum ScalarGuardDomain {
    /// Both Boolean values.
    Boolean,
    /// An inclusive integer range.
    Integer {
        /// Inclusive lower bound.
        minimum: i64,
        /// Inclusive upper bound.
        maximum: i64,
    },
}

/// One symbolic input the harness draws for a parameter a guard reads that no operand reads.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarGuardInput {
    /// The harness variable.
    pub identifier: String,
    /// The parameter node, in the authenticated V2 source frame.
    pub parameter: CheckedNodeId,
    /// The domain the input is drawn over, after the guards narrowed it.
    #[serde(flatten)]
    pub domain: ScalarGuardDomain,
}

/// The integer representation selected for a scalar proof.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScalarIntegerRepresentation {
    /// Arbitrary-precision exact integers.
    #[default]
    General,
    /// Admitted native integers evaluated by the exact kernel.
    Native,
}

impl ScalarIntegerRepresentation {
    fn is_general(&self) -> bool {
        *self == Self::General
    }
}

/// What a V2 scalar obligation harness proves and how it is run. Parallel to [`KaniObligationIdentity`] but for an IR-confirmed exact-scalar claim,
/// which has no FSL clause or declaration -- a node id and its confirmed operation identity
/// stand in their place. Boolean implication additionally calls the compiled runtime subject.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarObligationIdentity {
    /// Selected integer ABI; omitted from general-route records.
    #[serde(skip_serializing_if = "ScalarIntegerRepresentation::is_general")]
    pub integer_representation: ScalarIntegerRepresentation,
    /// Native capacity policy and checked intervals, when selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_integer_selection: Option<crate::core::native_integer::NativeIntegerSelection>,
    /// Request resource ceilings the backend must run under.
    pub ceilings: ProofCeilings,
    /// The claimed node.
    pub node_id: CheckedNodeId,
    /// The node's own catalogued operation identity, IR-confirmed at package admission.
    pub operation_identity: String,
    /// The embedded oracle's function symbol.
    pub oracle_symbol: String,
    /// Harness module symbol.
    pub module_symbol: ModuleSymbol,
    /// Proof function symbol.
    pub harness_symbol: HarnessSymbol,
    /// Symbolic arguments, in call order.
    pub arguments: Vec<ScalarObligationArgument>,
    /// Exact IR evidence for operands ranged by recursive inference.
    pub inferred_operands: Vec<InferredScalarOperand>,
    /// The FSL occurrence the routed item claims; `None` for a direct FR-015 caller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement_occurrence: Option<RequirementOccurrence>,
    /// The occurrence's path condition, outermost guard first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path_condition: Vec<RequirementGuard>,
    /// The guard inputs drawn after the operands, in draw order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guard_inputs: Vec<ScalarGuardInput>,
    /// The enum declaration and comparison behind an enum scalar harness (FR-049).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enum_scalar: Option<EnumScalarIdentity>,
    /// The float comparison behind a float scalar harness (FR-053).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub float_scalar: Option<FloatScalarIdentity>,
    /// The law and result range behind an integer division, remainder or modulo harness (FR-057).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub division_scalar: Option<DivisionScalarIdentity>,
    /// Solver.
    pub solver: KaniSolver,
    /// Loop unwind bound.
    pub unwind: KaniUnwind,
    /// Every flag passed after `cargo kani`.
    pub options: Vec<String>,
    /// The witness vector: the proof vector with `-Z concrete-playback` before `--harness` and
    /// `--concrete-playback print` last.
    pub witness_options: Vec<String>,
}

/// The enum declaration an enum scalar harness draws its operands from (FR-049): the owner's
/// declaration node and qualified name, its ordered flag and declared member order, the
/// comparison operator and the symbolic encoding of each operand.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumScalarIdentity {
    /// The admitted enum declaration node.
    pub declaration: CheckedNodeId,
    /// The declaration's qualified name.
    pub qualified_name: Vec<String>,
    /// Whether the declaration is an `ordered enum`.
    pub ordered: bool,
    /// The declared member names, in declared order.
    pub members: Vec<String>,
    /// The comparison's catalogued operation identity.
    pub operator: String,
    /// The operand encoding: one `i64` index per operand into `members`.
    pub encoding: String,
}

/// The float comparison a float scalar harness proves (FR-053): the operation, the width and the
/// two parameter nodes it draws, in operand order, each as one `i64` bit pattern.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatScalarIdentity {
    /// The comparison's catalogued operation identity.
    pub operator: String,
    /// The operand width, `float32` or `float64`.
    pub width: String,
    /// The operand parameter nodes, left then right.
    pub operands: Vec<CheckedNodeId>,
    /// The operand encoding.
    pub encoding: String,
}

/// The division a division scalar harness proves (FR-057): the law its oracle and expected side
/// were rendered from, and the inclusive result range its assertion admits.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DivisionScalarIdentity {
    /// The `integer_division` law definition identity of `div` and `rem`; absent for `mod`, which
    /// carries no law.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The inclusive lower bound of the result range.
    pub result_minimum: i64,
    /// The inclusive upper bound of the result range.
    pub result_maximum: i64,
}

/// Exact predicate forms the bounded-collection Kani renderer preserves from an admitted FSL
/// quantifier body.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "predicate", rename_all = "snake_case")]
pub enum CollectionPredicateIdentity {
    /// `element >= threshold` over an admitted integer range.
    IntegerGreaterOrEqual {
        /// The inclusive comparison threshold.
        threshold: i64,
    },
    /// `element == value` over an admitted integer range.
    IntegerEqual {
        /// The compared integer value.
        value: i64,
    },
    /// `(if element < split then then_branch else else_branch) <= bound` over an admitted
    /// integer range.
    IntegerIfAtMost {
        /// The element is below this value when the `then` branch is selected.
        split: i64,
        /// The value selected when the element is below `split`.
        then_branch: CollectionIfBranch,
        /// The value selected otherwise.
        else_branch: CollectionIfBranch,
        /// The inclusive upper bound the selected value is compared with.
        bound: i64,
    },
    /// `element != value` over admitted Boolean elements.
    BooleanNotEqual {
        /// The compared Boolean value.
        value: bool,
    },
}

/// The value one branch of a collection element `if` yields.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "branch", rename_all = "snake_case")]
pub enum CollectionIfBranch {
    /// The element itself.
    Element,
    /// An integer literal.
    Literal {
        /// The literal value.
        value: i64,
    },
}

/// The domain of a single element in a checked collection claim.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "domain", rename_all = "snake_case")]
pub enum CollectionElementIdentity {
    /// Both Boolean values.
    Boolean,
    /// Inclusive integer range from the selected checked field.
    Integer {
        /// Inclusive lower element bound.
        minimum: i64,
        /// Inclusive upper element bound.
        maximum: i64,
    },
}

/// Collection ordering and duplicate semantics carried by one collection identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionKindIdentity {
    /// Ordered values with repeats permitted.
    Sequence,
    /// Ordered values whose active slots are pairwise distinct.
    OrderedSet,
    /// Unordered distinct values.
    Set,
    /// Unordered values with multiplicity.
    Bag,
}

impl CollectionKindIdentity {
    /// Whether active values must be distinct.
    pub fn is_unique(self) -> bool {
        matches!(self, Self::OrderedSet | Self::Set)
    }
}

/// The destination end whose finite multiplicity bounds every symbolic object's edges.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeIdentity {
    /// The relationship declaration that owns the selected end, or, for a `reaches_field` claim,
    /// the object type that declares the followed field.
    pub declaration: CheckedNodeId,
    /// The followed field's name for a `reaches_field` claim; absent for a relationship end, so a
    /// relationship end's serialized identity carries no `field` key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<Box<str>>,
    /// Whether the application names the source end's role, so the destination is the target
    /// end; with the declaration this selects the one end.
    pub forward: bool,
    /// Inclusive lower edge count.
    pub lower: u64,
    /// Inclusive upper edge count.
    pub upper: u64,
    /// Whether the end is declared ordered.
    pub ordered: bool,
    /// Whether the end forbids a repeated target.
    pub unique: bool,
}

/// The exact selected graph claim and execution configuration of one generated harness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphObligationIdentity {
    /// Backend ceilings.
    pub ceilings: ProofCeilings,
    /// Admitted package identity.
    pub package: ContractSourceV1,
    /// The state clause containing the claim.
    pub clause_id: CheckedNodeId,
    /// The occurrence of the clause node the claim names: a structure declared under two clause
    /// names is one node with two occurrences, and each is its own claim.
    pub occurrence: CheckedOccurrence,
    /// The admitted invariant, precondition or postcondition form.
    pub kind: ObligationKind,
    /// Argument positions from the clause condition to the reachability application.
    pub argument_path: Vec<usize>,
    /// The reachability application node.
    pub application_id: CheckedNodeId,
    /// The population binding `select_population` read.
    pub population_id: CheckedNodeId,
    /// The covering object type of the population.
    pub object_type: CheckedNodeId,
    /// Inclusive maximum population count; the minimum is zero.
    pub maximum_population: u64,
    /// The selected edge domain.
    pub edge: GraphEdgeIdentity,
    /// Caller-selected subject label.
    pub subject_path: String,
    /// Solver.
    pub solver: KaniSolver,
    /// Loop unwind bound.
    pub unwind: KaniUnwind,
    /// Every Kani flag passed after `cargo kani`.
    pub options: Vec<String>,
    /// The witness vector.
    pub witness_options: Vec<String>,
    /// Harness module symbol.
    pub module_symbol: ModuleSymbol,
    /// Harness function symbol.
    pub harness_symbol: HarnessSymbol,
}

/// A generated Kani harness for one admitted symbolic graph claim.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaniGraphObligationHarness {
    /// Persisted exact claim and run identity.
    pub identity: GraphObligationIdentity,
    /// Self-contained generated Rust.
    pub rust: Artifact,
    /// Persisted identity/source-path record.
    pub record: Artifact,
    generated_identity: GraphObligationIdentity,
    generated_rust: Artifact,
    generated_record: Artifact,
}

impl KaniGraphObligationHarness {
    /// Construct the immutable generator-origin seal for one graph harness.
    pub fn generated(identity: GraphObligationIdentity, rust: Artifact, record: Artifact) -> Self {
        Self {
            generated_identity: identity.clone(),
            generated_rust: rust.clone(),
            generated_record: record.clone(),
            identity,
            rust,
            record,
        }
    }

    /// Whether public fields still match the immutable generator-origin seal.
    #[must_use]
    pub fn has_valid_provenance(&self) -> bool {
        self.identity == self.generated_identity
            && self.rust == self.generated_rust
            && self.record == self.generated_record
    }
}

/// The exact selected V2 collection claim and execution configuration of one generated harness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionObligationIdentity {
    /// Backend ceilings.
    pub ceilings: ProofCeilings,
    /// Admitted package identity.
    pub package: ContractSourceV1,
    /// Caller-selected subject label recorded in the harness identity.
    pub subject_path: String,
    /// Selected function or state-clause identity.
    pub function_id: CheckedNodeId,
    /// Selected quantifier identity.
    pub quantifier_id: CheckedNodeId,
    /// The projection node resolving the exact model field.
    pub projection_id: CheckedNodeId,
    /// Model object declaration that owns the field.
    pub declaration_id: CheckedNodeId,
    /// Exact selected field name.
    pub field_name: String,
    /// Collection ordering and uniqueness semantics.
    pub collection_kind: CollectionKindIdentity,
    /// Inclusive cardinality bounds.
    pub minimum_length: i64,
    /// Inclusive cardinality bounds.
    pub maximum_length: i64,
    /// Element domain.
    pub element: CollectionElementIdentity,
    /// Exact admitted element type node.
    pub element_type_id: CheckedNodeId,
    /// Exact admitted quantifier operation identity.
    pub quantifier_operation: String,
    /// Exact predicate node identity.
    pub predicate_id: CheckedNodeId,
    /// Exact predicate form emitted by FSL.
    pub predicate: CollectionPredicateIdentity,
    /// Solver.
    pub solver: KaniSolver,
    /// Loop unwind bound.
    pub unwind: KaniUnwind,
    /// Every Kani flag passed after `cargo kani`.
    pub options: Vec<String>,
    /// The witness vector: the proof vector with `-Z concrete-playback` before `--harness` and
    /// `--concrete-playback print` last.
    pub witness_options: Vec<String>,
    /// Harness module symbol.
    pub module_symbol: ModuleSymbol,
    /// Harness function symbol.
    pub harness_symbol: HarnessSymbol,
}

/// A generated Kani harness for one admitted bounded collection claim.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaniCollectionObligationHarness {
    /// Persisted exact claim and run identity.
    pub identity: CollectionObligationIdentity,
    /// Self-contained generated Rust.
    pub rust: Artifact,
    /// Persisted identity/source-path record.
    pub record: Artifact,
    generated_identity: CollectionObligationIdentity,
    generated_rust: Artifact,
    generated_record: Artifact,
}

impl KaniCollectionObligationHarness {
    /// Construct the immutable generator-origin seal for one collection harness.
    pub fn generated(
        identity: CollectionObligationIdentity,
        rust: Artifact,
        record: Artifact,
    ) -> Self {
        Self {
            generated_identity: identity.clone(),
            generated_rust: rust.clone(),
            generated_record: record.clone(),
            identity,
            rust,
            record,
        }
    }

    /// Whether public fields still match the immutable generator-origin seal.
    #[must_use]
    pub fn has_valid_provenance(&self) -> bool {
        self.identity == self.generated_identity
            && self.rust == self.generated_rust
            && self.record == self.generated_record
    }
}

/// Why the original scalar renderer limits cannot be read from a retained harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScalarOriginalLimitsError {
    /// This harness was not produced with a retained scalar meter context.
    Unavailable,
    /// The retained identity, source or record differs from the generator-origin seal.
    GeneratedArtifactChanged,
}

impl std::fmt::Display for ScalarOriginalLimitsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Unavailable => "original scalar renderer limits were not retained",
            Self::GeneratedArtifactChanged => {
                "retained scalar artifact differs from its generation seal"
            }
        })
    }
}

impl std::error::Error for ScalarOriginalLimitsError {}

/// One generated V2 exact-scalar obligation harness.
#[derive(Clone, Debug)]
#[implements("FR-022-AC-39")]
pub struct KaniScalarObligationHarness {
    /// Identity.
    pub identity: ScalarObligationIdentity,
    /// Self-contained Rust source.
    pub rust: Artifact,
    /// JSON record of the identity and the Rust source path: the persisted obligation schema a
    /// witness is decoded against.
    pub record: Artifact,
    generated_identity: ScalarObligationIdentity,
    generated_rust: Artifact,
    generated_record: Artifact,
    generated_artifacts: Option<Vec<Artifact>>,
    original_scalar_limits: Option<filament_exact::ScalarLimits>,
    original_scalar_package: Option<std::sync::Arc<filament_contract_model::CheckedPackageV2>>,
    scalar_replay_body: Result<
        crate::core::scalar_authority::ScalarReplayBody,
        crate::core::scalar_authority::ScalarAuthorityError,
    >,
}

// This value compares the per-harness public output and its origin seal. The routed package seal
// is whole-call execution context; including it would make equality depend on unrelated siblings.
impl PartialEq for KaniScalarObligationHarness {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.rust == other.rust
            && self.record == other.record
            && self.generated_identity == other.generated_identity
            && self.generated_rust == other.generated_rust
            && self.generated_record == other.generated_record
            && self.original_scalar_limits == other.original_scalar_limits
            && self.scalar_replay_body == other.scalar_replay_body
    }
}

impl Eq for KaniScalarObligationHarness {}

// A persisted routed-generation record includes only this harness's public generated fields.
// Its private generator seals and retained package are never deserialized from that record.
impl Serialize for KaniScalarObligationHarness {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut state = serializer.serialize_struct("KaniScalarObligationHarness", 3)?;
        state.serialize_field("identity", &self.identity)?;
        state.serialize_field("rust", &self.rust)?;
        state.serialize_field("record", &self.record)?;
        state.end()
    }
}

impl KaniScalarObligationHarness {
    /// Construct the immutable generator-origin seal for one scalar harness.
    pub fn generated(identity: ScalarObligationIdentity, rust: Artifact, record: Artifact) -> Self {
        Self {
            generated_identity: identity.clone(),
            generated_rust: rust.clone(),
            generated_record: record.clone(),
            identity,
            rust,
            record,
            generated_artifacts: None,
            original_scalar_limits: None,
            original_scalar_package: None,
            scalar_replay_body: Err(
                crate::core::scalar_authority::ScalarAuthorityError::Unavailable,
            ),
        }
    }

    /// Seal the actual meter limits supplied by the scalar renderer beside its generated source.
    pub fn generated_with_scalar_limits(
        identity: ScalarObligationIdentity,
        rust: Artifact,
        record: Artifact,
        limits: filament_exact::ScalarLimits,
    ) -> Self {
        let mut harness = Self::generated(identity, rust, record);
        harness.original_scalar_limits = Some(limits);
        harness
    }

    /// Original admitted positional replay body, authenticated against the generator seal.
    ///
    /// # Errors
    /// Refuses changed generated fields or unavailable/ambiguous admitted provenance.
    pub fn scalar_replay_body(
        &self,
    ) -> Result<
        &crate::core::scalar_authority::ScalarReplayBody,
        crate::core::scalar_authority::ScalarAuthorityError,
    > {
        if !self.has_valid_provenance() {
            return Err(
                crate::core::scalar_authority::ScalarAuthorityError::GeneratedArtifactChanged,
            );
        }
        self.scalar_replay_body.as_ref().map_err(Clone::clone)
    }

    pub fn scalar_original_package(
        &self,
    ) -> Result<
        &std::sync::Arc<filament_contract_model::CheckedPackageV2>,
        crate::core::scalar_authority::ScalarAuthorityError,
    > {
        self.scalar_replay_body()?;
        self.original_scalar_package
            .as_ref()
            .ok_or(crate::core::scalar_authority::ScalarAuthorityError::Unavailable)
    }

    pub fn bind_scalar_replay_body(
        &mut self,
        body: Result<
            crate::core::scalar_authority::ScalarReplayBody,
            crate::core::scalar_authority::ScalarAuthorityError,
        >,
        source: std::sync::Arc<filament_contract_model::CheckedPackageV2>,
    ) {
        if let Ok(value) = &body {
            let retained = serde_json::from_str::<serde_json::Value>(&self.record.contents)
                .ok()
                .and_then(|mut record| {
                    record
                        .as_object_mut()?
                        .insert("scalarReplayBody".to_owned(), value.record());
                    serde_json::to_string(&record).ok()
                });
            let Some(mut retained) = retained else {
                self.scalar_replay_body =
                    Err(crate::core::scalar_authority::ScalarAuthorityError::Record);
                return;
            };
            retained.push('\n');
            self.record.contents = retained;
            self.generated_record = self.record.clone();
            self.original_scalar_package = Some(source);
        }
        self.scalar_replay_body = body;
    }

    /// The original accounting limits supplied to the meter in this generated scalar source.
    ///
    /// These limits come from generation, independently of any later native or replay budget.
    /// The private generator seal retains them beside the exact source and identity that the
    /// existing proof-content authority stages. This accessor authenticates retained generation
    /// fields; it does not authenticate a proving run, native observation or original call site.
    ///
    /// # Errors
    /// Returns [`ScalarOriginalLimitsError::GeneratedArtifactChanged`] if any public retained
    /// field changed, or [`ScalarOriginalLimitsError::Unavailable`] for a harness without a
    /// retained scalar meter context.
    pub fn original_scalar_limits(
        &self,
    ) -> Result<filament_exact::ScalarLimits, ScalarOriginalLimitsError> {
        if !self.has_valid_provenance() {
            return Err(ScalarOriginalLimitsError::GeneratedArtifactChanged);
        }
        self.original_scalar_limits
            .ok_or(ScalarOriginalLimitsError::Unavailable)
    }

    /// Whether the public retained fields still match the generator-origin seal.
    #[must_use]
    pub fn has_valid_provenance(&self) -> bool {
        self.identity == self.generated_identity
            && self.rust == self.generated_rust
            && self.record == self.generated_record
    }

    /// Copy this harness only when its original scalar and artifact authority can be restored.
    ///
    /// The clone retains the original package through its `Arc`; persisted public JSON never
    /// creates or replaces that authority.
    #[implements("FR-022-AC-39")]
    pub fn restore_persisted_authority(&self) -> Option<Self> {
        if !self.has_valid_provenance()
            || self.original_scalar_limits.is_none()
            || self.original_scalar_package.is_none()
            || self.scalar_replay_body.is_err()
            || self.generated_artifacts.is_none()
        {
            return None;
        }
        Some(self.clone())
    }

    /// Bind the package generated in the same routed call to this private retained harness.
    pub fn bind_artifact_package(&mut self, artifacts: &[Artifact]) {
        let mut artifacts = artifacts.to_vec();
        artifacts.sort_by(|left, right| left.path.cmp(&right.path));
        self.generated_artifacts = Some(artifacts);
    }

    /// Whether routing bound a generated artifact package to this harness.
    #[must_use]
    pub const fn retains_artifact_package(&self) -> bool {
        self.generated_artifacts.is_some()
    }

    /// Whether the caller-supplied artifacts still match the package captured during routing.
    #[must_use]
    pub fn matches_artifact_package(&self, artifacts: &[Artifact]) -> bool {
        self.has_valid_provenance()
            && self.generated_artifacts.as_ref().is_some_and(|expected| {
                let mut actual = artifacts.to_vec();
                actual.sort_by(|left, right| left.path.cmp(&right.path));
                &actual == expected
            })
    }
}

impl KaniObligationIdentity {
    /// The `module::harness` path of this harness.
    #[must_use]
    pub fn harness_path(&self) -> HarnessPath {
        HarnessPath {
            module: self.module_symbol.clone(),
            harness: self.harness_symbol.clone(),
        }
    }
}

impl ScalarObligationIdentity {
    /// The `module::harness` path of this harness.
    #[must_use]
    pub fn harness_path(&self) -> HarnessPath {
        HarnessPath {
            module: self.module_symbol.clone(),
            harness: self.harness_symbol.clone(),
        }
    }
}

/// One generated harness with the identity it proves and its persisted record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateFrameHarness {
    /// Everything the proof is about.
    pub identity: StateFrameIdentity,
    /// The harness source, `src/generated/<module>.rs`.
    pub rust: Artifact,
    /// The persisted identity record, `kani-obligations/<module>.json`.
    pub record: Artifact,
}

/// An integer comparison operator of the closed `filament.op.integer` ordering family.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StateComparison {
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
}

/// The property one harness proves.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum StateFrameProperty {
    /// `left <op> right` between the named observations of one field.
    Postcondition {
        /// The one integer field the condition reads.
        field: String,
        /// The comparison.
        comparison: StateComparison,
        /// Whether the left operand is the field's pre-state value (else its post-state value).
        left_is_pre: bool,
    },
    /// Every `checked` field is unchanged; the `granted` fields may change.
    Frame {
        /// The frame's `modifies` field entries: the allowed effects.
        granted: Vec<String>,
        /// Every other state field: the forbidden effects, each asserted unchanged.
        checked: Vec<String>,
    },
}

/// The inclusive integer range the IR carries for one state field. Every harness assumes it of
/// the symbolic pre-state, so a counterexample is a state the model admits.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateFieldDomain {
    /// The state field.
    pub field: String,
    /// Inclusive lower bound.
    pub minimum: i64,
    /// Inclusive upper bound.
    pub maximum: i64,
}

/// The operation a harness is scoped to. Two harnesses with different scopes are never the same
/// proof.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateFrameScope {
    /// The operation's name, from its anchor.
    pub operation: String,
    /// The framed object type node, the anchor's `context`.
    pub object: CheckedNodeId,
    /// The operation's `state`/`operation_anchor` node.
    pub anchor: CheckedNodeId,
    /// The operation's `state`/`frame` node.
    pub frame: CheckedNodeId,
}

/// Everything a generated harness proves, persisted with it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateFrameIdentity {
    /// Request resource ceilings the backend must run under.
    pub ceilings: ProofCeilings,
    /// The exact admitted package name and lock of the source clause.
    pub package: ContractSourceV1,
    /// The `state_clause` node both obligations of a request come from.
    pub clause: CheckedNodeId,
    /// The operation scope.
    pub scope: StateFrameScope,
    /// The property proved.
    pub property: StateFrameProperty,
    /// FSL's producer-issued structural identity of this role's obligation, carried unchanged
    /// from the caller (FR-015-AC-137). It is no input to the harness source or symbols
    /// (FR-015-AC-140) and replay cross-checks it (FR-024-AC-71, FR-024-AC-73). A record
    /// that lacks it is not read as a state-frame identity (FR-015-AC-139).
    pub obligation: ObligationIdentity,
    /// Every state field the harness draws, in draw order: the order of the harness's
    /// `kani::any()` calls, hence of the values a playback of it holds. It is what the decoder
    /// types a playback by; `domains` lists the ranged fields only and `property`'s lists are
    /// unordered. It decodes and orders and is no member of an obligation identity
    /// (FR-024-AC-23). A record that lacks it is not read as a frame identity.
    pub state_fields: Vec<String>,
    /// The IR range assumed of each state field that has one, in `state_fields` order.
    pub domains: Vec<StateFieldDomain>,
    /// Present state fields without an `i64` range, in `state_fields` order.
    pub unranged: Vec<StateUnrangedField>,
    /// Typed effective range premises emitted for the drawn state fields.
    pub assumption_list: KaniAssumptionList,
    /// Rust path of the state struct.
    pub state_path: String,
    /// Rust path of the operation subject.
    pub subject_path: String,
    /// The generated module holding the harness.
    pub module_symbol: ModuleSymbol,
    /// The `kani::proof` function.
    pub harness_symbol: HarnessSymbol,
    /// The solver, always `cadical`.
    pub solver: KaniSolver,
    /// The unwind bound.
    pub unwind: KaniUnwind,
    /// The exact Kani option vector.
    pub options: Vec<String>,
    /// The witness vector: the proof vector with `-Z concrete-playback` before `--harness` and
    /// `--concrete-playback print` last.
    pub witness_options: Vec<String>,
}

/// A present state field whose model type does not provide an `i64` range.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateUnrangedField {
    /// The field's declared name.
    pub field: String,
    /// Why no range can be assumed.
    pub reason: StateUnrangedReason,
}

/// Why a state field has no `i64` range.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StateUnrangedReason {
    /// The declared member type is not a representable `i64` range.
    TypeNotRange,
}

/// A persisted state-frame record is not a state-frame identity: it is no JSON object of the
/// record's shape, or it lacks a member the identity requires, `state_fields` among them.
#[derive(Debug)]
pub enum StateFrameRecordError {
    /// The record is not a JSON object of the record's shape, or lacks a member.
    Json(serde_json::Error),
    /// A state field is listed twice: the draw order would type two playback positions as one.
    RepeatedField {
        /// The repeated field.
        field: String,
    },
    /// The typed assumptions do not match the state-field domains.
    AssumptionListMismatch,
}

impl std::fmt::Display for StateFrameRecordError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(cause) => write!(
                formatter,
                "the record is not a state-frame identity: {cause}"
            ),
            Self::RepeatedField { field } => {
                write!(
                    formatter,
                    "the record lists the state field `{field}` twice"
                )
            }
            Self::AssumptionListMismatch => {
                write!(
                    formatter,
                    "the state-frame assumption list does not match its domains"
                )
            }
        }
    }
}

impl std::error::Error for StateFrameRecordError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(cause) => Some(cause),
            Self::RepeatedField { .. } => None,
            Self::AssumptionListMismatch => None,
        }
    }
}

/// The persisted `kani-obligations/<module>.json` record of a state-frame harness: its identity
/// and the path of the source it was generated beside.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StateFrameRecord {
    identity: StateFrameIdentity,
    #[serde(rename = "rustPath")]
    _rust_path: String,
}

impl StateFrameIdentity {
    /// The `module::harness` path of this harness.
    #[must_use]
    pub fn harness_path(&self) -> HarnessPath {
        HarnessPath {
            module: self.module_symbol.clone(),
            harness: self.harness_symbol.clone(),
        }
    }

    /// The identity a persisted state-frame record holds.
    ///
    /// # Errors
    ///
    /// [`StateFrameRecordError`] when `record` is not a state-frame record: a record written
    /// before the identity carried `state_fields` has no draw order to decode a playback by and
    /// is refused, not read with a guessed one, and so is a record that lists a state field
    /// twice.
    pub fn from_record(record: &str) -> Result<Self, StateFrameRecordError> {
        let identity = serde_json::from_str::<StateFrameRecord>(record)
            .map(|record| record.identity)
            .map_err(StateFrameRecordError::Json)?;
        let mut seen = std::collections::BTreeSet::new();
        if let Some(field) = identity
            .state_fields
            .iter()
            .find(|field| !seen.insert(field.as_str()))
        {
            return Err(StateFrameRecordError::RepeatedField {
                field: field.clone(),
            });
        }
        seen.clear();
        if let Some(field) = identity
            .unranged
            .iter()
            .find(|field| !seen.insert(field.field.as_str()))
        {
            return Err(StateFrameRecordError::RepeatedField {
                field: field.field.clone(),
            });
        }
        let expected_assumptions = KaniAssumptionList::Entries(
            identity
                .domains
                .iter()
                .map(|domain| KaniAssumption::EffectiveRange {
                    operation_identity: identity.scope.operation.clone(),
                    parameter_ordinal: None,
                    declaring_node_id: Some(identity.scope.object.clone()),
                    member_path: vec![domain.field.clone()],
                    lower: domain.minimum,
                    upper: domain.maximum,
                })
                .collect(),
        );
        if identity.assumption_list != expected_assumptions {
            return Err(StateFrameRecordError::AssumptionListMismatch);
        }
        Ok(identity)
    }
}

// Method-qualified state search shares the existing subsystem boundary.
pub mod constrained;

// The refinement plan and the values a refinement run is stated in (FR-028-AC-15 to AC-17).
pub mod refinement;

// The identity of a bounded-shadow harness and its refinement obligation (FR-028-AC-14, AC-18).
pub mod shadow;

// The leaf bindings of a composite shadow identity (FR-025-AC-9).
pub mod leaf_binding;
