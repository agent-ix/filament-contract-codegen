//! Admitted checked-package state-clause body access.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    mem::size_of,
    sync::Arc,
};

use super::checked_term::{
    aggregate_members, application, bound_members, literal, reference, with_reader_bounds,
};
use filament_contract_model::{
    ApplicationOperator, BoundedDomainForm, CheckedBindingNameKind, CheckedMemberType,
    CheckedMemberTypeView, CheckedModelFieldReadError, CheckedModelTupleReadError,
    CheckedNodeComparisonError, CheckedNodeId, CheckedNodeKind, CheckedOperationMember,
    CheckedPackageV2, CheckedSemanticNodeV2, CheckedTerm, CheckedTraversalBudget,
    CompositeTypeForm, FunctionForm, LiteralKind, ModelForm, NativeJoinLocus,
    NativeJoinLocusSource, ScalarTypeForm,
};
use filament_exact::{Bounds, Stop, StorageBudget};
use ix_trace_rs::implements;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ClauseInputSide {
    Current,
    Pre,
    Parameter,
    Result,
}

/// Which physical draw of a declared operand an input is: the operand itself, or one leaf of an
/// option operand (FR-054).
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ClauseLeaf {
    Whole,
    /// Low word of an exact signed Decimal coefficient.
    DecimalLow,
    /// High word of an exact signed Decimal coefficient.
    DecimalHigh,
    /// The presence draw of an option operand.
    Presence,
    /// A payload leaf of an option operand, by its path (empty for a scalar payload).
    Payload(String),
    /// One scalar position of a checked tuple parameter.
    TuplePosition {
        /// Checked tuple declaration that owns this position.
        declaration: CheckedNodeId,
        /// Zero-based authored position within that declaration.
        position: usize,
    },
    /// One finite scalar payload slot of a union parameter, in checked member/component order.
    UnionPayload {
        /// Checked operation parameter that owns the union value.
        parameter_node_id: CheckedNodeId,
        /// Authored union member containing the payload component.
        member: String,
        /// Zero-based component within that member.
        component: usize,
    },
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ClauseInput {
    pub name: String,
    pub leaf: ClauseLeaf,
    pub side: ClauseInputSide,
    pub declaring_node_id: Option<CheckedNodeId>,
    pub boolean: bool,
    pub lower: i128,
    pub upper: i128,
}

/// The admitted structural-recursion proof boundary of one checked function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FunctionRecursion {
    /// Position of the nonnegative measure parameter in declaration order.
    pub measure_parameter: usize,
    /// Greatest admitted value of that parameter. The Kani unwind is this plus the base case.
    pub maximum: u32,
}

#[derive(Clone, Debug)]
pub enum ClauseTerm {
    Boolean(bool),
    Integer(String),
    /// An authored Decimal spelling, retaining scale independently of magnitude.
    DecimalLiteral {
        coefficient: String,
        scale: u32,
    },
    /// A Decimal parameter's two-word coefficient, in low/high order.
    DecimalInput {
        words: Box<[ClauseInput; 2]>,
        scale: u32,
    },
    /// Apply the checked Decimal operation in its selected result domain.
    DecimalArithmetic {
        operation: DecimalClauseArithmetic,
        arguments: Vec<Self>,
        target: ClauseDecimalDomain,
    },
    /// Compare the numeric values of two checked Decimal operands.
    DecimalEquality {
        left: Box<Self>,
        right: Box<Self>,
    },
    Input(ClauseInput),
    Operation {
        identity: String,
        arguments: Vec<ClauseTerm>,
        result_bound: Option<(i128, i128)>,
    },
    /// A checked, same-package function or predicate call embedded in a rule clause.
    FunctionCall {
        /// The checked call occurrence, when this application has its own graph node.
        call_node_id: Option<CheckedNodeId>,
        /// The checked declaration identity, never a spelling-based lookup.
        function_node_id: CheckedNodeId,
        /// The selected package identity for this declaration, from the direct dependency lock or
        /// the current package for a local call.
        function_package_id: String,
        /// The declared function name retained for source maps and refusal messages.
        function_name: String,
        /// Deterministic helper symbol scoped to this selected checked rule.
        helper_name: String,
        /// Ordered formal parameter names and their Boolean/integer source type.
        parameters: Vec<(String, bool, i128, i128)>,
        /// Whether the checked declaration returns Boolean.
        result_boolean: bool,
        /// The admitted return interval for an integer-valued function.
        return_bound: Option<(i128, i128)>,
        /// The checked function body, absent only on the recursive edge.
        body: Option<Box<ClauseTerm>>,
        /// Present only for a direct, checked same-package recursive function.
        recursion: Option<FunctionRecursion>,
        /// Call-site arguments in the producer's parameter order.
        arguments: Vec<ClauseTerm>,
    },
    /// A bounded oracle expansion reached its recursion ceiling on a branch that must be dead
    /// under the admitted measure and strict-descent proof.
    RecursionBound {
        function_package_id: String,
        function_node_id: CheckedNodeId,
        function_name: String,
        result_boolean: bool,
        return_bound: Option<(i128, i128)>,
    },
    /// Integer quotient with the exact law selected by the checker.
    IntegerDivision {
        profile: filament_exact::DivisionProfile,
        dividend: Box<ClauseTerm>,
        divisor: Box<ClauseTerm>,
        result_bound: Option<(i128, i128)>,
    },
    /// `filament.op.option.value` of an option operand: the payload leaf, defined only where the
    /// presence draw is true.
    OptionValue {
        presence: ClauseInput,
        payload: ClauseInput,
    },
    /// A read of the innermost enclosing `let` binder, by the unique number the reader gave it.
    Binder {
        binder: usize,
    },
    /// `filament.op.control.let`: the value is evaluated once, outside the binder's scope, and the
    /// body reads it by `binder`.
    Let {
        binder: usize,
        value: Box<ClauseTerm>,
        body: Box<ClauseTerm>,
    },
    /// `filament.op.control.if`: only the selected branch is evaluated.
    If {
        condition: Box<ClauseTerm>,
        then: Box<ClauseTerm>,
        other: Box<ClauseTerm>,
    },
    /// `filament.op.control.case` over a union parameter: one member-index draw, payload draws for
    /// each member, and one body per member in declaration order. Only the selected arm is evaluated.
    Case {
        scrutinee: ClauseInput,
        payloads: Vec<Vec<ClauseInput>>,
        arms: Vec<ClauseCaseArm>,
    },
}

#[derive(Clone, Debug)]
pub struct ClauseCaseArm {
    /// Binder slots in the order they appear in the checked member pattern.
    pub binders: Vec<usize>,
    /// The selected member's body.
    pub body: ClauseTerm,
}

/// A Decimal arithmetic operation selected by the checked clause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecimalClauseArithmetic {
    Multiply,
    Round,
}

/// The retained Decimal result domain of a checked application.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClauseDecimalDomain {
    pub coefficient_min: String,
    pub coefficient_max: String,
    pub scale_min: u32,
    pub scale_max: u32,
    pub rounding: filament_exact::RoundingMode,
}

/// Read the original checked Decimal range and rounding policy.
pub fn decimal_clause_domain(
    package: &CheckedPackageV2,
    type_id: &CheckedNodeId,
) -> Option<ClauseDecimalDomain> {
    let members = aggregate_members(package.term(type_id))?;
    let [lower, upper, minimum, maximum, rounding] = bound_members(
        members,
        [
            "coefficient_min",
            "coefficient_max",
            "scale_min",
            "scale_max",
            "rounding",
        ],
    )?;
    Some(ClauseDecimalDomain {
        coefficient_min: literal(lower, LiteralKind::Integer)?.to_owned(),
        coefficient_max: literal(upper, LiteralKind::Integer)?.to_owned(),
        scale_min: literal(minimum, LiteralKind::Integer)?.parse().ok()?,
        scale_max: literal(maximum, LiteralKind::Integer)?.parse().ok()?,
        rounding: filament_exact::RoundingMode::from_code(literal(rounding, LiteralKind::Text)?)?,
    })
}

/// The checked fixed-scale parameter and its complete signed two-word draw.
pub fn decimal_clause_parameter(
    package: &CheckedPackageV2,
    parameter: &CheckedSemanticNodeV2,
) -> Option<([ClauseInput; 2], ClauseDecimalDomain)> {
    let domain = decimal_clause_domain(package, &parameter.semantic_type)?;
    if domain.scale_min != domain.scale_max {
        return None;
    }
    let lower = domain.coefficient_min.parse::<i128>().ok()?;
    let upper = domain.coefficient_max.parse::<i128>().ok()?;
    if lower > upper {
        return None;
    }
    let name = package
        .parameter_declaration(&parameter.node_id)
        .ok()?
        .name
        .to_string();
    let words = [ClauseLeaf::DecimalLow, ClauseLeaf::DecimalHigh].map(|leaf| ClauseInput {
        name: name.clone(),
        leaf,
        side: ClauseInputSide::Parameter,
        declaring_node_id: None,
        boolean: false,
        lower: i128::from(i64::MIN),
        upper: i128::from(i64::MAX),
    });
    Some((words, domain))
}

/// Option identities the clause readers lower (FR-054).
pub const OPTION_PRESENT: &str = "filament.op.option.present";
pub const OPTION_VALUE: &str = "filament.op.option.value";

/// The draws of one option operand: its presence and its payload leaves in checked-layout order.
struct OptionOperand {
    presence: ClauseInput,
    name: String,
    leaves: Arc<[OptionLeaf]>,
}

impl OptionOperand {
    fn payload_input(&self, leaf: &OptionLeaf) -> ClauseInput {
        ClauseInput {
            name: self.name.clone(),
            leaf: ClauseLeaf::Payload(leaf.path.clone()),
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: leaf.boolean,
            lower: leaf.lower,
            upper: leaf.upper,
        }
    }
}

/// One scalar leaf of an option payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptionLeaf {
    /// Empty for a scalar payload, a field name for a record leaf, or a decimal tuple position.
    pub path: String,
    pub boolean: bool,
    pub lower: i128,
    pub upper: i128,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TupleShape {
    /// Checked tuple positions in the declaration's authored order.
    pub positions: Arc<[TuplePosition]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TuplePosition {
    /// A Boolean member with domain 0 through 1.
    Boolean,
    /// A bounded integer member.
    Integer { lower: i128, upper: i128 },
    /// An unbounded integer member whose caller must provide a finite operation domain.
    Unbounded(CheckedNodeId),
    /// A member type that this scalar Kani path cannot draw.
    Unsupported(String),
}

/// What an option type's payload is.
#[derive(Clone)]
pub enum OptionShape {
    /// Boolean and bounded-integer leaves in the order supplied by their checked layout.
    Leaves(Arc<[OptionLeaf]>),
    /// A leaf of a family other than Boolean or a bounded integer, by its semantic form.
    NotScalar(String),
    /// An option of an option, or a payload leaf that is an option.
    Nested,
    /// An integer leaf with no declared bound.
    Unbounded(CheckedNodeId),
}

/// The payload shape of the option type `type_node`, or `None` when it is not an option type.
#[implements("FR-054-AC-24")]
pub fn option_shape(nodes: &ClauseGraphView<'_>, type_node: &CheckedNodeId) -> Option<OptionShape> {
    option_shape_in(nodes.package(), nodes, type_node)
}

/// The payload shape of an option type in an exact admitted package.
pub fn option_shape_in(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    type_node: &CheckedNodeId,
) -> Option<OptionShape> {
    let payload = option_payload_in(package, nodes, type_node)?;
    let payload_kind = nodes.kind_in(package, payload);
    if payload_kind == Some(CheckedNodeKind::Model(ModelForm::TupleValueType)) {
        if std::ptr::eq(package, nodes.package()) {
            if let Some(shape) = nodes.option_tuples.borrow().get(payload) {
                return Some(shape.clone());
            }
            if nodes.direct {
                return with_reader_bounds(|bounds, storage| {
                    nodes
                        .read_option_tuple(
                            payload,
                            &mut DirectRead { bounds, storage },
                            NativeJoinLocus {
                                source: NativeJoinLocusSource::Package,
                                form: "clause_option_tuple",
                            },
                        )
                        .ok()
                });
            }
        }
        return Some(OptionShape::NotScalar("tuple_value_type".to_owned()));
    }
    if payload_kind == Some(CheckedNodeKind::Model(ModelForm::RecordValueType)) {
        if std::ptr::eq(package, nodes.package()) {
            if let Some(shape) = nodes.option_records.borrow().get(payload) {
                return Some(shape.clone());
            }
        }
        if nodes.direct && std::ptr::eq(package, nodes.package()) {
            return with_reader_bounds(|bounds, storage| {
                nodes
                    .read_option_record(
                        payload,
                        &mut DirectRead { bounds, storage },
                        NativeJoinLocus {
                            source: NativeJoinLocusSource::Package,
                            form: "clause_option_record",
                        },
                    )
                    .ok()
            });
        }
        return Some(OptionShape::NotScalar("record_value_type".to_owned()));
    }
    let mut leaves = Vec::new();
    let mut unbounded = None;
    Some(finish_option_shape(
        payload_leaves(package, nodes, payload, "", &mut leaves, &mut unbounded, 0),
        leaves,
        unbounded,
    ))
}

/// The payload node referenced by an admitted Option type.
pub fn option_payload<'a>(
    nodes: &ClauseGraphView<'a>,
    type_node: &CheckedNodeId,
) -> Option<&'a CheckedNodeId> {
    option_payload_in(nodes.package(), nodes, type_node)
}

/// The payload node of an option type in an exact admitted package.
pub fn option_payload_in<'a>(
    package: &'a CheckedPackageV2,
    nodes: &ClauseGraphView<'a>,
    type_node: &CheckedNodeId,
) -> Option<&'a CheckedNodeId> {
    if nodes.kind_in(package, type_node)
        != Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Option))
    {
        return None;
    }
    let owner = nodes.package_for_node(package, type_node)?;
    let CheckedTerm::Aggregate { members, .. } = owner.term(type_node)? else {
        return None;
    };
    let [payload] = members.as_slice() else {
        return None;
    };
    reference(payload)
}

fn finish_option_shape(
    shape: Result<(), OptionShape>,
    mut leaves: Vec<OptionLeaf>,
    unbounded: Option<CheckedNodeId>,
) -> OptionShape {
    if let Err(refusal) = shape {
        return refusal;
    }
    if let Some(node) = unbounded {
        return OptionShape::Unbounded(node);
    }
    leaves.sort_by(|left, right| left.path.cmp(&right.path));
    OptionShape::Leaves(leaves.into())
}

fn option_member_family(member: &CheckedMemberTypeView<'_>) -> &'static str {
    match member {
        CheckedMemberTypeView::Boolean => "boolean",
        CheckedMemberTypeView::Integer => "integer",
        CheckedMemberTypeView::IntRange { .. } => "integer_range",
        CheckedMemberTypeView::Option(_) => "option",
        CheckedMemberTypeView::Float32 | CheckedMemberTypeView::Float64 => "float",
        CheckedMemberTypeView::String => "string",
        CheckedMemberTypeView::Uuid => "uuid",
        CheckedMemberTypeView::Timestamp => "timestamp",
        CheckedMemberTypeView::Bytes => "bytes",
        CheckedMemberTypeView::JsonObject => "json_object",
        CheckedMemberTypeView::Clock => "clock",
        CheckedMemberTypeView::ClockReference => "clock_reference",
        CheckedMemberTypeView::RationalRange { .. } => "rational_range",
        CheckedMemberTypeView::DecimalRange { .. } => "decimal_range",
        CheckedMemberTypeView::CarriedRational { .. } | CheckedMemberTypeView::Quantity(_) => {
            "quantity"
        }
        CheckedMemberTypeView::TextBounds { .. } => "text_bounds",
        CheckedMemberTypeView::Reference(_) => "reference",
        CheckedMemberTypeView::Record(_) => "record_value_type",
        CheckedMemberTypeView::Tuple(_) => "tuple_value_type",
        CheckedMemberTypeView::Variant(_) => "variant_type",
        CheckedMemberTypeView::Collection { .. } => "collection",
    }
}

fn payload_leaves(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    type_node: &CheckedNodeId,
    path: &str,
    out: &mut Vec<OptionLeaf>,
    unbounded: &mut Option<CheckedNodeId>,
    depth: usize,
) -> Result<(), OptionShape> {
    let owner = nodes
        .package_for_node(package, type_node)
        .ok_or(OptionShape::Nested)?;
    let node = nodes.node_in(owner, type_node).ok_or(OptionShape::Nested)?;
    let family = || OptionShape::NotScalar(node.semantic_form.to_string());
    match nodes.kind_in(package, type_node) {
        Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean)) => out.push(OptionLeaf {
            path: path.to_owned(),
            boolean: true,
            lower: 0,
            upper: 1,
        }),
        Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Integer)) => {
            if unbounded.is_none() {
                *unbounded = Some(type_node.clone());
            }
        }
        Some(CheckedNodeKind::BoundedDomain(BoundedDomainForm::IntegerRange)) => {
            let (lower, upper) = integer_bound(owner, type_node).ok_or_else(family)?;
            out.push(OptionLeaf {
                path: path.to_owned(),
                boolean: false,
                lower,
                upper,
            });
        }
        Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Option)) => {
            return Err(OptionShape::Nested);
        }
        Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Record)) if depth == 0 => {
            let CheckedTerm::Aggregate { members, .. } =
                owner.term(type_node).ok_or_else(family)?
            else {
                return Err(family());
            };
            for member in members {
                let CheckedTerm::Binding { name, value, .. } = member else {
                    return Err(family());
                };
                let leaf_type = reference(value).ok_or_else(family)?;
                payload_leaves(
                    package,
                    nodes,
                    leaf_type,
                    name.as_ref(),
                    out,
                    unbounded,
                    depth + 1,
                )?;
            }
        }
        _ => return Err(family()),
    }
    Ok(())
}

/// The inclusive bounds of an `integer_range` node.
pub fn integer_bound(package: &CheckedPackageV2, id: &CheckedNodeId) -> Option<(i128, i128)> {
    let CheckedTerm::Aggregate { members, .. } = package.term(id)? else {
        return None;
    };
    let number = |name| -> Option<i128> {
        let value = members.iter().find_map(|entry| match entry {
            CheckedTerm::Binding {
                name: actual,
                value,
                ..
            } if actual.as_ref() == name => Some(value.as_ref()),
            _ => None,
        })?;
        let CheckedTerm::Literal { value, .. } = value else {
            return None;
        };
        value.as_str()?.parse().ok()
    };
    Some((number("min")?, number("max")?))
}

/// Control identities the clause readers lower.
pub const CONTROL_LET: &str = "filament.op.control.let";
pub const CONTROL_IF: &str = "filament.op.control.if";
pub const CONTROL_CASE: &str = "filament.op.control.case";

pub struct ClauseCondition {
    pub term: ClauseTerm,
    pub inputs: Vec<ClauseInput>,
    pub condition_node_id: Option<CheckedNodeId>,
}

/// First occurrence of each checked graph node, retained for repeated clause lookups.
#[derive(Default)]
pub struct ClauseNodeIndex<'a> {
    nodes: BTreeMap<&'a CheckedNodeId, &'a CheckedSemanticNodeV2>,
}

impl<'a> ClauseNodeIndex<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep the first node for a duplicate identity.
    pub fn insert(&mut self, node: &'a CheckedSemanticNodeV2) {
        self.nodes.entry(&node.node_id).or_insert(node);
    }

    /// Look up an admitted node without scanning the graph again.
    pub fn node(&self, id: &CheckedNodeId) -> Option<&'a CheckedSemanticNodeV2> {
        self.nodes.get(id).copied()
    }
}

/// One admitted package and its node lookup, shared by clause planning and body reading.
pub struct ClauseGraphView<'a> {
    package: &'a CheckedPackageV2,
    index: ClauseNodeIndex<'a>,
    kinds: BTreeMap<&'a CheckedNodeId, CheckedNodeKind>,
    option_records: RefCell<BTreeMap<CheckedNodeId, OptionShape>>,
    option_tuples: RefCell<BTreeMap<CheckedNodeId, OptionShape>>,
    tuple_shapes: RefCell<BTreeMap<CheckedNodeId, TupleShape>>,
    integer: Option<&'a CheckedNodeId>,
    direct: bool,
}

/// Traversal budget of a read that has no caller context, under the generation-time reader bounds.
struct DirectRead<'a> {
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
}

impl CheckedTraversalBudget for DirectRead<'_> {
    type Error = Stop;

    fn bounds(&self) -> &Bounds {
        self.bounds
    }

    fn storage(&self) -> &StorageBudget {
        self.storage
    }
}

impl<'a> ClauseGraphView<'a> {
    /// The funded scalar view of a checked tuple declaration, if its shape was prepared.
    pub fn tuple_shape(&self, declaration: &CheckedNodeId) -> Option<TupleShape> {
        self.tuple_shapes.borrow().get(declaration).cloned()
    }

    /// Clone the tuple shapes retained by funded preparation for link consumers.
    ///
    /// The resolver reads the cached rows only; this accounts for the caller-owned copy and
    /// never revisits tuple member declarations.
    pub fn prepared_tuple_shapes_with_budget<B: CheckedTraversalBudget + ?Sized>(
        &self,
        budget: &mut B,
    ) -> Result<Option<Vec<(CheckedNodeId, TupleShape)>>, B::Error> {
        let shapes = self.tuple_shapes.borrow();
        let count = shapes.len();
        let bytes = count
            .checked_mul(size_of::<(CheckedNodeId, TupleShape)>())
            .unwrap_or(usize::MAX);
        super::traversal::poll(&budget)?;
        super::traversal::admit_bytes(&budget, (bytes) as u128)?;
        super::traversal::admit_bytes(&budget, (bytes as u128) as u128)?;
        let mut retained = Vec::new();
        if retained.try_reserve_exact(count).is_err() {
            return Ok(None);
        }
        retained.extend(
            shapes
                .iter()
                .map(|(declaration, shape)| (declaration.clone(), shape.clone())),
        );
        Ok(Some(retained))
    }

    /// Whether the checked conversion has a single integer operand and an integer result.
    #[implements("FR-015-AC-182", "FR-015-AC-183", "FR-015-AC-190")]
    pub fn integer_conversion(&self, arguments: &[CheckedTerm], result: &CheckedNodeId) -> bool {
        self.integer_conversion_in(self.package, arguments, result)
    }

    /// Whether a checked conversion uses integer facts from this exact admitted package.
    ///
    /// A caller may be reading a function body selected from a dependency. In that case the
    /// declaration, operand and result IDs all belong to the dependency package, even though the
    /// view itself was built for the root clause package.
    pub fn integer_conversion_in(
        &self,
        package: &'a CheckedPackageV2,
        arguments: &[CheckedTerm],
        result: &CheckedNodeId,
    ) -> bool {
        let integer = |ty| {
            matches!(
                self.kind_in_exact(package, ty),
                Some(
                    CheckedNodeKind::ScalarType(ScalarTypeForm::Integer)
                        | CheckedNodeKind::BoundedDomain(BoundedDomainForm::IntegerRange)
                )
            )
        };
        integer(result)
            && match arguments {
                [CheckedTerm::Reference { target }] => self
                    .node_in_exact(package, target)
                    .is_some_and(|operand| integer(&operand.semantic_type)),
                [CheckedTerm::Application { result_type, .. }] => integer(result_type),
                [CheckedTerm::Literal {
                    value_kind: LiteralKind::Integer,
                    ..
                }] => true,
                _ => false,
            }
    }

    pub fn new(package: &'a CheckedPackageV2) -> Self {
        match Self::try_new(package, || Ok::<(), std::convert::Infallible>(())) {
            Ok(mut view) => {
                view.direct = true;
                view
            }
            Err(never) => match never {},
        }
    }

    /// Admit each node before placing its borrowed key and kind in the view.
    pub fn try_new<E>(
        package: &'a CheckedPackageV2,
        mut admit_node: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut index = ClauseNodeIndex::new();
        let mut kinds = BTreeMap::new();
        let mut integer = None;
        for (node, kind) in package
            .resolved_graph()
            .nodes
            .iter()
            .zip(package.node_kinds())
        {
            admit_node()?;
            index.insert(node);
            kinds.entry(&node.node_id).or_insert(*kind);
            if *kind == CheckedNodeKind::ScalarType(ScalarTypeForm::Integer) {
                integer.get_or_insert(&node.node_id);
            }
        }
        Ok(Self {
            package,
            index,
            kinds,
            option_records: RefCell::default(),
            option_tuples: RefCell::default(),
            tuple_shapes: RefCell::default(),
            integer,
            direct: false,
        })
    }

    /// Retain the funded record layouts needed by the selected clause's parameter Options.
    #[implements("FR-054-AC-8", "FR-054-AC-11", "FR-054-AC-16")]
    pub fn prepare_option_records<B: CheckedTraversalBudget + ?Sized>(
        &self,
        clause: &CheckedNodeId,
        budget: &mut B,
        locus: NativeJoinLocus,
    ) -> Result<(), B::Error> {
        let Some([CheckedTerm::Aggregate { members, .. }, _, condition]) =
            self.package.term(clause).and_then(|term| {
                application(
                    term,
                    ApplicationOperator::StateClause,
                    "filament.op.state.clause",
                )
            })
        else {
            return Ok(());
        };
        prepare_tuple_projection_shapes(
            self,
            self.package,
            condition,
            &mut BTreeSet::new(),
            budget,
            locus,
        )?;
        for term in members {
            super::traversal::poll(&budget)?;
            let Some(parameter_id) = reference(term) else {
                continue;
            };
            if let Some(node) = self.node(parameter_id) {
                if self.kind(&node.semantic_type)
                    == Some(CheckedNodeKind::Model(ModelForm::TupleValueType))
                    && !self.tuple_shapes.borrow().contains_key(&node.semantic_type)
                {
                    self.prepare_tuple_shape(&node.semantic_type, budget, locus)?;
                    let name_bytes = self
                        .package
                        .parameter_declaration(parameter_id)
                        .ok()
                        .map_or(0, |parameter| parameter.name.len());
                    let mut copies = TupleProjectionCopies::default();
                    count_tuple_option_projection_copies(
                        self.package,
                        condition,
                        parameter_id,
                        &mut BTreeSet::new(),
                        &mut copies,
                        budget,
                        locus,
                    )?;
                    copies.admit(name_bytes, budget)?;
                }
            }
            let Some(payload) = self
                .node(parameter_id)
                .and_then(|node| option_payload(self, &node.semantic_type))
            else {
                continue;
            };
            if self.kind(payload) == Some(CheckedNodeKind::Model(ModelForm::TupleValueType)) {
                if !self.option_tuples.borrow().contains_key(payload) {
                    let shape = self.read_option_tuple(payload, budget, locus)?;
                    super::traversal::admit_bytes(&budget, (0) as u128)?;
                    self.option_tuples
                        .borrow_mut()
                        .insert(payload.clone(), shape);
                }
                let name_bytes = self
                    .package
                    .parameter_declaration(parameter_id)
                    .ok()
                    .map_or(0, |parameter| parameter.name.len());
                let mut copies = TupleProjectionCopies::default();
                count_tuple_option_projection_copies(
                    self.package,
                    condition,
                    parameter_id,
                    &mut BTreeSet::new(),
                    &mut copies,
                    budget,
                    locus,
                )?;
                copies.admit(name_bytes, budget)?;
                continue;
            }
            if self.kind(payload) != Some(CheckedNodeKind::Model(ModelForm::RecordValueType))
                || self.option_records.borrow().contains_key(payload)
            {
                continue;
            }
            let shape = self.read_option_record(payload, budget, locus)?;
            super::traversal::admit_bytes(&budget, (0) as u128)?;
            self.option_records
                .borrow_mut()
                .insert(payload.clone(), shape);
        }
        Ok(())
    }

    fn read_option_record<B: CheckedTraversalBudget + ?Sized>(
        &self,
        declaration: &CheckedNodeId,
        budget: &mut B,
        locus: NativeJoinLocus,
    ) -> Result<OptionShape, B::Error> {
        let unavailable = || OptionShape::NotScalar("record_value_type".to_owned());
        let fields = match self
            .package
            .model_record_fields_with_budget(declaration, budget, locus)
        {
            Ok(fields) if !fields.fields().is_empty() => fields,
            Err(
                CheckedModelFieldReadError::Budget(error)
                | CheckedModelFieldReadError::Compare(CheckedNodeComparisonError::Budget(error)),
            ) => {
                return Err(error);
            }
            _ => return Ok(unavailable()),
        };
        let mut leaves = Vec::new();
        let mut unbounded = None;
        for field in fields.fields() {
            let Some(member) = field.member_type() else {
                return Ok(unavailable());
            };
            if field.optional() {
                return Ok(OptionShape::Nested);
            }
            let member = member.read(budget, locus)?;
            let (boolean, lower, upper) = match member {
                CheckedMemberTypeView::Boolean => (true, 0, 1),
                CheckedMemberTypeView::IntRange { lower, upper } => (false, lower, upper),
                CheckedMemberTypeView::Integer => {
                    unbounded = self.integer.cloned();
                    if unbounded.is_none() {
                        return Ok(unavailable());
                    }
                    continue;
                }
                CheckedMemberTypeView::Option(_) => return Ok(OptionShape::Nested),
                unsupported => {
                    return Ok(OptionShape::NotScalar(
                        option_member_family(&unsupported).to_owned(),
                    ));
                }
            };
            super::traversal::admit_bytes(&budget, (field.name().len() as u128) as u128)?;
            leaves.push(OptionLeaf {
                path: field.name().to_owned(),
                boolean,
                lower,
                upper,
            });
        }
        Ok(finish_option_shape(Ok(()), leaves, unbounded))
    }

    #[implements("FR-054-AC-24")]
    fn read_option_tuple<B: CheckedTraversalBudget + ?Sized>(
        &self,
        declaration: &CheckedNodeId,
        budget: &mut B,
        locus: NativeJoinLocus,
    ) -> Result<OptionShape, B::Error> {
        let unavailable = || OptionShape::NotScalar("tuple_value_type".to_owned());
        let shape = self.prepare_tuple_shape(declaration, budget, locus)?;
        let mut leaves = Vec::new();
        if leaves.try_reserve_exact(shape.positions.len()).is_err() {
            return Ok(unavailable());
        }
        for (index, position) in shape.positions.iter().enumerate() {
            let (boolean, lower, upper) = match position {
                TuplePosition::Boolean => (true, 0, 1),
                TuplePosition::Integer { lower, upper } => (false, *lower, *upper),
                TuplePosition::Unbounded(node) => return Ok(OptionShape::Unbounded(node.clone())),
                TuplePosition::Unsupported(family) if family == "option" => {
                    return Ok(OptionShape::Nested);
                }
                TuplePosition::Unsupported(family) => {
                    return Ok(OptionShape::NotScalar(family.clone()));
                }
            };
            leaves.push(OptionLeaf {
                path: index.to_string(),
                boolean,
                lower,
                upper,
            });
        }
        super::traversal::admit_bytes(&budget, (size_of::<usize>() * 2) as u128)?;
        Ok(OptionShape::Leaves(leaves.into()))
    }

    fn read_tuple_shape<B: CheckedTraversalBudget + ?Sized>(
        &self,
        declaration: &CheckedNodeId,
        budget: &mut B,
        locus: NativeJoinLocus,
    ) -> Result<TupleShape, B::Error> {
        let positions = match self.package.model_tuple_positions_with_budget(
            declaration,
            budget,
            locus,
        ) {
            Ok(positions) if !positions.positions().is_empty() => positions,
            Err(
                CheckedModelTupleReadError::Budget(error)
                | CheckedModelTupleReadError::Compare(CheckedNodeComparisonError::Budget(error)),
            ) => return Err(error),
            _ => {
                return Ok(TupleShape {
                    positions: Arc::new([]),
                });
            }
        };
        let Some(bytes) = positions
            .positions()
            .len()
            .checked_mul(size_of::<TuplePosition>())
        else {
            return Ok(TupleShape {
                positions: Arc::new([]),
            });
        };
        super::traversal::admit_bytes(&budget, (bytes) as u128)?;
        let mut slots = Vec::new();
        if slots
            .try_reserve_exact(positions.positions().len())
            .is_err()
        {
            return Ok(TupleShape {
                positions: Arc::new([]),
            });
        }
        for position in positions.positions() {
            super::traversal::poll(&budget)?;
            let slot = match position.member_type() {
                Some(CheckedMemberType::Boolean) => TuplePosition::Boolean,
                Some(CheckedMemberType::IntRange { lower, upper }) if lower <= upper => {
                    TuplePosition::Integer {
                        lower: *lower,
                        upper: *upper,
                    }
                }
                Some(CheckedMemberType::Option(_)) => {
                    TuplePosition::Unsupported("option".to_owned())
                }
                Some(CheckedMemberType::Integer) => self
                    .integer
                    .cloned()
                    .map(TuplePosition::Unbounded)
                    .unwrap_or_else(|| TuplePosition::Unsupported("integer".to_owned())),
                Some(member) => {
                    TuplePosition::Unsupported(checked_option_member_family(member).to_owned())
                }
                None => TuplePosition::Unsupported("tuple_position_unmapped".to_owned()),
            };
            super::traversal::admit_bytes(
                &budget,
                (match &slot {
                    TuplePosition::Unsupported(family) => family.len() as u128,
                    _ => 0,
                }) as u128,
            )?;
            slots.push(slot);
        }
        Ok(TupleShape {
            positions: slots.into(),
        })
    }

    fn prepare_tuple_shape<B: CheckedTraversalBudget + ?Sized>(
        &self,
        declaration: &CheckedNodeId,
        budget: &mut B,
        locus: NativeJoinLocus,
    ) -> Result<TupleShape, B::Error> {
        if let Some(shape) = self.tuple_shapes.borrow().get(declaration) {
            return Ok(shape.clone());
        }
        let shape = self.read_tuple_shape(declaration, budget, locus)?;
        let member_bytes = shape.positions.iter().fold(0u128, |sum, position| {
            sum.saturating_add(match position {
                TuplePosition::Unsupported(family) => family.len() as u128,
                _ => 0,
            })
        });
        let owned_bytes = (shape.positions.len() as u128)
            .saturating_mul(size_of::<TuplePosition>() as u128)
            .saturating_add(size_of::<TupleShape>() as u128)
            .saturating_add(member_bytes);
        super::traversal::admit_bytes(&budget, owned_bytes)?;
        self.tuple_shapes
            .borrow_mut()
            .insert(declaration.clone(), shape.clone());
        Ok(shape)
    }

    pub fn package(&self) -> &'a CheckedPackageV2 {
        self.package
    }

    pub fn node(&self, id: &CheckedNodeId) -> Option<&'a CheckedSemanticNodeV2> {
        self.index.node(id)
    }

    /// Resolve a node in the exact admitted package currently being lowered.
    pub fn node_in(
        &self,
        package: &'a CheckedPackageV2,
        id: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2> {
        checked_node(self.package_for_node(package, id)?, id)
    }

    /// Resolve a node only in the package whose identity the caller selected.
    pub fn node_in_exact(
        &self,
        package: &'a CheckedPackageV2,
        id: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2> {
        checked_node(package, id)
    }

    pub fn kind(&self, id: &CheckedNodeId) -> Option<CheckedNodeKind> {
        self.kinds.get(id).copied()
    }

    /// Resolve a node kind in the exact admitted package currently being lowered.
    pub fn kind_in(
        &self,
        package: &'a CheckedPackageV2,
        id: &CheckedNodeId,
    ) -> Option<CheckedNodeKind> {
        self.package_for_node(package, id)?.node_kind(id)
    }

    /// Read a node kind only from the selected package, without traversing its dependencies.
    pub fn kind_in_exact(
        &self,
        package: &'a CheckedPackageV2,
        id: &CheckedNodeId,
    ) -> Option<CheckedNodeKind> {
        self.node_in_exact(package, id)?;
        package.node_kind(id)
    }

    /// Resolve one dependency by the selected identity in this package's exact lock.
    pub fn dependency(
        &self,
        package: &'a CheckedPackageV2,
        identity: &str,
    ) -> Option<&'a CheckedPackageV2> {
        let mut dependencies = package
            .lock()
            .dependency_selections
            .iter()
            .zip(package.direct_dependencies())
            .filter(|(selection, _)| selection.identity.as_ref() == identity);
        let dependency = dependencies.next()?;
        dependencies.next().is_none().then_some(dependency.1)
    }

    /// Resolve a referenced identity through the current package's admitted dependency closure.
    pub fn package_for_node(
        &self,
        package: &'a CheckedPackageV2,
        id: &CheckedNodeId,
    ) -> Option<&'a CheckedPackageV2> {
        let mut pending = vec![package];
        let mut visited = BTreeSet::new();
        while let Some(candidate) = pending.pop() {
            let address = std::ptr::from_ref(candidate);
            if !visited.insert(address) {
                continue;
            }
            if checked_node(candidate, id).is_some() {
                return Some(candidate);
            }
            pending.extend(
                candidate
                    .lock()
                    .dependency_selections
                    .iter()
                    .zip(candidate.direct_dependencies())
                    .map(|(_, dependency)| dependency),
            );
        }
        None
    }
}

#[derive(Default)]
struct TupleProjectionCopies {
    count: u128,
    path_bytes: u128,
}

impl TupleProjectionCopies {
    fn admit<B: CheckedTraversalBudget + ?Sized>(
        &self,
        parameter_name_bytes: usize,
        budget: &mut B,
    ) -> Result<(), B::Error> {
        if self.count == 0 {
            return Ok(());
        }
        super::traversal::poll(&budget)?;
        // Before reading the clause body, reserve the two retained ClauseInputs and their
        // temporary copies for each selected tuple projection. The bound covers the parameter
        // name and selected decimal path in those inputs; the shared Arc layout itself is not
        // copied per read.
        let per_read_bytes =
            (size_of::<ClauseInput>() as u128) * 8 + (parameter_name_bytes as u128) * 8;
        let owned_bytes = self
            .count
            .checked_mul(per_read_bytes)
            .and_then(|bytes| {
                self.path_bytes
                    .checked_mul(4)
                    .and_then(|paths| bytes.checked_add(paths))
            })
            .unwrap_or(u128::MAX);
        super::traversal::admit_bytes(&budget, owned_bytes)
    }
}

fn count_tuple_option_projection_copies<B: CheckedTraversalBudget + ?Sized>(
    package: &CheckedPackageV2,
    term: &CheckedTerm,
    parameter: &CheckedNodeId,
    visiting: &mut BTreeSet<CheckedNodeId>,
    copies: &mut TupleProjectionCopies,
    budget: &mut B,
    locus: NativeJoinLocus,
) -> Result<(), B::Error> {
    super::traversal::poll(&budget)?;
    match term {
        CheckedTerm::Reference { target } => {
            if visiting.insert(target.clone()) {
                if let Some(body) = package.term(target) {
                    count_tuple_option_projection_copies(
                        package, body, parameter, visiting, copies, budget, locus,
                    )?;
                }
                visiting.remove(target);
            }
        }
        CheckedTerm::Application {
            operation,
            arguments,
            ..
        } => {
            if let Some((read_parameter, position)) =
                tuple_option_projection_parameter(package, operation, arguments)
            {
                if read_parameter == parameter {
                    copies.count = copies.count.saturating_add(1);
                    copies.path_bytes = copies
                        .path_bytes
                        .saturating_add(decimal_digits(position) as u128);
                }
            }
            for argument in arguments {
                count_tuple_option_projection_copies(
                    package, argument, parameter, visiting, copies, budget, locus,
                )?;
            }
        }
        CheckedTerm::Aggregate { members, .. } => {
            for member in members {
                count_tuple_option_projection_copies(
                    package, member, parameter, visiting, copies, budget, locus,
                )?;
            }
        }
        CheckedTerm::Binding { value, .. } => {
            count_tuple_option_projection_copies(
                package, value, parameter, visiting, copies, budget, locus,
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn prepare_tuple_projection_shapes<B: CheckedTraversalBudget + ?Sized>(
    view: &ClauseGraphView<'_>,
    package: &CheckedPackageV2,
    term: &CheckedTerm,
    visiting: &mut BTreeSet<CheckedNodeId>,
    budget: &mut B,
    locus: NativeJoinLocus,
) -> Result<(), B::Error> {
    super::traversal::poll(&budget)?;
    match term {
        CheckedTerm::Reference { target } => {
            if visiting.insert(target.clone()) {
                if let Some(body) = package.term(target) {
                    prepare_tuple_projection_shapes(view, package, body, visiting, budget, locus)?;
                }
                visiting.remove(target);
            }
        }
        CheckedTerm::Application {
            operation,
            arguments,
            ..
        } => {
            if operation.identity() == Some("filament.op.tuple.project") {
                if let Some(CheckedOperationMember::Position { declaration, .. }) =
                    operation.read().ok().and_then(|read| read.member)
                {
                    if !view.tuple_shapes.borrow().contains_key(declaration) {
                        view.prepare_tuple_shape(&declaration, budget, locus)?;
                    }
                }
            }
            for argument in arguments {
                prepare_tuple_projection_shapes(view, package, argument, visiting, budget, locus)?;
            }
        }
        CheckedTerm::Aggregate { members, .. } => {
            for member in members {
                prepare_tuple_projection_shapes(view, package, member, visiting, budget, locus)?;
            }
        }
        CheckedTerm::Binding { value, .. } => {
            prepare_tuple_projection_shapes(view, package, value, visiting, budget, locus)?
        }
        _ => {}
    }
    Ok(())
}

fn tuple_option_projection_parameter<'a>(
    package: &'a CheckedPackageV2,
    operation: &filament_contract_model::CheckedApplicationOperation,
    arguments: &'a [CheckedTerm],
) -> Option<(&'a CheckedNodeId, usize)> {
    if operation.identity()? != "filament.op.tuple.project" {
        return None;
    }
    let CheckedOperationMember::Position { position, .. } = operation.read().ok()?.member? else {
        return None;
    };
    let position = usize::try_from(position.to_u64()?).ok()?;
    let [deref] = arguments else {
        return None;
    };
    let CheckedTerm::Reference { target } = deref else {
        return None;
    };
    if package.parameter_declaration(target).is_ok() {
        return Some((target, position));
    }
    let read = package.term(target)?;
    let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = read
    else {
        return None;
    };
    if operation.identity()? != OPTION_VALUE {
        return None;
    }
    let [CheckedTerm::Reference { target }] = arguments.as_slice() else {
        return None;
    };
    Some((target, position))
}

fn decimal_digits(mut value: usize) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

fn checked_option_member_family(member: &CheckedMemberType) -> String {
    match member {
        CheckedMemberType::Boolean => "boolean",
        CheckedMemberType::Integer | CheckedMemberType::IntRange { .. } => "integer",
        CheckedMemberType::Option(_) => "option",
        CheckedMemberType::Float32 | CheckedMemberType::Float64 => "float",
        CheckedMemberType::String => "string",
        CheckedMemberType::Uuid => "uuid",
        CheckedMemberType::Timestamp => "timestamp",
        CheckedMemberType::Bytes => "bytes",
        CheckedMemberType::JsonObject => "json_object",
        CheckedMemberType::Clock => "clock",
        CheckedMemberType::ClockReference => "clock_reference",
        CheckedMemberType::RationalRange { .. } => "rational_range",
        CheckedMemberType::DecimalRange { .. } => "decimal_range",
        CheckedMemberType::CarriedRational { .. } | CheckedMemberType::Quantity(_) => "quantity",
        CheckedMemberType::TextBounds { .. } => "text_bounds",
        CheckedMemberType::Reference(_) => "reference",
        CheckedMemberType::Record(_) => "record_value_type",
        CheckedMemberType::Tuple(_) => "tuple_value_type",
        CheckedMemberType::Variant(_) => "variant_type",
        CheckedMemberType::Collection { .. } => "collection",
    }
    .to_owned()
}

fn checked_node<'a>(
    package: &'a CheckedPackageV2,
    id: &CheckedNodeId,
) -> Option<&'a filament_contract_model::CheckedSemanticNodeV2> {
    package
        .graph()
        .nodes()
        .find(|node| node.resolved_node().node_id == *id)
        .map(|node| node.resolved_node())
}

struct Reader<'a, 'view> {
    package: &'a CheckedPackageV2,
    package_identity: String,
    nodes: &'view ClauseGraphView<'a>,
    self_id: Option<CheckedNodeId>,
    result_id: Option<CheckedNodeId>,
    allowed_parameters: BTreeSet<CheckedNodeId>,
    inputs: BTreeSet<ClauseInput>,
    visiting: BTreeSet<(String, CheckedNodeId)>,
    /// The `let` binders in force, innermost last: the declared name and the binder's number.
    scopes: Vec<(String, Option<CheckedNodeId>, usize)>,
    next_binder: usize,
    current_node_id: Option<CheckedNodeId>,
    active_function: Option<ActiveFunction>,
    bounds: &'view Bounds,
    storage: &'view StorageBudget,
    stopped: Option<Stop>,
}

#[derive(Clone)]
struct ActiveFunction {
    package_identity: String,
    node_id: CheckedNodeId,
    recursion: FunctionRecursion,
}

impl Reader<'_, '_> {
    fn node(&self, id: &CheckedNodeId) -> Option<&CheckedSemanticNodeV2> {
        self.nodes.node_in(self.package, id)
    }

    fn term(&mut self, value: &CheckedTerm, side: ClauseInputSide) -> Option<ClauseTerm> {
        if let Err(stop) = self.bounds.poll() {
            self.stopped = Some(stop);
            return None;
        }
        match value {
            CheckedTerm::Reference { target } => {
                let id = target.clone();
                let visit_key = (self.package_identity.clone(), id.clone());
                if !self.visiting.insert(visit_key.clone()) {
                    return None;
                }
                let node = self.node(&id)?;
                if &*node.node_tag == "value" && &*node.semantic_form == "parameter" {
                    let declared_value_parameter =
                        self.self_id.is_none() && self.allowed_parameters.contains(&id);
                    if let Some(binder) = self.binder(&id).filter(|_| !declared_value_parameter) {
                        self.visiting.remove(&visit_key);
                        return Some(ClauseTerm::Binder { binder });
                    }
                    if declared_value_parameter && side == ClauseInputSide::Current {
                        if let Some((words, domain)) = decimal_clause_parameter(self.package, node)
                        {
                            self.inputs.extend(words.iter().cloned());
                            self.visiting.remove(&visit_key);
                            return Some(ClauseTerm::DecimalInput {
                                words: Box::new(words),
                                scale: domain.scale_min,
                            });
                        }
                    }
                    let boolean = self.nodes.kind_in(self.package, &node.semantic_type)
                        == Some(CheckedNodeKind::ScalarType(
                            filament_contract_model::ScalarTypeForm::Boolean,
                        ));
                    let bound = if boolean {
                        (0, 1)
                    } else {
                        self.bound(&node.semantic_type)?
                    };
                    let declaration = self.package.parameter_declaration(&id).ok()?;
                    if side != ClauseInputSide::Current
                        || (!self.allowed_parameters.contains(&id)
                            && self.result_id.as_ref() != Some(&id))
                    {
                        return None;
                    }
                    let input = ClauseInput {
                        name: declaration.name.to_string(),
                        leaf: ClauseLeaf::Whole,
                        side: if self.result_id.as_ref() == Some(&id) {
                            ClauseInputSide::Result
                        } else {
                            ClauseInputSide::Parameter
                        },
                        declaring_node_id: None,
                        boolean,
                        lower: bound.0,
                        upper: bound.1,
                    };
                    self.inputs.insert(input.clone());
                    self.visiting.remove(&visit_key);
                    return Some(ClauseTerm::Input(input));
                }
                let body = self.package.term(&id)?.clone();
                let result_bound = self.bound(&node.semantic_type);
                let previous = self.current_node_id.replace(id.clone());
                let result = self.term_with_bound(&body, side, result_bound);
                self.current_node_id = previous;
                self.visiting.remove(&visit_key);
                result
            }
            _ => self.term_with_bound(value, side, None),
        }
    }

    fn bound(&self, id: &CheckedNodeId) -> Option<(i128, i128)> {
        function_bound(self.package, self.nodes, id)
    }

    fn term_with_bound(
        &mut self,
        value: &CheckedTerm,
        side: ClauseInputSide,
        result_bound: Option<(i128, i128)>,
    ) -> Option<ClauseTerm> {
        match value {
            CheckedTerm::Literal {
                value_kind, value, ..
            } => match value_kind {
                LiteralKind::Boolean => Some(ClauseTerm::Boolean(value.as_bool()?)),
                LiteralKind::Integer => Some(ClauseTerm::Integer(value.as_str()?.to_owned())),
                LiteralKind::Decimal => {
                    let spelling = value.as_str()?;
                    let (whole, fraction) = spelling.split_once('.').unwrap_or((spelling, ""));
                    let scale = u32::try_from(fraction.len()).ok()?;
                    let digits = format!("{}{fraction}", whole.trim_start_matches('-'));
                    let digits = digits.trim_start_matches('0');
                    let coefficient = if digits.is_empty() {
                        "0".to_owned()
                    } else if whole.starts_with('-') {
                        format!("-{digits}")
                    } else {
                        digits.to_owned()
                    };
                    Some(ClauseTerm::DecimalLiteral { coefficient, scale })
                }
                _ => None,
            },
            CheckedTerm::Application {
                operation,
                arguments: args,
                result_type,
                ..
            } => {
                let identity = operation.identity()?;
                if let ("filament.op.decimal.eq", [left, right]) = (identity, args.as_slice()) {
                    return Some(ClauseTerm::DecimalEquality {
                        left: Box::new(self.term(left, side)?),
                        right: Box::new(self.term(right, side)?),
                    });
                }
                if let Some(operation) = match (identity, args.as_slice()) {
                    ("filament.op.decimal.mul", [_, _]) => Some(DecimalClauseArithmetic::Multiply),
                    (
                        "filament.op.numeric.convert" | "filament.op.numeric.convert_rounding",
                        [_],
                    ) => decimal_clause_domain(self.package, result_type)
                        .map(|_| DecimalClauseArithmetic::Round),
                    _ => None,
                } {
                    let target = decimal_clause_domain(self.package, result_type)?;
                    if target.rounding != filament_exact::RoundingMode::Exact {
                        return None;
                    }
                    let arguments = args
                        .iter()
                        .map(|argument| self.term(argument, side))
                        .collect::<Option<_>>()?;
                    return Some(ClauseTerm::DecimalArithmetic {
                        operation,
                        arguments,
                        target,
                    });
                }
                if matches!(
                    identity,
                    "filament.op.numeric.convert" | "filament.op.numeric.narrow"
                ) && !self
                    .nodes
                    .integer_conversion_in(self.package, args, result_type)
                {
                    return None;
                }
                match identity {
                    "filament.op.state.pre" if args.len() == 1 => {
                        let read = self.term_body(&args[0])?;
                        let CheckedTerm::Application {
                            operation,
                            arguments,
                            ..
                        } = &read
                        else {
                            return None;
                        };
                        if operation.identity()? != "filament.op.record.project" {
                            return None;
                        }
                        let [deref] = arguments.as_slice() else {
                            return None;
                        };
                        self.field(&read, deref, ClauseInputSide::Pre)
                    }
                    "filament.op.record.project" if args.len() == 1 => {
                        if let Some(read) = self.option_leaf_read(value, &args[0], side) {
                            return read;
                        }
                        self.field(value, &args[0], side)
                    }
                    "filament.op.tuple.project" if args.len() == 1 => {
                        match self.option_tuple_leaf_read(value, &args[0], side) {
                            Some(Some(read)) => Some(read),
                            Some(None) | None => {
                                self.tuple_parameter_leaf_read(value, &args[0], side)
                            }
                        }
                    }
                    OPTION_PRESENT if args.len() == 1 => {
                        let option = self.option_operand(&args[0], side)?;
                        Some(ClauseTerm::Input(option.presence))
                    }
                    OPTION_VALUE if args.len() == 1 => {
                        let option = self.option_operand(&args[0], side)?;
                        let [leaf] = option.leaves.as_ref() else {
                            return None;
                        };
                        let payload = option.payload_input(leaf);
                        self.inputs.insert(payload.clone());
                        Some(ClauseTerm::OptionValue {
                            presence: option.presence,
                            payload,
                        })
                    }
                    CONTROL_LET => self.let_term(args, side),
                    CONTROL_IF => {
                        let [condition, then, other] = args.as_slice() else {
                            return None;
                        };
                        Some(ClauseTerm::If {
                            condition: Box::new(self.term(condition, side)?),
                            then: Box::new(self.term(then, side)?),
                            other: Box::new(self.term(other, side)?),
                        })
                    }
                    CONTROL_CASE => self.case_term(args, side),
                    "filament.op.function.call" => {
                        let [callee, arguments @ ..] = args.as_slice() else {
                            return None;
                        };
                        let (function_package, function_package_id, function_node_id) = match callee
                        {
                            CheckedTerm::Reference { target } => {
                                (self.package, self.package_identity.clone(), target)
                            }
                            CheckedTerm::DependencyReference { package, node } => {
                                let dependency = self.nodes.dependency(self.package, package)?;
                                (dependency, package.to_string(), node)
                            }
                            _ => return None,
                        };
                        let function_node = self
                            .nodes
                            .node_in_exact(function_package, function_node_id)?;
                        let function_kind =
                            self.nodes.kind_in_exact(function_package, function_node_id);
                        let recursive = function_node.recursion_group.is_some();
                        if !matches!(
                            function_kind,
                            Some(CheckedNodeKind::Function(
                                FunctionForm::PureFunction
                                    | FunctionForm::Predicate
                                    | FunctionForm::RecursiveFunction
                            ))
                        ) || (matches!(
                            function_kind,
                            Some(CheckedNodeKind::Function(FunctionForm::RecursiveFunction))
                        ) != recursive)
                        {
                            return None;
                        }
                        let function_name = function_node
                            .declaration
                            .as_ref()?
                            .qualified_name
                            .iter()
                            .map(AsRef::as_ref)
                            .collect::<Vec<_>>()
                            .join("::");
                        let helper_name = if std::ptr::eq(function_package, self.nodes.package()) {
                            function_helper_name(&function_name, function_node_id.ordinal)
                        } else {
                            imported_function_helper_name(&function_package_id, function_node_id)
                        };
                        let callable_read = match function_package.source_callable_bounded(
                            function_node_id,
                            self.bounds,
                            self.storage,
                        ) {
                            Ok(read) => read,
                            Err(filament_contract_model::CheckedCallableBoundedError::Refused(
                                _,
                            )) => {
                                return None;
                            }
                            Err(filament_contract_model::CheckedCallableBoundedError::Stopped(
                                stop,
                            )) => {
                                self.stopped = Some(stop);
                                return None;
                            }
                        };
                        let callable = callable_read.callable()?.clone();
                        let recursion = if recursive {
                            Some(function_recursion_measure(
                                function_package,
                                self.nodes,
                                function_node_id,
                                &callable.parameters,
                            )?)
                        } else {
                            None
                        };
                        let recursive_edge = self.active_function.as_ref().is_some_and(|active| {
                            active.package_identity == function_package_id
                                && active.node_id == *function_node_id
                                && Some(active.recursion) == recursion
                        });
                        if recursion.is_some() && self.active_function.is_some() && !recursive_edge
                        {
                            return None;
                        }
                        let body = if recursive_edge {
                            None
                        } else {
                            let next_active = recursion
                                .map(|recursion| ActiveFunction {
                                    package_identity: function_package_id.clone(),
                                    node_id: function_node_id.clone(),
                                    recursion,
                                })
                                .or_else(|| self.active_function.clone());
                            let body = match read_value_clause_in_identity_with_active(
                                &callable.body,
                                &function_package_id,
                                function_package,
                                self.nodes,
                                &callable.parameters,
                                next_active,
                                self.bounds,
                                self.storage,
                            ) {
                                Ok(Some(condition)) => condition,
                                Ok(None) => return None,
                                Err(stop) => {
                                    self.stopped = Some(stop);
                                    return None;
                                }
                            };
                            Some(Box::new(body.term))
                        };
                        let parameters = callable
                            .parameters
                            .iter()
                            .map(|parameter| {
                                let name = function_package
                                    .parameter_declaration(parameter)
                                    .ok()?
                                    .name
                                    .to_string();
                                let parameter_node =
                                    self.nodes.node_in_exact(function_package, parameter)?;
                                let boolean = self
                                    .nodes
                                    .kind_in_exact(function_package, &parameter_node.semantic_type)
                                    == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean));
                                let (lower, upper) = if boolean {
                                    (0, 1)
                                } else {
                                    function_bound(
                                        function_package,
                                        self.nodes,
                                        &parameter_node.semantic_type,
                                    )?
                                };
                                Some((name, boolean, lower, upper))
                            })
                            .collect::<Option<Vec<_>>>()?;
                        let result_boolean = self
                            .nodes
                            .kind_in_exact(function_package, &function_node.semantic_type)
                            == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean));
                        let return_bound = if result_boolean {
                            None
                        } else {
                            Some(function_bound(
                                function_package,
                                self.nodes,
                                &function_node.semantic_type,
                            )?)
                        };
                        let arguments = arguments
                            .iter()
                            .map(|argument| self.term(argument, side))
                            .collect::<Option<Vec<_>>>()?;
                        Some(ClauseTerm::FunctionCall {
                            call_node_id: self.current_node_id.clone(),
                            function_node_id: function_node_id.clone(),
                            function_package_id,
                            function_name,
                            helper_name,
                            parameters,
                            result_boolean,
                            return_bound,
                            body,
                            recursion,
                            arguments,
                        })
                    }
                    "filament.op.integer.div" if self.self_id.is_none() => {
                        let [dividend, divisor] = args.as_slice() else {
                            return None;
                        };
                        let mut profiles =
                            filament_exact::DivisionProfile::ALL
                                .into_iter()
                                .filter(|profile| {
                                    super::scalar::has_law(
                                        Some(value),
                                        profile.definition_identity(),
                                    )
                                });
                        let profile = profiles.next()?;
                        if profiles.next().is_some() {
                            return None;
                        }
                        Some(ClauseTerm::IntegerDivision {
                            profile,
                            dividend: Box::new(self.term(dividend, side)?),
                            divisor: Box::new(self.term(divisor, side)?),
                            result_bound,
                        })
                    }
                    _ => {
                        let arguments = args
                            .iter()
                            .map(|arg| self.term(arg, side))
                            .collect::<Option<Vec<_>>>()?;
                        Some(ClauseTerm::Operation {
                            identity: identity.to_owned(),
                            arguments,
                            result_bound,
                        })
                    }
                }
            }
            _ => None,
        }
    }

    /// The binder a read of the parameter node `id` resolves to under the `let` scopes in force: a
    /// binder hides every parameter of the same declared name, and the innermost one wins.
    fn binder(&self, id: &CheckedNodeId) -> Option<usize> {
        let name = self
            .package
            .parameter_declaration(id)
            .ok()?
            .name
            .to_string();
        self.scopes
            .iter()
            .rev()
            .find_map(|(bound, checked, binder)| {
                checked
                    .as_ref()
                    .map_or(*bound == name, |checked| checked == id)
                    .then_some(*binder)
            })
    }

    /// The presence draw and payload leaves of the option parameter `operand` reads, recording
    /// every draw as a clause input.
    fn option_operand(
        &mut self,
        operand: &CheckedTerm,
        side: ClauseInputSide,
    ) -> Option<OptionOperand> {
        let id = reference(operand)?.clone();
        let node = self.node(&id)?;
        if &*node.node_tag != "value"
            || &*node.semantic_form != "parameter"
            || side != ClauseInputSide::Current
            || !self.allowed_parameters.contains(&id)
        {
            return None;
        }
        let OptionShape::Leaves(leaves) =
            option_shape_in(self.package, self.nodes, &node.semantic_type)?
        else {
            return None;
        };
        let declaration = self.package.parameter_declaration(&id).ok()?;
        let name = declaration.name.to_string();
        let presence = ClauseInput {
            name: name.clone(),
            leaf: ClauseLeaf::Presence,
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: true,
            lower: 0,
            upper: 1,
        };
        self.inputs.insert(presence.clone());
        Some(OptionOperand {
            presence,
            name,
            leaves,
        })
    }

    /// `filament.op.record.project` of `filament.op.option.value` of an option parameter: the payload
    /// leaf named by the projected field. `None` when `deref` is not such a read; `Some(None)`
    /// when it is and the read cannot be lowered.
    fn option_leaf_read(
        &mut self,
        project: &CheckedTerm,
        deref: &CheckedTerm,
        side: ClauseInputSide,
    ) -> Option<Option<ClauseTerm>> {
        let read = self.term_body(deref)?;
        let CheckedTerm::Application {
            operation,
            arguments,
            ..
        } = &read
        else {
            return None;
        };
        if operation.identity()? != OPTION_VALUE {
            return None;
        }
        let CheckedTerm::Application { operation, .. } = project else {
            return Some(None);
        };
        let Some((_, name)) = operation.projection_field().ok().flatten() else {
            return Some(None);
        };
        let [argument] = arguments.as_slice() else {
            return Some(None);
        };
        let Some(option) = self.option_operand(argument, side) else {
            return Some(None);
        };
        let payload = option.leaves.iter().find(|leaf| leaf.path == name);
        Some(payload.map(|leaf| {
            let payload = option.payload_input(leaf);
            self.inputs.insert(payload.clone());
            ClauseTerm::OptionValue {
                presence: option.presence.clone(),
                payload,
            }
        }))
    }

    /// Resolve a tuple projection whose operand is an Option payload read. Plain parameters and
    /// tuple-valued state fields use `tuple_parameter_leaf_read` instead.
    #[implements("FR-054-AC-24")]
    fn option_tuple_leaf_read(
        &mut self,
        project: &CheckedTerm,
        deref: &CheckedTerm,
        side: ClauseInputSide,
    ) -> Option<Option<ClauseTerm>> {
        let read = self.term_body(deref)?;
        let CheckedTerm::Application {
            operation,
            arguments,
            ..
        } = &read
        else {
            return None;
        };
        if operation.identity()? != OPTION_VALUE {
            return None;
        }
        let CheckedTerm::Application {
            operation: projection,
            ..
        } = project
        else {
            return Some(None);
        };
        let Some(CheckedOperationMember::Position {
            declaration,
            position,
        }) = projection.read().ok()?.member
        else {
            return Some(None);
        };
        let [argument] = arguments.as_slice() else {
            return Some(None);
        };
        let option_id = reference(argument)?;
        let option_type = &self.node(option_id)?.semantic_type;
        if option_payload(self.nodes, option_type)? != declaration {
            return Some(None);
        }
        let position = usize::try_from(position.to_u64()?).ok()?;
        let Some(option) = self.option_operand(argument, side) else {
            return Some(None);
        };
        // `read_option_tuple` retains all scalar leaves in the admitted declaration order, so
        // this checked position is also the direct index. Do not scan or parse paths per read.
        let Some(leaf) = option.leaves.get(position) else {
            return Some(None);
        };
        let payload = option.payload_input(leaf);
        self.inputs.insert(payload.clone());
        Some(Some(ClauseTerm::OptionValue {
            presence: option.presence.clone(),
            payload,
        }))
    }

    fn tuple_parameter_leaf_read(
        &mut self,
        project: &CheckedTerm,
        operand: &CheckedTerm,
        side: ClauseInputSide,
    ) -> Option<ClauseTerm> {
        let CheckedTerm::Application { operation, .. } = project else {
            return None;
        };
        let Some(CheckedOperationMember::Position {
            declaration,
            position,
        }) = operation.read().ok()?.member
        else {
            return None;
        };
        let position = usize::try_from(position.to_u64()?).ok()?;
        let tuple = self.nodes.tuple_shapes.borrow().get(declaration)?.clone();
        let (boolean, lower, upper) = match tuple.positions.get(position)? {
            TuplePosition::Boolean => (true, 0, 1),
            TuplePosition::Integer { lower, upper } => (false, *lower, *upper),
            TuplePosition::Unbounded(_) | TuplePosition::Unsupported(_) => return None,
        };
        if side == ClauseInputSide::Current {
            let parameter_id = reference(operand).cloned().or_else(|| {
                let deref = self.term_body(operand)?;
                let CheckedTerm::Application {
                    operation,
                    arguments,
                    result_type,
                    ..
                } = &deref
                else {
                    return None;
                };
                if operation.identity()? != "filament.op.model.deref" || result_type != declaration
                {
                    return None;
                }
                let [subject] = arguments.as_slice() else {
                    return None;
                };
                reference(subject).cloned()
            });
            if let Some(parameter_id) = parameter_id.filter(|id| {
                self.package.parameter_declaration(id).is_ok()
                    && self.node(id).is_some_and(|node| {
                        node.semantic_type == *declaration
                            && &*node.node_tag == "value"
                            && &*node.semantic_form == "parameter"
                    })
            }) {
                let input = ClauseInput {
                    name: self
                        .package
                        .parameter_declaration(&parameter_id)
                        .ok()?
                        .name
                        .to_string(),
                    leaf: ClauseLeaf::TuplePosition {
                        declaration: declaration.clone(),
                        position,
                    },
                    side: ClauseInputSide::Parameter,
                    declaring_node_id: None,
                    boolean,
                    lower,
                    upper,
                };
                self.inputs.insert(input.clone());
                return Some(ClauseTerm::Input(input));
            }
        }
        let (name, side, declaring_node_id) = match side {
            ClauseInputSide::Parameter => {
                // The checked value is commonly wrapped by `model.deref(parameter)` even
                // though the projection's source is still the exact parameter binder.
                // Admit only that one wrapper and retain the binder for identity checks.
                let parameter_id = reference(operand).cloned().or_else(|| {
                    let deref = self.term_body(operand)?;
                    let CheckedTerm::Application {
                        operation,
                        arguments,
                        result_type,
                        ..
                    } = &deref
                    else {
                        return None;
                    };
                    if operation.identity()? != "filament.op.model.deref"
                        || result_type != declaration
                    {
                        return None;
                    }
                    let [subject] = arguments.as_slice() else {
                        return None;
                    };
                    reference(subject).cloned()
                })?;
                let node = self.node(&parameter_id)?;
                if &node.semantic_type != declaration
                    || &*node.node_tag != "value"
                    || &*node.semantic_form != "parameter"
                {
                    return None;
                }
                (
                    self.package
                        .parameter_declaration(&parameter_id)
                        .ok()?
                        .name
                        .to_string(),
                    side,
                    None,
                )
            }
            ClauseInputSide::Current | ClauseInputSide::Pre => {
                let mut field_read = self.term_body(operand)?;
                let mut field_side = side;
                if let CheckedTerm::Application {
                    operation,
                    arguments,
                    ..
                } = &field_read
                {
                    if operation.identity()? == "filament.op.state.pre" {
                        let [value] = arguments.as_slice() else {
                            return None;
                        };
                        field_read = self.term_body(value)?;
                        field_side = ClauseInputSide::Pre;
                    }
                }
                let CheckedTerm::Application {
                    operation: field_operation,
                    arguments,
                    result_type,
                    ..
                } = &field_read
                else {
                    return None;
                };
                let (object_declaration, field_name) =
                    field_operation.projection_field().ok().flatten()?;
                if result_type != declaration {
                    return None;
                }
                let [deref] = arguments.as_slice() else {
                    return None;
                };
                let deref = self.term_body(deref)?;
                let CheckedTerm::Application {
                    operation: deref_operation,
                    arguments,
                    ..
                } = &deref
                else {
                    return None;
                };
                if deref_operation.identity()? != "filament.op.model.deref" {
                    return None;
                }
                let [subject] = arguments.as_slice() else {
                    return None;
                };
                if reference(subject)? != self.self_id.as_ref()? {
                    return None;
                }
                let object_fields = self.package.model_object_fields(object_declaration).ok()?;
                let field = object_fields.field(field_name)?;
                if field.member_type()? != &CheckedMemberType::Tuple(declaration.clone()) {
                    return None;
                }
                (
                    field_name.to_owned(),
                    field_side,
                    Some(field.declaring_node_id().clone()),
                )
            }
            ClauseInputSide::Result => return None,
        };
        let input = ClauseInput {
            name,
            leaf: ClauseLeaf::TuplePosition {
                declaration: declaration.clone(),
                position,
            },
            side,
            declaring_node_id,
            boolean,
            lower,
            upper,
        };
        self.inputs.insert(input.clone());
        Some(ClauseTerm::Input(input))
    }

    fn let_term(&mut self, args: &[CheckedTerm], side: ClauseInputSide) -> Option<ClauseTerm> {
        let [CheckedTerm::Binding { name, value, .. }, body] = args else {
            return None;
        };
        // The value is outside the binder's scope; the body is inside it.
        let value = self.term(value, side)?;
        let binder = self.next_binder;
        self.next_binder = self.next_binder.checked_add(1)?;
        self.scopes.push((name.to_string(), None, binder));
        let body = self.term(body, side);
        self.scopes.pop();
        Some(ClauseTerm::Let {
            binder,
            value: Box::new(value),
            body: Box::new(body?),
        })
    }

    #[implements("FR-015-AC-162")]
    fn case_term(&mut self, args: &[CheckedTerm], side: ClauseInputSide) -> Option<ClauseTerm> {
        let (scrutinee, arms) = args.split_first()?;
        let id = reference(scrutinee)?.clone();
        let node = self.node(&id)?;
        let result_subject = self.result_id.as_ref() == Some(&id);
        if &*node.node_tag != "value"
            || &*node.semantic_form != "parameter"
            || side != ClauseInputSide::Current
            || (!self.allowed_parameters.contains(&id) && !result_subject)
        {
            return None;
        }
        let case_side = if result_subject {
            ClauseInputSide::Result
        } else {
            ClauseInputSide::Parameter
        };
        let semantic_type = node.semantic_type.clone();
        let members = union_members(self.package, self.nodes, &semantic_type)?;
        if members.len() != arms.len() {
            return None;
        }
        let declaration = self.package.parameter_declaration(&id).ok()?;
        let input = ClauseInput {
            name: declaration.name.to_string(),
            leaf: ClauseLeaf::Whole,
            side: case_side,
            declaring_node_id: None,
            boolean: false,
            lower: 0,
            upper: i128::try_from(members.len()).ok()?.checked_sub(1)?,
        };
        let mut ordered = vec![None; members.len()];
        let mut payloads = vec![Vec::new(); members.len()];
        for arm in arms {
            let CheckedTerm::Binding { name, value, .. } = arm else {
                return None;
            };
            let position = members
                .iter()
                .position(|(member, _)| member == name.as_ref())?;
            let CheckedTerm::Aggregate { members: parts, .. } = value.as_ref() else {
                return None;
            };
            let [CheckedTerm::Aggregate {
                members: binders, ..
            }, body] = parts.as_slice()
            else {
                return None;
            };
            if ordered[position].is_some() {
                return None;
            }
            let payload_input = match (members[position].1, binders.as_slice()) {
                (0, []) => None,
                (1, [binder_term]) => {
                    // An unbounded integer or a non-scalar payload has no finite draw.
                    Some(union_payload_scalar(
                        self.package,
                        self.nodes,
                        binder_term,
                        &semantic_type,
                        &members[position].0,
                    )?)
                }
                _ => return None,
            };
            let expected_binders = usize::from(payload_input.is_some());
            if binders.len() != expected_binders {
                return None;
            }
            let mut arm_binders = Vec::with_capacity(binders.len());
            for binder_term in binders {
                let binder_id = match binder_term {
                    CheckedTerm::Reference { target } => target,
                    CheckedTerm::Binding {
                        binder: Some(target),
                        ..
                    } => target,
                    _ => return None,
                };
                let binder_name = self
                    .package
                    .parameter_declaration(binder_id)
                    .ok()?
                    .name
                    .to_string();
                let binder = self.next_binder;
                self.next_binder = self.next_binder.checked_add(1)?;
                arm_binders.push(binder);
                self.scopes
                    .push((binder_name, Some(binder_id.clone()), binder));
            }
            let body = self.term(body, side);
            for _ in 0..arm_binders.len() {
                self.scopes.pop();
            }
            let body = body?;
            if let Some((boolean, lower, upper)) = payload_input {
                let input = ClauseInput {
                    name: declaration.name.to_string(),
                    leaf: ClauseLeaf::UnionPayload {
                        parameter_node_id: id.clone(),
                        member: members[position].0.clone(),
                        component: 0,
                    },
                    side: case_side,
                    declaring_node_id: None,
                    boolean,
                    lower,
                    upper,
                };
                self.inputs.insert(input.clone());
                payloads[position].push(input);
            }
            ordered[position] = Some(ClauseCaseArm {
                binders: arm_binders,
                body,
            });
        }
        self.inputs.insert(input.clone());
        Some(ClauseTerm::Case {
            scrutinee: input,
            payloads,
            arms: ordered.into_iter().collect::<Option<Vec<_>>>()?,
        })
    }

    fn field(
        &mut self,
        project: &CheckedTerm,
        deref: &CheckedTerm,
        side: ClauseInputSide,
    ) -> Option<ClauseTerm> {
        let CheckedTerm::Application { operation, .. } = project else {
            return None;
        };
        let (declaration, name) = operation.projection_field().ok()??;
        if !matches!(side, ClauseInputSide::Current | ClauseInputSide::Pre) {
            return None;
        }
        let deref = self.term_body(deref)?;
        let CheckedTerm::Application { result_type, .. } = &deref else {
            return None;
        };
        if result_type != declaration {
            return None;
        }
        let [subject] = application(
            &deref,
            ApplicationOperator::Deref,
            "filament.op.model.deref",
        )?
        else {
            return None;
        };
        if reference(subject)? != self.self_id.as_ref()? {
            return None;
        }
        let fields = self.package.model_object_fields(declaration).ok()?;
        let field = fields.field(name)?;
        let (boolean, lower, upper) = match field.member_type()? {
            CheckedMemberType::Boolean => (true, 0, 1),
            CheckedMemberType::IntRange { lower, upper } => (false, *lower, *upper),
            _ => return None,
        };
        let input = ClauseInput {
            name: name.to_owned(),
            leaf: ClauseLeaf::Whole,
            side,
            declaring_node_id: Some(field.declaring_node_id().clone()),
            boolean,
            lower,
            upper,
        };
        self.inputs.insert(input.clone());
        Some(ClauseTerm::Input(input))
    }

    fn term_body(&self, value: &CheckedTerm) -> Option<CheckedTerm> {
        match reference(value) {
            Some(id) => Some(self.package.term(id)?.clone()),
            None => Some(value.clone()),
        }
    }
}

/// The ordered members of the union declared by `type_node`, each with its payload arity, or `None`
/// when the node is not a union declaration.
pub fn union_members(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    type_node: &CheckedNodeId,
) -> Option<Vec<(String, usize)>> {
    let owner = nodes.package_for_node(package, type_node)?;
    let declaration = nodes.node_in(owner, type_node)?;
    if nodes.kind_in(owner, type_node) == Some(CheckedNodeKind::Model(ModelForm::VariantType)) {
        let body = owner.model_variant_body(type_node)?;
        if body.family() != "union" {
            return None;
        }
        let mut members = body.cases().collect::<Vec<_>>();
        members.sort_by_key(|case| case.position());
        return Some(
            members
                .into_iter()
                .map(|case| (case.name().to_owned(), case.arity()))
                .collect(),
        );
    }
    if &*declaration.node_tag != "composite_type" || &*declaration.semantic_form != "union" {
        return None;
    }
    let CheckedTerm::Aggregate { members, .. } = owner.term(type_node)? else {
        return None;
    };
    members
        .iter()
        .map(|member| {
            let CheckedTerm::Binding { name, value, .. } = member else {
                return None;
            };
            let CheckedTerm::Aggregate {
                members: payload, ..
            } = value.as_ref()
            else {
                return None;
            };
            Some((name.to_string(), payload.len()))
        })
        .collect()
}

/// The admitted native scalar draw domain of one checked union arm binder.
pub fn union_payload_scalar(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    binder: &CheckedTerm,
    declaration: &CheckedNodeId,
    member: &str,
) -> Option<(bool, i128, i128)> {
    let binder_id = match binder {
        CheckedTerm::Reference { target } => target,
        CheckedTerm::Binding {
            binder: Some(target),
            ..
        } => target,
        _ => return None,
    };
    let binder_type = &nodes.node_in(package, binder_id)?.semantic_type;
    let domain = match nodes.kind_in(package, binder_type) {
        Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean)) => Some((true, 0, 1)),
        Some(CheckedNodeKind::BoundedDomain(BoundedDomainForm::IntegerRange)) => {
            let (lower, upper) = integer_bound(package, binder_type)?;
            Some((false, lower, upper))
        }
        _ => None,
    }?;
    if nodes.kind_in(package, declaration) == Some(CheckedNodeKind::Model(ModelForm::VariantType)) {
        let admitted = package.model_variant_payload_member_type(declaration, member)?;
        let consistent = match admitted {
            CheckedMemberType::Boolean => domain == (true, 0, 1),
            CheckedMemberType::IntRange { lower, upper } => domain == (false, lower, upper),
            _ => false,
        };
        consistent.then_some(domain)
    } else {
        Some(domain)
    }
}

pub fn read_clause(
    id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    let package = nodes.package();
    let Some(clause) = nodes.node(id) else {
        return Ok(None);
    };
    if &*clause.node_tag != "state" || &*clause.semantic_form != "state_clause" {
        return Ok(None);
    }
    let Some(term) = package.term(id) else {
        return Ok(None);
    };
    let Some([parameters, _anchor, condition]) = application(
        term,
        ApplicationOperator::StateClause,
        "filament.op.state.clause",
    ) else {
        return Ok(None);
    };
    let CheckedTerm::Aggregate {
        members: declared, ..
    } = parameters
    else {
        return Ok(None);
    };
    let Some(self_id) = declared.first().and_then(reference).cloned() else {
        return Ok(None);
    };
    let Ok(self_declaration) = package.parameter_declaration(&self_id) else {
        return Ok(None);
    };
    if self_declaration.name.as_ref() != "self" {
        return Ok(None);
    }
    let result_id = declared.get(1).and_then(reference).and_then(|id| {
        (package.parameter_declaration(id).ok()?.name.as_ref() == "result").then(|| id.clone())
    });
    let Some(allowed_parameters) = declared
        .iter()
        .skip(if result_id.is_some() { 2 } else { 1 })
        .map(|term| reference(term).cloned())
        .collect::<Option<_>>()
    else {
        return Ok(None);
    };
    read_condition(
        package,
        package.name(),
        nodes,
        condition,
        Some(self_id),
        result_id,
        allowed_parameters,
        None,
        bounds,
        storage,
    )
}

/// Read a Boolean clause root with the parameter identities of its authenticated callable.
#[implements("FR-019-AC-55")]
pub fn read_value_clause(
    root: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    parameters: &[CheckedNodeId],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    read_value_clause_in(root, nodes.package(), nodes, parameters, bounds, storage)
}

/// Read a Boolean body from a function's exact admitted package.
pub fn read_value_clause_in(
    root: &CheckedNodeId,
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    parameters: &[CheckedNodeId],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    read_value_clause_in_identity(
        root,
        package.name(),
        package,
        nodes,
        parameters,
        bounds,
        storage,
    )
}

/// Read a Boolean body with the exact lock identity by which its package was selected.
fn read_value_clause_in_identity(
    root: &CheckedNodeId,
    package_identity: &str,
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    parameters: &[CheckedNodeId],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    read_value_clause_in_identity_with_active(
        root,
        package_identity,
        package,
        nodes,
        parameters,
        None,
        bounds,
        storage,
    )
}

#[implements("FR-015-AC-190")]
fn read_value_clause_in_identity_with_active(
    root: &CheckedNodeId,
    package_identity: &str,
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    parameters: &[CheckedNodeId],
    active_function: Option<ActiveFunction>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    let condition = CheckedTerm::Reference {
        target: root.clone(),
    };
    read_condition(
        package,
        package_identity,
        nodes,
        &condition,
        None,
        None,
        parameters.iter().cloned().collect(),
        active_function,
        bounds,
        storage,
    )
}

fn read_condition(
    package: &CheckedPackageV2,
    package_identity: &str,
    nodes: &ClauseGraphView<'_>,
    condition: &CheckedTerm,
    self_id: Option<CheckedNodeId>,
    result_id: Option<CheckedNodeId>,
    allowed_parameters: BTreeSet<CheckedNodeId>,
    active_function: Option<ActiveFunction>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<ClauseCondition>, Stop> {
    let mut reader = Reader {
        package,
        package_identity: package_identity.to_owned(),
        nodes,
        self_id,
        result_id,
        allowed_parameters,
        inputs: BTreeSet::new(),
        visiting: BTreeSet::new(),
        scopes: Vec::new(),
        next_binder: 0,
        current_node_id: None,
        active_function,
        bounds,
        storage,
        stopped: None,
    };
    let Some(term) = reader.term(condition, ClauseInputSide::Current) else {
        return match reader.stopped {
            Some(stop) => Err(stop),
            None => Ok(None),
        };
    };
    Ok(Some(ClauseCondition {
        term,
        inputs: reader.inputs.into_iter().collect(),
        condition_node_id: reference(condition).cloned(),
    }))
}

fn function_bound(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    id: &CheckedNodeId,
) -> Option<(i128, i128)> {
    let owner = nodes.package_for_node(package, id)?;
    let node = checked_node(owner, id)?;
    if &*node.node_tag != "bounded_domain" || &*node.semantic_form != "integer_range" {
        return None;
    }
    integer_bound(owner, id)
}

#[implements("FR-015-AC-190")]
/// Read the finite nonnegative parameter measure of a checked recursive function.
///
/// The measure is admitted only when the function's own checked aggregate has one `decreases`
/// binding that references one of its declared parameters, and that parameter has a bounded
/// integer domain whose minimum is nonnegative.
pub fn function_recursion_measure(
    package: &CheckedPackageV2,
    nodes: &ClauseGraphView<'_>,
    function_id: &CheckedNodeId,
    parameters: &[CheckedNodeId],
) -> Option<FunctionRecursion> {
    let CheckedTerm::Aggregate { members, .. } = package.term(function_id)? else {
        return None;
    };
    let mut measure = None;
    for member in members {
        let CheckedTerm::Binding { name, value, .. } = member else {
            continue;
        };
        if name.kind() == CheckedBindingNameKind::Other("decreases") {
            if measure.replace(value.as_ref()).is_some() {
                return None;
            }
        }
    }
    let parameter_id = reference(measure?)?;
    let measure_parameter = parameters
        .iter()
        .position(|parameter| parameter == parameter_id)?;
    let parameter = nodes.node_in(package, parameter_id)?;
    let (minimum, maximum) = function_bound(package, nodes, &parameter.semantic_type)?;
    if minimum < 0 || maximum < 0 {
        return None;
    }
    Some(FunctionRecursion {
        measure_parameter,
        maximum: u32::try_from(maximum).ok()?,
    })
}

fn function_helper_name(name: &str, ordinal: u64) -> String {
    let suffix = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("__fsl_function_{suffix}_{ordinal}")
}

fn imported_function_helper_name(package_id: &str, node_id: &CheckedNodeId) -> String {
    let identity = format!("{package_id}:{node_id:?}");
    let encoded = identity
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("__fsl_function_{encoded}")
}

#[cfg(any(test, feature = "test-support"))]
#[path = "clause_control_fixture.rs"]
pub mod control_fixture;
#[cfg(test)]
#[path = "clause_tests.rs"]
mod tests;
