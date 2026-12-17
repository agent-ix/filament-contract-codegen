//! Bounded Boolean clauses over source callable parameters.

use super::{
    ArithmeticProbe, ClauseRefusal, NativeBinding, NativeTerm, append_arithmetic_probes, binding,
    expression, native_expected_expression, native_term, refuse_clause_features,
    unsupported_condition_operator,
};
use crate::{
    core::{
        canonical::{content_digest, preimage_value},
        ir::checked_term::reference,
        ir::clause::{
            ClauseGraphView, ClauseInput, ClauseInputSide, ClauseLeaf, ClauseTerm, decimal_bound,
            decimal_member_type, decimal_type, integer_bound, read_value_clause,
            read_value_clause_with_enums, union_members,
        },
        requirement::RequirementOccurrence,
    },
    kani::{
        abi::{KaniPrimitiveType, KaniSolver, SCALAR_HARNESS_LIMITS},
        census::{ProofExecutionState, dependency_readiness},
        generate::{
            checked_rule::SelectedCheckedRule,
            context::GenerationContext,
            outcome::{
                InvalidObligationItem, KaniObligationError, KaniObligationRequest,
                UnsupportedObligation,
            },
            record::{harness_path, record},
            render,
            spec::{Argument, Cover, HarnessSpec, Init, LetBinding, ProofKind, Statement},
            typed_value::{
                AdmittedTypedValue, AdmittedTypedValueKind, DecimalRoundingMode,
                DecimalValueViewRefusal, TypedValueIdentity, TypedValueKindIdentity,
                TypedValueSlot, TypedValueViewRefusal, admit_typed_value, selected_views_work,
                validate_selected_views,
            },
        },
        identity::{
            KaniV2ClauseObligationHarness, ObligationKind, ScalarIntegerRepresentation,
            ScalarObligationArgument, SymbolicArgumentBounds, SymbolicBounds,
            V2_VALUE_CLAUSE_ASSERTION_MESSAGE, V2ClauseObligationIdentity, ValueClauseScope,
        },
        tractability::{IntegerDivisionProfile, IntegerRoute, OperationWidth, TractabilityDecider},
    },
    oracle::clause::{
        ClauseOracleInput, V2ClauseOracle, V2ClauseRefusal, generate_exact_value_clause_oracle,
        generate_native_value_clause_oracle, interval_bits,
    },
};
use filament_contract_model::{
    BoundedDomainForm, CheckedBindingNameKind, CheckedBodyLocationOrigin, CheckedCallable,
    CheckedMemberType, CheckedNodeId, CheckedNodeKind, CheckedOccurrence, CheckedOccurrenceRole,
    CheckedPackageV2, CheckedSemanticNodeV2, CheckedSourceMapEntry, CheckedTerm,
    CheckedTraversalBudgetError, CheckedTraversalFootprint, ContractSourceV1, ScalarTypeForm,
};
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use std::collections::BTreeMap;

const WORK: &str = "resolve value-clause source callable";
const SCOPE: &str = "The proof checks the expression for every assignment in the listed inclusive parameter ranges. It calls and certifies no user Rust implementation.";
const HARNESS: &str = "prove_value_clause";

pub(in crate::kani::generate) struct ValueClausePlan {
    declaration: CheckedNodeId,
    oracle: Option<V2ClauseOracle>,
    inputs: Vec<ClauseOracleInput>,
    typed_values: Vec<TypedValueIdentity>,
    metered: bool,
    exact_outcome: bool,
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

fn selected_operation_widths(
    selection: Option<&crate::core::native_integer::NativeIntegerSelection>,
) -> Vec<OperationWidth> {
    selection
        .into_iter()
        .flat_map(|selection| &selection.operations)
        .map(|step| {
            let division_family = matches!(
                step.operation_identity.as_str(),
                "filament.op.integer.div" | "filament.op.integer.rem" | "filament.op.integer.mod"
            );
            let bits = step
                .operands
                .iter()
                .filter_map(|operand| {
                    Some(interval_bits(
                        operand.lower.parse().ok()?,
                        operand.upper.parse().ok()?,
                    ))
                })
                .max();
            let divisor_constant = division_family
                .then(|| {
                    let divisor = step.operands.get(1)?;
                    Some(
                        divisor.lower.parse::<i128>().ok()?
                            == divisor.upper.parse::<i128>().ok()?,
                    )
                })
                .flatten();
            let division_profile = match step.operation_identity.as_str() {
                "filament.op.integer.div" | "filament.op.integer.rem" => step
                    .division_profile
                    .as_deref()
                    .and_then(|identity| {
                        filament_exact::DivisionProfile::ALL
                            .into_iter()
                            .find(|profile| profile.definition_identity() == identity)
                    })
                    .map(|profile| match profile {
                        filament_exact::DivisionProfile::Truncating => {
                            IntegerDivisionProfile::Truncating
                        }
                        filament_exact::DivisionProfile::Floor => IntegerDivisionProfile::Floor,
                        filament_exact::DivisionProfile::Euclidean => {
                            IntegerDivisionProfile::Euclidean
                        }
                    }),
                "filament.op.integer.mod" => Some(IntegerDivisionProfile::Euclidean),
                _ => None,
            };
            OperationWidth {
                operation_id: step.operation_identity.clone(),
                bits,
                divisor_constant,
                division_profile,
            }
        })
        .collect()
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

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn contains_decimal(term: &ClauseTerm) -> bool {
    match term {
        ClauseTerm::DecimalInput { .. } | ClauseTerm::DecimalOperation { .. } => true,
        ClauseTerm::Operation { arguments, .. } => arguments.iter().any(contains_decimal),
        ClauseTerm::IntegerDivision {
            dividend, divisor, ..
        } => contains_decimal(dividend) || contains_decimal(divisor),
        ClauseTerm::FunctionCall {
            body, arguments, ..
        } => contains_decimal(body) || arguments.iter().any(contains_decimal),
        ClauseTerm::Let { value, body, .. } => contains_decimal(value) || contains_decimal(body),
        ClauseTerm::If {
            condition,
            then,
            other,
        } => contains_decimal(condition) || contains_decimal(then) || contains_decimal(other),
        ClauseTerm::Case { arms, .. } => arms.iter().any(contains_decimal),
        ClauseTerm::Boolean(_)
        | ClauseTerm::Integer(_)
        | ClauseTerm::Input(_)
        | ClauseTerm::Enum { .. }
        | ClauseTerm::OptionValue { .. }
        | ClauseTerm::Binder { .. } => false,
    }
}

fn not_rendered(root: &CheckedNodeId) -> UnsupportedObligation {
    UnsupportedObligation::V2ValueClauseNotRendered {
        node_id: root.clone(),
    }
}

/// Authenticate the expression and exact occurrence before resolving its source callable.
fn check_form(
    view: &ClauseGraphView<'_>,
    root: &CheckedNodeId,
    role: &CheckedOccurrenceRole,
) -> Result<(), InvalidObligationItem> {
    let node = view.node(root).ok_or(InvalidObligationItem::UnknownNode)?;
    if !matches!(view.kind(root), Some(CheckedNodeKind::Expression(_))) {
        return Err(InvalidObligationItem::ValueClauseNotExpression);
    }
    let mut type_id = &node.semantic_type;
    if matches!(view.kind(type_id), Some(CheckedNodeKind::BoundedDomain(_))) {
        type_id = &view
            .node(type_id)
            .ok_or(InvalidObligationItem::ValueClauseNotBoolean)?
            .semantic_type;
    }
    if view.kind(type_id) != Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean)) {
        return Err(InvalidObligationItem::ValueClauseNotBoolean);
    }
    if !matches!(
        role,
        CheckedOccurrenceRole::Claim | CheckedOccurrenceRole::Declaration
    ) {
        return Err(InvalidObligationItem::ValueClauseOccurrenceMismatch);
    }
    Ok(())
}

const INDEX: &str = "index Kani value-clause owners";

// Both checked entry points retain one view and a source-owner index per package.
// The source map is keyed by node and occurrence. The declaration fallback is
// keyed by its referenced body, so payload/control roots need no sidecar row.
type OccurrenceKey<'a> = (&'a CheckedOccurrenceRole, u64);
type SourceEntries<'a> = BTreeMap<OccurrenceKey<'a>, &'a CheckedSourceMapEntry>;

pub(in crate::kani::generate) struct PackageLookup<'a> {
    view: ClauseGraphView<'a>,
    sources: BTreeMap<&'a CheckedNodeId, SourceEntries<'a>>,
    declarations: BTreeMap<&'a CheckedNodeId, Vec<&'a CheckedSourceMapEntry>>,
    owners: BTreeMap<(&'a CheckedNodeId, OccurrenceKey<'a>), Vec<&'a CheckedNodeId>>,
}

impl<'a> PackageLookup<'a> {
    pub(in crate::kani::generate) fn new(
        package: &'a CheckedPackageV2,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<Self, CheckedTraversalBudgetError> {
        let view = ClauseGraphView::try_new(package, || {
            index_entry::<(&CheckedNodeId, &CheckedSemanticNodeV2, CheckedNodeKind)>(context, index)
        })?;
        let mut lookup = Self {
            view,
            sources: BTreeMap::new(),
            declarations: BTreeMap::new(),
            owners: BTreeMap::new(),
        };
        for entry in package.source_map() {
            index_entry::<(&CheckedNodeId, OccurrenceKey<'_>, &CheckedSourceMapEntry)>(
                context, index,
            )?;
            lookup
                .sources
                .entry(&entry.node_id)
                .or_default()
                .insert((&entry.role, entry.ordinal), entry);
            if entry.role != CheckedOccurrenceRole::Declaration
                || !matches!(
                    lookup.view.kind(&entry.node_id),
                    Some(CheckedNodeKind::Function(_))
                )
            {
                continue;
            }
            let Some(CheckedTerm::Aggregate { members, .. }) = package.term(&entry.node_id) else {
                continue;
            };
            for member in members {
                context.charge(index, INDEX)?;
                let CheckedTerm::Binding { name, value, .. } = member else {
                    continue;
                };
                if name.kind() != CheckedBindingNameKind::Body {
                    continue;
                }
                if let Some(body) = reference(value) {
                    index_entry::<(&CheckedNodeId, &CheckedSourceMapEntry)>(context, index)?;
                    lookup.declarations.entry(body).or_default().push(entry);
                }
            }
        }
        for row in package
            .checked_term_data()
            .into_iter()
            .flat_map(|data| &data.body_locations)
        {
            index_entry::<(&CheckedNodeId, OccurrenceKey<'_>, &CheckedNodeId)>(context, index)?;
            let CheckedBodyLocationOrigin::FunctionBody { function, .. } = &row.location.origin;
            lookup
                .owners
                .entry((
                    &row.application,
                    (&row.occurrence.role, row.occurrence.ordinal),
                ))
                .or_default()
                .push(function);
        }
        Ok(lookup)
    }

    /// Authenticate the exact Boolean occurrence against the admitted source table.
    #[implements("FR-019-AC-55")]
    pub(in crate::kani::generate) fn select(
        &self,
        root: &CheckedNodeId,
        occurrence: &CheckedOccurrence,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<Result<&'a CheckedSourceMapEntry, InvalidObligationItem>, CheckedTraversalBudgetError>
    {
        context.charge(index, WORK)?;
        if let Err(refusal) = check_form(&self.view, root, &occurrence.role) {
            return Ok(Err(refusal));
        }
        // Admission already joined the source table to the graph's occurrence set.
        Ok(self
            .sources
            .get(root)
            .and_then(|entries| entries.get(&(&occurrence.role, occurrence.ordinal)))
            .copied()
            .ok_or(InvalidObligationItem::ValueClauseOccurrenceMismatch))
    }

    /// Join only the selected expression's source occurrences and possible owners.
    /// `source_callable` authenticates the declaration and its ordered parameters.
    fn callable(
        &self,
        source: &CheckedSourceMapEntry,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<Option<CheckedCallable>, CheckedTraversalBudgetError> {
        let root = &source.node_id;
        context.charge(index, WORK)?;
        let mut found = None;
        for declaration in self.declarations.get(root).into_iter().flatten() {
            context.charge(index, WORK)?;
            if contains_regions(declaration, source, context, index)?
                && !agree_on_owner(&mut found, &declaration.node_id)
            {
                return Ok(None);
            }
        }
        context.charge(index, WORK)?;
        let Some(entries) = self.sources.get(root) else {
            return Ok(None);
        };
        for ((role, ordinal), entry) in entries {
            context.charge(index, WORK)?;
            let is_selected = **role == source.role && *ordinal == source.ordinal;
            if !is_selected {
                if **role != CheckedOccurrenceRole::Expression {
                    continue;
                }
                context.work(
                    index,
                    WORK,
                    entry.regions.len().min(source.regions.len()) as u128,
                )?;
                if entry.regions != source.regions {
                    continue;
                }
            }
            for owner in self
                .owners
                .get(&(root, (*role, *ordinal)))
                .into_iter()
                .flatten()
            {
                context.charge(index, WORK)?;
                if !agree_on_owner(&mut found, owner) {
                    return Ok(None);
                }
            }
        }
        let Some(found) = found else {
            return Ok(None);
        };
        let work_limit = context.budget.work_limit() - context.budget.consumed().work;
        match self.view.package().source_callable(found, work_limit) {
            Ok(read) => {
                context.work(index, WORK, read.work().into())?;
                Ok(read
                    .callable()
                    .filter(|callable| callable.body == *root)
                    .cloned())
            }
            Err(refusal) => {
                context.work(index, WORK, refusal.work.into())?;
                Ok(None)
            }
        }
    }
}

fn index_entry<T>(
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<(), CheckedTraversalBudgetError> {
    context.index_entry(
        index,
        INDEX,
        CheckedTraversalFootprint {
            logical_units: 2,
            owned_bytes: std::mem::size_of::<T>() as u128,
        },
    )
}

fn contains_regions(
    declaration: &CheckedSourceMapEntry,
    source: &CheckedSourceMapEntry,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<bool, CheckedTraversalBudgetError> {
    for body in &source.regions {
        let mut contains = false;
        for region in &declaration.regions {
            context.charge(index, WORK)?;
            if body.source == region.source && region.start <= body.start && body.end <= region.end
            {
                contains = true;
                break;
            }
        }
        if !contains {
            return Ok(false);
        }
    }
    Ok(true)
}

fn agree_on_owner<'a>(found: &mut Option<&'a CheckedNodeId>, candidate: &'a CheckedNodeId) -> bool {
    *found.get_or_insert(candidate) == candidate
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
    } else if let Some(bounds) = decimal_bound(package, type_id) {
        bounds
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
        ClauseRefusal::RequiresBound(_) => not_rendered(root),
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
        ClauseRefusal::Function {
            function_name,
            reason,
        } => UnsupportedObligation::V2ClauseFunctionNotSupported {
            node_id: root.clone(),
            function_name,
            reason,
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
    let exact_outcome = contains_decimal(&expression_term);
    let generated = if exact_outcome {
        generate_exact_value_clause_oracle(root, condition)
    } else {
        generate_native_value_clause_oracle(root, condition)
    };
    let (oracle, metered) = generated.map_err(|refusal| match refusal {
        V2ClauseRefusal::NativeCapability { .. } => {
            UnsupportedObligation::NativeV2ClauseCapability { refusal }
        }
        V2ClauseRefusal::OperatorNotSupported { operation_identity } => {
            UnsupportedObligation::V2ClauseOperatorNotSupported {
                node_id: root.clone(),
                operation_identity,
            }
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
        inputs: oracle.descriptor.inputs.clone(),
        oracle: Some(oracle),
        typed_values: Vec::new(),
        metered,
        exact_outcome,
        machine_expression,
        arithmetic,
        union_members,
    })
}

/// Plan routed settlement through the same reader as generation.
pub(in crate::kani::generate) fn preflight(
    lookup: &PackageLookup<'_>,
    source: &CheckedSourceMapEntry,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Result<(), UnsupportedObligation>, CheckedTraversalBudgetError> {
    let root = &source.node_id;
    let Some(callable) = lookup.callable(source, context, index)? else {
        return Ok(Err(not_rendered(root)));
    };
    let filament_contract_model::CheckedCallableIdentity::Function(declaration) = callable.identity
    else {
        return Ok(Err(not_rendered(root)));
    };
    Ok(plan(&lookup.view, &declaration, root, &callable.parameters).map(|_| ()))
}

pub(in crate::kani::generate) fn lower(
    lookup: &PackageLookup<'_>,
    source: &CheckedSourceMapEntry,
    selected_declaration: &CheckedNodeId,
    selected_rule: SelectedCheckedRule<'_>,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Result<ValueClausePlan, ValueClauseRefusal>, KaniObligationError> {
    let root = &source.node_id;
    let Some(callable) = lookup
        .callable(source, context, index)
        .map_err(KaniObligationError::Stopped)?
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
    context
        .work(
            index,
            "authenticate selected typed value-clause views",
            selected_views_work(selected_rule.typed_values),
        )
        .map_err(KaniObligationError::Stopped)?;
    let values = match typed_value_parameters(
        &lookup.view,
        selected_rule,
        &declaration,
        &callable.parameters,
    ) {
        Ok(values) => values,
        Err(reason) => {
            return Ok(Err(ValueClauseRefusal::Unsupported(
                UnsupportedObligation::TypedValueView {
                    name: selected_rule.name.to_owned(),
                    occurrence: Box::new(selected_rule.occurrence.clone()),
                    reason,
                },
            )));
        }
    };
    let planned = if values
        .iter()
        .any(|value| matches!(value.kind(), AdmittedTypedValueKind::Enum(_)))
    {
        plan_enum_clause(
            &lookup.view,
            &declaration,
            root,
            &callable.parameters,
            &values,
        )
    } else {
        plan(&lookup.view, &declaration, root, &callable.parameters)
    };
    Ok(planned
        .and_then(|plan| {
            let operations = match &plan.oracle {
                Some(oracle) => selected_operation_widths(oracle.native_integer_selection.as_ref()),
                None => plan
                    .arithmetic
                    .iter()
                    .filter_map(|probe| {
                        let bits = probe
                            .operand_bounds
                            .iter()
                            .map(|(lower, upper)| interval_bits(*lower, *upper))
                            .max()?;
                        Some(OperationWidth {
                            operation_id: probe.operation_identity.clone(),
                            bits: Some(bits),
                            divisor_constant: None,
                            division_profile: None,
                        })
                    })
                    .collect(),
            };
            refuse_clause_features(
                root,
                &plan.inputs,
                operations,
                IntegerRoute::Native,
                decider,
            )?;
            Ok(ValueClausePlan {
                typed_values: values.iter().map(AdmittedTypedValue::identity).collect(),
                ..plan
            })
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

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn typed_value_parameters(
    view: &ClauseGraphView<'_>,
    rule: SelectedCheckedRule<'_>,
    declaration: &CheckedNodeId,
    parameters: &[CheckedNodeId],
) -> Result<Vec<AdmittedTypedValue>, TypedValueViewRefusal> {
    let package = view.package();
    validate_selected_views(rule.typed_values, package, rule.occurrence)?;
    let mut selected = Vec::new();
    for (position, parameter) in parameters.iter().enumerate() {
        let parameter_type = &view
            .node(parameter)
            .ok_or(TypedValueViewRefusal::SlotMismatch)?
            .semantic_type;
        let name = package
            .parameter_declaration(parameter)
            .map_err(|_| TypedValueViewRefusal::SlotMismatch)?
            .name
            .to_string();
        let enum_parameter = matches!(package.term(parameter_type), Some(CheckedTerm::NominalBody(body)) if body.enum_details().is_some())
            || package
                .model_variant_body(parameter_type)
                .is_some_and(|body| body.family() == "enum");
        let decimal_parameter = view.kind(parameter_type)
            == Some(CheckedNodeKind::BoundedDomain(
                BoundedDomainForm::DecimalRange,
            ));
        let slot = TypedValueSlot::Parameter {
            operation: declaration.clone(),
            position: u32::try_from(position).map_err(|_| TypedValueViewRefusal::SlotMismatch)?,
            name,
        };
        if !enum_parameter
            && !decimal_parameter
            && !rule
                .typed_values
                .iter()
                .any(|view| view.selection.slot == slot)
        {
            continue;
        }
        let member = if enum_parameter {
            CheckedMemberType::Variant(parameter_type.clone())
        } else if view.kind(parameter_type)
            == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean))
        {
            CheckedMemberType::Boolean
        } else if let Some((lower, upper)) = integer_bound(package, parameter_type) {
            CheckedMemberType::IntRange { lower, upper }
        } else if view.kind(parameter_type)
            == Some(CheckedNodeKind::BoundedDomain(
                BoundedDomainForm::DecimalRange,
            ))
        {
            decimal_member_type(package, parameter_type)
                .ok_or(TypedValueViewRefusal::KindNotLowered)?
        } else {
            return Err(TypedValueViewRefusal::KindNotLowered);
        };
        let admitted =
            admit_typed_value(rule.typed_values, package, rule.occurrence, &slot, &member)?;
        if decimal_parameter {
            let checked_rounding = decimal_type(package, parameter_type)
                .ok_or(TypedValueViewRefusal::KindNotLowered)?
                .rounding();
            let checked_rounding = decimal_rounding_mode(checked_rounding);
            match admitted.kind() {
                AdmittedTypedValueKind::Decimal { rounding, .. }
                    if *rounding == checked_rounding => {}
                AdmittedTypedValueKind::Decimal { rounding, .. } => {
                    return Err(TypedValueViewRefusal::Decimal(
                        DecimalValueViewRefusal::RoundingModeMismatch {
                            view: *rounding,
                            checked: checked_rounding,
                        },
                    ));
                }
                _ => return Err(TypedValueViewRefusal::KindMismatch),
            }
        }
        selected.push(admitted);
    }
    if selected.len() != rule.typed_values.len() {
        return Err(TypedValueViewRefusal::SlotMismatch);
    }
    Ok(selected)
}

fn decimal_rounding_mode(mode: filament_exact::RoundingMode) -> DecimalRoundingMode {
    match mode {
        filament_exact::RoundingMode::Exact => DecimalRoundingMode::Exact,
        filament_exact::RoundingMode::TowardZero => DecimalRoundingMode::TowardZero,
        filament_exact::RoundingMode::TowardPositive => DecimalRoundingMode::TowardPositive,
        filament_exact::RoundingMode::TowardNegative => DecimalRoundingMode::TowardNegative,
        filament_exact::RoundingMode::NearestEven => DecimalRoundingMode::NearestEven,
        filament_exact::RoundingMode::NearestAway => DecimalRoundingMode::NearestAway,
    }
}

#[implements("FR-015-AC-181")]
fn plan_enum_clause(
    view: &ClauseGraphView<'_>,
    declaration: &CheckedNodeId,
    root: &CheckedNodeId,
    parameters: &[CheckedNodeId],
    values: &[AdmittedTypedValue],
) -> Result<ValueClausePlan, UnsupportedObligation> {
    let enums = values
        .iter()
        .filter_map(|value| match (value.slot(), value.kind()) {
            (TypedValueSlot::Parameter { name, .. }, AdmittedTypedValueKind::Enum(domain)) => {
                Some((name.as_str(), domain.as_ref()))
            }
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let shapes = enums
        .values()
        .map(|domain| (domain.declaration().clone(), domain.shape().clone()))
        .collect();
    let condition = read_value_clause_with_enums(root, view, parameters, &shapes)
        .ok_or_else(|| not_rendered(root))?;
    let mut unions = BTreeMap::new();
    let mut inputs = Vec::new();
    for (index, parameter) in parameters.iter().enumerate() {
        let name = view
            .package()
            .parameter_declaration(parameter)
            .map_err(|_| not_rendered(root))?
            .name
            .to_string();
        let (boolean, lower, upper) = if let Some(domain) = enums.get(name.as_str()) {
            let (minimum, maximum) = domain.rank_bounds();
            (false, i128::from(minimum), i128::from(maximum))
        } else {
            let input = parameter_input(view, root, parameter, &mut unions)?;
            (input.boolean, input.lower, input.upper)
        };
        inputs.push(ClauseOracleInput {
            name: format!("parameter_{index}"),
            declared_name: name,
            state_field: None,
            boolean,
            decimal_type: None,
            lower,
            upper,
        });
    }
    let bindings = inputs
        .iter()
        .map(|input| NativeBinding {
            enumeration: enums.get(input.declared_name.as_str()).copied(),
            ..NativeBinding::parameter(&input.declared_name, &input.name)
        })
        .collect::<Vec<_>>();
    let mut arithmetic = Vec::new();
    let machine_expression =
        native_term(&condition.term, &bindings, &[], &mut arithmetic, &mut None)
            .and_then(NativeTerm::boolean)
            .ok_or_else(|| not_rendered(root))?;
    Ok(ValueClausePlan {
        declaration: declaration.clone(),
        inputs,
        oracle: None,
        metered: false,
        exact_outcome: false,
        machine_expression: Some(machine_expression),
        arithmetic,
        union_members: unions,
        typed_values: Vec::new(),
    })
}

pub(in crate::kani::generate) fn render_with_context(
    context: &mut GenerationContext<'_>,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredValueClause,
) -> Result<Result<KaniV2ClauseObligationHarness, UnsupportedObligation>, KaniObligationError> {
    let source_size = lowered.plan.oracle.as_ref().map_or_else(
        || {
            lowered
                .plan
                .machine_expression
                .as_ref()
                .map_or(0, String::len)
        },
        |oracle| oracle.source.len(),
    );
    let units =
        source_size.div_ceil(256) + lowered.plan.inputs.len() + lowered.plan.arithmetic.len();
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
    for input in &plan.inputs {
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
                init: Init::Expression(expression(if let Some(decimal) = &input.decimal_type {
                    if decimal.min_scale != decimal.max_scale {
                        return Err(UnsupportedObligation::RenderFailed);
                    }
                    format!(
                        "rt::Decimal::new(rt::Integer::from({}), {})",
                        input.name, decimal.max_scale
                    )
                } else if plan.exact_outcome {
                    format!("rt::Integer::from({})", input.name)
                } else {
                    format!("nx::NativeInteger::new(i128::from({}))", input.name)
                })?),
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
            if plan.exact_outcome {
                "matches!(clause_outcome, Ok(rt::Outcome::Completed(true)))"
            } else {
                "matches!(clause_outcome, Ok(true))"
            }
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
    let has_enum = plan.typed_values.iter().any(|value| {
        matches!(
            &value.kind,
            crate::kani::generate::typed_value::TypedValueKindIdentity::Enum(_),
        )
    });
    let spec = if has_enum {
        HarnessSpec::new_with_enum_comparisons(
            SCOPE.to_owned(),
            path,
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
    } else if use_oracle {
        HarnessSpec::new(
            SCOPE.to_owned(),
            path,
            plan.oracle
                .as_ref()
                .ok_or(UnsupportedObligation::RenderFailed)?
                .source
                .clone(),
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
    let argument_groups = plan
        .typed_values
        .iter()
        .filter(|value| matches!(value.kind, TypedValueKindIdentity::Enum(_)))
        .map(|value| {
            let slot = &value.selection.slot;
            let TypedValueSlot::Parameter { name, .. } = slot else {
                return Err(UnsupportedObligation::RenderFailed);
            };
            let draw = plan
                .inputs
                .iter()
                .find(|input| &input.declared_name == name)
                .map(|input| input.name.clone())
                .ok_or(UnsupportedObligation::RenderFailed)?;
            Ok(crate::kani::identity::V2ClauseArgumentGroup::Enum {
                slot: slot.clone(),
                draw,
            })
        })
        .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
    let identity = V2ClauseObligationIdentity {
        dependencies: Vec::new(),
        readiness: dependency_readiness(&[]),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: if plan.exact_outcome {
            ScalarIntegerRepresentation::General
        } else {
            ScalarIntegerRepresentation::Native
        },
        native_integer_selection: plan
            .oracle
            .as_ref()
            .and_then(|oracle| oracle.native_integer_selection.clone()),
        typed_values: plan.typed_values.clone(),
        ceilings: request.ceilings,
        package: package.clone(),
        clause: occurrence.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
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
        argument_groups,
        boolean_draws: if has_enum {
            plan.inputs
                .iter()
                .filter(|input| input.boolean)
                .map(|input| input.name.clone())
                .collect()
        } else {
            Vec::new()
        },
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
    use crate::kani::tractability::{
        ClauseFeatures, Decision, GENERATOR_VERSION, IntegerRoute, KERNEL_VERSION,
        TractabilityTable,
    };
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

    fn selected_division(
        divisor: (i128, i128),
        profile: filament_exact::DivisionProfile,
    ) -> crate::core::native_integer::NativeIntegerSelection {
        use crate::core::native_integer::{
            NativeIntegerCapacityPolicy, NativeIntegerIntervalDecision,
            NativeIntegerOperationDecision, NativeIntegerSelection,
        };

        NativeIntegerSelection {
            policy: NativeIntegerCapacityPolicy::Signed32MultiplyV1,
            operations: vec![NativeIntegerOperationDecision {
                node_id: serde_json::from_value(serde_json::json!({
                    "package": "value-clause-division-test",
                    "path": ["division"],
                    "ordinal": 0,
                }))
                .expect("checked operation identity"),
                step: 0,
                operation_identity: "filament.op.integer.div".to_owned(),
                operands: [(-32_768, 32_767), divisor]
                    .into_iter()
                    .map(|(lower, upper)| NativeIntegerIntervalDecision {
                        lower: lower.to_string(),
                        upper: upper.to_string(),
                    })
                    .collect(),
                capacity: None,
                semantic_domain: None,
                division_profile: Some(profile.definition_identity().to_owned()),
            }],
        }
    }

    #[trace("TC-070", "FR-056-AC-15")]
    #[test]
    fn value_clause_selection_preserves_division_shape_and_profile_for_refusal() {
        let table_row: crate::kani::tractability::TractabilityRow =
            serde_json::from_value(serde_json::json!({
                "operation_ids": ["filament.op.integer.div"],
                "route": "native",
                "divisor_constant": false,
                "division_profile": "floor",
                "max_operand_bits": 16,
                "collection_bound": null,
                "verdict": "not_tractable",
                "wall_seconds": 600,
                "peak_bytes": 1,
                "generator_version": GENERATOR_VERSION,
                "kernel_version": KERNEL_VERSION,
            }))
            .expect("current variable-floor refusal row");
        let table = TractabilityTable::from_rows(vec![table_row]);
        let decision = |selection| {
            let features = ClauseFeatures::new(
                IntegerRoute::Native,
                selected_operation_widths(Some(&selection)),
                Vec::new(),
                None,
            );
            features.operations[0].clone()
        };

        let variable_floor = decision(selected_division(
            (-2, 3),
            filament_exact::DivisionProfile::Floor,
        ));
        assert_eq!(variable_floor.bits, Some(16));
        assert_eq!(variable_floor.divisor_constant, Some(false));
        assert_eq!(
            variable_floor.division_profile,
            Some(IntegerDivisionProfile::Floor)
        );
        assert!(matches!(
            table.decide(&ClauseFeatures::new(
                IntegerRoute::Native,
                vec![variable_floor],
                Vec::new(),
                None,
            )),
            Decision::Refuse { .. }
        ));

        let constant_floor = decision(selected_division(
            (2, 2),
            filament_exact::DivisionProfile::Floor,
        ));
        assert_eq!(constant_floor.divisor_constant, Some(true));
        assert_eq!(
            constant_floor.division_profile,
            Some(IntegerDivisionProfile::Floor)
        );
        assert_eq!(
            table.decide(&ClauseFeatures::new(
                IntegerRoute::Native,
                vec![constant_floor],
                Vec::new(),
                None,
            )),
            Decision::Run,
            "a variable-divisor row does not refuse a known constant divisor"
        );

        let variable_truncating = decision(selected_division(
            (-2, 3),
            filament_exact::DivisionProfile::Truncating,
        ));
        assert_eq!(variable_truncating.divisor_constant, Some(false));
        assert_eq!(
            variable_truncating.division_profile,
            Some(IntegerDivisionProfile::Truncating)
        );
        assert_eq!(
            table.decide(&ClauseFeatures::new(
                IntegerRoute::Native,
                vec![variable_truncating],
                Vec::new(),
                None,
            )),
            Decision::Run,
            "a floor-profile row does not refuse a known truncating profile"
        );
    }
}
