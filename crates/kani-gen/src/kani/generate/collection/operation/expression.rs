// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lower bounded collection expressions against the admitted graph and lexical binders.

use super::{
    aggregate_members, binding, parameter_name, refused, state_clause_parts,
    CollectionDomainRefusal, CollectionGraph, CollectionOperationConditionIdentity,
    CollectionUnsupportedReason, ConditionBindings, LiteralKind,
};
use crate::kani::{abi::i64_literal, identity::CollectionElementIdentity};
use filament_contract_model::{CheckedNodeId, CheckedSemanticNodeV2, CheckedTerm};
use filament_exact::{Bounds, Stop, StorageBudget};
use ix_trace_rs::implements;

mod numerics;

type Lowering<T> = Result<T, super::super::CollectionOperationLoweringError>;
const COLLECTION: &str = "filament.op.collection.";

#[derive(Clone)]
struct ValuePlan {
    rust: String,
    layout: Layout,
}

#[derive(Clone)]
enum Layout {
    Boolean,
    Integer(Option<(i64, i64)>),
    Numeric(String),
    Quantity {
        unit: String,
        carrier: Option<String>,
    },
    Collection {
        kind: &'static str,
        element: Box<Self>,
        minimum: u64,
        maximum: u64,
    },
}

impl Layout {
    fn value_slots(&self) -> Option<u64> {
        match self {
            Self::Collection {
                element, maximum, ..
            } => element.value_slots()?.checked_mul(*maximum)?.checked_add(1),
            _ => Some(1),
        }
    }
    fn type_expression(&self) -> String {
        match self {
            Self::Boolean => "filament_exact::ValueType::Boolean".into(),
            Self::Numeric(ty) => ty.clone(),
            Self::Quantity {
                unit,
                carrier: None,
            } => format!("filament_exact::ValueType::Quantity({unit})"),
            Self::Quantity {
                unit,
                carrier: Some(carrier),
            } => format!(
                "filament_exact::ValueType::carried_quantity(filament_exact::CarriedQuantityType::new({unit}, {carrier}), &execution.bounds, &execution.storage)?"
            ),
            Self::Integer(None) => "filament_exact::ValueType::Integer".into(),
            Self::Integer(Some((minimum, maximum))) => format!(
                "filament_exact::ValueType::Int(filament_exact::IntegerInterval::construct(filament_exact::Integer::from({}), filament_exact::Integer::from({}), &execution.bounds, &execution.storage)?)",
                i64_literal(*minimum),
                i64_literal(*maximum),
            ),
            Self::Collection {
                kind,
                element,
                minimum,
                maximum,
            } => format!(
                "filament_exact::ValueType::collection({}, &execution.bounds, &execution.storage)?",
                Self::collection_type_of(kind, element, *minimum, *maximum),
            ),
        }
    }

    fn collection_type_of(kind: &str, element: &Self, minimum: u64, maximum: u64) -> String {
        format!(
            "filament_exact::CollectionType::new(filament_exact::CollectionKind::{kind}, {}, Some(filament_exact::CardinalityBound::new({minimum}, {maximum}).map_err(|_| invalid_value())?))",
            element.type_expression(),
        )
    }

    fn collection_type(&self) -> Option<String> {
        let Self::Collection {
            kind,
            element,
            minimum,
            maximum,
        } = self
        else {
            return None;
        };
        Some(Self::collection_type_of(kind, element, *minimum, *maximum))
    }
}

struct Scope {
    name: String,
    layout: Layout,
}

struct Planner<'a, 'g> {
    graph: &'a CollectionGraph<'g>,
    clause: &'a CheckedNodeId,
    bindings: &'a ConditionBindings<'a>,
    declared: u64,
    scopes: Vec<Scope>,
    maximum_iterations: u64,
    value_slots: u64,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
}

fn unsupported(node: &CheckedNodeId, operation: &str) -> CollectionDomainRefusal {
    refused(CollectionUnsupportedReason::ExpressionNotSupported {
        node_id: node.clone(),
        operation: operation.to_owned(),
    })
}

pub(in crate::kani::generate::collection) fn has_collection_expression(
    graph: &CollectionGraph<'_>,
    body: &CheckedNodeId,
    bounds: &Bounds,
) -> Result<bool, Stop> {
    let Some(root) = graph.package.term(body) else {
        return Ok(false);
    };
    let mut pending = vec![root];
    let mut seen = std::collections::BTreeSet::new();
    loop {
        bounds.poll()?;
        match pending.pop() {
            Some(CheckedTerm::Application {
                operation,
                arguments,
                ..
            }) => {
                if operation
                    .identity()
                    .and_then(|id| id.strip_prefix(COLLECTION))
                    .is_some_and(|id| !matches!(id, "forall" | "exists"))
                {
                    return Ok(true);
                }
                pending.extend(arguments);
            }
            Some(CheckedTerm::Reference { target }) if seen.insert(target) => {
                pending.extend(graph.package.term(target));
            }
            Some(CheckedTerm::Binding { value, .. }) => pending.push(value),
            Some(CheckedTerm::Aggregate { members, .. }) => pending.extend(members),
            Some(_) => {}
            None => return Ok(false),
        }
    }
}

#[implements("FR-015-AC-186", "FR-015-AC-184", "FR-015-AC-185")]
pub(super) fn lower(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    body: &CheckedNodeId,
    bindings: &ConditionBindings<'_>,
    state: &'static str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Lowering<CollectionOperationConditionIdentity> {
    let failure = || unsupported(body, "clause");
    let (_, parameters, _) =
        state_clause_parts(&graph.index, graph.index.node(clause).ok_or_else(failure)?)
            .ok_or_else(failure)?;
    let mut planner = Planner {
        graph,
        clause,
        bindings,
        declared: parameters.len() as u64,
        scopes: Vec::new(),
        maximum_iterations: 0,
        value_slots: 0,
        bounds,
        storage,
    };
    let value = planner.node(body, state)?;
    if !matches!(value.layout, Layout::Boolean) {
        return Err(failure().into());
    }
    Ok(CollectionOperationConditionIdentity::Expression {
        node_id: body.clone(),
        expression: format!("boolean(&retained({}))", value.rust),
        maximum_iterations: planner.maximum_iterations,
        value_slots: planner.value_slots,
    })
}

impl Planner<'_, '_> {
    fn layout(&self, type_id: &CheckedNodeId) -> Lowering<Layout> {
        self.layout_for(type_id, false)
    }

    fn layout_for(&self, type_id: &CheckedNodeId, collection_element: bool) -> Lowering<Layout> {
        let failure = || unsupported(type_id, "value_type");
        let node = self.graph.index.node(type_id).ok_or_else(failure)?;
        let term = self.graph.index.term(node).ok_or_else(failure)?;
        let interval = |name| {
            let CheckedTerm::Literal { value, .. } = binding(aggregate_members(term)?, name)?
            else {
                return None;
            };
            value.as_str()?.parse::<i64>().ok()
        };
        match node.semantic_form.as_ref() {
            "boolean" => Ok(Layout::Boolean),
            "integer" => Ok(Layout::Integer(None)),
            "integer_range" => Ok(Layout::Integer(Some((
                interval("min").ok_or_else(failure)?,
                interval("max").ok_or_else(failure)?,
            )))),
            "rational_range" | "decimal_range" | "float_rounding" => {
                let members = aggregate_members(term).ok_or_else(failure)?;
                let base = self
                    .graph
                    .index
                    .node(&node.semantic_type)
                    .ok_or_else(failure)?;
                let expression = numerics::value_type(
                    node.semantic_form.as_ref(),
                    base.semantic_form.as_ref(),
                    members,
                    self.bounds,
                    self.storage,
                )?
                .ok_or_else(failure)?;
                Ok(Layout::Numeric(expression))
            }
            "unit" => Ok(Layout::Quantity {
                unit: numerics::declared_unit(
                    self.graph.package,
                    type_id,
                    self.bounds,
                    self.storage,
                )?
                .ok_or_else(failure)?,
                carrier: None,
            }),
            "carried_quantity" => {
                let members = aggregate_members(term).ok_or_else(failure)?;
                let carrier = numerics::quantity_carrier(
                    self.graph.package,
                    members,
                    self.bounds,
                    self.storage,
                )?
                .ok_or_else(failure)?;
                let unit = binding(members, "unit")
                    .and_then(super::super::term_target)
                    .ok_or_else(failure)?;
                Ok(Layout::Quantity {
                    unit: numerics::declared_unit(
                        self.graph.package,
                        &unit,
                        self.bounds,
                        self.storage,
                    )?
                    .ok_or_else(failure)?,
                    carrier: Some(carrier),
                })
            }
            "collection_bounds" if !collection_element => {
                let base = self
                    .graph
                    .index
                    .node(&node.semantic_type)
                    .ok_or_else(failure)?;
                let cardinality = |name| {
                    interval(name)
                        .and_then(|value| u64::try_from(value).ok())
                        .ok_or_else(failure)
                };
                let bounds = (cardinality("min")?, cardinality("max")?);
                let kind = match base.semantic_form.as_ref() {
                    "sequence" => "Sequence",
                    "ordered_set" => "OrderedSet",
                    "set" => "Set",
                    "bag" => "Bag",
                    _ => return Err(failure().into()),
                };
                let [CheckedTerm::Reference { target }] =
                    aggregate_members(self.graph.index.term(base).ok_or_else(failure)?)
                        .ok_or_else(failure)?
                else {
                    return Err(failure().into());
                };
                Ok(Layout::Collection {
                    kind,
                    element: Box::new(self.layout_for(target, true)?),
                    minimum: bounds.0,
                    maximum: bounds.1,
                })
            }
            "sequence" | "ordered_set" | "set" | "bag" => {
                Err(CollectionDomainRefusal::RequiresBound {
                    unbounded_type: type_id.clone(),
                }
                .into())
            }
            _ => Err(failure().into()),
        }
    }

    fn visit(&mut self, id: &CheckedNodeId) -> Lowering<()> {
        let _ = id;
        self.bounds.poll().map_err(Into::into)
    }

    fn node(&mut self, id: &CheckedNodeId, state: &str) -> Lowering<ValuePlan> {
        self.visit(id)?;
        let failure = || unsupported(id, "node");
        let node = self.graph.index.node(id).ok_or_else(failure)?;
        if node.semantic_form.as_ref() == "parameter" {
            return self.parameter(node);
        }
        let term = self.graph.index.term(node).ok_or_else(failure)?;
        self.term(id, term, state)
    }

    fn parameter(&self, node: &CheckedSemanticNodeV2) -> Lowering<ValuePlan> {
        let failure = || unsupported(&node.node_id, "parameter");
        let name = parameter_name(&self.graph.index, node).ok_or_else(failure)?;
        let level = super::super::parameter_level(&self.graph.index, node).ok_or_else(failure)?;
        if let Some(offset) = level.checked_sub(self.declared) {
            let scope = self
                .scopes
                .get(usize::try_from(offset).map_err(|_| failure())?)
                .filter(|scope| scope.name == name)
                .ok_or_else(failure)?;
            return Ok(ValuePlan {
                rust: format!("item_{level}.checked_copy(&execution.bounds, &execution.storage)?"),
                layout: scope.layout.clone(),
            });
        }
        let parameter = self
            .bindings
            .parameters
            .iter()
            .chain(self.bindings.result)
            .find(|parameter| parameter.name == name && parameter.type_id == node.semantic_type)
            .ok_or_else(failure)?;
        let rust = match parameter.domain {
            CollectionElementIdentity::Boolean => {
                format!("filament_exact::Value::Boolean({})", parameter.binding)
            }
            CollectionElementIdentity::Integer { .. } => format!(
                "as_integer_value(filament_exact::Integer::from({}))",
                parameter.binding
            ),
        };
        Ok(ValuePlan {
            rust,
            layout: self.layout(&node.semantic_type)?,
        })
    }

    fn term(&mut self, id: &CheckedNodeId, term: &CheckedTerm, state: &str) -> Lowering<ValuePlan> {
        self.visit(id)?;
        match term {
            CheckedTerm::Reference { target } => self.node(target, state),
            CheckedTerm::Literal {
                value_kind,
                value,
                type_id,
            } => {
                let layout = self.layout(type_id)?;
                let invalid_literal = || unsupported(id, "literal");
                let rust = match value_kind {
                    LiteralKind::Boolean => format!(
                        "filament_exact::Value::Boolean({})",
                        value.as_bool().ok_or_else(invalid_literal)?
                    ),
                    LiteralKind::Integer => {
                        let value = value
                            .as_str()
                            .and_then(|value| value.parse().ok())
                            .ok_or_else(invalid_literal)?;
                        format!(
                            "as_integer_value(filament_exact::Integer::from({}))",
                            i64_literal(value)
                        )
                    }
                    LiteralKind::Quantity => {
                        let Layout::Quantity { unit, .. } = &layout else {
                            return Err(invalid_literal().into());
                        };
                        let magnitude = numerics::rational(
                            value.as_str().ok_or_else(invalid_literal)?,
                            self.bounds,
                            self.storage,
                        )?
                        .ok_or_else(invalid_literal)?;
                        format!(
                            "filament_exact::Value::Quantity(filament_exact::Quantity::new({magnitude}, {unit}))"
                        )
                    }
                    kind => numerics::literal(
                        *kind,
                        value.as_str().ok_or_else(invalid_literal)?,
                        self.bounds,
                        self.storage,
                    )?
                    .ok_or_else(invalid_literal)?,
                };
                self.retain(id, &layout)?;
                Ok(ValuePlan { rust, layout })
            }
            CheckedTerm::Application {
                operation,
                arguments,
                result_type,
                ..
            } => {
                let identity = operation
                    .identity()
                    .ok_or_else(|| unsupported(id, "application"))?;
                let failure = || unsupported(id, identity);
                let layout = self.layout(result_type)?;
                let rust = match (identity, arguments.as_slice()) {
                    ("filament.op.record.project", [_]) => {
                        let (declaration, name) = operation
                            .projection_field()
                            .ok()
                            .flatten()
                            .ok_or_else(failure)?;
                        let node = self.graph.index.node(id).ok_or_else(failure)?;
                        let claim = self.graph.index.node(self.clause).ok_or_else(failure)?;
                        super::super::verify_claim_receiver(
                            &self.graph.index,
                            claim,
                            node,
                            declaration,
                        )?;
                        let fields = self
                            .graph
                            .package
                            .model_object_fields(declaration)
                            .ok()
                            .ok_or_else(failure)?;
                        let field = fields.field(name).ok_or_else(failure)?;
                        let slot = self
                            .bindings
                            .fields
                            .iter()
                            .find(|candidate| {
                                candidate.field_name == name
                                    && candidate.declaring_node_id == *field.declaring_node_id()
                            })
                            .ok_or_else(failure)?;
                        format!(
                            "{state}.{}.checked_copy(&execution.bounds, &execution.storage)?",
                            slot.slot
                        )
                    }
                    ("filament.op.state.pre", [read]) => return self.term(id, read, "pre"),
                    (
                        "filament.op.control.let",
                        [CheckedTerm::Binding {
                            name,
                            binder: Some(_),
                            value,
                        }, body],
                    ) => {
                        let value = self.term(id, value, state)?;
                        let binding = format!("item_{}", self.declared + self.scopes.len() as u64);
                        self.scopes.push(Scope {
                            name: name.to_string(),
                            layout: value.layout,
                        });
                        let body = self.term(id, body, state);
                        self.scopes.pop();
                        let body = body?;
                        return Ok(ValuePlan {
                            rust: format!("{{ let {binding} = {}; {} }}", value.rust, body.rust),
                            layout: body.layout,
                        });
                    }
                    ("filament.op.numeric.convert", [operand])
                        if matches!(layout, Layout::Integer(None)) =>
                    {
                        let operand = self.term(id, operand, state)?;
                        if !matches!(operand.layout, Layout::Integer(_)) {
                            return Err(failure().into());
                        }
                        operand.rust
                    }
                    ("filament.op.quantity.convert", [operand]) => {
                        let operand = self.term(id, operand, state)?;
                        match (&layout, &operand.layout, operation.mode().ok().flatten()) {
                            (
                                Layout::Quantity { unit, .. },
                                Layout::Quantity { unit: source, .. },
                                Some(mode),
                            ) if unit == source && mode.value == "exact" => {
                                format!(
                                    "admitted_value(execution, {}, {})?",
                                    layout.type_expression(),
                                    operand.rust
                                )
                            }
                            _ => return Err(failure().into()),
                        }
                    }
                    (identity, arguments) if identity.starts_with(COLLECTION) => {
                        let expression = self.collection(
                            id,
                            &identity[COLLECTION.len()..],
                            arguments,
                            &layout,
                            state,
                        )?;
                        if matches!(layout, Layout::Integer(Some(_))) {
                            format!(
                                "admitted_value(execution, {}, {expression})?",
                                layout.type_expression()
                            )
                        } else {
                            expression
                        }
                    }
                    (identity, arguments) => self.scalar(id, identity, arguments, state)?,
                };
                Ok(ValuePlan { rust, layout })
            }
            _ => Err(unsupported(id, "term").into()),
        }
    }

    fn retain(&mut self, id: &CheckedNodeId, layout: &Layout) -> Lowering<()> {
        let overflow = || unsupported(id, "value_slots");
        let slots = layout.value_slots().ok_or_else(overflow)?;
        self.value_slots = self.value_slots.checked_add(slots).ok_or_else(overflow)?;
        Ok(())
    }

    fn scan(&mut self, id: &CheckedNodeId, operation: &str, layout: &Layout) -> Lowering<Layout> {
        if matches!(operation, "contains" | "count") {
            let (name, proof) = if operation == "contains" {
                (
                    "filament.op.collection.contains",
                    "IR-1696 whole-operation Exact membership agreement for this source shape and probe domain",
                )
            } else {
                (
                    "filament.op.collection.count",
                    "IR-1696 whole-operation Exact agreement for the checked count predicate and full admitted source domain",
                )
            };
            return Err(refused(
                CollectionUnsupportedReason::MissingOperationAgreementProof {
                    operation: name.to_owned(),
                    proof: proof.to_owned(),
                },
            )
            .into());
        }
        let Layout::Collection {
            maximum, element, ..
        } = layout
        else {
            return Err(unsupported(id, operation).into());
        };
        self.maximum_iterations = self.maximum_iterations.max(*maximum);
        Ok((**element).clone())
    }

    fn binder(
        &mut self,
        id: &CheckedNodeId,
        term: &CheckedTerm,
        layout: Layout,
        state: &str,
    ) -> Lowering<(String, ValuePlan)> {
        let CheckedTerm::Binding { name, value, .. } = term else {
            return Err(unsupported(id, "binder").into());
        };
        let binding = format!("item_{}", self.declared + self.scopes.len() as u64);
        self.scopes.push(Scope {
            name: name.to_string(),
            layout,
        });
        let body = self.term(id, value, state);
        self.scopes.pop();
        Ok((binding, body?))
    }

    /// Count a literal range whose body returns its checked index unchanged.
    fn identity_range_length(&self, source: &CheckedTerm) -> Option<u64> {
        let range = match source {
            CheckedTerm::Reference { target } => self.graph.package.term(target)?,
            term => term,
        };
        let CheckedTerm::Application {
            operation,
            arguments,
            result_type,
            ..
        } = range
        else {
            return None;
        };
        if operation.identity()? != "filament.op.collection.seq" {
            return None;
        }
        let [low, high, CheckedTerm::Binding { name, value, .. }] = arguments.as_slice() else {
            return None;
        };
        let CheckedTerm::Reference { target } = value.as_ref() else {
            return None;
        };
        let parameter = self.graph.index.node(target)?;
        let binder_level = self
            .declared
            .checked_add(self.scopes.len().try_into().ok()?)?;
        if parameter.semantic_form.as_ref() != "parameter"
            || parameter_name(&self.graph.index, parameter)? != name.as_ref()
            || super::super::parameter_level(&self.graph.index, parameter)? != binder_level
        {
            return None;
        }
        let endpoint = |term: &CheckedTerm| {
            let term = match term {
                CheckedTerm::Reference { target } => self.graph.package.term(target)?,
                term => term,
            };
            let CheckedTerm::Literal {
                value_kind: LiteralKind::Integer,
                value,
                ..
            } = term
            else {
                return None;
            };
            value.as_str()?.parse::<i64>().ok()
        };
        let (low, high) = (endpoint(low)?, endpoint(high)?);
        let length = u64::try_from((i128::from(high) - i128::from(low) + 1).max(0)).ok()?;
        let Layout::Collection {
            kind: "Sequence",
            element,
            minimum,
            maximum,
        } = self.layout(result_type).ok()?
        else {
            return None;
        };
        if !(minimum..=maximum).contains(&length) {
            return None;
        }
        match element.as_ref() {
            Layout::Integer(None) => Some(length),
            Layout::Integer(Some((minimum, maximum)))
                if length == 0 || (*minimum <= low && high <= *maximum) =>
            {
                Some(length)
            }
            _ => None,
        }
    }

    fn collection(
        &mut self,
        id: &CheckedNodeId,
        operator: &str,
        args: &[CheckedTerm],
        layout: &Layout,
        state: &str,
    ) -> Lowering<String> {
        let failure = || unsupported(id, &format!("{COLLECTION}{operator}"));
        let ty = || layout.collection_type().ok_or_else(failure);
        match (operator, args) {
            ("sequence" | "ordered_set" | "set" | "bag", values) => {
                self.scan(id, operator, layout)?;
                let values = values
                    .iter()
                    .map(|value| self.term(id, value, state).map(|plan| plan.rust))
                    .collect::<Lowering<Vec<_>>>()?
                    .join(", ");
                Ok(format!("form_value(execution, {}, vec![{values}])?", ty()?))
            }
            ("size", [source]) => {
                let plan = self.term(id, source, state)?;
                if let Some(length) = self.identity_range_length(source) {
                    return Ok(format!(
                        "as_integer_value(filament_exact::Integer::from({length}_u64))"
                    ));
                }
                Ok(format!("size_value(&retained({}))", plan.rust))
            }
            ("index", [source, position]) => {
                let source = self.term(id, source, state)?;
                let position = self.term(id, position, state)?.rust;
                Ok(format!(
                    "collection(&retained({})).elements().get(usize::try_from(integer(&retained({position})).to_u64().ok_or_else(invalid_value)?).map_err(|_| invalid_value())?).ok_or_else(invalid_value)?.checked_copy(&execution.bounds, &execution.storage)?",
                    source.rust
                ))
            }
            ("seq", [low, high, binder]) => {
                self.scan(id, operator, layout)?;
                let low = self.term(id, low, state)?;
                let high = self.term(id, high, state)?;
                let (binding, body) = self.binder(id, binder, Layout::Integer(None), state)?;
                Ok(format!(
                    "range_value(execution, {}, integer(&retained({})), integer(&retained({})), |{binding}| Ok({}))?",
                    ty()?,
                    low.rust,
                    high.rust,
                    body.rust,
                ))
            }
            (
                "count"
                | "only"
                | "sum.integer"
                | "sum.rational"
                | "sum.decimal"
                | "sum.float32"
                | "sum.float64"
                | "sum.quantity"
                | "sum.carried_quantity"
                | "map"
                | "filter"
                | "forall"
                | "exists",
                [source, binder],
            ) => {
                let source = self.term(id, source, state)?;
                let element = self.scan(id, operator, &source.layout)?;
                let (binding, body) = self.binder(id, binder, element, state)?;
                let source = source.rust;
                let lambda = format!("|{binding}| Ok({})", body.rust);
                match operator {
                    "map" | "filter" => {
                        self.scan(id, operator, layout)?;
                        let helper = if operator == "map" {
                            "map_value"
                        } else {
                            "filter_value"
                        };
                        Ok(format!(
                            "{helper}(execution, {}, &({source}), {lambda})?",
                            ty()?
                        ))
                    }
                    "count" => Ok(format!("count_value(execution, &({source}), {lambda})?")),
                    "only" => Ok(format!("only_value(execution, &({source}), {lambda})?")),
                    "sum.integer"
                    | "sum.rational"
                    | "sum.decimal"
                    | "sum.float32"
                    | "sum.float64"
                    | "sum.quantity"
                    | "sum.carried_quantity" => Ok(format!(
                        "sum_value(execution, {}, &({source}), {lambda})?",
                        layout.type_expression()
                    )),
                    "forall" | "exists" => Ok(format!(
                        "quantify_value(execution, &({source}), {}, {lambda})?",
                        operator == "forall"
                    )),
                    _ => Err(failure().into()),
                }
            }
            ("contains" | "remove_one", [source, probe]) => {
                let source = self.term(id, source, state)?;
                let probe = self.term(id, probe, state)?.rust;
                self.scan(id, operator, &source.layout)?;
                let source = source.rust;
                if operator == "contains" {
                    Ok(format!(
                        "contains_value(execution, &({source}), &({probe}))?"
                    ))
                } else {
                    Ok(format!(
                        "remove_value(execution, {}, &({source}), &({probe}))?",
                        ty()?
                    ))
                }
            }
            ("sequence.drop_first" | "ordered_set.drop_first" | "convert", [source]) => {
                let source = self.term(id, source, state)?;
                self.scan(id, operator, &source.layout)?;
                self.scan(id, operator, layout)?;
                let skip = usize::from(operator != "convert");
                Ok(format!(
                    "copy_tail(execution, {}, &({}), {skip})?",
                    ty()?,
                    source.rust
                ))
            }
            ("fold", [source, binder, seed]) => {
                self.fold(id, operator, source, binder, Some(seed), state)
            }
            ("reduce", [source, binder]) => self.fold(id, operator, source, binder, None, state),
            _ => Err(failure().into()),
        }
    }

    fn fold(
        &mut self,
        id: &CheckedNodeId,
        operator: &str,
        source: &CheckedTerm,
        binder: &CheckedTerm,
        seed: Option<&CheckedTerm>,
        state: &str,
    ) -> Lowering<String> {
        let source = self.term(id, source, state)?;
        let element = self.scan(id, operator, &source.layout)?;
        let seed = seed.map(|term| self.term(id, term, state)).transpose()?;
        let CheckedTerm::Binding { name, value, .. } = binder else {
            return Err(unsupported(id, "accumulator").into());
        };
        let Some([item_binder]) = aggregate_members(value) else {
            return Err(unsupported(id, "accumulator_body").into());
        };
        let accumulator = format!("item_{}", self.declared + self.scopes.len() as u64);
        let layout = seed
            .as_ref()
            .map_or_else(|| element.clone(), |seed| seed.layout.clone());
        self.scopes.push(Scope {
            name: name.to_string(),
            layout,
        });
        let body = self.binder(id, item_binder, element, state);
        self.scopes.pop();
        let (binding, body) = body?;
        let seed = seed.map_or_else(|| "None".into(), |seed| format!("Some({})", seed.rust));
        Ok(format!(
            "fold_value(execution, &({}), {seed}, |{accumulator}, {binding}| Ok({}))?",
            source.rust, body.rust,
        ))
    }

    fn scalar(
        &mut self,
        id: &CheckedNodeId,
        identity: &str,
        args: &[CheckedTerm],
        state: &str,
    ) -> Lowering<String> {
        let plans = args
            .iter()
            .map(|term| self.term(id, term, state))
            .collect::<Lowering<Vec<_>>>()?;
        let values = plans
            .iter()
            .map(|plan| plan.rust.as_str())
            .collect::<Vec<_>>();
        let boolean = |expression| format!("filament_exact::Value::Boolean({expression})");
        let integer = |left, method, right| {
            format!(
                "integer_operation(execution, filament_exact::IntegerArithmetic::{method}(integer(&retained({left})), integer(&retained({right}))))?"
            )
        };
        let compare = |left, operator, right| {
            boolean(format!(
                "integer(&retained({left})) {operator} integer(&retained({right}))"
            ))
        };
        let equal = |left, operator, right| {
            boolean(format!(
                "({operator}structural_equal(execution, &retained({left}), &retained({right}))?)"
            ))
        };
        Ok(match (identity, values.as_slice()) {
            (
                "filament.op.integer.eq" | "filament.op.numeric.eq" | "filament.op.structural.eq",
                [a, b],
            ) if plans
                .iter()
                .all(|plan| matches!(plan.layout, Layout::Integer(_))) =>
            {
                compare(a, "==", b)
            }
            (
                "filament.op.integer.ne" | "filament.op.numeric.ne" | "filament.op.structural.ne",
                [a, b],
            ) if plans
                .iter()
                .all(|plan| matches!(plan.layout, Layout::Integer(_))) =>
            {
                compare(a, "!=", b)
            }
            ("filament.op.boolean.not", [value]) => boolean(format!("!boolean(&({value}))")),
            ("filament.op.boolean.and", [a, b]) => {
                boolean(format!("boolean(&({a})) && boolean(&({b}))"))
            }
            ("filament.op.boolean.or", [a, b]) => {
                boolean(format!("boolean(&({a})) || boolean(&({b}))"))
            }
            ("filament.op.boolean.implies", [a, b]) => {
                boolean(format!("!boolean(&({a})) || boolean(&({b}))"))
            }
            ("filament.op.control.if", [a, b, c]) => {
                format!("if boolean(&({a})) {{ {b} }} else {{ {c} }}")
            }
            (
                "filament.op.boolean.eq"
                | "filament.op.integer.eq"
                | "filament.op.numeric.eq"
                | "filament.op.rational.eq"
                | "filament.op.decimal.eq"
                | "filament.op.structural.eq",
                [a, b],
            ) => equal(a, "", b),
            (
                "filament.op.boolean.ne"
                | "filament.op.integer.ne"
                | "filament.op.numeric.ne"
                | "filament.op.rational.ne"
                | "filament.op.decimal.ne"
                | "filament.op.structural.ne",
                [a, b],
            ) => equal(a, "!", b),
            ("filament.op.ieee.numeric_equal", [a, b]) => {
                boolean(format!("ieee_equal(execution, &({a}), &({b}))?"))
            }
            ("filament.op.quantity.eq", [a, b]) => {
                boolean(format!("quantity_equal(execution, &({a}), &({b}))?"))
            }
            ("filament.op.quantity.ne", [a, b]) => {
                boolean(format!("!quantity_equal(execution, &({a}), &({b}))?"))
            }
            ("filament.op.integer.lt" | "filament.op.numeric.lt", [a, b]) => compare(a, "<", b),
            ("filament.op.integer.le" | "filament.op.numeric.le", [a, b]) => compare(a, "<=", b),
            ("filament.op.integer.gt" | "filament.op.numeric.gt", [a, b]) => compare(a, ">", b),
            ("filament.op.integer.ge" | "filament.op.numeric.ge", [a, b]) => compare(a, ">=", b),
            ("filament.op.integer.add", [a, b]) => integer(a, "Add", b),
            ("filament.op.integer.sub", [a, b]) => integer(a, "Subtract", b),
            ("filament.op.integer.mul", [a, b]) => integer(a, "Multiply", b),
            _ => return Err(unsupported(id, identity).into()),
        })
    }
}
