//! Bound operation preservation of one checked context invariant.

use filament_contract_model::{
    CheckedModelOperation, CheckedModelPopulationCatalogError,
    CheckedModelPopulationCatalogLimitKind, CheckedModelPopulationCatalogLimits, CheckedNodeId,
    CheckedOccurrence, CheckedOccurrenceRole, CheckedTraversalFootprint,
};
use ix_trace_rs::implements;

use super::{
    append_arithmetic_probes, binding, expression, harness_path, machine_scalar, native_term,
    read_clause, render as rust, ClauseGraphView, ClauseInputSide, ClauseLeaf, Cover, HarnessSpec,
    Init, KaniObligationRequest, KaniPrimitiveType, KaniSolver, KaniV2ClauseObligationHarness,
    LoweredV2Clause, MachineScalar, NativeBinding, NativeTerm, ProofKind, ResultParameter,
    ResultPostcondition, ScalarObligationArgument, Statement, UnsupportedObligation,
    V2ClauseObligationIdentity, V2_INVARIANT_ASSERTION_MESSAGE,
};
use crate::kani::{
    census::{dependency_readiness, ProofExecutionState},
    generate::{
        checked_rule::CheckedInvariantOperationLink, context::GenerationContext,
        outcome::KaniObligationError,
    },
    identity::{
        InvariantPreservationInput, InvariantPreservationLink, InvariantPreservationObject,
        InvariantPreservationOperation, KaniAssumption, ObligationKind,
        ScalarIntegerRepresentation,
    },
};

pub(in crate::kani::generate) struct PreservationClauses<'a> {
    pub(in crate::kani::generate) invariants: Vec<&'a CheckedNodeId>,
    pub(in crate::kani::generate) preconditions: Vec<&'a CheckedNodeId>,
    pub(in crate::kani::generate) constraint: Option<(&'a CheckedNodeId, &'a CheckedOccurrence)>,
}

pub(super) struct Preservation {
    operation: InvariantPreservationOperation,
    body: Vec<Statement>,
    stop_loci: Vec<CheckedNodeId>,
    cover: Cover,
    arguments: Vec<ScalarObligationArgument>,
    fields: Vec<super::V2ClauseStateField>,
    requires: Vec<CheckedNodeId>,
    constraint: Option<crate::kani::identity::InvariantPreservationConstraint>,
    playback_inputs: Vec<InvariantPreservationInput>,
}

impl LoweredV2Clause {
    #[implements("FR-015-AC-178", "FR-015-AC-179", "FR-196-AC-8")]
    pub(in crate::kani::generate) fn preserve_operation(
        &self,
        view: &ClauseGraphView<'_>,
        operation: &CheckedModelOperation<'_>,
        entry: CheckedInvariantOperationLink<'_>,
        clauses: PreservationClauses<'_>,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<Result<Self, UnsupportedObligation>, KaniObligationError> {
        let form = "lower Kani invariant operation";
        context
            .index_entry(
                index,
                form,
                CheckedTraversalFootprint {
                    logical_units: 1,
                    owned_bytes: self.oracle.source.len() as u128,
                },
            )
            .map_err(KaniObligationError::Stopped)?;
        let generated = lower(self, view, operation, entry, clauses, context, index);
        context
            .work(index, form, 0)
            .map_err(KaniObligationError::Stopped)?;
        Ok(generated)
    }
}

fn expression_occurrence(
    view: &ClauseGraphView<'_>,
    node: &CheckedNodeId,
) -> Option<CheckedOccurrence> {
    // The view's node index was populated under the clause traversal budget; do not rescan the
    // package graph to recover this occurrence.
    let semantic = view.node(node)?;
    let mut occurrences = semantic
        .occurrences
        .iter()
        .filter(|occurrence| occurrence.role == CheckedOccurrenceRole::Expression);
    let occurrence = occurrences.next()?.clone();
    occurrences.next().is_none().then_some(occurrence)
}

fn bind_field_ranges(
    body: &mut [Statement],
    fields: &[super::V2ClauseStateField],
    operation_identity: &str,
) {
    for field in fields {
        for statement in body.iter_mut() {
            let replacement = match statement {
                Statement::Input {
                    name,
                    ty,
                    domain,
                    then,
                } if name == &field.identifier => Some(Statement::BoundInput {
                    name: name.clone(),
                    ty: *ty,
                    domain: *domain,
                    then: then.clone(),
                    assumption: KaniAssumption::EffectiveRange {
                        operation_identity: operation_identity.to_owned(),
                        parameter_ordinal: None,
                        declaring_node_id: Some(field.declaring_node_id.clone()),
                        member_path: vec![field.field_name.clone()],
                        lower: field.minimum,
                        upper: field.maximum,
                    },
                }),
                _ => None,
            };
            if let Some(replacement) = replacement {
                *statement = replacement;
                break;
            }
        }
    }
}

fn lower(
    lowered: &LoweredV2Clause,
    view: &ClauseGraphView<'_>,
    operation: &CheckedModelOperation<'_>,
    entry: CheckedInvariantOperationLink<'_>,
    clauses: PreservationClauses<'_>,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<LoweredV2Clause, UnsupportedObligation> {
    let package = view.package();
    let refuse = |node_id: &CheckedNodeId| UnsupportedObligation::InvariantOperationPredicate {
        operation: operation.name().to_owned(),
        node_id: node_id.clone(),
    };
    let invalid_signature = || UnsupportedObligation::V2ClauseResultDomainUnsupported {
        node_id: entry.operation.clone(),
    };
    let result = operation
        .result()
        .map(|member| {
            member
                .and_then(machine_scalar)
                .ok_or_else(invalid_signature)
        })
        .transpose()?;
    let parameters = operation
        .parameters()
        .iter()
        .map(|parameter| {
            let scalar = parameter
                .member_type()
                .and_then(machine_scalar)
                .ok_or_else(invalid_signature)?;
            Ok(ResultParameter {
                node_id: None,
                name: parameter.name().to_owned(),
                scalar,
                union: None,
            })
        })
        .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
    let signature = ResultPostcondition {
        context: operation.context().clone(),
        declaring: operation.declaring_node_id().clone(),
        operation: operation.name().to_owned(),
        operation_identity: operation.identity().to_owned(),
        result,
        abi_result: None,
        result_node_id: None,
        parameters,
    };
    let linked = {
        let mut budget = context.traversal();
        super::link::LinkedClause::bind(package, &signature, (&[], None), &mut budget, |facts| {
            entry.link.resolve_for_operation(
                package,
                entry.operation,
                operation,
                operation.context(),
                facts,
            )
        })?
    };
    let mut body = Vec::new();
    let mut stop_loci = Vec::new();
    let mut arguments = Vec::new();
    let fields = linked.draw_fields(&mut body, &[]);
    let operation_identity = operation.identity().to_owned();
    let parameter_ordinals = operation
        .parameters()
        .iter()
        .enumerate()
        .map(|(ordinal, parameter)| {
            u32::try_from(ordinal)
                .map(|ordinal| (parameter.name().to_owned(), ordinal))
                .map_err(|_| refuse(entry.operation))
        })
        .collect::<Result<std::collections::BTreeMap<_, _>, _>>()?;
    bind_field_ranges(&mut body, &fields, &operation_identity);
    let mut playback_inputs = linked.preservation_input_fields();
    // A pointwise constraint must hold for the receiver and for any other object of its type.
    // Draw one arbitrary peer only when the admitted population census proves one may exist.
    let other_object = clauses
        .constraint
        .map(|(constraint, occurrence)| {
            another_object_may_exist(
                package,
                constraint,
                occurrence,
                operation.name(),
                context,
                index,
            )
        })
        .transpose()?
        .unwrap_or(false);
    let other_fields = if other_object {
        let other_fields =
            linked.draw_fields_with_prefix(&mut body, &[], "preservation_other_field");
        bind_field_ranges(&mut body, &other_fields, &operation_identity);
        playback_inputs
            .extend(linked.preservation_input_fields_for(InvariantPreservationObject::Other));
        Some(other_fields)
    } else {
        None
    };
    for (position, parameter) in signature.parameters.iter().enumerate() {
        let (minimum, maximum) = match parameter.scalar {
            MachineScalar::Integer { minimum, maximum } => (minimum, maximum),
            MachineScalar::Boolean => (0, 1),
            MachineScalar::Aggregate { .. } => continue,
            MachineScalar::Option { .. } | MachineScalar::Union { .. } => {
                return Err(refuse(entry.operation));
            }
        };
        let identifier = format!("preservation_argument_{position}");
        body.push(Statement::BoundInput {
            name: identifier.clone(),
            ty: KaniPrimitiveType::I64,
            domain: (minimum.into(), maximum.into()),
            then: Vec::new(),
            assumption: KaniAssumption::EffectiveRange {
                operation_identity: super::super::outcome::node_label(entry.operation).to_string(),
                parameter_ordinal: Some(
                    u32::try_from(position).map_err(|_| refuse(entry.operation))?,
                ),
                declaring_node_id: None,
                member_path: Vec::new(),
                lower: minimum,
                upper: maximum,
            },
        });
        arguments.push(ScalarObligationArgument {
            identifier,
            minimum,
            maximum,
        });
        playback_inputs.push(InvariantPreservationInput {
            name: parameter.name.clone(),
            field: None,
            receiver: false,
            object: None,
            primitive: KaniPrimitiveType::I64,
            boolean: matches!(parameter.scalar, MachineScalar::Boolean),
            bounds: (minimum, maximum),
        });
    }
    let argument = |name: &str| {
        let (position, parameter) = signature
            .parameters
            .iter()
            .enumerate()
            .find(|(_, parameter)| parameter.name == name)?;
        let identifier = format!("preservation_argument_{position}");
        match parameter.scalar {
            MachineScalar::Integer { .. } => Some(identifier),
            MachineScalar::Boolean => Some(format!("({identifier} != 0)")),
            MachineScalar::Aggregate { .. }
            | MachineScalar::Option { .. }
            | MachineScalar::Union { .. } => None,
        }
    };
    let predicate = |node: &CheckedNodeId, allow_parameters: bool, object: &str| {
        let condition = read_clause(node, view).ok_or_else(|| refuse(node))?;
        let mut slots = Vec::new();
        for input in &condition.inputs {
            // A selected state constraint is pointwise over each object. A field read that is
            // not one of this operation context's own fields would depend on another object or
            // on population structure, so the one-other-object argument does not apply.
            if input.leaf != ClauseLeaf::Whole {
                return Err(refuse(node));
            }
            let value = match input.side {
                ClauseInputSide::Current => input.declaring_node_id.as_ref().and_then(|owner| {
                    linked.field_access(object, owner, &input.name, input.boolean)
                }),
                ClauseInputSide::Parameter if allow_parameters => argument(&input.name),
                _ => None,
            }
            .ok_or_else(|| refuse(node))?;
            slots.push(value);
        }
        let bindings = condition
            .inputs
            .iter()
            .zip(&slots)
            .map(|(input, symbolic)| NativeBinding {
                side: input.side,
                name: &input.name,
                leaf: input.leaf.clone(),
                symbolic,
            })
            .collect::<Vec<_>>();
        let mut arithmetic = Vec::new();
        let expectation = native_term(&condition.term, &bindings, &[], &mut arithmetic, &mut None)
            .and_then(NativeTerm::boolean)
            .ok_or_else(|| refuse(node))?;
        // Completion is part of the predicate. It short-circuits before reading an undefined
        // intermediate in either the premises or the assertions.
        let mut stop_checks = Vec::new();
        let completed = append_arithmetic_probes(&mut stop_checks, &arithmetic)?;
        let loci =
            vec![node.clone(); super::super::spec::premise_stop_assertion_count(&stop_checks)];
        Ok::<_, UnsupportedObligation>((completed, expectation, stop_checks, loci))
    };
    if let Some((constraint, _)) = clauses.constraint {
        // Admit only self-local constraints before lowering the predicate into the harness. In
        // particular, allInstances, lookup, navigation, and population quantification are
        // unsupported here rather than approximated by the receiver and one arbitrary other.
        let _ = predicate(constraint, false, "linked_state")?;
    }
    linked.init_receiver(&mut body, &fields)?;
    if let Some(other_fields) = &other_fields {
        linked.init_object(&mut body, other_fields, "preservation_other_state")?;
    }
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    if other_fields.is_some() {
        linked.assume_receiver_type_invariants_for(
            &mut body,
            "preservation_other_state",
            &mut context.traversal(),
        )?;
    }
    playback_inputs.extend(linked.preservation_aggregate_inputs());
    let missing_selected =
        (!clauses.invariants.contains(&&lowered.node_id)).then_some(&lowered.node_id);
    for node in clauses.invariants.iter().copied().chain(missing_selected) {
        let occurrence = expression_occurrence(view, node).ok_or_else(|| refuse(node))?;
        let (completed, expectation, stop_checks, loci) = predicate(node, false, "linked_state")?;
        stop_loci.extend(loci);
        body.extend(stop_checks);
        body.push(Statement::BoundAssume {
            condition: expression(format!("({completed}) && ({expectation})"))?,
            assumption: KaniAssumption::ContextInvariant {
                operation_identity: operation_identity.clone(),
                node_id: node.clone(),
                occurrence: occurrence.clone(),
                object: InvariantPreservationObject::Receiver,
            },
        });
        if other_fields.is_some() {
            let (completed, expectation, stop_checks, loci) =
                predicate(node, false, "preservation_other_state")?;
            stop_loci.extend(loci);
            body.extend(stop_checks);
            body.push(Statement::BoundAssume {
                condition: expression(format!("({completed}) && ({expectation})"))?,
                assumption: KaniAssumption::ContextInvariant {
                    operation_identity: operation_identity.clone(),
                    node_id: node.clone(),
                    occurrence,
                    object: InvariantPreservationObject::Other,
                },
            });
        }
    }
    for node in &clauses.preconditions {
        let occurrence = expression_occurrence(view, node).ok_or_else(|| refuse(node))?;
        let (completed, expectation, stop_checks, loci) = predicate(node, true, "linked_state")?;
        stop_loci.extend(loci);
        body.extend(stop_checks);
        body.push(Statement::BoundAssume {
            condition: expression(format!("({completed}) && ({expectation})"))?,
            assumption: KaniAssumption::AuthoredPrecondition {
                operation_identity: operation_identity.clone(),
                occurrence,
            },
        });
    }
    if let Some((node, occurrence)) = clauses.constraint {
        let (completed, expectation, stop_checks, loci) = predicate(node, false, "linked_state")?;
        stop_loci.extend(loci);
        body.extend(stop_checks);
        let undefined_assertion = format!(
            "selected state constraint {} is undefined before operation {}",
            super::message_safe_node_label(node),
            super::escape_message_label(operation.name())
        );
        let completion_guard = expression(completed)?;
        body.push(Statement::Assert {
            condition: completion_guard.clone(),
            message: undefined_assertion.clone(),
        });
        let other_predicate = other_fields
            .as_ref()
            .map(|_| predicate(node, false, "preservation_other_state"))
            .transpose()?;
        if let Some((_, _, stop_checks, loci)) = other_predicate.as_ref() {
            stop_loci.extend(loci.iter().cloned());
            body.extend(stop_checks.clone());
        }
        let other_completion_guard = other_predicate
            .as_ref()
            .map(|(completed, _, _, _)| expression(completed.clone()))
            .transpose()?;
        if let Some(guard) = &other_completion_guard {
            body.push(Statement::Assert {
                condition: guard.clone(),
                message: undefined_assertion.clone(),
            });
        }
        body.push(Statement::BoundAssume {
            condition: completion_guard,
            assumption: KaniAssumption::StateConstraint {
                selector: occurrence.clone(),
            },
        });
        if let Some(guard) = other_completion_guard {
            body.push(Statement::BoundAssume {
                condition: guard,
                assumption: KaniAssumption::StateConstraint {
                    selector: occurrence.clone(),
                },
            });
        }
        body.push(Statement::BoundAssume {
            condition: expression(expectation)?,
            assumption: KaniAssumption::StateConstraint {
                selector: occurrence.clone(),
            },
        });
        if let Some((_, other_expectation, _, _)) = other_predicate {
            body.push(Statement::BoundAssume {
                condition: expression(other_expectation)?,
                assumption: KaniAssumption::StateConstraint {
                    selector: occurrence.clone(),
                },
            });
        }
    }
    // Kani deduplicates playback by its concrete draws. Give the reached cover and the
    // falsifying assertion different draws, including when they choose the same model state.
    // This independent Boolean leaves every admitted state in the assertion's domain.
    body.push(Statement::Input {
        name: "check_preservation".to_owned(),
        ty: KaniPrimitiveType::Boolean,
        domain: (0, 1),
        then: Vec::new(),
    });
    body.push(Statement::CoverHere);
    body.push(binding(
        "subject_result",
        Init::Expression(expression(linked.call(argument)?)?),
        false,
    ));
    let operation_label = super::escape_message_label(operation.name());
    let assertion = format!("{V2_INVARIANT_ASSERTION_MESSAGE} for operation {operation_label}");
    let (completed, expectation, stop_checks, loci) =
        predicate(&lowered.node_id, false, "linked_state")?;
    stop_loci.extend(loci);
    body.extend(stop_checks);
    body.push(Statement::Assert {
        condition: expression(format!(
            "!check_preservation || (({completed}) && ({expectation}))"
        ))?,
        message: assertion.clone(),
    });
    linked.post_fields(&mut body, &[])?;
    linked.assert_type_invariants(&mut body)?;
    if let Some(MachineScalar::Integer { minimum, maximum }) = signature.result {
        let value = if linked.fallible {
            "*subject_result"
        } else {
            "subject_result"
        };
        body.push(Statement::Assert {
            condition: expression(linked.result_predicate(&format!(
                "i128::from({value}) >= {minimum}_i128 && i128::from({value}) <= {maximum}_i128"
            )))?,
            message: "the operation result lies within its declared domain".to_owned(),
        });
    }

    Ok(LoweredV2Clause {
        dependencies: lowered.dependencies.clone(),
        module_identity: lowered.module_identity.clone(),
        package: lowered.package.clone(),
        node_id: lowered.node_id.clone(),
        undefined_locus: None,
        operation_identity,
        parameter_ordinals,
        kind: ObligationKind::Invariant,
        oracle: lowered.oracle.clone(),
        native_integer: true,
        native_expectation: None,
        argument_groups: Vec::new(),
        result_union: None,
        function_helpers: String::new(),
        arithmetic: Vec::new(),
        symbolic_name: None,
        result_postcondition: None,
        context_invariants: Vec::new(),
        state_postcondition: None,
        obligation: lowered.obligation.clone(),
        linked: Some(linked),
        preservation: Some(Preservation {
            operation: InvariantPreservationOperation {
                name: operation.name().to_owned(),
                frame: entry.operation.clone(),
                anchor: fsl_foundation::node_wire::WireNodeId(
                    entry
                        .link
                        .operation_anchor()
                        .ok_or_else(|| refuse(entry.operation))?,
                ),
                assertion,
            },
            body,
            stop_loci,
            cover: Cover {
                condition: expression("!check_preservation")?,
                message: format!("admitted pre-state is reachable for operation {operation_label}"),
            },
            arguments,
            fields,
            requires: clauses.preconditions.into_iter().cloned().collect(),
            constraint: clauses.constraint.map(|(node, occurrence)| {
                crate::kani::identity::InvariantPreservationConstraint {
                    node: node.clone(),
                    occurrence: occurrence.clone(),
                    undefined_assertion: format!(
                        "selected state constraint {} is undefined before operation {}",
                        super::message_safe_node_label(node),
                        super::escape_message_label(operation.name())
                    ),
                }
            }),
            playback_inputs,
        }),
        module_symbol: lowered.module_symbol.clone(),
        harness_symbol: format!("preserve_{}", operation.name()),
        link_refusal: None,
    })
}

/// Decide whether a pointwise state constraint needs one symbolic peer. When the census sum is
/// below two, the selected-model catalog must be complete with respect to the census; otherwise
/// a missing population bound could change the answer and generation refuses by identity.
#[implements("FR-196-AC-8")]
fn another_object_may_exist(
    package: &filament_contract_model::CheckedPackageV2,
    constraint: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    operation: &str,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<bool, UnsupportedObligation> {
    let refuse = |population: String| UnsupportedObligation::InvariantConstraintPopulation {
        operation: operation.to_owned(),
        node_id: constraint.clone(),
        population,
    };
    let data = package
        .checked_term_data()
        .ok_or_else(|| refuse("constraint population census".to_owned()))?;
    let mut rows = data.clause_population_domains.iter();
    let mut selected = None;
    for row in &mut rows {
        context
            .work(index, "census state-constraint populations", 1)
            .map_err(|_| refuse("constraint population census".to_owned()))?;
        if &row.clause == constraint && &row.occurrence == occurrence {
            if selected.is_some() {
                return Err(refuse("duplicate constraint population census".to_owned()));
            }
            selected = Some(row);
        }
    }
    let Some(census) = selected else {
        return Err(refuse("constraint population census".to_owned()));
    };

    let mut total = 0u8;
    for domain in &census.domains {
        context
            .work(index, "sum state-constraint populations", 1)
            .map_err(|_| refuse(domain.population.to_string()))?;
        match domain.maximum.as_deref() {
            None => return Ok(true),
            Some(value) => {
                let Some(maximum) = canonical_population_maximum(value) else {
                    return Err(refuse(domain.population.to_string()));
                };
                total = total.saturating_add(maximum.min(2));
                if total >= 2 {
                    return Ok(true);
                }
            }
        }
    }

    // The census cannot decide below two unless every catalog population is represented. The
    // existing catalog reader returns no partial value, so fund each bounded attempt in the
    // caller's shared ledger before invoking it, doubling the exact limits until it completes.
    let mut work_limit = 1_u64;
    let mut entry_limit = 1_u64;
    let catalog = loop {
        let retained_bytes = catalog_storage_bound(work_limit, entry_limit);
        context
            .work(
                index,
                "read selected-model population catalog",
                u128::from(work_limit),
            )
            .map_err(|_| refuse("selected model population catalog".to_owned()))?;
        context
            .index_entry(
                index,
                "read selected-model population catalog",
                CheckedTraversalFootprint {
                    logical_units: retained_bytes,
                    owned_bytes: retained_bytes,
                },
            )
            .map_err(|_| refuse("selected model population catalog".to_owned()))?;
        match package.selected_model_population_catalog(CheckedModelPopulationCatalogLimits {
            work: work_limit,
            entries: entry_limit,
        }) {
            Ok(catalog) => break catalog,
            Err(CheckedModelPopulationCatalogError::Limit { kind, locus, .. }) => {
                let next_work = (work_limit.saturating_mul(2)).min(16_384);
                let next_entries = (entry_limit.saturating_mul(2)).min(8_192);
                let can_grow = match kind {
                    CheckedModelPopulationCatalogLimitKind::Work => next_work > work_limit,
                    CheckedModelPopulationCatalogLimitKind::Entries => next_entries > entry_limit,
                };
                if !can_grow {
                    return Err(refuse(
                        locus.population.unwrap_or(locus.model_identity).to_owned(),
                    ));
                }
                work_limit = next_work;
                entry_limit = next_entries;
            }
            Err(error) => {
                let population = match error {
                    CheckedModelPopulationCatalogError::MissingMembers { locus }
                    | CheckedModelPopulationCatalogError::UnresolvedMember { locus, .. } => {
                        locus.population.unwrap_or(locus.model_identity).to_owned()
                    }
                    CheckedModelPopulationCatalogError::MissingRoot { model_identity } => {
                        model_identity.to_owned()
                    }
                    CheckedModelPopulationCatalogError::Limit { .. } => {
                        unreachable!("catalog limits are handled by the retry branch")
                    }
                };
                return Err(refuse(population));
            }
        }
    };

    let mut domain_index = 0;
    for root in catalog.roots() {
        for population in root.populations() {
            let catalog_key = (root.model_identity(), population.original_identity());
            let mut covered = false;
            while let Some(domain) = census.domains.get(domain_index) {
                context
                    .work(index, "match state-constraint census population", 1)
                    .map_err(|_| refuse(population.original_identity().to_owned()))?;
                let domain_key = (domain.model.as_ref(), domain.population.as_ref());
                match domain_key.cmp(&catalog_key) {
                    std::cmp::Ordering::Less => domain_index += 1,
                    std::cmp::Ordering::Equal => {
                        domain_index += 1;
                        covered = true;
                        break;
                    }
                    std::cmp::Ordering::Greater => break,
                }
            }
            if !covered {
                return Err(refuse(population.original_identity().to_owned()));
            }
        }
    }
    Ok(false)
}

fn catalog_storage_bound(work: u64, entries: u64) -> u128 {
    let descriptor_bytes = [
        std::mem::size_of::<filament_contract_model::CheckedSelectedModelPopulations>(),
        std::mem::size_of::<filament_contract_model::CheckedModelPopulation>(),
        std::mem::size_of::<filament_contract_model::CheckedModelPopulationMember>(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    let work = u128::from(work);
    let entries = u128::from(entries);
    // Each of the catalog's descriptor vectors can start at four slots and grow by doubling.
    // Four slots per charged entry covers the capacity across every nested vector.
    let descriptors = entries.saturating_mul(4 * descriptor_bytes as u128);
    // Catalog work pays for both copied identity strings and one key per member. The key's
    // EffectiveId stores it in a fresh vector, so allow three more slots for each payable key.
    let key_bytes = std::mem::size_of::<filament_exact::OriginalDeclarationKey>() as u128;
    let keys = entries.min(work / key_bytes);
    let spare_keys = keys.saturating_mul(3 * key_bytes);
    descriptors.saturating_add(work).saturating_add(spare_keys)
}

fn canonical_population_maximum(value: &str) -> Option<u8> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let canonical = value.trim_start_matches('0');
    if canonical.is_empty() {
        return Some(0);
    }
    if canonical.len() > 1 || canonical.as_bytes()[0] >= b'2' {
        Some(2)
    } else {
        canonical.as_bytes()[0].checked_sub(b'0')
    }
}

pub(super) fn render(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
    preservation: &Preservation,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let linked = lowered.linked()?;
    let label = super::escape_message_label(&preservation.operation.name);
    let spec = HarnessSpec::new_without_oracle(
        format!(
            "V2 invariant {} after operation {label}",
            super::message_safe_node_label(&lowered.node_id)
        ),
        harness_path(&lowered.module_symbol, &lowered.harness_symbol)?,
        ProofKind::Proof,
        preservation.body.clone(),
        vec![preservation.cover.clone()],
        request.unwind,
        KaniSolver::Cadical,
    )?;
    let rust = rust::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: ScalarIntegerRepresentation::Native,
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: Some(preservation.operation.clone()),
        preservation_constraint: preservation.constraint.clone(),
        value_clause: None,
        kind: ObligationKind::Invariant,
        requires: preservation.requires.clone(),
        oracle_symbol: "native_expectation".to_owned(),
        subject_path: linked.function.clone(),
        arguments: preservation.arguments.clone(),
        argument_groups: Vec::new(),
        boolean_draws: Vec::new(),
        state_fields: preservation.fields.clone(),
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = linked.record(&lowered.module_symbol, &identity, &rust)?;
    Ok(
        KaniV2ClauseObligationHarness::generated(
            identity,
            lowered.obligation.clone(),
            rust,
            record,
        )
        .with_premise_stop_contexts(
            preservation.stop_loci.clone(),
            format!("{}::{}", lowered.module_symbol, lowered.harness_symbol),
        )
        .ok_or(UnsupportedObligation::RenderFailed)?
        .with_assumption_list(super::super::spec::assumption_list(&preservation.body)?)
        .with_preservation_link(InvariantPreservationLink {
            resolved: std::sync::Arc::clone(&linked.resolved),
            inputs: preservation.playback_inputs.clone(),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::another_object_may_exist;
    use crate::kani::generate::context::GenerationContext;
    use filament_contract_model::{
        CheckedSelectedModelPopulations, CheckedTraversalBudgetError, CheckedTraversalFootprint,
        NativeJoinBudget, NativeJoinChargeKind,
    };
    use filament_exact::Cancel;
    use ix_trace_rs::trace;

    #[trace("FR-196-AC-8")]
    #[test]
    fn singleton_population_catalog_admits_exact_shared_storage() {
        let twin = super::super::native_twin::Twin::with_preservation_contract("self.balance >= 0")
            .with_preservation_constraint("self.balance >= 1")
            .without_populations();
        let (package, node) = twin.emitted_package("PreservationDomain");
        let census = package
            .checked_term_data()
            .expect("selected constraint term data")
            .clause_population_domains
            .iter()
            .find(|census| census.clause == node)
            .expect("selected constraint census");
        assert!(census.domains.is_empty());

        let cancel = Cancel::new();
        let prior_storage = 17;
        // One root, no child vectors or copied identity. The initial root vector reserves four
        // descriptors and the catalog allowance includes one work unit.
        let catalog_storage = 4 * std::mem::size_of::<CheckedSelectedModelPopulations>() as u64 + 1;
        let exact = prior_storage + catalog_storage;
        for storage_limit in [exact, exact - 1] {
            let mut budget = NativeJoinBudget::new(64, storage_limit);
            let mut context = GenerationContext::new(&mut budget, &cancel);
            context
                .index_entry(
                    0,
                    "prior request storage",
                    CheckedTraversalFootprint {
                        logical_units: prior_storage.into(),
                        owned_bytes: prior_storage.into(),
                    },
                )
                .expect("the shared budget admits earlier request storage");
            let result = another_object_may_exist(
                &package,
                &node,
                &census.occurrence,
                "deposit",
                &mut context,
                1,
            );
            let boundary = context.work(1, "finish request", 0);
            if storage_limit == exact {
                assert_eq!(result, Ok(false));
                assert_eq!(boundary, Ok(()));
                assert_eq!(budget.consumed().storage, exact);
            } else {
                assert!(result.is_err());
                assert!(
                    matches!(
                        boundary,
                        Err(CheckedTraversalBudgetError::Exhausted { denied, bound, paid, locus })
                            if denied.kind == NativeJoinChargeKind::Storage
                                && denied.amount == u128::from(catalog_storage)
                                && bound == storage_limit
                                && paid.storage == prior_storage
                                && locus == GenerationContext::locus(1, "read selected-model population catalog")
                    ),
                    "{boundary:?}"
                );
            }
        }
    }
}
