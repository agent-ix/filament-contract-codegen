// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Derive scalar operation descriptors from admitted checked nodes.

use super::lower::{
    division_operand_bound_refusal, lowered, operand_form, scalar_profile, scalar_type_form,
    BoundView, BoundsForNode, DivisionBounds,
};
use super::{
    BooleanOperator, BoundForm, ClaimDerivationRefusal, DecimalOperator, EqualityOperandKind,
    ExactScalarItem, ExactScalarOperation, ExactScalarRefusal, IeeeArithmeticOperator,
    OrderingOperandKind, QuantityOperator, RationalOperator, ScalarForm, QUANTITY_CONVERT_IDENTITY,
};
use crate::core::ir::scalar as scalar_ir;
use crate::core::ir::scalar_bounds::{
    read_decimal_range, read_float_rounding, read_integer_range, read_rational_range,
    read_text_bounds,
};
use crate::oracle::checked_graph::{CheckedGraph as Graph, GraphBody};
use crate::oracle::operator_catalog::{IntegerOperator, Operator as CatalogOperator};
use filament_contract_model::{
    CheckedJson, CheckedNodeId, CheckedNodeTag, CheckedPackageV2, CheckedSemanticNodeV2,
    CheckedTerm, CompleteLoweringRecordV2,
};
use filament_exact::{
    ComparisonOperator, DecimalType, DivisionProfile, IeeeComparison, IeeeWidth, IntegerDomain,
    OrderingOperator, RoundingMode,
};
use filament_semantic_value::declaration::EqualityOperator;

pub(super) fn conversion_target<Body: GraphBody, NodeBody>(
    graph: &Graph<'_, Body>,
    node: &CheckedSemanticNodeV2<NodeBody>,
) -> Option<CheckedNodeId> {
    scalar_ir::quantity_conversion_target(graph.term(&node.node_id), QUANTITY_CONVERT_IDENTITY)
}

pub(super) fn quantity_conversion_target_form<Body: GraphBody, NodeBody>(
    graph: &Graph<'_, Body>,
    node: &CheckedSemanticNodeV2<NodeBody>,
) -> Option<ScalarForm> {
    conversion_target(graph, node)
        .and_then(|id| graph.node(&id))
        .and_then(
            |target| match (target.node_tag.as_ref(), target.semantic_form.as_ref()) {
                ("scalar_type", "unit") => Some(ScalarForm::Unit),
                ("scalar_type", "compound_unit") => Some(ScalarForm::CompoundUnit),
                ("scalar_type", "carried_quantity") => Some(ScalarForm::CarriedQuantity),
                _ => None,
            },
        )
}

/// Read the carrier through the admitted target's typed references, never through result bounds.
pub(super) fn quantity_conversion_operation<Body: GraphBody, NodeBody>(
    graph: &Graph<'_, Body>,
    node: &CheckedSemanticNodeV2<NodeBody>,
) -> Option<ExactScalarOperation> {
    use crate::core::ir::checked_term::aggregate_members;
    use filament_exact::QuantityCarrier;
    match quantity_conversion_target_form(graph, node)? {
        ScalarForm::Unit | ScalarForm::CompoundUnit => {
            Some(ExactScalarOperation::QuantityConversion)
        }
        ScalarForm::CarriedQuantity => {
            let target = conversion_target(graph, node)?;
            let (unit, carrier, rounding) = scalar_ir::carried_target(graph.term(&target))?;
            let unit_node = graph.node(unit)?;
            if (
                unit_node.node_tag.as_ref(),
                unit_node.semantic_form.as_ref(),
            ) != ("scalar_type", "unit")
            {
                return None;
            }
            let bound = graph.node(carrier)?;
            let members = aggregate_members(graph.term(carrier))?;
            let carrier = match (bound.node_tag.as_ref(), bound.semantic_form.as_ref()) {
                ("bounded_domain", "integer_range") => QuantityCarrier::Integer {
                    domain: read_integer_range(members)?,
                    rounding,
                },
                ("bounded_domain", "decimal_range") => {
                    let decimal = read_decimal_range(members)?;
                    if decimal.rounding() != rounding {
                        return None;
                    }
                    QuantityCarrier::Decimal(decimal)
                }
                ("bounded_domain", "rational_range") if rounding == RoundingMode::Exact => {
                    QuantityCarrier::Rational(read_rational_range(members)?)
                }
                _ => return None,
            };
            Some(ExactScalarOperation::CarriedQuantityConversion {
                unit: unit.clone(),
                carrier,
            })
        }
        _ => None,
    }
}

/// The placement mode owned by a retained carrier.
pub(super) fn carrier_rounding(carrier: &filament_exact::QuantityCarrier) -> RoundingMode {
    match carrier {
        filament_exact::QuantityCarrier::Integer { rounding, .. } => *rounding,
        filament_exact::QuantityCarrier::Decimal(decimal) => decimal.rounding(),
        filament_exact::QuantityCarrier::Rational(_) => RoundingMode::Exact,
    }
}

/// An operation identity with the parameters that are not read from the node's bounds, laws,
/// mode or operand forms already resolved. It is the inverse of [`super::lower::catalogued_operation`]:
/// `family_of_identity` is the one match over identity strings, and a round-trip test walks
/// every descriptor through both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Family {
    Boolean(BooleanOperator),
    Equality(EqualityOperator, EqualityOperandKind),
    IntegerArithmetic(IntegerOperator),
    IntegerDivision,
    IntegerRemainder,
    IntegerModulo,
    RationalArithmetic(RationalOperator),
    /// `rational.div`: `IntegerDivide` or `Divide` by the operand forms.
    RationalDivision,
    Ordering(OrderingOperator, OrderingOperandKind),
    DecimalArithmetic(DecimalOperator),
    IeeeArithmetic(IeeeArithmeticOperator, IeeeWidth),
    /// `ieee.numeric_equal`, `total_order` and `bit_identical`: the width comes from the operands.
    IeeeComparison(IeeeComparison),
    IeeeToFloat32,
    IeeeToFloat64,
    /// `numeric.convert`: text admission when the result is text.
    NumericConvert,
    TextComparison(ComparisonOperator),
    EnumComparison(ComparisonOperator),
    QuantityConversion,
    QuantityArithmetic(QuantityOperator),
    QuantityComparison(ComparisonOperator),
}

/// Whether this scalar family reads an authenticated operation mode, law or member target.
pub fn needs_authenticated_operation_view(identity: &str) -> bool {
    match family_of_identity(identity) {
        Some(
            Family::IntegerDivision
            | Family::IntegerRemainder
            | Family::IeeeArithmetic(..)
            | Family::IeeeToFloat32
            | Family::QuantityConversion,
        ) => true,
        Some(Family::DecimalArithmetic(operator)) => operator != DecimalOperator::Negate,
        Some(
            Family::Boolean(..)
            | Family::Equality(..)
            | Family::IntegerArithmetic(..)
            | Family::IntegerModulo
            | Family::RationalArithmetic(..)
            | Family::RationalDivision
            | Family::Ordering(..)
            | Family::IeeeComparison(..)
            | Family::IeeeToFloat64
            | Family::NumericConvert
            | Family::TextComparison(..)
            | Family::EnumComparison(..)
            | Family::QuantityArithmetic(..)
            | Family::QuantityComparison(..),
        )
        | None => false,
    }
}

/// The inverse of [`super::lower::catalogued_operation`] over identities. Identities outside the derivable set,
/// which is every identity this match does not name, are `None`.
pub(super) fn family_of_identity(identity: &str) -> Option<Family> {
    use ComparisonOperator as C;
    use OrderingOperandKind as K;
    use OrderingOperator as O;
    if let Some(catalog_operator) = CatalogOperator::from_identity(identity) {
        return Some(match catalog_operator {
            CatalogOperator::Add
            | CatalogOperator::Subtract
            | CatalogOperator::Multiply
            | CatalogOperator::Negate => {
                Family::IntegerArithmetic(catalog_operator.entry().scalar_operator?)
            }
            CatalogOperator::Divide => Family::IntegerDivision,
            CatalogOperator::Remainder => Family::IntegerRemainder,
            CatalogOperator::Modulo => Family::IntegerModulo,
            CatalogOperator::Less
            | CatalogOperator::LessOrEqual
            | CatalogOperator::Greater
            | CatalogOperator::GreaterOrEqual => Family::Ordering(
                catalog_operator.entry().ordering_operator?,
                OrderingOperandKind::Integer,
            ),
            CatalogOperator::Equal => {
                Family::Equality(EqualityOperator::Equal, EqualityOperandKind::Integer)
            }
            CatalogOperator::NotEqual => {
                Family::Equality(EqualityOperator::NotEqual, EqualityOperandKind::Integer)
            }
        });
    }
    Some(match identity {
        "filament.op.boolean.and" => Family::Boolean(BooleanOperator::And),
        "filament.op.boolean.or" => Family::Boolean(BooleanOperator::Or),
        "filament.op.boolean.not" => Family::Boolean(BooleanOperator::Not),
        "filament.op.boolean.implies" => Family::Boolean(BooleanOperator::Implies),
        "filament.op.boolean.eq" => {
            Family::Equality(EqualityOperator::Equal, EqualityOperandKind::Boolean)
        }
        "filament.op.boolean.ne" => {
            Family::Equality(EqualityOperator::NotEqual, EqualityOperandKind::Boolean)
        }
        "filament.op.rational.add" => Family::RationalArithmetic(RationalOperator::Add),
        "filament.op.rational.sub" => Family::RationalArithmetic(RationalOperator::Subtract),
        "filament.op.rational.mul" => Family::RationalArithmetic(RationalOperator::Multiply),
        "filament.op.rational.negate" => Family::RationalArithmetic(RationalOperator::Negate),
        "filament.op.rational.div" => Family::RationalDivision,
        "filament.op.rational.lt" => Family::Ordering(O::Less, K::Rational),
        "filament.op.rational.le" => Family::Ordering(O::LessOrEqual, K::Rational),
        "filament.op.rational.gt" => Family::Ordering(O::Greater, K::Rational),
        "filament.op.rational.ge" => Family::Ordering(O::GreaterOrEqual, K::Rational),
        "filament.op.decimal.lt" => Family::Ordering(O::Less, K::Decimal),
        "filament.op.decimal.le" => Family::Ordering(O::LessOrEqual, K::Decimal),
        "filament.op.decimal.gt" => Family::Ordering(O::Greater, K::Decimal),
        "filament.op.decimal.ge" => Family::Ordering(O::GreaterOrEqual, K::Decimal),
        "filament.op.decimal.add" => Family::DecimalArithmetic(DecimalOperator::Add),
        "filament.op.decimal.sub" => Family::DecimalArithmetic(DecimalOperator::Subtract),
        "filament.op.decimal.mul" => Family::DecimalArithmetic(DecimalOperator::Multiply),
        "filament.op.decimal.div" => Family::DecimalArithmetic(DecimalOperator::Divide),
        "filament.op.decimal.negate" => Family::DecimalArithmetic(DecimalOperator::Negate),
        "filament.op.numeric.convert_rounding" => Family::DecimalArithmetic(DecimalOperator::Round),
        "filament.op.ieee.float32.add" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Add, IeeeWidth::Binary32)
        }
        "filament.op.ieee.float32.sub" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Subtract, IeeeWidth::Binary32)
        }
        "filament.op.ieee.float32.mul" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Multiply, IeeeWidth::Binary32)
        }
        "filament.op.ieee.float32.div" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Divide, IeeeWidth::Binary32)
        }
        "filament.op.ieee.float64.add" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Add, IeeeWidth::Binary64)
        }
        "filament.op.ieee.float64.sub" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Subtract, IeeeWidth::Binary64)
        }
        "filament.op.ieee.float64.mul" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Multiply, IeeeWidth::Binary64)
        }
        "filament.op.ieee.float64.div" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::Divide, IeeeWidth::Binary64)
        }
        "filament.op.ieee.float32.sqrt" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::SquareRoot, IeeeWidth::Binary32)
        }
        "filament.op.ieee.float64.sqrt" => {
            Family::IeeeArithmetic(IeeeArithmeticOperator::SquareRoot, IeeeWidth::Binary64)
        }
        "filament.op.ieee.float32.fma" => Family::IeeeArithmetic(
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary32,
        ),
        "filament.op.ieee.float64.fma" => Family::IeeeArithmetic(
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary64,
        ),
        "filament.op.ieee.numeric_equal" => Family::IeeeComparison(IeeeComparison::NumericEqual),
        "filament.op.ieee.total_order" => Family::IeeeComparison(IeeeComparison::TotalOrder),
        "filament.op.ieee.bit_identical" => Family::IeeeComparison(IeeeComparison::BitIdentical),
        "filament.op.ieee.to_float32" => Family::IeeeToFloat32,
        "filament.op.ieee.to_float64" => Family::IeeeToFloat64,
        "filament.op.numeric.convert" => Family::NumericConvert,
        "filament.op.text.eq" => Family::TextComparison(C::Equal),
        "filament.op.text.ne" => Family::TextComparison(C::NotEqual),
        "filament.op.text.lt" => Family::TextComparison(C::Less),
        "filament.op.text.le" => Family::TextComparison(C::LessOrEqual),
        "filament.op.text.gt" => Family::TextComparison(C::Greater),
        "filament.op.text.ge" => Family::TextComparison(C::GreaterOrEqual),
        "filament.op.enum.eq" => Family::EnumComparison(C::Equal),
        "filament.op.enum.ne" => Family::EnumComparison(C::NotEqual),
        "filament.op.enum.lt" => Family::EnumComparison(C::Less),
        "filament.op.enum.le" => Family::EnumComparison(C::LessOrEqual),
        "filament.op.enum.gt" => Family::EnumComparison(C::Greater),
        "filament.op.enum.ge" => Family::EnumComparison(C::GreaterOrEqual),
        QUANTITY_CONVERT_IDENTITY => Family::QuantityConversion,
        "filament.op.quantity.add" => Family::QuantityArithmetic(QuantityOperator::Add),
        "filament.op.quantity.sub" => Family::QuantityArithmetic(QuantityOperator::Subtract),
        "filament.op.quantity.mul" => Family::QuantityArithmetic(QuantityOperator::Multiply),
        "filament.op.quantity.div" => Family::QuantityArithmetic(QuantityOperator::Divide),
        "filament.op.quantity.pow" => Family::QuantityArithmetic(QuantityOperator::Power),
        "filament.op.quantity.eq" => Family::QuantityComparison(C::Equal),
        "filament.op.quantity.ne" => Family::QuantityComparison(C::NotEqual),
        "filament.op.quantity.lt" => Family::QuantityComparison(C::Less),
        "filament.op.quantity.le" => Family::QuantityComparison(C::LessOrEqual),
        "filament.op.quantity.gt" => Family::QuantityComparison(C::Greater),
        "filament.op.quantity.ge" => Family::QuantityComparison(C::GreaterOrEqual),
        _ => return None,
    })
}

/// Derive descriptors from the checked lowering records.
pub(super) fn derive_exact_scalar_items(
    package: &CheckedPackageV2,
    node_ids: &[CheckedNodeId],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<
    Vec<Result<ExactScalarItem, ExactScalarRefusal>>,
    crate::oracle::checked_graph::CheckedGraphError,
> {
    let lowering = package
        .lower(node_ids, &scalar_profile(), bounds, storage)
        .map_err(crate::oracle::checked_graph::CheckedGraphError::Stopped)?;
    derive_exact_scalar_items_from_records(package, node_ids, &lowering.records, bounds, storage)
}

/// Classify each item under its original one-key lowering semantics while
/// sharing Contract IR's graph and closure context across the request.
pub fn derive_exact_scalar_items_independent(
    package: &CheckedPackageV2,
    node_ids: &[CheckedNodeId],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<
    Vec<Result<ExactScalarItem, ExactScalarRefusal>>,
    crate::oracle::checked_graph::CheckedGraphError,
> {
    let records = package
        .lower_independent_records(node_ids, &scalar_profile(), bounds, storage)
        .map_err(crate::oracle::checked_graph::CheckedGraphError::Stopped)?;
    derive_exact_scalar_items_from_records(package, node_ids, &records, bounds, storage)
}

fn derive_exact_scalar_items_from_records(
    package: &CheckedPackageV2,
    node_ids: &[CheckedNodeId],
    records: &[CompleteLoweringRecordV2],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<
    Vec<Result<ExactScalarItem, ExactScalarRefusal>>,
    crate::oracle::checked_graph::CheckedGraphError,
> {
    let graph = Graph::from_checked_with_node_visit(package, bounds, storage, || {
        #[cfg(any(test, feature = "test-support"))]
        SCALAR_DERIVE_GRAPH_VISITS.with(|count| count.set(count.get() + 1));
    })?;
    Ok(node_ids
        .iter()
        .zip(records)
        .map(|(node_id, record)| {
            derive_operation(&graph, node_id, record).map(|operation| ExactScalarItem {
                node_id: node_id.clone(),
                operation,
            })
        })
        .collect())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SCALAR_DERIVE_GRAPH_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_scalar_derive_graph_visits() -> usize {
    SCALAR_DERIVE_GRAPH_VISITS.with(|count| count.replace(0))
}

/// What the derivation reads about one node.
pub(super) struct Derivation<
    'a,
    'g,
    'n,
    Body: GraphBody = CheckedJson,
    NodeBody = CheckedTerm,
    BoundBody = CheckedTerm,
> {
    pub(super) graph: &'a Graph<'g, Body>,
    pub(super) node: &'g CheckedSemanticNodeV2<NodeBody>,
    pub(super) bounds: BoundView<'n, BoundBody>,
    pub(super) identity: &'a str,
}

impl<Body: GraphBody, NodeBody, BoundBody> Derivation<'_, '_, '_, Body, NodeBody, BoundBody> {
    pub(super) fn right_may_stop(&self) -> bool {
        let Some(right) = self
            .graph
            .arguments(&self.node.node_id)
            .and_then(|args| args.get(1))
        else {
            return false;
        };
        match right {
            CheckedTerm::Application { .. } => true,
            CheckedTerm::Reference { target } => self.graph.node(target).is_some_and(|node| {
                &*node.node_tag == CheckedNodeTag::Expression.as_wire()
                    && matches!(
                        self.graph.term(&node.node_id),
                        Some(CheckedTerm::Application { .. })
                    )
            }),
            _ => false,
        }
    }

    pub(super) fn operand_forms_not_derivable(&self) -> ExactScalarRefusal {
        ClaimDerivationRefusal::OperandFormsNotDerivable {
            operation_identity: self.identity.to_owned(),
        }
        .refusal()
    }

    fn mode_not_derivable(&self) -> ExactScalarRefusal {
        ClaimDerivationRefusal::ModeNotDerivable {
            operation_identity: self.identity.to_owned(),
        }
        .refusal()
    }

    /// The node's result bound of `form`.
    fn read<T>(
        &self,
        form: BoundForm,
        read: fn(&[CheckedTerm]) -> Option<T>,
    ) -> Result<T, ExactScalarRefusal> {
        let bounds = BoundsForNode {
            graph: self.graph,
            node: self.bounds.clone(),
        };
        bounds.read(form, read).map(|(_, value)| value)
    }

    /// The scalar forms of the application's arguments.
    fn operand_forms(&self) -> Vec<Option<String>> {
        self.graph
            .arguments(&self.node.node_id)
            .into_iter()
            .flatten()
            .map(|argument| operand_form(self.graph, argument))
            .collect()
    }

    /// The scalar form of the node's result type.
    fn result_form(&self) -> Option<String> {
        scalar_type_form(self.graph, &self.node.semantic_type)
    }

    /// The `operation.mode` value when its kind is `rounding`.
    fn mode_value(&self) -> Option<&str> {
        scalar_ir::mode(self.graph.term(&self.node.node_id), "rounding")
    }

    /// Requires `operation.mode` to carry `rounding`.
    pub(super) fn require_mode(&self, rounding: RoundingMode) -> Result<(), ExactScalarRefusal> {
        if self.mode_value() == Some(rounding.as_str()) {
            Ok(())
        } else {
            Err(self.mode_not_derivable())
        }
    }

    /// The one division profile `operation.laws` names.
    pub(super) fn division_profile(&self) -> Result<DivisionProfile, ExactScalarRefusal> {
        let named = DivisionProfile::ALL
            .into_iter()
            .filter(|profile| {
                scalar_ir::has_law(
                    self.graph.term(&self.node.node_id),
                    profile.definition_identity(),
                )
            })
            .collect::<Vec<_>>();
        match named.as_slice() {
            [profile] => Ok(*profile),
            _ => Err(ClaimDerivationRefusal::LawNotDerivable {
                operation_identity: self.identity.to_owned(),
            }
            .refusal()),
        }
    }

    fn integer_domain(&self) -> Result<IntegerDomain, ExactScalarRefusal> {
        let bounds = BoundsForNode {
            graph: self.graph,
            node: self.bounds.clone(),
        };
        // A reached bounded operand beside a plain reference is refused for
        // operand ownership before the selected own result can lack a bound.
        if self.bounds.selected.is_some() {
            bounds.integer_operand_bounds()?;
        }
        let domain = self.read(BoundForm::IntegerRange, read_integer_range)?;
        // Derivation refuses what generation refuses, so the two never disagree on a node.
        bounds.integer_operand_bounds()?;
        Ok(IntegerDomain::Bounded(domain))
    }

    fn decimal_target(&self) -> Result<DecimalType, ExactScalarRefusal> {
        self.read(BoundForm::DecimalRange, read_decimal_range)
    }

    fn float_rounding(&self) -> Result<RoundingMode, ExactScalarRefusal> {
        self.read(BoundForm::FloatRounding, read_float_rounding)
    }

    /// Both operands share one scalar form, of the `candidates`.
    fn shared_operand_form<T: Copy>(
        &self,
        candidates: &[(&str, T)],
    ) -> Result<T, ExactScalarRefusal> {
        let forms = self.operand_forms();
        let [Some(first), Some(second)] = forms.as_slice() else {
            return Err(self.operand_forms_not_derivable());
        };
        candidates
            .iter()
            .find(|(form, _)| first == form && second == form)
            .map(|(_, value)| *value)
            .ok_or_else(|| self.operand_forms_not_derivable())
    }
}

pub(super) fn derive_operation<Body: GraphBody>(
    graph: &Graph<'_, Body>,
    node_id: &CheckedNodeId,
    record: &CompleteLoweringRecordV2,
) -> Result<ExactScalarOperation, ExactScalarRefusal> {
    // The graph and the lowering come first, so a node absent from the graph, or one that does not
    // lower, keeps the refusal `generate_exact_scalar_oracles` gives it and FR-015 classifies.
    let node = graph
        .node(node_id)
        .ok_or(ExactScalarRefusal::InvalidInput)?;
    let lowered = lowered(record)
        .map_err(|refusal| division_operand_bound_refusal(graph, node_id, refusal))?;
    derive_operation_from_view(graph, node, BoundView::complete(lowered))
}

pub(super) fn derive_operation_from_view<'g, Body: GraphBody, NodeBody, BoundBody>(
    graph: &Graph<'g, Body>,
    node: &'g CheckedSemanticNodeV2<NodeBody>,
    bounds: BoundView<'_, BoundBody>,
) -> Result<ExactScalarOperation, ExactScalarRefusal> {
    use ExactScalarOperation as Op;
    if &*node.node_tag != CheckedNodeTag::Expression.as_wire()
        || !matches!(
            graph.term(&node.node_id),
            Some(CheckedTerm::Application { .. })
        )
    {
        return Err(ClaimDerivationRefusal::NotApplication {
            node_tag: node.node_tag.to_string(),
        }
        .refusal());
    }
    let identity = scalar_ir::identity(graph.term(&node.node_id))
        .ok_or_else(|| ClaimDerivationRefusal::MissingOperationIdentity.refusal())?;
    let derivation = Derivation {
        graph,
        node,
        bounds,
        identity,
    };
    let family = family_of_identity(identity).ok_or_else(|| {
        ClaimDerivationRefusal::OperationNotDerivable {
            operation_identity: identity.to_owned(),
        }
        .refusal()
    })?;
    Ok(match family {
        Family::Boolean(operator) => Op::Boolean {
            operator,
            right_may_stop: matches!(
                operator,
                BooleanOperator::And | BooleanOperator::Or | BooleanOperator::Implies
            ) && derivation.right_may_stop(),
        },
        Family::Equality(operator, operands) => Op::Equality { operator, operands },
        Family::IntegerArithmetic(operator) => Op::IntegerArithmetic {
            operator,
            domain: derivation.integer_domain()?,
        },
        Family::IntegerDivision => Op::IntegerDivision {
            profile: derivation.division_profile()?,
            domain: IntegerDomain::Bounded(
                BoundsForNode {
                    graph,
                    node: derivation.bounds.clone(),
                }
                .integer_division_bounds(DivisionBounds::Quotient)?
                .0,
            ),
        },
        Family::IntegerRemainder => {
            let profile = derivation.division_profile()?;
            Op::IntegerRemainder {
                profile,
                domain: IntegerDomain::Bounded(
                    BoundsForNode {
                        graph,
                        node: derivation.bounds.clone(),
                    }
                    .integer_division_bounds(DivisionBounds::Remainder(profile))?
                    .0,
                ),
            }
        }
        Family::IntegerModulo => Op::IntegerModulo {
            domain: IntegerDomain::Bounded(
                BoundsForNode {
                    graph,
                    node: derivation.bounds.clone(),
                }
                .integer_division_bounds(DivisionBounds::Modulo)?
                .0,
            ),
        },
        Family::RationalArithmetic(operator) => Op::RationalArithmetic {
            operator,
            domain: Some(derivation.read(BoundForm::RationalRange, read_rational_range)?),
        },
        Family::RationalDivision => Op::RationalArithmetic {
            operator: derivation.shared_operand_form(&[
                ("integer", RationalOperator::IntegerDivide),
                ("rational", RationalOperator::Divide),
            ])?,
            domain: Some(derivation.read(BoundForm::RationalRange, read_rational_range)?),
        },
        Family::Ordering(operator, operands) => Op::Ordering { operator, operands },
        Family::DecimalArithmetic(operator) => {
            if operator == DecimalOperator::Round
                && derivation.result_form().as_deref() != Some(ScalarForm::Decimal.wire())
            {
                return Err(derivation.operand_forms_not_derivable());
            }
            let target = derivation.decimal_target()?;
            if operator != DecimalOperator::Negate {
                derivation.require_mode(target.rounding())?;
            }
            Op::DecimalArithmetic { operator, target }
        }
        Family::IeeeArithmetic(operator, width) => {
            let rounding = derivation.float_rounding()?;
            derivation.require_mode(rounding)?;
            Op::IeeeArithmetic {
                operator,
                width,
                rounding,
            }
        }
        Family::IeeeComparison(comparison) => Op::IeeeComparison {
            comparison,
            width: derivation.shared_operand_form(&[
                ("float32", IeeeWidth::Binary32),
                ("float64", IeeeWidth::Binary64),
            ])?,
        },
        Family::IeeeToFloat32 => {
            let rounding = derivation.float_rounding()?;
            derivation.require_mode(rounding)?;
            Op::IeeeWidthConversion {
                source: IeeeWidth::Binary64,
                target: IeeeWidth::Binary32,
                rounding,
            }
        }
        Family::IeeeToFloat64 => Op::IeeeWidthConversion {
            source: IeeeWidth::Binary32,
            target: IeeeWidth::Binary64,
            rounding: derivation.float_rounding()?,
        },
        Family::NumericConvert => {
            if derivation.result_form().as_deref() != Some(ScalarForm::Text.wire()) {
                return Err(derivation.operand_forms_not_derivable());
            }
            Op::TextAdmission {
                text_type: derivation.read(BoundForm::TextBounds, read_text_bounds)?,
            }
        }
        Family::TextComparison(operator) => Op::TextComparison { operator },
        Family::EnumComparison(operator) => Op::EnumComparison { operator },
        Family::QuantityConversion => {
            if quantity_conversion_target_form(graph, node) != Some(ScalarForm::CarriedQuantity) {
                derivation.require_mode(RoundingMode::Exact)?;
            }
            let operation = quantity_conversion_operation(graph, node)
                .ok_or_else(|| derivation.operand_forms_not_derivable())?;
            let rounding = match &operation {
                Op::CarriedQuantityConversion { carrier, .. } => carrier_rounding(carrier),
                _ => RoundingMode::Exact,
            };
            derivation.require_mode(rounding)?;
            operation
        }
        Family::QuantityArithmetic(operator) => Op::QuantityArithmetic { operator },
        Family::QuantityComparison(operator) => Op::QuantityComparison { operator },
    })
}

#[cfg(test)]
mod tests;
