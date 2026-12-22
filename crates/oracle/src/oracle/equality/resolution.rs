//! Bounded, iterative reconstruction of equality operand types.

use super::{
    aggregate_members, bound_members, is_option_node, literal_count, lookup, read_record_field,
    read_reference, resolve_scalar, CardinalityBound, CheckedNodeId, CheckedNodeTag,
    CheckedSemanticNodeV2, CollectionKind, CollectionType, CompositeDeclaration,
    CompositeEqualityRefusal, CompositeShape, FieldDeclaration, Graph, GraphBody, ItemCheckError,
    NodeKey, OracleGenerationError, Presence, TypeClosure, ValueType, COLLECTION_BOUNDS_MEMBERS,
};
use crate::core::ir::checked_term::KeySpelled;
use filament_contract_model::CheckedTerm;
use fsl_replay_spine::admitted::{AdmittedContext, AdmittedUnionMember};
use std::collections::{BTreeMap, BTreeSet};

enum Frame<'ctx> {
    Enter {
        id: CheckedNodeId,
        external_bound: Option<CheckedNodeId>,
        direct_root: bool,
    },
    FinishBound(CheckedNodeId),
    FinishOption(CheckedNodeId),
    FinishCollection {
        id: CheckedNodeId,
        kind: CollectionKind,
        cardinality: CardinalityBound,
    },
    FinishRecord {
        id: CheckedNodeId,
        key: NodeKey,
        fields: Vec<(String, bool)>,
    },
    FinishUnion {
        id: CheckedNodeId,
        key: NodeKey,
        members: Vec<&'ctx AdmittedUnionMember>,
    },
    FinishTuple {
        id: CheckedNodeId,
        key: NodeKey,
        positions: usize,
    },
}

impl TypeClosure<'_> {
    fn visit_type_node(&mut self) -> Result<(), CompositeEqualityRefusal> {
        self.searched_type_nodes = self.searched_type_nodes.saturating_add(1);
        if self.searched_type_nodes > self.max_type_nodes {
            return Err(CompositeEqualityRefusal::TypeSearchLimitExceeded {
                limit: self.max_type_nodes,
                consumed: self.searched_type_nodes,
            });
        }
        Ok(())
    }
}

fn entered(
    active: &mut BTreeSet<CheckedNodeId>,
    id: &CheckedNodeId,
) -> Result<(), CompositeEqualityRefusal> {
    if !active.insert(id.clone()) {
        return Err(CompositeEqualityRefusal::TypeResolutionCycle {
            repeated_type_node_id: id.clone(),
        });
    }
    Ok(())
}

fn collection_parts<Body: GraphBody>(
    graph: &Graph<'_, Body>,
    bounds_by_type: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2<Body>>>,
    closure: &mut TypeClosure<'_>,
    id: &CheckedNodeId,
    node: &CheckedSemanticNodeV2<Body>,
    external_bound: Option<&CheckedSemanticNodeV2<Body>>,
) -> Result<(CheckedNodeId, CollectionKind, CardinalityBound), CompositeEqualityRefusal> {
    let malformed = || CompositeEqualityRefusal::MalformedComposite {
        composite: id.clone(),
    };
    let members = aggregate_members(graph.term(&node.node_id)).ok_or_else(malformed)?;
    let (element_term, bound) = match (members, external_bound) {
        ([element], Some(bound)) if &*node.semantic_form == "sequence" => (element, bound),
        ([element], None) if &*node.semantic_form == "sequence" => {
            let mut matching = bounds_by_type
                .get(id)
                .into_iter()
                .flat_map(|bounds| bounds.iter().copied())
                .filter(|bound| &*bound.semantic_form == "collection_bounds");
            let Some(bound) = matching.next() else {
                return Err(CompositeEqualityRefusal::MissingBound {
                    bounded_type: id.clone(),
                    expected_form: "collection_bounds",
                });
            };
            if matching.next().is_some() {
                return Err(CompositeEqualityRefusal::AmbiguousBound {
                    bounded_type: id.clone(),
                    expected_form: "collection_bounds",
                });
            }
            closure.visit_type_node()?;
            (element, bound)
        }
        ([element, bound], None) if &*node.semantic_form != "sequence" => {
            closure.visit_type_node()?;
            let target = read_reference(bound).ok_or_else(malformed)?;
            (element, lookup(graph, &target)?)
        }
        _ => return Err(malformed()),
    };
    let element = read_reference(element_term).ok_or_else(malformed)?;
    if CheckedNodeTag::from_wire(&bound.node_tag) != Some(CheckedNodeTag::BoundedDomain)
        || &*bound.semantic_form != "collection_bounds"
    {
        return Err(CompositeEqualityRefusal::UnreadableBound {
            bound: bound.node_id.clone(),
        });
    }
    let unreadable = || CompositeEqualityRefusal::UnreadableBound {
        bound: bound.node_id.clone(),
    };
    let terms = aggregate_members(graph.term(&bound.node_id)).ok_or_else(unreadable)?;
    let [minimum, maximum] =
        bound_members(terms, COLLECTION_BOUNDS_MEMBERS).ok_or_else(unreadable)?;
    let minimum = literal_count(minimum).ok_or_else(unreadable)?;
    let maximum = literal_count(maximum).ok_or_else(unreadable)?;
    let cardinality = CardinalityBound::new(minimum, maximum).map_err(|_| unreadable())?;
    let kind = match &*node.semantic_form {
        "sequence" => CollectionKind::Sequence,
        "set" => CollectionKind::Set,
        "bag" => CollectionKind::Bag,
        "ordered_set" => CollectionKind::OrderedSet,
        _ => return Err(malformed()),
    };
    Ok((element, kind, cardinality))
}

/// Resolve a root within the item's shared closure and discrete type-node search bound.
pub(super) fn resolve_type<'ctx, Body: GraphBody>(
    admitted: Option<&'ctx AdmittedContext>,
    graph: &Graph<'_, Body>,
    bounds_by_type: &BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2<Body>>>,
    closure: &mut TypeClosure<'ctx>,
    type_id: &CheckedNodeId,
    owner_bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ValueType, ItemCheckError> {
    let exceeded = |_: filament_exact::Stop| OracleGenerationError::ReaderBoundsExceeded;
    let mut frames = vec![Frame::Enter {
        id: type_id.clone(),
        external_bound: None,
        direct_root: true,
    }];
    let mut values = Vec::new();
    let mut active = BTreeSet::new();
    while let Some(frame) = frames.pop() {
        match frame {
            Frame::Enter {
                id,
                external_bound,
                direct_root,
            } => {
                closure.visit_type_node()?;
                let node = lookup(graph, &id)?;
                match CheckedNodeTag::from_wire(&node.node_tag) {
                    Some(CheckedNodeTag::ScalarType) => {
                        // Direct Integer IDs denote the unbounded source/target, never a sibling's interval.
                        // Recursive member-associated resolution keeps its existing AC16 behavior.
                        let bounds = if direct_root && node.semantic_form.as_ref() == "integer" {
                            &[][..]
                        } else {
                            bounds_by_type.get(&id).map_or(&[][..], Vec::as_slice)
                        };
                        values.push(resolve_scalar(
                            admitted,
                            graph,
                            closure,
                            bounds,
                            &id,
                            node,
                            owner_bounds,
                            storage,
                        )?);
                    }
                    Some(CheckedNodeTag::BoundedDomain) => {
                        let base = lookup(graph, &node.semantic_type)?;
                        let unsupported = || CompositeEqualityRefusal::Unsupported {
                            unsupported_node_id: id.clone(),
                            node_tag: "bounded_domain",
                        };
                        if &*node.semantic_form == "collection_bounds" {
                            if CheckedNodeTag::from_wire(&base.node_tag)
                                != Some(CheckedNodeTag::CompositeType)
                                || &*base.semantic_form != "sequence"
                            {
                                return Err(unsupported().into());
                            }
                            entered(&mut active, &id)?;
                            frames.push(Frame::FinishBound(id.clone()));
                            frames.push(Frame::Enter {
                                id: base.node_id.clone(),
                                external_bound: Some(id),
                                direct_root: false,
                            });
                        } else {
                            closure.visit_type_node()?;
                            if CheckedNodeTag::from_wire(&base.node_tag)
                                != Some(CheckedNodeTag::ScalarType)
                            {
                                return Err(unsupported().into());
                            }
                            let expected_form = match &*base.semantic_form {
                                "integer" => "integer_range",
                                "rational" => "rational_range",
                                "decimal" => "decimal_range",
                                "text" => "text_bounds",
                                "float32" | "float64" => "float_rounding",
                                _ => return Err(unsupported().into()),
                            };
                            if &*node.semantic_form != expected_form {
                                return Err(CompositeEqualityRefusal::MissingBound {
                                    bounded_type: id,
                                    expected_form,
                                }
                                .into());
                            }
                            values.push(resolve_scalar(
                                admitted,
                                graph,
                                closure,
                                core::slice::from_ref(&node),
                                &id,
                                base,
                                owner_bounds,
                                storage,
                            )?);
                        }
                    }
                    Some(CheckedNodeTag::CompositeType) => match &*node.semantic_form {
                        "record" | "tuple" => {
                            let context = super::admitted::require_context(admitted, &id)?;
                            let key = super::admitted::resolve_composite(context, closure, node)?;
                            if closure.composites.contains_key(&key)
                                || closure.in_progress.contains(&key)
                            {
                                values.push(ValueType::Composite(key));
                                continue;
                            }
                            let members =
                                aggregate_members(graph.term(&node.node_id)).ok_or_else(|| {
                                    CompositeEqualityRefusal::MalformedComposite {
                                        composite: id.clone(),
                                    }
                                })?;
                            let malformed = || CompositeEqualityRefusal::MalformedComposite {
                                composite: id.clone(),
                            };
                            let mut children = Vec::with_capacity(members.len());
                            if &*node.semantic_form == "record" {
                                let mut fields = Vec::with_capacity(members.len());
                                for member in members {
                                    let (name, target, wrapped) =
                                        read_record_field(member).ok_or_else(malformed)?;
                                    if wrapped && !is_option_node(lookup(graph, &target)?) {
                                        return Err(malformed().into());
                                    }
                                    fields.push((name, wrapped));
                                    children.push(target);
                                }
                                closure.in_progress.insert(key.clone());
                                frames.push(Frame::FinishRecord { id, key, fields });
                            } else {
                                for member in members {
                                    children.push(read_reference(member).ok_or_else(malformed)?);
                                }
                                closure.in_progress.insert(key.clone());
                                frames.push(Frame::FinishTuple {
                                    id,
                                    key,
                                    positions: children.len(),
                                });
                            }
                            for child in children.into_iter().rev() {
                                frames.push(Frame::Enter {
                                    id: child,
                                    external_bound: None,
                                    direct_root: false,
                                });
                            }
                        }
                        "union" => {
                            let context = super::admitted::require_context(admitted, &id)?;
                            let key = super::admitted::resolve_composite(context, closure, node)?;
                            if closure.composites.contains_key(&key)
                                || closure.in_progress.contains(&key)
                            {
                                values.push(ValueType::Composite(key));
                                continue;
                            }
                            let mismatch = || CompositeEqualityRefusal::CompositeContextMismatch {
                                declaration: id.clone(),
                            };
                            let binding =
                                closure.composite_bindings.get(&key).ok_or_else(mismatch)?;
                            let members = binding
                                .declaration
                                .union_members()
                                .ok_or_else(mismatch)?
                                .iter()
                                .collect::<Vec<_>>();
                            let wire_members = aggregate_members(graph.term(&node.node_id))
                                .ok_or_else(mismatch)?;
                            if wire_members.len() != members.len() {
                                return Err(mismatch().into());
                            }
                            let mut children = Vec::new();
                            for (wire, member) in wire_members.iter().zip(&members) {
                                let CheckedTerm::Binding { name, value, .. } = wire else {
                                    return Err(mismatch().into());
                                };
                                if name.as_ref() != member.identifier() {
                                    return Err(mismatch().into());
                                }
                                let payload =
                                    aggregate_members(value.as_ref()).ok_or_else(mismatch)?;
                                if payload.len() != member.payload().len() {
                                    return Err(mismatch().into());
                                }
                                for position in payload {
                                    children.push(read_reference(position).ok_or_else(mismatch)?);
                                }
                            }
                            closure.in_progress.insert(key.clone());
                            frames.push(Frame::FinishUnion { id, key, members });
                            for child in children.into_iter().rev() {
                                frames.push(Frame::Enter {
                                    id: child,
                                    external_bound: None,
                                    direct_root: false,
                                });
                            }
                        }
                        "option" => {
                            entered(&mut active, &id)?;
                            let members =
                                aggregate_members(graph.term(&node.node_id)).ok_or_else(|| {
                                    CompositeEqualityRefusal::MalformedComposite {
                                        composite: id.clone(),
                                    }
                                })?;
                            let [payload] = members else {
                                return Err(CompositeEqualityRefusal::MalformedComposite {
                                    composite: id,
                                }
                                .into());
                            };
                            let target = read_reference(payload).ok_or_else(|| {
                                CompositeEqualityRefusal::MalformedComposite {
                                    composite: id.clone(),
                                }
                            })?;
                            frames.push(Frame::FinishOption(id));
                            frames.push(Frame::Enter {
                                id: target,
                                external_bound: None,
                                direct_root: false,
                            });
                        }
                        "sequence" | "set" | "bag" | "ordered_set" => {
                            entered(&mut active, &id)?;
                            let bound = external_bound
                                .as_ref()
                                .map(|target| lookup(graph, target))
                                .transpose()?;
                            let (element, kind, cardinality) =
                                collection_parts(graph, bounds_by_type, closure, &id, node, bound)?;
                            frames.push(Frame::FinishCollection {
                                id,
                                kind,
                                cardinality,
                            });
                            frames.push(Frame::Enter {
                                id: element,
                                external_bound: None,
                                direct_root: false,
                            });
                        }
                        _ => {
                            return Err(CompositeEqualityRefusal::Unsupported {
                                unsupported_node_id: id,
                                node_tag: "composite_type",
                            }
                            .into());
                        }
                    },
                    _ => {
                        return Err(CompositeEqualityRefusal::Unsupported {
                            unsupported_node_id: id,
                            node_tag: "unknown",
                        }
                        .into());
                    }
                }
            }
            Frame::FinishBound(id) => {
                active.remove(&id);
            }
            Frame::FinishOption(id) => {
                let payload =
                    values
                        .pop()
                        .ok_or_else(|| CompositeEqualityRefusal::MalformedComposite {
                            composite: id.clone(),
                        })?;
                values.push(
                    ValueType::option(payload, owner_bounds, storage).map_err(exceeded)?,
                );
                active.remove(&id);
            }
            Frame::FinishCollection {
                id,
                kind,
                cardinality,
            } => {
                let element =
                    values
                        .pop()
                        .ok_or_else(|| CompositeEqualityRefusal::MalformedComposite {
                            composite: id.clone(),
                        })?;
                values.push(
                    ValueType::collection(
                        CollectionType::new(kind, element, Some(cardinality)),
                        owner_bounds,
                        storage,
                    )
                    .map_err(exceeded)?,
                );
                active.remove(&id);
            }
            Frame::FinishRecord { id, key, fields } => {
                let mut built = Vec::with_capacity(fields.len());
                for (name, wrapped) in fields.into_iter().rev() {
                    let value = values.pop().ok_or_else(|| {
                        CompositeEqualityRefusal::MalformedComposite {
                            composite: id.clone(),
                        }
                    })?;
                    let (value, presence) = if wrapped {
                        let ValueType::Option(payload) = &value else {
                            return Err(CompositeEqualityRefusal::MalformedComposite {
                                composite: id,
                            }
                            .into());
                        };
                        // Copy the child's type under the reader bounds without mutating the shared link.
                        (
                            payload
                                .payload()
                                .checked_copy(owner_bounds, storage)
                                .map_err(exceeded)?,
                            Presence::Optional,
                        )
                    } else {
                        (value, Presence::Required)
                    };
                    built.push(FieldDeclaration::new(name, value, presence));
                }
                built.reverse();
                closure.in_progress.remove(&key);
                closure.composites.insert(
                    key.clone(),
                    CompositeDeclaration::new(
                        key.clone(),
                        KeySpelled(&key).to_string(),
                        CompositeShape::Record(built),
                    ),
                );
                closure.node_ids.push(id);
                values.push(ValueType::Composite(key));
            }
            Frame::FinishUnion { id, key, members } => {
                let mismatch = || CompositeEqualityRefusal::CompositeContextMismatch {
                    declaration: id.clone(),
                };
                let positions = members
                    .iter()
                    .map(|member| member.payload().len())
                    .sum::<usize>();
                let start = values.len().checked_sub(positions).ok_or_else(mismatch)?;
                let mut payloads = values.split_off(start).into_iter();
                let mut built = Vec::with_capacity(members.len());
                for member in members {
                    let payload = payloads
                        .by_ref()
                        .take(member.payload().len())
                        .collect::<Vec<_>>();
                    if payload != member.payload() {
                        return Err(mismatch().into());
                    }
                    built.push(
                        filament_semantic_value::declaration::UnionMemberDeclaration::resolved(
                            filament_exact::Identifier::construct(
                                member.identifier().to_owned(),
                                owner_bounds,
                                storage,
                            )
                            .map_err(|_| mismatch())?,
                            payload,
                        ),
                    );
                }
                closure.in_progress.remove(&key);
                closure.composites.insert(
                    key.clone(),
                    CompositeDeclaration::new(
                        key.clone(),
                        KeySpelled(&key).to_string(),
                        CompositeShape::Union(built),
                    ),
                );
                closure.node_ids.push(id);
                values.push(ValueType::Composite(key));
            }
            Frame::FinishTuple { id, key, positions } => {
                let mut built = Vec::with_capacity(positions);
                for _ in 0..positions {
                    built.push(values.pop().ok_or_else(|| {
                        CompositeEqualityRefusal::MalformedComposite {
                            composite: id.clone(),
                        }
                    })?);
                }
                built.reverse();
                closure.in_progress.remove(&key);
                closure.composites.insert(
                    key.clone(),
                    CompositeDeclaration::new(
                        key.clone(),
                        KeySpelled(&key).to_string(),
                        CompositeShape::Tuple(built),
                    ),
                );
                closure.node_ids.push(id);
                values.push(ValueType::Composite(key));
            }
        }
    }
    values
        .pop()
        .ok_or_else(|| CompositeEqualityRefusal::UnknownTypeNode {
            type_node_id: type_id.clone(),
        })
        .map_err(Into::into)
}
