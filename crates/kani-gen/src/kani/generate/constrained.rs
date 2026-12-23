// SPDX-License-Identifier: AGPL-3.0-or-later
//! A constrained search method retains its boundary separately from its safety obligation.

use super::clause::invariant::{member_invariant_type, InvariantFacts, InvariantField};
use super::outcome::{
    constrained::*, KaniObligationError, TypeInvariantRefusal, TypeInvariantSlot,
};
use super::rule_function::{
    check_declaring_object, check_receiver_object, crate_path, fits_width, link_error,
};
use super::spec::{ConstrainedConditionSpec, ConstrainedConditionsSpec, HarnessSpec};
use crate::kani::identity::constrained::*;
use crate::{
    kani::{
        abi::{adapter_options, witness_options, KaniSolver, KaniUnwind},
        identity::{ProofCeilings, SymbolicBounds},
    },
    oracle::clause::{
        generate_v2_clause_native_oracle_with_view, generate_v2_clause_oracle_with_view,
    },
};
use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{
    CheckedMemberType, CheckedNativeTraversalBudget, CheckedNodeId, CheckedPackageV2, CheckedTerm,
    ContractSourceV1, StateClauseKind,
};
use filament_exact::{Bounds, Stop, StorageBudget};
use ix_trace_rs::implements;

fn owner(package: &CheckedPackageV2) -> ContractSourceV1 {
    ContractSourceV1 {
        name: package.name().into(),
        lock: package.lock().clone(),
    }
}

pub(super) enum ConstrainedLoweringError {
    Stopped(Stop),
    Refused(ConstrainedMethodRefusal),
}

impl From<ConstrainedMethodRefusal> for ConstrainedLoweringError {
    fn from(value: ConstrainedMethodRefusal) -> Self {
        Self::Refused(value)
    }
}

fn selected_clause(
    selection: ConstrainedClauseSelection<'_>,
    expected: StateClauseKind,
    context: &CheckedNodeId,
) -> Result<(), ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    let node = selection
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == selection.clause)
        .ok_or(R::MissingConstraint)?;
    if node.occurrences.len() != 1 {
        return Err(R::AmbiguousConstraint);
    }
    let Some(CheckedTerm::Application {
        operation,
        arguments,
        ..
    }) = selection.package.term(selection.clause)
    else {
        return Err(R::NotConstraint);
    };
    if operation.state_clause_kind().ok().flatten() != Some(expected) {
        return Err(R::NotConstraint);
    }
    // A current model clause has no named initialization/handler/operation point.
    if operation.execution_point().is_some() {
        return Err(R::WrongContext);
    }

    let [_, CheckedTerm::Reference { target }, _] = arguments.as_slice() else {
        return Err(R::NotConstraint);
    };
    if target != context {
        return Err(R::WrongContext);
    }
    Ok(())
}

fn domain(member: &CheckedMemberType) -> Result<SymbolicBounds, ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    match member {
        CheckedMemberType::Boolean => Ok(SymbolicBounds::Boolean),
        CheckedMemberType::IntRange { lower, upper } if lower <= upper => {
            Ok(SymbolicBounds::Integer {
                minimum: i64::try_from(*lower).map_err(|_| R::UnsupportedDomain)?,
                maximum: i64::try_from(*upper).map_err(|_| R::UnsupportedDomain)?,
            })
        }
        CheckedMemberType::Collection {
            kind:
                filament_contract_model::CheckedCollectionKind::Sequence
                | filament_contract_model::CheckedCollectionKind::OrderedSet,
            element,
            bounds: Some((lower, upper)),
        } if lower <= upper
            && !matches!(element.as_ref(), CheckedMemberType::Collection { .. }) =>
        {
            Ok(SymbolicBounds::Sequence {
                minimum_length: i64::try_from(*lower).map_err(|_| R::UnsupportedDomain)?,
                maximum_length: i64::try_from(*upper).map_err(|_| R::UnsupportedDomain)?,
                element: Box::new(domain(element)?),
            })
        }
        _ => Err(R::UnsupportedDomain),
    }
}

fn binding_domain(
    member: &CheckedMemberType,
) -> Result<ConstrainedValueDomain, ConstrainedMethodRefusal> {
    use crate::kani::identity::CollectionKindIdentity as K;
    let collection_kind = match member {
        CheckedMemberType::Collection {
            kind: filament_contract_model::CheckedCollectionKind::Sequence,
            ..
        } => Some(K::Sequence),
        CheckedMemberType::Collection {
            kind: filament_contract_model::CheckedCollectionKind::OrderedSet,
            ..
        } => Some(K::OrderedSet),
        _ => None,
    };
    Ok(ConstrainedValueDomain {
        bounds: domain(member)?,
        collection_kind,
    })
}

fn prepare_condition(
    _package: &CheckedPackageV2,
    view: &crate::core::ir::clause::ClauseGraphView<'_>,
    id: &CheckedNodeId,
    native_only: bool,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<ConstrainedConditionSpec, ConstrainedLoweringError> {
    let inputs = crate::core::ir::clause::read_clause(id, view, bounds, storage)
        .map_err(ConstrainedLoweringError::Stopped)?
        .ok_or(ConstrainedMethodRefusal::Condition)?
        .inputs;
    let oracle = generate_v2_clause_native_oracle_with_view(id, view, bounds, storage)
        .or_else(|error| {
            if native_only {
                Err(error)
            } else {
                generate_v2_clause_oracle_with_view(id, view, bounds, storage)
            }
        })
        .map_err(|error| match error {
            crate::oracle::clause::V2ClauseError::Stopped(stop) => {
                ConstrainedLoweringError::Stopped(stop)
            }
            crate::oracle::clause::V2ClauseError::Refused(_) => {
                ConstrainedMethodRefusal::Condition.into()
            }
        })?;
    Ok(ConstrainedConditionSpec { oracle, inputs })
}

/// Generate a finite constrained method from exact admitted clauses and the complete census.
///
/// # Errors
/// Returns a typed selection, domain, binding or provision refusal before exposing a harness.
#[implements("FR-015-AC-174", "FR-015-AC-178", "FR-833-AC-29")]
pub(super) fn lower_with_budget(
    request: &ConstrainedMethodRequest<'_>,
    ceilings: ProofCeilings,
    unwind: KaniUnwind,
    native_only: bool,
    view: &crate::core::ir::clause::ClauseGraphView<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LoweredConstrainedMethod, ConstrainedLoweringError> {
    use ConstrainedMethodRefusal as R;
    let budget = &mut CheckedNativeTraversalBudget::new(bounds, storage);
    let package = request.safety.package;
    if let Some(constraint) = request.constraint {
        if !std::ptr::eq(package, constraint.package) {
            return Err(R::WrongPackage.into());
        }
        selected_clause(constraint, StateClauseKind::Constraint, request.context)?;
    }
    selected_clause(request.safety, StateClauseKind::Invariant, request.context).map_err(
        |reason| {
            if reason == R::WrongContext {
                reason
            } else {
                R::UnsupportedSafety
            }
        },
    )?;
    let unwind_valid = match unwind {
        KaniUnwind::Explicit(bound) => {
            bound > request.maximum_steps
                && bound <= crate::kani::generate::outcome::MAX_OBLIGATION_UNWIND
        }
        KaniUnwind::ToolchainDefault => true,
    };
    if !unwind_valid {
        return Err(R::Provision.into());
    }
    let checked_fields = package
        .model_object_fields(request.context)
        .map_err(|_| R::WrongContext)?;
    if checked_fields.fields().len() != request.initial.len() {
        return Err(R::InitialState.into());
    }
    let mut fields = Vec::new();
    for field in checked_fields.fields() {
        let member = field.member_type().ok_or(R::UnsupportedDomain)?;
        let initial = request
            .initial
            .get(field.name())
            .ok_or(R::InitialState)?
            .clone();
        let entry = ConstrainedFieldIdentity {
            declaring_node: field.declaring_node_id().clone(),
            name: field.name().into(),
            domain: domain(member)?,
            unique: matches!(
                member,
                CheckedMemberType::Collection {
                    kind: filament_contract_model::CheckedCollectionKind::OrderedSet,
                    ..
                }
            ),
            initial,
        };
        super::render::constrained::initial(&entry)?;
        fields.push(entry);
    }
    let census = match package.model_operations_bounded(request.context, bounds, storage) {
        Ok(census) => census,
        Err(filament_contract_model::CheckedOperationReadBoundedError::Stopped(stop)) => {
            return Err(ConstrainedLoweringError::Stopped(stop));
        }
        Err(source @ filament_contract_model::CheckedOperationReadBoundedError::Refused { .. }) => {
            return Err(R::Census { source }.into());
        }
    };
    if i64::try_from(census.operations().len()).is_err() {
        return Err(R::Provision.into());
    }
    if census.operations().len() != request.operations.len() {
        return Err(R::OperationBindings.into());
    }
    let invariant_facts = census
        .operations()
        .first()
        .filter(|_| request.maximum_steps > 0)
        .map(|first| {
            InvariantFacts::read(package, budget, bounds, storage).map_err(|reason| match reason {
                TypeInvariantRefusal::Budget { source } => {
                    ConstrainedLoweringError::Stopped(*source)
                }
                reason => R::TypeInvariant {
                    operation: first.name().to_owned(),
                    reason,
                }
                .into(),
            })
        })
        .transpose()?;
    let mut preconditions = vec![Vec::new(); census.operations().len()];
    let mut precondition_nodes = vec![Vec::new(); census.operations().len()];
    for node in &package.resolved_graph().nodes {
        let Some(CheckedTerm::Application {
            operation,
            arguments,
            ..
        }) = package.term(&node.node_id)
        else {
            continue;
        };
        if operation.state_clause_kind().ok().flatten() != Some(StateClauseKind::Precondition) {
            continue;
        }
        let [_, CheckedTerm::Reference { target: anchor }, _] = arguments.as_slice() else {
            return Err(R::Condition.into());
        };
        let Some(CheckedTerm::OperationAnchorBody(body)) = package.term(anchor) else {
            return Err(R::Condition.into());
        };
        let Some([context, name, _]) = crate::core::ir::checked_term::bound_members(
            &body.members,
            ["context", "operation", "frame"],
        ) else {
            return Err(R::Condition.into());
        };
        let (Some(context), Some(name)) = (
            crate::core::ir::checked_term::reference(context),
            crate::core::ir::checked_term::literal(
                name,
                filament_contract_model::LiteralKind::Text,
            ),
        ) else {
            return Err(R::Condition.into());
        };
        for (index, entry) in census.operations().iter().enumerate() {
            if entry.name() != name
                || (context != request.context && context != entry.declaring_node_id())
            {
                continue;
            }
            if crate::core::ir::frame::is_imported_operation_clause(package, &node.node_id) {
                return Err(R::Condition.into());
            }
            if body.execution_point.is_some() {
                return Err(R::Condition.into());
            }
            let oracle =
                prepare_condition(package, view, &node.node_id, native_only, bounds, storage)?;
            precondition_nodes[index].push(node.node_id.clone());
            preconditions[index].push(oracle);
        }
    }
    let mut operations = Vec::new();
    let mut type_invariants = Vec::new();
    let mut user_crate = None;
    for (choice, operation) in census.operations().iter().enumerate() {
        let invariant_refused = |reason| R::TypeInvariant {
            operation: operation.name().to_owned(),
            reason,
        };
        if let Some(facts) = &invariant_facts {
            for parameter in operation.parameters() {
                if let Some(target) = parameter.member_type().and_then(member_invariant_type) {
                    facts
                        .for_slot(
                            target,
                            TypeInvariantSlot::Argument(parameter.name().to_owned()),
                            None,
                            budget,
                        )
                        .map_err(invariant_refused)?;
                }
            }
            if let Some(target) = operation.result().flatten().and_then(member_invariant_type) {
                facts
                    .for_slot(target, TypeInvariantSlot::Result, None, budget)
                    .map_err(invariant_refused)?;
            }
        }
        let matches = request
            .operations
            .iter()
            .filter(|binding| {
                binding.name == operation.name()
                    && binding.declaring_node == operation.declaring_node_id()
            })
            .collect::<Vec<_>>();
        let [binding] = matches.as_slice() else {
            return Err(R::OperationBindings.into());
        };
        let link_refused = |source| R::RuleFunction { source };
        let directory = binding
            .link
            .user_crate
            .canonicalize()
            .map_err(|_| link_refused(link_error(ResolveCode::SourceRead, operation.name())))?;
        match &user_crate {
            Some(first) if first != &directory => {
                return Err(link_refused(link_error(
                    ResolveCode::DifferentUserCrate,
                    operation.name(),
                ))
                .into());
            }
            None => user_crate = Some(directory),
            Some(_) => {}
        }
        let parameters = operation
            .parameters()
            .iter()
            .map(|parameter| {
                Ok((
                    parameter.name().to_owned(),
                    binding_domain(parameter.member_type().ok_or(R::UnsupportedDomain)?)?,
                ))
            })
            .collect::<Result<Vec<_>, R>>()?;
        let result = operation
            .result()
            .map(|member| binding_domain(member.ok_or(R::UnsupportedDomain)?))
            .transpose()?;
        let facts = RangeFacts {
            fields: fields
                .iter()
                .filter_map(|field| {
                    bound_range(&field.domain).map(|range| (field.name.clone(), range))
                })
                .collect(),
            parameters: parameters
                .iter()
                .filter_map(|(name, domain)| {
                    bound_range(&domain.bounds).map(|range| (name.clone(), range))
                })
                .collect(),
            ..RangeFacts::default()
        };
        let resolved = binding
            .link
            .resolve(&facts, bounds, storage)
            .map_err(link_refused)?;
        check_declaring_object(
            package,
            operation.declaring_node_id(),
            &resolved,
            bounds,
            storage,
        )
        .map_err(link_refused)?;
        check_receiver_object(package, request.context, &resolved, bounds, storage)
            .map_err(link_refused)?;
        if resolved.model_operation != operation.name() {
            return Err(
                link_refused(link_error(ResolveCode::WrongSelection, operation.name())).into(),
            );
        }
        let rust_receiver = crate_path(&resolved.receiver);
        if resolved.receiver_field_count != fields.len() {
            return Err(
                link_refused(link_error(ResolveCode::InvalidReceiver, rust_receiver)).into(),
            );
        }
        let rust_fields = fields
            .iter()
            .map(|field| {
                let rust = resolved
                    .fields
                    .iter()
                    .find(|rust| rust.model_name == field.name)
                    .ok_or_else(|| {
                        link_refused(link_error(ResolveCode::InvalidField, &field.name))
                    })?;
                check_abi_type(&field.domain, &rust.rust_type, rust.rust_width, &field.name)?;
                Ok((rust.rust_name.clone(), rust.rust_width))
            })
            .collect::<Result<Vec<_>, R>>()?;
        let invariants = if let Some(facts) = &invariant_facts {
            let linked_fields = fields
                .iter()
                .zip(&rust_fields)
                .filter_map(|(field, (name, width))| {
                    let bounds = match field.domain {
                        SymbolicBounds::Integer { minimum, maximum } if width.is_some() => {
                            Some((minimum, maximum))
                        }
                        SymbolicBounds::Boolean => None,
                        _ => return None,
                    };
                    Some(InvariantField {
                        declaring: &field.declaring_node,
                        model_name: &field.name,
                        rust_value: format!("subject.{name}"),
                        bounds,
                    })
                })
                .collect::<Vec<_>>();
            facts
                .for_slot(
                    request.context,
                    TypeInvariantSlot::Receiver,
                    Some(&linked_fields),
                    budget,
                )
                .map_err(invariant_refused)?
        } else {
            Vec::new()
        };
        type_invariants.push(invariants);
        let mut ordered = resolved.parameters.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|parameter| parameter.rust_position);
        if ordered.len() != parameters.len() {
            return Err(
                link_refused(link_error(ResolveCode::InvalidFunction, operation.name())).into(),
            );
        }
        let rust_parameters = ordered
            .into_iter()
            .map(|rust| {
                let (index, (_, domain)) = parameters
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == &rust.model_name)
                    .ok_or_else(|| {
                        link_refused(link_error(ResolveCode::InvalidFunction, &rust.model_name))
                    })?;
                check_abi_type(
                    &domain.bounds,
                    &rust.rust_type,
                    rust.rust_width,
                    &rust.model_name,
                )?;
                Ok((index, rust.rust_width))
            })
            .collect::<Result<Vec<_>, R>>()?;
        let rust_integer_result = match (&result, resolved.return_type.as_deref()) {
            (None, None) => false,
            (Some(domain), Some(ty))
                if matches!(domain.bounds, SymbolicBounds::Integer { .. })
                    && matches!(ty, "i8" | "i16" | "i32" | "i64" | "i128") =>
            {
                true
            }
            (Some(domain), Some("bool")) if domain.bounds == SymbolicBounds::Boolean => false,
            (Some(domain), Some(ty))
                if matches!(domain.bounds, SymbolicBounds::Sequence { .. })
                    && ty == super::render::constrained::ty(&domain.bounds) =>
            {
                false
            }
            _ => {
                return Err(link_refused(link_error(
                    ResolveCode::InvalidFunction,
                    operation.name(),
                ))
                .into())
            }
        };
        operations.push(ConstrainedOperationIdentity {
            choice: u32::try_from(choice).map_err(|_| R::Provision)?,
            declaring_node: operation.declaring_node_id().clone(),
            name: operation.name().into(),
            subject_path: crate_path(&resolved.function),
            rust_receiver,
            rust_fields,
            rust_parameters,
            rust_integer_result,
            parameters,
            result,
            preconditions: std::mem::take(&mut precondition_nodes[choice]),
        });
    }
    let prepared = ConstrainedConditionsSpec {
        safety: prepare_condition(
            package,
            view,
            request.safety.clause,
            native_only,
            bounds,
            storage,
        )?,
        constraint: request
            .constraint
            .map(|selection| {
                prepare_condition(
                    package,
                    view,
                    selection.clause,
                    native_only,
                    bounds,
                    storage,
                )
            })
            .transpose()?,
        preconditions,
        type_invariants,
    };
    let type_invariant_attributions = operations
        .iter()
        .zip(&prepared.type_invariants)
        .filter(|(_, invariants)| !invariants.is_empty())
        .map(|(operation, invariants)| {
            Ok((
                operation.name.clone(),
                invariants
                    .iter()
                    .map(|invariant| {
                        invariant.fund_rendering(budget, 2, true)?;
                        invariant.clone_attribution(budget)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|reason| R::TypeInvariant {
                        operation: operation.name.clone(),
                        reason,
                    })?,
            ))
        })
        .collect::<Result<Vec<_>, R>>()?;
    let l = request.evaluator_limits;
    let mut identity = ConstrainedMethodIdentity {
        obligation: ConstrainedObligationIdentity {
            package: owner(package),
            clause: request.safety.clause.clone(),
        },
        constraint: request.constraint.map(|selection| selection.clause.clone()),
        context: request.context.clone(),
        fields,
        operations,
        maximum_steps: request.maximum_steps,
        ceilings,
        unwind,
        evaluator_limits: [
            l.integer_bits,
            l.decimal_digits,
            l.scale_expansion,
            l.text_input_bytes,
            l.text_scalars,
            l.normalized_scalars,
            l.unit_edges,
            l.value_occurrences,
        ],
        oracles: std::iter::once(&prepared.safety)
            .chain(prepared.constraint.iter())
            .chain(prepared.preconditions.iter().flatten())
            .map(|condition| {
                (
                    condition.oracle.descriptor.node_id.clone(),
                    condition.oracle.native_integer_selection.clone(),
                )
            })
            .collect(),
        oracle_contents: std::iter::once(&prepared.safety)
            .chain(prepared.constraint.iter())
            .chain(prepared.preconditions.iter().flatten())
            .map(|condition| {
                let preimage = crate::core::canonical::preimage_value(&condition.oracle.source)
                    .map_err(|_| R::Render)?;
                let digest =
                    crate::core::canonical::content_digest(&preimage).map_err(|_| R::Render)?;
                Ok((condition.oracle.descriptor.node_id.clone(), digest))
            })
            .collect::<Result<Vec<_>, R>>()?,
        type_invariants: type_invariant_attributions,
        module_symbol: String::new(),
        options: Vec::new(),
        witness_options: Vec::new(),
        safety_assertion_line: 0,
        ordinary_cover_line: 0,
        boundary_cover_line: None,
    };
    let bytes = crate::core::canonical::preimage_value(&identity).map_err(|_| R::Render)?;
    let digest = crate::core::canonical::content_digest(&bytes).map_err(|_| R::Render)?;
    identity.module_symbol = format!(
        "constrained_{}",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    identity.options = adapter_options(
        &format!("{}::search", identity.module_symbol),
        identity.unwind,
        KaniSolver::Cadical,
        false,
    );
    identity.witness_options = witness_options(
        &format!("{}::search", identity.module_symbol),
        identity.unwind,
        KaniSolver::Cadical,
        false,
    );
    Ok(LoweredConstrainedMethod {
        identity,
        conditions: prepared,
    })
}

fn bound_range(domain: &SymbolicBounds) -> Option<IntegerRange> {
    match *domain {
        SymbolicBounds::Integer { minimum, maximum } => Some(IntegerRange {
            lower: minimum,
            upper: maximum,
        }),
        _ => None,
    }
}

fn check_abi_type(
    domain: &SymbolicBounds,
    rust_type: &str,
    width: Option<u32>,
    name: &str,
) -> Result<(), ConstrainedMethodRefusal> {
    let valid = match domain {
        SymbolicBounds::Boolean => rust_type == "bool",
        SymbolicBounds::Integer { .. } => bound_range(domain)
            .zip(width)
            .is_some_and(|(range, width)| fits_width(range, width)),
        SymbolicBounds::Sequence { .. } => rust_type == super::render::constrained::ty(domain),
    };
    if valid {
        Ok(())
    } else {
        Err(ConstrainedMethodRefusal::RuleFunction {
            source: link_error(ResolveCode::InvalidDomain, name),
        })
    }
}

pub(super) struct LoweredConstrainedMethod {
    pub(super) identity: ConstrainedMethodIdentity,
    pub(super) conditions: ConstrainedConditionsSpec,
}

pub(super) fn render(
    lowered: &LoweredConstrainedMethod,
) -> Result<KaniConstrainedMethodHarness, super::outcome::UnsupportedObligation> {
    let mut identity = lowered.identity.clone();
    let spec = HarnessSpec::new_constrained(identity.clone(), lowered.conditions.clone()).map_err(
        |_| super::outcome::UnsupportedObligation::ConstrainedMethod {
            reason: ConstrainedMethodRefusal::Render,
        },
    )?;
    let rust = super::render::render(&spec)?;
    let (safety, ordinary, boundary) =
        super::render::constrained::observation_lines(&rust, identity.constraint.is_some())
            .map_err(
                |reason| super::outcome::UnsupportedObligation::ConstrainedMethod { reason },
            )?;
    identity.safety_assertion_line = safety;
    identity.ordinary_cover_line = ordinary;
    identity.boundary_cover_line = boundary;
    let record = super::record::record(&identity.module_symbol, &identity, &rust)?;
    Ok(KaniConstrainedMethodHarness {
        identity,
        rust,
        record,
    })
}
