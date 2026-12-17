//! Bound operation preservation of one checked context invariant.

use filament_contract_model::{
    CheckedModelOperation, CheckedOccurrence, CheckedTraversalFootprint,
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
        InvariantPreservationInput, InvariantPreservationLink, InvariantPreservationOperation,
        ObligationKind, ScalarIntegerRepresentation,
    },
};
use filament_contract_model::CheckedNodeId;

pub(in crate::kani::generate) struct PreservationClauses<'a> {
    pub(in crate::kani::generate) invariants: Vec<&'a CheckedNodeId>,
    pub(in crate::kani::generate) preconditions: Vec<&'a CheckedNodeId>,
    pub(in crate::kani::generate) constraint: Option<(&'a CheckedNodeId, &'a CheckedOccurrence)>,
}

pub(super) struct Preservation {
    operation: InvariantPreservationOperation,
    body: Vec<Statement>,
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
        let generated = lower(
            self,
            view,
            operation,
            entry,
            clauses,
            &mut context.traversal(),
        );
        context
            .work(index, form, 0)
            .map_err(KaniObligationError::Stopped)?;
        Ok(generated)
    }
}

fn lower(
    lowered: &LoweredV2Clause,
    view: &ClauseGraphView<'_>,
    operation: &CheckedModelOperation<'_>,
    entry: CheckedInvariantOperationLink<'_>,
    clauses: PreservationClauses<'_>,
    budget: &mut super::invariant::Budget<'_>,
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
        result,
        parameters,
    };
    let linked = super::link::LinkedClause::bind(package, &signature, budget, |facts| {
        entry.link.resolve_for_operation(
            package,
            entry.operation,
            operation,
            operation.context(),
            facts,
        )
    })?;
    let mut body = Vec::new();
    let mut arguments = Vec::new();
    let fields = linked.draw_fields(&mut body, &[]);
    let mut playback_inputs = linked.preservation_input_fields();
    for (position, parameter) in signature.parameters.iter().enumerate() {
        let (minimum, maximum) = match parameter.scalar {
            MachineScalar::Integer { minimum, maximum } => (minimum, maximum),
            MachineScalar::Boolean => (0, 1),
            MachineScalar::Aggregate { .. } => continue,
            MachineScalar::Option { .. } => return Err(refuse(entry.operation)),
        };
        let identifier = format!("preservation_argument_{position}");
        body.push(Statement::Input {
            name: identifier.clone(),
            ty: KaniPrimitiveType::I64,
            domain: (minimum.into(), maximum.into()),
            then: Vec::new(),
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
            MachineScalar::Aggregate { .. } | MachineScalar::Option { .. } => None,
        }
    };
    let predicate = |node: &CheckedNodeId, allow_parameters: bool| {
        let condition = read_clause(node, view).ok_or_else(|| refuse(node))?;
        let mut slots = Vec::new();
        for input in &condition.inputs {
            if input.leaf != ClauseLeaf::Whole {
                return Err(refuse(node));
            }
            let value = match input.side {
                // The one preservation harness is universally quantified over its symbolic
                // receiver. Binding current-state terms only through that receiver therefore
                // applies the selected constraint to every possible object of this type. A
                // term needing a different object cannot be resolved by this link and refuses.
                ClauseInputSide::Current => input
                    .declaring_node_id
                    .as_ref()
                    .and_then(|owner| linked.receiver_field(owner, &input.name, input.boolean)),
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
        let completed = append_arithmetic_probes(&mut Vec::new(), &arithmetic)?;
        Ok::<_, UnsupportedObligation>((completed, expectation))
    };
    linked.init_receiver(&mut body, &fields)?;
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    playback_inputs.extend(linked.preservation_aggregate_inputs());
    let missing_selected =
        (!clauses.invariants.contains(&&lowered.node_id)).then_some(&lowered.node_id);
    for node in clauses.invariants.iter().copied().chain(missing_selected) {
        body.push(Statement::Assume {
            condition: expression({
                let (completed, expectation) = predicate(node, false)?;
                format!("({completed}) && ({expectation})")
            })?,
        });
    }
    for node in &clauses.preconditions {
        body.push(Statement::Assume {
            condition: expression({
                let (completed, expectation) = predicate(node, true)?;
                format!("({completed}) && ({expectation})")
            })?,
        });
    }
    if let Some((node, _occurrence)) = clauses.constraint {
        let (completed, expectation) = predicate(node, false)?;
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
        body.push(Statement::Assume {
            condition: completion_guard,
        });
        body.push(Statement::Assume {
            condition: expression(expectation)?,
        });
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
    body.push(Statement::Assert {
        condition: expression(format!("!check_preservation || ({})", {
            let (completed, expectation) = predicate(&lowered.node_id, false)?;
            format!("({completed}) && ({expectation})")
        }))?,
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
        package: lowered.package.clone(),
        node_id: lowered.node_id.clone(),
        kind: ObligationKind::Invariant,
        oracle: lowered.oracle.clone(),
        native_integer: true,
        native_expectation: None,
        arithmetic: Vec::new(),
        symbolic_name: None,
        result_postcondition: None,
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
        .with_preservation_link(InvariantPreservationLink {
            resolved: std::sync::Arc::clone(&linked.resolved),
            inputs: preservation.playback_inputs.clone(),
        }),
    )
}
