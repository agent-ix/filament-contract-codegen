//! The request and result vocabulary of Kani obligation negotiation (FR-015): the items a
//! request names, the records it returns and the reasons an item has no harness. A leaf inside
//! `generate/`: it imports no family.

use filament_contract_model::{
    CheckedModelFieldsError, CheckedNodeId, CheckedNodeTag, CheckedOccurrence,
    CheckedPackageIncomplete, CheckedPackageLimit, CheckedPackageRefusal, CheckedPackageV2,
    CheckedSourceMapEntry, CheckedTraversalBudgetError, ContractPackageV1, TypeInvariantFormRow,
};
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use serde::{Serialize, Serializer};

use super::{
    checked_rule::{
        CheckedRuleHarness, CheckedRuleHarnessIndex, CheckedRuleInputs, CheckedRuleKind,
        CheckedRuleRecord, SelectedCheckedRule,
    },
    rule_function::RuleFunctionLink,
};

use crate::kani::abi::KaniUnwind;
use crate::{
    core::contract_package::ContractDriverResultSelection,
    core::identity::HarnessSymbol,
    core::requirement::{RequirementGuard, RequirementOccurrence},
    kani::identity::{
        KaniCollectionObligationHarness, KaniScalarObligationHarness,
        KaniV2ClauseObligationHarness, ObligationKind, StateFrameHarness, V2ClauseClaimField,
        V2ClauseObligationClaim, V2ClauseSelection,
    },
    oracle::claim::{ClaimMap, UpstreamBlocker},
    oracle::scalar::{ClaimDerivationRefusal, ExactScalarClaim, ExactScalarRefusal},
};

/// Largest number of items one request may negotiate.
pub const MAX_OBLIGATION_ITEMS: usize = 256;

/// Largest accepted loop unwind bound.
pub const MAX_OBLIGATION_UNWIND: u32 = 1024;

/// Render the complete structural node path without recursive formatting.
#[implements("FR-039-AC-13")]
pub(super) fn node_label(node: &CheckedNodeId) -> impl std::fmt::Display + '_ {
    struct Label<'a>(&'a CheckedNodeId);

    impl std::fmt::Display for Label<'_> {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            if let Ok(key) = fsl_package::wire_id::structural_key(self.0) {
                write!(formatter, "{key}")
            } else {
                write!(
                    formatter,
                    "{}:[invalid path]:{}",
                    self.0.package, self.0.ordinal
                )
            }
        }
    }

    Label(node)
}

#[cfg(test)]
mod structural_label_tests {
    use super::node_label;
    use filament_contract_model::{CheckedNodeId, CheckedNodePathSegment};
    use ix_trace_rs::trace;
    use std::sync::Arc;

    #[trace("FR-039-AC-13")]
    #[test]
    fn structural_labels_preserve_keys_and_keep_the_invalid_path_text() {
        use CheckedNodePathSegment::{Dependency, Index, Name, Node, Operand};
        let id = |path| CheckedNodeId {
            package: "root".into(),
            path,
            ordinal: 7,
        };
        let child = Arc::new(CheckedNodeId {
            package: "child".into(),
            path: vec![Name("leaf".into())],
            ordinal: 11,
        });
        assert_eq!(
            node_label(&id(vec![Name("name".into())])).to_string(),
            "root:[\"name\",]:7"
        );
        assert_eq!(
            node_label(&id(vec![Node(Arc::clone(&child)), Node(child)])).to_string(),
            "root:[node(child:[\"leaf\",]:11),node(child:[\"leaf\",]:11),]:7"
        );
        for segment in [
            Index(0),
            Operand(0),
            Dependency {
                package: "dependency".into(),
                node: 0,
            },
        ] {
            for path in [
                vec![segment.clone()],
                vec![Node(Arc::new(id(vec![segment])))],
            ] {
                assert_eq!(node_label(&id(path)).to_string(), "root:[invalid path]:7");
            }
        }
    }
}

/// Which of a state clause's two harnesses a [`ObligationItem::StateFrame`] item asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateFrameRole {
    /// The operation-contract harness: the clause's comparison between the pre-state and the
    /// post-state. Its record's kind is [`ObligationKind::Postcondition`].
    Contract,
    /// The frame-effect harness: every state field the frame does not grant is left unchanged.
    /// Its record's kind is [`ObligationKind::Frame`].
    Frame,
}

impl StateFrameRole {
    /// The obligation kind a record of this role carries.
    pub const fn obligation_kind(self) -> ObligationKind {
        match self {
            Self::Contract => ObligationKind::Postcondition,
            Self::Frame => ObligationKind::Frame,
        }
    }
}

/// One item to negotiate.
#[derive(Clone, Copy, Debug)]
pub enum ObligationItem<'a> {
    /// A checked selection without bound inputs for a generator.
    CheckedRule(SelectedCheckedRule<'a>),
    /// A checked selection together with the inputs for its generator.
    BoundCheckedRule {
        /// The rule selected by family and exact occurrence in a checked package.
        rule: SelectedCheckedRule<'a>,
        /// The bound inputs that must agree with the selected family.
        inputs: CheckedRuleInputs<'a>,
    },
    /// A bounded state-method request, optionally selecting a separate state constraint.
    ConstrainedMethod {
        /// Exact admitted selections, complete state/census and implementation bindings.
        request: &'a constrained::ConstrainedMethodRequest<'a>,
    },
    /// One admitted V2 state clause, selected by its checked node identity.
    V2Clause {
        /// The admitted package.
        package: &'a CheckedPackageV2,
        /// The selected state clause.
        clause: &'a CheckedNodeId,
        /// FSL's producer-issued identity and the separately selected obligation record
        /// (FR-015-AC-48).
        claim: &'a V2ClauseObligationClaim,
        /// Link required when the clause harness calls its operation.
        link: Option<RuleFunctionLink<'a>>,
        /// Optional caller-declared proof-dependency census for this clause.
        dependencies: Option<&'a [crate::kani::census::ProofDependencyRequest<'a>]>,
    },
    /// One role of one `postcondition` `state_clause` of an admitted package. The inputs are
    /// those of [`StateFrameRequest`](crate::kani::generate::frame::StateFrameRequest), and the
    /// request's unwind bound applies. The item selects its own FSL link.
    StateFrame {
        /// The admitted package.
        package: &'a CheckedPackageV2,
        /// The `state`/`state_clause` node of a `postcondition` clause.
        clause: &'a CheckedNodeId,
        /// The harness asked for.
        role: StateFrameRole,
        /// FSL's producer-issued identity of this item's own role, carried unchanged into the
        /// harness (FR-015-AC-141). Negotiation compares no identity across items and
        /// classification does not read it.
        obligation: &'a ObligationIdentity,
        /// FSL binding export and directory of the user crate.
        link: RuleFunctionLink<'a>,
    },
    /// One selected occurrence in an FR-014 exact scalar claim map.
    ScalarClaim {
        /// The admitted V2 source whose indexed identities the claim map retains.
        source: &'a CheckedPackageV2,
        /// The admitted package the claim map was generated from.
        package: &'a ContractPackageV1,
        /// The claim map.
        claim_map: &'a ClaimMap<ExactScalarClaim>,
        /// The claimed node.
        node_id: &'a CheckedNodeId,
        /// Index of this selected occurrence in the claim map; its node must match `node_id`.
        claim_index: usize,
        /// The caller's selected result occurrence, or `NotApplicable` for a direct node claim.
        result_selection: &'a ContractDriverResultSelection,
        /// The occurrence's path condition, outermost guard first; empty for a direct claim.
        path_condition: &'a [RequirementGuard],
        /// The routed item's FSL occurrence key; `None` for a direct claim.
        requirement_occurrence: Option<&'a RequirementOccurrence>,
    },
    /// One reachability application of an admitted `state_clause`, located by its argument path.
    GraphClaim {
        /// The admitted package.
        package: &'a CheckedPackageV2,
        /// The state clause node containing the application. Two clauses with one structure are
        /// one node, so the node alone does not name a claim.
        node_id: &'a CheckedNodeId,
        /// Which source occurrence of that node the claim is. A node with two occurrences (one
        /// structure declared under two clause names) yields two items.
        occurrence: &'a CheckedOccurrence,
        /// Argument positions from the clause condition to the application; the condition
        /// itself has the empty path.
        argument_path: &'a [usize],
    },
    /// One selected forall/exists occurrence in an admitted V2 function or state-clause body.
    /// Only invariant state clauses currently have standalone collection proofs.
    CollectionClaim {
        /// The admitted package.
        package: &'a CheckedPackageV2,
        /// The selected function or state clause whose body contains the claim.
        function_id: &'a CheckedNodeId,
        /// The exact quantifier node selected for this item.
        node_id: &'a CheckedNodeId,
    },
}

/// A complete negotiation and generation request.
#[derive(Clone, Copy, Debug)]
pub struct KaniObligationRequest<'a> {
    /// Resource ceilings recorded by every generated harness.
    pub ceilings: crate::kani::identity::ProofCeilings,
    /// Items, in the order records are reported.
    pub items: &'a [ObligationItem<'a>],
    /// Loop unwind policy: an explicit bounded value or the Kani toolchain default.
    pub unwind: KaniUnwind,
}

/// A request that cannot be negotiated at all; no item is accounted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KaniObligationError {
    /// Generation stopped at the caller's original traversal denial or cancellation.
    Stopped(CheckedTraversalBudgetError),
    /// The exact checked-node comparison could not allocate its traversal stack.
    CheckedSelectionAllocation {
        /// Bytes in the failed allocation request.
        requested: usize,
    },
    /// The request names no items.
    EmptyRequest,
    /// The request names more than [`MAX_OBLIGATION_ITEMS`] items.
    TooManyItems {
        /// Items named.
        count: usize,
    },
    /// The unwind bound is outside `1..=MAX_OBLIGATION_UNWIND`.
    InvalidUnwind {
        /// The requested bound.
        unwind: u32,
    },
    /// The tractability table the request names does not load; nothing is generated.
    TractabilityTable(crate::kani::tractability::TractabilityLoadError),
}

/// The IR item a record is about.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum ObligationSubject {
    /// A V2 node.
    CheckedNode {
        /// The node.
        node_id: CheckedNodeId,
        /// Its FSL source correspondence.
        source_map: Vec<CheckedSourceMapEntry>,
    },
}

/// A symbolic domain the IR carries for a refused V2 item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "domain", rename_all = "snake_case")]
pub enum DerivedDomain {
    /// An inclusive integer range read from an `integer_range` bound.
    IntegerRange {
        /// The bound node.
        bound: CheckedNodeId,
        /// Inclusive lower bound, canonical decimal.
        lower: String,
        /// Inclusive upper bound, canonical decimal.
        upper: String,
    },
    /// A bound of a form with no `kani::any` range encoding.
    NotSymbolic {
        /// The bound node.
        bound: CheckedNodeId,
        /// Its form.
        form: String,
    },
}

/// Why a `let`, `if` or `case` of a V2 clause has no harness.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum V2ClauseControlReason {
    /// A `let` binds a value of a family other than native Integer or Boolean.
    LetValueNotNativeScalar,
    /// An `if` selects between branches of a family other than native Integer or Boolean.
    IfBranchNotNativeScalar,
    /// A `case` over a union with a payload-carrying member.
    CaseUnionPayloadNotSupported,
    /// A `case` over an arity-0 union whose arms are of a family other than native Integer or Boolean.
    CaseArmNotNativeScalar,
    /// A `case` whose scrutinee is not an operation parameter of an arity-0 union.
    CaseScrutineeNotParameter,
}

/// Why a function call inside a checked clause is not lowered in this stage.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum V2ClauseFunctionRefusalReason {
    /// The target is recursive or belongs to a recursive call cycle.
    Recursive,
    /// The target is selected from an imported dependency package.
    Imported,
    /// The imported package identity is absent from the current package's lock.
    DependencyNotSelected,
    /// The imported node is absent from the selected package or is not a callable function.
    TargetNotAdmitted,
    /// A signature-only function has no admitted body and therefore cannot be evaluated.
    CallNotEvaluable,
}

/// Why an option read of a V2 clause has no harness (FR-054).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionNotLoweredReason {
    /// A payload leaf is of a family other than Boolean or a bounded integer.
    PayloadNotScalar,
    /// An option of an option, or a record or tuple payload holding an option leaf.
    NestedOption,
    /// A record field read as an option: the checked package types a `field?` slot and a required
    /// `Option<T>` field alike as an option, so both are refused here, and either can hold `null`
    /// besides present and absent.
    NullablePresence,
    /// An option operation other than `present` and `value`.
    OptionOperationNotLowered,
}

/// A linked operation slot to which a checked type invariant applies.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeInvariantSlot {
    /// The method's linked receiver.
    Receiver,
    /// An argument named in the admitted operation declaration.
    Argument(String),
    /// The operation's returned value.
    Result,
}

/// The original admitted invariant and the linked slot checked by a proof.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TypeInvariantAttribution {
    /// Admitted owner, clause, body, receiver parameter and effective applicability.
    pub invariant: TypeInvariantFormRow,
    /// Original clause identity in the selected model document.
    pub clause_identity: String,
    /// The original clause node's canonical origin, when supplied.
    pub clause_origin: Option<String>,
    /// The original clause node's canonical authored source span, when supplied.
    pub clause_source_span: Option<String>,
    /// Slot in the linked operation.
    pub slot: TypeInvariantSlot,
}

/// Why the selected rule's type invariants could not be rendered.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeInvariantRefusal {
    /// The admitted package did not supply a complete type-invariant table.
    Unavailable,
    /// The caller's original traversal stopped before a complete read.
    Budget {
        /// Original exhausted charge or cancellation, with its locus and paid prefix.
        #[serde(serialize_with = "serialize_traversal_budget")]
        source: Box<CheckedTraversalBudgetError>,
    },
    /// An admitted allocation could not be made.
    Allocation {
        /// Requested bytes.
        bytes: usize,
    },
    /// The original clause provenance cannot be retained within the artifact ceiling.
    Provenance,
    /// The named invariant does not have a supported linked value or expression.
    Unsupported(Box<TypeInvariantAttribution>),
}

/// Serialize the original typed traversal stop without reducing it to a diagnostic string.
pub fn serialize_traversal_budget<S: Serializer>(
    error: &CheckedTraversalBudgetError,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use CheckedTraversalBudgetError::{Cancelled, Exhausted, ReadStorageExhausted};
    use serde::ser::SerializeStruct;

    let mut held = serializer.serialize_struct("CheckedTraversalBudgetError", 6)?;
    match error {
        Exhausted {
            denied,
            bound,
            paid,
            locus,
        } => {
            held.serialize_field("code", "exhausted")?;
            held.serialize_field("resource", &format!("{:?}", denied.kind))?;
            held.serialize_field("requested", &denied.amount.to_string())?;
            held.serialize_field("bound", bound)?;
            held.serialize_field("paid", &(paid.work, paid.storage))?;
            held.serialize_field("locus", &format!("{locus:?}"))?;
        }
        ReadStorageExhausted {
            requested,
            bound,
            paid,
            read_storage_paid,
            locus,
        } => {
            held.serialize_field("code", "read_storage_exhausted")?;
            held.serialize_field("requested", &requested.to_string())?;
            held.serialize_field("bound", bound)?;
            held.serialize_field("paid", &(paid.work, paid.storage))?;
            held.serialize_field("read_storage_paid", read_storage_paid)?;
            held.serialize_field("locus", &format!("{locus:?}"))?;
        }
        Cancelled { cause, paid, locus } => {
            held.serialize_field("code", "cancelled")?;
            held.serialize_field("cause", &format!("{cause:?}"))?;
            held.serialize_field("paid", &(paid.work, paid.storage))?;
            held.serialize_field("locus", &format!("{locus:?}"))?;
        }
    }
    held.end()
}

/// Why a well-formed item has no harness.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum UnsupportedObligation {
    /// A typed view could not be joined to an exact selected slot and lowered.
    TypedValueView {
        /// The checked rule's name.
        name: String,
        /// The exact selected occurrence.
        occurrence: Box<RequirementOccurrence>,
        /// The typed admission failure.
        reason: crate::kani::generate::typed_value::TypedValueViewRefusal,
    },
    /// The selected rule family has no generator for this request.
    CheckedRule {
        /// The checked rule family.
        kind: CheckedRuleKind,
        /// The rule's checked name.
        name: String,
        /// The exact refused occurrence.
        occurrence: Box<RequirementOccurrence>,
    },
    /// The selected invariant has no transition-proof generator.
    InvariantTransition {
        /// The rule's checked name.
        name: String,
        /// The exact refused occurrence.
        occurrence: Box<RequirementOccurrence>,
    },
    /// The invariant's bound operation-link collection is incomplete or contains a foreign link.
    InvariantOperationLink {
        /// The selected invariant name.
        invariant: String,
        /// The operation that is missing, duplicated, or outside the selected context.
        operation: String,
        /// Stable reason for rejecting the collection.
        reason: InvariantOperationLinkReason,
    },
    /// A checked preservation premise or assertion cannot be represented by the linked harness.
    InvariantOperationPredicate {
        /// The operation being proved.
        operation: String,
        /// The checked invariant, precondition, postcondition, or frame that could not be read.
        node_id: CheckedNodeId,
    },
    /// The selected state constraint's population census cannot establish whether a peer exists.
    InvariantConstraintPopulation {
        /// The operation being proved.
        operation: String,
        /// The selected state constraint.
        node_id: CheckedNodeId,
        /// The population whose bound is absent or unreadable.
        population: String,
    },
    /// A selected state constraint is not a current, unpointed constraint of this invariant context.
    InvariantConstraintSelection {
        /// The selected invariant's checked name.
        invariant: String,
        /// The refused constraint node.
        node_id: CheckedNodeId,
        /// Why the selected node cannot constrain this preservation proof.
        reason: InvariantConstraintSelectionReason,
    },
    /// An operation clause cannot call the selected Rust implementation.
    RuleFunction {
        /// The failing linkage step and the name of its element.
        source: filament_codegen_rule_function::ResolveError,
    },
    /// Type invariants were unavailable or could not be checked for this operation.
    TypeInvariant {
        /// Selected model operation or rule name.
        operation: String,
        /// The original refusal, including the invariant and slot when available.
        reason: TypeInvariantRefusal,
    },
    /// The method cannot preserve its complete domain or owning oracle semantics.
    ConstrainedMethod {
        /// Original typed method refusal.
        reason: constrained::ConstrainedMethodRefusal,
    },
    /// The authentic V2 clause contains a native-ineligible source operation.
    NativeV2ClauseCapability {
        /// Source-associated typed native capability refusal.
        refusal: crate::oracle::clause::V2ClauseRefusal,
    },
    /// The complete integer operand population exceeds the selected native capacity.
    NativeIntegerCapacity {
        /// Authentic source operation.
        node_id: CheckedNodeId,
        /// Confirmed operation identity.
        operation_identity: String,
        /// Complete original operand intervals.
        operands: Vec<crate::core::native_integer::NativeIntegerIntervalDecision>,
    },
    /// A generated native `i128` intermediate may overflow for its declared operand ranges.
    NativeIntegerIntermediateOverflow {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The source operation whose derived range exceeds `i128`.
        operation_identity: String,
    },
    /// The independently selected claim's record disagrees with the selected clause; refused
    /// before any harness is generated, whatever the structural identity (FR-015-AC-48).
    V2ClauseClaimMismatch {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The record member that differs.
        field: V2ClauseClaimField,
        /// The selected clause's own parameters and state reads, named when the difference is
        /// in one of them. This is CG's selection, a diagnostic: it is not an independent
        /// claim, and a caller that copies it back proves nothing about its own selection.
        selected: Option<V2ClauseSelection>,
    },
    /// Distinct complete V2 clause identities produced the same bounded module symbol.
    V2ClauseHarnessSymbolCollision {
        /// Selected clause node whose shortened symbol is ambiguous.
        node_id: CheckedNodeId,
    },
    /// The claim's obligation `NodeKey` is not the key CG resolves for the selected clause node
    /// from the admitted package (FR-015-AC-135); refused before any record comparison
    /// (FR-015-AC-136). It names the clause node only: neither key and no selection.
    V2ClauseNodeKeyMismatch {
        /// Selected clause node.
        node_id: CheckedNodeId,
    },
    /// A Boolean value clause is outside the bounded clause reader's supported forms.
    V2ValueClauseNotRendered {
        /// Selected clause node.
        node_id: CheckedNodeId,
    },
    /// A declared parameter does not have a finite machine-representable population.
    V2ValueClauseParameterNotBounded {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The parameter with the unsupported domain.
        parameter: CheckedNodeId,
    },
    /// A declared parameter has an empty inclusive range.
    V2ValueClauseEmptyRange {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The parameter with the empty range.
        parameter: CheckedNodeId,
    },
    /// This V2 clause cannot be represented by the bounded clause renderer.
    V2ClauseConditionNotRendered {
        /// Selected clause node.
        node_id: CheckedNodeId,
    },
    /// The selected postcondition's complete effective operation read refused.
    V2ClauseOperationRead {
        /// Selected postcondition.
        node_id: CheckedNodeId,
        /// Original typed census refusal with its code, context, work and limit.
        #[serde(serialize_with = "constrained::serialize_census")]
        source: filament_contract_model::CheckedOperationReadError,
    },
    /// The clause's anchor or ordered binders disagree with its effective signature.
    V2ClauseSignatureMismatch {
        /// Selected postcondition.
        node_id: CheckedNodeId,
    },
    /// The declared produced result has no supported finite machine domain.
    V2ClauseResultDomainUnsupported {
        /// Selected postcondition.
        node_id: CheckedNodeId,
    },
    /// A postcondition request omits an admitted precondition of the same anchor.
    V2ClauseMissingSiblingPrecondition {
        /// Selected postcondition.
        node_id: CheckedNodeId,
        /// Admitted precondition absent from the request.
        precondition: CheckedNodeId,
    },
    /// An admitted sibling is requested but has no supported clause harness.
    V2ClauseUnsupportedSiblingPrecondition {
        /// Selected postcondition.
        node_id: CheckedNodeId,
        /// Admitted precondition with an unsupported disposition.
        precondition: CheckedNodeId,
    },
    /// The scalar postcondition renderer cannot yet embed a supported sibling requires.
    V2ClauseSiblingRequiresNotRendered {
        /// Selected postcondition.
        node_id: CheckedNodeId,
        /// Supported precondition whose requires cannot be represented.
        precondition: CheckedNodeId,
    },
    /// An admitted V2 clause uses an operator outside the clause harness grammar.
    V2ClauseOperatorNotSupported {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// Exact owning node of the first unsupported operator when the checked walk retains it.
        /// This can belong to an admitted dependency package for an expanded function call.
        operator_node_id: Option<CheckedNodeId>,
        /// Exact checked operator identity found in the clause body.
        operation_identity: String,
    },
    /// A checked function call is outside the same-package acyclic subset.
    V2ClauseFunctionNotSupported {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// Function name as retained by the checked declaration/reference.
        function_name: String,
        /// Closed refusal class for the staged function-call lowering.
        reason: V2ClauseFunctionRefusalReason,
    },
    /// An admitted V2 clause reads an option the clause harness does not lower (FR-054-AC-10 to
    /// FR-054-AC-13).
    OptionNotLowered {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The checked node of the option operation that was refused, or the clause node when the
        /// walk reached the operation without a node.
        option_node_id: CheckedNodeId,
        /// The closed reason the option read is refused.
        reason: OptionNotLoweredReason,
        /// The offending value family or option operation identity.
        detail: String,
    },
    /// An admitted V2 clause holds a `let`, `if` or `case` whose shape the clause harness does not
    /// lower (FR-015-AC-160 to FR-015-AC-163 and FR-015-AC-171).
    V2ClauseControlNotSupported {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The control node when the walk reached it through a reference, else the clause node.
        control_node_id: CheckedNodeId,
        /// The control operation identity.
        operation_identity: String,
        /// The closed reason the control is refused.
        reason: V2ClauseControlReason,
    },
    /// An admitted V2 clause holds an operation that a current measured row records as not
    /// finishing under Kani at or above the operation's width (FR-056-AC-4).
    V2ClauseNotTractable {
        /// Selected clause node.
        node_id: CheckedNodeId,
        /// The refused operation's catalog id.
        operation_identity: String,
        /// The operation's width in bits after range propagation.
        width_bits: u32,
        /// The route of the refused clause, the one the matching row measured.
        route: crate::kani::tractability::IntegerRoute,
        /// The measured row as recorded, with the tool versions it records, if any, and its generator and kernel versions.
        row: Box<crate::kani::tractability::TractabilityRow>,
    },
    /// A surviving renderer could not assemble or serialize a harness after admitting its item.
    /// Distinct from the resource and syntax grounds below.
    RenderFailed,
    /// The generated harness source exceeds
    /// [`MAX_GENERATED_SOURCE_BYTES`](crate::core::artifact::MAX_GENERATED_SOURCE_BYTES), the same
    /// bounded-resource ceiling every other generator in this crate enforces. Distinct from
    /// [`Self::InvalidGeneratedSyntax`]: a resource ceiling is not a generator defect.
    ResourceLimitExceeded {
        /// The generated source's length in bytes.
        bytes: usize,
    },
    /// The generated harness source is within the size ceiling but failed `syn::parse_file` --
    /// invalid Rust rather than a resource ceiling. Distinct from [`Self::ResourceLimitExceeded`]
    /// for the same reason.
    ///
    /// Known narrowing: [`ObligationDisposition`]
    /// has no inconclusive-equivalent arm, so this generator defect is reported through the same
    /// `ObligationDisposition::Unsupported` as every genuine refusal -- a real generator defect
    /// reaching this ground is currently indistinguishable from an honest one. Restructuring
    /// `ObligationDisposition`'s terminal-state semantics to carry that distinction is out of
    /// scope for this change.
    InvalidGeneratedSyntax {
        /// The `syn::parse_file` error text.
        error: String,
    },
    /// An IR bound admits no value.
    UnsatisfiableBound {
        /// The bound node.
        bound: CheckedNodeId,
        /// Its form.
        form: String,
        /// Its lower bound.
        lower: String,
        /// Its upper bound.
        upper: String,
    },
    /// The operation identity is caller-declared, so its law is not checked by the IR.
    CallerDeclaredOperation {
        /// The declared operation.
        operation_identity: String,
        /// The missing upstream transport.
        blocked_on: UpstreamBlocker,
        /// The domains the IR does carry.
        derived_domains: Vec<DerivedDomain>,
    },
    /// The operation identity is IR-confirmed, but this generator has no Kani harness renderer
    /// for its family yet (today: every family but `IntegerArithmetic`), or the claim map is one
    /// this generator did not produce.
    OperationNotRendered {
        /// The confirmed operation.
        operation_identity: String,
        /// The domains the IR does carry.
        derived_domains: Vec<DerivedDomain>,
    },
    /// An enum comparison has no harness: the owner route supplies no exact finite encoding of
    /// its declaration (FR-049), or the harness generator refused it.
    EnumComparisonNotRendered {
        /// The refusal's stable name: a capability name or an ill-typed cause.
        cause: String,
        /// The enum the item names, when it names one.
        enum_name: String,
        /// The owner's or generator's reason.
        detail: String,
    },
    /// A float operation has no harness: it is an arithmetic operation that is not a supported
    /// row, or its operands are not drawn parameters (FR-053).
    FloatOperationNotRendered {
        /// The refusal's stable name: a capability name.
        cause: String,
        /// The operation identity the item names.
        operation: String,
        /// The measured row or reason.
        detail: String,
    },
    /// A graph claim has no faithful symbolic encoding.
    GraphClaimNotRendered {
        /// The state clause containing the claim.
        clause_id: CheckedNodeId,
        /// The occurrence of that clause node the claim names.
        occurrence: CheckedOccurrence,
        /// Argument path identifying the application within the condition.
        argument_path: Vec<usize>,
        /// Exact refusal ground.
        reason: GraphUnsupportedReason,
    },
    /// A checked collection claim could not be lowered without changing its source semantics.
    CollectionClaimNotRendered {
        /// The selected quantifier.
        node_id: CheckedNodeId,
        /// Typed refusal ground.
        reason: CollectionUnsupportedReason,
    },
    /// The operation identity is IR-confirmed and its checked bound is an integer range, but one
    /// of its inclusive endpoints, or a literal operand's value (then both `lower` and `upper`),
    /// does not fit `i64`, so no `kani::any::<i64>()` argument can be constrained to it.
    DomainNotRepresentableInI64 {
        /// The confirmed operation.
        operation_identity: String,
        /// Inclusive lower bound, canonical decimal.
        lower: String,
        /// Inclusive upper bound, canonical decimal.
        upper: String,
    },
    /// The operation identity is IR-confirmed, but no operand values the harness would assume
    /// give a result inside the result range: every exact result lies in
    /// `[reachable_lower, reachable_upper]`, disjoint from `[lower, upper]`. A harness would pass
    /// with its non-vacuity cover unmet by any input, so none is rendered.
    ResultBoundUnreachable {
        /// The confirmed operation.
        operation_identity: String,
        /// The result range's inclusive lower bound.
        lower: i64,
        /// The result range's inclusive upper bound.
        upper: i64,
        /// The least exact result over the operand ranges, canonical decimal.
        reachable_lower: String,
        /// The greatest exact result over the operand ranges, canonical decimal.
        reachable_upper: String,
    },
    /// A guard of the item's path condition is not lowered into the harness, so the harness
    /// would test the claim off its path. FR-022 owns when this arises.
    PathGuardNotLowered {
        /// The first guard, outermost first, that is not lowered.
        guard: RequirementOccurrence,
        /// Why the guard is not lowered.
        reason: PathGuardRefusal,
    },
    /// The item's path condition empties a parameter's domain, so the occurrence lies on a path
    /// no input reaches. FR-022 owns when this arises.
    PathConditionUnsatisfiable {
        /// The guard at which the domain became empty.
        guard: Box<RequirementOccurrence>,
        /// The parameter node, in the authenticated V2 source frame.
        parameter: Box<CheckedNodeId>,
        /// The parameter's declared domain.
        declared: crate::kani::identity::ScalarGuardDomain,
    },
    /// A reachable node family has no finite encoding.
    NoFiniteEncoding {
        /// The node.
        node_id: CheckedNodeId,
        /// Its family.
        node_tag: &'static str,
    },
    /// A reachable node family awaits upstream semantics.
    BlockedOnUpstream {
        /// The node.
        node_id: CheckedNodeId,
        /// Its family.
        node_tag: &'static str,
        /// The upstream issue.
        issue: UpstreamBlocker,
    },
    /// The node carries no derivable FR-014 descriptor (FR-022), so no oracle was built for it.
    NoDerivableClaim {
        /// The node.
        node_id: CheckedNodeId,
        /// Why derivation refused.
        reason: ClaimDerivationRefusal,
    },
    /// The FR-014 oracle refused for another reason.
    OracleRefused {
        /// The FR-014 refusal.
        refusal: ExactScalarRefusal,
    },
    /// A V2 scalar-claim item's graph node carries a tag/form pair this generator does not model
    /// as a contract role. [`ObligationKind::Frame`] is the only pair `classify_node` recognizes
    /// (`state`/`frame`); every other node reaching this ground is present in the graph -- a node
    /// absent from the graph entirely is refused instead as [`InvalidObligationItem::UnknownNode`]
    /// (see `refuse_unknown_node_kind`), a distinct code from this one -- but would otherwise have
    /// been accounted with a null `kind` and no typed reason naming what was unrecognized.
    /// `generate_exact_scalar_oracles` already refuses every node whose own tag is
    /// not `expression` before it could reach a successful claim, so this ground is a second,
    /// independent gate against the same drift: an IR revision that adds a node kind this
    /// generator has not been taught, or a claim map assembled by another caller, is refused by
    /// name here too rather than depending on that other gate alone.
    UnknownNodeKind {
        /// The unrecognized node.
        node_id: CheckedNodeId,
        /// The node's own family.
        node_tag: String,
        /// The node's own form within that family.
        semantic_form: String,
    },
    /// The single-clause state and frame engine refused the clause for a ground that has no
    /// code of its own here: a condition shape, a frame effect, a clause field's bound, a
    /// malformed clause or a lowering refusal. It is not [`Self::NoFiniteEncoding`], which says
    /// a node family has no finite encoding: the shapes this reason carries have one that this
    /// arm does not render. Serialized as `code: state_frame_refused` with the refusal's own
    /// snake_case code beside it, never the IR record.
    StateFrameRefused {
        /// The engine's refusal.
        refusal: StateFrameRefusal,
    },
}

/// Stable reason that a state-constraint selector is outside the supported proof form.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantConstraintSelectionReason {
    /// The selected node is not an admitted state-clause node.
    MissingNode,
    /// The selected node is not a `constraint` clause.
    WrongKind,
    /// The constraint is anchored to another model context.
    WrongContext,
    /// The constraint names an execution point other than the current state.
    WrongExecutionPoint,
    /// The selected node is not admitted as a claim occurrence.
    WrongRole,
    /// The exact selected source occurrence is absent from the package source map.
    MissingOccurrence,
}

/// Why one invariant operation link collection cannot cover its checked context.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantOperationLinkReason {
    /// The context census contains an operation with no link.
    Missing,
    /// More than one entry names the same checked operation.
    Duplicate,
    /// An entry names an operation outside the selected context.
    Foreign,
    /// The operation's frame binding does not match the selected operation node.
    WrongFrame,
}

/// Why a guard of an item's path condition is not lowered.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathGuardRefusal {
    /// The guard's context root has no `lowered` accounting record in the admitted package.
    GuardRootNotLowered,
    /// The lowered guard is neither a Boolean parameter nor a supported integer comparison.
    UnsupportedGuardForm,
    /// A lowered comparison reads an integer parameter with no bounded domain.
    UnboundedGuardOperand {
        /// The parameter node, in the authenticated V2 source frame.
        parameter: CheckedNodeId,
    },
    /// A lowered comparison's literal does not fit `i64`.
    GuardLiteralNotI64 {
        /// The literal, canonical decimal.
        value: String,
    },
}

/// Why an item is not a valid request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum InvalidObligationItem {
    /// A selected method or its complete initial/binding provision is invalid.
    ConstrainedMethod {
        /// Original typed method-selection refusal.
        reason: constrained::ConstrainedMethodRefusal,
    },
    /// A declared dependency has an empty or control-bearing identity.
    EmptyProofDependencyIdentity {
        /// Zero-based index in the declared census.
        index: usize,
    },
    /// A declared dependency repeats an earlier proof identity.
    DuplicateProofDependencyIdentity {
        /// Zero-based index of the repeated entry.
        index: usize,
        /// Zero-based index of the first entry.
        first_index: usize,
    },
    /// A dependency kind, retained state, and path declaration disagree.
    InconsistentProofDependency {
        /// Zero-based index in the declared census.
        index: usize,
    },
    /// Contract obligations accept only separately required proofs.
    NonRequiredProofDependency {
        /// Zero-based index in the declared census.
        index: usize,
    },
    /// The admitted ContractPackage names a different checked source.
    ScalarSourceMismatch,
    /// The selected scalar driver position does not match admitted accounting.
    ScalarPositionMismatch,
    /// A scalar claim has no selected own-result occurrence.
    ScalarResultMissing,
    /// The selected application, conversion, or context root is not represented together.
    ScalarContextMismatch,
    /// The admitted selected scalar claim could not be derived.
    ScalarDerivationFailed,
    /// A value clause's occurrence is not a `claim` or `declaration` occurrence the checked
    /// node carries.
    ValueClauseOccurrenceMismatch,
    /// A value clause's node has no Boolean result type.
    ValueClauseNotBoolean,
    /// A value clause's node is not an `expression` node (a function declaration, for one, is
    /// not a form: FSpec FR-484 "Forms").
    ValueClauseNotExpression,
    /// The selected declaration is not the callable that owns this exact clause occurrence.
    ValueClauseCallableMismatch,
    /// The item repeats an earlier item.
    DuplicateItem {
        /// Index of the first occurrence.
        first_index: usize,
    },
    /// The selected claim index is absent or names another node, or (see
    /// `refuse_unknown_node_kind`) the claim
    /// naming it has no entry in the admitted graph -- the same code
    /// [`ExactScalarRefusal::InvalidInput`] already reports for "the node is not in the admitted
    /// graph" through `classify_claim`'s `Refused` arm.
    UnknownNode,
    /// The claim map was not generated from the package.
    PackageMismatch,
    /// The model census lacks a referenced field or holds an unsupported field name.
    InvalidStateField {
        /// The offending name.
        name: String,
    },
    /// The unwind bound is outside `1..=MAX_OBLIGATION_UNWIND` where the item's own engine
    /// checks it.
    InvalidStateUnwind {
        /// The offending bound.
        unwind: u32,
    },
    /// `StateFrame` items name more than one admitted package.
    MixedStatePackages,
}

/// Per-item negotiation outcome.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "disposition", rename_all = "snake_case")]
pub enum ObligationDisposition {
    /// One harness is emitted.
    Supported {
        /// Its proof function symbol.
        harness_symbol: HarnessSymbol,
    },
    /// An invariant item emits one proof per checked operation.
    SupportedInvariant {
        /// Proof functions in checked model operation order.
        harness_symbols: Vec<HarnessSymbol>,
    },
    /// An unbounded type has no bounding domain.
    RequiresBound {
        /// The unbounded type.
        unbounded_type: CheckedNodeId,
    },
    /// No harness is emitted.
    Unsupported {
        /// Why.
        reason: UnsupportedObligation,
    },
    /// The item is invalid; the whole request is rejected.
    InvalidRequest {
        /// Why.
        reason: InvalidObligationItem,
    },
}

/// Typed reasons a graph claim cannot produce a harness (FR-015-AC-107, FR-015-AC-108).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum GraphUnsupportedReason {
    /// The clause is not a state clause, or the path does not name a reachability application.
    MissingClaim,
    /// The admitted claim has no available population selection.
    PopulationUnavailable,
    /// The population accessor refused the application.
    PopulationAccessorRefused {
        /// The typed accessor error.
        refusal: GraphAccessorRefusal,
    },
    /// `select_population` refused the claim's selector.
    PopulationSelectionRefused {
        /// The typed selection outcome.
        refusal: GraphPopulationRefusal,
    },
    /// The relationship-end accessor refused the application.
    RelationshipEndRefused {
        /// The typed accessor error.
        refusal: GraphAccessorRefusal,
    },
    /// The condition or operands cannot be encoded faithfully.
    UnsupportedClaimShape,
    /// An enum comparison occurs in a reachability predicate.
    EnumPredicateNotLowered,
    /// The population's object type is not the selected edge's source and destination type.
    PopulationTypeMismatch,
    /// A `reaches_field` application's field is absent from the declaring type's admitted model
    /// fields, or has no member type.
    FieldNotAdmitted,
    /// A `reaches_field` application's field is not a `Reference`, `Option` of a `Reference` or
    /// `Collection` of `Reference` elements.
    FieldEdgeNotReference,
    /// A precondition or postcondition graph claim: no operation-clause harness is defined for
    /// graph claims, so it settles `unsupported` rather than render invariant semantics.
    OperationClauseNotSupported,
    /// The inclusive domain does not fit the harness representation.
    DomainNotRepresentable {
        /// The authored population maximum, as authored decimal text.
        population_maximum: String,
        /// The authored edge upper bound.
        edge_upper: u64,
    },
    /// Two distinct complete graph identities share the same Rust symbols.
    HarnessSymbolCollision,
    /// The request's memory ceiling cannot hold the complete symbolic domain.
    DomainExceedsMemoryCeiling {
        /// Storage the complete domain needs.
        required: u64,
        /// The request's ceiling.
        supplied: u64,
    },
    /// The loop bound cannot cover the complete declared domain.
    UnwindBelowDomain {
        /// Unwind the domain needs.
        required: u64,
        /// The request's unwind.
        supplied: u32,
    },
}

/// Typed errors of the owner's population and relationship-end accessors.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphAccessorRefusal {
    /// The application node is absent from the graph.
    UnknownNode,
    /// The node is not a `filament.op.model.reaches` or `filament.op.model.reaches_field`
    /// application.
    NotReachesApplication,
    /// The application's population no longer resolves.
    UnresolvedPopulation,
    /// The application's relationship end no longer resolves.
    UnresolvedEnd,
}

/// Non-finite and invalid outcomes of `select_population` for a claim's selector.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphPopulationRefusal {
    /// The selector names another package.
    ForeignPackage,
    /// The binding is absent.
    StaleBinding,
    /// The binding is not a population.
    NotPopulation,
    /// The `Type` occurrence is absent.
    MissingOccurrence,
    /// The object type cannot be resolved.
    UnknownClosureUnresolvedObjectType,
    /// The subtype closure cannot be resolved.
    UnknownClosureUnresolvedSubtypeClosure,
}

/// Typed reasons a collection claim has no exact symbolic layout or predicate renderer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionUnsupportedReason {
    /// A checked collection expression has no exact renderer for its operand shape.
    ExpressionNotSupported {
        /// The operation or checked node form at which lowering stopped.
        operation: String,
        /// The exact node that could not be lowered.
        node_id: CheckedNodeId,
    },
    /// A machine collection operation has no Exact agreement row for this admitted domain.
    MissingOperationAgreementProof {
        /// The checked operation whose machine implementation cannot be selected.
        operation: String,
        /// The Exact-to-machine agreement obligation that remains unproved.
        proof: String,
    },
    /// The function, quantifier, projection, or binder shape is not a supported closed form.
    UnsupportedClaimShape,
    /// Two distinct complete collection identities produced the same bounded Rust/Kani symbols.
    HarnessSymbolCollision,
    /// The selected projection did not resolve in admitted model fields.
    FieldNotAdmitted,
    /// The field is not a supported bounded ordered collection of Boolean or bounded integer elements.
    UnsupportedFieldType,
    /// A collection has enum elements, whose composite ABI is outside direct enum slots.
    EnumCollectionElementNotLowered,
    /// An unread or selected object field cannot be constructed and validated exactly.
    UnsupportedObjectState,
    /// An operation parameter has no supported finite primitive subject ABI.
    UnsupportedOperationParameter,
    /// The operation result has no supported primitive subject ABI.
    UnsupportedOperationResult,
    /// A same-anchor precondition has no supported whole-object evaluation.
    UnsupportedSiblingPrecondition {
        /// The exact admitted precondition whose body cannot be evaluated.
        precondition: CheckedNodeId,
    },
    /// The request omitted a same-anchor precondition required by the subject call.
    MissingSiblingPrecondition {
        /// The exact admitted precondition omitted by the request.
        precondition: CheckedNodeId,
    },
    /// The element interval has no values.
    UnsatisfiableElementDomain,
    /// A unique field's declared maximum exceeds its finite distinct-value capacity.
    UniqueElementCapacityExceeded {
        /// Number of distinct values in the admitted element domain.
        capacity: u64,
        /// Authored maximum collection cardinality.
        declared_maximum: u64,
    },
    /// A checked endpoint cannot be represented by the runner's current i64 witness ABI.
    DomainNotRepresentableInI64,
    /// A checked cardinality cannot be represented by the target Rust array ABI.
    DomainNotRepresentableInHarness,
    /// The backend unwind is too small to execute every admitted sequence length plus loop exit.
    UnwindBelowCollectionBound {
        /// Required unwind count (`maximum_length + 1`).
        required: u64,
        /// Requested backend unwind count.
        supplied: u32,
    },
    /// The minimum storage for symbolic slots exceeds the request's resident-memory ceiling.
    SymbolicDomainExceedsMemoryCeiling {
        /// Element storage plus the symbolic length slot, in bytes.
        minimum_required_bytes: u64,
        /// The request's resident-memory ceiling, in bytes.
        ceiling_bytes: u64,
    },
}

/// Accounting for one requested item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObligationRecord {
    /// Position in the request.
    pub request_index: usize,
    /// Contract role, when the IR states one.
    pub kind: Option<ObligationKind>,
    /// The IR item.
    pub subject: ObligationSubject,
    /// Exact selection for an item sent through the checked-rule dispatcher.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_rule: Option<CheckedRuleRecord>,
    /// Outcome.
    pub disposition: ObligationDisposition,
}

/// The result of one negotiated request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KaniObligationOutcome {
    /// No item was invalid; one harness per supported record, in request order.
    Emitted {
        /// Every item's record, in request order.
        records: Vec<ObligationRecord>,
        /// V2 IR-confirmed exact-scalar claim harnesses.
        scalar_harnesses: Vec<KaniScalarObligationHarness>,
        /// State-clause harnesses, one per `supported` `StateFrame` record, in request order.
        state_frame_harnesses: Vec<StateFrameHarness>,
        /// Admitted V2 collection claim harnesses, in request order.
        collection_harnesses: Vec<KaniCollectionObligationHarness>,
        /// Admitted V2 graph claim harnesses, in request order.
        graph_harnesses: Vec<crate::kani::identity::KaniGraphObligationHarness>,
        /// Admitted V2 clause harnesses in request order.
        v2_clause_harnesses: Vec<KaniV2ClauseObligationHarness>,
        /// Method-qualified state harnesses; ordinary execution refuses this family.
        constrained_harnesses:
            Vec<crate::kani::identity::constrained::KaniConstrainedMethodHarness>,
    },
    /// At least one item was invalid; no harness bytes are returned.
    Rejected {
        /// Every item's record, in request order.
        records: Vec<ObligationRecord>,
    },
}

impl KaniObligationOutcome {
    /// Every item's record, in request order.
    #[must_use]
    pub fn records(&self) -> &[ObligationRecord] {
        match self {
            Self::Emitted { records, .. } | Self::Rejected { records } => records,
        }
    }

    /// Borrow the original harness emitted for this request position.
    #[must_use]
    #[implements("FR-015-AC-175")]
    pub fn checked_rule_harness(&self, request_index: usize) -> Option<CheckedRuleHarness<'_>> {
        let Self::Emitted {
            records,
            state_frame_harnesses,
            v2_clause_harnesses,
            collection_harnesses,
            graph_harnesses,
            ..
        } = self
        else {
            return None;
        };
        let rule = records.get(request_index)?.checked_rule.as_ref()?;
        match rule.harness? {
            CheckedRuleHarnessIndex::Clause(index) => {
                let harness = v2_clause_harnesses.get(index)?;
                match rule.kind {
                    CheckedRuleKind::Condition => Some(CheckedRuleHarness::Condition(harness)),
                    CheckedRuleKind::ValueClause => Some(CheckedRuleHarness::ValueClause(harness)),
                    CheckedRuleKind::Record => Some(CheckedRuleHarness::Record(harness)),
                    CheckedRuleKind::Frame
                    | CheckedRuleKind::Collection
                    | CheckedRuleKind::Graph
                    | CheckedRuleKind::Invariant
                    | CheckedRuleKind::Unsupported => None,
                }
            }
            CheckedRuleHarnessIndex::InvariantClauses { start, end } => {
                if rule.kind == CheckedRuleKind::Invariant {
                    Some(CheckedRuleHarness::Invariant(
                        v2_clause_harnesses.get(start..end)?,
                    ))
                } else {
                    None
                }
            }
            CheckedRuleHarnessIndex::Frame(index) => state_frame_harnesses
                .get(index)
                .map(CheckedRuleHarness::Frame),
            CheckedRuleHarnessIndex::Collection(index) => collection_harnesses
                .get(index)
                .map(CheckedRuleHarness::Collection),
            CheckedRuleHarnessIndex::CollectionOperation(index) => v2_clause_harnesses
                .get(index)
                .map(CheckedRuleHarness::CollectionOperation),
            CheckedRuleHarnessIndex::Graph(index) => {
                graph_harnesses.get(index).map(CheckedRuleHarness::Graph)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The single-clause state and frame engine's refusals, and their one mapping to a record
// ---------------------------------------------------------------------------

/// A frame effect the state and frame engine has no finite encoding for.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedFrameEffect {
    /// The frame creates an object type.
    Creates,
    /// The frame deletes an object type.
    Deletes,
    /// The frame grants a relationship.
    Relationship,
    /// The frame grants a field of a type other than the clause's object.
    ForeignField,
}

/// The six refusal arms of Contract IR's lowering record, and not its `Lowered` arm: a value of
/// this type cannot hold a lowered node, so the mapping to a record has no row for one. Built
/// from IR's record by an exhaustive `match` with no wildcard arm. The fields are IR's own public
/// field types; IR's own refusal and incomplete records are carried for the caller and never
/// serialized, and the limit kind is serialized by name beside `limit` and `consumed`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "arm", rename_all = "snake_case")]
pub enum StateFrameLoweringRefusal {
    /// A reachable node's family is outside the lowering profile.
    Unsupported {
        /// The requested node.
        node_id: CheckedNodeId,
        /// The first unsupported reachable node.
        unsupported_node_id: CheckedNodeId,
        /// Its family.
        #[serde(serialize_with = "serialize_node_tag")]
        node_tag: CheckedNodeTag,
    },
    /// A reachable unbounded type has no reachable bounding domain.
    RequiresBound {
        /// The requested node.
        node_id: CheckedNodeId,
        /// The first unbounded reachable type.
        unbounded_type: CheckedNodeId,
    },
    /// The requested node is not in the admitted graph.
    InvalidInput {
        /// The requested node.
        node_id: CheckedNodeId,
    },
    /// A reachable node body refused re-validation.
    InvalidBody {
        /// The requested node.
        node_id: CheckedNodeId,
        /// The node whose body refused.
        body_node_id: CheckedNodeId,
        /// The term validator's refusal.
        #[serde(skip)]
        refusal: Box<CheckedPackageRefusal>,
    },
    /// A reachable node body stopped at a validation limit.
    BodyIncomplete {
        /// The requested node.
        node_id: CheckedNodeId,
        /// The node whose body stopped.
        body_node_id: CheckedNodeId,
        /// The term validator's limit stop.
        #[serde(skip)]
        incomplete: CheckedPackageIncomplete,
    },
    /// The request exceeded its work budget or the byte limit the package was read under.
    Failed {
        /// The requested node.
        node_id: CheckedNodeId,
        /// The limit that failed, serialized by its snake_case name so `limit` and `consumed` say
        /// what they count.
        #[serde(serialize_with = "serialize_limit_kind")]
        limit_kind: CheckedPackageLimit,
        /// The ceiling.
        limit: u64,
        /// The counter at the failed charge.
        consumed: u64,
    },
}

fn serialize_node_tag<S: Serializer>(
    tag: &CheckedNodeTag,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(tag.as_wire())
}

/// The snake_case name of a lowering limit. Exhaustive, so a kind IR adds fails to compile here.
fn serialize_limit_kind<S: Serializer>(
    limit: &CheckedPackageLimit,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match limit {
        CheckedPackageLimit::Bytes => "bytes",
        CheckedPackageLimit::Nodes => "nodes",
        CheckedPackageLimit::Edges => "edges",
        CheckedPackageLimit::Occurrences => "occurrences",
        CheckedPackageLimit::Diagnostics => "diagnostics",
        CheckedPackageLimit::Work => "work",
    })
}

/// Why the single-clause state and frame engine produced no harness.
///
/// Serialized with the snake_case `code` of the variant and the node, field and effect it names.
/// No IR record is serialized.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum StateFrameRefusal {
    /// An owner view cannot supply the checked state frame slot.
    TypedValueView {
        /// The checked rule's name.
        name: String,
        /// The exact selected occurrence.
        occurrence: Box<RequirementOccurrence>,
        /// The typed admission failure.
        reason: crate::kani::generate::typed_value::TypedValueViewRefusal,
    },
    /// The FSL link or Rust implementation cannot be used for this frame.
    RuleFunction {
        /// The failing linkage step and the name of its element.
        source: filament_codegen_rule_function::ResolveError,
    },
    /// The frame ABI cannot enforce the selected operation's type invariants.
    TypeInvariant {
        /// The selected model operation.
        operation: String,
        /// The original refusal, including any applicable invariant and slot.
        reason: TypeInvariantRefusal,
    },
    /// The unwind bound is outside `1..=MAX_OBLIGATION_UNWIND`.
    UnwindOutOfRange {
        /// The requested bound.
        unwind: u32,
    },
    /// A field name in the admitted model is not a Rust identifier.
    InvalidField {
        /// The offending name.
        name: String,
    },
    /// Lowering did not produce the clause: an unsupported family, a missing bound or an
    /// unknown node.
    NotLowered {
        /// The refusal arm of IR's lowering record, boxed to keep the refusal small.
        refusal: Box<StateFrameLoweringRefusal>,
    },
    /// The node is not a `state`/`state_clause` node.
    NotAStateClause {
        /// The node.
        node: CheckedNodeId,
        /// The node's family.
        node_tag: String,
        /// The node's form.
        semantic_form: String,
    },
    /// The clause is an invariant or a precondition.
    NotAPostcondition {
        /// The clause kind the node names.
        clause: String,
    },
    /// A node does not have the shape FSpec FR-341 and FR-342 fix, a field name read from the
    /// graph is not a Rust identifier, or an operand names a node the graph does not hold.
    MalformedClause {
        /// The node that failed to decode.
        at: CheckedNodeId,
    },
    /// The condition is not one integer comparison of pre and post reads of one field.
    ConditionNotSupported {
        /// The node that is outside the supported shape.
        at: CheckedNodeId,
    },
    /// The two sides of the comparison read different fields.
    ObservationsDiffer {
        /// The left operand's field.
        left: String,
        /// The right operand's field.
        right: String,
    },
    /// Both sides of the comparison observe the same side of the operation.
    ObservationsSameSide,
    /// The frame has an effect with no finite encoding.
    FrameEffectUnsupported {
        /// The frame node.
        frame: CheckedNodeId,
        /// The effect.
        effect: UnsupportedFrameEffect,
    },
    /// The framed object's member for the clause's field declares no `i64` integer range.
    BoundNotResolved {
        /// The clause's field.
        field: String,
        /// Which ground, with the node it names when the member has one.
        cause: BoundNotResolvedCause,
    },
    /// A field the clause reads or the frame grants is not in the caller's state fields.
    UnknownStateField {
        /// The field.
        field: String,
    },
    /// The frame grants every state field, so it forbids no effect and there is nothing to
    /// assert.
    NothingForbidden {
        /// The frame node.
        frame: CheckedNodeId,
    },
    /// The generated source exceeds
    /// [`MAX_GENERATED_SOURCE_BYTES`](crate::core::artifact::MAX_GENERATED_SOURCE_BYTES).
    ResourceLimitExceeded {
        /// The generated size.
        bytes: usize,
    },
    /// The generated source does not parse as Rust.
    InvalidGeneratedSyntax {
        /// The parse error.
        error: String,
    },
    /// The identity record failed to serialize.
    RecordSerialization,
}

/// Why the framed object gives the clause's field no `i64` integer range: the one split of
/// [`StateFrameRefusal::BoundNotResolved`] that the mapping to a record keys on.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "ground", rename_all = "snake_case")]
pub enum BoundNotResolvedCause {
    /// The model field table could not be read for the declared object.
    ModelFieldsUnavailable {
        /// The model declaration object.
        object: CheckedNodeId,
        /// The accessor's exact error.
        #[serde(serialize_with = "serialize_model_fields_error")]
        error: CheckedModelFieldsError,
    },
    /// A present model field does not have a representable `i64` range.
    ModelMemberNotI64Range {
        /// The model declaration object.
        object: CheckedNodeId,
        /// The field's name.
        field: String,
        /// Why its member type is not a representable range.
        reason: Box<ModelMemberRangeReason>,
    },
    /// The object has no member of the field's name.
    MemberAbsent {
        /// The framed object whose field is missing.
        object: CheckedNodeId,
    },
}

fn serialize_model_fields_error<S: Serializer>(
    error: &CheckedModelFieldsError,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Wire<'a> {
        UnknownNode,
        NotModelObjectType,
        AmbiguousField { name: &'a str },
        MissingDeclaringNode { field_identity: &'a str },
        AmbiguousDeclaringNode { field_identity: &'a str },
    }
    match error {
        CheckedModelFieldsError::UnknownNode => Wire::UnknownNode,
        CheckedModelFieldsError::NotModelObjectType => Wire::NotModelObjectType,
        CheckedModelFieldsError::AmbiguousField(name) => Wire::AmbiguousField { name },
        CheckedModelFieldsError::MissingDeclaringNode { field_identity } => {
            Wire::MissingDeclaringNode { field_identity }
        }
        CheckedModelFieldsError::AmbiguousDeclaringNode { field_identity } => {
            Wire::AmbiguousDeclaringNode { field_identity }
        }
    }
    .serialize(serializer)
}

/// Why a present model field has no `i64` range.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum ModelMemberRangeReason {
    /// No checked member type was derived.
    NoMemberType,
    /// The checked member type is not an integer range.
    NonRangeType,
    /// The inclusive `i128` endpoints cannot both fit `i64`.
    EndpointOutsideI64 {
        /// Inclusive lower endpoint.
        lower: i128,
        /// Inclusive upper endpoint.
        upper: i128,
    },
}

impl std::fmt::Display for StateFrameRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TypedValueView { name, reason, .. } => {
                write!(formatter, "typed value view for {name}: {reason:?}")
            }
            Self::RuleFunction { source } => source.fmt(formatter),
            Self::TypeInvariant { operation, reason } => {
                write!(formatter, "type invariants for {operation}: {reason:?}")
            }
            Self::UnwindOutOfRange { unwind } => {
                write!(
                    formatter,
                    "unwind bound {unwind} is outside 1..={MAX_OBLIGATION_UNWIND}"
                )
            }
            Self::InvalidField { name } => {
                write!(
                    formatter,
                    "`{name}` is not a distinct Rust field identifier"
                )
            }
            Self::NotLowered { refusal } => {
                write!(formatter, "the clause did not lower: {refusal:?}")
            }
            Self::NotAStateClause {
                node_tag,
                semantic_form,
                ..
            } => {
                write!(
                    formatter,
                    "node is `{node_tag}`/`{semantic_form}`, not state/state_clause"
                )
            }
            Self::NotAPostcondition { clause } => {
                write!(formatter, "clause kind `{clause}` is not a postcondition")
            }
            Self::MalformedClause { at } => {
                write!(formatter, "malformed clause at {}", node_label(at))
            }
            Self::ConditionNotSupported { at } => {
                write!(
                    formatter,
                    "condition is outside the supported shape at {}",
                    node_label(at)
                )
            }
            Self::ObservationsDiffer { left, right } => {
                write!(
                    formatter,
                    "the condition reads `{left}` and `{right}`, not one field"
                )
            }
            Self::ObservationsSameSide => {
                formatter.write_str("the condition compares two reads of the same side")
            }
            Self::FrameEffectUnsupported { frame, effect } => {
                write!(
                    formatter,
                    "frame {} has unsupported effect {effect:?}",
                    node_label(frame)
                )
            }
            Self::BoundNotResolved { field, cause } => {
                write!(
                    formatter,
                    "the object declares no i64 integer range for `{field}`: {cause:?}"
                )
            }
            Self::UnknownStateField { field } => {
                write!(formatter, "`{field}` is not a declared state field")
            }
            Self::NothingForbidden { frame } => {
                write!(
                    formatter,
                    "frame {} grants every state field",
                    node_label(frame)
                )
            }
            Self::ResourceLimitExceeded { bytes } => {
                write!(
                    formatter,
                    "generated source of {bytes} bytes exceeds the ceiling"
                )
            }
            Self::InvalidGeneratedSyntax { error } => {
                write!(formatter, "generated source does not parse: {error}")
            }
            Self::RecordSerialization => {
                formatter.write_str("the identity record did not serialize")
            }
        }
    }
}

impl std::error::Error for StateFrameRefusal {}

/// The disposition and reason a refusal of the single-clause engine takes as a record (FR-015,
/// the refusal-to-record table).
///
/// One total `match` over every [`StateFrameRefusal`] variant and every [`BoundNotResolvedCause`]
/// and [`StateFrameLoweringRefusal`] arm, with no wildcard arm, so a variant added to any of them
/// fails to compile until the table says where it goes. The `deny` below makes a wildcard arm a
/// lint error under `make lint`.
#[deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]
pub fn state_frame_disposition(refusal: StateFrameRefusal) -> ObligationDisposition {
    use BoundNotResolvedCause as Cause;
    use StateFrameLoweringRefusal as Lowering;
    let refused = |refusal| ObligationDisposition::Unsupported {
        reason: UnsupportedObligation::StateFrameRefused { refusal },
    };
    let unsupported = |reason| ObligationDisposition::Unsupported { reason };
    let invalid = |reason| ObligationDisposition::InvalidRequest { reason };
    match refusal {
        StateFrameRefusal::TypedValueView {
            name,
            occurrence,
            reason,
        } => unsupported(UnsupportedObligation::TypedValueView {
            name,
            occurrence,
            reason,
        }),
        // The lowering refusal is boxed, so it is read through a reference; the two arms that
        // keep a node clone it, and the arms that carry the refusal keep the box whole.
        StateFrameRefusal::NotLowered {
            refusal: ref lowering,
        } => match &**lowering {
            Lowering::RequiresBound { unbounded_type, .. } => {
                ObligationDisposition::RequiresBound {
                    unbounded_type: unbounded_type.clone(),
                }
            }
            Lowering::Unsupported {
                unsupported_node_id,
                node_tag,
                ..
            } => unsupported(UnsupportedObligation::NoFiniteEncoding {
                node_id: unsupported_node_id.clone(),
                node_tag: node_tag.as_wire(),
            }),
            Lowering::InvalidInput { .. } => invalid(InvalidObligationItem::UnknownNode),
            Lowering::InvalidBody { .. }
            | Lowering::BodyIncomplete { .. }
            | Lowering::Failed { .. } => refused(refusal),
        },
        StateFrameRefusal::NotAStateClause {
            node,
            node_tag,
            semantic_form,
        } => unsupported(UnsupportedObligation::UnknownNodeKind {
            node_id: node,
            node_tag,
            semantic_form,
        }),
        StateFrameRefusal::BoundNotResolved {
            cause:
                Cause::MemberAbsent { .. }
                | Cause::ModelFieldsUnavailable { .. }
                | Cause::ModelMemberNotI64Range { .. },
            ..
        }
        | StateFrameRefusal::RuleFunction { .. }
        | StateFrameRefusal::TypeInvariant { .. }
        | StateFrameRefusal::NotAPostcondition { .. }
        | StateFrameRefusal::MalformedClause { .. }
        | StateFrameRefusal::ConditionNotSupported { .. }
        | StateFrameRefusal::ObservationsDiffer { .. }
        | StateFrameRefusal::ObservationsSameSide
        | StateFrameRefusal::FrameEffectUnsupported { .. }
        | StateFrameRefusal::NothingForbidden { .. } => refused(refusal),
        StateFrameRefusal::ResourceLimitExceeded { bytes } => {
            unsupported(UnsupportedObligation::ResourceLimitExceeded { bytes })
        }
        StateFrameRefusal::InvalidGeneratedSyntax { error } => {
            unsupported(UnsupportedObligation::InvalidGeneratedSyntax { error })
        }
        StateFrameRefusal::RecordSerialization => unsupported(UnsupportedObligation::RenderFailed),
        StateFrameRefusal::InvalidField { name: field }
        | StateFrameRefusal::UnknownStateField { field } => {
            invalid(InvalidObligationItem::InvalidStateField { name: field })
        }
        StateFrameRefusal::UnwindOutOfRange { unwind } => {
            invalid(InvalidObligationItem::InvalidStateUnwind { unwind })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    fn node(seed: u8) -> CheckedNodeId {
        CheckedNodeId {
            package: "state-frame-test".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                format!("node-{seed}").into(),
            )],
            ordinal: 0,
        }
    }

    fn unsupported(reason: UnsupportedObligation) -> ObligationDisposition {
        ObligationDisposition::Unsupported { reason }
    }

    fn refused(refusal: StateFrameRefusal) -> ObligationDisposition {
        unsupported(UnsupportedObligation::StateFrameRefused { refusal })
    }

    fn invalid(reason: InvalidObligationItem) -> ObligationDisposition {
        ObligationDisposition::InvalidRequest { reason }
    }

    fn not_lowered(refusal: StateFrameLoweringRefusal) -> StateFrameRefusal {
        StateFrameRefusal::NotLowered {
            refusal: Box::new(refusal),
        }
    }

    fn unbound(cause: BoundNotResolvedCause) -> StateFrameRefusal {
        StateFrameRefusal::BoundNotResolved {
            field: "balance".to_owned(),
            cause,
        }
    }

    /// Every refusal the engine returns, with the disposition and reason the FR-015 table gives
    /// it, built directly: each `BoundNotResolved` ground the table separates, each of the six
    /// refusal arms of `NotLowered`, and the variants a request reaches only with a defective
    /// generator or a source over 1 MiB.
    fn table() -> Vec<(&'static str, StateFrameRefusal, ObligationDisposition)> {
        let refusal_detail = match filament_contract_model::CheckedPackageV2::read(
            b"{}",
            filament_contract_model::CheckedPackageReadLimits::bounded(),
            &filament_contract_model::CheckedPackageEvidence::new(),
        ) {
            filament_contract_model::CheckedPackageV2ReadResult::Refused(refusal) => refusal,
            other => panic!("an empty package is refused by the reader: {other:?}"),
        };
        let incomplete = CheckedPackageIncomplete {
            limit_kind: CheckedPackageLimit::Work,
            limit: 10,
            consumed: 11,
            path: None,
        };
        let same = |label, refusal: StateFrameRefusal| (label, refusal.clone(), refused(refusal));
        vec![
            (
                "unwind out of range",
                StateFrameRefusal::UnwindOutOfRange { unwind: 0 },
                invalid(InvalidObligationItem::InvalidStateUnwind { unwind: 0 }),
            ),
            same(
                "invalid rule function",
                StateFrameRefusal::RuleFunction {
                    source: filament_codegen_rule_function::ResolveError {
                        code: filament_codegen_rule_function::ResolveCode::InvalidFunction,
                        element: "Account::deposit".to_owned(),
                    },
                },
            ),
            (
                "invalid field",
                StateFrameRefusal::InvalidField {
                    name: "bad name".to_owned(),
                },
                invalid(InvalidObligationItem::InvalidStateField {
                    name: "bad name".to_owned(),
                }),
            ),
            (
                "unknown state field",
                StateFrameRefusal::UnknownStateField {
                    field: "audit".to_owned(),
                },
                invalid(InvalidObligationItem::InvalidStateField {
                    name: "audit".to_owned(),
                }),
            ),
            (
                "not lowered: requires bound",
                not_lowered(StateFrameLoweringRefusal::RequiresBound {
                    node_id: node(1),
                    unbounded_type: node(2),
                }),
                ObligationDisposition::RequiresBound {
                    unbounded_type: node(2),
                },
            ),
            (
                "not lowered: unsupported",
                not_lowered(StateFrameLoweringRefusal::Unsupported {
                    node_id: node(1),
                    unsupported_node_id: node(3),
                    node_tag: CheckedNodeTag::Temporal,
                }),
                unsupported(UnsupportedObligation::NoFiniteEncoding {
                    node_id: node(3),
                    node_tag: "temporal",
                }),
            ),
            (
                "not lowered: invalid input",
                not_lowered(StateFrameLoweringRefusal::InvalidInput { node_id: node(1) }),
                invalid(InvalidObligationItem::UnknownNode),
            ),
            same(
                "not lowered: invalid body",
                not_lowered(StateFrameLoweringRefusal::InvalidBody {
                    node_id: node(1),
                    body_node_id: node(4),
                    refusal: Box::new(refusal_detail),
                }),
            ),
            same(
                "not lowered: body incomplete",
                not_lowered(StateFrameLoweringRefusal::BodyIncomplete {
                    node_id: node(1),
                    body_node_id: node(4),
                    incomplete,
                }),
            ),
            same(
                "not lowered: failed",
                not_lowered(StateFrameLoweringRefusal::Failed {
                    node_id: node(1),
                    limit_kind: CheckedPackageLimit::Work,
                    limit: 10,
                    consumed: 11,
                }),
            ),
            (
                "not a state clause",
                StateFrameRefusal::NotAStateClause {
                    node: node(5),
                    node_tag: "state".to_owned(),
                    semantic_form: "frame".to_owned(),
                },
                unsupported(UnsupportedObligation::UnknownNodeKind {
                    node_id: node(5),
                    node_tag: "state".to_owned(),
                    semantic_form: "frame".to_owned(),
                }),
            ),
            same(
                "not a postcondition",
                StateFrameRefusal::NotAPostcondition {
                    clause: "precondition".to_owned(),
                },
            ),
            same(
                "malformed clause",
                StateFrameRefusal::MalformedClause { at: node(6) },
            ),
            same(
                "condition not supported",
                StateFrameRefusal::ConditionNotSupported { at: node(7) },
            ),
            same(
                "observations differ",
                StateFrameRefusal::ObservationsDiffer {
                    left: "balance".to_owned(),
                    right: "audit".to_owned(),
                },
            ),
            same(
                "observations same side",
                StateFrameRefusal::ObservationsSameSide,
            ),
            same(
                "frame creates",
                StateFrameRefusal::FrameEffectUnsupported {
                    frame: node(8),
                    effect: UnsupportedFrameEffect::Creates,
                },
            ),
            same(
                "frame deletes",
                StateFrameRefusal::FrameEffectUnsupported {
                    frame: node(8),
                    effect: UnsupportedFrameEffect::Deletes,
                },
            ),
            same(
                "frame grants a relationship",
                StateFrameRefusal::FrameEffectUnsupported {
                    frame: node(8),
                    effect: UnsupportedFrameEffect::Relationship,
                },
            ),
            same(
                "frame grants a foreign field",
                StateFrameRefusal::FrameEffectUnsupported {
                    frame: node(8),
                    effect: UnsupportedFrameEffect::ForeignField,
                },
            ),
            same(
                "bound not resolved: unknown model node",
                unbound(BoundNotResolvedCause::ModelFieldsUnavailable {
                    object: node(9),
                    error: CheckedModelFieldsError::UnknownNode,
                }),
            ),
            same(
                "bound not resolved: model accessor refusal",
                unbound(BoundNotResolvedCause::ModelFieldsUnavailable {
                    object: node(9),
                    error: CheckedModelFieldsError::NotModelObjectType,
                }),
            ),
            same(
                "bound not resolved: ambiguous model member",
                unbound(BoundNotResolvedCause::ModelFieldsUnavailable {
                    object: node(9),
                    error: CheckedModelFieldsError::AmbiguousField("balance".into()),
                }),
            ),
            same(
                "bound not resolved: missing declaring node",
                unbound(BoundNotResolvedCause::ModelFieldsUnavailable {
                    object: node(9),
                    error: CheckedModelFieldsError::MissingDeclaringNode {
                        field_identity: "Order/balance".into(),
                    },
                }),
            ),
            same(
                "bound not resolved: ambiguous declaring node",
                unbound(BoundNotResolvedCause::ModelFieldsUnavailable {
                    object: node(9),
                    error: CheckedModelFieldsError::AmbiguousDeclaringNode {
                        field_identity: "Order/balance".into(),
                    },
                }),
            ),
            same(
                "bound not resolved: model member without i64 range",
                unbound(BoundNotResolvedCause::ModelMemberNotI64Range {
                    object: node(9),
                    field: "balance".to_owned(),
                    reason: Box::new(ModelMemberRangeReason::NoMemberType),
                }),
            ),
            same(
                "bound not resolved: nonrange model member",
                unbound(BoundNotResolvedCause::ModelMemberNotI64Range {
                    object: node(9),
                    field: "balance".to_owned(),
                    reason: Box::new(ModelMemberRangeReason::NonRangeType),
                }),
            ),
            same(
                "bound not resolved: model member endpoint outside i64",
                unbound(BoundNotResolvedCause::ModelMemberNotI64Range {
                    object: node(9),
                    field: "balance".to_owned(),
                    reason: Box::new(ModelMemberRangeReason::EndpointOutsideI64 {
                        lower: i128::from(i64::MIN) - 1,
                        upper: -1,
                    }),
                }),
            ),
            same(
                "bound not resolved: member absent",
                unbound(BoundNotResolvedCause::MemberAbsent { object: node(9) }),
            ),
            same(
                "nothing forbidden",
                StateFrameRefusal::NothingForbidden { frame: node(8) },
            ),
            (
                "resource limit exceeded",
                StateFrameRefusal::ResourceLimitExceeded { bytes: 1_048_577 },
                unsupported(UnsupportedObligation::ResourceLimitExceeded { bytes: 1_048_577 }),
            ),
            (
                "invalid generated syntax",
                StateFrameRefusal::InvalidGeneratedSyntax {
                    error: "expected item".to_owned(),
                },
                unsupported(UnsupportedObligation::InvalidGeneratedSyntax {
                    error: "expected item".to_owned(),
                }),
            ),
            (
                "record serialization",
                StateFrameRefusal::RecordSerialization,
                unsupported(UnsupportedObligation::RenderFailed),
            ),
        ]
    }

    /// Every `StateFrameRefusal` variant, each `BoundNotResolved` ground and each `NotLowered`
    /// arm maps to the disposition and reason of the table; a mutant that moves any one to
    /// another disposition or reason fails its row. The mapping is one `match` with no wildcard
    /// arm: `deny(clippy::wildcard_enum_match_arm)` rejects one under `make lint`, and the
    /// inspection that follows this test parses the function.
    #[trace("FR-015-AC-66", "TC-025")]
    #[test]
    fn tc_025_every_state_frame_refusal_maps_to_the_disposition_the_table_gives() {
        let rows = table();
        // 17 variants, with `NotLowered` split into its 6 arms (+5), `BoundNotResolved` into its
        // 3 grounds (+2), with accessor and type causes (+6), and
        // `FrameEffectUnsupported` into its 4 effects (+3).
        assert_eq!(rows.len(), 17 + 5 + 2 + 6 + 3);
        for (label, refusal, expected) in rows {
            assert_eq!(state_frame_disposition(refusal), expected, "{label}");
        }

        // The reason serializes as `state_frame_refused` with the refusal's snake_case code and
        // the effect it names, and no IR record.
        let serialized = serde_json::to_value(refused(StateFrameRefusal::FrameEffectUnsupported {
            frame: node(8),
            effect: UnsupportedFrameEffect::ForeignField,
        }))
        .expect("the reason serializes");
        assert_eq!(
            serialized,
            serde_json::json!({
                "disposition": "unsupported",
                "reason": {
                    "code": "state_frame_refused",
                    "refusal": {
                        "code": "frame_effect_unsupported",
                        "frame": {"package": "state-frame-test", "path": ["node-8"], "ordinal": 0},
                        "effect": "foreign_field",
                    },
                },
            })
        );
        let lowering =
            serde_json::to_value(refused(not_lowered(StateFrameLoweringRefusal::Failed {
                node_id: node(1),
                limit_kind: CheckedPackageLimit::Work,
                limit: 10,
                consumed: 11,
            })))
            .expect("the reason serializes");
        assert_eq!(
            lowering["reason"]["refusal"],
            serde_json::json!({
                "code": "not_lowered",
                "refusal": {
                    "arm": "failed",
                    "node_id": {"package": "state-frame-test", "path": ["node-1"], "ordinal": 0},
                    "limit_kind": "work",
                    "limit": 10,
                    "consumed": 11,
                },
            })
        );
    }

    /// Whether a pattern matches everything its scrutinee holds: `_`, a bare binding, or an
    /// alternative holding either.
    fn is_catch_all(pattern: &syn::Pat) -> bool {
        match pattern {
            syn::Pat::Wild(_) => true,
            syn::Pat::Ident(ident) => ident.subpat.is_none(),
            syn::Pat::Or(alternatives) => alternatives.cases.iter().any(is_catch_all),
            _ => false,
        }
    }

    /// The patterns of every match arm under a function, however nested.
    #[derive(Default)]
    struct ArmPatterns(Vec<syn::Pat>);

    impl<'ast> syn::visit::Visit<'ast> for ArmPatterns {
        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            self.0.push(arm.pat.clone());
            syn::visit::visit_arm(self, arm);
        }
    }

    /// The mapping is a `match` with no wildcard arm: the function is parsed, carries
    /// `deny(clippy::wildcard_enum_match_arm)`, and none of its arms, at any depth, is `_` or a
    /// bare binding. A mutant that drops the `deny`, or that folds explicit patterns into
    /// `other => ...`, fails here.
    #[trace("FR-015-AC-66", "TC-025")]
    #[test]
    fn tc_025_the_state_frame_mapping_has_no_wildcard_or_binding_arm() {
        use syn::visit::Visit;
        let file = syn::parse_file(include_str!("outcome.rs")).expect("this file parses");
        let function = file
            .items
            .iter()
            .find_map(|item| match item {
                syn::Item::Fn(function) if function.sig.ident == "state_frame_disposition" => {
                    Some(function)
                }
                _ => None,
            })
            .expect("the mapping is in this file");
        let denied = function
            .attrs
            .iter()
            .filter(|attribute| attribute.path().is_ident("deny"))
            .filter_map(|attribute| match &attribute.meta {
                syn::Meta::List(list) => Some(list.tokens.to_string()),
                syn::Meta::Path(_) | syn::Meta::NameValue(_) => None,
            })
            .collect::<String>();
        assert!(
            denied.contains("wildcard_enum_match_arm"),
            "the mapping must deny a wildcard arm: {denied:?}"
        );
        let mut arms = ArmPatterns::default();
        arms.visit_item_fn(function);
        assert!(!arms.0.is_empty(), "the visitor must see the arms");
        assert!(
            !arms.0.iter().any(is_catch_all),
            "the mapping has a wildcard or binding arm"
        );
    }
}

#[cfg(test)]
mod declaring_node_error_tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-015-AC-66", "TC-025")]
    #[test]
    fn declaring_node_refusals_preserve_distinct_kinds_and_original_field_identity() {
        for (error, kind) in [
            (
                CheckedModelFieldsError::MissingDeclaringNode {
                    field_identity: "selected/Base/zeta".into(),
                },
                "missing_declaring_node",
            ),
            (
                CheckedModelFieldsError::AmbiguousDeclaringNode {
                    field_identity: "selected/Base/zeta".into(),
                },
                "ambiguous_declaring_node",
            ),
        ] {
            let cause = BoundNotResolvedCause::ModelFieldsUnavailable {
                object: serde_json::from_value(
                    serde_json::json!({"package":"test", "path":["Order"], "ordinal":0}),
                )
                .unwrap(),
                error,
            };
            let wire = serde_json::to_value(cause).unwrap();
            assert_eq!(
                wire["error"],
                serde_json::json!({"kind":kind,"field_identity":"selected/Base/zeta"})
            );
        }
    }
}

/// Optional state-method selection and its typed refusals.
pub mod constrained;
