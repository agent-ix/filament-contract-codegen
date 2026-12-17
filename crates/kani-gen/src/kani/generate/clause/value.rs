//! Bounded Boolean clauses over source callable parameters.

use super::{
    append_arithmetic_probes, binding, expression, native_expected_expression, native_term,
    refuse_clause_features, unsupported_condition_operator, ArithmeticProbe, ClauseRefusal,
    NativeBinding, NativeTerm,
};
use crate::{
    core::{
        canonical::{content_digest, preimage_value},
        ir::clause::{
            integer_bound, read_value_clause, union_members, ClauseGraphView, ClauseInput,
            ClauseInputSide, ClauseLeaf, ClauseTerm,
        },
        requirement::RequirementOccurrence,
    },
    kani::{
        abi::{KaniPrimitiveType, KaniSolver, SCALAR_HARNESS_LIMITS},
        census::{dependency_readiness, ProofExecutionState},
        generate::{
            context::GenerationContext,
            outcome::{
                InvalidObligationItem, KaniObligationError, KaniObligationRequest,
                UnsupportedObligation,
            },
            record::{harness_path, record},
            render,
            spec::{Argument, Cover, HarnessSpec, Init, LetBinding, ProofKind, Statement},
        },
        identity::{
            KaniV2ClauseObligationHarness, ObligationKind, ScalarIntegerRepresentation,
            ScalarObligationArgument, SymbolicArgumentBounds, SymbolicBounds,
            V2ClauseObligationIdentity, ValueClauseScope, V2_VALUE_CLAUSE_ASSERTION_MESSAGE,
        },
        tractability::{IntegerRoute, TractabilityDecider},
    },
    oracle::clause::{
        generate_native_value_clause_oracle, interval_bits, V2ClauseOracle, V2ClauseRefusal,
    },
};
use filament_contract_model::{
    BoundedDomainForm, CheckedBodyLocationOrigin, CheckedCallable, CheckedNodeId, CheckedNodeKind,
    CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageV2, CheckedSemanticNodeV2,
    CheckedSourceMapEntry, ContractSourceV1, ScalarTypeForm,
};
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use std::collections::{BTreeMap, BTreeSet};

const WORK: &str = "resolve value-clause source callable";
const SCOPE: &str = "The proof checks the expression for every assignment in the listed inclusive parameter ranges. It calls and certifies no user Rust implementation.";
const HARNESS: &str = "prove_value_clause";

pub(in crate::kani::generate) struct ValueClausePlan {
    declaration: CheckedNodeId,
    oracle: V2ClauseOracle,
    metered: bool,
    machine_expression: Option<String>,
    arithmetic: Vec<ArithmeticProbe>,
    union_members: BTreeMap<String, Vec<String>>,
}

pub(in crate::kani::generate) struct LoweredValueClause {
    plan: ValueClausePlan,
    occurrence: RequirementOccurrence,
    package: ContractSourceV1,
    obligation: ObligationIdentity,
    module: String,
}

pub(in crate::kani::generate) enum ValueClauseRefusal {
    Invalid(InvalidObligationItem),
    Unsupported(UnsupportedObligation),
}

// The inline machine route substitutes let bindings. Use the shared plan's
// step functions for control flow to keep evaluation and source size bounded.
fn can_inline(term: &ClauseTerm) -> bool {
    match term {
        ClauseTerm::Boolean(_) | ClauseTerm::Integer(_) | ClauseTerm::Input(_) => true,
        ClauseTerm::Operation { arguments, .. } => arguments.iter().all(can_inline),
        _ => false,
    }
}

fn not_rendered(root: &CheckedNodeId) -> UnsupportedObligation {
    UnsupportedObligation::V2ValueClauseNotRendered {
        node_id: root.clone(),
    }
}

/// Authenticate the expression and exact occurrence before resolving its source callable.
pub(in crate::kani::generate) fn check_form<'a>(
    package: &CheckedPackageV2,
    root: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    mut node_at: impl FnMut(&CheckedNodeId) -> Option<&'a CheckedSemanticNodeV2>,
) -> Result<(), InvalidObligationItem> {
    let node = node_at(root).ok_or(InvalidObligationItem::UnknownNode)?;
    if !matches!(
        package.node_kind(root),
        Some(CheckedNodeKind::Expression(_))
    ) {
        return Err(InvalidObligationItem::ValueClauseNotExpression);
    }
    let mut type_id = &node.semantic_type;
    if matches!(
        package.node_kind(type_id),
        Some(CheckedNodeKind::BoundedDomain(_))
    ) {
        type_id = &node_at(type_id)
            .ok_or(InvalidObligationItem::ValueClauseNotBoolean)?
            .semantic_type;
    }
    if package.node_kind(type_id) != Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean)) {
        return Err(InvalidObligationItem::ValueClauseNotBoolean);
    }
    if !matches!(
        occurrence.role,
        CheckedOccurrenceRole::Claim | CheckedOccurrenceRole::Declaration
    ) || !node.occurrences.contains(occurrence)
    {
        return Err(InvalidObligationItem::ValueClauseOccurrenceMismatch);
    }
    Ok(())
}

/// Use the checked source-region join to locate the lexical owner of the selected occurrence.
/// `source_callable` then authenticates the exact declaration and its ordered parameters.
fn callable(
    package: &CheckedPackageV2,
    source: &CheckedSourceMapEntry,
    mut charge: impl FnMut(u128) -> Result<(), KaniObligationError>,
    work_limit: u64,
) -> Result<Option<CheckedCallable>, KaniObligationError> {
    let mut found = None;
    let mut ordinals = BTreeSet::new();
    for entry in package.source_map() {
        charge(1)?;
        // Control roots carry no term-location row. Their declaration region still
        // encloses the exact selected occurrence in the same locked source.
        if entry.role == CheckedOccurrenceRole::Declaration
            && entry.node_id != source.node_id
            && matches!(
                package.node_kind(&entry.node_id),
                Some(CheckedNodeKind::Function(_))
            )
            && source.regions.iter().all(|body| {
                entry.regions.iter().any(|declaration| {
                    body.source == declaration.source
                        && declaration.start <= body.start
                        && body.end <= declaration.end
                })
            })
        {
            if found.is_some_and(|previous| previous != &entry.node_id) {
                return Ok(None);
            }
            found = Some(&entry.node_id);
        }
        if entry.node_id == source.node_id
            && entry.role == CheckedOccurrenceRole::Expression
            && entry.regions == source.regions
        {
            ordinals.insert(entry.ordinal);
        }
    }
    for row in package
        .checked_term_data()
        .into_iter()
        .flat_map(|data| &data.body_locations)
    {
        charge(1)?;
        if row.application != source.node_id
            || !((row.occurrence.role == source.role && row.occurrence.ordinal == source.ordinal)
                || (row.occurrence.role == CheckedOccurrenceRole::Expression
                    && ordinals.contains(&row.occurrence.ordinal)))
        {
            continue;
        }
        let CheckedBodyLocationOrigin::FunctionBody { function, .. } = &row.location.origin;
        if found.is_some_and(|previous| previous != function) {
            return Ok(None);
        }
        found = Some(function);
    }
    let Some(found) = found else {
        return Ok(None);
    };
    match package.source_callable(found, work_limit) {
        Ok(read) => {
            charge(read.work().into())?;
            Ok(read
                .callable()
                .filter(|callable| callable.body == source.node_id)
                .cloned())
        }
        Err(refusal) => {
            charge(refusal.work.into())?;
            Ok(None)
        }
    }
}

fn parameter_input(
    view: &ClauseGraphView<'_>,
    root: &CheckedNodeId,
    parameter: &CheckedNodeId,
    unions: &mut BTreeMap<String, Vec<String>>,
) -> Result<ClauseInput, UnsupportedObligation> {
    let package = view.package();
    let refused = || UnsupportedObligation::V2ValueClauseParameterNotBounded {
        node_id: root.clone(),
        parameter: parameter.clone(),
    };
    let declared = package
        .parameter_declaration(parameter)
        .map_err(|_| refused())?;
    let type_id = &view.node(parameter).ok_or_else(refused)?.semantic_type;
    let kind = view.kind(type_id);
    let boolean = kind == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean));
    let (lower, upper) = if boolean {
        (0, 1)
    } else if kind
        == Some(CheckedNodeKind::BoundedDomain(
            BoundedDomainForm::IntegerRange,
        ))
    {
        integer_bound(package, type_id).ok_or_else(refused)?
    } else {
        let members = union_members(package, view, type_id)
            .filter(|members| members.iter().all(|(_, arity)| *arity == 0))
            .ok_or_else(refused)?;
        let maximum = i128::try_from(members.len()).map_err(|_| refused())? - 1;
        unions.insert(
            declared.name.to_string(),
            members.into_iter().map(|(name, _)| name).collect(),
        );
        (0, maximum)
    };
    check_machine_population(root, parameter, lower, upper)?;
    Ok(ClauseInput {
        name: declared.name.to_string(),
        leaf: ClauseLeaf::Whole,
        side: ClauseInputSide::Parameter,
        declaring_node_id: None,
        boolean,
        lower,
        upper,
    })
}

fn check_machine_population(
    root: &CheckedNodeId,
    parameter: &CheckedNodeId,
    lower: i128,
    upper: i128,
) -> Result<(), UnsupportedObligation> {
    if lower > upper {
        return Err(UnsupportedObligation::V2ValueClauseEmptyRange {
            node_id: root.clone(),
            parameter: parameter.clone(),
        });
    }
    i64::try_from(lower)
        .and(i64::try_from(upper))
        .map_err(
            |_| UnsupportedObligation::V2ValueClauseParameterNotBounded {
                node_id: root.clone(),
                parameter: parameter.clone(),
            },
        )?;
    Ok(())
}

fn operator_refusal(root: &CheckedNodeId, refusal: ClauseRefusal) -> UnsupportedObligation {
    match refusal {
        ClauseRefusal::Operator(operation_identity) => {
            UnsupportedObligation::V2ClauseOperatorNotSupported {
                node_id: root.clone(),
                operation_identity,
            }
        }
        ClauseRefusal::Control {
            reason,
            operation_identity,
            node,
        } => UnsupportedObligation::V2ClauseControlNotSupported {
            node_id: root.clone(),
            control_node_id: node.unwrap_or_else(|| root.clone()),
            operation_identity,
            reason,
        },
        ClauseRefusal::Option {
            reason,
            detail,
            node,
        } => UnsupportedObligation::OptionNotLowered {
            node_id: root.clone(),
            option_node_id: node.unwrap_or_else(|| root.clone()),
            reason,
            detail,
        },
    }
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn plan(
    view: &ClauseGraphView<'_>,
    declaration: &CheckedNodeId,
    root: &CheckedNodeId,
    parameters: &[CheckedNodeId],
) -> Result<ValueClausePlan, UnsupportedObligation> {
    let term = view
        .package()
        .term(root)
        .ok_or_else(|| not_rendered(root))?;
    if let Some(refusal) = unsupported_condition_operator(view, term, Some(root), parameters, true)
    {
        return Err(operator_refusal(root, refusal));
    }
    let mut union_members = BTreeMap::new();
    let inputs = parameters
        .iter()
        .map(|parameter| parameter_input(view, root, parameter, &mut union_members))
        .collect::<Result<Vec<_>, _>>()?;
    let mut condition =
        read_value_clause(root, view, parameters).ok_or_else(|| not_rendered(root))?;
    if condition.inputs.iter().any(|read| !inputs.contains(read)) {
        return Err(not_rendered(root));
    }
    condition.inputs = inputs;
    let expression_term = condition.term.clone();
    let (oracle, metered) =
        generate_native_value_clause_oracle(root, condition).map_err(|refusal| match refusal {
            V2ClauseRefusal::NativeCapability { .. } => {
                UnsupportedObligation::NativeV2ClauseCapability { refusal }
            }
            _ => not_rendered(root),
        })?;
    let bindings = oracle
        .descriptor
        .inputs
        .iter()
        .map(|input| NativeBinding::parameter(&input.declared_name, &input.name))
        .collect::<Vec<_>>();
    let mut arithmetic = Vec::new();
    let machine_expression = if can_inline(&expression_term) {
        native_term(&expression_term, &bindings, &[], &mut arithmetic, &mut None)
            .and_then(NativeTerm::boolean)
    } else {
        None
    };
    Ok(ValueClausePlan {
        declaration: declaration.clone(),
        oracle,
        metered,
        machine_expression,
        arithmetic,
        union_members,
    })
}

/// Plan routed settlement through the same reader as generation.
pub(in crate::kani::generate) fn preflight(
    package: &CheckedPackageV2,
    root: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Result<(), UnsupportedObligation> {
    let source = package
        .source_map()
        .iter()
        .find(|entry| {
            &entry.node_id == root
                && entry.role == occurrence.role
                && entry.ordinal == occurrence.ordinal
        })
        .ok_or_else(|| not_rendered(root))?;
    let callable = callable(package, source, |_| Ok(()), u64::MAX)
        .ok()
        .flatten()
        .ok_or_else(|| not_rendered(root))?;
    let filament_contract_model::CheckedCallableIdentity::Function(declaration) = callable.identity
    else {
        return Err(not_rendered(root));
    };
    plan(
        &ClauseGraphView::new(package),
        &declaration,
        root,
        &callable.parameters,
    )
    .map(|_| ())
}

pub(in crate::kani::generate) fn lower(
    view: &ClauseGraphView<'_>,
    source: &CheckedSourceMapEntry,
    selected_declaration: &CheckedNodeId,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Result<ValueClausePlan, ValueClauseRefusal>, KaniObligationError> {
    let root = &source.node_id;
    let limit = context
        .budget
        .work_limit()
        .saturating_sub(context.budget.consumed().work);
    let Some(callable) = callable(
        view.package(),
        source,
        |units| {
            context
                .work(index, WORK, units)
                .map_err(KaniObligationError::Stopped)
        },
        limit,
    )?
    else {
        return Ok(Err(ValueClauseRefusal::Unsupported(not_rendered(root))));
    };
    let filament_contract_model::CheckedCallableIdentity::Function(declaration) = callable.identity
    else {
        return Ok(Err(ValueClauseRefusal::Unsupported(not_rendered(root))));
    };
    if &declaration != selected_declaration {
        return Ok(Err(ValueClauseRefusal::Invalid(
            InvalidObligationItem::ValueClauseCallableMismatch,
        )));
    }
    Ok(plan(view, &declaration, root, &callable.parameters)
        .and_then(|plan| {
            let widths = plan
                .oracle
                .native_integer_selection
                .as_ref()
                .into_iter()
                .flat_map(|selection| &selection.operations)
                .map(|step| {
                    let width = step
                        .operands
                        .iter()
                        .filter_map(|operand| {
                            Some(interval_bits(
                                operand.lower.parse().ok()?,
                                operand.upper.parse().ok()?,
                            ))
                        })
                        .max();
                    (step.operation_identity.clone(), width)
                })
                .collect();
            refuse_clause_features(root, &plan.oracle, widths, IntegerRoute::Native, decider)?;
            Ok(plan)
        })
        .map_err(ValueClauseRefusal::Unsupported))
}

impl ValueClausePlan {
    pub(in crate::kani::generate) fn bind(
        self,
        occurrence: &RequirementOccurrence,
        package: ContractSourceV1,
        obligation: &ObligationIdentity,
    ) -> Result<LoweredValueClause, UnsupportedObligation> {
        let preimage = preimage_value(&(&package, occurrence, &self.declaration))
            .map_err(|_| UnsupportedObligation::RenderFailed)?;
        let digest = content_digest(&preimage).map_err(|_| UnsupportedObligation::RenderFailed)?;
        let suffix = digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(LoweredValueClause {
            plan: self,
            occurrence: occurrence.clone(),
            package,
            obligation: obligation.clone(),
            module: format!("kob_value_clause_{suffix}"),
        })
    }
}

pub(in crate::kani::generate) fn render_with_context(
    context: &mut GenerationContext<'_>,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredValueClause,
) -> Result<Result<KaniV2ClauseObligationHarness, UnsupportedObligation>, KaniObligationError> {
    let units = lowered.plan.oracle.source.len().div_ceil(256)
        + lowered.plan.oracle.descriptor.inputs.len()
        + lowered.plan.arithmetic.len();
    context
        .work(index, "render value-clause proof", units as u128)
        .map_err(KaniObligationError::Stopped)?;
    context.render(index, "render value-clause proof", || {
        render_proof(request, lowered)
    })
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn render_proof(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredValueClause,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let LoweredValueClause {
        plan,
        occurrence,
        package,
        obligation,
        module,
    } = lowered;
    let use_oracle = plan.machine_expression.is_none();
    let mut body = Vec::new();
    let mut parameters = Vec::new();
    let mut arguments = Vec::new();
    let mut oracle_arguments = Vec::new();
    let mut reachable = Vec::new();
    for input in &plan.oracle.descriptor.inputs {
        let minimum =
            i64::try_from(input.lower).map_err(|_| UnsupportedObligation::RenderFailed)?;
        let maximum =
            i64::try_from(input.upper).map_err(|_| UnsupportedObligation::RenderFailed)?;
        let ty = if input.boolean {
            KaniPrimitiveType::Boolean
        } else {
            KaniPrimitiveType::I64
        };
        let mut then = Vec::new();
        if !input.boolean {
            let name = format!("domain_{}", reachable.len());
            then.push(LetBinding {
                name: name.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(format!(
                    "{} >= {} && {} <= {}",
                    input.name,
                    crate::kani::abi::i64_literal(minimum),
                    input.name,
                    crate::kani::abi::i64_literal(maximum),
                ))?),
            });
            reachable.push(name);
        }
        if use_oracle && !input.boolean {
            then.push(LetBinding {
                name: input.name.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(format!(
                    "nx::NativeInteger::new(i128::from({}))",
                    input.name
                ))?),
            });
        }
        body.push(Statement::Input {
            name: input.name.clone(),
            ty,
            domain: (input.lower, input.upper),
            then,
        });
        arguments.push(ScalarObligationArgument {
            identifier: input.name.clone(),
            minimum,
            maximum,
        });
        parameters.push(SymbolicArgumentBounds {
            identifier: input.declared_name.clone(),
            bounds: if input.boolean {
                SymbolicBounds::Boolean
            } else {
                SymbolicBounds::Integer { minimum, maximum }
            },
        });
        if use_oracle {
            oracle_arguments.push(if input.boolean {
                Argument::Value(input.name.clone())
            } else {
                Argument::Borrow(input.name.clone())
            });
        }
    }
    body.push(Statement::CoverHere);
    let condition = if let Some(expected) = &plan.machine_expression {
        let completed = append_arithmetic_probes(&mut body, &plan.arithmetic)?;
        let expected = native_expected_expression(expected)?;
        body.push(binding(
            "clause_holds",
            Init::Expression(expression(format!("({completed}) && ({expected})"))?),
            false,
        ));
        "clause_holds"
    } else {
        if plan.metered {
            body.push(binding(
                "meter",
                Init::ScalarMeter(SCALAR_HARNESS_LIMITS),
                true,
            ));
            oracle_arguments.push(Argument::BorrowMut("meter".to_owned()));
        }
        body.push(Statement::Call {
            result: "clause_outcome".to_owned(),
            callee: "oracle_clause".to_owned(),
            args: oracle_arguments,
        });
        if plan.metered {
            "matches!(clause_outcome, Ok(true))"
        } else {
            "clause_outcome"
        }
    };
    body.push(Statement::Assert {
        condition: expression(condition)?,
        message: V2_VALUE_CLAUSE_ASSERTION_MESSAGE.to_owned(),
    });
    let path = harness_path(module, HARNESS)?;
    let covers = vec![Cover {
        condition: expression(if reachable.is_empty() {
            "matches!((), ())".to_owned()
        } else {
            reachable.join(" && ")
        })?,
        message: "the value clause's admitted parameter population is reachable".to_owned(),
    }];
    let spec = if use_oracle {
        HarnessSpec::new(
            SCOPE.to_owned(),
            path,
            plan.oracle.source.clone(),
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
    } else {
        HarnessSpec::new_without_oracle(
            SCOPE.to_owned(),
            path,
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
    };
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: Vec::new(),
        readiness: dependency_readiness(&[]),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: ScalarIntegerRepresentation::Native,
        native_integer_selection: plan.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: package.clone(),
        clause: occurrence.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        value_clause: Some(ValueClauseScope {
            declaration: plan.declaration.clone(),
            occurrence: occurrence.clone(),
            parameters,
            union_members: plan.union_members.clone(),
            meaning: SCOPE,
        }),
        kind: ObligationKind::ValueClause,
        requires: Vec::new(),
        oracle_symbol: if use_oracle {
            "oracle_clause"
        } else {
            "clause_holds"
        }
        .to_owned(),
        subject_path: String::new(),
        arguments,
        state_fields: Vec::new(),
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = record(module, &identity, &rust)?;
    Ok(KaniV2ClauseObligationHarness::generated(
        identity,
        obligation.clone(),
        rust,
        record,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn value_clause_empty_population_is_refused_before_rendering() {
        let id: CheckedNodeId = serde_json::from_value(serde_json::json!({
            "package": "value-clause-test", "path": ["root"], "ordinal": 0,
        }))
        .expect("checked test identity");
        assert!(matches!(
            check_machine_population(&id, &id, 1, 0),
            Err(UnsupportedObligation::V2ValueClauseEmptyRange { .. })
        ));
        assert!(check_machine_population(&id, &id, 0, 0).is_ok());
    }
}
