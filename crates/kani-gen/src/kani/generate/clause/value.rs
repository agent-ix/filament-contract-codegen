//! Bounded Boolean clauses over source callable parameters.

use super::{
    append_arithmetic_probes, binding, expression, native_expected_expression, native_term,
    refuse_clause_features, unsupported_condition_operator, ArithmeticProbe, ClauseRefusal,
    NativeBinding, NativeTerm,
};
use crate::{
    core::{
        canonical::{content_digest, preimage_value},
        ir::checked_term::reference,
        ir::clause::{
            decimal_clause_parameter, integer_bound, read_value_clause, union_members,
            ClauseGraphView, ClauseInput, ClauseInputSide, ClauseLeaf, ClauseTerm,
        },
        physical_layout::{Domain, LayoutError, PhysicalSlots},
        proof_material::{
            prepare, Invocation, KaniMaterial, MaterialError, MemberOrigin, Occurrence,
            ProofRefusal, RuleKind, SourceNominalBindings, SourceReadTypes, SourceSelection,
        },
        requirement::RequirementOccurrence,
    },
    kani::{
        abi::{KaniPrimitiveType, KaniSolver, SCALAR_HARNESS_LIMITS},
        census::{dependency_readiness, ProofExecutionState},
        generate::{
            checked_program::KaniProgramEmitter,
            checked_rule::{CheckedProgramLoan, CheckedRuleInputs, SelectedCheckedRule},
            context::GenerationContext,
            outcome::{
                InvalidObligationItem, KaniObligationError, KaniObligationRequest, ObligationItem,
                UnsupportedObligation,
            },
            record::{harness_path, record},
            render,
            spec::{Argument, Cover, HarnessSpec, Init, LetBinding, ProofKind, Statement},
        },
        identity::{
            KaniV2ClauseObligationHarness, ObligationKind, ScalarIntegerRepresentation,
            ScalarObligationArgument, SymbolicArgumentBounds, SymbolicBounds,
            V2ClauseObligationIdentity, ValueClauseDecimalParameter, ValueClauseScope,
            V2_VALUE_CLAUSE_ASSERTION_MESSAGE,
        },
        tractability::{IntegerDivisionProfile, IntegerRoute, OperationWidth, TractabilityDecider},
    },
    oracle::clause::{
        generate_native_value_clause_oracle, interval_bits, V2ClauseOracle, V2ClauseRefusal,
    },
};
use filament_contract_model::CheckedCallableBoundedError;
use filament_contract_model::{
    BoundedDomainForm, CheckedBindingNameKind, CheckedBodyLocationOrigin, CheckedCallable,
    CheckedNodeId, CheckedNodeKind, CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageV2,
    CheckedSemanticNodeV2, CheckedSourceMapEntry, CheckedTerm, ContractSourceV1, ScalarTypeForm,
    Stop,
};
use fsl_package::proof::{ProofSelectionRefusal, ProofSource, ProofTarget};
use fsl_package::ObligationIdentity;
use fsl_proof_ir::term::Bounds as ProofBounds;
use fsl_proof_ir::transport::TransportError;
use ix_trace_rs::implements;
use std::collections::BTreeMap;

const WORK: &str = "resolve value-clause source callable";
pub(in crate::kani::generate) const SCOPE: &str = "The proof checks the expression for every assignment in the listed inclusive parameter ranges. It calls and certifies no user Rust implementation.";
const HARNESS: &str = "prove_value_clause";

pub(in crate::kani::generate) struct ValueClausePlan {
    declaration: CheckedNodeId,
    oracle: V2ClauseOracle,
    scalar_draws: Option<PhysicalSlots>,
    machine_expression: Option<String>,
    arithmetic: Vec<ArithmeticProbe>,
    union_members: BTreeMap<String, Vec<String>>,
    decimal_parameters: Vec<ValueClauseDecimalParameter>,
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
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<Self, Stop> {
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
                context.poll_cancellation(index, INDEX)?;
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
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<Result<&'a CheckedSourceMapEntry, InvalidObligationItem>, Stop> {
        context.poll_cancellation(index, WORK)?;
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
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<Option<CheckedCallable>, Stop> {
        let root = &source.node_id;
        context.poll_cancellation(index, WORK)?;
        let mut found = None;
        for declaration in self.declarations.get(root).into_iter().flatten() {
            context.poll_cancellation(index, WORK)?;
            if contains_regions(declaration, source, context, index)?
                && !agree_on_owner(&mut found, &declaration.node_id)
            {
                return Ok(None);
            }
        }
        context.poll_cancellation(index, WORK)?;
        let Some(entries) = self.sources.get(root) else {
            return Ok(None);
        };
        for ((role, ordinal), entry) in entries {
            context.poll_cancellation(index, WORK)?;
            let is_selected = **role == source.role && *ordinal == source.ordinal;
            if !is_selected {
                if **role != CheckedOccurrenceRole::Expression {
                    continue;
                }
                context.poll_cancellation(index, WORK)?;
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
                context.poll_cancellation(index, WORK)?;
                if !agree_on_owner(&mut found, owner) {
                    return Ok(None);
                }
            }
        }
        let Some(found) = found else {
            return Ok(None);
        };
        match self.view.package().source_callable_bounded(
            found,
            context.bounds(),
            context.storage(),
        ) {
            Ok(read) => Ok(read
                .callable()
                .filter(|callable| callable.body == *root)
                .cloned()),
            Err(CheckedCallableBoundedError::Refused(_)) => Ok(None),
            Err(CheckedCallableBoundedError::Stopped(stop)) => Err(stop),
        }
    }
}

fn index_entry<T>(context: &mut GenerationContext, index: usize) -> Result<(), Stop> {
    context.index_entry(index, INDEX, std::mem::size_of::<T>() as u128)
}

fn contains_regions(
    declaration: &CheckedSourceMapEntry,
    source: &CheckedSourceMapEntry,
    context: &mut GenerationContext,
    index: usize,
) -> Result<bool, Stop> {
    for body in &source.regions {
        let mut contains = false;
        for region in &declaration.regions {
            context.poll_cancellation(index, WORK)?;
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

fn operator_refusal(
    root: &CheckedNodeId,
    refusal: ClauseRefusal,
) -> Result<UnsupportedObligation, ValueClauseReadError> {
    match refusal {
        ClauseRefusal::RequiresBound(_) => Ok(not_rendered(root)),
        ClauseRefusal::Stopped(stop) => Err(ValueClauseReadError::Stopped(stop)),
        ClauseRefusal::Operator {
            operation_identity,
            node: operator_node_id,
        } => Ok(UnsupportedObligation::V2ClauseOperatorNotSupported {
            node_id: root.clone(),
            operator_node_id,
            operation_identity,
        }),
        ClauseRefusal::Control {
            reason,
            operation_identity,
            node,
        } => Ok(UnsupportedObligation::V2ClauseControlNotSupported {
            node_id: root.clone(),
            control_node_id: node.unwrap_or_else(|| root.clone()),
            operation_identity,
            reason,
        }),
        ClauseRefusal::Option {
            reason,
            detail,
            node,
        } => Ok(UnsupportedObligation::OptionNotLowered {
            node_id: root.clone(),
            option_node_id: node.unwrap_or_else(|| root.clone()),
            reason,
            detail,
        }),
        ClauseRefusal::Function {
            function_name,
            reason,
        } => Ok(UnsupportedObligation::V2ClauseFunctionNotSupported {
            node_id: root.clone(),
            function_name,
            reason,
        }),
    }
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
enum ValueClauseReadError {
    Stopped(filament_exact::Stop),
    Unsupported(UnsupportedObligation),
}

impl From<UnsupportedObligation> for ValueClauseReadError {
    fn from(value: UnsupportedObligation) -> Self {
        Self::Unsupported(value)
    }
}

fn plan(
    view: &ClauseGraphView<'_>,
    declaration: &CheckedNodeId,
    root: &CheckedNodeId,
    parameters: &[CheckedNodeId],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ValueClausePlan, ValueClauseReadError> {
    let term = view
        .package()
        .term(root)
        .ok_or_else(|| not_rendered(root))?;
    if let Some(refusal) =
        unsupported_condition_operator(view, term, Some(root), parameters, true, bounds, storage)
    {
        return match operator_refusal(root, refusal) {
            Ok(refusal) => Err(ValueClauseReadError::Unsupported(refusal)),
            Err(error) => Err(error.into()),
        };
    }
    let mut union_members = BTreeMap::new();
    let mut inputs = Vec::new();
    let mut decimals = Vec::new();
    for parameter in parameters {
        bounds.poll().map_err(ValueClauseReadError::Stopped)?;
        let decimal = view
            .node(parameter)
            .and_then(|node| decimal_clause_parameter(view.package(), node));
        if let Some((words, domain)) = decimal {
            decimals.push((parameter, domain, inputs.len()));
            inputs.extend(words);
        } else {
            inputs.push(parameter_input(view, root, parameter, &mut union_members)?);
        }
    }
    let mut condition = read_value_clause(root, view, parameters, bounds, storage)
        .map_err(ValueClauseReadError::Stopped)?
        .ok_or_else(|| not_rendered(root))?;
    if condition.inputs.iter().any(|read| !inputs.contains(read)) {
        return Err(ValueClauseReadError::from(not_rendered(root)));
    }
    condition.inputs = inputs;
    let expression_term = condition.term.clone();
    let oracle =
        generate_native_value_clause_oracle(root, condition).map_err(|refusal| match refusal {
            V2ClauseRefusal::NativeCapability { .. } => {
                UnsupportedObligation::NativeV2ClauseCapability { refusal }
            }
            V2ClauseRefusal::OperatorNotSupported { operation_identity } => {
                UnsupportedObligation::V2ClauseOperatorNotSupported {
                    node_id: root.clone(),
                    operator_node_id: None,
                    operation_identity,
                }
            }
            _ => not_rendered(root),
        })?;
    let decimal_parameters = decimals
        .into_iter()
        .map(|(parameter, domain, position)| {
            let bindings = oracle
                .descriptor
                .inputs
                .get(position..position + 2)
                .ok_or_else(|| not_rendered(root))?;
            let [low, high] = bindings else {
                return Err(not_rendered(root));
            };
            let declared = view
                .package()
                .parameter_declaration(parameter)
                .map_err(|_| not_rendered(root))?;
            let parameter_name = declared.name.into_string();
            if low.declared_name != parameter_name || high.declared_name != parameter_name {
                return Err(not_rendered(root));
            }
            Ok(ValueClauseDecimalParameter {
                parameter: parameter.clone(),
                parameter_name,
                coefficient_min: domain.coefficient_min,
                coefficient_max: domain.coefficient_max,
                scale: domain.scale_min,
                coefficient_words: [low.name.clone(), high.name.clone()],
            })
        })
        .collect::<Result<_, _>>()?;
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
        scalar_draws: None,
        machine_expression,
        arithmetic,
        union_members,
        decimal_parameters,
    })
}

/// Plan routed settlement through the same reader as generation.
pub(in crate::kani::generate) fn preflight(
    lookup: &PackageLookup<'_>,
    source: &CheckedSourceMapEntry,
    context: &mut GenerationContext,
    index: usize,
) -> Result<Result<(), UnsupportedObligation>, Stop> {
    let root = &source.node_id;
    let Some(callable) = lookup.callable(source, context, index)? else {
        return Ok(Err(not_rendered(root)));
    };
    let filament_contract_model::CheckedCallableIdentity::Function(declaration) = callable.identity
    else {
        return Ok(Err(not_rendered(root)));
    };
    match plan(
        &lookup.view,
        &declaration,
        root,
        &callable.parameters,
        context.bounds(),
        context.storage(),
    ) {
        Ok(_) => Ok(Ok(())),
        Err(ValueClauseReadError::Stopped(stop)) => Err(stop),
        Err(ValueClauseReadError::Unsupported(refusal)) => Ok(Err(refusal)),
    }
}

pub(in crate::kani::generate) fn lower(
    lookup: &PackageLookup<'_>,
    source: &CheckedSourceMapEntry,
    selected_declaration: &CheckedNodeId,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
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
    let plan = match plan(
        &lookup.view,
        &declaration,
        root,
        &callable.parameters,
        context.bounds(),
        context.storage(),
    ) {
        Ok(plan) => plan,
        Err(ValueClauseReadError::Stopped(stop)) => {
            return Err(KaniObligationError::Stopped(stop));
        }
        Err(ValueClauseReadError::Unsupported(refusal)) => {
            return Ok(Err(ValueClauseRefusal::Unsupported(refusal)));
        }
    };
    let operations = selected_operation_widths(plan.oracle.native_integer_selection.as_ref());
    Ok(refuse_clause_features(
        root,
        &plan.oracle,
        operations,
        IntegerRoute::Native,
        decider,
    )
    .map(|()| plan)
    .map_err(ValueClauseRefusal::Unsupported))
}

impl ValueClausePlan {
    pub(in crate::kani::generate) fn bind(
        self,
        occurrence: &RequirementOccurrence,
        package: ContractSourceV1,
        obligation: &ObligationIdentity,
    ) -> Result<LoweredValueClause, UnsupportedObligation> {
        let module = module(&package, occurrence, &self.declaration)?;
        Ok(LoweredValueClause {
            plan: self,
            occurrence: occurrence.clone(),
            package,
            obligation: obligation.clone(),
            module,
        })
    }
}

fn module(
    package: &ContractSourceV1,
    occurrence: &RequirementOccurrence,
    declaration: &CheckedNodeId,
) -> Result<String, UnsupportedObligation> {
    let preimage = preimage_value(&(package, occurrence, declaration))
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let digest = content_digest(&preimage).map_err(|_| UnsupportedObligation::RenderFailed)?;
    let suffix = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(format!("kob_value_clause_{suffix}"))
}

pub(in crate::kani::generate) fn render_checked_program(
    context: &mut GenerationContext,
    index: usize,
    request: &KaniObligationRequest<'_>,
) -> Result<Result<KaniV2ClauseObligationHarness, UnsupportedObligation>, KaniObligationError> {
    let Some(ObligationItem::BoundCheckedRule {
        rule,
        inputs:
            CheckedRuleInputs::ValueClause {
                declaration,
                obligation,
                proof: Some(proof),
            },
    }) = request.items.get(index)
    else {
        return Ok(Err(UnsupportedObligation::RenderFailed));
    };
    context
        .poll_cancellation(index, "render checked value-clause program")
        .map_err(KaniObligationError::Stopped)?;
    let package = ContractSourceV1 {
        name: rule.package.name().into(),
        lock: rule.package.lock().clone(),
    };
    let path = match module(&package, rule.occurrence, declaration)
        .and_then(|name| harness_path(&name, HARNESS))
    {
        Ok(path) => path,
        Err(refusal) => return Ok(Err(refusal)),
    };
    match emit_checked_program(*rule, *proof, declaration, obligation, request, path) {
        Ok(harness) => Ok(Ok(harness)),
        Err(ProgramRefusal::Stopped(stop)) => Err(KaniObligationError::Stopped(stop)),
        Err(ProgramRefusal::Ineligible) => Ok(Err(UnsupportedObligation::CheckedRule {
            kind: rule.kind,
            name: rule.name.to_owned(),
            occurrence: Box::new(rule.occurrence.clone()),
        })),
    }
}

enum ProgramRefusal {
    Stopped(Stop),
    Ineligible,
}

impl From<ProofRefusal<'_>> for ProgramRefusal {
    fn from(refusal: ProofRefusal<'_>) -> Self {
        match refusal {
            ProofRefusal::Stopped(stop) => Self::Stopped(stop),
            ProofRefusal::Admission(_) => Self::Ineligible,
        }
    }
}

impl From<MaterialError<'_>> for ProgramRefusal {
    fn from(error: MaterialError<'_>) -> Self {
        match error {
            MaterialError::Proof(refusal) => refusal.into(),
            MaterialError::Layout(LayoutError::Stopped(stop))
            | MaterialError::SiteLayout {
                cause: LayoutError::Stopped(stop),
                ..
            }
            | MaterialError::Transport(TransportError::Stopped(stop)) => Self::Stopped(stop),
            _ => Self::Ineligible,
        }
    }
}

fn emit_checked_program(
    rule: SelectedCheckedRule<'_>,
    proof: CheckedProgramLoan<'_>,
    selected_declaration: &CheckedNodeId,
    obligation: &ObligationIdentity,
    request: &KaniObligationRequest<'_>,
    path: crate::core::identity::HarnessPath,
) -> Result<KaniV2ClauseObligationHarness, ProgramRefusal> {
    let (bounds, storage) = proof.owner;
    let selected = proof.original.original();
    if !std::ptr::eq(selected.package(), rule.package)
        || selected.site().role != rule.occurrence.role
        || selected.site().ordinal != rule.occurrence.ordinal
    {
        return Err(ProgramRefusal::Ineligible);
    }
    let target = proof
        .original
        .target(bounds, storage)
        .map_err(|error| match error {
            ProofSelectionRefusal::Stopped(stop) => ProgramRefusal::Stopped(stop),
            _ => ProgramRefusal::Ineligible,
        })?;
    let ProofTarget::Rule {
        kind: RuleKind::Value,
        call: None,
        ..
    } = target
    else {
        return Err(ProgramRefusal::Ineligible);
    };
    let ProofSource::Function(declaration) = proof.original.source() else {
        return Err(ProgramRefusal::Ineligible);
    };
    let declaration_key = rule.package.structural_key(&declaration.node_id);
    if declaration_key.is_none()
        || declaration_key != rule.package.structural_key(selected_declaration)
    {
        return Err(ProgramRefusal::Ineligible);
    }
    let mut sites = declaration
        .occurrences
        .iter()
        .filter(|site| site.role == filament_contract_model::CheckedOccurrenceRole::Declaration);
    let site = sites.next().ok_or(ProgramRefusal::Ineligible)?;
    if sites.next().is_some() {
        return Err(ProgramRefusal::Ineligible);
    }
    let original = Occurrence::from_checked(rule.package, &declaration.node_id, site)
        .ok_or(ProgramRefusal::Ineligible)?;
    let bindings = SourceNominalBindings::admit(original, proof.identities, bounds, storage)?;
    let views = bindings.views().map_err(ProgramRefusal::Stopped)?;
    let declarations = views.declarations();
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None)
        .map_err(|_| ProgramRefusal::Ineligible)?;
    let invocation = Invocation::<(), ()>::InputsOnly;
    let types = SourceReadTypes::project(
        SourceSelection {
            origin: MemberOrigin::Function(original),
            original,
            rule: RuleKind::Value,
            scope: &scope,
            invocation: &invocation,
        },
        &declarations,
        bounds,
        storage,
    )?;
    let member = types.member()?;
    let prepared = prepare(&member, bounds, storage)?;
    let material = KaniMaterial::admit(&prepared)?;
    let goal = material
        .program()
        .goals()
        .next()
        .ok_or(ProgramRefusal::Ineligible)?;
    KaniProgramEmitter::new(goal.evidence(), path, request.unwind, KaniSolver::Cadical)
        .emit_harness(
            &material,
            proof.original,
            obligation.clone(),
            request.ceilings,
        )
        .map_err(Into::into)
}

pub(in crate::kani::generate) fn render_with_context(
    context: &mut GenerationContext,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredValueClause,
) -> Result<Result<KaniV2ClauseObligationHarness, UnsupportedObligation>, KaniObligationError> {
    context
        .poll_cancellation(index, "render value-clause proof")
        .map_err(KaniObligationError::Stopped)?;
    context.render(index, "render value-clause proof", || {
        render_proof(request, lowered)
    })
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1", "FR-060-AC-7")]
fn decimal_draw_range(
    plan: &ValueClausePlan,
    decimal: &ValueClauseDecimalParameter,
) -> Result<(i128, i128), UnsupportedObligation> {
    let refused = || UnsupportedObligation::RenderFailed;
    let Some(draws) = &plan.scalar_draws else {
        return Ok((
            decimal.coefficient_min.parse().map_err(|_| refused())?,
            decimal.coefficient_max.parse().map_err(|_| refused())?,
        ));
    };
    let [low_name, high_name] = &decimal.coefficient_words;
    let inputs = &plan.oracle.descriptor.inputs;
    let high = inputs
        .iter()
        .position(|input| &input.name == high_name)
        .ok_or_else(refused)?;
    let Domain::SignedHigh {
        low,
        minimum,
        maximum,
    } = draws.lanes().get(high).ok_or_else(refused)?.domain
    else {
        return Err(refused());
    };
    if inputs.get(low).is_none_or(|input| &input.name != low_name) {
        return Err(refused());
    }
    Ok((minimum, maximum))
}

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
    let mut decimal_guards = Vec::new();
    let mut boolean_draws = Vec::new();
    for (position, input) in plan.oracle.descriptor.inputs.iter().enumerate() {
        let legacy_domain = if input.boolean {
            Domain::Boolean
        } else {
            Domain::Signed {
                minimum: i64::try_from(input.lower)
                    .map_err(|_| UnsupportedObligation::RenderFailed)?,
                maximum: i64::try_from(input.upper)
                    .map_err(|_| UnsupportedObligation::RenderFailed)?,
            }
        };
        let domain = match &plan.scalar_draws {
            Some(draws) => {
                draws
                    .lanes()
                    .get(position)
                    .ok_or(UnsupportedObligation::RenderFailed)?
                    .domain
            }
            None => legacy_domain,
        };
        let (ty, minimum, maximum) = match domain {
            Domain::Boolean => (KaniPrimitiveType::Boolean, 0, 1),
            Domain::Signed { minimum, maximum } => (KaniPrimitiveType::I64, minimum, maximum),
            Domain::Unsigned {
                minimum: 0,
                maximum: u64::MAX,
            }
            | Domain::SignedHigh { .. } => (KaniPrimitiveType::I64, i64::MIN, i64::MAX),
            _ => return Err(UnsupportedObligation::RenderFailed),
        };
        let boolean = ty == KaniPrimitiveType::Boolean;
        if boolean {
            boolean_draws.push(input.name.clone());
        }
        let mut then = Vec::new();
        if !boolean {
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
        if use_oracle && !boolean {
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
            domain: (i128::from(minimum), i128::from(maximum)),
            then,
        });
        arguments.push(ScalarObligationArgument {
            identifier: input.name.clone(),
            minimum,
            maximum,
        });
        if !plan
            .decimal_parameters
            .iter()
            .any(|decimal| decimal.coefficient_words.contains(&input.name))
        {
            parameters.push(SymbolicArgumentBounds {
                identifier: input.declared_name.clone(),
                bounds: if boolean {
                    SymbolicBounds::Boolean
                } else {
                    SymbolicBounds::Integer { minimum, maximum }
                },
            });
        }
        if use_oracle {
            oracle_arguments.push(if boolean {
                Argument::Value(input.name.clone())
            } else {
                Argument::Borrow(input.name.clone())
            });
        }
    }
    for (index, decimal) in plan.decimal_parameters.iter().enumerate() {
        use crate::core::{physical_layout::Signed128, rust_literal::i128_literal};
        let [low, high] = &decimal.coefficient_words;
        // For oracle inputs the I64 draws have already been wrapped in NativeInteger.
        let value = Signed128::rust_join(&format!("{low}.value()"), &format!("{high}.value()"));
        let (minimum, maximum) = decimal_draw_range(plan, decimal)?;
        let (minimum, maximum) = (i128_literal(minimum), i128_literal(maximum));
        let guard = format!("decimal_domain_{index}");
        body.push(binding(
            &guard,
            Init::Expression(expression(format!(
                "({value}) >= {minimum} && ({value}) <= {maximum}"
            ))?),
            false,
        ));
        decimal_guards.push(guard.clone());
        reachable.push(guard);
    }
    for guard in decimal_guards {
        body.push(Statement::Assume {
            condition: expression(guard)?,
        });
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
        body.push(binding(
            "execution_owner",
            Init::ExecutionOwner {
                limits: SCALAR_HARNESS_LIMITS,
                storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
            },
            false,
        ));
        oracle_arguments.push(Argument::BorrowTupleField {
            base: "execution_owner".to_owned(),
            index: 0,
        });
        oracle_arguments.push(Argument::BorrowTupleField {
            base: "execution_owner".to_owned(),
            index: 1,
        });
        body.push(Statement::Call {
            result: "clause_outcome".to_owned(),
            callee: "oracle_clause".to_owned(),
            args: oracle_arguments,
        });
        "matches!(clause_outcome, Ok(true))"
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
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: Some(ValueClauseScope {
            declaration: plan.declaration.clone(),
            occurrence: occurrence.clone(),
            parameters,
            decimal_parameters: plan.decimal_parameters.clone(),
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
        argument_groups: Vec::new(),
        boolean_draws,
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
        ClauseFeatures, Decision, IntegerRoute, TractabilityTable, GENERATOR_VERSION,
        KERNEL_VERSION,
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
