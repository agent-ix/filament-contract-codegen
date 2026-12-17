// SPDX-License-Identifier: AGPL-3.0-or-later
//! Whole-object collection clause lowering from the canonical admitted graph.

use super::enumeration::CollectionEnumSlots;
mod expression;

pub(super) use expression::has_collection_expression;

use super::{
    aggregate_members, application_arguments, binding, parameter_name, resolve_collection_field,
    state_clause_parts, term_target, CollectionClaimRole, CollectionDomainRefusal,
    CollectionElementDomain, CollectionFieldDomain, CollectionGraph,
};
use crate::kani::generate::{
    enum_value::{EnumDomain, EnumRustAdapter},
    typed_value::AdmittedTypedValue,
};
use crate::core::ir::checked_term::{bound_members, reference};
use crate::kani::{
    generate::{
        outcome::CollectionUnsupportedReason,
        spec::{CollectionOperationSpec, ExprText},
    },
    identity::{
        CollectionElementIdentity, CollectionKindIdentity, CollectionObjectFieldIdentity,
        CollectionOperationConditionIdentity, CollectionOperationIdentity,
        CollectionOperationValueIdentity, CollectionPredicateIdentity, SymbolicBounds,
    },
};
use filament_contract_model::{
    CheckedCollectionKind, CheckedMemberType, CheckedNodeId, CheckedTerm, LiteralKind,
    StateClauseKind,
};
use std::collections::BTreeSet;

struct ConditionBindings<'a> {
    fields: &'a [CollectionObjectFieldIdentity],
    parameters: &'a [CollectionOperationValueIdentity],
    result: Option<&'a CollectionOperationValueIdentity>,
    enums: &'a CollectionEnumSlots,
}

pub(super) struct LoweredOperation {
    pub(super) clause: CheckedNodeId,
    pub(super) spec: CollectionOperationSpec,
    pub(super) obligation: fsl_package::ObligationIdentity,
    pub(super) link_refusal: Option<super::UnsupportedObligation>,
}

fn refused(reason: CollectionUnsupportedReason) -> CollectionDomainRefusal {
    CollectionDomainRefusal::OperationContext(reason)
}

fn primitive(
    domain: CollectionElementDomain,
) -> Result<CollectionElementIdentity, CollectionDomainRefusal> {
    match domain {
        CollectionElementDomain::Boolean => Ok(CollectionElementIdentity::Boolean),
        CollectionElementDomain::Integer { minimum, maximum } => {
            Ok(CollectionElementIdentity::Integer {
                minimum: i64::try_from(minimum).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInI64)
                })?,
                maximum: i64::try_from(maximum).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInI64)
                })?,
            })
        }
    }
}

fn field_domain(
    member: &CheckedMemberType,
    kinds: &mut Vec<CollectionKindIdentity>,
) -> Result<SymbolicBounds, CollectionDomainRefusal> {
    let scalar = |member: &CheckedMemberType| match member {
        CheckedMemberType::Boolean => Ok(SymbolicBounds::Boolean),
        CheckedMemberType::IntRange { lower, upper } if lower <= upper => {
            Ok(SymbolicBounds::Integer {
                minimum: i64::try_from(*lower).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInI64)
                })?,
                maximum: i64::try_from(*upper).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInI64)
                })?,
            })
        }
        _ => Err(refused(CollectionUnsupportedReason::UnsupportedObjectState)),
    };
    match member {
        CheckedMemberType::Collection {
            kind,
            element,
            bounds: Some((minimum, maximum)),
        } if minimum <= maximum => {
            if matches!(element.as_ref(), CheckedMemberType::Variant(_)) {
                return Err(refused(
                    CollectionUnsupportedReason::EnumCollectionElementNotLowered,
                ));
            }
            let kind = match kind {
                CheckedCollectionKind::Sequence => CollectionKindIdentity::Sequence,
                CheckedCollectionKind::OrderedSet => CollectionKindIdentity::OrderedSet,
                CheckedCollectionKind::Set => CollectionKindIdentity::Set,
                CheckedCollectionKind::Bag => CollectionKindIdentity::Bag,
            };
            kinds.push(kind);
            Ok(SymbolicBounds::Sequence {
                minimum_length: i64::try_from(*minimum).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
                })?,
                maximum_length: i64::try_from(*maximum).map_err(|_| {
                    refused(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
                })?,
                element: Box::new(field_domain(element, kinds)?),
            })
        }
        _ => scalar(member),
    }
}

fn parameter(
    graph: &CollectionGraph<'_>,
    id: &CheckedNodeId,
    index: usize,
    enums: &CollectionEnumSlots,
    result: bool,
) -> Result<CollectionOperationValueIdentity, CollectionDomainRefusal> {
    let failure = || refused(CollectionUnsupportedReason::UnsupportedOperationParameter);
    let node = graph.index.node(id).ok_or_else(failure)?;
    let name = parameter_name(&graph.index, node).ok_or_else(failure)?;
    let enumeration = if result {
        enums.result()
    } else {
        enums.parameter(name)
    };
    let ty = graph.index.node(&node.semantic_type).ok_or_else(failure)?;
    let domain = if let Some(domain) = enumeration {
        if domain.declaration() != &node.semantic_type {
            return Err(failure());
        }
        let (minimum, maximum) = domain.rank_bounds();
        CollectionElementDomain::Integer {
            minimum: minimum.into(),
            maximum: maximum.into(),
        }
    } else {
        match ty.semantic_form.as_ref() {
            "boolean" => CollectionElementDomain::Boolean,
            "integer_range" => {
                let members = graph
                    .index
                    .term(ty)
                    .and_then(aggregate_members)
                    .ok_or_else(failure)?;
                let number = |name| match binding(members, name)? {
                    CheckedTerm::Literal { value, .. } => value.as_str()?.parse::<i128>().ok(),
                    _ => None,
                };
                let (minimum, maximum) = (
                    number("min").ok_or_else(failure)?,
                    number("max").ok_or_else(failure)?,
                );
                if minimum > maximum {
                    return Err(failure());
                }
                CollectionElementDomain::Integer { minimum, maximum }
            }
            _ => return Err(failure()),
        }
    };
    Ok(CollectionOperationValueIdentity {
        node_id: id.clone(),
        type_id: node.semantic_type.clone(),
        name: name.to_owned(),
        binding: format!("parameter_{index}"),
        domain: primitive(domain)?,
    })
}

fn anchor(graph: &CollectionGraph<'_>, clause: &CheckedNodeId) -> Option<CheckedNodeId> {
    let node = graph.index.node(clause)?;
    let arguments = graph.index.term(node).and_then(application_arguments)?;
    term_target(arguments.get(1)?)
}

pub(super) fn lower(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    selected: Option<&CollectionFieldDomain>,
    claim: &crate::kani::identity::V2ClauseObligationClaim,
    typed_values: &[AdmittedTypedValue],
) -> Result<LoweredOperation, CollectionDomainRefusal> {
    let failure = || refused(CollectionUnsupportedReason::UnsupportedClaimShape);
    if selected.is_some_and(|field| {
        matches!(
            field.predicate,
            CollectionPredicateIdentity::IntegerIfAtMost { .. }
        )
    }) {
        return Err(failure());
    }
    let node = graph.index.node(clause).ok_or_else(failure)?;
    let (kind, declared, body) = state_clause_parts(&graph.index, node).ok_or_else(failure)?;
    let anchor_id = anchor(graph, clause).ok_or_else(failure)?;
    let enums = CollectionEnumSlots::selected(typed_values);
    let extended = has_collection_expression(graph, &body);
    if selected.is_none() && !extended {
        return Err(failure());
    }
    let Some(CheckedTerm::OperationAnchorBody(anchor)) = graph.package.term(&anchor_id) else {
        return Err(failure());
    };
    let [receiver_type, _, _] =
        bound_members(&anchor.members, ["context", "operation", "frame"]).ok_or_else(failure)?;
    let receiver_type = reference(receiver_type).ok_or_else(failure)?;
    let fields = graph
        .package
        .model_object_fields(receiver_type)
        .map_err(|_| refused(CollectionUnsupportedReason::FieldNotAdmitted))?;
    let fields = fields
        .fields()
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let invalid_field = || refused(CollectionUnsupportedReason::UnsupportedObjectState);
            let member = field.member_type().ok_or_else(invalid_field)?;
            let mut kinds = Vec::new();
            let bounds = if let Some(domain) = enums.field(field.declaring_node_id(), field.name()) {
                if !matches!(member, CheckedMemberType::Variant(declaration) if declaration == domain.declaration()) {
                    return Err(invalid_field());
                }
                let (minimum, maximum) = domain.rank_bounds();
                SymbolicBounds::Integer { minimum, maximum }
            } else {
                let bounds = field_domain(member, &mut kinds)?;
                if kinds.len() > 1 {
                    return Err(invalid_field());
                }
                bounds
            };
            Ok(CollectionObjectFieldIdentity {
                declaring_node_id: field.declaring_node_id().clone(),
                field_name: field.name().to_owned(),
                slot: format!("field_{index}"),
                bounds,
                collection_kind: kinds.first().copied(),
                nested_kinds: kinds.get(1..).unwrap_or_default().to_vec(),
            })
        })
        .collect::<Result<Vec<_>, CollectionDomainRefusal>>()?;
    let selected_field = selected
        .map(|selected| {
            fields
                .iter()
                .position(|field| field.field_name == selected.field_name)
                .ok_or_else(|| refused(CollectionUnsupportedReason::FieldNotAdmitted))
        })
        .transpose()?;
    let mut parameters = Vec::new();
    let mut result = None;
    for term in declared.iter().skip(1) {
        let id = term_target(term).ok_or_else(failure)?;
        let is_result = kind == StateClauseKind::Postcondition
            && graph
                .index
                .node(&id)
                .and_then(|node| parameter_name(&graph.index, node))
                == Some("result");
        let mut value =
            parameter(graph, &id, parameters.len(), &enums, is_result).map_err(|reason| {
                if is_result {
                    refused(CollectionUnsupportedReason::UnsupportedOperationResult)
                } else {
                    reason
                }
            })?;
        if is_result {
            value.binding = "subject_result".to_owned();
            if result.replace(value).is_some() {
                return Err(refused(
                    CollectionUnsupportedReason::UnsupportedOperationResult,
                ));
            }
        } else {
            parameters.push(value);
        }
    }
    let primary = lower_condition(
        graph,
        clause,
        &body,
        &ConditionBindings {
            fields: &fields,
            parameters: &parameters,
            result: result.as_ref(),
            enums: &enums,
        },
        "state",
        extended,
    )?;
    let identity = CollectionOperationIdentity {
        quantifier_id: selected.map(|field| field.quantifier.clone()),
        projection_id: selected.map(|field| field.projection.clone()),
        predicate_id: selected.map(|field| field.predicate_id.clone()),
        predicate: selected.map(|field| field.predicate.clone()),
        anchor_id: anchor_id.clone(),
        fields,
        selected_field,
        parameters,
        result,
        preconditions: Vec::new(),
        condition: primary,
        precondition_bodies: Vec::new(),
    };
    let mut spec = CollectionOperationSpec {
        identity,
        typed_values: typed_values
            .iter()
            .map(AdmittedTypedValue::identity)
            .collect(),
        enums,
        postcondition: kind == StateClauseKind::Postcondition,
        method: None,
    };
    if spec.postcondition {
        for sibling in graph.preconditions.get(&anchor_id).into_iter().flatten() {
            let Some((StateClauseKind::Precondition, _, body)) =
                state_clause_parts(&graph.index, sibling)
            else {
                continue;
            };
            let condition = lower_condition(
                graph,
                &sibling.node_id,
                &body,
                &ConditionBindings {
                    fields: &spec.identity.fields,
                    parameters: &spec.identity.parameters,
                    result: None,
                    enums: &spec.enums,
                },
                "pre",
                has_collection_expression(graph, &body),
            )
            .map_err(|_| {
                refused(
                    CollectionUnsupportedReason::UnsupportedSiblingPrecondition {
                        precondition: sibling.node_id.clone(),
                    },
                )
            })?;
            spec.identity.preconditions.push(sibling.node_id.clone());
            spec.identity.precondition_bodies.push(condition);
        }
    }
    Ok(LoweredOperation {
        clause: clause.clone(),
        spec,
        obligation: claim.obligation.clone(),
        link_refusal: None,
    })
}

fn lower_condition(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    body: &CheckedNodeId,
    context: &ConditionBindings<'_>,
    state: &'static str,
    extended: bool,
) -> Result<CollectionOperationConditionIdentity, CollectionDomainRefusal> {
    if extended {
        return expression::lower(graph, clause, body, context, state);
    }
    condition(graph, clause, body, context, state, &mut 256)
        .ok_or_else(|| refused(CollectionUnsupportedReason::UnsupportedClaimShape))
}

pub(super) fn first_quantifier<'a>(
    graph: &CollectionGraph<'a>,
    body: &CheckedNodeId,
) -> Option<&'a filament_contract_model::CheckedSemanticNodeV2> {
    let mut pending = vec![body.clone()];
    let mut budget = 256usize;
    while let Some(id) = pending.pop() {
        budget = budget.checked_sub(1)?;
        let node = graph.index.node(&id)?;
        let CheckedTerm::Application {
            operation,
            arguments,
            ..
        } = graph.index.term(node)?
        else {
            continue;
        };
        match operation.identity()? {
            "filament.op.collection.forall" | "filament.op.collection.exists" => return Some(node),
            "filament.op.boolean.and" => {
                for argument in arguments.iter().rev() {
                    if let Some(target) = term_target(argument) {
                        pending.push(target);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn collection_read(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    term: &CheckedTerm,
    context: &ConditionBindings<'_>,
    current: &str,
) -> Option<String> {
    let node = graph.index.node(&term_target(term)?)?;
    let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = graph.index.term(node)?
    else {
        return None;
    };
    if operation.identity()? == "filament.op.state.pre" {
        return collection_read(graph, clause, arguments.first()?, context, "pre");
    }
    if operation.identity()? != "filament.op.record.project" {
        return None;
    }
    let (declaration, name) = operation.projection_field().ok()??;
    super::verify_claim_receiver(&graph.index, graph.index.node(clause)?, node, declaration)
        .ok()?;
    let fields = graph.package.model_object_fields(declaration).ok()?;
    let field = fields.field(name)?;
    let index = context.fields.iter().position(|candidate| {
        candidate.field_name == name && candidate.declaring_node_id == *field.declaring_node_id()
    })?;
    matches!(
        context.fields[index].bounds,
        SymbolicBounds::Sequence { .. }
    )
    .then(|| format!("&{current}.field_{index}"))
}

fn condition(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    body: &CheckedNodeId,
    context: &ConditionBindings<'_>,
    current: &str,
    budget: &mut usize,
) -> Option<CollectionOperationConditionIdentity> {
    *budget = budget.checked_sub(1)?;
    let node = graph.index.node(body)?;
    if let Some(CheckedTerm::Application {
        operation,
        arguments,
        ..
    }) = graph.index.term(node)
    {
        if operation.identity()? == "filament.op.boolean.and" {
            let [left, right] = arguments.as_slice() else {
                return None;
            };
            return Some(CollectionOperationConditionIdentity::And(
                Box::new(condition_operand(
                    graph, clause, left, context, current, budget,
                )?),
                Box::new(condition_operand(
                    graph, clause, right, context, current, budget,
                )?),
            ));
        }
        if operation.identity()? == "filament.op.structural.eq" {
            let [left, right] = arguments.as_slice() else {
                return None;
            };
            let (left, right) = (
                collection_read(graph, clause, left, context, current)?,
                collection_read(graph, clause, right, context, current)?,
            );
            return Some(CollectionOperationConditionIdentity::Scalar {
                expression: ExprText::new(format!("structural_equal({left}, {right})"))
                    .ok()?
                    .as_str()
                    .to_owned(),
            });
        }
    }
    let role = if state_clause_parts(&graph.index, graph.index.node(clause)?)?.0
        == StateClauseKind::Postcondition
    {
        CollectionClaimRole::Postcondition
    } else {
        CollectionClaimRole::Precondition
    };
    if let Ok(collection) =
        resolve_collection_field(graph.package, &graph.index, clause, node, role)
    {
        let field = context
            .fields
            .iter()
            .position(|field| field.field_name == collection.field_name)?;
        if matches!(
            collection.predicate,
            CollectionPredicateIdentity::IntegerIfAtMost { .. }
        ) {
            return None;
        }
        return Some(CollectionOperationConditionIdentity::Quantifier {
            field,
            operation: collection.quantifier_operation,
            predicate: collection.predicate,
        });
    }
    let mut visiting = BTreeSet::new();
    let expression = scalar_condition(
        graph,
        clause,
        &CheckedTerm::Reference {
            target: body.clone(),
        },
        context,
        &mut visiting,
        budget,
        current,
    )?;
    Some(CollectionOperationConditionIdentity::Scalar {
        expression: ExprText::new(expression).ok()?.as_str().to_owned(),
    })
}

fn condition_operand(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    term: &CheckedTerm,
    context: &ConditionBindings<'_>,
    current: &str,
    budget: &mut usize,
) -> Option<CollectionOperationConditionIdentity> {
    if let CheckedTerm::Reference { target } = term {
        return condition(graph, clause, target, context, current, budget);
    }
    let expression = scalar_condition(
        graph,
        clause,
        term,
        context,
        &mut BTreeSet::new(),
        budget,
        current,
    )?;
    Some(CollectionOperationConditionIdentity::Scalar {
        expression: ExprText::new(expression).ok()?.as_str().to_owned(),
    })
}

fn projection_slot<'a>(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    term: &CheckedTerm,
    context: &'a ConditionBindings<'_>,
) -> Option<&'a CollectionObjectFieldIdentity> {
    let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = term
    else {
        return None;
    };
    let (declaration, name) = operation.projection_field().ok()??;
    let [receiver] = arguments.as_slice() else {
        return None;
    };
    let deref = graph.index.node(&term_target(receiver)?)?;
    let CheckedTerm::Application {
        operation,
        arguments,
        result_type,
        ..
    } = graph.index.term(deref)?
    else {
        return None;
    };
    if operation.identity()? != "filament.op.model.deref" || result_type != declaration {
        return None;
    }
    let [receiver] = arguments.as_slice() else {
        return None;
    };
    let (_, parameters, _) = state_clause_parts(&graph.index, graph.index.node(clause)?)?;
    if term_target(parameters.first()?)? != term_target(receiver)? {
        return None;
    }
    let fields = graph.package.model_object_fields(declaration).ok()?;
    let field = fields.field(name)?;
    context.fields.iter().find(|candidate| {
        candidate.field_name == name && candidate.declaring_node_id == *field.declaring_node_id()
    })
}

fn enum_operand<'a>(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    term: &CheckedTerm,
    context: &'a ConditionBindings<'_>,
    budget: &mut usize,
    current: &str,
) -> Option<(&'a EnumDomain, String)> {
    *budget = budget.checked_sub(1)?;
    match term {
        CheckedTerm::Reference { target } => {
            let node = graph.index.node(target)?;
            if node.semantic_form.as_ref() != "parameter" {
                return enum_operand(
                    graph,
                    clause,
                    graph.index.term(node)?,
                    context,
                    budget,
                    current,
                );
            }
            let name = parameter_name(&graph.index, node)?;
            let scalar = context
                .parameters
                .iter()
                .chain(context.result)
                .find(|value| value.name == name && value.type_id == node.semantic_type)?;
            let domain = if scalar.binding == "subject_result" {
                context.enums.result()?
            } else {
                context.enums.parameter(name)?
            };
            (domain.declaration() == &node.semantic_type).then(|| (domain, scalar.binding.clone()))
        }
        CheckedTerm::Literal { type_id, value, .. } => {
            let domain = context.enums.declaration(type_id)?;
            let case = value.as_str()?;
            let member = domain
                .shape()
                .variants()
                .find(|variant| variant.case() == case)?;
            Some((domain, domain.shape().rank(member)?.to_string()))
        }
        CheckedTerm::Application {
            operation,
            arguments,
            ..
        } => match operation.identity()? {
            "filament.op.state.pre" => {
                let [argument] = arguments.as_slice() else {
                    return None;
                };
                enum_operand(graph, clause, argument, context, budget, "pre")
            }
            "filament.op.record.project" => {
                let field = projection_slot(graph, clause, term, context)?;
                let domain = context
                    .enums
                    .field(&field.declaring_node_id, &field.field_name)?;
                Some((domain, format!("{current}.{}", field.slot)))
            }
            _ => None,
        },
        _ => None,
    }
}

fn scalar_condition(
    graph: &CollectionGraph<'_>,
    clause: &CheckedNodeId,
    term: &CheckedTerm,
    context: &ConditionBindings<'_>,
    visiting: &mut BTreeSet<CheckedNodeId>,
    budget: &mut usize,
    current: &str,
) -> Option<String> {
    *budget = budget.checked_sub(1)?;
    match term {
        CheckedTerm::Reference { target } => {
            if !visiting.insert(target.clone()) {
                return None;
            }
            let node = graph.index.node(target)?;
            let expression = if node.semantic_form.as_ref() == "parameter" {
                let name = parameter_name(&graph.index, node)?;
                let value = context
                    .parameters
                    .iter()
                    .chain(context.result)
                    .find(|value| value.name == name && value.type_id == node.semantic_type)?;
                if context.enums.declaration(&node.semantic_type).is_some() {
                    return None;
                }
                match value.domain {
                    CollectionElementIdentity::Boolean => value.binding.clone(),
                    CollectionElementIdentity::Integer { .. } => {
                        format!("filament_exact::Integer::from({})", value.binding)
                    }
                }
            } else {
                scalar_condition(
                    graph,
                    clause,
                    graph.index.term(node)?,
                    context,
                    visiting,
                    budget,
                    current,
                )?
            };
            visiting.remove(target);
            Some(expression)
        }
        CheckedTerm::Literal {
            value_kind: LiteralKind::Boolean,
            value,
            ..
        } => Some(value.as_bool()?.to_string()),
        CheckedTerm::Literal {
            value_kind: LiteralKind::Integer,
            value,
            ..
        } => {
            let value = value.as_str()?.parse::<i64>().ok()?;
            Some(format!("filament_exact::Integer::from({value}_i64)"))
        }
        CheckedTerm::Application {
            operation,
            arguments,
            ..
        } => {
            let identity = operation.identity()?;
            if identity == "filament.op.record.project" {
                let field = projection_slot(graph, clause, term, context)?;
                if context
                    .enums
                    .field(&field.declaring_node_id, &field.field_name)
                    .is_some()
                {
                    return None;
                }
                let slot = &field.slot;
                return match field.bounds {
                    SymbolicBounds::Boolean => Some(format!("boolean(&{current}.{slot})")),
                    SymbolicBounds::Integer { .. } => {
                        Some(format!("integer(&{current}.{slot}).clone()"))
                    }
                    SymbolicBounds::Sequence { .. } => None,
                };
            }
            if let Some((_, operator, _)) = crate::kani::generate::enum_scalar::OPERATORS
                .iter()
                .find(|(operation_id, _, _)| *operation_id == identity)
            {
                let [left, right] = arguments.as_slice() else {
                    return None;
                };
                let (domain, left) = enum_operand(graph, clause, left, context, budget, current)?;
                let (right_domain, right) =
                    enum_operand(graph, clause, right, context, budget, current)?;
                return (domain == right_domain)
                    .then_some(())
                    .and_then(|()| domain.compare_ranks(*operator, &left, &right).ok());
            }
            let args = arguments
                .iter()
                .map(|arg| scalar_condition(graph, clause, arg, context, visiting, budget, current))
                .collect::<Option<Vec<_>>>()?;
            match (identity, args.as_slice()) {
                ("filament.op.boolean.not", [a]) => crate::kani::generate::agreement::expression(
                    identity,
                    &[],
                    &format!("({a})"),
                    "",
                ),
                (
                    "filament.op.boolean.and"
                    | "filament.op.boolean.or"
                    | "filament.op.boolean.implies"
                    | "filament.op.boolean.eq"
                    | "filament.op.boolean.ne",
                    [a, b],
                ) => crate::kani::generate::agreement::expression(
                    identity,
                    &[],
                    &format!("({a})"),
                    &format!("({b})"),
                ),
                ("filament.op.integer.eq" | "filament.op.numeric.eq", [a, b]) => {
                    Some(format!("({a}) == ({b})"))
                }
                ("filament.op.integer.ne" | "filament.op.numeric.ne", [a, b]) => {
                    Some(format!("({a}) != ({b})"))
                }
                ("filament.op.integer.ge" | "filament.op.numeric.ge", [a, b]) => {
                    Some(format!("({a}) >= ({b})"))
                }
                ("filament.op.integer.le" | "filament.op.numeric.le", [a, b]) => {
                    Some(format!("({a}) <= ({b})"))
                }
                ("filament.op.integer.gt" | "filament.op.numeric.gt", [a, b]) => {
                    Some(format!("({a}) > ({b})"))
                }
                ("filament.op.integer.lt" | "filament.op.numeric.lt", [a, b]) => {
                    Some(format!("({a}) < ({b})"))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn validate(
    request: &crate::kani::generate::outcome::KaniObligationRequest<'_>,
    operation: &LoweredOperation,
    node_id: &CheckedNodeId,
) -> Result<(), crate::kani::generate::outcome::UnsupportedObligation> {
    use crate::kani::generate::{outcome::UnsupportedObligation, spec::CollectionElement};
    let failure = |reason| UnsupportedObligation::CollectionClaimNotRendered {
        node_id: node_id.clone(),
        reason,
    };
    let value_bytes = u64::try_from(std::mem::size_of::<filament_exact::Value>())
        .map_err(|_| failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness))?;
    let mut bytes = 0u64;
    let mut capacity_failure = None;
    for condition in std::iter::once(&operation.spec.identity.condition)
        .chain(&operation.spec.identity.precondition_bodies)
    {
        if let CollectionOperationConditionIdentity::Expression {
            node_id,
            maximum_iterations,
            value_slots,
            ..
        } = condition
        {
            let required = maximum_iterations.checked_add(1).ok_or_else(|| {
                failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
            })?;
            if request
                .unwind
                .explicit_bound()
                .is_some_and(|bound| required > u64::from(bound))
            {
                return Err(UnsupportedObligation::CollectionClaimNotRendered {
                    node_id: node_id.clone(),
                    reason: CollectionUnsupportedReason::UnwindBelowCollectionBound {
                        required,
                        supplied: request.unwind.explicit_bound().unwrap_or(0),
                    },
                });
            }
            bytes = value_slots
                .checked_mul(value_bytes)
                .and_then(|value| bytes.checked_add(value))
                .ok_or_else(|| {
                    failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
                })?;
        }
    }
    for field in &operation.spec.identity.fields {
        let storage = match &field.bounds {
            SymbolicBounds::Sequence {
                maximum_length,
                element,
                ..
            } => {
                let maximum = u64::try_from(*maximum_length).map_err(|_| {
                    failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
                })?;
                let required = maximum.checked_add(1).ok_or_else(|| {
                    failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness)
                })?;
                if request
                    .unwind
                    .explicit_bound()
                    .is_some_and(|bound| required > u64::from(bound))
                {
                    return Err(failure(
                        CollectionUnsupportedReason::UnwindBelowCollectionBound {
                            required,
                            supplied: request.unwind.explicit_bound().unwrap_or(0),
                        },
                    ));
                }
                let (primitive, input_bytes) = match element.as_ref() {
                    SymbolicBounds::Boolean => (CollectionElement::Boolean, 1),
                    SymbolicBounds::Integer { minimum, maximum } => (
                        CollectionElement::Integer {
                            minimum: *minimum,
                            maximum: *maximum,
                        },
                        8,
                    ),
                    _ => return Err(failure(CollectionUnsupportedReason::UnsupportedObjectState)),
                };
                if field
                    .collection_kind
                    .is_some_and(CollectionKindIdentity::is_unique)
                    && capacity_failure.is_none()
                {
                    capacity_failure =
                        super::unique_capacity_exceeded(primitive, maximum).map(|capacity| {
                            CollectionUnsupportedReason::UniqueElementCapacityExceeded {
                                capacity,
                                declared_maximum: maximum,
                            }
                        });
                }
                // Both retained exact states, their elements, the symbolic array and length.
                value_bytes
                    .checked_mul(2)
                    .and_then(|state| state.checked_add(input_bytes))
                    .and_then(|element| maximum.checked_mul(element))
                    .and_then(|elements| elements.checked_add(2 * value_bytes + 8))
            }
            SymbolicBounds::Boolean => Some(2 * value_bytes + 1),
            SymbolicBounds::Integer { .. } => Some(2 * value_bytes + 8),
        }
        .ok_or_else(|| failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness))?;
        bytes = bytes
            .checked_add(storage)
            .ok_or_else(|| failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness))?;
    }
    for parameter in &operation.spec.identity.parameters {
        let storage = match parameter.domain {
            CollectionElementIdentity::Boolean => 1,
            CollectionElementIdentity::Integer { .. } => 8,
        };
        bytes = bytes
            .checked_add(storage)
            .ok_or_else(|| failure(CollectionUnsupportedReason::DomainNotRepresentableInHarness))?;
    }
    if bytes > request.ceilings.memory_bytes.get() {
        return Err(failure(
            CollectionUnsupportedReason::SymbolicDomainExceedsMemoryCeiling {
                minimum_required_bytes: bytes,
                ceiling_bytes: request.ceilings.memory_bytes.get(),
            },
        ));
    }
    if let Some(reason) = capacity_failure {
        return Err(failure(reason));
    }
    Ok(())
}
