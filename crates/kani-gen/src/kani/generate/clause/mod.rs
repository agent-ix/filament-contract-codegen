//! Bounded harnesses for admitted V2 scalar clauses (FR-015).

mod division;
pub(super) mod invariant;
mod link;
pub(super) mod preservation;
mod union;
pub(super) mod value;
mod value_decimal;

#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../../tests/state_frame_support/model.rs"]
mod model;
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../../tests/state_frame_support/native_twin.rs"]
mod native_twin;

use filament_contract_model::{
    ApplicationOperator, CheckedMemberType, CheckedModelOperationsBounded, CheckedNodeId,
    CheckedNodeKind, CheckedOperationMember, CheckedOperationParameter,
    CheckedOperationReadBoundedError, CheckedPackageV2, CheckedTerm, CompositeTypeForm,
    ContractSourceV1, FunctionForm, LiteralKind, ScalarTypeForm,
};
use filament_exact::Stop;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;

use crate::kani::tractability::{
    ClauseFeatures, Decision, InputBound, IntegerDivisionProfile, IntegerRoute, OperationWidth,
    TractabilityDecider,
};
use crate::{
    core::ir::{
        checked_term::{application, bound_members, literal, reference},
        clause::{
            option_payload, option_payload_in, option_shape, read_clause, union_members,
            union_payload_scalar, ClauseCondition, ClauseGraphView, ClauseInput, ClauseInputSide,
            ClauseLeaf, ClauseTerm, OptionLeaf, OptionShape, TuplePosition, TupleShape,
            CONTROL_CASE, CONTROL_IF, CONTROL_LET, OPTION_PRESENT, OPTION_VALUE,
        },
    },
    kani::{
        abi::{KaniPrimitiveType, KaniSolver},
        census::{dependency_readiness, ProofDependencyEdge, ProofExecutionState},
        generate::{
            outcome::{
                node_label, KaniObligationRequest, OptionNotLoweredReason, UnsupportedObligation,
                V2ClauseControlReason, V2ClauseFunctionRefusalReason,
            },
            record::{harness_path, record},
            render,
            spec::{
                Argument, Cover, ExprText, HarnessShape, HarnessSpec, Init, LetBinding, LetType,
                ProofKind, Statement,
            },
        },
        identity::{
            KaniV2ClauseObligationHarness, ObligationKind, ScalarObligationArgument,
            SymbolicBounds, V2ClauseArgumentGroup, V2ClauseObligationClaim,
            V2ClauseObligationIdentity, V2ClauseParameter, V2ClauseRead, V2ClauseSelection,
            V2ClauseStateField, V2ClauseUnionPayloadComponent, V2ClauseUnionPayloadMember,
            V2_INVARIANT_ASSERTION_MESSAGE,
        },
    },
    oracle::clause::{
        admitted_literal_narrow, clause_operation_features,
        generate_v2_clause_native_oracle_with_view, generate_v2_clause_oracle_with_view,
        V2ClauseOracle,
    },
};

pub(in crate::kani::generate) struct LoweredV2Clause {
    dependencies: Vec<ProofDependencyEdge>,
    /// Canonical full identity used to derive the bounded module symbol.
    pub(super) module_identity: serde_json::Value,
    pub(super) package: ContractSourceV1,
    pub(super) node_id: CheckedNodeId,
    pub(super) node_label: String,
    kind: ObligationKind,
    oracle: V2ClauseOracle,
    native_integer: bool,
    native_expectation: Option<String>,
    argument_groups: Vec<V2ClauseArgumentGroup>,
    result_union: Option<V2ClauseArgumentGroup>,
    function_helpers: String,
    function_unwind: Option<u32>,
    arithmetic: Vec<ArithmeticProbe>,
    symbolic_name: Option<String>,
    result_postcondition: Option<ResultPostcondition>,
    state_postcondition: Option<StatePostcondition>,
    obligation: ObligationIdentity,
    linked: Option<link::LinkedClause>,
    preservation: Option<preservation::Preservation>,
    pub(super) link_refusal: Option<LinkedClauseRefusal>,
    pub(super) module_symbol: String,
    pub(super) harness_symbol: String,
}

#[derive(Clone)]
pub(super) enum LinkedClauseRefusal {
    RuleFunction(filament_codegen_rule_function::ResolveError),
    TypeInvariant {
        operation: String,
        reason: crate::kani::generate::outcome::TypeInvariantRefusal,
    },
    RenderFailed,
}

impl LinkedClauseRefusal {
    /// The retained form of a link-binding refusal. A refusal binding does not retain comes back
    /// as the error, so the caller settles the item with it.
    pub(super) fn from_binding(
        refusal: UnsupportedObligation,
    ) -> Result<Self, UnsupportedObligation> {
        match refusal {
            UnsupportedObligation::RuleFunction { source } => Ok(Self::RuleFunction(source)),
            UnsupportedObligation::TypeInvariant { operation, reason } => {
                Ok(Self::TypeInvariant { operation, reason })
            }
            UnsupportedObligation::RenderFailed => Ok(Self::RenderFailed),
            unrelated => Err(unrelated),
        }
    }

    pub(super) fn refusal(&self) -> UnsupportedObligation {
        match self {
            Self::RuleFunction(source) => UnsupportedObligation::RuleFunction {
                source: source.clone(),
            },
            Self::TypeInvariant { operation, reason } => UnsupportedObligation::TypeInvariant {
                operation: operation.clone(),
                reason: reason.clone(),
            },
            Self::RenderFailed => UnsupportedObligation::RenderFailed,
        }
    }
}

const V2_CLAUSE_SYMBOL_DIGEST_HEX_LEN: usize = 10;

fn v2_clause_module_symbol(kind: ObligationKind, digest: &[u8; 32]) -> String {
    let stem = if kind == ObligationKind::Postcondition {
        "kob_v2_clause"
    } else if kind == ObligationKind::Invariant {
        "kob_v2_inv"
    } else {
        "kob_v2_pre"
    };
    let suffix: String = digest
        .iter()
        .take(V2_CLAUSE_SYMBOL_DIGEST_HEX_LEN / 2)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{stem}_{suffix}")
}

/// Whether equal short module symbols conceal distinct complete clause identities.
pub(super) fn v2_clause_module_symbol_collision(
    existing_symbol: &str,
    existing_identity: &serde_json::Value,
    candidate_symbol: &str,
    candidate_identity: &serde_json::Value,
) -> bool {
    existing_symbol == candidate_symbol && existing_identity != candidate_identity
}

#[cfg(test)]
mod bounded_module_symbol_tests {
    use super::*;

    #[test]
    fn truncated_clause_symbols_are_stable_and_collisions_check_full_identity() {
        let digest = [0x5a; 32];
        let mut distinct_digest = digest;
        distinct_digest[V2_CLAUSE_SYMBOL_DIGEST_HEX_LEN / 2] ^= 1;
        let symbol = v2_clause_module_symbol(ObligationKind::Postcondition, &digest);
        let same_prefix_symbol =
            v2_clause_module_symbol(ObligationKind::Postcondition, &distinct_digest);

        assert_eq!(symbol, format!("kob_v2_clause_{}", "5a".repeat(5)));
        assert_eq!(symbol.len(), 14 + V2_CLAUSE_SYMBOL_DIGEST_HEX_LEN);
        assert_eq!(symbol, same_prefix_symbol);
        assert!(v2_clause_module_symbol_collision(
            &symbol,
            &serde_json::json!({"identity": "A"}),
            &same_prefix_symbol,
            &serde_json::json!({"identity": "B"}),
        ));
        assert!(!v2_clause_module_symbol_collision(
            &symbol,
            &serde_json::json!({"identity": "A"}),
            &same_prefix_symbol,
            &serde_json::json!({"identity": "A"}),
        ));
    }
}

#[derive(Clone)]
enum MachineScalar {
    Boolean,
    Integer {
        minimum: i64,
        maximum: i64,
    },
    /// An option parameter (FR-054): a presence draw and the payload leaves in ascending path order.
    Option {
        leaves: std::sync::Arc<[OptionLeaf]>,
        record: Option<CheckedNodeId>,
        tuple: Option<CheckedNodeId>,
    },
    Aggregate {
        declaration: CheckedNodeId,
        reference: bool,
    },
    Tuple {
        declaration: CheckedNodeId,
        shape: TupleShape,
    },
    Union {
        declaration: CheckedNodeId,
    },
}

struct ResultParameter {
    node_id: Option<CheckedNodeId>,
    name: String,
    scalar: MachineScalar,
    union: Option<(CheckedNodeId, Vec<String>)>,
}

struct ResultPostcondition {
    context: CheckedNodeId,
    declaring: CheckedNodeId,
    operation: String,
    result: Option<MachineScalar>,
    result_node_id: Option<CheckedNodeId>,
    parameters: Vec<ResultParameter>,
}

/// Draw one option parameter: a presence `bool` then each payload leaf as a native `Copy` value,
/// with every leaf canonical (`0`, `false`) when absent and inside its bound when present
/// (FR-054). Each draw is a harness argument in that order.
fn draw_option(
    native: bool,
    name: &str,
    leaves: &[OptionLeaf],
    body: &mut Vec<Statement>,
    arguments: &mut Vec<ScalarObligationArgument>,
    oracle_bindings: &mut BTreeSet<String>,
) -> Result<(), UnsupportedObligation> {
    let refusal = || UnsupportedObligation::RenderFailed;
    let draws = option_symbolics(name, leaves);
    let (_, presence) = draws.first().ok_or_else(refusal)?;
    let mut canonical = Vec::new();
    let mut bounded = Vec::new();
    let mut statements = Vec::new();
    let mut identities = Vec::new();
    let mut oracle_names = Vec::new();
    for ((leaf, symbolic), draw) in draws.iter().skip(1).zip(leaves) {
        let oracle_name = symbolic
            .strip_suffix("_current")
            .ok_or_else(refusal)?
            .to_owned();
        if syn::parse_str::<syn::Ident>(symbolic).is_err() || draw.path != payload_path(leaf) {
            return Err(refusal());
        }
        let (ty, domain, init) = if draw.boolean {
            canonical.push(format!("!{symbolic}"));
            bounded.push("true".to_owned());
            (KaniPrimitiveType::Boolean, (0, 1), symbolic.clone())
        } else {
            let minimum = i64::try_from(draw.lower).map_err(|_| refusal())?;
            let maximum = i64::try_from(draw.upper).map_err(|_| refusal())?;
            canonical.push(format!("{symbolic} == 0"));
            bounded.push(format!(
                "{symbolic} >= {} && {symbolic} <= {}",
                crate::kani::abi::i64_literal(minimum),
                crate::kani::abi::i64_literal(maximum)
            ));
            (
                KaniPrimitiveType::I64,
                // The draw's declared domain also holds the canonical absent payload.
                (i128::from(minimum.min(0)), i128::from(maximum.max(0))),
                if native {
                    symbolic.clone()
                } else {
                    format!("rt::Integer::from({symbolic})")
                },
            )
        };
        statements.push(Statement::Input {
            name: symbolic.clone(),
            ty,
            domain,
            then: vec![LetBinding {
                name: oracle_name.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(init)?),
            }],
        });
        identities.push(ScalarObligationArgument {
            identifier: symbolic.clone(),
            minimum: i64::try_from(domain.0).map_err(|_| refusal())?,
            maximum: i64::try_from(domain.1).map_err(|_| refusal())?,
        });
        oracle_names.push(oracle_name);
    }
    let oracle_presence = presence
        .strip_suffix("_current")
        .ok_or_else(refusal)?
        .to_owned();
    body.push(Statement::Input {
        name: presence.clone(),
        ty: KaniPrimitiveType::Boolean,
        domain: (0, 1),
        then: vec![LetBinding {
            name: oracle_presence.clone(),
            ty: None,
            mutable: false,
            init: Init::Expression(expression(presence)?),
        }],
    });
    arguments.push(ScalarObligationArgument {
        identifier: presence.clone(),
        minimum: 0,
        maximum: 1,
    });
    body.extend(statements);
    arguments.extend(identities);
    oracle_bindings.insert(oracle_presence);
    oracle_bindings.extend(oracle_names);
    if !canonical.is_empty() {
        body.push(Statement::Assume {
            condition: expression(format!("{presence} || ({})", canonical.join(" && ")))?,
        });
        body.push(Statement::Assume {
            condition: expression(format!("!{presence} || ({})", bounded.join(" && ")))?,
        });
    }
    Ok(())
}

fn draw_tuple_parameter(
    native: bool,
    name: &str,
    shape: &TupleShape,
    body: &mut Vec<Statement>,
    arguments: &mut Vec<ScalarObligationArgument>,
    oracle_bindings: &mut BTreeSet<String>,
) -> Result<(), UnsupportedObligation> {
    let refusal = || UnsupportedObligation::RenderFailed;
    let mut components = Vec::with_capacity(shape.positions.len());
    for (position, member) in shape.positions.iter().enumerate() {
        let symbolic = format!("parameter_{name}_position_{position}_current");
        let oracle = format!("parameter_{name}_position_{position}");
        if syn::parse_str::<syn::Ident>(&symbolic).is_err()
            || syn::parse_str::<syn::Ident>(&oracle).is_err()
        {
            return Err(refusal());
        }
        let (ty, domain, value) = match member {
            TuplePosition::Boolean => (KaniPrimitiveType::Boolean, (0, 1), symbolic.clone()),
            TuplePosition::Integer { lower, upper } => {
                let lower = i64::try_from(*lower).map_err(|_| refusal())?;
                let upper = i64::try_from(*upper).map_err(|_| refusal())?;
                if lower > upper {
                    return Err(refusal());
                }
                (
                    KaniPrimitiveType::I64,
                    (i128::from(lower), i128::from(upper)),
                    symbolic.clone(),
                )
            }
            TuplePosition::Unbounded(_) => (
                KaniPrimitiveType::I64,
                (i128::from(i64::MIN), i128::from(i64::MAX)),
                symbolic.clone(),
            ),
            TuplePosition::Unsupported(_) => return Err(refusal()),
        };
        let oracle_value = if ty == KaniPrimitiveType::I64 && !native {
            format!("rt::Integer::from({value})")
        } else {
            value
        };
        body.push(Statement::Input {
            name: symbolic.clone(),
            ty,
            domain,
            then: vec![LetBinding {
                name: oracle.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(oracle_value)?),
            }],
        });
        arguments.push(ScalarObligationArgument {
            identifier: symbolic.clone(),
            minimum: i64::try_from(domain.0).map_err(|_| refusal())?,
            maximum: i64::try_from(domain.1).map_err(|_| refusal())?,
        });
        oracle_bindings.insert(oracle);
        components.push(symbolic);
    }
    let tuple = if components.len() == 1 {
        format!("({},)", components[0])
    } else {
        format!("({})", components.join(", "))
    };
    body.push(binding(
        &format!("parameter_{name}_current"),
        Init::Expression(expression(tuple)?),
        false,
    ));
    Ok(())
}

fn payload_path(leaf: &ClauseLeaf) -> &str {
    match leaf {
        ClauseLeaf::Payload(path) => path,
        _ => "",
    }
}

/// A postcondition that reads state: the state fields the subject receives by `&mut`, the operation
/// parameters it receives by value, and the sibling preconditions assumed as its `requires`.
struct StatePostcondition {
    reads: Vec<StateRead>,
    parameters: Vec<StateParameter>,
    requires: Vec<StateRequire>,
    compare_boolean_result: bool,
}

struct StateRead {
    declaring_node_id: CheckedNodeId,
    field_name: String,
    minimum: i64,
    maximum: i64,
    tuple: Option<TupleShape>,
    /// The drawn pre-state.
    pre: String,
    /// The state the subject produced.
    post: String,
}

struct StateParameter {
    name: String,
    minimum: i64,
    maximum: i64,
    drawn: String,
    tuple: Option<TupleShape>,
}

/// A same-anchor precondition assumed through its own native oracle, embedded in a nested module.
struct StateRequire {
    precondition: CheckedNodeId,
    lowering: StateRequireLowering,
}

enum StateRequireLowering {
    Native(String),
    Oracle {
        oracle: V2ClauseOracle,
        inputs: Vec<(String, String)>,
    },
}

/// Encode the complete structural key for a generated message. Escaping `%` keeps
/// this reversible even when a source name itself contains an escape-looking span.
pub(in crate::kani::generate) fn message_safe_node_label(label: &str) -> String {
    escape_message_label(label)
}

fn escape_message_label(raw: &str) -> String {
    let mut label = String::new();
    for character in raw.chars() {
        match character {
            '%' | '"' | '\\' | '{' | '}' | '\n' | '\r' => {
                let _ = write!(&mut label, "%{:02X}", u32::from(character));
            }
            other => label.push(other),
        }
    }
    label
}

#[derive(Debug)]
pub(super) enum ClauseLoweringError {
    Refused(UnsupportedObligation),
    RequiresBound(CheckedNodeId),
    Stopped(Stop),
}

impl From<UnsupportedObligation> for ClauseLoweringError {
    fn from(refusal: UnsupportedObligation) -> Self {
        Self::Refused(refusal)
    }
}

impl From<Stop> for ClauseLoweringError {
    fn from(stop: Stop) -> Self {
        Self::Stopped(stop)
    }
}

pub(super) fn lower(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    kind: ObligationKind,
    claim: &V2ClauseObligationClaim,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    generation: &mut super::context::GenerationContext,
    index: usize,
) -> Result<LoweredV2Clause, ClauseLoweringError> {
    view.prepare_option_records(
        clause,
        &mut generation.traversal(),
        super::context::GenerationContext::locus(index, "read Kani option record"),
    )
    .map_err(ClauseLoweringError::Stopped)?;
    let bounds = generation.bounds().clone();
    let storage = generation.storage().clone();
    lower_with_census(
        view,
        clause,
        kind,
        claim,
        route,
        decider,
        |package, object| generation.model_operations(index, package, object),
        &bounds,
        &storage,
    )
}

#[implements("FR-054-AC-16", "FR-054-AC-17")]
fn lower_with_census<'a>(
    view: &ClauseGraphView<'a>,
    clause: &CheckedNodeId,
    kind: ObligationKind,
    claim: &V2ClauseObligationClaim,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    census: impl FnOnce(
        &'a CheckedPackageV2,
        &CheckedNodeId,
    )
        -> Result<CheckedModelOperationsBounded<'a>, CheckedOperationReadBoundedError>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<LoweredV2Clause, ClauseLoweringError> {
    let package = view.package();
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: clause.clone(),
    };
    match unsupported_checked_clause_operator(view, clause, kind, bounds, storage) {
        Some(ClauseRefusal::Operator {
            operation_identity,
            node: operator_node_id,
        }) => {
            return Err(UnsupportedObligation::V2ClauseOperatorNotSupported {
                node_id: clause.clone(),
                operator_node_id,
                operation_identity,
            }
            .into());
        }
        Some(ClauseRefusal::Control {
            reason,
            operation_identity,
            node,
        }) => {
            return Err(UnsupportedObligation::V2ClauseControlNotSupported {
                node_id: clause.clone(),
                control_node_id: node.unwrap_or_else(|| clause.clone()),
                operation_identity,
                reason,
            }
            .into());
        }
        Some(ClauseRefusal::Option {
            reason,
            detail,
            node,
        }) => {
            return Err(UnsupportedObligation::OptionNotLowered {
                node_id: clause.clone(),
                option_node_id: node.unwrap_or_else(|| clause.clone()),
                reason,
                detail,
            }
            .into());
        }
        Some(ClauseRefusal::Function {
            function_name,
            reason,
        }) => {
            return Err(UnsupportedObligation::V2ClauseFunctionNotSupported {
                node_id: clause.clone(),
                function_name,
                reason,
            }
            .into());
        }
        Some(ClauseRefusal::Stopped(stop)) => return Err(ClauseLoweringError::Stopped(stop)),
        Some(ClauseRefusal::RequiresBound(unbounded_type)) => {
            return Err(ClauseLoweringError::RequiresBound(unbounded_type));
        }
        None => {}
    }
    let condition = read_clause(clause, view, bounds, storage)
        .map_err(ClauseLoweringError::Stopped)?
        .ok_or_else(refusal)?;
    if let Some(operation_identity) = unsupported_clause_operator(&condition.term) {
        return Err(UnsupportedObligation::V2ClauseOperatorNotSupported {
            node_id: clause.clone(),
            operator_node_id: None,
            operation_identity: operation_identity.to_owned(),
        }
        .into());
    }
    let (mut argument_groups, result_union) =
        clause_union_payload_groups(&condition.term, view).ok_or_else(refusal)?;
    let result_postcondition = if kind == ObligationKind::Postcondition
        || kind == ObligationKind::Precondition && !argument_groups.is_empty()
    {
        let is_post = kind == ObligationKind::Postcondition;
        let signature = read_postcondition_signature(view, clause, is_post, census)?;
        let scrutinees = case_parameters(&condition.term);
        let valid_group =
            |group: &V2ClauseArgumentGroup, id: &CheckedNodeId, declaration: &CheckedNodeId| {
                matches!(group, V2ClauseArgumentGroup::Union {
                parameter_node_id: Some(binder), declaration: source, ..
            } if binder == id && view.package().structural_key(declaration) == Some(source))
            };
        match (&signature.result, &signature.result_node_id, &result_union) {
            (Some(MachineScalar::Union { declaration }), Some(id), Some(group))
                if valid_group(group, id, declaration) => {}
            (Some(MachineScalar::Union { .. }), _, _) | (_, _, Some(_)) => {
                return Err(refusal().into());
            }
            _ => {}
        }
        for group in &mut argument_groups {
            let V2ClauseArgumentGroup::Union { parameter, .. } = group else {
                return Err(refusal().into());
            };
            let (slot, declared) = signature
                .parameters
                .iter()
                .enumerate()
                .find(|(_, candidate)| &candidate.name == parameter)
                .ok_or_else(refusal)?;
            let (declaration, _) = declared.union.as_ref().ok_or_else(refusal)?;
            if !declared
                .node_id
                .as_ref()
                .is_some_and(|id| valid_group(group, id, declaration))
            {
                return Err(refusal().into());
            }
            let V2ClauseArgumentGroup::Union { parameter_slot, .. } = group else {
                return Err(refusal().into());
            };
            *parameter_slot = Some(slot);
        }
        if is_post
            && signature.parameters.iter().any(|parameter| {
                parameter.union.as_ref().is_some_and(|(declaration, _)| {
                    if let Some(group) = argument_groups.iter().find(|group| {
                        matches!(group, V2ClauseArgumentGroup::Union { parameter: name, .. }
                        if name == &parameter.name)
                    }) {
                        !parameter
                            .node_id
                            .as_ref()
                            .is_some_and(|id| valid_group(group, id, declaration))
                    } else {
                        !scrutinees.contains(parameter.name.as_str())
                            || !matches!(signature.result, Some(MachineScalar::Boolean))
                    }
                })
            })
        {
            return Err(refusal().into());
        }
        is_post.then_some(signature)
    } else {
        if !argument_groups.is_empty() || result_union.is_some() {
            return Err(refusal().into());
        }
        None
    };
    let oracle = generate_v2_clause_oracle_with_view(clause, view, bounds, storage).map_err(
        |refusal_kind| match refusal_kind {
            crate::oracle::clause::V2ClauseError::Stopped(stop) => {
                ClauseLoweringError::Stopped(stop)
            }
            _ => refusal().into(),
        },
    )?;
    // An option operand is drawn as a presence and its payload leaves only for a Boolean-result
    // postcondition (FR-054); a precondition, invariant or state postcondition reading one is
    // not rendered.
    if condition.inputs.iter().any(|input| match &input.leaf {
        ClauseLeaf::Whole | ClauseLeaf::UnionPayload { .. } => false,
        ClauseLeaf::DecimalLow | ClauseLeaf::DecimalHigh => true,
        ClauseLeaf::TuplePosition { .. }
            if matches!(input.side, ClauseInputSide::Current | ClauseInputSide::Pre)
                && input.declaring_node_id.is_some() =>
        {
            false
        }
        ClauseLeaf::Presence | ClauseLeaf::Payload(_) | ClauseLeaf::TuplePosition { .. } => {
            !result_postcondition
                .as_ref()
                .is_some_and(|signature| matches!(signature.result, Some(MachineScalar::Boolean)))
        }
    }) {
        return Err(refusal().into());
    }
    let mut function_helpers = FunctionHelpers::default();
    let (state_postcondition, state_expectation, state_arithmetic) = match &result_postcondition {
        Some(signature)
            if kind == ObligationKind::Postcondition
                && (!argument_groups.is_empty()
                    || result_union.is_some()
                    || oracle
                        .descriptor
                        .inputs
                        .iter()
                        .any(|input| input.state_field.is_some())) =>
        {
            let (state, expectation, arithmetic) = read_state_postcondition(
                view,
                clause,
                &condition,
                signature,
                (&argument_groups, result_union.as_ref()),
                &mut function_helpers,
                bounds,
                storage,
            )?;
            (Some(state), Some(expectation), arithmetic)
        }
        _ => (None, None, Vec::new()),
    };
    let input_count_supported = match kind {
        ObligationKind::Precondition => true,
        ObligationKind::Postcondition => {
            result_postcondition
                .as_ref()
                .is_some_and(|signature| signature.result.is_some())
                || oracle.descriptor.inputs.len() == 1
        }
        ObligationKind::Invariant => true,
        ObligationKind::Frame | ObligationKind::ValueClause | ObligationKind::Definedness => false,
    };
    if state_postcondition.is_none()
        && (!input_count_supported
            || oracle.descriptor.inputs.iter().any(|input| {
                let supported = match kind {
                    ObligationKind::Precondition => {
                        input.name.starts_with("parameter_") && input.state_field.is_none()
                            || input.name.starts_with("current_") && input.state_field.is_some()
                    }
                    ObligationKind::Postcondition => {
                        input.state_field.is_none()
                            && (input.name.starts_with("parameter_")
                                || result_postcondition
                                    .as_ref()
                                    .is_some_and(|signature| signature.result.is_some())
                                    && (input.name == "result_result"
                                        || result_union.is_some()
                                            && input.name.starts_with("result_result_member_")))
                    }
                    ObligationKind::Invariant => {
                        input.name.starts_with("current_") && input.state_field.is_some()
                    }
                    ObligationKind::Frame
                    | ObligationKind::ValueClause
                    | ObligationKind::Definedness => false,
                };
                !supported
                    || (input.boolean
                        && result_postcondition
                            .as_ref()
                            .is_some_and(|signature| signature.result.is_none()))
                    || input.lower > input.upper
                    || i64::try_from(input.lower).is_err()
                    || i64::try_from(input.upper).is_err()
            }))
    {
        return Err(refusal().into());
    }
    // Arithmetic clauses require independent subterm probes before they can be asserted.
    if kind == ObligationKind::Invariant
        && oracle
            .descriptor
            .operation_identities
            .iter()
            .any(|identity| {
                matches!(
                    identity.as_str(),
                    "filament.op.integer.add"
                        | "filament.op.integer.sub"
                        | "filament.op.integer.mul"
                        | "filament.op.integer.negate"
                )
            })
    {
        return Err(refusal().into());
    }
    let (native_expectation, arithmetic, symbolic_name) = if state_postcondition.is_some() {
        (state_expectation, state_arithmetic, None)
    } else if kind == ObligationKind::Postcondition
        && result_postcondition
            .as_ref()
            .is_some_and(|signature| signature.result.is_none())
    {
        let signature = result_postcondition.as_ref().ok_or_else(refusal)?;
        let [parameter] = signature.parameters.as_slice() else {
            return Err(refusal().into());
        };
        let input = oracle.descriptor.inputs.first().ok_or_else(refusal)?;
        let input_name = input.name.strip_prefix("parameter_").ok_or_else(refusal)?;
        if input_name != parameter.name
            || !matches!(
                parameter.scalar,
                MachineScalar::Integer { minimum, maximum }
                    if input.lower == i128::from(minimum) && input.upper == i128::from(maximum)
            )
        {
            return Err(refusal().into());
        }
        let symbolic_name = format!("{input_name}_current");
        let mut arithmetic = Vec::new();
        let mut overflow = None;
        let expectation = native_term_with_view_and_helpers(
            &condition.term,
            &[NativeBinding::parameter(input_name, &symbolic_name)],
            &[],
            &mut arithmetic,
            &mut overflow,
            Some(view),
            Some(clause),
            &mut function_helpers,
        )
        .and_then(NativeTerm::boolean)
        .ok_or_else(|| {
            overflow.map_or_else(refusal, |operation_identity| {
                UnsupportedObligation::NativeIntegerIntermediateOverflow {
                    node_id: clause.clone(),
                    operation_identity,
                }
            })
        })?;
        (Some(expectation), arithmetic, Some(symbolic_name))
    } else if kind == ObligationKind::Postcondition
        && result_postcondition
            .as_ref()
            .is_some_and(|signature| matches!(signature.result, Some(MachineScalar::Boolean)))
    {
        let signature = result_postcondition.as_ref().ok_or_else(refusal)?;
        if let [parameter] = signature.parameters.as_slice() {
            let symbolic_name = format!("parameter_{}_current", parameter.name);
            let mut arithmetic = Vec::new();
            let mut overflow = None;
            let expectation = match (&parameter.scalar, result_expectation_term(&condition.term)) {
                (MachineScalar::Option { leaves, .. }, Some(term)) => {
                    let names = option_symbolics(&parameter.name, leaves);
                    let bindings = names
                        .iter()
                        .map(|(leaf, symbolic)| NativeBinding {
                            side: ClauseInputSide::Parameter,
                            name: &parameter.name,
                            leaf: leaf.clone(),
                            symbolic,
                        })
                        .collect::<Vec<_>>();
                    native_term_with_view_and_helpers(
                        term,
                        &bindings,
                        &[],
                        &mut arithmetic,
                        &mut overflow,
                        Some(view),
                        Some(clause),
                        &mut function_helpers,
                    )
                    .and_then(NativeTerm::boolean)
                }
                (MachineScalar::Integer { .. }, Some(term)) => native_term_with_view_and_helpers(
                    term,
                    &[NativeBinding::parameter(&parameter.name, &symbolic_name)],
                    &[],
                    &mut arithmetic,
                    &mut overflow,
                    Some(view),
                    Some(clause),
                    &mut function_helpers,
                )
                .and_then(NativeTerm::boolean),
                _ => None,
            };
            if let Some(operation_identity) = overflow {
                return Err(UnsupportedObligation::NativeIntegerIntermediateOverflow {
                    node_id: clause.clone(),
                    operation_identity,
                }
                .into());
            }
            (expectation, arithmetic, Some(symbolic_name))
        } else {
            (None, Vec::new(), None)
        }
    } else {
        (None, Vec::new(), None)
    };
    refuse_if_not_tractable(view, clause, &oracle, route, decider, bounds, storage)?;
    // Kani includes the module in generated filenames. Use the full admitted pair so two
    // revisions of one declaration cannot collide on a readable clause name.
    let package_identity = ContractSourceV1 {
        name: package.name().into(),
        lock: package.lock().clone(),
    };
    let node_key = node_label(clause, bounds, storage).map_err(ClauseLoweringError::Stopped)?;
    let occurrence = &claim.record.occurrence;
    let preimage = crate::core::canonical::preimage_value(&(
        &package_identity,
        &node_key,
        occurrence.role.as_wire(),
        occurrence.ordinal,
    ))
    .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let digest = crate::core::canonical::content_digest(&preimage)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let module_symbol = v2_clause_module_symbol(kind, &digest);
    Ok(LoweredV2Clause {
        dependencies: Vec::new(),
        module_identity: preimage,
        package: package_identity,
        node_id: clause.clone(),
        node_label: node_key,
        kind,
        oracle,
        native_integer: false,
        native_expectation,
        argument_groups,
        result_union,
        function_helpers: function_helpers.rendered_source(),
        function_unwind: None,
        arithmetic,
        symbolic_name,
        result_postcondition,
        state_postcondition,
        obligation: claim.obligation.clone(),
        linked: None,
        preservation: None,
        link_refusal: None,
        module_symbol,
        harness_symbol: if kind == ObligationKind::Postcondition {
            "prove_clause"
        } else if kind == ObligationKind::Invariant {
            "assert_invariant"
        } else {
            "cover_precondition"
        }
        .to_owned(),
    })
}

/// The FR-056 refusal point. It runs after the operator check, so it sees only operations the
/// V2 clause path accepts. An operation without a known width never matches a row.
fn refuse_if_not_tractable(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    oracle: &V2ClauseOracle,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<(), ClauseLoweringError> {
    let widths = match clause_operation_features(clause, view, bounds, storage) {
        Ok(widths) => widths,
        Err(crate::oracle::clause::V2ClauseError::Stopped(stop)) => {
            return Err(ClauseLoweringError::Stopped(stop));
        }
        Err(crate::oracle::clause::V2ClauseError::Refused(_)) => return Ok(()),
    };
    let widths = widths
        .into_iter()
        .map(|(operation_id, bits, divisor_constant, profile)| {
            let division_profile = match profile {
                None => None,
                Some("truncating") => Some(IntegerDivisionProfile::Truncating),
                Some("floor") => Some(IntegerDivisionProfile::Floor),
                Some("euclidean") => Some(IntegerDivisionProfile::Euclidean),
                Some(_) => return Err(UnsupportedObligation::RenderFailed),
            };
            Ok(OperationWidth {
                operation_id,
                bits,
                divisor_constant,
                division_profile,
            })
        })
        .collect::<Result<_, UnsupportedObligation>>()?;
    refuse_clause_features(clause, oracle, widths, route, decider).map_err(Into::into)
}

fn refuse_clause_features(
    clause: &CheckedNodeId,
    oracle: &V2ClauseOracle,
    widths: Vec<OperationWidth>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
) -> Result<(), UnsupportedObligation> {
    let features = ClauseFeatures::new(
        route,
        widths,
        oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| InputBound {
                lower: input.lower,
                upper: input.upper,
                boolean: input.boolean,
            })
            .collect(),
        None,
    );
    match decider.decide(&features) {
        Decision::Run => Ok(()),
        Decision::Refuse {
            reason,
            evidence_row,
        } => Err(UnsupportedObligation::V2ClauseNotTractable {
            node_id: clause.clone(),
            operation_identity: reason.operation_id,
            width_bits: reason.width_bits,
            route,
            row: evidence_row,
        }),
    }
}

/// The declared scalar and supported tuple operation parameters of a state-reading postcondition.
fn state_parameters(signature: &ResultPostcondition) -> Option<Vec<StateParameter>> {
    signature
        .parameters
        .iter()
        .filter(|parameter| {
            !matches!(
                parameter.scalar,
                MachineScalar::Option { .. } | MachineScalar::Aggregate { .. }
            )
        })
        .map(|parameter| {
            let drawn = format!("parameter_{}_current", parameter.name);
            syn::parse_str::<syn::Ident>(&drawn).ok()?;
            let (minimum, maximum, tuple) = match &parameter.scalar {
                MachineScalar::Integer { minimum, maximum } => (*minimum, *maximum, None),
                MachineScalar::Tuple { shape, .. } => (0, 0, Some(shape.clone())),
                _ => return None,
            };
            Some(StateParameter {
                name: parameter.name.clone(),
                minimum,
                maximum,
                drawn,
                tuple,
            })
        })
        .collect()
}

#[derive(Clone)]
enum StateFieldDomain {
    Scalar { minimum: i64, maximum: i64 },
    Tuple(TupleShape),
}

type StateFieldDomains = BTreeMap<(String, CheckedNodeId), StateFieldDomain>;

/// Admit one clause input: a state field read on the pre or current side with one `i64` integer
/// domain per field, or a declared integer parameter read over its declared domain.
fn record_state_input(
    fields: &mut StateFieldDomains,
    parameters: &[StateParameter],
    input: &ClauseInput,
) -> Option<()> {
    match (input.side, &input.declaring_node_id) {
        (ClauseInputSide::Pre | ClauseInputSide::Current, Some(declaring)) => {
            let key = (input.name.clone(), declaring.clone());
            if let ClauseLeaf::TuplePosition {
                declaration,
                position,
            } = &input.leaf
            {
                let node = fields.get(&key);
                let shape = node.and_then(|domain| match domain {
                    StateFieldDomain::Tuple(shape) => Some(shape.clone()),
                    StateFieldDomain::Scalar { .. } => None,
                });
                let shape = shape?;
                let member = shape.positions.get(*position)?;
                let matches = match member {
                    TuplePosition::Boolean => input.boolean && (input.lower, input.upper) == (0, 1),
                    TuplePosition::Integer { lower, upper } => {
                        !input.boolean && (input.lower, input.upper) == (*lower, *upper)
                    }
                    TuplePosition::Unbounded(_) | TuplePosition::Unsupported(_) => false,
                };
                if !matches {
                    return None;
                }
                Some(())
            } else {
                if input.boolean {
                    return None;
                }
                let minimum = i64::try_from(input.lower).ok()?;
                let maximum = i64::try_from(input.upper).ok()?;
                if minimum > maximum {
                    return None;
                }
                match fields.get(&key) {
                    Some(StateFieldDomain::Scalar {
                        minimum: old_min,
                        maximum: old_max,
                    }) if (*old_min, *old_max) == (minimum, maximum) => Some(()),
                    None => {
                        fields.insert(key, StateFieldDomain::Scalar { minimum, maximum });
                        Some(())
                    }
                    _ => None,
                }
            }
        }
        (ClauseInputSide::Parameter, None) => {
            let declared = parameters
                .iter()
                .find(|parameter| parameter.name == input.name)?;
            if let ClauseLeaf::TuplePosition { position, .. } = &input.leaf {
                let shape = declared.tuple.as_ref()?;
                return match shape.positions.get(*position)? {
                    TuplePosition::Boolean
                        if input.boolean && (input.lower, input.upper) == (0, 1) =>
                    {
                        Some(())
                    }
                    TuplePosition::Integer { lower, upper }
                        if !input.boolean && (input.lower, input.upper) == (*lower, *upper) =>
                    {
                        Some(())
                    }
                    _ => None,
                };
            }
            ((input.lower, input.upper) == (declared.minimum.into(), declared.maximum.into()))
                .then_some(())
        }
        _ => None,
    }
}

fn record_state_tuple_input(
    view: &ClauseGraphView<'_>,
    fields: &mut StateFieldDomains,
    input: &ClauseInput,
) -> Option<()> {
    let ClauseLeaf::TuplePosition {
        declaration,
        position,
    } = &input.leaf
    else {
        return None;
    };
    let declaring = input.declaring_node_id.as_ref()?;
    let key = (input.name.clone(), declaring.clone());
    let shape = view.tuple_shape(declaration)?;
    if let Some(StateFieldDomain::Tuple(previous)) = fields.get(&key) {
        if previous != &shape {
            return None;
        }
    } else if fields.contains_key(&key) {
        return None;
    } else {
        fields.insert(key, StateFieldDomain::Tuple(shape));
    }
    record_state_input(fields, &[], input)
}

/// The drawn state fields in field-name order. Two fields of one name would share their draws.
fn state_reads(fields: StateFieldDomains) -> Option<Vec<StateRead>> {
    let mut reads: Vec<StateRead> = Vec::new();
    for ((field_name, declaring_node_id), domain) in fields {
        let (minimum, maximum, tuple) = match domain {
            StateFieldDomain::Scalar { minimum, maximum } => (minimum, maximum, None),
            StateFieldDomain::Tuple(shape) => (0, 0, Some(shape)),
        };
        let (pre, post) = (
            format!("pre_{field_name}_current"),
            format!("post_{field_name}_current"),
        );
        syn::parse_str::<syn::Ident>(&pre).ok()?;
        if reads
            .last()
            .is_some_and(|last| last.field_name == field_name)
        {
            return None;
        }
        reads.push(StateRead {
            declaring_node_id,
            field_name,
            minimum,
            maximum,
            tuple,
            pre,
            post,
        });
    }
    Some(reads)
}

/// The state-reading scalar postcondition shape: its draws, its `requires` and its independent
/// native expectation. A shape this renderer cannot represent refuses as a not-rendered condition,
/// and a sibling precondition it cannot assume refuses naming that precondition.
fn read_state_postcondition(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    condition: &ClauseCondition,
    signature: &ResultPostcondition,
    (union_parameters, union_result): (&[V2ClauseArgumentGroup], Option<&V2ClauseArgumentGroup>),
    helpers: &mut FunctionHelpers,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<(StatePostcondition, String, Vec<ArithmeticProbe>), ClauseLoweringError> {
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: clause.clone(),
    };
    let parameters = state_parameters(signature).ok_or_else(refusal)?;
    let options = signature
        .parameters
        .iter()
        .filter_map(|parameter| {
            let MachineScalar::Option { leaves, .. } = &parameter.scalar else {
                return None;
            };
            Some((
                &parameter.name,
                leaves,
                option_symbolics(&parameter.name, leaves),
            ))
        })
        .collect::<Vec<_>>();
    let mut fields = StateFieldDomains::new();
    let union_symbol = |input: &ClauseInput| match input.side {
        ClauseInputSide::Parameter => union_parameters
            .iter()
            .find_map(|group| union::input_symbol(group, input)),
        ClauseInputSide::Result => union_result.and_then(|group| union::input_symbol(group, input)),
        _ => None,
    };
    for input in &condition.inputs {
        if union_symbol(input).is_some() {
            continue;
        }
        if input.side == ClauseInputSide::Result {
            let matches_result = match signature.result {
                Some(MachineScalar::Boolean) => input.boolean,
                Some(MachineScalar::Integer { minimum, maximum }) => {
                    !input.boolean && (input.lower, input.upper) == (minimum.into(), maximum.into())
                }
                Some(
                    MachineScalar::Option { .. }
                    | MachineScalar::Aggregate { .. }
                    | MachineScalar::Tuple { .. }
                    | MachineScalar::Union { .. },
                )
                | None => false,
            };
            if !matches_result || input.leaf != ClauseLeaf::Whole {
                return Err(refusal().into());
            }
        } else if input.side == ClauseInputSide::Parameter && input.leaf != ClauseLeaf::Whole {
            let admitted = match &input.leaf {
                ClauseLeaf::Presence => input.boolean && (input.lower, input.upper) == (0, 1),
                ClauseLeaf::Payload(path) => options
                    .iter()
                    .find(|(name, _, _)| *name == &input.name)
                    .is_some_and(|(_, leaves, _)| {
                        leaves.iter().any(|leaf| {
                            leaf.path == *path
                                && leaf.boolean == input.boolean
                                && (leaf.lower, leaf.upper) == (input.lower, input.upper)
                        })
                    }),
                ClauseLeaf::TuplePosition {
                    declaration,
                    position,
                } => parameters
                    .iter()
                    .find(|parameter| parameter.name == input.name)
                    .and_then(|parameter| parameter.tuple.as_ref())
                    .filter(|parameter_shape| {
                        view.tuple_shape(declaration).as_ref() == Some(parameter_shape)
                    })
                    .and_then(|shape| shape.positions.get(*position))
                    .is_some_and(|member| match member {
                        TuplePosition::Boolean => {
                            input.boolean && (input.lower, input.upper) == (0, 1)
                        }
                        TuplePosition::Integer { lower, upper } => {
                            !input.boolean && (input.lower, input.upper) == (*lower, *upper)
                        }
                        TuplePosition::Unbounded(_) | TuplePosition::Unsupported(_) => false,
                    }),
                ClauseLeaf::Whole
                | ClauseLeaf::UnionPayload { .. }
                | ClauseLeaf::DecimalLow
                | ClauseLeaf::DecimalHigh => false,
            };
            if !admitted {
                return Err(refusal().into());
            }
        } else {
            let admitted = if matches!(&input.leaf, ClauseLeaf::TuplePosition { .. }) {
                record_state_tuple_input(view, &mut fields, input)
            } else {
                record_state_input(&mut fields, &parameters, input)
            };
            admitted.ok_or_else(refusal)?;
        }
    }
    let siblings = super::negotiate::same_anchor_preconditions(view.package(), clause);
    for precondition in &siblings {
        let not_rendered = || UnsupportedObligation::V2ClauseSiblingRequiresNotRendered {
            node_id: clause.clone(),
            precondition: precondition.clone(),
        };
        let read = read_clause(precondition, view, bounds, storage)
            .map_err(ClauseLoweringError::Stopped)?
            .ok_or_else(not_rendered)?;
        for input in &read.inputs {
            if input.side == ClauseInputSide::Pre {
                return Err(not_rendered().into());
            }
            let admitted = if matches!(&input.leaf, ClauseLeaf::TuplePosition { .. }) {
                record_state_tuple_input(view, &mut fields, input)
            } else {
                record_state_input(&mut fields, &parameters, input)
            };
            admitted.ok_or_else(not_rendered)?;
        }
    }
    let reads = state_reads(fields).ok_or_else(refusal)?;
    let mut bindings = Vec::new();
    for read in &reads {
        bindings.push(NativeBinding {
            side: ClauseInputSide::Pre,
            name: &read.field_name,
            leaf: ClauseLeaf::Whole,
            symbolic: &read.pre,
        });
        bindings.push(NativeBinding {
            side: ClauseInputSide::Current,
            name: &read.field_name,
            leaf: ClauseLeaf::Whole,
            symbolic: &read.post,
        });
    }
    for parameter in &parameters {
        if !union_parameters.iter().any(|group| {
            matches!(group,
                V2ClauseArgumentGroup::Union { parameter: name, .. } if *name == parameter.name
            )
        }) {
            bindings.push(NativeBinding::parameter(&parameter.name, &parameter.drawn));
        }
    }
    let tuple_input_symbols = condition
        .inputs
        .iter()
        .filter_map(|input| match (&input.side, &input.leaf) {
            (ClauseInputSide::Parameter, ClauseLeaf::TuplePosition { position, .. }) => Some((
                input,
                format!("parameter_{}_position_{}_current", input.name, position),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    for (input, symbolic) in &tuple_input_symbols {
        bindings.push(NativeBinding {
            side: input.side,
            name: &input.name,
            leaf: input.leaf.clone(),
            symbolic,
        });
    }
    let field_tuple_symbols = condition
        .inputs
        .iter()
        .filter_map(|input| {
            let ClauseLeaf::TuplePosition { position, .. } = &input.leaf else {
                return None;
            };
            let declaring = input.declaring_node_id.as_ref()?;
            let read = reads.iter().find(|read| {
                read.field_name == input.name && &read.declaring_node_id == declaring
            })?;
            let base = match input.side {
                ClauseInputSide::Pre => &read.pre,
                ClauseInputSide::Current => &read.post,
                ClauseInputSide::Parameter | ClauseInputSide::Result => return None,
            };
            Some((input, format!("{base}.{position}")))
        })
        .collect::<Vec<_>>();
    for (input, symbolic) in &field_tuple_symbols {
        bindings.push(NativeBinding {
            side: input.side,
            name: &input.name,
            leaf: input.leaf.clone(),
            symbolic,
        });
    }
    bindings.extend(condition.inputs.iter().filter_map(|input| {
        Some(NativeBinding {
            side: input.side,
            name: &input.name,
            leaf: input.leaf.clone(),
            symbolic: union_symbol(input)?,
        })
    }));
    for (name, _, draws) in &options {
        bindings.extend(draws.iter().map(|(leaf, symbolic)| NativeBinding {
            side: ClauseInputSide::Parameter,
            name,
            leaf: leaf.clone(),
            symbolic,
        }));
    }
    let independent_result = matches!(signature.result, Some(MachineScalar::Boolean))
        .then(|| result_expectation_term(&condition.term))
        .flatten();
    if independent_result.is_none() {
        bindings.extend(
            condition
                .inputs
                .iter()
                .filter(|input| {
                    input.side == ClauseInputSide::Result && union_symbol(input).is_none()
                })
                .map(|input| NativeBinding {
                    side: input.side,
                    name: &input.name,
                    leaf: input.leaf.clone(),
                    symbolic: "subject_result",
                }),
        );
    }
    let mut arithmetic = Vec::new();
    let mut overflow = None;
    let expectation = native_term_with_view_and_helpers(
        independent_result.unwrap_or(&condition.term),
        &bindings,
        &[],
        &mut arithmetic,
        &mut overflow,
        Some(view),
        Some(clause),
        helpers,
    )
    .and_then(NativeTerm::boolean)
    .ok_or_else(|| {
        overflow.map_or_else(refusal, |operation_identity| {
            UnsupportedObligation::NativeIntegerIntermediateOverflow {
                node_id: clause.clone(),
                operation_identity,
            }
        })
    })?;
    // Sibling preconditions share the same machine-integer expression lowering as the clause.
    let mut requires = Vec::new();
    for precondition in siblings {
        let not_rendered = || UnsupportedObligation::V2ClauseSiblingRequiresNotRendered {
            node_id: clause.clone(),
            precondition: precondition.clone(),
        };
        let sibling = read_clause(&precondition, view, bounds, storage)
            .map_err(ClauseLoweringError::Stopped)?
            .ok_or_else(not_rendered)?;
        let sibling_oracle =
            generate_v2_clause_native_oracle_with_view(&precondition, view, bounds, storage)
                .map_err(|error| match error {
                    crate::oracle::clause::V2ClauseError::Stopped(stop) => {
                        ClauseLoweringError::Stopped(stop)
                    }
                    crate::oracle::clause::V2ClauseError::Refused(_) => not_rendered().into(),
                })?;
        if sibling_oracle
            .descriptor
            .operation_identities
            .iter()
            .any(|identity| {
                matches!(
                    identity.as_str(),
                    "filament.op.integer.add"
                        | "filament.op.integer.sub"
                        | "filament.op.integer.mul"
                        | "filament.op.integer.negate"
                )
            })
        {
            return Err(not_rendered().into());
        }
        // These operations can stop. The oracle supplies the sibling's completion check
        // before the harness assumes its predicate.
        if sibling_oracle
            .descriptor
            .operation_identities
            .iter()
            .any(|identity| {
                matches!(
                    identity.as_str(),
                    "filament.op.integer.div"
                        | "filament.op.integer.rem"
                        | "filament.op.integer.mod"
                        | "filament.op.numeric.narrow"
                )
            })
        {
            let oracle = sibling_oracle;
            let mut inputs = Vec::new();
            for input in &oracle.descriptor.inputs {
                let source = if let Some(field) = input.state_field.as_ref().and_then(|field| {
                    reads.iter().find(|read| {
                        read.field_name == field.field_name
                            && read.declaring_node_id == field.declaring_node_id
                    })
                }) {
                    input
                        .name
                        .starts_with("current_")
                        .then(|| field.pre.clone())
                } else {
                    input.name.strip_prefix("parameter_").and_then(|_| {
                        parameters
                            .iter()
                            .find(|parameter| parameter.name == input.declared_name)
                            .map(|parameter| parameter.drawn.clone())
                    })
                };
                if input.boolean {
                    return Err(not_rendered().into());
                }
                inputs.push((input.name.clone(), source.ok_or_else(not_rendered)?));
            }
            requires.push(StateRequire {
                precondition,
                lowering: StateRequireLowering::Oracle { oracle, inputs },
            });
            continue;
        }
        let mut sibling_bindings = Vec::new();
        for input in &sibling.inputs {
            let symbolic = match input.side {
                ClauseInputSide::Parameter => parameters
                    .iter()
                    .find(|parameter| parameter.name == input.name)
                    .map(|parameter| parameter.drawn.as_str()),
                ClauseInputSide::Current => input
                    .declaring_node_id
                    .as_ref()
                    .and_then(|declaring| {
                        reads.iter().find(|read| {
                            read.field_name == input.name && &read.declaring_node_id == declaring
                        })
                    })
                    .map(|read| read.pre.as_str()),
                ClauseInputSide::Pre | ClauseInputSide::Result => None,
            }
            .ok_or_else(not_rendered)?;
            sibling_bindings.push(NativeBinding {
                side: input.side,
                name: &input.name,
                leaf: input.leaf.clone(),
                symbolic,
            });
        }
        let mut sibling_arithmetic = Vec::new();
        let mut sibling_overflow = None;
        let native_expectation = native_term(
            &sibling.term,
            &sibling_bindings,
            &[],
            &mut sibling_arithmetic,
            &mut sibling_overflow,
        )
        .and_then(NativeTerm::boolean)
        .ok_or_else(|| {
            sibling_overflow.map_or_else(not_rendered, |operation_identity| {
                UnsupportedObligation::NativeIntegerIntermediateOverflow {
                    node_id: clause.clone(),
                    operation_identity,
                }
            })
        })?;
        requires.push(StateRequire {
            precondition,
            lowering: StateRequireLowering::Native(native_expectation),
        });
    }
    Ok((
        StatePostcondition {
            reads,
            parameters,
            requires,
            compare_boolean_result: independent_result.is_some(),
        },
        expectation,
        arithmetic,
    ))
}

fn machine_scalar(member: &CheckedMemberType) -> Option<MachineScalar> {
    match member {
        CheckedMemberType::Boolean => Some(MachineScalar::Boolean),
        CheckedMemberType::IntRange { lower, upper } if lower <= upper => {
            Some(MachineScalar::Integer {
                minimum: i64::try_from(*lower).ok()?,
                maximum: i64::try_from(*upper).ok()?,
            })
        }
        CheckedMemberType::Record(declaration) | CheckedMemberType::Reference(declaration) => {
            Some(MachineScalar::Aggregate {
                declaration: declaration.clone(),
                reference: matches!(member, CheckedMemberType::Reference(_)),
            })
        }
        _ => None,
    }
}

fn binder_matches_scalar(
    view: &ClauseGraphView<'_>,
    binder: &CheckedNodeId,
    scalar: &MachineScalar,
) -> bool {
    let Some(node) = view.node(binder) else {
        return false;
    };
    match scalar {
        MachineScalar::Union { declaration } => {
            matched_union_members(view, declaration, &node.semantic_type).is_some()
        }
        MachineScalar::Aggregate {
            declaration,
            reference,
        } => {
            if *reference {
                self_binder_matches_context(view, binder, declaration)
            } else {
                &node.semantic_type == declaration
            }
        }
        MachineScalar::Tuple { declaration, .. } => &node.semantic_type == declaration,
        MachineScalar::Option { leaves, .. } => matches!(
            option_shape(view, &node.semantic_type),
            Some(OptionShape::Leaves(actual)) if actual.as_ref() == leaves.as_ref()
        ),
        MachineScalar::Boolean => {
            view.kind(&node.semantic_type)
                == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean))
        }
        MachineScalar::Integer { minimum, maximum } => {
            let Some(CheckedTerm::Aggregate { members, .. }) =
                view.package().term(&node.semantic_type)
            else {
                return false;
            };
            let number = |name| {
                members.iter().find_map(|entry| match entry {
                    CheckedTerm::Binding {
                        name: actual,
                        value,
                        ..
                    } if actual.as_ref() == name => {
                        literal(value, LiteralKind::Integer)?.parse::<i64>().ok()
                    }
                    _ => None,
                })
            };
            view.kind(&node.semantic_type)
                == Some(CheckedNodeKind::BoundedDomain(
                    filament_contract_model::BoundedDomainForm::IntegerRange,
                ))
                && number("min") == Some(*minimum)
                && number("max") == Some(*maximum)
        }
    }
}

fn self_binder_matches_context(
    view: &ClauseGraphView<'_>,
    binder: &CheckedNodeId,
    context: &CheckedNodeId,
) -> bool {
    let Some(node) = view.node(binder) else {
        return false;
    };
    view.kind(&node.semantic_type)
        == Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Reference))
        && matches!(
            view.package().term(&node.semantic_type),
            Some(CheckedTerm::Aggregate { members, .. })
                if matches!(members.as_slice(), [CheckedTerm::Reference { target }] if target == context)
        )
}

fn read_postcondition_signature<'a>(
    view: &ClauseGraphView<'a>,
    clause: &CheckedNodeId,
    include_result: bool,
    census_read: impl FnOnce(
        &'a CheckedPackageV2,
        &CheckedNodeId,
    ) -> Result<
        CheckedModelOperationsBounded<'a>,
        CheckedOperationReadBoundedError,
    >,
) -> Result<ResultPostcondition, ClauseLoweringError> {
    let mismatch = || UnsupportedObligation::V2ClauseSignatureMismatch {
        node_id: clause.clone(),
    };
    let unsupported = || UnsupportedObligation::V2ClauseResultDomainUnsupported {
        node_id: clause.clone(),
    };
    let package = view.package();
    let [binders, anchor, _] = application(
        package.term(clause).ok_or_else(mismatch)?,
        ApplicationOperator::StateClause,
        "filament.op.state.clause",
    )
    .ok_or_else(mismatch)?
    else {
        return Err(mismatch().into());
    };
    let CheckedTerm::Aggregate { members, .. } = binders else {
        return Err(mismatch().into());
    };
    let anchor = reference(anchor).ok_or_else(mismatch)?;
    let Some(CheckedTerm::OperationAnchorBody(body)) = package.term(anchor) else {
        return Err(mismatch().into());
    };
    let [context, operation_name, _] =
        bound_members(&body.members, ["context", "operation", "frame"]).ok_or_else(mismatch)?;
    let context = reference(context).ok_or_else(mismatch)?;
    let operation_name = literal(operation_name, LiteralKind::Text).ok_or_else(mismatch)?;
    let census = match census_read(package, context) {
        Ok(census) => census,
        Err(CheckedOperationReadBoundedError::Stopped(stop)) => {
            return Err(ClauseLoweringError::Stopped(stop));
        }
        Err(source @ CheckedOperationReadBoundedError::Refused { .. }) => {
            return Err(UnsupportedObligation::V2ClauseOperationRead {
                node_id: clause.clone(),
                source,
            }
            .into());
        }
    };
    let mut matches = census
        .operations()
        .iter()
        .filter(|operation| operation.name() == operation_name);
    let operation = matches.next().ok_or_else(mismatch)?;
    if matches.next().is_some() {
        return Err(mismatch().into());
    }
    let result = include_result
        .then(|| operation.result())
        .flatten()
        .map(|member| match member.ok_or_else(unsupported)? {
            CheckedMemberType::Variant(declaration) => Ok(MachineScalar::Union {
                declaration: declaration.clone(),
            }),
            scalar => machine_scalar(scalar).ok_or_else(unsupported),
        })
        .transpose()?;
    let mut signature = validate_signature_binders(
        view,
        clause,
        context,
        members,
        operation.parameters(),
        result,
    )?;
    signature.declaring = operation.declaring_node_id().clone();
    signature.operation = operation.name().to_owned();
    Ok(signature)
}

#[implements("FR-015-AC-154", "FR-025-AC-19")]
fn validate_signature_binders(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    context: &CheckedNodeId,
    members: &[CheckedTerm],
    signature_parameters: &[CheckedOperationParameter<'_>],
    result: Option<MachineScalar>,
) -> Result<ResultPostcondition, UnsupportedObligation> {
    let mismatch = || UnsupportedObligation::V2ClauseSignatureMismatch {
        node_id: clause.clone(),
    };
    let package = view.package();
    let expected = signature_parameters
        .len()
        .checked_add(if result.is_some() { 2 } else { 1 })
        .ok_or_else(mismatch)?;
    if members.len() != expected {
        return Err(mismatch());
    }
    let mut ids = members.iter().map(reference);
    let self_id = ids.next().flatten().ok_or_else(mismatch)?;
    if package
        .parameter_declaration(self_id)
        .map_err(|_| mismatch())?
        .name
        .as_ref()
        != "self"
        || !self_binder_matches_context(view, self_id, context)
    {
        return Err(mismatch());
    }
    let mut result_node_id = None;
    if let Some(result) = &result {
        let result_id = ids.next().flatten().ok_or_else(mismatch)?;
        if package
            .parameter_declaration(result_id)
            .map_err(|_| mismatch())?
            .name
            .as_ref()
            != "result"
            || !binder_matches_scalar(view, result_id, result)
        {
            return Err(mismatch());
        }
        result_node_id = Some(result_id.clone());
    }
    let mut parameters = Vec::new();
    let mut parameter_names = BTreeSet::new();
    for (id, parameter) in ids.zip(signature_parameters) {
        let id = id.ok_or_else(mismatch)?;
        if matches!(parameter.name(), "self" | "result")
            || !parameter_names.insert(parameter.name())
        {
            return Err(mismatch());
        }
        let member = parameter.member_type().ok_or_else(mismatch)?;
        let union = if let CheckedMemberType::Variant(declaration) = member {
            let node = view.node(id).ok_or_else(mismatch)?;
            let members = matched_union_members(view, declaration, &node.semantic_type)
                .ok_or_else(mismatch)?;
            Some((declaration.clone(), members))
        } else {
            None
        };
        let scalar = if let Some((_, members)) = &union {
            let maximum = i64::try_from(members.len())
                .ok()
                .filter(|count| *count > 0)
                .ok_or_else(mismatch)?
                - 1;
            MachineScalar::Integer {
                minimum: 0,
                maximum,
            }
        } else if let CheckedMemberType::Tuple(declaration) = member {
            let node = view.node(id).ok_or_else(mismatch)?;
            if &node.semantic_type != declaration {
                return Err(mismatch());
            }
            let shape = view.tuple_shape(declaration).ok_or_else(mismatch)?;
            if shape.positions.is_empty() {
                return Err(mismatch());
            }
            MachineScalar::Tuple {
                declaration: declaration.clone(),
                shape,
            }
        } else if matches!(member, CheckedMemberType::Option(_)) {
            let node = view.node(id).ok_or_else(mismatch)?;
            let Some(OptionShape::Leaves(leaves)) = option_shape(view, &node.semantic_type) else {
                return Err(mismatch());
            };
            let record = option_payload(view, &node.semantic_type)
                .filter(|payload| {
                    view.kind(payload)
                        == Some(CheckedNodeKind::Model(
                            filament_contract_model::ModelForm::RecordValueType,
                        ))
                })
                .cloned();
            let tuple = option_payload(view, &node.semantic_type)
                .filter(|payload| {
                    view.kind(payload)
                        == Some(CheckedNodeKind::Model(
                            filament_contract_model::ModelForm::TupleValueType,
                        ))
                })
                .cloned();
            MachineScalar::Option {
                leaves,
                record,
                tuple,
            }
        } else {
            machine_scalar(member).ok_or_else(mismatch)?
        };
        if package
            .parameter_declaration(id)
            .map_err(|_| mismatch())?
            .name
            .as_ref()
            != parameter.name()
            || (union.is_none() && !binder_matches_scalar(view, id, &scalar))
        {
            return Err(mismatch());
        }
        parameters.push(ResultParameter {
            node_id: Some(id.clone()),
            name: parameter.name().to_owned(),
            scalar,
            union,
        });
    }
    Ok(ResultPostcondition {
        context: context.clone(),
        declaring: context.clone(),
        operation: String::new(),
        result,
        result_node_id,
        parameters,
    })
}

fn matched_union_members(
    view: &ClauseGraphView<'_>,
    declaration: &CheckedNodeId,
    binder_type: &CheckedNodeId,
) -> Option<Vec<String>> {
    let package = view.package();
    let graph = union_members(package, view, binder_type)?;
    let retained = package.model_variant_body(declaration)?;
    if retained.family() != "union" {
        return None;
    }
    let mut cases = retained.cases().collect::<Vec<_>>();
    cases.sort_by_key(|case| case.position());
    if cases.len() != graph.len()
        || cases
            .iter()
            .zip(&graph)
            .enumerate()
            .any(|(position, (case, (name, arity)))| {
                case.position() != position || case.name() != name || case.arity() != *arity
            })
    {
        return None;
    }
    Some(graph.into_iter().map(|(name, _)| name).collect())
}

fn case_parameters(term: &ClauseTerm) -> BTreeSet<&str> {
    let mut pending = vec![term];
    let mut names = BTreeSet::new();
    while let Some(term) = pending.pop() {
        match term {
            ClauseTerm::Operation { arguments, .. } => pending.extend(arguments),
            ClauseTerm::FunctionCall {
                arguments, body, ..
            } => {
                pending.extend(arguments);
                if let Some(body) = body {
                    pending.push(body);
                }
            }
            ClauseTerm::Let { value, body, .. } => pending.extend([value.as_ref(), body.as_ref()]),
            ClauseTerm::If {
                condition,
                then,
                other,
            } => {
                pending.extend([condition.as_ref(), then.as_ref(), other.as_ref()]);
            }
            ClauseTerm::Case {
                scrutinee, arms, ..
            } => {
                names.insert(scrutinee.name.as_str());
                pending.extend(arms.iter().map(|arm| &arm.body));
            }
            _ => {}
        }
    }
    names
}

#[implements("FR-025-AC-22", "FR-025-AC-23")]
fn clause_union_payload_groups(
    term: &ClauseTerm,
    view: &ClauseGraphView<'_>,
) -> Option<(Vec<V2ClauseArgumentGroup>, Option<V2ClauseArgumentGroup>)> {
    let mut pending = vec![term];
    let mut groups = BTreeMap::new();
    let mut returned = None;
    while let Some(term) = pending.pop() {
        match term {
            ClauseTerm::Operation { arguments, .. } => pending.extend(arguments),
            ClauseTerm::IntegerDivision {
                dividend, divisor, ..
            } => pending.extend([dividend.as_ref(), divisor.as_ref()]),
            ClauseTerm::OptionValue { .. } => {}
            ClauseTerm::Let { value, body, .. } => {
                pending.extend([value.as_ref(), body.as_ref()]);
            }
            ClauseTerm::If {
                condition,
                then,
                other,
            } => pending.extend([condition.as_ref(), then.as_ref(), other.as_ref()]),
            ClauseTerm::Case {
                scrutinee,
                payloads,
                arms,
            } => {
                if payloads.iter().any(|payload| !payload.is_empty()) {
                    let parameter_node_id =
                        payloads
                            .iter()
                            .flatten()
                            .find_map(|input| match &input.leaf {
                                ClauseLeaf::UnionPayload {
                                    parameter_node_id, ..
                                } => Some(parameter_node_id),
                                _ => None,
                            })?;
                    let semantic_type = &view.node(parameter_node_id)?.semantic_type;
                    let member_specs = union_members(view.package(), view, semantic_type)?;
                    if member_specs.len() != payloads.len() {
                        return None;
                    }
                    let parameter = scrutinee.name.clone();
                    let result = scrutinee.side == ClauseInputSide::Result;
                    let prefix = if result { "result" } else { "parameter" };
                    let draw = format!("{prefix}_{parameter}");
                    let mut payload_members = Vec::with_capacity(payloads.len());
                    for ((member, arity), payload) in member_specs.iter().zip(payloads) {
                        if payload.len() != *arity {
                            return None;
                        }
                        let mut components = Vec::with_capacity(payload.len());
                        for (component, input) in payload.iter().enumerate() {
                            if input.side != scrutinee.side
                                || input.name != parameter
                                || !matches!(&input.leaf, ClauseLeaf::UnionPayload {
                                    parameter_node_id: owner, member: label, component: ordinal
                                } if owner == parameter_node_id && label == member && *ordinal == component)
                            {
                                return None;
                            }
                            let domain = match view
                                .package()
                                .model_variant_payload_member_type(semantic_type, member)?
                            {
                                CheckedMemberType::Boolean
                                    if input.boolean && (input.lower, input.upper) == (0, 1) =>
                                {
                                    SymbolicBounds::Boolean
                                }
                                CheckedMemberType::IntRange { lower, upper }
                                    if !input.boolean
                                        && (input.lower, input.upper) == (lower, upper)
                                        && lower <= upper =>
                                {
                                    SymbolicBounds::Integer {
                                        minimum: i64::try_from(lower).ok()?,
                                        maximum: i64::try_from(upper).ok()?,
                                    }
                                }
                                _ => return None,
                            };
                            components.push(V2ClauseUnionPayloadComponent {
                                component,
                                draw: format!("{draw}_member_{member}_component_{component}"),
                                domain,
                            });
                        }
                        payload_members.push(V2ClauseUnionPayloadMember {
                            member: member.clone(),
                            components,
                        });
                    }
                    let group = V2ClauseArgumentGroup::Union {
                        parameter: parameter.clone(),
                        draw,
                        declaration: view.package().structural_key(semantic_type)?.clone(),
                        members: matched_union_members(view, semantic_type, semantic_type)?,
                        parameter_node_id: Some(parameter_node_id.clone()),
                        parameter_slot: None,
                        payloads: Some(payload_members),
                    };
                    let previous = if result {
                        returned.replace(group.clone())
                    } else {
                        groups.insert(parameter, group.clone())
                    };
                    if previous.is_some_and(|previous| previous != group) {
                        return None;
                    }
                }
                pending.extend(arms.iter().map(|arm| &arm.body));
            }
            _ => {}
        }
    }
    Some((groups.into_values().collect(), returned))
}

/// The first refusal the depth-first, left-to-right walk of a clause body meets.
enum ClauseRefusal {
    Operator {
        operation_identity: String,
        node: Option<CheckedNodeId>,
    },
    RequiresBound(CheckedNodeId),
    Control {
        reason: V2ClauseControlReason,
        operation_identity: String,
        node: Option<CheckedNodeId>,
    },
    Option {
        reason: OptionNotLoweredReason,
        detail: String,
        node: Option<CheckedNodeId>,
    },
    Function {
        function_name: String,
        reason: V2ClauseFunctionRefusalReason,
    },
    Stopped(filament_exact::Stop),
}

struct FunctionTarget<'a> {
    package: &'a CheckedPackageV2,
    package_id: String,
    node_id: CheckedNodeId,
    function_name: String,
    body: CheckedNodeId,
    parameters: Vec<CheckedNodeId>,
    recursion: Option<crate::core::ir::clause::FunctionRecursion>,
    _callable_read: filament_contract_model::CheckedCallableBoundedRead,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Family {
    Boolean,
    Integer,
    Decimal,
    Other,
}

impl Family {
    fn native_scalar(self) -> bool {
        matches!(self, Self::Boolean | Self::Integer)
    }
}

fn type_family(
    view: &ClauseGraphView<'_>,
    package: &CheckedPackageV2,
    type_node: &CheckedNodeId,
) -> Family {
    match view.kind_in(package, type_node) {
        Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean)) => Family::Boolean,
        Some(
            CheckedNodeKind::ScalarType(ScalarTypeForm::Decimal)
            | CheckedNodeKind::BoundedDomain(
                filament_contract_model::BoundedDomainForm::DecimalRange,
            ),
        ) => Family::Decimal,
        Some(
            CheckedNodeKind::ScalarType(ScalarTypeForm::Integer)
            | CheckedNodeKind::BoundedDomain(
                filament_contract_model::BoundedDomainForm::IntegerRange,
            ),
        ) => Family::Integer,
        _ => Family::Other,
    }
}

/// The value family of a checked term: a literal's own kind, an application's result type and a
/// referenced node's semantic type.
fn term_family(
    view: &ClauseGraphView<'_>,
    package: &CheckedPackageV2,
    term: &CheckedTerm,
) -> Family {
    match term {
        CheckedTerm::Literal { value_kind, .. } => match value_kind {
            LiteralKind::Boolean => Family::Boolean,
            LiteralKind::Integer => Family::Integer,
            LiteralKind::Decimal => Family::Decimal,
            _ => Family::Other,
        },
        CheckedTerm::Reference { target } => {
            view.node_in(package, target).map_or(Family::Other, |node| {
                type_family(view, package, &node.semantic_type)
            })
        }
        CheckedTerm::Application { result_type, .. } => type_family(view, package, result_type),
        _ => Family::Other,
    }
}

/// The shape check of one control application, run on entering its node before its operands are
/// walked. Returns the reason it is refused, or the terms its operands contribute to the walk in
/// source order.
fn control_operands<'a>(
    view: &ClauseGraphView<'a>,
    package: &'a CheckedPackageV2,
    identity: &str,
    arguments: &'a [CheckedTerm],
    parameters: &[CheckedNodeId],
    value_clause: bool,
) -> Result<Vec<&'a CheckedTerm>, V2ClauseControlReason> {
    match (identity, arguments) {
        (CONTROL_LET, [CheckedTerm::Binding { value, .. }, body]) => {
            let family = term_family(view, package, value);
            if !(family.native_scalar() || value_clause && family == Family::Decimal) {
                return Err(V2ClauseControlReason::LetValueNotNativeScalar);
            }
            Ok(vec![value.as_ref(), body])
        }
        (CONTROL_IF, [_, then, other]) => {
            if !term_family(view, package, then).native_scalar()
                || !term_family(view, package, other).native_scalar()
            {
                return Err(V2ClauseControlReason::IfBranchNotNativeScalar);
            }
            Ok(arguments.iter().collect())
        }
        (CONTROL_CASE, [scrutinee, arms @ ..]) => {
            let scrutinee_id = match scrutinee {
                CheckedTerm::Reference { target } if parameters.contains(target) => Some(target),
                _ => None,
            };
            let Some(scrutinee_id) = scrutinee_id else {
                return Err(V2ClauseControlReason::CaseScrutineeNotParameter);
            };
            let semantic_type = &view
                .node_in(package, scrutinee_id)
                .ok_or(V2ClauseControlReason::CaseScrutineeNotParameter)?
                .semantic_type;
            let declared = union_members(package, view, semantic_type);
            let Some(members) = declared else {
                return Err(V2ClauseControlReason::CaseScrutineeNotParameter);
            };
            for (member, arity) in &members {
                if *arity == 0 {
                    continue;
                }
                let supported = arms.iter().find_map(|arm| {
                    let CheckedTerm::Binding { name, value, .. } = arm else {
                        return None;
                    };
                    if name.as_ref() != member {
                        return None;
                    }
                    let CheckedTerm::Aggregate { members: parts, .. } = value.as_ref() else {
                        return None;
                    };
                    let [CheckedTerm::Aggregate {
                        members: binders, ..
                    }, _] = parts.as_slice()
                    else {
                        return None;
                    };
                    let [binder] = binders.as_slice() else {
                        return None;
                    };
                    union_payload_scalar(package, view, binder, semantic_type, member).filter(
                        |(_, lower, upper)| {
                            lower <= upper
                                && i64::try_from(*lower).is_ok()
                                && i64::try_from(*upper).is_ok()
                        },
                    )
                });
                if *arity != 1 || supported.is_none() {
                    return Err(V2ClauseControlReason::CaseUnionPayloadNotSupported);
                }
            }
            let mut bodies = Vec::with_capacity(arms.len());
            for arm in arms {
                let CheckedTerm::Binding { value, .. } = arm else {
                    continue;
                };
                let CheckedTerm::Aggregate { members: parts, .. } = value.as_ref() else {
                    continue;
                };
                let [_, body] = parts.as_slice() else {
                    continue;
                };
                if !term_family(view, package, body).native_scalar() {
                    return Err(V2ClauseControlReason::CaseArmNotNativeScalar);
                }
                bodies.push(body);
            }
            Ok(bodies)
        }
        _ => Ok(arguments.iter().collect()),
    }
}

fn unsupported_checked_clause_operator(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    kind: ObligationKind,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Option<ClauseRefusal> {
    let [declared, _, condition] = application(
        view.package().term(clause)?,
        ApplicationOperator::StateClause,
        "filament.op.state.clause",
    )?
    else {
        return None;
    };
    // The case may read a postcondition's declared result. Signature validation checks its role.
    let parameters = match declared {
        CheckedTerm::Aggregate { members, .. } => members
            .iter()
            .skip(1)
            .filter_map(reference)
            .filter(|id| {
                view.package()
                    .parameter_declaration(id)
                    .is_ok_and(|declaration| {
                        declaration.name.as_ref() != "result"
                            || kind == ObligationKind::Postcondition
                    })
            })
            .cloned()
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    unsupported_condition_operator(view, condition, None, &parameters, false, bounds, storage)
}

/// True for an admitted tuple-position projection of an Option payload whose declaration is
/// the same tuple type named by the checked projection operation.
#[implements("FR-054-AC-24")]
fn option_tuple_projection(
    package: &CheckedPackageV2,
    view: &ClauseGraphView<'_>,
    operation: &filament_contract_model::CheckedApplicationOperation,
    arguments: &[CheckedTerm],
) -> bool {
    let Some(CheckedOperationMember::Position { declaration, .. }) =
        operation.read().ok().and_then(|read| read.member)
    else {
        return false;
    };
    let [tuple_value] = arguments else {
        return false;
    };
    let read = match tuple_value {
        CheckedTerm::Reference { target } => package.term(target),
        other => Some(other),
    };
    let Some(CheckedTerm::Application {
        operation: option_operation,
        arguments,
        ..
    }) = read
    else {
        return false;
    };
    if option_operation.identity() != Some(OPTION_VALUE) {
        return false;
    }
    let [option_value] = arguments.as_slice() else {
        return false;
    };
    let Some(option_id) = reference(option_value) else {
        return false;
    };
    let Some(option_node) = view.node_in(package, option_id) else {
        return false;
    };
    option_payload_in(package, view, &option_node.semantic_type) == Some(declaration)
}

fn plain_tuple_parameter_projection(
    view: &ClauseGraphView<'_>,
    operation: &filament_contract_model::CheckedApplicationOperation,
    arguments: &[CheckedTerm],
) -> bool {
    let Some(CheckedOperationMember::Position {
        declaration,
        position,
    }) = operation.read().ok().and_then(|read| read.member)
    else {
        return false;
    };
    let Ok(position) = usize::try_from(position.to_u64().unwrap_or(u64::MAX)) else {
        return false;
    };
    let [operand] = arguments else {
        return false;
    };
    let Some(target) = tuple_parameter_target(view.package(), operand, &declaration) else {
        return false;
    };
    let Some(node) = view.node(&target) else {
        return false;
    };
    if node.semantic_type != *declaration
        || &*node.node_tag != "value"
        || &*node.semantic_form != "parameter"
    {
        return false;
    }
    let Some(position) = view
        .tuple_shape(&declaration)
        .and_then(|shape| shape.positions.get(position).cloned())
    else {
        return false;
    };
    matches!(
        position,
        TuplePosition::Boolean | TuplePosition::Integer { .. }
    )
}

fn tuple_parameter_target(
    package: &CheckedPackageV2,
    operand: &CheckedTerm,
    declaration: &CheckedNodeId,
) -> Option<CheckedNodeId> {
    if let Some(target) = reference(operand) {
        return Some(target.clone());
    }
    let read = match operand {
        CheckedTerm::Reference { target } => package.term(target)?,
        other => other,
    };
    let CheckedTerm::Application {
        operation,
        arguments,
        result_type,
        ..
    } = read
    else {
        return None;
    };
    if operation.identity()? != "filament.op.model.deref" || result_type != declaration {
        return None;
    }
    let [subject] = arguments.as_slice() else {
        return None;
    };
    reference(subject).cloned()
}

fn tuple_field_projection(
    package: &CheckedPackageV2,
    view: &ClauseGraphView<'_>,
    operation: &filament_contract_model::CheckedApplicationOperation,
    arguments: &[CheckedTerm],
) -> bool {
    let Some(CheckedOperationMember::Position {
        declaration,
        position,
    }) = operation.read().ok().and_then(|read| read.member)
    else {
        return false;
    };
    let Ok(position) = usize::try_from(position.to_u64().unwrap_or(u64::MAX)) else {
        return false;
    };
    let Some(slot) = view
        .tuple_shape(&declaration)
        .and_then(|shape| shape.positions.get(position).cloned())
    else {
        return false;
    };
    if !matches!(slot, TuplePosition::Boolean | TuplePosition::Integer { .. }) {
        return false;
    }
    let [operand] = arguments else {
        return false;
    };
    let Some(mut tuple_field) = (match operand {
        CheckedTerm::Reference { target } => package.term(target).cloned(),
        other => Some(other.clone()),
    }) else {
        return false;
    };
    if let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = &tuple_field
    {
        if operation.identity() == Some("filament.op.state.pre") {
            let [field] = arguments.as_slice() else {
                return false;
            };
            tuple_field = match field {
                CheckedTerm::Reference { target } => match package.term(target) {
                    Some(field) => field.clone(),
                    None => return false,
                },
                other => other.clone(),
            };
        }
    }
    let CheckedTerm::Application {
        operation: field_operation,
        arguments,
        result_type,
        ..
    } = &tuple_field
    else {
        return false;
    };
    result_type == declaration
        && field_operation.projection_field().ok().flatten().is_some()
        && arguments.len() == 1
}

#[implements("FR-015-AC-190", "FR-015-AC-183")]
fn unsupported_condition_operator<'a>(
    view: &ClauseGraphView<'a>,
    condition: &'a CheckedTerm,
    node: Option<&CheckedNodeId>,
    parameters: &[CheckedNodeId],
    value_clause: bool,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Option<ClauseRefusal> {
    struct Pending<'a> {
        package: &'a CheckedPackageV2,
        package_identity: String,
        term: &'a CheckedTerm,
        node: Option<CheckedNodeId>,
        parameters: Vec<CheckedNodeId>,
        value_clause: bool,
        functions: Vec<(String, CheckedNodeId)>,
    }
    let mut terms = vec![Pending {
        package: view.package(),
        package_identity: view.package().name().to_owned(),
        term: condition,
        node: node.cloned(),
        parameters: parameters.to_vec(),
        value_clause,
        functions: Vec::new(),
    }];
    let mut visited = BTreeSet::new();
    while let Some(current) = terms.pop() {
        if let Err(stop) = bounds.poll() {
            return Some(ClauseRefusal::Stopped(stop));
        }
        let mut push_term = |term: &'a CheckedTerm,
                             node: Option<CheckedNodeId>,
                             package: &'a CheckedPackageV2,
                             package_identity: &str,
                             parameters: &[CheckedNodeId],
                             value_clause: bool,
                             functions: &[(String, CheckedNodeId)]| {
            terms.push(Pending {
                package,
                package_identity: package_identity.to_owned(),
                term,
                node,
                parameters: parameters.to_vec(),
                value_clause,
                functions: functions.to_vec(),
            });
        };
        match current.term {
            CheckedTerm::Reference { target } => {
                let visit_key = (current.package_identity.clone(), target.clone());
                if visited.insert(visit_key) {
                    if !current.value_clause
                        && current.parameters.contains(target)
                        && current
                            .package
                            .parameter_declaration(target)
                            .is_ok_and(|decl| decl.name.as_ref() != "result")
                    {
                        let ty = &view.node_in(current.package, target)?.semantic_type;
                        if unbounded_integer(view, ty) {
                            return Some(ClauseRefusal::RequiresBound(ty.clone()));
                        }
                    }
                    push_term(
                        current.package.term(target)?,
                        Some(target.clone()),
                        current.package,
                        &current.package_identity,
                        &current.parameters,
                        current.value_clause,
                        &current.functions,
                    );
                }
            }
            CheckedTerm::Application {
                operation,
                arguments,
                result_type,
                ..
            } => {
                let identity = operation.identity()?;
                if matches!(
                    identity,
                    "filament.op.numeric.convert" | "filament.op.numeric.narrow"
                ) {
                    let decimal_conversion = value_clause
                        && identity == "filament.op.numeric.convert"
                        && type_family(view, current.package, result_type) == Family::Decimal;
                    let literal_narrow = identity == "filament.op.numeric.narrow"
                        && match arguments.as_slice() {
                            [CheckedTerm::Reference { target }] => matches!(
                                current.package.term(target),
                                Some(CheckedTerm::Literal {
                                    value_kind: LiteralKind::Integer,
                                    ..
                                })
                            ),
                            [CheckedTerm::Literal {
                                value_kind: LiteralKind::Integer,
                                ..
                            }] => true,
                            _ => false,
                        };
                    if !decimal_conversion
                        && (!view.integer_conversion_in(current.package, arguments, result_type)
                            || (value_clause
                                && identity == "filament.op.numeric.narrow"
                                && !literal_narrow))
                    {
                        return Some(ClauseRefusal::Operator {
                            operation_identity: identity.to_owned(),
                            node: current.node.clone(),
                        });
                    }
                }
                if identity == "filament.op.record.project" {
                    if !value_clause && unbounded_integer(view, result_type) {
                        return Some(ClauseRefusal::RequiresBound(result_type.clone()));
                    }
                    // A projection of an option payload (FR-054-AC-8) walks its option read.
                    if let [argument] = arguments.as_slice() {
                        let read = match argument {
                            CheckedTerm::Reference { target } => current.package.term(target),
                            other => Some(other),
                        };
                        if matches!(
                            read,
                            Some(CheckedTerm::Application { operation, .. })
                                if operation.identity() == Some(OPTION_VALUE)
                        ) {
                            push_term(
                                argument,
                                None,
                                current.package,
                                &current.package_identity,
                                &current.parameters,
                                current.value_clause,
                                &current.functions,
                            );
                        }
                    }
                    continue;
                }
                if identity == "filament.op.tuple.project"
                    && (option_tuple_projection(current.package, view, operation, arguments)
                        || plain_tuple_parameter_projection(view, operation, arguments)
                        || tuple_field_projection(current.package, view, operation, arguments))
                {
                    for term in arguments.iter().rev() {
                        push_term(
                            term,
                            None,
                            current.package,
                            &current.package_identity,
                            &current.parameters,
                            current.value_clause,
                            &current.functions,
                        );
                    }
                    continue;
                }
                if identity == "filament.op.state.pre" {
                    // A pre-state field read needs the same finite declaration as a current read.
                    for argument in arguments.iter().rev() {
                        push_term(
                            argument,
                            None,
                            current.package,
                            &current.package_identity,
                            &current.parameters,
                            current.value_clause,
                            &current.functions,
                        );
                    }
                    continue;
                }
                if identity == "filament.op.model.deref" {
                    continue;
                }
                if identity.starts_with("filament.op.option.") {
                    if let Some(refusal) = option_refusal(
                        view,
                        current.package,
                        identity,
                        arguments,
                        current.node.as_ref(),
                    ) {
                        return Some(refusal);
                    }
                }
                if identity == "filament.op.function.call" {
                    let target = match resolve_function_target(
                        view,
                        current.package,
                        &current.package_identity,
                        view.package().name(),
                        arguments,
                        bounds,
                        storage,
                    ) {
                        Ok(target) => target,
                        Err(refusal) => return Some(refusal),
                    };
                    let function_identity = (target.package_id.clone(), target.node_id.clone());
                    if target.recursion.is_some() {
                        // A recursive function may be nested below ordinary helpers, but only
                        // the active recursive declaration may make a direct self-call. Inspect
                        // the exact active declaration identities so `wrapper -> countdown`
                        // remains admissible while `countdown -> helper -> countdown` and
                        // nested or mutual recursion remain typed refusals.
                        let active_recursive =
                            current.functions.iter().rev().find(|(package, id)| {
                                package == view.package().name()
                                    && matches!(
                                        view.kind_in_exact(view.package(), id),
                                        Some(CheckedNodeKind::Function(
                                            FunctionForm::RecursiveFunction
                                        ))
                                    )
                            });
                        if active_recursive.is_some_and(|active| {
                            active != &function_identity
                                || current.functions.last() != Some(&function_identity)
                        }) {
                            return Some(ClauseRefusal::Function {
                                function_name: target.function_name,
                                reason: V2ClauseFunctionRefusalReason::Recursive,
                            });
                        }
                    }
                    if current.functions.contains(&function_identity) {
                        let direct_self_call = current.functions.last() == Some(&function_identity)
                            && current.package_identity == target.package_id
                            && target.recursion.is_some_and(|recursion| {
                                recursive_argument_strictly_decreases(
                                    current.package,
                                    &target.parameters,
                                    arguments,
                                    recursion,
                                )
                            });
                        if !direct_self_call {
                            return Some(ClauseRefusal::Function {
                                function_name: target.function_name,
                                reason: V2ClauseFunctionRefusalReason::Recursive,
                            });
                        }
                        // The recursive edge is admitted only after checking its exact decrease
                        // shape. Its arguments still pass through ordinary operator admission.
                        for argument in arguments.iter().skip(1).rev() {
                            push_term(
                                argument,
                                None,
                                current.package,
                                &current.package_identity,
                                &current.parameters,
                                current.value_clause,
                                &current.functions,
                            );
                        }
                        continue;
                    }
                    let mut functions = current.functions.clone();
                    functions.push(function_identity);
                    // The worklist is LIFO. Push the body first so each call-site argument is
                    // visited, left to right, before entering the callee body.
                    push_term(
                        target.package.term(&target.body)?,
                        Some(target.body),
                        target.package,
                        &target.package_id,
                        &target.parameters,
                        true,
                        &functions,
                    );
                    for argument in arguments.iter().skip(1).rev() {
                        push_term(
                            argument,
                            None,
                            current.package,
                            &current.package_identity,
                            &current.parameters,
                            current.value_clause,
                            &current.functions,
                        );
                    }
                    continue;
                }
                if matches!(identity, CONTROL_LET | CONTROL_IF | CONTROL_CASE) {
                    match control_operands(
                        view,
                        current.package,
                        identity,
                        arguments,
                        &current.parameters,
                        current.value_clause,
                    ) {
                        Ok(operands) => {
                            for term in operands.into_iter().rev() {
                                push_term(
                                    term,
                                    None,
                                    current.package,
                                    &current.package_identity,
                                    &current.parameters,
                                    current.value_clause,
                                    &current.functions,
                                );
                            }
                            continue;
                        }
                        Err(reason) => {
                            return Some(ClauseRefusal::Control {
                                reason,
                                operation_identity: identity.to_owned(),
                                node: current.node.clone(),
                            });
                        }
                    }
                }
                if !supported_clause_operator(identity)
                    && !(current.value_clause
                        && matches!(
                            identity,
                            "filament.op.integer.div"
                                | "filament.op.decimal.mul"
                                | "filament.op.decimal.eq"
                                | "filament.op.numeric.convert_rounding"
                        ))
                    && identity != "filament.op.numeric.narrow"
                {
                    return Some(ClauseRefusal::Operator {
                        operation_identity: identity.to_owned(),
                        node: current.node.clone(),
                    });
                }
                for argument in arguments.iter().rev() {
                    push_term(
                        argument,
                        None,
                        current.package,
                        &current.package_identity,
                        &current.parameters,
                        current.value_clause,
                        &current.functions,
                    );
                }
            }
            _ => {}
        }
    }
    None
}

fn unbounded_integer(view: &ClauseGraphView<'_>, ty: &CheckedNodeId) -> bool {
    view.kind(ty) == Some(CheckedNodeKind::ScalarType(ScalarTypeForm::Integer))
}

/// The harness variable of each physical draw of an option parameter: the presence draw, then the
/// payload leaves in ascending path order.
fn option_symbolics(name: &str, leaves: &[OptionLeaf]) -> Vec<(ClauseLeaf, String)> {
    let mut draws = vec![(
        ClauseLeaf::Presence,
        format!("parameter_{name}_present_current"),
    )];
    draws.extend(leaves.iter().map(|leaf| {
        let suffix = if leaf.path.is_empty() {
            "_value".to_owned()
        } else {
            format!("_value_{}", leaf.path)
        };
        (
            ClauseLeaf::Payload(leaf.path.clone()),
            format!("parameter_{name}{suffix}_current"),
        )
    }));
    draws
}

/// The refusal of one `filament.op.option.*` application, from its operation and the shape of the
/// option it reads (FR-054-AC-10 to FR-054-AC-13). `None` when it is lowered, or when the clause is
/// refused later by the generic `V2ClauseConditionNotRendered` because of its clause context.
fn option_refusal(
    view: &ClauseGraphView<'_>,
    package: &CheckedPackageV2,
    identity: &str,
    arguments: &[CheckedTerm],
    node: Option<&CheckedNodeId>,
) -> Option<ClauseRefusal> {
    let at_option = |(reason, detail)| ClauseRefusal::Option {
        reason,
        detail,
        node: node.cloned(),
    };
    if let Some(refusal) = operation_refusal(identity) {
        return Some(at_option(refusal));
    }
    let [operand] = arguments else {
        return None;
    };
    // A record field read through a projection admits the `null` state besides present and absent.
    let read = match operand {
        CheckedTerm::Reference { target } => package.term(target)?,
        other => other,
    };
    if let CheckedTerm::Application { operation, .. } = read {
        if operation.identity()? == "filament.op.record.project" {
            return Some(at_option((
                OptionNotLoweredReason::NullablePresence,
                "filament.op.record.project".to_owned(),
            )));
        }
    }
    let target = reference(operand)?;
    let node = view.node_in(package, target)?;
    match crate::core::ir::clause::option_shape_in(package, view, &node.semantic_type)? {
        OptionShape::Unbounded(unbounded_type) => {
            Some(ClauseRefusal::RequiresBound(unbounded_type))
        }
        shape => shape_refusal(shape).map(at_option),
    }
}

#[cfg(test)]
fn function_call_refusal(
    view: &ClauseGraphView<'_>,
    arguments: &[CheckedTerm],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Option<ClauseRefusal> {
    resolve_function_target(
        view,
        view.package(),
        view.package().name(),
        view.package().name(),
        arguments,
        bounds,
        storage,
    )
    .err()
}

fn require_evaluable_function(
    function_name: String,
    callable: Option<filament_contract_model::CheckedCallable>,
) -> Result<filament_contract_model::CheckedCallable, (String, V2ClauseFunctionRefusalReason)> {
    callable.ok_or((
        function_name,
        V2ClauseFunctionRefusalReason::CallNotEvaluable,
    ))
}

fn function_refusal(function_name: String, reason: V2ClauseFunctionRefusalReason) -> ClauseRefusal {
    ClauseRefusal::Function {
        function_name,
        reason,
    }
}

fn read_callable_bounded(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    function_name: &str,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<filament_contract_model::CheckedCallableBoundedRead, ClauseRefusal> {
    package
        .source_callable_bounded(node, bounds, storage)
        .map_err(|error| match error {
            filament_contract_model::CheckedCallableBoundedError::Stopped(stop) => {
                ClauseRefusal::Stopped(stop)
            }
            filament_contract_model::CheckedCallableBoundedError::Refused(_) => function_refusal(
                function_name.to_owned(),
                V2ClauseFunctionRefusalReason::CallNotEvaluable,
            ),
        })
}

#[implements("FR-015-AC-190")]
fn resolve_function_target<'a>(
    view: &ClauseGraphView<'a>,
    caller: &'a CheckedPackageV2,
    caller_package_id: &str,
    root_package_id: &str,
    arguments: &[CheckedTerm],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<FunctionTarget<'a>, ClauseRefusal> {
    let target_name = |node: &CheckedNodeId| {
        node.path
            .iter()
            .rev()
            .find_map(|segment| match segment {
                filament_contract_model::CheckedNodePathSegment::Name(name) => {
                    Some(name.to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| format!("{}#{}", node.package, node.ordinal))
    };
    let callee = arguments.first().ok_or_else(|| {
        function_refusal(
            "<missing-callee>".to_owned(),
            V2ClauseFunctionRefusalReason::TargetNotAdmitted,
        )
    })?;
    let (package, package_id, node_id) = match callee {
        CheckedTerm::Reference { target } => (caller, caller_package_id.to_owned(), target),
        CheckedTerm::DependencyReference { package, node } => {
            let dependency = view.dependency(caller, package).ok_or_else(|| {
                function_refusal(
                    target_name(node),
                    V2ClauseFunctionRefusalReason::DependencyNotSelected,
                )
            })?;
            (dependency, package.to_string(), node)
        }
        _ => {
            return Err(function_refusal(
                "<invalid-callee>".to_owned(),
                V2ClauseFunctionRefusalReason::TargetNotAdmitted,
            ));
        }
    };
    let function_node = view.node_in_exact(package, node_id).ok_or_else(|| {
        function_refusal(
            target_name(node_id),
            V2ClauseFunctionRefusalReason::TargetNotAdmitted,
        )
    })?;
    let function_name = function_node
        .declaration
        .as_ref()
        .map(|declaration| {
            declaration
                .qualified_name
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<_>>()
                .join("::")
        })
        .unwrap_or_else(|| target_name(node_id));
    let callable_read = read_callable_bounded(package, node_id, &function_name, bounds, storage)?;
    let callable =
        require_evaluable_function(function_name.clone(), callable_read.callable().cloned())
            .map_err(|(name, reason)| function_refusal(name, reason))?;
    let recursion =
        match view.kind_in_exact(package, node_id) {
            Some(CheckedNodeKind::Function(FunctionForm::RecursiveFunction))
                if function_node.recursion_group.is_some() =>
            {
                if package_id != root_package_id {
                    return Err(function_refusal(
                        function_name,
                        V2ClauseFunctionRefusalReason::Recursive,
                    ));
                }
                Some(
                    crate::core::ir::clause::function_recursion_measure(
                        package,
                        view,
                        node_id,
                        &callable.parameters,
                    )
                    .ok_or_else(|| {
                        function_refusal(
                            function_name.clone(),
                            V2ClauseFunctionRefusalReason::Recursive,
                        )
                    })?,
                )
            }
            Some(CheckedNodeKind::Function(
                FunctionForm::PureFunction | FunctionForm::Predicate,
            )) if function_node.recursion_group.is_none() => None,
            Some(CheckedNodeKind::Function(FunctionForm::RecursiveFunction)) => {
                return Err(function_refusal(
                    function_name,
                    V2ClauseFunctionRefusalReason::Recursive,
                ));
            }
            _ => {
                return Err(function_refusal(
                    function_name,
                    V2ClauseFunctionRefusalReason::TargetNotAdmitted,
                ));
            }
        };
    if recursion.is_some_and(|recursion| {
        recursion
            .maximum
            .checked_add(1)
            .is_none_or(|bound| bound > crate::kani::generate::outcome::MAX_OBLIGATION_UNWIND)
    }) {
        return Err(function_refusal(
            function_name,
            V2ClauseFunctionRefusalReason::Recursive,
        ));
    }
    Ok(FunctionTarget {
        package,
        package_id,
        node_id: node_id.clone(),
        function_name,
        body: callable.body,
        parameters: callable.parameters,
        recursion,
        _callable_read: callable_read,
    })
}

#[implements("FR-015-AC-190")]
fn recursive_argument_strictly_decreases(
    package: &CheckedPackageV2,
    parameters: &[CheckedNodeId],
    call_arguments: &[CheckedTerm],
    recursion: crate::core::ir::clause::FunctionRecursion,
) -> bool {
    let Some(parameter) = parameters.get(recursion.measure_parameter) else {
        return false;
    };
    let Some(argument) = call_arguments.get(recursion.measure_parameter + 1) else {
        return false;
    };
    // The checked reader wraps function arguments in their declared numeric type. Follow only
    // checked references and the two admitted integer conversions; the arithmetic shape itself
    // remains the exact `parameter - positive integer literal` form.
    let mut expression = argument;
    let mut visited = BTreeSet::new();
    loop {
        match expression {
            CheckedTerm::Reference { target } => {
                if !visited.insert(target.clone()) {
                    return false;
                }
                let Some(term) = package.term(target) else {
                    return false;
                };
                expression = term;
            }
            CheckedTerm::Application {
                operation,
                arguments,
                ..
            } if matches!(
                operation.identity(),
                Some("filament.op.numeric.convert" | "filament.op.numeric.narrow")
            ) =>
            {
                let [inner] = arguments.as_slice() else {
                    return false;
                };
                expression = inner;
            }
            _ => break,
        }
    }
    let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = expression
    else {
        return false;
    };
    if operation.identity() != Some("filament.op.integer.sub") {
        return false;
    }
    let [left, right] = arguments.as_slice() else {
        return false;
    };
    // Compare the checked parameter identity before looking up a referenced node. Parameter
    // nodes have declaration bodies of their own; dereferencing one would replace the call's
    // direct parameter reference with that declaration aggregate and lose the proof.
    if !matches!(left, CheckedTerm::Reference { target } if target == parameter) {
        return false;
    }
    let right = match right {
        CheckedTerm::Reference { target } => package.term(target).unwrap_or(right),
        _ => right,
    };
    literal(right, LiteralKind::Integer)
        .and_then(|spelling| spelling.parse::<i128>().ok())
        .is_some_and(|amount| amount > 0)
}

#[cfg(test)]
mod function_call_refusal_tests {
    use super::*;

    fn recursive_call_arguments<'a>(
        package: &'a CheckedPackageV2,
        term: &'a CheckedTerm,
        function_id: &CheckedNodeId,
        visited: &mut BTreeSet<CheckedNodeId>,
    ) -> Option<&'a [CheckedTerm]> {
        match term {
            CheckedTerm::Reference { target } if visited.insert(target.clone()) => package
                .term(target)
                .and_then(|term| recursive_call_arguments(package, term, function_id, visited)),
            CheckedTerm::Application {
                operation,
                arguments,
                ..
            } => {
                if operation.identity() == Some("filament.op.function.call")
                    && matches!(arguments.first(), Some(CheckedTerm::Reference { target }) if target == function_id)
                {
                    return Some(arguments);
                }
                arguments.iter().find_map(|argument| {
                    recursive_call_arguments(package, argument, function_id, visited)
                })
            }
            CheckedTerm::Aggregate { members, .. } => members
                .iter()
                .find_map(|member| recursive_call_arguments(package, member, function_id, visited)),
            CheckedTerm::Binding { value, .. } => {
                recursive_call_arguments(package, value, function_id, visited)
            }
            _ => None,
        }
    }

    #[test]
    fn signature_only_callee_is_typed_as_not_evaluable() {
        assert!(matches!(
            require_evaluable_function("UnderOne".to_owned(), None),
            Err((function_name, V2ClauseFunctionRefusalReason::CallNotEvaluable))
                if function_name == "UnderOne"
        ));
    }

    #[ix_trace_rs::trace("FR-015-AC-190", "TC-025")]
    #[test]
    fn imported_callee_refusal_retains_its_function_name() {
        let (package, _) =
            native_twin::Twin::with_bounded_amount_implication_condition("result = (amount >= 0)")
                .emitted_package("BalanceNeverDrops");
        let view = ClauseGraphView::new(&package);
        let node = CheckedNodeId {
            package: "test:function-library".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                "same".into(),
            )],
            ordinal: 0,
        };
        let arguments = [CheckedTerm::DependencyReference {
            package: "test:function-library".into(),
            node,
        }];
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);

        assert!(matches!(
            function_call_refusal(&view, &arguments, &bounds, &storage),
            Some(ClauseRefusal::Function {
                function_name,
                reason: V2ClauseFunctionRefusalReason::DependencyNotSelected,
            }) if function_name == "same"
        ));
    }

    #[ix_trace_rs::trace("FR-015-AC-190", "TC-025")]
    #[test]
    fn recursion_edge_requires_the_exact_parameter_then_positive_literal_subtraction() {
        let (package, _) = native_twin::Twin::with_bounded_other_precondition_condition(
            "countdown(3)",
        )
        .with_model_profile_declaration(
            "function countdown using v(x: Int[0, 3]): Boolean pure decreases(x) { if x = 0 then true else countdown(x - 1) }\n",
        )
        .emitted_package("OtherBelowLimit");
        let function = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration
                        .qualified_name
                        .iter()
                        .map(AsRef::as_ref)
                        .eq(["countdown"])
                })
            })
            .expect("the checked recursive declaration");
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let callable_read = package
            .source_callable_bounded(&function.node_id, &bounds, &storage)
            .expect("the source-owned recursive callable stays within the explicit owners");
        let callable = callable_read
            .callable()
            .cloned()
            .expect("the source-owned recursive function");
        let recursion = crate::core::ir::clause::function_recursion_measure(
            &package,
            &ClauseGraphView::new(&package),
            &function.node_id,
            &callable.parameters,
        )
        .expect("the checked finite decreases parameter");
        let body = package
            .term(&callable.body)
            .expect("the checked function body");
        let arguments =
            recursive_call_arguments(&package, body, &function.node_id, &mut BTreeSet::new())
                .expect("the checked self-call with ordered arguments");
        assert!(recursive_argument_strictly_decreases(
            &package,
            &callable.parameters,
            arguments,
            recursion,
        ));

        let mut nondecreasing = arguments.to_vec();
        nondecreasing[recursion.measure_parameter + 1] = CheckedTerm::Reference {
            target: callable.parameters[recursion.measure_parameter].clone(),
        };
        assert!(!recursive_argument_strictly_decreases(
            &package,
            &callable.parameters,
            &nondecreasing,
            recursion,
        ));
    }
}

/// The refusal of an option operation other than `present` and `value`.
fn operation_refusal(identity: &str) -> Option<(OptionNotLoweredReason, String)> {
    (!matches!(identity, OPTION_PRESENT | OPTION_VALUE)).then(|| {
        (
            OptionNotLoweredReason::OptionOperationNotLowered,
            identity.to_owned(),
        )
    })
}

/// The refusal of an option payload shape: `None` for the lowered shapes.
fn shape_refusal(shape: OptionShape) -> Option<(OptionNotLoweredReason, String)> {
    match shape {
        OptionShape::Leaves(_) | OptionShape::Unbounded(_) => None,
        OptionShape::NotScalar(family) => Some((OptionNotLoweredReason::PayloadNotScalar, family)),
        OptionShape::Nested => Some((OptionNotLoweredReason::NestedOption, "option".to_owned())),
    }
}

/// FR-054-AC-11 and FR-054-AC-13: these reasons are not reached through FSL (intake refuses an
/// option of an option and the checker elides `Some`), so the classifier is fed constructed input.
#[cfg(test)]
mod option_refusal_tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-054-AC-11", "TC-068")]
    #[test]
    fn tc_068_constructed_nested_shape_is_refused_nested_option() {
        assert_eq!(
            shape_refusal(OptionShape::Nested),
            Some((OptionNotLoweredReason::NestedOption, "option".to_owned()))
        );
        assert_eq!(
            shape_refusal(OptionShape::Leaves(std::sync::Arc::from([]))),
            None
        );
        assert_eq!(
            shape_refusal(OptionShape::NotScalar("text_bounds".to_owned())),
            Some((
                OptionNotLoweredReason::PayloadNotScalar,
                "text_bounds".to_owned()
            ))
        );
    }

    #[trace("FR-054-AC-13", "TC-068")]
    #[test]
    fn tc_068_constructed_other_option_operation_is_refused_not_lowered() {
        assert_eq!(
            operation_refusal("filament.op.option.some"),
            Some((
                OptionNotLoweredReason::OptionOperationNotLowered,
                "filament.op.option.some".to_owned()
            ))
        );
        assert_eq!(operation_refusal(OPTION_PRESENT), None);
        assert_eq!(operation_refusal(OPTION_VALUE), None);
    }
}

fn unsupported_clause_operator(term: &ClauseTerm) -> Option<&str> {
    match term {
        ClauseTerm::Operation {
            identity,
            arguments,
            ..
        } => {
            if !supported_clause_operator(identity) {
                return Some(identity);
            }
            arguments.iter().find_map(unsupported_clause_operator)
        }
        ClauseTerm::Let { value, body, .. } => {
            unsupported_clause_operator(value).or_else(|| unsupported_clause_operator(body))
        }
        ClauseTerm::If {
            condition,
            then,
            other,
        } => [condition, then, other]
            .into_iter()
            .find_map(|term| unsupported_clause_operator(term)),
        ClauseTerm::Case { arms, .. } => arms
            .iter()
            .find_map(|arm| unsupported_clause_operator(&arm.body)),
        _ => None,
    }
}

fn supported_clause_operator(identity: &str) -> bool {
    matches!(
        identity,
        "filament.op.boolean.and"
            | "filament.op.boolean.or"
            | "filament.op.boolean.not"
            | "filament.op.boolean.implies"
            | "filament.op.boolean.eq"
            | "filament.op.boolean.ne"
            | "filament.op.integer.eq"
            | "filament.op.integer.ne"
            | "filament.op.integer.lt"
            | "filament.op.integer.le"
            | "filament.op.integer.gt"
            | "filament.op.integer.ge"
            | "filament.op.integer.add"
            | "filament.op.integer.sub"
            | "filament.op.integer.mul"
            | "filament.op.integer.negate"
            | "filament.op.numeric.convert"
            | "filament.op.numeric.narrow"
            | "filament.op.option.present"
            | "filament.op.option.value"
    )
}

fn result_expectation_term(term: &ClauseTerm) -> Option<&ClauseTerm> {
    let ClauseTerm::Operation {
        identity,
        arguments,
        ..
    } = term
    else {
        return None;
    };
    if identity != "filament.op.boolean.eq" {
        return None;
    }
    let [left, right] = arguments.as_slice() else {
        return None;
    };
    match (left, right) {
        (ClauseTerm::Input(input), expression) | (expression, ClauseTerm::Input(input))
            if input.side == ClauseInputSide::Result && input.boolean =>
        {
            Some(expression)
        }
        _ => None,
    }
}

impl LoweredV2Clause {
    /// The clause's parameters and state reads by declared name, as a claim states them.
    pub(in crate::kani::generate) fn selection(
        &self,
    ) -> Result<V2ClauseSelection, UnsupportedObligation> {
        let bound = |lower: i128, upper: i128| {
            Ok::<_, UnsupportedObligation>((
                i64::try_from(lower).map_err(|_| UnsupportedObligation::RenderFailed)?,
                i64::try_from(upper).map_err(|_| UnsupportedObligation::RenderFailed)?,
            ))
        };
        let mut selection = V2ClauseSelection::default();
        if let Some(state) = &self.state_postcondition {
            for read in &state.reads {
                selection.state_reads.push(V2ClauseRead {
                    declaring_node_id: read.declaring_node_id.clone(),
                    field_name: read.field_name.clone(),
                    minimum: read.minimum,
                    maximum: read.maximum,
                    element: None,
                });
            }
            for parameter in &state.parameters {
                selection.parameters.push(V2ClauseParameter {
                    name: parameter.name.clone(),
                    minimum: parameter.minimum,
                    maximum: parameter.maximum,
                });
            }
            return Ok(selection);
        }
        if let Some(signature) = &self.result_postcondition {
            if signature.result.is_some() {
                for parameter in &signature.parameters {
                    let (minimum, maximum) = match parameter.scalar {
                        MachineScalar::Boolean | MachineScalar::Option { .. } => (0, 1),
                        MachineScalar::Integer { minimum, maximum } => (minimum, maximum),
                        MachineScalar::Aggregate { .. }
                        | MachineScalar::Tuple { .. }
                        | MachineScalar::Union { .. } => continue,
                    };
                    selection.parameters.push(V2ClauseParameter {
                        name: parameter.name.clone(),
                        minimum,
                        maximum,
                    });
                }
                return Ok(selection);
            }
        }
        for input in &self.oracle.descriptor.inputs {
            if self.argument_groups.iter().any(|group| {
                union::slots(group).is_some_and(|(_, members)| {
                    members.iter().any(|member| {
                        member
                            .components
                            .iter()
                            .any(|component| component.draw == input.name)
                    })
                })
            }) {
                continue;
            }
            let (minimum, maximum) = bound(input.lower, input.upper)?;
            if let Some(field) = &input.state_field {
                selection.state_reads.push(V2ClauseRead {
                    declaring_node_id: field.declaring_node_id.clone(),
                    field_name: field.field_name.clone(),
                    minimum,
                    maximum,
                    element: None,
                });
            } else {
                selection.parameters.push(V2ClauseParameter {
                    name: input.declared_name.clone(),
                    minimum,
                    maximum,
                });
            }
        }
        Ok(selection)
    }

    /// Whether the harness assumes every sibling precondition as its `requires`.
    pub(in crate::kani::generate) fn renders_requires(&self) -> bool {
        self.state_postcondition.is_some()
    }

    pub(in crate::kani::generate) fn set_dependencies(
        &mut self,
        dependencies: Vec<ProofDependencyEdge>,
    ) {
        self.dependencies = dependencies;
    }

    #[implements("FR-038-AC-4")]
    pub(in crate::kani::generate) fn select_native_integer(
        &mut self,
        view: &ClauseGraphView<'_>,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<(), ClauseLoweringError> {
        if self.native_expectation.is_none() {
            let condition = read_clause(&self.node_id, view, bounds, storage)
                .map_err(ClauseLoweringError::Stopped)?
                .ok_or_else(|| UnsupportedObligation::V2ClauseConditionNotRendered {
                    node_id: self.node_id.clone(),
                })?;
            let bindings = condition
                .inputs
                .iter()
                .map(|input| NativeBinding {
                    side: input.side,
                    name: &input.name,
                    leaf: input.leaf.clone(),
                    symbolic: self
                        .argument_groups
                        .iter()
                        .find_map(|group| union::input_symbol(group, input))
                        .unwrap_or(if input.side == ClauseInputSide::Result {
                            "result_result"
                        } else {
                            &input.name
                        }),
                })
                .collect::<Vec<_>>();
            let mut arithmetic = Vec::new();
            let mut overflow = None;
            let mut helpers = FunctionHelpers::default();
            let expected = native_term_with_view_and_helpers(
                &condition.term,
                &bindings,
                &[],
                &mut arithmetic,
                &mut overflow,
                Some(view),
                Some(&self.node_id),
                &mut helpers,
            )
            .and_then(NativeTerm::boolean);
            self.native_expectation = Some(expected.ok_or_else(|| {
                overflow.map_or_else(
                    || UnsupportedObligation::V2ClauseConditionNotRendered {
                        node_id: self.node_id.clone(),
                    },
                    |operation_identity| UnsupportedObligation::NativeIntegerIntermediateOverflow {
                        node_id: self.node_id.clone(),
                        operation_identity,
                    },
                )
            })?);
            self.function_helpers = helpers.rendered_source();
            self.function_unwind = helpers.recursion_unwind;
            self.arithmetic = arithmetic;
        }
        let oracle =
            generate_v2_clause_native_oracle_with_view(&self.node_id, view, bounds, storage)
                .map_err(|error| match error {
                    crate::oracle::clause::V2ClauseError::Stopped(stop) => {
                        ClauseLoweringError::Stopped(stop)
                    }
                    crate::oracle::clause::V2ClauseError::Refused(refusal) => {
                        ClauseLoweringError::Refused(
                            UnsupportedObligation::NativeV2ClauseCapability { refusal },
                        )
                    }
                })?;
        let selection = oracle
            .native_integer_selection
            .as_ref()
            .ok_or(UnsupportedObligation::RenderFailed)?;
        // Arithmetic inside a recursive helper is checked at each helper invocation using its
        // formal parameter bounds. The oracle has a finite inline expansion of that body, so its
        // operation decisions repeat once per level and are not a one-to-one list of source
        // probes. Clause-local arithmetic still uses the ordinary positional binding below.
        if self.function_unwind.is_none() || !self.arithmetic.is_empty() {
            bind_native_arithmetic_probes(&mut self.arithmetic, selection)?;
        }
        self.oracle = oracle;
        self.native_integer = true;
        Ok(())
    }
}

/// Which clause outcome a generated assertion or cover observes.
#[derive(Clone, Copy)]
enum OutcomeKind {
    CompletedTrue,
    Completed,
    OutOfDomain,
}

/// The pattern over `&outcome`. The native proof oracle returns `Result<bool, ClauseStop>`
/// with a payload-free stop; the general oracle retains the full runtime outcome.
fn outcome_pattern(native: bool, kind: OutcomeKind) -> &'static str {
    match (native, kind) {
        (true, OutcomeKind::CompletedTrue) => "Ok(true)",
        (true, OutcomeKind::Completed) => "Ok(_)",
        (true, OutcomeKind::OutOfDomain) => {
            "Err(ClauseStop::IntegerOutOfDomain)"
        }
        (false, OutcomeKind::CompletedTrue) => "Ok(rt::Outcome::Completed(true))",
        (false, OutcomeKind::Completed) => "Ok(rt::Outcome::Completed(_))",
        (false, OutcomeKind::OutOfDomain) => {
            "Ok(rt::Outcome::Stopped(rt::Stop::Semantic(rt::SemanticStop::Refused(rt::Refusal::IntegerOutOfDomain { .. }))))"
        }
    }
}

#[implements("FR-038-AC-4")]
pub(super) fn render_clause_with_context(
    context: &mut super::context::GenerationContext,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
) -> Result<
    Result<KaniV2ClauseObligationHarness, UnsupportedObligation>,
    super::outcome::KaniObligationError,
> {
    let form = "render Kani clause";
    for _ in &lowered.oracle.descriptor.inputs {
        context
            .poll_cancellation(index, form)
            .map_err(super::outcome::KaniObligationError::Stopped)?;
    }
    for _ in &lowered.arithmetic {
        context
            .poll_cancellation(index, form)
            .map_err(super::outcome::KaniObligationError::Stopped)?;
    }
    context
        .poll_cancellation(index, form)
        .map_err(super::outcome::KaniObligationError::Stopped)?;
    context
        .poll_cancellation(index, form)
        .map_err(super::outcome::KaniObligationError::Stopped)?;
    context.render(index, form, || render_clause(request, lowered))
}

pub(in crate::kani::generate) fn render_clause(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    if let Some(preservation) = &lowered.preservation {
        return preservation::render(request, lowered, preservation);
    }
    if let Some(state) = &lowered.state_postcondition {
        return render_state_postcondition(request, lowered, state);
    }
    if let Some(signature) = &lowered.result_postcondition {
        if signature.result.is_some() {
            return render_result_postcondition(request, lowered, signature);
        }
    }
    if lowered.kind == ObligationKind::Postcondition {
        return render_postcondition(request, lowered);
    }
    let inputs = &lowered.oracle.descriptor.inputs;
    let invariant = lowered.kind == ObligationKind::Invariant;
    let mut body = Vec::new();
    let mut arguments = Vec::new();
    let mut boolean_draws = Vec::new();
    let mut state_fields = Vec::new();
    let mut reachable = Vec::new();
    let mut native_completion_prefix = None;
    let mut native_precondition_expression = None;
    // A harness draws its state fields, then its parameters: the order the playback decoder
    // reads `state_fields` and `arguments` in. The oracle takes its inputs in its own order.
    let mut union_draw_order = BTreeMap::new();
    let mut union_payload_draws = BTreeSet::new();
    let mut union_aliases = Vec::new();
    for group in &lowered.argument_groups {
        if let V2ClauseArgumentGroup::Union {
            draw,
            payloads: Some(payloads),
            ..
        } = group
        {
            union_draw_order.insert(draw.clone(), 0usize);
            let mut rank = 1usize;
            for member in payloads {
                for component in &member.components {
                    union_draw_order.insert(component.draw.clone(), rank);
                    union_payload_draws.insert(component.draw.clone());
                    rank = rank
                        .checked_add(1)
                        .ok_or(UnsupportedObligation::RenderFailed)?;
                }
            }
        }
    }
    let mut drawn = inputs.iter().enumerate().collect::<Vec<_>>();
    if lowered.argument_groups.is_empty() {
        drawn.sort_by_key(|(_, input)| input.state_field.is_none());
    } else {
        drawn.sort_by_key(|(_, input)| {
            (
                input.state_field.is_none(),
                input
                    .state_field
                    .as_ref()
                    .map_or(input.declared_name.as_str(), |field| {
                        field.field_name.as_str()
                    })
                    .to_owned(),
                union_draw_order
                    .get(&input.name)
                    .copied()
                    .unwrap_or(usize::MAX),
                input.name.clone(),
            )
        });
    }
    for (index, input) in drawn {
        let minimum =
            i64::try_from(input.lower).map_err(|_| UnsupportedObligation::RenderFailed)?;
        let maximum =
            i64::try_from(input.upper).map_err(|_| UnsupportedObligation::RenderFailed)?;
        let payload = union_payload_draws.contains(&input.name);
        let union_slot = union_draw_order.contains_key(&input.name);
        let (draw_minimum, draw_maximum) = if payload && !input.boolean {
            (minimum.min(0), maximum.max(0))
        } else {
            (minimum, maximum)
        };
        let mut then = Vec::new();
        if invariant {
            let domain = format!("invariant_domain_{index}");
            then.push(LetBinding {
                name: domain.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(if input.boolean {
                    expression("true")?
                } else {
                    ExprText::new(format!(
                        "{} >= {draw_minimum} && {} <= {draw_maximum}",
                        input.name, input.name
                    ))?
                }),
            });
            reachable.push(domain);
        }
        if lowered.native_integer && input.name != input.declared_name && !payload {
            then.push(LetBinding {
                name: input.declared_name.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(&input.name)?),
            });
        }
        if !lowered.native_integer && !input.boolean {
            let alias = LetBinding {
                name: if union_slot {
                    format!("oracle_{}", input.name)
                } else {
                    input.name.clone()
                },
                ty: None,
                mutable: false,
                init: Init::Expression(ExprText::new(format!(
                    "rt::Integer::from({})",
                    input.name
                ))?),
            };
            if union_slot {
                union_aliases.push(Statement::Let(alias));
            } else {
                then.push(alias);
            }
        }
        body.push(Statement::Input {
            name: input.name.clone(),
            ty: if input.boolean {
                KaniPrimitiveType::Boolean
            } else {
                KaniPrimitiveType::I64
            },
            domain: (i128::from(draw_minimum), i128::from(draw_maximum)),
            then,
        });
        if let Some(field) = &input.state_field {
            state_fields.push(V2ClauseStateField {
                declaring_node_id: field.declaring_node_id.clone(),
                field_name: field.field_name.clone(),
                identifier: input.name.clone(),
                primitive_type: if input.boolean {
                    KaniPrimitiveType::Boolean
                } else {
                    KaniPrimitiveType::I64
                },
                minimum,
                maximum,
            });
        } else {
            arguments.push(ScalarObligationArgument {
                identifier: input.name.clone(),
                minimum: draw_minimum,
                maximum: draw_maximum,
            });
            if input.boolean {
                boolean_draws.push(input.name.clone());
            }
        }
    }
    for group in &lowered.argument_groups {
        let V2ClauseArgumentGroup::Union {
            draw,
            members,
            payloads: Some(payloads),
            ..
        } = group
        else {
            continue;
        };
        for (member_index, member) in payloads.iter().enumerate() {
            if members.get(member_index) != Some(&member.member) {
                return Err(UnsupportedObligation::RenderFailed);
            }
            let active = format!("{draw} == {member_index}_i64");
            for component in &member.components {
                let condition = match &component.domain {
                    SymbolicBounds::Boolean => {
                        format!("({active}) || !{}", component.draw)
                    }
                    SymbolicBounds::Integer { minimum, maximum } => format!(
                        "(({active}) && {} >= {} && {} <= {}) || (!({active}) && {} == 0)",
                        component.draw,
                        crate::kani::abi::i64_literal(*minimum),
                        component.draw,
                        crate::kani::abi::i64_literal(*maximum),
                        component.draw,
                    ),
                    SymbolicBounds::Sequence { .. } => {
                        return Err(UnsupportedObligation::RenderFailed);
                    }
                };
                body.push(Statement::Assume {
                    condition: expression(condition)?,
                });
            }
        }
    }
    body.extend(union_aliases);
    if invariant && inputs.is_empty() {
        // The projection onto no read fields has exactly one empty valuation.
        body.push(binding(
            "invariant_domain",
            Init::Expression(expression("()")?),
            false,
        ));
    }
    if lowered.native_integer {
        let expected = lowered.native_expectation.as_deref().ok_or(
            UnsupportedObligation::V2ClauseConditionNotRendered {
                node_id: lowered.node_id.clone(),
            },
        )?;
        let expected = native_expected_expression(expected)?;
        if invariant {
            append_checked_expectation(&mut body, &lowered.arithmetic, &expected)?;
        } else {
            // A precondition is a cover-only harness. Use the operation completion predicate to
            // gate evaluation of the expectation itself. Keeping it in the right-hand side of
            // the short-circuiting conjunction prevents a later i128 operation from being
            // evaluated at an input where an earlier operation did not complete.
            let mut discarded_assertions = Vec::new();
            native_completion_prefix = Some(append_arithmetic_probes(
                &mut discarded_assertions,
                &lowered.arithmetic,
            )?);
            native_precondition_expression = Some(expected);
        }
        if invariant {
            body.push(Statement::Assert {
                condition: expression("expected".to_owned())?,
                message: V2_INVARIANT_ASSERTION_MESSAGE.to_owned(),
            });
        }
    } else {
        let mut oracle_arguments = inputs
            .iter()
            .map(|input| {
                if input.boolean {
                    Argument::Value(input.name.clone())
                } else if union_draw_order.contains_key(&input.name) {
                    Argument::Borrow(format!("oracle_{}", input.name))
                } else {
                    Argument::Borrow(input.name.clone())
                }
            })
            .collect::<Vec<_>>();
        body.push(binding(
            "execution_owner",
            Init::ExecutionOwner {
                limits: crate::kani::abi::SCALAR_HARNESS_LIMITS,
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
            result: "outcome".to_owned(),
            callee: "oracle_clause".to_owned(),
            args: oracle_arguments,
        });
        if invariant {
            body.push(Statement::Assert {
                condition: ExprText::new(format!(
                    "matches!(&outcome, {})",
                    outcome_pattern(false, OutcomeKind::CompletedTrue)
                ))?,
                message: V2_INVARIANT_ASSERTION_MESSAGE.to_owned(),
            });
        }
    }
    let (label, cover) = if invariant {
        (
            "invariant",
            Cover {
                condition: ExprText::new(if inputs.is_empty() {
                    "matches!(invariant_domain, ())".to_owned()
                } else {
                    reachable.join(" && ")
                })?,
                message: "the V2 invariant's admitted state domain is reachable".to_owned(),
            },
        )
    } else {
        let condition = if lowered.native_integer {
            let expected = native_precondition_expression.as_deref().ok_or_else(|| {
                UnsupportedObligation::V2ClauseConditionNotRendered {
                    node_id: lowered.node_id.clone(),
                }
            })?;
            format!(
                "({}) && ({expected})",
                native_completion_prefix.as_deref().unwrap_or("true")
            )
        } else {
            format!(
                "matches!(outcome, {})",
                outcome_pattern(false, OutcomeKind::CompletedTrue)
            )
        };
        (
            "precondition",
            Cover {
                condition: ExprText::new(condition)?,
                message: "the V2 precondition is satisfiable within admitted input bounds"
                    .to_owned(),
            },
        )
    };
    let path = harness_path(&lowered.module_symbol, &lowered.harness_symbol)?;
    if !lowered.native_integer {
        body.extend(forget_fat_values(false));
    }
    let label = format!(
        "V2 {label} {}",
        message_safe_node_label(&lowered.node_label)
    );
    let covers = vec![cover];
    let spec = if lowered.native_integer {
        let unwind = lowered
            .function_unwind
            .map(crate::kani::abi::KaniUnwind::Explicit)
            .unwrap_or(request.unwind);
        HarnessSpec::new_without_oracle(
            label,
            path,
            ProofKind::Proof,
            body,
            covers,
            unwind,
            KaniSolver::Cadical,
        )?
        .with_harness_helpers(lowered.function_helpers.clone())
    } else {
        let unwind = lowered
            .function_unwind
            .map(crate::kani::abi::KaniUnwind::Explicit)
            .unwrap_or(request.unwind);
        HarnessSpec::new(
            label,
            path,
            lowered.oracle.source.clone(),
            ProofKind::Proof,
            body,
            covers,
            unwind,
            KaniSolver::Cadical,
        )?
    };
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: if lowered.native_integer {
            crate::kani::identity::ScalarIntegerRepresentation::Native
        } else {
            crate::kani::identity::ScalarIntegerRepresentation::General
        },
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: lowered.kind,
        requires: Vec::new(),
        oracle_symbol: if lowered.native_integer {
            "native_expectation".to_owned()
        } else {
            "oracle_clause".to_owned()
        },
        subject_path: String::new(),
        arguments,
        argument_groups: lowered.argument_groups.clone(),
        boolean_draws,
        state_fields,
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    validate_union_draws(lowered, &identity, &spec, &rust.contents)?;
    let record = record(&lowered.module_symbol, &identity, &rust)?;
    Ok(seal_clause(lowered, identity, rust, record))
}

fn validate_union_draws(
    lowered: &LoweredV2Clause,
    identity: &V2ClauseObligationIdentity,
    spec: &HarnessSpec,
    source: &str,
) -> Result<(), UnsupportedObligation> {
    if !lowered.argument_groups.is_empty() || lowered.result_union.is_some() {
        if !lowered
            .argument_groups
            .iter()
            .all(|group| identity.argument_groups.contains(group))
        {
            return Err(UnsupportedObligation::RenderFailed);
        }
        let HarnessShape::Statements { body, .. } = spec.shape() else {
            return Err(UnsupportedObligation::RenderFailed);
        };
        union::validate_draws(identity, body, source)?;
    }
    Ok(())
}

fn seal_clause(
    lowered: &LoweredV2Clause,
    identity: V2ClauseObligationIdentity,
    rust: crate::core::artifact::Artifact,
    record: crate::core::artifact::Artifact,
) -> KaniV2ClauseObligationHarness {
    if lowered.argument_groups.is_empty() && lowered.result_union.is_none() {
        KaniV2ClauseObligationHarness::generated(identity, lowered.obligation.clone(), rust, record)
    } else {
        KaniV2ClauseObligationHarness::generated_with_payload_layout(
            identity,
            lowered.obligation.clone(),
            rust,
            record,
        )
    }
}

fn expression(text: impl Into<String>) -> Result<ExprText, UnsupportedObligation> {
    ExprText::new(text).map_err(Into::into)
}

/// A generated harness never drops a fat runtime value. The bounds and a general oracle's
/// outcome hold symbolic-discriminant sum types whose drop glue the proof would otherwise
/// execute. The native oracle's `Result<bool, ClauseStop>` is `Copy` and has none.
fn forget_fat_values(native: bool) -> Vec<Statement> {
    let names = vec!["outcome"];
    let _ = native;
    names
        .into_iter()
        .map(|name| Statement::Forget(name.to_owned()))
        .collect()
}

fn binding(name: &str, init: Init, mutable: bool) -> Statement {
    Statement::Let(LetBinding {
        name: name.to_owned(),
        ty: None,
        mutable,
        init,
    })
}

fn append_linked_result(
    body: &mut Vec<Statement>,
    call: String,
    domain: Option<(i64, i64)>,
) -> Result<(), UnsupportedObligation> {
    if let Some((minimum, maximum)) = domain {
        body.push(binding(
            "subject",
            Init::Expression(expression(format!("i128::from({call})"))?),
            false,
        ));
        body.push(Statement::ProducedResultDomainAssert {
            condition: expression(format!(
                "subject >= {minimum}_i128 && subject <= {maximum}_i128"
            ))?,
            message: "the operation result lies in its admitted integer domain".to_owned(),
        });
        body.push(binding(
            "subject_result",
            Init::Expression(expression("subject as i64")?),
            false,
        ));
    } else {
        body.push(binding(
            "subject_result",
            Init::Expression(expression(call)?),
            false,
        ));
    }
    Ok(())
}

fn native_expected_expression(text: &str) -> Result<String, UnsupportedObligation> {
    let mut expected =
        syn::parse_str::<syn::Expr>(text).map_err(|_| UnsupportedObligation::RenderFailed)?;
    while let syn::Expr::Paren(parenthesized) = expected {
        expected = *parenthesized.expr;
    }
    Ok(expected.into_token_stream().to_string())
}

const RESULT_GOAL: &str = "the V2 postcondition holds for the produced result";
const RESULT_COVER: &str = "the V2 result postcondition reaches its admitted domain";
const MACHINE_RESULT_GOAL: &str = "the produced V2 result agrees with the machine-integer clause";
const MACHINE_RESULT_COVER: &str =
    "the generated result postcondition holds within its admitted domains";
const STATE_GOAL: &str = "the V2 postcondition holds for the produced state";
const STATE_BOOLEAN_GOAL: &str =
    "the produced V2 Boolean result agrees with the independent checked condition";
const STATE_COVER: &str = "the V2 postcondition is evaluated on an admitted state and parameters";
const MACHINE_PARAMETER_GOAL: &str = "the independent machine-integer clause condition holds";
const PARAMETER_GOAL: &str = "the V2 postcondition holds for the admitted parameter";
const PARAMETER_COVER: &str = "the original V2 condition completes on an admitted parameter";

/// The optional Kani cover of a preservation claim's conditional successful-return assertions.
pub const PRESERVATION_RESULT_COVER: &str =
    "successful return is reachable for conditional result checks";

/// Identifies a fallible returned-value assertion in sealed generated Rust.
pub const FALLIBLE_RESULT_ASSERTION_MARKER: &str = "// Kani fallible return assertion";

/// Resolve the designated goal and reachability cover in a sealed V2 postcondition artifact.
/// The returned one-based lines are relative to the artifact, before staging in the library.
#[implements("FR-017-AC-4")]
pub fn postcondition_check_lines(source: &str, harness: &str) -> Option<(u32, u32)> {
    let declaration = format!("fn {harness}() {{");
    let mut lines = source.lines().enumerate();
    lines.find(|(_, line)| line.trim() == declaration)?;
    let checks = lines
        .filter_map(|(index, line)| {
            let (predicate, message) = line.trim().strip_suffix("\");")?.rsplit_once(", \"")?;
            let line = u32::try_from(index).ok()?.checked_add(1)?;
            Some((predicate, message, line))
        })
        .collect::<Vec<_>>();
    let unique = |prefix: &str, messages: &[&str]| {
        let mut matching = checks.iter().filter(|(predicate, message, _)| {
            predicate.starts_with(prefix) && messages.contains(message)
        });
        let (_, _, line) = matching.next()?;
        matching.next().is_none().then_some(*line)
    };
    let cover = unique(
        "kani::cover!(",
        &[
            RESULT_COVER,
            MACHINE_RESULT_COVER,
            STATE_COVER,
            PARAMETER_COVER,
        ],
    )?;
    let (_, label, _) = checks.iter().find(|(_, _, line)| *line == cover)?;
    let goals: &[&str] = match *label {
        RESULT_COVER => &[RESULT_GOAL],
        MACHINE_RESULT_COVER => &[MACHINE_RESULT_GOAL],
        STATE_COVER => &[STATE_GOAL, STATE_BOOLEAN_GOAL],
        PARAMETER_COVER => &[PARAMETER_GOAL, MACHINE_PARAMETER_GOAL],
        _ => return None,
    };
    let goal = unique("assert!(", goals)?;
    (goal < cover).then_some((goal, cover))
}

#[implements("FR-038-AC-4")]
fn render_result_postcondition(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
    signature: &ResultPostcondition,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    if lowered.native_integer {
        return render_result_postcondition_machine(request, lowered, signature);
    }
    let refusal = || UnsupportedObligation::V2ClauseSignatureMismatch {
        node_id: lowered.node_id.clone(),
    };
    let mut body = Vec::new();
    let linked = lowered.linked()?;
    let state_fields = linked.draw_fields(&mut body, &[])?;
    let mut arguments = Vec::new();
    let mut oracle_bindings = BTreeSet::new();
    let mut drawn_parameters = signature.parameters.iter().collect::<Vec<_>>();
    drawn_parameters.sort_by(|left, right| left.name.cmp(&right.name));
    for parameter in drawn_parameters {
        if matches!(parameter.scalar, MachineScalar::Aggregate { .. }) {
            continue;
        }
        if let MachineScalar::Tuple { shape, .. } = &parameter.scalar {
            draw_tuple_parameter(
                lowered.native_integer,
                &parameter.name,
                shape,
                &mut body,
                &mut arguments,
                &mut oracle_bindings,
            )?;
            continue;
        }
        let oracle_name = format!("parameter_{}", parameter.name);
        let symbolic = format!("{oracle_name}_current");
        if syn::parse_str::<syn::Ident>(&symbolic).is_err() {
            return Err(refusal());
        }
        if let MachineScalar::Option { leaves, .. } = &parameter.scalar {
            draw_option(
                lowered.native_integer,
                &parameter.name,
                leaves,
                &mut body,
                &mut arguments,
                &mut oracle_bindings,
            )?;
            continue;
        }
        let (ty, domain, then) = match &parameter.scalar {
            MachineScalar::Option { .. }
            | MachineScalar::Aggregate { .. }
            | MachineScalar::Tuple { .. }
            | MachineScalar::Union { .. } => return Err(refusal()),
            MachineScalar::Boolean => (
                KaniPrimitiveType::Boolean,
                (0, 1),
                vec![LetBinding {
                    name: oracle_name.clone(),
                    ty: None,
                    mutable: false,
                    init: Init::Expression(expression(&symbolic)?),
                }],
            ),
            MachineScalar::Integer { minimum, maximum } => (
                KaniPrimitiveType::I64,
                (i128::from(*minimum), i128::from(*maximum)),
                vec![LetBinding {
                    name: oracle_name.clone(),
                    ty: None,
                    mutable: false,
                    init: Init::Expression(expression(if lowered.native_integer {
                        format!("nx::NativeInteger::new(i128::from({symbolic}))")
                    } else {
                        format!("rt::Integer::from({symbolic})")
                    })?),
                }],
            ),
        };
        body.push(Statement::Input {
            name: symbolic.clone(),
            ty,
            domain,
            then,
        });
        arguments.push(ScalarObligationArgument {
            identifier: symbolic.clone(),
            minimum: i64::try_from(domain.0).map_err(|_| refusal())?,
            maximum: i64::try_from(domain.1).map_err(|_| refusal())?,
        });
        oracle_bindings.insert(oracle_name);
    }
    let result_domain = match signature.result {
        Some(
            MachineScalar::Boolean | MachineScalar::Aggregate { .. } | MachineScalar::Tuple { .. },
        ) => None,
        Some(MachineScalar::Integer { minimum, maximum }) => Some((minimum, maximum)),
        Some(MachineScalar::Option { .. } | MachineScalar::Union { .. }) | None => {
            return Err(refusal());
        }
    };
    linked.init_receiver(&mut body, &state_fields)?;
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    let call = linked.call(|parameter| Some(format!("parameter_{parameter}_current")))?;
    append_linked_result(&mut body, call, result_domain)?;
    linked.post_fields(&mut body, &[])?;
    linked.assert_type_invariants(&mut body)?;
    if lowered
        .oracle
        .descriptor
        .inputs
        .iter()
        .any(|input| input.name == "result_result")
    {
        body.push(binding(
            "result_result",
            Init::Expression(expression(match signature.result {
                Some(MachineScalar::Boolean) => "subject_result".to_owned(),
                Some(MachineScalar::Integer { .. }) if lowered.native_integer => {
                    "nx::NativeInteger::new(i128::from(subject_result))".to_owned()
                }
                Some(MachineScalar::Integer { .. }) => {
                    "rt::Integer::from(subject_result)".to_owned()
                }
                Some(
                    MachineScalar::Option { .. }
                    | MachineScalar::Aggregate { .. }
                    | MachineScalar::Tuple { .. }
                    | MachineScalar::Union { .. },
                )
                | None => return Err(refusal()),
            })?),
            false,
        ));
        oracle_bindings.insert("result_result".to_owned());
    }
    if lowered
        .oracle
        .descriptor
        .inputs
        .iter()
        .any(|input| !oracle_bindings.contains(&input.name))
    {
        return Err(refusal());
    }
    body.push(binding(
        "execution_owner",
        Init::ExecutionOwner {
            limits: crate::kani::abi::SCALAR_HARNESS_LIMITS,
            storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
        },
        false,
    ));
    if let Some((minimum, maximum)) = result_domain {
        body.push(Statement::ProducedResultDomainAssert {
            condition: expression(format!(
                "subject_result >= {} && subject_result <= {}",
                crate::kani::abi::i64_literal(minimum),
                crate::kani::abi::i64_literal(maximum)
            ))?,
            message: "the produced V2 result lies in its admitted domain".to_owned(),
        });
    }
    let mut oracle_arguments = lowered
        .oracle
        .descriptor
        .inputs
        .iter()
        .map(|input| {
            if input.boolean {
                Argument::Value(input.name.clone())
            } else {
                Argument::Borrow(input.name.clone())
            }
        })
        .collect::<Vec<_>>();
    oracle_arguments.push(Argument::BorrowTupleField {
        base: "execution_owner".to_owned(),
        index: 0,
    });
    oracle_arguments.push(Argument::BorrowTupleField {
        base: "execution_owner".to_owned(),
        index: 1,
    });
    body.push(Statement::Call {
        result: "outcome".to_owned(),
        callee: "oracle_clause".to_owned(),
        args: oracle_arguments,
    });
    if let (true, Some(expectation)) = (lowered.native_integer, &lowered.native_expectation) {
        let completed_prefix =
            append_checked_expectation(&mut body, &lowered.arithmetic, expectation)?;
        body.push(Statement::Assert {
            condition: expression(format!(
                "!({completed_prefix}) || subject_result == expected"
            ))?,
            message: "the produced V2 Boolean result agrees with the independent checked condition"
                .to_owned(),
        });
    }
    body.push(Statement::Assert {
        condition: expression(format!(
            "matches!(&outcome, {})",
            outcome_pattern(lowered.native_integer, OutcomeKind::CompletedTrue)
        ))?,
        message: RESULT_GOAL.to_owned(),
    });
    let path = harness_path(&lowered.module_symbol, &lowered.harness_symbol)?;
    body.extend(forget_fat_values(lowered.native_integer));
    let (argument_groups, boolean_draws) = linked.argument_metadata(&body);
    let spec = HarnessSpec::new(
        format!(
            "V2 postcondition {}",
            message_safe_node_label(&lowered.node_label)
        ),
        path,
        lowered.oracle.source.clone(),
        ProofKind::Proof,
        body,
        vec![Cover {
            condition: expression(if linked.has_type_invariants() {
                "linked_operation_reached".to_owned()
            } else {
                format!(
                    "matches!(&outcome, {})",
                    outcome_pattern(lowered.native_integer, OutcomeKind::Completed)
                )
            })?,
            message: RESULT_COVER.to_owned(),
        }],
        request.unwind,
        KaniSolver::Cadical,
    )?;
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: if lowered.native_integer {
            crate::kani::identity::ScalarIntegerRepresentation::Native
        } else {
            crate::kani::identity::ScalarIntegerRepresentation::General
        },
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: ObligationKind::Postcondition,
        requires: Vec::new(),
        oracle_symbol: "oracle_clause".to_owned(),
        subject_path: linked.function.clone(),
        arguments,
        argument_groups,
        boolean_draws,
        state_fields,
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = linked.record(&lowered.module_symbol, &identity, &rust)?;
    Ok(KaniV2ClauseObligationHarness::generated(
        identity,
        lowered.obligation.clone(),
        rust,
        record,
    ))
}

#[implements("FR-038-AC-4")]
fn render_result_postcondition_machine(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
    signature: &ResultPostcondition,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: lowered.node_id.clone(),
    };
    let expectation = lowered.native_expectation.as_deref().ok_or_else(refusal)?;
    let mut body = Vec::new();
    let linked = lowered.linked()?;
    let state_fields = linked.draw_fields(&mut body, &[])?;
    let mut arguments = Vec::new();
    let mut native_aliases = BTreeSet::new();
    let mut drawn_parameters = signature.parameters.iter().collect::<Vec<_>>();
    drawn_parameters.sort_by(|left, right| left.name.cmp(&right.name));
    for parameter in drawn_parameters {
        if matches!(parameter.scalar, MachineScalar::Aggregate { .. }) {
            continue;
        }
        if let MachineScalar::Tuple { shape, .. } = &parameter.scalar {
            draw_tuple_parameter(
                true,
                &parameter.name,
                shape,
                &mut body,
                &mut arguments,
                &mut native_aliases,
            )?;
            continue;
        }
        if let MachineScalar::Option { leaves, .. } = &parameter.scalar {
            draw_option(
                true,
                &parameter.name,
                leaves,
                &mut body,
                &mut arguments,
                &mut native_aliases,
            )?;
            continue;
        }
        let symbolic = format!("parameter_{}_current", parameter.name);
        let (ty, domain) = match parameter.scalar {
            MachineScalar::Boolean => (KaniPrimitiveType::Boolean, (0, 1)),
            MachineScalar::Integer { minimum, maximum } => (
                KaniPrimitiveType::I64,
                (i128::from(minimum), i128::from(maximum)),
            ),
            MachineScalar::Option { .. }
            | MachineScalar::Aggregate { .. }
            | MachineScalar::Tuple { .. }
            | MachineScalar::Union { .. } => return Err(refusal()),
        };
        body.push(Statement::Input {
            name: symbolic.clone(),
            ty,
            domain,
            then: vec![LetBinding {
                name: format!("parameter_{}", parameter.name),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(&symbolic)?),
            }],
        });
        native_aliases.insert(format!("parameter_{}", parameter.name));
        arguments.push(ScalarObligationArgument {
            identifier: symbolic,
            minimum: i64::try_from(domain.0).map_err(|_| refusal())?,
            maximum: i64::try_from(domain.1).map_err(|_| refusal())?,
        });
    }
    let (result_domain, is_boolean_result) = match signature.result {
        Some(MachineScalar::Boolean) => (None, true),
        Some(MachineScalar::Aggregate { .. } | MachineScalar::Tuple { .. }) => (None, false),
        Some(MachineScalar::Integer { minimum, maximum }) => (Some((minimum, maximum)), false),
        Some(MachineScalar::Option { .. } | MachineScalar::Union { .. }) | None => {
            return Err(refusal());
        }
    };
    linked.init_receiver(&mut body, &state_fields)?;
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    let call = linked.call(|parameter| Some(format!("parameter_{parameter}_current")))?;
    append_linked_result(&mut body, call, result_domain)?;
    linked.post_fields(&mut body, &[])?;
    linked.assert_type_invariants(&mut body)?;
    if lowered
        .oracle
        .descriptor
        .inputs
        .iter()
        .any(|input| input.name == "result_result")
    {
        body.push(binding(
            "result_result",
            Init::Expression(expression("subject_result")?),
            false,
        ));
        native_aliases.insert("result_result".to_owned());
    }
    if lowered
        .oracle
        .descriptor
        .inputs
        .iter()
        .any(|input| !native_aliases.contains(&input.name))
    {
        return Err(refusal());
    }
    if let Some((minimum, maximum)) = result_domain {
        body.push(Statement::ProducedResultDomainAssert {
            condition: expression(format!(
                "subject_result >= {} && subject_result <= {}",
                crate::kani::abi::i64_literal(minimum),
                crate::kani::abi::i64_literal(maximum)
            ))?,
            message: "the produced V2 result lies in its admitted domain".to_owned(),
        });
    }
    // The checked predicate can read the produced result, so evaluate it after the subject call,
    // result binding and independent produced-result domain assertion.
    let completed_prefix = append_checked_expectation(&mut body, &lowered.arithmetic, expectation)?;
    body.push(Statement::Assert {
        condition: expression(if is_boolean_result {
            format!("({completed_prefix}) && (subject_result == expected)")
        } else {
            format!("({completed_prefix}) && expected")
        })?,
        message: MACHINE_RESULT_GOAL.to_owned(),
    });
    let (argument_groups, boolean_draws) = linked.argument_metadata(&body);
    let spec = HarnessSpec::new_without_oracle(
        format!(
            "V2 postcondition {}",
            message_safe_node_label(&lowered.node_label)
        ),
        harness_path(&lowered.module_symbol, &lowered.harness_symbol)?,
        ProofKind::Proof,
        body,
        vec![Cover {
            condition: expression(if linked.has_type_invariants() {
                "linked_operation_reached".to_owned()
            } else if is_boolean_result {
                format!("({completed_prefix}) && (subject_result == expected)")
            } else {
                format!("({completed_prefix}) && expected")
            })?,
            message: MACHINE_RESULT_COVER.to_owned(),
        }],
        request.unwind,
        KaniSolver::Cadical,
    )?
    .with_harness_helpers(lowered.function_helpers.clone());
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: crate::kani::identity::ScalarIntegerRepresentation::Native,
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: ObligationKind::Postcondition,
        requires: Vec::new(),
        oracle_symbol: "native_expectation".to_owned(),
        subject_path: linked.function.clone(),
        arguments,
        argument_groups,
        boolean_draws,
        state_fields,
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = linked.record(&lowered.module_symbol, &identity, &rust)?;
    Ok(KaniV2ClauseObligationHarness::generated(
        identity,
        lowered.obligation.clone(),
        rust,
        record,
    ))
}

/// A postcondition over state: draw the admitted pre-state and parameters, assume sibling
/// preconditions, call the linked mutable method, then check the produced state and result.
#[implements("FR-038-AC-4")]
fn render_state_postcondition(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
    state: &StatePostcondition,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: lowered.node_id.clone(),
    };
    let expectation = lowered.native_expectation.as_deref().ok_or_else(refusal)?;
    let signature = lowered.result_postcondition.as_ref().ok_or_else(refusal)?;
    if !lowered.native_integer {
        return Err(refusal());
    }
    let mut body = Vec::new();
    let mut arguments = Vec::new();
    let linked = lowered.linked()?;
    let state_fields = linked.draw_fields(&mut body, &state.reads)?;
    let mut drawn_parameters = signature.parameters.iter().collect::<Vec<_>>();
    if !lowered.argument_groups.is_empty() || lowered.result_union.is_some() {
        drawn_parameters.sort_by(|left, right| left.name.cmp(&right.name));
    }
    for parameter in drawn_parameters {
        if linked.draw_union_argument(&parameter.name, &mut body, &mut arguments)? {
            continue;
        }
        if matches!(parameter.scalar, MachineScalar::Aggregate { .. }) {
            continue;
        }
        if let MachineScalar::Option { leaves, .. } = &parameter.scalar {
            draw_option(
                true,
                &parameter.name,
                leaves,
                &mut body,
                &mut arguments,
                &mut BTreeSet::new(),
            )?;
            continue;
        }
        let state_parameter = state
            .parameters
            .iter()
            .find(|field| field.name == parameter.name)
            .ok_or_else(refusal)?;
        if let Some(shape) = &state_parameter.tuple {
            draw_tuple_parameter(
                true,
                &parameter.name,
                shape,
                &mut body,
                &mut arguments,
                &mut BTreeSet::new(),
            )?;
            continue;
        }
        body.push(Statement::Input {
            name: state_parameter.drawn.clone(),
            ty: KaniPrimitiveType::I64,
            domain: (
                i128::from(state_parameter.minimum),
                i128::from(state_parameter.maximum),
            ),
            then: Vec::new(),
        });
        arguments.push(ScalarObligationArgument {
            identifier: state_parameter.drawn.clone(),
            minimum: state_parameter.minimum,
            maximum: state_parameter.maximum,
        });
    }
    if state
        .requires
        .iter()
        .any(|require| matches!(&require.lowering, StateRequireLowering::Oracle { .. }))
    {
        body.push(binding(
            "execution_owner",
            Init::ExecutionOwner {
                limits: crate::kani::abi::SCALAR_HARNESS_LIMITS,
                storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
            },
            false,
        ));
    }
    for (index, require) in state.requires.iter().enumerate() {
        match &require.lowering {
            StateRequireLowering::Native(expectation) => body.push(Statement::Assume {
                condition: expression(expectation.clone())?,
            }),
            StateRequireLowering::Oracle { oracle, inputs } => {
                let mut call_arguments = Vec::new();
                for (name, source) in inputs {
                    let local = format!("requires_{index}_{name}");
                    body.push(binding(
                        &local,
                        Init::Expression(expression(format!(
                            "nx::NativeInteger::new(i128::from({source}))"
                        ))?),
                        false,
                    ));
                    call_arguments.push(format!("&{local}"));
                }
                call_arguments.push(
                    Argument::BorrowTupleField {
                        base: "execution_owner".to_owned(),
                        index: 0,
                    }
                    .to_string(),
                );
                call_arguments.push(
                    Argument::BorrowTupleField {
                        base: "execution_owner".to_owned(),
                        index: 1,
                    }
                    .to_string(),
                );
                let outcome = format!("requires_{index}_outcome");
                body.push(binding(
                    &outcome,
                    Init::Expression(expression(format!(
                        "requires_{index}::oracle_clause({})",
                        call_arguments.join(", ")
                    ))?),
                    false,
                ));
                body.push(Statement::Assume {
                    condition: expression(format!(
                        "matches!(&{outcome}, {})",
                        outcome_pattern(true, OutcomeKind::CompletedTrue)
                    ))?,
                });
            }
        }
    }
    linked.init_receiver(&mut body, &state_fields)?;
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    let call = linked.call(|name| {
        state
            .parameters
            .iter()
            .find(|parameter| parameter.name == name)
            .map(|parameter| parameter.drawn.clone())
    })?;
    match signature.result {
        None => body.push(Statement::Let(LetBinding {
            name: "_subject".to_owned(),
            ty: Some(LetType::Unit),
            mutable: false,
            init: Init::Expression(expression(call)?),
        })),
        Some(
            MachineScalar::Boolean
            | MachineScalar::Aggregate { .. }
            | MachineScalar::Tuple { .. }
            | MachineScalar::Union { .. },
        ) => {
            append_linked_result(&mut body, call, None)?;
        }
        Some(MachineScalar::Integer { minimum, maximum }) => {
            append_linked_result(&mut body, call, Some((minimum, maximum)))?;
        }
        Some(MachineScalar::Option { .. }) => return Err(refusal()),
    }
    linked.post_fields(&mut body, &state.reads)?;
    linked.assert_type_invariants(&mut body)?;
    linked.bind_union_result(&mut body)?;
    // The expectation reads the produced state, so it follows the call.
    let completed_prefix = append_checked_expectation(&mut body, &lowered.arithmetic, expectation)?;
    let (condition, message) = if state.compare_boolean_result {
        ("subject_result == expected", STATE_BOOLEAN_GOAL)
    } else {
        ("expected", STATE_GOAL)
    };
    body.extend([
        Statement::Assert {
            condition: expression(format!("({completed_prefix})"))?,
            message: "the generated clause intermediates stay within their derived domains"
                .to_owned(),
        },
        Statement::Assert {
            condition: expression(condition.to_owned())?,
            message: message.to_owned(),
        },
    ]);
    let path = harness_path(&lowered.module_symbol, &lowered.harness_symbol)?;
    let covers = vec![Cover {
        condition: expression(if linked.has_type_invariants() {
            "linked_operation_reached".to_owned()
        } else {
            format!("({completed_prefix}) && ({condition})")
        })?,
        message: STATE_COVER.to_owned(),
    }];
    let (argument_groups, boolean_draws) = linked.argument_metadata(&body);
    let spec = if state
        .requires
        .iter()
        .any(|require| matches!(&require.lowering, StateRequireLowering::Oracle { .. }))
    {
        let mut oracle_source = lowered.oracle.source.clone();
        for (index, require) in state.requires.iter().enumerate() {
            if let StateRequireLowering::Oracle { oracle, .. } = &require.lowering {
                let _ = write!(
                    &mut oracle_source,
                    "\nmod requires_{index} {{\n{}\n}}\n",
                    oracle.source
                );
            }
        }
        HarnessSpec::new(
            format!(
                "V2 postcondition {}",
                message_safe_node_label(&lowered.node_label)
            ),
            path,
            oracle_source,
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
        .with_harness_helpers(lowered.function_helpers.clone())
    } else {
        HarnessSpec::new_without_oracle(
            format!(
                "V2 postcondition {}",
                message_safe_node_label(&lowered.node_label)
            ),
            path,
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
        .with_harness_helpers(lowered.function_helpers.clone())
    };
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: crate::kani::identity::ScalarIntegerRepresentation::Native,
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: ObligationKind::Postcondition,
        requires: state
            .requires
            .iter()
            .map(|require| require.precondition.clone())
            .collect(),
        oracle_symbol: if state
            .requires
            .iter()
            .any(|require| matches!(&require.lowering, StateRequireLowering::Oracle { .. }))
        {
            "oracle_clause".to_owned()
        } else {
            "native_expectation".to_owned()
        },
        subject_path: linked.function.clone(),
        arguments,
        argument_groups,
        boolean_draws,
        state_fields,
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    validate_union_draws(lowered, &identity, &spec, &rust.contents)?;
    let record = linked.record(&lowered.module_symbol, &identity, &rust)?;
    Ok(seal_clause(lowered, identity, rust, record))
}

#[implements("FR-038-AC-4")]
fn append_checked_expectation(
    body: &mut Vec<Statement>,
    arithmetic: &[ArithmeticProbe],
    expectation: &str,
) -> Result<String, UnsupportedObligation> {
    let completed = append_arithmetic_probes(body, arithmetic)?;
    let expected = native_expected_expression(expectation)?;
    let guarded = if completed == "true" {
        expected
    } else {
        format!("({completed}) && ({expected})")
    };
    body.push(binding(
        "expected",
        Init::Expression(expression(guarded)?),
        false,
    ));
    Ok(completed)
}

#[implements("FR-038-AC-4")]
fn append_arithmetic_probes(
    body: &mut Vec<Statement>,
    arithmetic: &[ArithmeticProbe],
) -> Result<String, UnsupportedObligation> {
    let mut completed_prefix = "true".to_owned();
    for probe in arithmetic {
        if probe.operation == DEFINED_PROBE {
            completed_prefix = format!(
                "({completed_prefix}) && (!({}) || ({}))",
                probe.guard, probe.expected
            );
            continue;
        }
        let expected = native_expected_expression(&probe.expected)?;
        let in_domain = probe.semantic_domain.map_or_else(
            || "true".to_owned(),
            |(lower, upper)| {
                format!(
                    "({expected} >= {} && {expected} <= {})",
                    crate::core::rust_literal::i128_literal(lower),
                    crate::core::rust_literal::i128_literal(upper)
                )
            },
        );
        if probe.semantic_domain.is_some() {
            body.push(Statement::ConditionalProbe {
                condition: expression(format!("({completed_prefix}) && ({})", probe.guard))?,
                body: vec![Statement::Assert {
                    condition: expression(in_domain.clone())?,
                    message: format!(
                        "the generated {} intermediate lies in its declared domain",
                        probe.operation_identity
                    ),
                }],
            });
        }
        completed_prefix = format!(
            "({completed_prefix}) && (!({}) || ({in_domain}))",
            probe.guard
        );
    }
    Ok(completed_prefix)
}

#[implements("FR-038-AC-4")]
fn render_postcondition(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredV2Clause,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let [input] = lowered.oracle.descriptor.inputs.as_slice() else {
        return Err(UnsupportedObligation::RenderFailed);
    };
    let symbolic = lowered
        .symbolic_name
        .as_deref()
        .ok_or(UnsupportedObligation::RenderFailed)?;
    let expectation = lowered
        .native_expectation
        .as_deref()
        .ok_or(UnsupportedObligation::RenderFailed)?;
    let minimum = i64::try_from(input.lower).map_err(|_| UnsupportedObligation::RenderFailed)?;
    let maximum = i64::try_from(input.upper).map_err(|_| UnsupportedObligation::RenderFailed)?;
    let mut body = Vec::new();
    let linked = lowered.linked()?;
    let state_fields = linked.draw_fields(&mut body, &[])?;
    let mut arguments = vec![ScalarObligationArgument {
        identifier: symbolic.to_owned(),
        minimum,
        maximum,
    }];
    body.push(Statement::Input {
        name: symbolic.to_owned(),
        ty: KaniPrimitiveType::I64,
        domain: (input.lower, input.upper),
        then: if lowered.native_integer {
            Vec::new()
        } else {
            vec![LetBinding {
                name: input.name.clone(),
                ty: None,
                mutable: false,
                init: Init::Expression(expression(format!("rt::Integer::from({symbolic})"))?),
            }]
        },
    });
    linked.init_receiver(&mut body, &state_fields)?;
    linked.assume_type_invariants(&mut body, &mut arguments)?;
    let call =
        linked.call(|parameter| (parameter == input.declared_name).then(|| symbolic.to_owned()))?;
    body.push(Statement::Let(LetBinding {
        name: "_subject".to_owned(),
        ty: Some(LetType::Unit),
        mutable: false,
        init: Init::Expression(expression(call)?),
    }));
    linked.post_fields(&mut body, &[])?;
    linked.assert_type_invariants(&mut body)?;
    if !lowered.native_integer {
        body.push(binding(
            "execution_owner",
            Init::ExecutionOwner {
                limits: crate::kani::abi::SCALAR_HARNESS_LIMITS,
                storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
            },
            false,
        ));
        body.push(Statement::Call {
            result: "outcome".to_owned(),
            callee: "oracle_clause".to_owned(),
            args: vec![
                Argument::Borrow(input.name.clone()),
                Argument::BorrowTupleField {
                    base: "execution_owner".to_owned(),
                    index: 0,
                },
                Argument::BorrowTupleField {
                    base: "execution_owner".to_owned(),
                    index: 1,
                },
            ],
        });
    }
    // Both routes bind `expected`: the general route compares the oracle's outcome with it.
    let completed_prefix = append_checked_expectation(&mut body, &lowered.arithmetic, expectation)?;
    if lowered.native_integer {
        body.push(Statement::Assert {
            condition: expression(format!("({completed_prefix}) && expected"))?,
            message: MACHINE_PARAMETER_GOAL.to_owned(),
        });
    } else {
        body.extend([
            Statement::Assert {
            condition: expression(format!(
                "(({completed_prefix}) && matches!(&outcome, {completed})) || (!({completed_prefix}) && matches!(&outcome, {refused}))",
                completed = outcome_pattern(lowered.native_integer, OutcomeKind::Completed),
                refused = outcome_pattern(lowered.native_integer, OutcomeKind::OutOfDomain),
            ))?,
            message: "the clause oracle preserves completed and refused semantic domains".to_owned(),
            },
            Statement::Assert {
            condition: expression(format!(
                "!({completed_prefix}) || (matches!(&outcome, {completed_true}) == expected)",
                completed_true = outcome_pattern(lowered.native_integer, OutcomeKind::CompletedTrue),
            ))?,
            message: "the clause oracle agrees with the independent checked condition".to_owned(),
            },
            // Agreement alone also holds when both sides are false, so the clause itself is
            // asserted as well.
            Statement::Assert {
                condition: expression(format!(
                    "matches!(&outcome, {})",
                    outcome_pattern(lowered.native_integer, OutcomeKind::CompletedTrue)
                ))?,
                message: PARAMETER_GOAL.to_owned(),
            },
        ]);
        body.extend(forget_fat_values(false));
    }
    let label = format!(
        "V2 postcondition {}",
        message_safe_node_label(&lowered.node_label)
    );
    let path = harness_path(&lowered.module_symbol, &lowered.harness_symbol)?;
    let covers = vec![Cover {
        condition: expression(if linked.has_type_invariants() {
            "linked_operation_reached".to_owned()
        } else if lowered.native_integer {
            format!("({completed_prefix}) && expected")
        } else {
            format!(
                "({completed_prefix}) && matches!(&outcome, {completed_true})",
                completed_true =
                    outcome_pattern(lowered.native_integer, OutcomeKind::CompletedTrue),
            )
        })?,
        message: PARAMETER_COVER.to_owned(),
    }];
    let spec = if lowered.native_integer {
        HarnessSpec::new_without_oracle(
            label,
            path,
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
        .with_harness_helpers(lowered.function_helpers.clone())
    } else {
        HarnessSpec::new(
            label,
            path,
            lowered.oracle.source.clone(),
            ProofKind::Proof,
            body,
            covers,
            request.unwind,
            KaniSolver::Cadical,
        )?
        .with_harness_helpers(lowered.function_helpers.clone())
    };
    let rust = render::render(&spec)?;
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.clone(),
        readiness: dependency_readiness(&lowered.dependencies),
        proof_execution_state: ProofExecutionState::NotRun,
        integer_representation: if lowered.native_integer {
            crate::kani::identity::ScalarIntegerRepresentation::Native
        } else {
            crate::kani::identity::ScalarIntegerRepresentation::General
        },
        native_integer_selection: lowered.oracle.native_integer_selection.clone(),
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: lowered.node_id.clone(),
        collection_precondition: None,
        collection_operation: None,
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: ObligationKind::Postcondition,
        requires: Vec::new(),
        oracle_symbol: if lowered.native_integer {
            "native_expectation".to_owned()
        } else {
            "oracle_clause".to_owned()
        },
        subject_path: linked.function.clone(),
        arguments,
        argument_groups: Vec::new(),
        boolean_draws: Vec::new(),
        state_fields,
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = linked.record(&lowered.module_symbol, &identity, &rust)?;
    Ok(KaniV2ClauseObligationHarness::generated(
        identity,
        lowered.obligation.clone(),
        rust,
        record,
    ))
}
#[derive(Clone)]
enum NativeTerm {
    Integer {
        expression: String,
        lower: i128,
        upper: i128,
        small_expression: Option<String>,
    },
    Boolean(String),
}

#[derive(Default)]
struct FunctionHelpers<'a> {
    source: BTreeMap<(String, CheckedNodeId), (String, String)>,
    integer_bounds: BTreeMap<(String, CheckedNodeId), (i128, i128)>,
    recursion_unwind: Option<u32>,
    decimal_comparison: Option<value_decimal::Comparison<'a>>,
}

impl FunctionHelpers<'_> {
    fn rendered_source(&self) -> String {
        self.source
            .values()
            .map(|(_, source)| source.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The `operation` of a probe that is not arithmetic: its `expected` text is the condition under
/// which an option read is defined (the presence draw), and it runs no kernel operation.
const DEFINED_PROBE: &str = "Defined";

struct ArithmeticProbe {
    operation_identity: String,
    operation: &'static str,
    expected: String,
    operand_bounds: Vec<(i128, i128)>,
    semantic_domain: Option<(i128, i128)>,
    guard: String,
}

fn bind_native_arithmetic_probes(
    probes: &mut [ArithmeticProbe],
    selection: &crate::core::native_integer::NativeIntegerSelection,
) -> Result<(), UnsupportedObligation> {
    let decisions = selection
        .operations
        .iter()
        .filter(|decision| decision.capacity.is_some())
        .collect::<Vec<_>>();
    let mut arithmetic = probes
        .iter_mut()
        .filter(|probe| probe.operation != DEFINED_PROBE)
        .collect::<Vec<_>>();
    if decisions.len() != arithmetic.len() {
        return Err(UnsupportedObligation::RenderFailed);
    }
    for (probe, decision) in arithmetic.iter_mut().zip(decisions) {
        if probe.operation_identity != decision.operation_identity {
            return Err(UnsupportedObligation::RenderFailed);
        }
        probe.operand_bounds = decision
            .operands
            .iter()
            .map(|interval| {
                Ok::<_, UnsupportedObligation>((
                    interval
                        .lower
                        .parse()
                        .map_err(|_| UnsupportedObligation::RenderFailed)?,
                    interval
                        .upper
                        .parse()
                        .map_err(|_| UnsupportedObligation::RenderFailed)?,
                ))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        probe.semantic_domain = decision
            .semantic_domain
            .as_ref()
            .map(|interval| {
                Ok::<_, UnsupportedObligation>((
                    interval
                        .lower
                        .parse()
                        .map_err(|_| UnsupportedObligation::RenderFailed)?,
                    interval
                        .upper
                        .parse()
                        .map_err(|_| UnsupportedObligation::RenderFailed)?,
                ))
            })
            .transpose()?;
    }
    Ok(())
}

/// One native selection: a `match` over a Boolean condition (`true` and `false`) or over a member
/// index (one pattern per arm, the last being the exhaustive pattern). Both branch values are of
/// one family; an Integer selection holds the hull of its branches.
fn select_native<const N: usize>(
    head: String,
    arms: [(String, NativeTerm); N],
) -> Option<NativeTerm> {
    select_native_vec(head, arms.to_vec())
}

fn select_native_vec(head: String, arms: Vec<(String, NativeTerm)>) -> Option<NativeTerm> {
    let compose = |values: Vec<String>, patterns: &[String]| -> String {
        let body = values
            .iter()
            .zip(patterns)
            .map(|(value, pattern)| format!("{pattern} => {value},"))
            .collect::<Vec<_>>()
            .join(" ");
        format!("({head} {{ {body} }})")
    };
    let patterns = arms
        .iter()
        .map(|(pattern, _)| pattern.clone())
        .collect::<Vec<_>>();
    if arms
        .iter()
        .all(|(_, value)| matches!(value, NativeTerm::Boolean(_)))
    {
        let values = arms
            .iter()
            .map(|(_, value)| value.clone_boolean())
            .collect::<Option<Vec<_>>>()?;
        return Some(NativeTerm::Boolean(compose(values, &patterns)));
    }
    let integers = arms
        .iter()
        .map(|(_, value)| value.clone_integer())
        .collect::<Option<Vec<_>>>()?;
    let lower = integers.iter().map(|(_, lower, _, _)| *lower).min()?;
    let upper = integers.iter().map(|(_, _, upper, _)| *upper).max()?;
    let small_values = integers
        .iter()
        .map(|(_, _, _, small)| small.clone())
        .collect::<Option<Vec<_>>>();
    let small_expression = small_values
        .filter(|_| i64::try_from(lower).is_ok() && i64::try_from(upper).is_ok())
        .map(|values| compose(values, &patterns));
    let values = integers
        .into_iter()
        .map(|(expression, _, _, _)| expression)
        .collect();
    Some(NativeTerm::Integer {
        expression: compose(values, &patterns),
        lower,
        upper,
        small_expression,
    })
}

impl NativeTerm {
    fn boolean(self) -> Option<String> {
        match self {
            Self::Boolean(expression) => Some(expression),
            Self::Integer { .. } => None,
        }
    }
}

/// One clause input the independent native expectation reads, and the variable holding its value.
struct NativeBinding<'a> {
    side: ClauseInputSide,
    name: &'a str,
    leaf: ClauseLeaf,
    symbolic: &'a str,
}

impl<'a> NativeBinding<'a> {
    fn parameter(name: &'a str, symbolic: &'a str) -> Self {
        Self {
            side: ClauseInputSide::Parameter,
            name,
            leaf: ClauseLeaf::Whole,
            symbolic,
        }
    }
}

/// The independent `i128` expectation of a clause term. `scope` holds the value each enclosing `let`
/// binder was bound to: a read of the binder substitutes that value's expression, which was probed
/// once where the `let` initializer evaluated. An `if` or `case` guards the probes of each branch or
/// arm by its selection, so a probe runs only where the oracle evaluates that node.
#[implements("FR-038-AC-4")]
fn native_term(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
) -> Option<NativeTerm> {
    native_term_with_view(term, bindings, scope, arithmetic, overflow, None, None)
}

fn native_term_with_view(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
) -> Option<NativeTerm> {
    let mut helpers = FunctionHelpers::default();
    native_term_with_view_and_helpers(
        term,
        bindings,
        scope,
        arithmetic,
        overflow,
        view,
        clause,
        &mut helpers,
    )
}

fn native_term_with_view_and_helpers(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
    helpers: &mut FunctionHelpers,
) -> Option<NativeTerm> {
    division::native_term(
        term, bindings, scope, arithmetic, overflow, view, clause, helpers,
    )
}
#[cfg(test)]
mod machine_integer_exact_agreement_tests {
    use super::*;
    use filament_exact::Integer;
    use ix_trace_rs::trace;

    #[derive(Debug, PartialEq)]
    enum Evaluated {
        Integer(i128),
        Boolean(bool),
    }

    fn rendered_cover_expression(source: &str) -> syn::Expr {
        const PREFIX: &str = "kani::cover!(";
        const MESSAGE: &str =
            ", \"the V2 precondition is satisfiable within admitted input bounds\"";
        let start = source.find(PREFIX).expect("rendered precondition cover") + PREFIX.len();
        let end = source[start..]
            .find(MESSAGE)
            .map(|offset| start + offset)
            .expect("precondition cover message");
        syn::parse_str(&source[start..end]).expect("the rendered cover condition is Rust")
    }

    fn evaluate_rendered(expression: &syn::Expr, amount: i128) -> Result<Evaluated, &'static str> {
        use syn::{BinOp, Expr, UnOp};

        match expression {
            Expr::Paren(paren) => evaluate_rendered(&paren.expr, amount),
            Expr::Group(group) => evaluate_rendered(&group.expr, amount),
            Expr::Lit(literal) => match &literal.lit {
                syn::Lit::Int(value) => value
                    .base10_parse::<i128>()
                    .map(Evaluated::Integer)
                    .map_err(|_| "integer literal is outside i128"),
                syn::Lit::Bool(value) => Ok(Evaluated::Boolean(value.value)),
                _ => Err("unexpected literal in rendered cover"),
            },
            Expr::Path(path) => match path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>()
                .as_slice()
            {
                [name] if name == "amount" => Ok(Evaluated::Integer(amount)),
                [ty, name] if ty == "i128" && name == "MAX" => Ok(Evaluated::Integer(i128::MAX)),
                _ => Err("unexpected path in rendered cover"),
            },
            Expr::Call(call) => {
                let Expr::Path(path) = call.func.as_ref() else {
                    return Err("unexpected function in rendered cover");
                };
                let segments = path
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect::<Vec<_>>();
                if segments != ["i128", "from"] || call.args.len() != 1 {
                    return Err("unexpected function in rendered cover");
                }
                evaluate_rendered(call.args.first().expect("one argument"), amount)
            }
            Expr::Unary(unary) => match unary.op {
                UnOp::Not(_) => match evaluate_rendered(&unary.expr, amount)? {
                    Evaluated::Boolean(value) => Ok(Evaluated::Boolean(!value)),
                    _ => Err("logical not requires a boolean"),
                },
                UnOp::Neg(_) => match evaluate_rendered(&unary.expr, amount)? {
                    Evaluated::Integer(value) => value
                        .checked_neg()
                        .map(Evaluated::Integer)
                        .ok_or("negation overflowed i128"),
                    _ => Err("negation requires an integer"),
                },
                _ => Err("unexpected unary operator in rendered cover"),
            },
            Expr::Binary(binary) => {
                let left = evaluate_rendered(&binary.left, amount)?;
                match binary.op {
                    BinOp::And(_) => match left {
                        Evaluated::Boolean(false) => Ok(Evaluated::Boolean(false)),
                        Evaluated::Boolean(true) => match evaluate_rendered(&binary.right, amount)?
                        {
                            Evaluated::Boolean(value) => Ok(Evaluated::Boolean(value)),
                            _ => Err("logical and requires booleans"),
                        },
                        _ => Err("logical and requires booleans"),
                    },
                    BinOp::Or(_) => match left {
                        Evaluated::Boolean(true) => Ok(Evaluated::Boolean(true)),
                        Evaluated::Boolean(false) => {
                            match evaluate_rendered(&binary.right, amount)? {
                                Evaluated::Boolean(value) => Ok(Evaluated::Boolean(value)),
                                _ => Err("logical or requires booleans"),
                            }
                        }
                        _ => Err("logical or requires booleans"),
                    },
                    op => {
                        let right = evaluate_rendered(&binary.right, amount)?;
                        match (op, left, right) {
                            (BinOp::Add(_), Evaluated::Integer(a), Evaluated::Integer(b)) => a
                                .checked_add(b)
                                .map(Evaluated::Integer)
                                .ok_or("addition overflowed i128"),
                            (BinOp::Sub(_), Evaluated::Integer(a), Evaluated::Integer(b)) => a
                                .checked_sub(b)
                                .map(Evaluated::Integer)
                                .ok_or("subtraction overflowed i128"),
                            (BinOp::Eq(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a == b))
                            }
                            (BinOp::Eq(_), Evaluated::Boolean(a), Evaluated::Boolean(b)) => {
                                Ok(Evaluated::Boolean(a == b))
                            }
                            (BinOp::Ne(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a != b))
                            }
                            (BinOp::Gt(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a > b))
                            }
                            (BinOp::Ge(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a >= b))
                            }
                            (BinOp::Lt(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a < b))
                            }
                            (BinOp::Le(_), Evaluated::Integer(a), Evaluated::Integer(b)) => {
                                Ok(Evaluated::Boolean(a <= b))
                            }
                            _ => Err("unexpected binary operator or operand in rendered cover"),
                        }
                    }
                }
            }
            _ => Err("unexpected expression in rendered cover"),
        }
    }

    fn generated(term: ClauseTerm) -> NativeTerm {
        native_term(
            &term,
            &[
                NativeBinding::parameter("left", "left_current"),
                NativeBinding::parameter("right", "right_current"),
            ],
            &[],
            &mut Vec::new(),
            &mut None,
        )
        .expect("the operation is representable in i128")
    }

    fn binary(identity: &str) -> ClauseTerm {
        ClauseTerm::Operation {
            identity: identity.to_owned(),
            arguments: vec![
                ClauseTerm::Input(ClauseInput {
                    side: ClauseInputSide::Parameter,
                    name: "left".to_owned(),
                    declaring_node_id: None,
                    leaf: ClauseLeaf::Whole,
                    boolean: false,
                    lower: i128::from(i64::MIN),
                    upper: i128::from(i64::MAX),
                }),
                ClauseTerm::Input(ClauseInput {
                    side: ClauseInputSide::Parameter,
                    name: "right".to_owned(),
                    declaring_node_id: None,
                    leaf: ClauseLeaf::Whole,
                    boolean: false,
                    lower: i128::from(i64::MIN),
                    upper: i128::from(i64::MAX),
                }),
            ],
            result_bound: None,
        }
    }

    fn boundary_values() -> Vec<i64> {
        (-4..=4)
            .chain([i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX])
            .collect()
    }

    fn rendered_native_precondition(
        condition: &str,
        adjust: impl FnOnce(&mut LoweredV2Clause),
    ) -> String {
        use crate::core::requirement::RequirementOccurrence;
        use crate::kani::identity::V2ClauseObligationRecord;
        use std::num::NonZeroU64;

        let twin =
            native_twin::Twin::with_bounded_amount_condition(condition).with_amount_maximum(100);
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let view = ClauseGraphView::new(&package);
        let claim = V2ClauseObligationClaim {
            obligation: crate::kani::test_support::fixture_obligation(),
            record: V2ClauseObligationRecord {
                occurrence: RequirementOccurrence {
                    node_id: clause.clone(),
                    role: filament_contract_model::CheckedOccurrenceRole::Expression,
                    ordinal: 0,
                },
                kind: ObligationKind::Precondition,
                parameters: Vec::new(),
                state_reads: Vec::new(),
            },
        };
        let mut lowered = lower(
            &view,
            &clause,
            ObligationKind::Precondition,
            &claim,
            IntegerRoute::Native,
            &crate::kani::tractability::TractabilityTable::empty(),
            crate::generation_context::generation_context!(),
            0,
        )
        .expect("the native precondition lowers");
        let generation = crate::generation_context::generation_context!();
        lowered
            .select_native_integer(&view, generation.bounds(), generation.storage())
            .expect("the checked expression has a native selection");
        adjust(&mut lowered);

        let ceilings = crate::kani::identity::ProofCeilings {
            memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
            wall_clock: std::time::Duration::from_secs(60),
        };
        let request = KaniObligationRequest {
            ceilings,
            items: &[],
            unwind: crate::kani::abi::KaniUnwind::Explicit(3),
        };
        render_clause(&request, &lowered)
            .expect("the clause renders")
            .rust
            .contents
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn precondition_cover_requires_bounded_arithmetic_to_complete() {
        let addition = ClauseTerm::Operation {
            identity: "filament.op.integer.add".to_owned(),
            arguments: vec![
                ClauseTerm::Input(ClauseInput {
                    side: ClauseInputSide::Parameter,
                    name: "amount".to_owned(),
                    declaring_node_id: None,
                    leaf: ClauseLeaf::Whole,
                    boolean: false,
                    lower: 0,
                    upper: 100,
                }),
                ClauseTerm::Integer("1".to_owned()),
            ],
            result_bound: Some((0, 100)),
        };
        let mut arithmetic = Vec::new();
        let mut overflow = None;
        let NativeTerm::Integer { expression, .. } = native_term(
            &addition,
            &[NativeBinding::parameter("amount", "amount_current")],
            &[],
            &mut arithmetic,
            &mut overflow,
        )
        .expect("bounded Add lowers to an i128 expression") else {
            panic!("bounded Add lowers to an integer result");
        };
        assert!(expression.contains("amount_current") && expression.contains("1_i128"));
        assert_eq!(arithmetic.len(), 1);
        assert_eq!(arithmetic[0].semantic_domain, Some((0, 100)));
        let prefix = append_arithmetic_probes(&mut Vec::new(), &arithmetic)
            .expect("the bounded arithmetic probe renders");
        assert!(prefix.contains("amount_current"));
        assert!(prefix.contains(">= 0_i128"));
        assert!(prefix.contains("<= 100_i128"));

        // At amount 100 the wide predicate is true, while Add returns a value outside its
        // declared result domain. A cover that tests only the wide predicate would be unsound.
        let amount = 100_i128;
        let wide_predicate = amount >= 100 && amount + 1 > 100;
        let completed = (amount + 1) >= 0 && (amount + 1) <= 100;
        assert!(wide_predicate);
        assert!(!completed);
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn selected_multiply_uses_the_add_result_domain_intersection() {
        let input = ClauseTerm::Input(ClauseInput {
            side: ClauseInputSide::Parameter,
            name: "amount".to_owned(),
            declaring_node_id: None,
            leaf: ClauseLeaf::Whole,
            boolean: false,
            lower: 0,
            upper: 100,
        });
        let addition = ClauseTerm::Operation {
            identity: "filament.op.integer.add".to_owned(),
            arguments: vec![input, ClauseTerm::Integer("1".to_owned())],
            result_bound: Some((0, 100)),
        };
        let multiply = ClauseTerm::Operation {
            identity: "filament.op.integer.mul".to_owned(),
            arguments: vec![addition, ClauseTerm::Integer("2".to_owned())],
            result_bound: Some((0, 200)),
        };
        let mut arithmetic = Vec::new();
        let NativeTerm::Integer {
            expression,
            lower,
            upper,
            ..
        } = native_term(
            &multiply,
            &[NativeBinding::parameter("amount", "amount_current")],
            &[],
            &mut arithmetic,
            &mut None,
        )
        .expect("the selected chain is representable")
        else {
            panic!("the selected multiply is integer-valued");
        };
        assert_eq!(
            arithmetic[0].operand_bounds,
            vec![(0, 100), (1, 1)],
            "the Add retains its source operands"
        );
        assert_eq!(arithmetic[0].semantic_domain, Some((0, 100)));
        assert_eq!(
            arithmetic[1].operand_bounds,
            vec![(1, 100), (2, 2)],
            "Multiply consumes the intersection of Add capacity [1, 101] and result domain [0, 100]"
        );
        assert_eq!(arithmetic[1].semantic_domain, Some((0, 200)));
        assert_eq!((lower, upper), (2, 200));
        assert_eq!(
            expression,
            "(((i128::from(amount_current) + 1_i128) as i128) * (2_i128 as i128))"
        );
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn rendered_precondition_cover_requires_the_bounded_operation_to_complete() {
        // The synthetic checked result domain narrows Add's capacity [1, 101] to [0, 100].
        // At amount 100 the source predicate itself is true, but the checked Add is refused.
        let source =
            rendered_native_precondition("amount >= 100 and (amount + 1 > 100)", |lowered| {
                let add = lowered
                    .arithmetic
                    .iter_mut()
                    .find(|probe| probe.operation == "Add")
                    .expect("the generated precondition has an Add probe");
                add.semantic_domain = Some((0, 100));
            });
        assert!(!source.contains("let expected ="), "{source}");
        let cover = rendered_cover_expression(&source);
        assert_eq!(
            evaluate_rendered(&cover, 100),
            Ok(Evaluated::Boolean(false)),
            "the complete rendered cover rejects the refused Add"
        );

        let omitted =
            rendered_native_precondition("amount >= 100 and (amount + 1 > 100)", |lowered| {
                lowered.arithmetic.clear()
            });
        let mutant_cover = rendered_cover_expression(&omitted);
        assert_eq!(
            evaluate_rendered(&mutant_cover, 100),
            Ok(Evaluated::Boolean(true)),
            "without the completion guard, the wide predicate is true"
        );
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn rendered_cover_short_circuits_before_downstream_i128_overflow() {
        let near_upper = i128::MAX - 100;
        let source =
            rendered_native_precondition("amount >= 100 and (amount + 1 > 100)", |lowered| {
                let first_add = lowered
                    .arithmetic
                    .iter_mut()
                    .find(|probe| probe.operation == "Add")
                    .expect("the generated precondition has an Add probe");
                first_add.semantic_domain = Some((0, 100));
                let first_expected = first_add.expected.clone();
                let downstream_expected = format!("({first_expected} + {near_upper}_i128)");
                lowered.arithmetic.push(ArithmeticProbe {
                    operation_identity: "filament.op.integer.add".to_owned(),
                    operation: "Add",
                    expected: downstream_expected.clone(),
                    operand_bounds: vec![(1, 100), (near_upper, near_upper)],
                    semantic_domain: Some((i128::MAX - 99, i128::MAX)),
                    guard: "true".to_owned(),
                });
                lowered.native_expectation = Some(format!(
                    "((i128::from(amount) == 100_i128) && ({downstream_expected} > 0_i128))"
                ));
            });
        assert!(!source.contains("let expected ="), "{source}");
        let cover = rendered_cover_expression(&source);
        assert_eq!(
            evaluate_rendered(&cover, 100),
            Ok(Evaluated::Boolean(false)),
            "the first Add's false completion guard prevents evaluating the downstream Add"
        );

        let unguarded =
            rendered_native_precondition("amount >= 100 and (amount + 1 > 100)", |lowered| {
                let first_add = lowered
                    .arithmetic
                    .iter_mut()
                    .find(|probe| probe.operation == "Add")
                    .expect("the generated precondition has an Add probe");
                first_add.semantic_domain = Some((0, 100));
                let first_expected = first_add.expected.clone();
                let downstream_expected = format!("({first_expected} + {near_upper}_i128)");
                lowered.arithmetic.clear();
                lowered.native_expectation = Some(format!(
                    "((i128::from(amount) == 100_i128) && ({downstream_expected} > 0_i128))"
                ));
            });
        let unguarded_cover = rendered_cover_expression(&unguarded);
        assert_eq!(
            evaluate_rendered(&unguarded_cover, 100),
            Err("addition overflowed i128"),
            "the guard-omitted mutant exposes eager evaluation of the raw 101 intermediate"
        );
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn generated_integer_operations_match_exact_on_small_and_boundary_values() {
        let values = boundary_values();
        let operations = [
            ("filament.op.integer.add", "+"),
            ("filament.op.integer.sub", "-"),
            ("filament.op.integer.mul", "*"),
        ];
        for (identity, operator) in operations {
            let NativeTerm::Integer { expression, .. } = generated(binary(identity)) else {
                panic!("{identity} lowers to an integer expression");
            };
            assert_eq!(
                expression,
                if identity == "filament.op.integer.mul" {
                    "((i128::from(left_current) as i128) * (i128::from(right_current) as i128))"
                        .to_owned()
                } else {
                    format!("(i128::from(left_current) {operator} i128::from(right_current))")
                },
                "a wrong translation of {identity} fails this generated-expression control"
            );
            for left in &values {
                for right in &values {
                    let left_exact = i128::from(*left);
                    let right_exact = i128::from(*right);
                    let expected = match identity {
                        "filament.op.integer.add" => left_exact + right_exact,
                        "filament.op.integer.sub" => left_exact - right_exact,
                        "filament.op.integer.mul" => left_exact * right_exact,
                        _ => unreachable!(),
                    };
                    let machine = match identity {
                        "filament.op.integer.add" => i128::from(*left) + i128::from(*right),
                        "filament.op.integer.sub" => i128::from(*left) - i128::from(*right),
                        "filament.op.integer.mul" => i128::from(*left) * i128::from(*right),
                        _ => unreachable!(),
                    };
                    assert_eq!(expected, machine, "{identity} {left} {right}");
                }
            }
        }

        for (identity, operator, predicate) in [
            ("filament.op.integer.lt", "<", 0),
            ("filament.op.integer.le", "<=", 1),
            ("filament.op.integer.gt", ">", 2),
            ("filament.op.integer.ge", ">=", 3),
            ("filament.op.integer.eq", "==", 4),
            ("filament.op.integer.ne", "!=", 5),
        ] {
            let term = binary(identity);
            let NativeTerm::Boolean(expression) = generated(term) else {
                panic!("{identity} lowers to a Boolean expression");
            };
            assert_eq!(
                expression,
                format!("(i128::from(left_current) {operator} i128::from(right_current))"),
                "a wrong comparison translation of {identity} fails this generated-expression control"
            );
            for left in &values {
                for right in &values {
                    let left_exact = Integer::from(*left);
                    let right_exact = Integer::from(*right);
                    let order = left_exact.cmp(&right_exact);
                    let exact = match predicate {
                        0 => order.is_lt(),
                        1 => !order.is_gt(),
                        2 => order.is_gt(),
                        3 => !order.is_lt(),
                        4 => order.is_eq(),
                        5 => !order.is_eq(),
                        _ => unreachable!(),
                    };
                    let machine = match predicate {
                        0 => left < right,
                        1 => left <= right,
                        2 => left > right,
                        3 => left >= right,
                        4 => left == right,
                        5 => left != right,
                        _ => unreachable!(),
                    };
                    assert_eq!(exact, machine, "{identity} {left} {right}");
                }
            }
        }
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn generated_negation_and_boolean_operations_match_exact_boundary_cases() {
        let negated = ClauseTerm::Operation {
            identity: "filament.op.integer.negate".to_owned(),
            arguments: vec![ClauseTerm::Input(ClauseInput {
                side: ClauseInputSide::Parameter,
                name: "left".to_owned(),
                declaring_node_id: None,
                leaf: ClauseLeaf::Whole,
                boolean: false,
                lower: i128::from(i64::MIN),
                upper: i128::from(i64::MAX),
            })],
            result_bound: None,
        };
        let NativeTerm::Integer { expression, .. } = generated(negated) else {
            panic!("negation lowers to an integer expression");
        };
        assert_eq!(
            expression, "(-i128::from(left_current))",
            "a wrong translation of negate fails this generated-expression control"
        );
        for value in boundary_values() {
            let exact = i128::from(value);
            let machine = -i128::from(value);
            assert_eq!(-exact, machine, "negate {value}");
        }

        for (identity, expected_expression) in [
            ("filament.op.boolean.and", "(left_current && right_current)"),
            ("filament.op.boolean.or", "(left_current || right_current)"),
            (
                "filament.op.boolean.implies",
                "(!left_current || right_current)",
            ),
        ] {
            let boolean = |name: &str| {
                ClauseTerm::Input(ClauseInput {
                    side: ClauseInputSide::Parameter,
                    name: name.to_owned(),
                    declaring_node_id: None,
                    leaf: ClauseLeaf::Whole,
                    boolean: true,
                    lower: 0,
                    upper: 1,
                })
            };
            let term = ClauseTerm::Operation {
                identity: identity.to_owned(),
                arguments: vec![boolean("left"), boolean("right")],
                result_bound: None,
            };
            let NativeTerm::Boolean(expression) = generated(term) else {
                panic!("{identity} lowers to a Boolean expression");
            };
            assert_eq!(
                expression, expected_expression,
                "a wrong Boolean translation of {identity} fails this generated-expression control"
            );
            for left in [false, true] {
                for right in [false, true] {
                    let machine = match identity {
                        "filament.op.boolean.and" => left && right,
                        "filament.op.boolean.or" => left || right,
                        _ => !left || right,
                    };
                    let connective = match identity {
                        "filament.op.boolean.and" => {
                            filament_exact::BooleanConnective::And(left, right)
                        }
                        "filament.op.boolean.or" => {
                            filament_exact::BooleanConnective::Or(left, right)
                        }
                        _ => filament_exact::BooleanConnective::Implies(left, right),
                    };
                    let bounds = filament_exact::Bounds::new(
                        crate::kani::abi::SCALAR_HARNESS_LIMITS,
                        filament_exact::Cancel::new(),
                    );
                    let exact = filament_exact::evaluate_boolean(connective, &bounds);
                    assert_eq!(
                        exact,
                        filament_exact::Outcome::Completed(machine),
                        "{identity} {left} {right}"
                    );
                }
            }
        }

        let not_input = ClauseTerm::Input(ClauseInput {
            side: ClauseInputSide::Parameter,
            name: "left".to_owned(),
            declaring_node_id: None,
            leaf: ClauseLeaf::Whole,
            boolean: true,
            lower: 0,
            upper: 1,
        });
        let not_term = ClauseTerm::Operation {
            identity: "filament.op.boolean.not".to_owned(),
            arguments: vec![not_input],
            result_bound: None,
        };
        let NativeTerm::Boolean(expression) = generated(not_term) else {
            panic!("Boolean not lowers to a Boolean expression");
        };
        assert_eq!(
            expression, "(!left_current)",
            "a wrong Boolean-not translation fails this generated-expression control"
        );
        for value in [false, true] {
            let bounds = filament_exact::Bounds::new(
                crate::kani::abi::SCALAR_HARNESS_LIMITS,
                filament_exact::Cancel::new(),
            );
            let exact = filament_exact::evaluate_boolean(
                filament_exact::BooleanConnective::Not(value),
                &bounds,
            );
            assert_eq!(
                exact,
                filament_exact::Outcome::Completed(!value),
                "Boolean not {value}"
            );
        }
    }
}

impl NativeTerm {
    fn clone_integer(&self) -> Option<(String, i128, i128, Option<String>)> {
        match self {
            Self::Integer {
                expression,
                lower,
                upper,
                small_expression,
            } => Some((expression.clone(), *lower, *upper, small_expression.clone())),
            Self::Boolean(_) => None,
        }
    }

    fn clone_boolean(&self) -> Option<String> {
        match self {
            Self::Boolean(expression) => Some(expression.clone()),
            Self::Integer { .. } => None,
        }
    }
}

#[cfg(test)]
mod unsupported_operator_tests {
    use super::unsupported_clause_operator;
    use crate::core::ir::clause::ClauseTerm;
    use ix_trace_rs::trace;
    use std::collections::BTreeSet;

    #[trace("FR-015-AC-183", "TC-025")]
    #[test]
    fn every_catalogued_conversion_outside_the_integer_slice_names_its_identity() {
        // `numeric.convert` and `numeric.narrow` are exercised by the integer-slice
        // controls. Every other catalogued conversion is outside that supported slice and
        // must be selected by the clause operator audit with its own catalog identity.
        let cases = [
            "filament.op.quantity.convert",
            "filament.op.ieee.to_float32",
            "filament.op.ieee.to_float64",
            "filament.op.ieee.to_rational",
            "filament.op.ieee.from_exact",
            "filament.op.text.to_integer",
            "filament.op.text.to_decimal",
            "filament.op.text.to_rational",
            "filament.op.text.to_float32",
            "filament.op.text.to_float64",
            "filament.op.text.to_quantity",
            "filament.op.string.to_integer",
            "filament.op.string.to_decimal",
            "filament.op.string.to_rational",
            "filament.op.string.to_float32",
            "filament.op.string.to_float64",
            "filament.op.string.to_quantity",
            "filament.op.reference.upcast",
            "filament.op.numeric.convert_rounding",
            "filament.op.rational.narrow",
            "filament.op.collection.convert",
        ];
        let catalog: serde_json::Value = serde_json::from_str(
            filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1,
        )
        .expect("the pinned checked-operation catalog is JSON");
        let catalogued: BTreeSet<_> = catalog["operations"]
            .as_array()
            .expect("the catalog has an operations array")
            .iter()
            .filter(|entry| entry["operator"] == "convert")
            .map(|entry| {
                entry["identity"]
                    .as_str()
                    .expect("each conversion has an identity")
            })
            .filter(|identity| {
                !matches!(
                    *identity,
                    "filament.op.numeric.convert" | "filament.op.numeric.narrow"
                )
            })
            .collect();
        let table: BTreeSet<_> = cases.into_iter().collect();
        assert_eq!(
            table, catalogued,
            "conversion refusal table drifted from catalog"
        );

        for identity in cases {
            let term = ClauseTerm::Operation {
                identity: identity.to_owned(),
                arguments: Vec::new(),
                result_bound: None,
            };
            assert_eq!(
                unsupported_clause_operator(&term),
                Some(identity),
                "the named refusal must retain the checked identity"
            );
        }
    }

    #[trace("FR-015-AC-42", "TC-025")]
    #[test]
    fn nested_absolute_value_names_its_exact_operator() {
        let term = ClauseTerm::Operation {
            identity: "filament.op.integer.ge".to_owned(),
            arguments: vec![
                ClauseTerm::Operation {
                    identity: "filament.op.integer.abs".to_owned(),
                    arguments: vec![ClauseTerm::Integer("-2".to_owned())],
                    result_bound: None,
                },
                ClauseTerm::Integer("0".to_owned()),
            ],
            result_bound: None,
        };
        assert_eq!(
            unsupported_clause_operator(&term),
            Some("filament.op.integer.abs")
        );
    }
}

#[cfg(test)]
mod postcondition_signature_tests {
    use super::*;
    use filament_contract_model::{
        CheckedOperationReadBoundedError, CheckedOperationReadErrorCode,
    };
    use ix_trace_rs::trace;

    #[trace("FR-015-AC-177", "TC-025")]
    #[test]
    fn funded_model_operation_census_propagates_native_denial_and_cancellation() {
        use super::super::context::{test_context, GenerationContext};
        use filament_exact::{Cancel, CancelCause, Stop};

        let (package, clause) =
            native_twin::Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
        let view = ClauseGraphView::new(&package);
        let claim = V2ClauseObligationClaim {
            obligation: crate::kani::test_support::fixture_obligation(),
            record: crate::kani::identity::V2ClauseObligationRecord {
                occurrence: crate::core::requirement::RequirementOccurrence {
                    node_id: clause.clone(),
                    role: filament_contract_model::CheckedOccurrenceRole::Expression,
                    ordinal: 0,
                },
                kind: ObligationKind::Postcondition,
                parameters: Vec::new(),
                state_reads: Vec::new(),
            },
        };
        let run = |generation: &mut GenerationContext| {
            lower(
                &view,
                &clause,
                ObligationKind::Postcondition,
                &claim,
                IntegerRoute::General,
                &crate::kani::tractability::TractabilityTable::empty(),
                generation,
                1,
            )
        };
        let cancel = Cancel::new();
        assert!(run(&mut test_context(cancel.clone(), 1_000_000)).is_ok());

        cancel.cancel(CancelCause::Requested);
        assert!(matches!(
            run(&mut test_context(cancel.clone(), 1_000_000)),
            Err(ClauseLoweringError::Stopped(Stop::Cancelled {
                cause: CancelCause::Requested
            }))
        ));
    }

    #[trace("FR-025-AC-11", "TC-036")]
    #[test]
    fn bounded_census_does_not_consume_value_occurrences() {
        let (package, clause) =
            native_twin::Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
        let view = ClauseGraphView::new(&package);
        let cancel = filament_exact::Cancel::new();
        let mut limits = crate::kani::abi::SCALAR_HARNESS_LIMITS;
        limits.value_occurrences = 0;
        let bounds = filament_exact::Bounds::new(limits, cancel);
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
        let result = lower_with_census(
            &view,
            &clause,
            ObligationKind::Postcondition,
            &V2ClauseObligationClaim {
                obligation: crate::kani::test_support::fixture_obligation(),
                record: crate::kani::identity::V2ClauseObligationRecord {
                    occurrence: crate::core::requirement::RequirementOccurrence {
                        node_id: clause.clone(),
                        role: filament_contract_model::CheckedOccurrenceRole::Expression,
                        ordinal: 0,
                    },
                    kind: ObligationKind::Postcondition,
                    parameters: Vec::new(),
                    state_reads: Vec::new(),
                },
            },
            IntegerRoute::General,
            &crate::kani::tractability::TractabilityTable::empty(),
            |p, c| p.model_operations_bounded(c, &bounds, &storage),
            &bounds,
            &storage,
        );
        assert!(result.is_ok());
    }

    #[trace("FR-025-AC-11", "TC-036")]
    #[test]
    fn every_unavailable_or_ambiguous_read_keeps_its_typed_record() {
        let (package, clause) =
            native_twin::Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
        let view = ClauseGraphView::new(&package);
        let context = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == "object_type")
            .expect("selected object context")
            .node_id
            .clone();
        for code in [
            CheckedOperationReadErrorCode::ForeignContext,
            CheckedOperationReadErrorCode::UnknownNode,
            CheckedOperationReadErrorCode::WrongContextKind,
            CheckedOperationReadErrorCode::AmbiguousOperation,
            CheckedOperationReadErrorCode::MissingDeclaringNode,
            CheckedOperationReadErrorCode::AmbiguousDeclaringNode,
            CheckedOperationReadErrorCode::UnavailableParameterName,
        ] {
            let read_context = context.clone();
            let refusal = match read_postcondition_signature(&view, &clause, true, move |_, _| {
                Err(CheckedOperationReadBoundedError::Refused {
                    code,
                    context: read_context,
                })
            }) {
                Err(refusal) => refusal,
                Ok(_) => panic!("{code:?} read exposed a signature"),
            };
            let ClauseLoweringError::Refused(UnsupportedObligation::V2ClauseOperationRead {
                node_id,
                source,
            }) = refusal
            else {
                panic!("{code:?}: the typed read refusal is retained");
            };
            assert_eq!(node_id, clause);
            assert!(matches!(
                source,
                CheckedOperationReadBoundedError::Refused {
                    code: source_code,
                    context: source_context,
                } if source_code == code && source_context == context
            ));
        }
    }

    #[trace("FR-025-AC-11", "TC-036")]
    #[test]
    fn binder_role_type_and_order_mismatches_refuse_before_harness_lowering() {
        let (package, clause) = native_twin::Twin::with_two_parameter_result_postcondition()
            .emitted_package("ResultWithParameters");
        let view = ClauseGraphView::new(&package);
        let context = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == "object_type")
            .expect("selected object context");
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
        let operations = package
            .model_operations_bounded(&context.node_id, &bounds, &storage)
            .expect("authentic complete signature");
        let operation = operations
            .operations()
            .iter()
            .find(|operation| operation.name() == "deposit")
            .expect("selected deposit operation");
        let [CheckedTerm::Aggregate { members, .. }, _, _] = application(
            package.term(&clause).expect("admitted clause body"),
            ApplicationOperator::StateClause,
            "filament.op.state.clause",
        )
        .expect("admitted state clause") else {
            panic!("admitted ordered binders");
        };
        assert_eq!(members.len(), 4);
        let result = machine_scalar(
            operation
                .result()
                .flatten()
                .expect("bounded produced result"),
        )
        .expect("signed-i64 result domain");
        let mut wrong_role = members.clone();
        wrong_role.swap(0, 1);
        let mut wrong_order = members.clone();
        wrong_order.swap(2, 3);
        for (label, changed, expected_result) in [
            ("role", wrong_role, Some(result.clone())),
            ("order", wrong_order, Some(result)),
            ("type", members.clone(), Some(MachineScalar::Boolean)),
        ] {
            let refusal = match validate_signature_binders(
                &view,
                &clause,
                &context.node_id,
                &changed,
                operation.parameters(),
                expected_result,
            ) {
                Err(refusal) => refusal,
                Ok(_) => panic!("{label} mismatch would expose a lowerable harness"),
            };
            assert!(matches!(
                refusal,
                UnsupportedObligation::V2ClauseSignatureMismatch { node_id }
                    if node_id == clause
            ));
        }
    }
}

#[cfg(test)]
mod native_probe_tests {
    use super::{escape_message_label, native_term, NativeBinding, NativeTerm};
    use crate::core::ir::clause::ClauseTerm;
    use ix_trace_rs::trace;

    /// The independent native expectation sees a checked literal narrow only as its integer, and
    /// only when the target admits that integer.
    #[trace("FR-014-AC-54", "FR-015-AC-41", "TC-025")]
    #[test]
    fn native_clause_expectation_accepts_only_in_range_literal_narrows() {
        let narrow = |value: &str| ClauseTerm::Operation {
            identity: "filament.op.numeric.narrow".to_owned(),
            arguments: vec![ClauseTerm::Integer(value.to_owned())],
            result_bound: Some((0, 1000)),
        };
        let expectation = |value: &str| {
            native_term(
                &narrow(value),
                &[NativeBinding::parameter("amount", "amount_current")],
                &[],
                &mut Vec::new(),
                &mut None,
            )
        };
        for (value, expected) in [("0", 0_i128), ("1000", 1000)] {
            assert!(
                matches!(
                    expectation(value),
                    Some(NativeTerm::Integer { lower, upper, .. }) if lower == expected && upper == expected
                ),
                "{value}"
            );
        }
        assert!(expectation("-1").is_none());
        assert!(expectation("1001").is_none());

        let wide = |value: &str, lower: i128, upper: i128| {
            native_term(
                &ClauseTerm::Operation {
                    identity: "filament.op.numeric.narrow".to_owned(),
                    arguments: vec![ClauseTerm::Integer(value.to_owned())],
                    result_bound: Some((lower, upper)),
                },
                &[NativeBinding::parameter("amount", "amount_current")],
                &[],
                &mut Vec::new(),
                &mut None,
            )
        };
        for (value, lower, upper) in [
            ("-5", -10_i128, 10_i128),
            ("-9223372036854775808", i128::from(i64::MIN), 0),
            ("9223372036854775807", 0, i128::from(i64::MAX)),
            ("9223372036854775808", 0, i128::from(i64::MAX) + 10),
            ("-9223372036854775809", i128::from(i64::MIN) - 10, 0),
        ] {
            let expected: i128 = value.parse().expect("literal");
            assert!(
                matches!(
                    wide(value, lower, upper),
                    Some(NativeTerm::Integer { lower: low, upper: high, .. }) if low == expected && high == expected
                ),
                "{value}"
            );
        }
        assert!(wide("9223372036854775808", 0, i128::from(i64::MAX)).is_none());
        assert!(wide("-11", -10, 10).is_none());
    }

    #[test]
    fn structural_message_label_escapes_delimiters_and_percent_injectively() {
        let label = escape_message_label("p%7B{\"q\"}\\\n\r");
        assert_eq!(label, "p%257B%7B%22q%22%7D%5C%0A%0D");
        assert_ne!(escape_message_label("%7B"), escape_message_label("{"));
        assert!(!label.contains(['"', '\\', '{', '}', '\n', '\r']));
    }
}

#[cfg(test)]
mod state_postcondition_shape_tests {
    use super::{
        record_state_input, state_parameters, state_reads, MachineScalar, ResultParameter,
        ResultPostcondition, StateFieldDomains, StateParameter,
    };
    use crate::core::ir::clause::{ClauseInput, ClauseInputSide, ClauseLeaf};
    use filament_contract_model::CheckedNodeId;
    use ix_trace_rs::trace;

    fn node(name: &str) -> CheckedNodeId {
        serde_json::from_value(serde_json::json!({
            "package": "state-shape-test",
            "path": [name],
            "ordinal": 0,
        }))
        .expect("checked node key")
    }

    fn input(
        side: ClauseInputSide,
        declaring: Option<CheckedNodeId>,
        bounds: (i128, i128),
    ) -> ClauseInput {
        ClauseInput {
            leaf: ClauseLeaf::Whole,
            name: "balance".to_owned(),
            side,
            declaring_node_id: declaring,
            boolean: false,
            lower: bounds.0,
            upper: bounds.1,
        }
    }

    fn amount() -> Vec<StateParameter> {
        vec![StateParameter {
            name: "balance".to_owned(),
            minimum: 0,
            maximum: 100,
            drawn: "parameter_balance_current".to_owned(),
            tuple: None,
        }]
    }

    /// A non-integer parameter, a Boolean field, a field without a declaring node, a result
    /// read, a parameter read over another domain, a field read over two domains and two fields
    /// of one name each leave the shape unrendered.
    #[trace("FR-015-AC-43", "TC-025")]
    #[test]
    fn every_unrepresentable_state_shape_is_refused() {
        let boolean_parameter = ResultPostcondition {
            context: node("account"),
            declaring: node("account"),
            operation: "operate".to_owned(),
            result: None,
            result_node_id: None,
            parameters: vec![ResultParameter {
                node_id: None,
                name: "flag".to_owned(),
                scalar: MachineScalar::Boolean,
                union: None,
            }],
        };
        assert!(state_parameters(&boolean_parameter).is_none());

        let mut fields = StateFieldDomains::new();
        let declaring = node("account");
        let mut boolean = input(ClauseInputSide::Current, Some(declaring.clone()), (0, 1));
        boolean.boolean = true;
        assert!(record_state_input(&mut fields, &[], &boolean).is_none());
        let undeclared = input(ClauseInputSide::Current, None, (0, 100));
        assert!(record_state_input(&mut fields, &[], &undeclared).is_none());
        let result = input(ClauseInputSide::Result, None, (0, 100));
        assert!(record_state_input(&mut fields, &[], &result).is_none());
        let narrowed = input(ClauseInputSide::Parameter, None, (0, 50));
        assert!(record_state_input(&mut fields, &amount(), &narrowed).is_none());
        let declared = input(ClauseInputSide::Parameter, None, (0, 100));
        assert!(record_state_input(&mut fields, &amount(), &declared).is_some());

        let first = input(ClauseInputSide::Current, Some(declaring.clone()), (0, 100));
        let second = input(ClauseInputSide::Pre, Some(declaring.clone()), (0, 99));
        assert!(record_state_input(&mut fields, &[], &first).is_some());
        assert!(record_state_input(&mut fields, &[], &second).is_none());

        let mut twice = StateFieldDomains::new();
        for owner in ["account", "vault"] {
            let read = input(ClauseInputSide::Current, Some(node(owner)), (0, 100));
            assert!(record_state_input(&mut twice, &[], &read).is_some());
        }
        assert!(state_reads(twice).is_none(), "two fields named balance");
        let mut once = StateFieldDomains::new();
        assert!(record_state_input(&mut once, &[], &first).is_some());
        assert_eq!(state_reads(once).expect("one field").len(), 1);
    }
}

#[cfg(test)]
mod control_expectation_tests {
    use super::*;
    use ix_trace_rs::trace;

    fn integer(value: &str) -> ClauseTerm {
        ClauseTerm::Integer(value.to_owned())
    }

    fn input(name: &str, upper: i128) -> ClauseInput {
        ClauseInput {
            leaf: ClauseLeaf::Whole,
            name: name.to_owned(),
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: false,
            lower: 0,
            upper,
        }
    }

    /// FR-015-AC-154: the independent expectation of a `case` is a `match` on the same member index,
    /// one arm per member, the last holding the exhaustive pattern.
    #[trace("FR-015-AC-154", "TC-025")]
    #[test]
    fn a_case_expectation_matches_the_member_index_in_declaration_order() {
        let term = ClauseTerm::Case {
            scrutinee: input("kind", 2),
            payloads: vec![Vec::new(), Vec::new(), Vec::new()],
            arms: vec![
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: integer("1"),
                },
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: integer("2"),
                },
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: integer("0"),
                },
            ],
        };
        let value = native_term(
            &term,
            &[NativeBinding::parameter("kind", "parameter_kind_current")],
            &[],
            &mut Vec::new(),
            &mut None,
        )
        .expect("the case has an expectation");
        let NativeTerm::Integer { expression, .. } = value else {
            panic!("an integer-valued case");
        };
        assert_eq!(
            expression,
            "(match parameter_kind_current { 0_i64 => 1_i128, 1_i64 => 2_i128, _ => 0_i128, })"
        );
    }

    /// FR-015-AC-170 and FR-015-AC-173: a read of a binder is the value of the innermost enclosing
    /// binder with that number, so a rebinding resolves each read to its own `let`.
    #[trace("FR-015-AC-152", "TC-025")]
    #[test]
    fn a_binder_read_resolves_to_the_innermost_binding() {
        let amount = ClauseTerm::Input(input("amount", 999));
        let add = |left: ClauseTerm, right: &str| ClauseTerm::Operation {
            identity: "filament.op.integer.add".to_owned(),
            arguments: vec![left, integer(right)],
            result_bound: None,
        };
        // let a = amount + 1 in (let a' = a + 1 in a' + 0), with each read by its own binder number.
        let term = ClauseTerm::Let {
            binder: 0,
            value: Box::new(add(amount, "1")),
            body: Box::new(ClauseTerm::Let {
                binder: 1,
                value: Box::new(add(ClauseTerm::Binder { binder: 0 }, "1")),
                body: Box::new(add(ClauseTerm::Binder { binder: 1 }, "0")),
            }),
        };
        let mut arithmetic = Vec::new();
        let value = native_term(
            &term,
            &[NativeBinding::parameter("amount", "amount_current")],
            &[],
            &mut arithmetic,
            &mut None,
        )
        .expect("the nested let has an expectation");
        let NativeTerm::Integer { expression, .. } = value else {
            panic!("an integer-valued let");
        };
        assert_eq!(
            arithmetic.len(),
            3,
            "each initializer and the body add is probed once"
        );
        assert_eq!(
            expression,
            "(((i128::from(amount_current) + 1_i128) + 1_i128) + 0_i128)"
        );
    }

    /// FR-015-AC-153: a branch probe runs only where its branch is selected.
    #[test]
    #[trace("FR-038-AC-4")]
    fn dead_outer_branch_and_failed_addition_gate_the_inner_product() {
        let max = (1_i128 << 62) - 1;
        let amount = || ClauseTerm::Input(input("amount", max));
        let op = |key: &str, a, b, result_bound| ClauseTerm::Operation {
            identity: format!("filament.op.integer.{key}"),
            arguments: vec![a, b],
            result_bound,
        };
        let sum = op("add", amount(), integer("1"), Some((0, max)));
        let product = op("mul", sum, integer("2"), None);
        let inner = ClauseTerm::If {
            condition: Box::new(op("lt", product, integer("9"), None)),
            then: Box::new(op("add", amount(), integer("2"), Some((0, max)))),
            other: Box::new(integer("0")),
        };
        let term = ClauseTerm::If {
            condition: Box::new(op("lt", amount(), integer("500"), None)),
            then: Box::new(inner),
            other: Box::new(integer("0")),
        };
        let mut probes = Vec::new();
        native_term(
            &term,
            &[NativeBinding::parameter("amount", "amount_current")],
            &[],
            &mut probes,
            &mut None,
        )
        .unwrap();
        let [_, _, inner] = probes.as_slice() else {
            panic!("expected three arithmetic probes")
        };
        assert!(
            inner.guard.find("500_i128").unwrap() < inner.guard.find(" * ").unwrap(),
            "the outer branch selection gates the inner i128 multiplication"
        );
        let mut body = Vec::new();
        let complete = append_checked_expectation(&mut body, &probes, "dependent()").unwrap();
        let Statement::ConditionalProbe { condition, .. } = &body[1] else {
            panic!()
        };
        assert!(
            condition.as_str().find(&max.to_string()).unwrap()
                < condition.as_str().find(" * ").unwrap(),
            "the outer selection and successful addition gate the inner i128 multiplication"
        );
        let Some(Statement::Let(LetBinding {
            init: Init::Expression(expr),
            ..
        })) = body.last()
        else {
            panic!()
        };
        assert!(expr.as_str().starts_with(&format!("({complete}) && ")));
    }

    #[trace("FR-015-AC-153", "FR-015-AC-168", "TC-025")]
    #[test]
    fn a_branch_probe_is_guarded_by_its_selection() {
        let amount = || ClauseTerm::Input(input("amount", 1000));
        let operation = |identity: &str, right: &str| ClauseTerm::Operation {
            identity: identity.to_owned(),
            arguments: vec![amount(), integer(right)],
            result_bound: None,
        };
        let term = ClauseTerm::If {
            condition: Box::new(operation("filament.op.integer.lt", "500")),
            then: Box::new(operation("filament.op.integer.add", "1")),
            other: Box::new(operation("filament.op.integer.sub", "1")),
        };
        let mut arithmetic = Vec::new();
        native_term(
            &term,
            &[NativeBinding::parameter("amount", "amount_current")],
            &[],
            &mut arithmetic,
            &mut None,
        )
        .expect("the if has an expectation");
        let [then, other] = arithmetic.as_slice() else {
            panic!("one probe per branch");
        };
        assert!(then.guard.ends_with("< 500_i128)) && (true)") && !then.guard.contains("!("));
        assert!(other.guard.contains("!(") && other.guard.contains("< 500_i128"));
    }
}

#[cfg(test)]
mod control_shape_tests {
    use super::*;
    use crate::core::ir::clause::control_fixture::{function_application, package, read_node};
    use ix_trace_rs::trace;

    /// `control_operands` over the application of `identity` that is the body of `function`, with the
    /// scrutinee's parameter declared unless `declared` is false.
    fn shape(
        identity: &str,
        function: &str,
        declared: bool,
    ) -> Result<usize, V2ClauseControlReason> {
        let package = package();
        let view = ClauseGraphView::new(&package);
        let arguments = function_application(&package, function, identity);
        let parameters = if declared {
            vec![read_node(&arguments[0]).clone()]
        } else {
            Vec::new()
        };
        control_operands(&view, &package, identity, arguments, &parameters, false)
            .map(|operands| operands.len())
    }

    #[trace("FR-015-AC-154", "TC-025")]
    #[test]
    fn a_case_over_an_arity_0_union_with_native_arms_contributes_its_arm_bodies() {
        assert_eq!(shape(CONTROL_CASE, "pick", true), Ok(3));
    }

    #[trace("FR-015-AC-161", "TC-025")]
    #[test]
    fn an_if_with_a_non_native_branch_is_refused_and_native_branches_contribute_all_operands() {
        // `texts` has Text branches and `plain` has Integer branches.
        let mut outcomes = [
            shape(CONTROL_IF, "texts", true),
            shape(CONTROL_IF, "plain", true),
        ];
        outcomes.sort_by_key(Result::is_ok);
        assert_eq!(
            outcomes,
            [Err(V2ClauseControlReason::IfBranchNotNativeScalar), Ok(3)]
        );
    }

    #[trace("FR-015-AC-162", "TC-025")]
    #[test]
    fn unbounded_union_payload_case_is_refused_but_finite_payload_case_contributes_its_arms() {
        assert_eq!(
            shape(CONTROL_CASE, "area", true),
            Err(V2ClauseControlReason::CaseUnionPayloadNotSupported)
        );
        assert_eq!(shape(CONTROL_CASE, "finite_area", true), Ok(3));
    }

    #[trace("FR-015-AC-163", "TC-025")]
    #[test]
    fn a_case_with_a_non_native_arm_body_is_refused_for_the_arm() {
        assert_eq!(
            shape(CONTROL_CASE, "words", true),
            Err(V2ClauseControlReason::CaseArmNotNativeScalar)
        );
    }

    #[trace("FR-015-AC-171", "TC-025")]
    #[test]
    fn a_case_whose_scrutinee_is_not_a_declared_operation_parameter_is_refused() {
        assert_eq!(
            shape(CONTROL_CASE, "pick", false),
            Err(V2ClauseControlReason::CaseScrutineeNotParameter)
        );
    }
}

#[cfg(test)]
mod tuple_option_budget_tests {
    use super::*;
    use crate::kani::generate::context::{test_context, GenerationContext};
    use filament_exact::{Cancel, CancelCause, Stop};
    use ix_trace_rs::trace;

    #[trace("FR-015-AC-177", "FR-054-AC-24", "TC-068")]
    #[test]
    fn repeated_tuple_option_reads_stop_on_the_caller_cancellation() {
        let twin = native_twin::Twin::with_bounded_amount_implication_condition(
            "result = (present(amount) implies ((value(amount)[0] <= 1000 and value(amount)[0] <= 1000) and value(amount)[1]))",
        )
        .with_tuple_option_amount();
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let locus = GenerationContext::locus(1, "read Kani option record");
        let cancel = Cancel::new();

        {
            let view = ClauseGraphView::new(&package);
            let mut generation = test_context(cancel.clone(), 1_000_000);
            view.prepare_option_records(&clause, &mut generation.traversal(), locus)
                .expect("the caller-funded tuple resolver admits the repeated reads");
        }
        let cancelled = Cancel::new();
        cancelled.cancel(CancelCause::Requested);
        let denied = {
            let view = ClauseGraphView::new(&package);
            let mut generation = test_context(cancelled.clone(), 1_000_000);
            view.prepare_option_records(&clause, &mut generation.traversal(), locus)
                .expect_err("a cancelled caller stops the repeated tuple read")
        };
        assert!(matches!(
            denied,
            Stop::Cancelled {
                cause: CancelCause::Requested
            }
        ));
    }

    #[trace("FR-015-AC-177", "FR-054-AC-24", "TC-068")]
    #[test]
    fn retained_tuple_shape_snapshot_stops_on_the_caller_cancellation() {
        let twin = native_twin::Twin::with_bounded_amount_implication_condition(
            "result = (present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1]))",
        )
        .with_tuple_option_amount();
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let locus = GenerationContext::locus(1, "read Kani option record");
        let cancel = Cancel::new();

        let retained = {
            let view = ClauseGraphView::new(&package);
            let mut generation = test_context(cancel.clone(), 1_000_000);
            view.prepare_option_records(&clause, &mut generation.traversal(), locus)
                .expect("the tuple shape is prepared through the original ledger");
            view.prepared_tuple_shapes_with_budget(&mut generation.traversal())
                .expect("the cached shape copy is funded")
                .expect("the small retained tuple snapshot allocates")
        };
        assert!(!retained.is_empty());

        let cancelled = Cancel::new();
        let denied = {
            let view = ClauseGraphView::new(&package);
            let mut generation = test_context(cancelled.clone(), 1_000_000);
            view.prepare_option_records(&clause, &mut generation.traversal(), locus)
                .expect("preparation fits before cancellation");
            cancelled.cancel(CancelCause::Requested);
            view.prepared_tuple_shapes_with_budget(&mut generation.traversal())
                .expect_err("the cancelled caller refuses the cached shape copy")
        };
        assert!(matches!(
            denied,
            Stop::Cancelled {
                cause: CancelCause::Requested
            }
        ));
    }

    #[trace("FR-054-AC-24", "TC-068")]
    #[test]
    fn production_lowerer_stops_repeated_late_reads_on_cancellation() {
        let width = 32;
        let position = width - 1;
        let condition = format!(
            "result = (present(amount) implies ((value(amount)[{position}] <= 1000 and value(amount)[{position}] <= 1000) and value(amount)[{position}] <= 1000))"
        );
        let twin = native_twin::Twin::with_bounded_amount_implication_condition(&condition)
            .with_wide_tuple_option_amount(width);
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let locus = GenerationContext::locus(1, "read Kani option record");
        let cancel = Cancel::new();
        let claim = V2ClauseObligationClaim {
            obligation: crate::kani::test_support::fixture_obligation(),
            record: crate::kani::identity::V2ClauseObligationRecord {
                occurrence: crate::core::requirement::RequirementOccurrence {
                    node_id: clause.clone(),
                    role: filament_contract_model::CheckedOccurrenceRole::Expression,
                    ordinal: 0,
                },
                kind: ObligationKind::Postcondition,
                parameters: Vec::new(),
                state_reads: Vec::new(),
            },
        };
        let read_view = ClauseGraphView::new(&package);
        let generation = test_context(Cancel::new(), 1_000_000);
        let read = read_clause(
            &clause,
            &read_view,
            generation.bounds(),
            generation.storage(),
        )
        .expect("the reader continues")
        .expect("the late tuple reads are lowered");
        let late_path = position.to_string();
        assert!(read.inputs.iter().any(|input| matches!(
            &input.leaf,
            ClauseLeaf::Payload(path) if path == &late_path
        )));
        let run = |generation: &mut GenerationContext| {
            let view = ClauseGraphView::new(&package);
            lower(
                &view,
                &clause,
                ObligationKind::Postcondition,
                &claim,
                IntegerRoute::General,
                &crate::kani::tractability::TractabilityTable::empty(),
                generation,
                1,
            )
        };

        run(&mut test_context(cancel.clone(), 1_000_000))
            .expect("the production lowerer consumes the repeated position-31 reads");

        let cancelled = Cancel::new();
        cancelled.cancel(CancelCause::Requested);
        let stopped = match run(&mut test_context(cancelled.clone(), 1_000_000)) {
            Err(error) => error,
            Ok(_) => panic!("a cancelled caller stops production lowering"),
        };
        assert!(matches!(
            stopped,
            ClauseLoweringError::Stopped(Stop::Cancelled {
                cause: CancelCause::Requested
            })
        ));
    }
}
