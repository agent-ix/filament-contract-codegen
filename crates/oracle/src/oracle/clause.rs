//! V2 state-clause condition oracles over admitted checked packages.

mod native;

use std::collections::BTreeMap;

use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use filament_exact::IntegerDomain;
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use crate::core::ir::clause::{
    ClauseCondition, ClauseGraphView, ClauseInput, ClauseInputSide, ClauseLeaf, ClauseTerm,
    read_clause,
};
use crate::core::source_map::SourceProbe;

use super::claim::{ClaimDisposition, ClaimMap};
use super::operator_catalog::IntegerOperator;
use super::scalar::render::{clause_scalar_operation, render_clause_operation_helpers};
use super::scalar::{
    BooleanOperator, DecimalOperator, EqualityOperandKind, ExactScalarOperation,
    OperationProvenance, OrderingOperandKind,
};

/// A state field or bounded operation value supplied to one generated clause oracle.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ClauseOracleInput {
    /// The generated input name.
    pub name: String,
    /// The name this input is declared under: the operation parameter or the model field.
    #[serde(skip)]
    pub declared_name: String,
    /// Admitted declaring field and name when this input reads model state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_field: Option<ClauseOracleStateField>,
    /// Whether this parameter is a Boolean rather than an integer.
    pub boolean: bool,
    /// Complete Decimal carrier type when this checked input is Decimal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal_type: Option<ClauseOracleDecimalType>,
    /// Inclusive lower bound from the admitted model member or parameter type.
    pub lower: i128,
    /// Inclusive upper bound from the admitted model member or parameter type.
    pub upper: i128,
}

/// Serializable checked Decimal bounds and interpretation retained by a clause input.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClauseOracleDecimalType {
    /// Inclusive coefficient lower bound.
    pub coefficient_min: i128,
    /// Inclusive coefficient upper bound.
    pub coefficient_max: i128,
    /// Inclusive minimum carried scale.
    pub min_scale: u32,
    /// Inclusive maximum carried scale and arithmetic target scale.
    pub max_scale: u32,
    /// Exact rounding spelling from the checked type.
    pub rounding: String,
}

/// Source identity of a model state field read by a clause oracle.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ClauseOracleStateField {
    /// Model object declaration that owns the selected field.
    pub declaring_node_id: CheckedNodeId,
    /// Field name in that declaration.
    pub field_name: String,
}

/// Checked inputs and operations of one clause-identified Boolean condition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct V2ClauseDescriptor {
    /// The clause node that owns the oracle claim.
    pub node_id: CheckedNodeId,
    /// Referenced condition expression, if the third argument is a reference.
    pub condition_node_id: Option<CheckedNodeId>,
    /// Ordered operand values and their admitted inclusive bounds.
    pub inputs: Vec<ClauseOracleInput>,
    /// Checked scalar operation identities in evaluation-plan order.
    /// An empty plan emits a direct Boolean read; otherwise oracle_clause accepts a meter
    /// and returns `Result<Outcome<bool>, ClauseStop>`.
    pub operation_identities: Vec<String>,
    /// Number of implication consequents derived from the condition tree.
    pub expected_consequents: u32,
}

/// One generated oracle of a V2 clause's Boolean condition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct V2ClauseOracle {
    /// Selected native integer capacity decisions, when requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_integer_selection: Option<crate::core::native_integer::NativeIntegerSelection>,
    /// The operation's checked provenance.
    pub provenance: OperationProvenance,
    /// Self-contained generated Rust source. Retained in memory for harness embedding.
    #[serde(skip)]
    pub source: String,
    /// Descriptor derived from the admitted condition.
    pub descriptor: V2ClauseDescriptor,
    /// Probe regions derived from the generated source and the checked condition.
    pub source_map: Vec<V2ClauseCoverageRegion>,
}

/// The one requested clause's generated-or-refused disposition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct V2ClauseClaim {
    /// Exact requested node.
    pub node_id: CheckedNodeId,
    /// Generated oracle or typed refusal.
    pub result: ClaimDisposition<V2ClauseOracle, V2ClauseRefusal>,
}

/// One source span for a V2 clause condition oracle.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct V2ClauseCoverageRegion {
    /// Generated Rust artifact containing the probe.
    pub artifact_path: String,
    /// Checked clause node that owns the condition.
    pub node_id: CheckedNodeId,
    /// Evaluation entry or implication consequent.
    pub role: String,
    /// One-based first source line.
    pub start_line: u32,
    /// One-based last source line.
    pub end_line: u32,
    /// Exact executable token to measure.
    pub probe: SourceProbe,
    /// Consequent census, present on the evaluation entry only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_consequents: Option<u32>,
}

/// Why a selected clause condition could not be generated.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum V2ClauseRefusal {
    /// The checked clause's body is outside this generator's supported shape.
    UnsupportedCondition,
    /// A checked operator has no plan for the supplied operands or result domain.
    OperatorNotSupported {
        /// The original checked operation identity.
        operation_identity: String,
    },
    /// An admitted node is absent or is not a state clause.
    NotClause,
    /// Source rendering exceeded a finite ceiling or failed internally.
    Render,
    /// A source operation cannot retain its complete population in the native kernel.
    NativeCapability {
        /// Authentic checked clause.
        node_id: CheckedNodeId,
        /// Refused operator identity, absent for a literal or input.
        operation_identity: Option<String>,
        /// Evaluation-plan index.
        step: usize,
        /// Typed reason distinct from semantic-domain refusal.
        reason: NativeClauseCapabilityReason,
        /// Complete operand intervals given to the kernel constructor.
        operands: Vec<crate::core::native_integer::NativeIntegerIntervalDecision>,
    },
}

/// Why an admitted clause cannot use the native integer route.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeClauseCapabilityReason {
    /// An authored literal or endpoint does not fit signed i128.
    EndpointNotRepresentable,
    /// The operation's complete interval image exceeds kernel capacity.
    CapacityExceeded,
    /// The operation has no native evaluator.
    UnsupportedOperation,
}

/// Derive the typed descriptor of an admitted V2 clause condition without rendering source.
pub fn derive_v2_clause_descriptor(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> Result<V2ClauseDescriptor, V2ClauseRefusal> {
    let nodes = ClauseGraphView::new(package);
    derive_v2_clause_descriptor_with_view(node_id, &nodes)
}

pub fn derive_v2_clause_descriptor_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<V2ClauseDescriptor, V2ClauseRefusal> {
    Ok(plan_clause(node_id, nodes)?.descriptor)
}

/// The width of each operation of a clause after range propagation (FR-056-AC-2): the largest
/// bit width, over the operation's operands, of the inclusive interval propagated to it. Entries
/// follow [`V2ClauseDescriptor::operation_identities`].
///
/// Intervals are propagated in `i128`, with the same image and semantic-domain clipping the
/// native rendering uses, but without the native kernel's capacity limit. The width is `None`
/// for an operation with no integer operand and for one whose operand interval leaves `i128`.
///
/// # Errors
///
/// The refusal of the clause plan.
pub fn derive_v2_clause_operation_widths(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> Result<Vec<(String, Option<u32>)>, V2ClauseRefusal> {
    clause_operation_widths(node_id, &ClauseGraphView::new(package))
}

/// The propagated width and divisor shape of each clause operation, in descriptor order.
/// Division-family operations carry `Some(true)` exactly when the lowered divisor range is a
/// singleton; non-division operations carry `None`.
pub fn derive_v2_clause_operation_features(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> Result<Vec<(String, Option<u32>, Option<bool>, Option<&'static str>)>, V2ClauseRefusal> {
    clause_operation_features(node_id, &ClauseGraphView::new(package))
}

/// The smallest bit count `n` such that every value of `[lower, upper]` is representable in `n`
/// bits: unsigned `bits(upper)` when `lower >= 0`, else two's complement signed.
///
/// The native carrier is signed, so `[0, 2^k]` counts as `k + 1` bits.
#[must_use]
pub fn interval_bits(lower: i128, upper: i128) -> u32 {
    let unsigned_bits = |value: u128| u128::BITS - value.leading_zeros();
    if lower >= 0 {
        // A non-negative lower bound is at most `upper`; `upper` is non-negative.
        unsigned_bits(upper.unsigned_abs())
    } else {
        // `!lower` is `-lower - 1`, the magnitude two's complement needs for a negative bound.
        let negative = unsigned_bits((!lower).unsigned_abs());
        let positive = if upper >= 0 {
            unsigned_bits(upper.unsigned_abs())
        } else {
            0
        };
        negative.max(positive) + 1
    }
}

type Interval = (i128, i128);

pub fn clause_operation_widths(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<Vec<(String, Option<u32>)>, V2ClauseRefusal> {
    Ok(clause_operation_features(node_id, nodes)?
        .into_iter()
        .map(|(identity, width, _, _)| (identity, width))
        .collect())
}

pub fn clause_operation_features(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<Vec<(String, Option<u32>, Option<bool>, Option<&'static str>)>, V2ClauseRefusal> {
    let prepared = plan_clause(node_id, nodes)?;
    let mut ranges: Vec<Option<Interval>> = Vec::with_capacity(prepared.plan.len());
    let mut widths = Vec::new();
    for step in &prepared.plan {
        let range = match &step.term {
            StepTerm::Boolean(_) => None,
            StepTerm::Integer(value) => value.parse::<i128>().ok().map(|value| (value, value)),
            StepTerm::Input(input) if input.boolean => None,
            StepTerm::Input(input) => Some((input.lower, input.upper)),
            StepTerm::DecimalInput { .. } => None,
            StepTerm::OptionValue { payload, .. } if payload.boolean => None,
            StepTerm::OptionValue { payload, .. } => Some((payload.lower, payload.upper)),
            StepTerm::Binder { source, .. } => ranges.get(*source).copied().flatten(),
            StepTerm::IntegerConversion {
                operand, target, ..
            } => ranges
                .get(*operand)
                .copied()
                .flatten()
                .map(|range| conversion_range(range, *target)),
            StepTerm::Let { body, .. } => ranges.get(*body).copied().flatten(),
            StepTerm::If { then, other, .. } => hull(&[
                ranges.get(*then).copied().flatten(),
                ranges.get(*other).copied().flatten(),
            ]),
            StepTerm::Case { arms, .. } => hull(
                &arms
                    .iter()
                    .map(|arm| ranges.get(*arm).copied().flatten())
                    .collect::<Vec<_>>(),
            ),
            StepTerm::Operation {
                identity,
                operation,
                arguments,
            } => {
                let operands: Vec<Option<Interval>> = arguments
                    .iter()
                    .map(|child| ranges.get(*child).copied().flatten())
                    .collect();
                let width = match operation {
                    ExactScalarOperation::Ordering { .. }
                    | ExactScalarOperation::Equality {
                        operands: EqualityOperandKind::Integer,
                        ..
                    }
                    | ExactScalarOperation::IntegerArithmetic { .. }
                    | ExactScalarOperation::IntegerDivision { .. }
                    | ExactScalarOperation::IntegerRemainder { .. }
                    | ExactScalarOperation::IntegerModulo { .. } => operands
                        .iter()
                        .map(|operand| operand.map(|(lower, upper)| interval_bits(lower, upper)))
                        .try_fold(0, |widest: u32, bits| bits.map(|bits| widest.max(bits)))
                        .filter(|_| !operands.is_empty()),
                    _ => None,
                };
                let divisor_constant = divisor_constant_feature(operation, &operands);
                let division_profile = division_profile_feature(operation);
                widths.push((identity.clone(), width, divisor_constant, division_profile));
                match operation {
                    ExactScalarOperation::IntegerArithmetic { operator, domain } => {
                        image(*operator, &operands).map(|capacity| clip(capacity, domain))
                    }
                    _ => None,
                }
            }
        };
        ranges.push(range);
    }
    Ok(widths)
}

/// Whether the lowered divisor interval of a division-family operation is a singleton.
fn divisor_constant_feature(
    operation: &ExactScalarOperation,
    operands: &[Option<Interval>],
) -> Option<bool> {
    matches!(
        operation,
        ExactScalarOperation::IntegerDivision { .. }
            | ExactScalarOperation::IntegerRemainder { .. }
            | ExactScalarOperation::IntegerModulo { .. }
    )
    .then(|| {
        operands
            .get(1)
            .copied()
            .flatten()
            .map(|(lower, upper)| lower == upper)
    })
    .flatten()
}

fn division_profile_feature(operation: &ExactScalarOperation) -> Option<&'static str> {
    match operation {
        ExactScalarOperation::IntegerDivision { profile, .. }
        | ExactScalarOperation::IntegerRemainder { profile, .. } => Some(match profile {
            filament_exact::DivisionProfile::Truncating => "truncating",
            filament_exact::DivisionProfile::Floor => "floor",
            filament_exact::DivisionProfile::Euclidean => "euclidean",
        }),
        ExactScalarOperation::IntegerModulo { .. } => Some("euclidean"),
        _ => None,
    }
}

/// The smallest interval holding every branch interval, or `None` when a branch has none.
fn hull(branches: &[Option<Interval>]) -> Option<Interval> {
    let mut hull: Option<Interval> = None;
    for branch in branches {
        let (lower, upper) = (*branch)?;
        hull = Some(match hull {
            Some((low, high)) => (low.min(lower), high.max(upper)),
            None => (lower, upper),
        });
    }
    hull
}

/// The exact image of an integer operation over operand intervals, or `None` past `i128`.
fn image(operator: IntegerOperator, operands: &[Option<Interval>]) -> Option<Interval> {
    match (operator, operands) {
        (IntegerOperator::Negate, [Some((lower, upper))]) => {
            Some((upper.checked_neg()?, lower.checked_neg()?))
        }
        (IntegerOperator::Add, [Some((a, b)), Some((c, d))]) => {
            Some((a.checked_add(*c)?, b.checked_add(*d)?))
        }
        (IntegerOperator::Subtract, [Some((a, b)), Some((c, d))]) => {
            Some((a.checked_sub(*d)?, b.checked_sub(*c)?))
        }
        (IntegerOperator::Multiply, [Some((a, b)), Some((c, d))]) => {
            let products = [
                a.checked_mul(*c)?,
                a.checked_mul(*d)?,
                b.checked_mul(*c)?,
                b.checked_mul(*d)?,
            ];
            Some((*products.iter().min()?, *products.iter().max()?))
        }
        _ => None,
    }
}

/// The values that complete the semantic-domain check: the image clipped to a bounded domain,
/// the whole image when the clip is empty (as the native rendering retains it).
fn clip(capacity: Interval, domain: &filament_exact::IntegerDomain) -> Interval {
    let filament_exact::IntegerDomain::Bounded(bound) = domain else {
        return capacity;
    };
    let Ok(bound) = filament_exact::NativeIntegerInterval::try_from(bound) else {
        return capacity;
    };
    let (lower, upper) = (capacity.0.max(bound.lower()), capacity.1.min(bound.upper()));
    if lower <= upper {
        (lower, upper)
    } else {
        capacity
    }
}

/// Settle one selected clause as one typed claim-map entry.
pub fn generate_v2_clause_claim_map(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> ClaimMap<V2ClauseClaim> {
    let result = match generate_v2_clause_oracle(package, node_id) {
        Ok(generated) => ClaimDisposition::Generated(Box::new(generated)),
        Err(refusal) => ClaimDisposition::Refused { refusal },
    };
    ClaimMap {
        source: filament_contract_model::ContractSourceV1 {
            name: package.name().into(),
            lock: package.lock().clone(),
        },
        blocked: Vec::new(),
        items: vec![V2ClauseClaim {
            node_id: node_id.clone(),
            result,
        }],
    }
}

struct PreparedClause {
    descriptor: V2ClauseDescriptor,
    names: BTreeMap<ClauseInput, String>,
    plan: Vec<Step>,
    root: usize,
}

fn plan_clause(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<PreparedClause, V2ClauseRefusal> {
    let clause = nodes.node(node_id).ok_or(V2ClauseRefusal::NotClause)?;
    if &*clause.node_tag != "state" || &*clause.semantic_form != "state_clause" {
        return Err(V2ClauseRefusal::NotClause);
    }
    let condition = read_clause(node_id, nodes).ok_or(V2ClauseRefusal::UnsupportedCondition)?;
    plan_condition(node_id, condition).map_err(|refusal| match refusal {
        V2ClauseRefusal::OperatorNotSupported { .. } => V2ClauseRefusal::UnsupportedCondition,
        other => other,
    })
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn plan_condition(
    node_id: &CheckedNodeId,
    condition: ClauseCondition,
) -> Result<PreparedClause, V2ClauseRefusal> {
    let mut taken = std::collections::BTreeSet::new();
    let names = condition
        .inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let side = match input.side {
                ClauseInputSide::Current => "current",
                ClauseInputSide::Pre => "pre",
                ClauseInputSide::Parameter => "parameter",
                ClauseInputSide::Result => "result",
            };
            let leaf = match &input.leaf {
                ClauseLeaf::Whole => String::new(),
                ClauseLeaf::Presence => "_present".to_owned(),
                ClauseLeaf::Payload(path) if path.is_empty() => "_value".to_owned(),
                ClauseLeaf::Payload(path) => format!("_value_{path}"),
            };
            let candidate = format!("{side}_{}{leaf}", input.name);
            let name = if syn::parse_str::<syn::Ident>(&candidate).is_ok()
                && !taken.contains(&candidate)
            {
                candidate
            } else {
                format!("input_{index}")
            };
            taken.insert(name.clone());
            (input.clone(), name)
        })
        .collect::<BTreeMap<_, _>>();
    let mut plan = Vec::new();
    let root = lower(&condition.term, &names, &mut plan)?;
    if plan.get(root).ok_or(V2ClauseRefusal::Render)?.kind != ValueKind::Boolean {
        return Err(V2ClauseRefusal::UnsupportedCondition);
    }
    let operation_identities = plan
        .iter()
        .filter_map(|step| match &step.term {
            StepTerm::Operation { identity, .. } => Some(identity.clone()),
            StepTerm::IntegerConversion { target, .. } => Some(
                if target.is_some() {
                    "filament.op.numeric.narrow"
                } else {
                    "filament.op.numeric.convert"
                }
                .to_owned(),
            ),
            _ => None,
        })
        .collect();
    let decimal_types = decimal_input_types(&condition.term);
    let inputs = condition
        .inputs
        .iter()
        .map(|input| {
            Ok(ClauseOracleInput {
                name: names.get(input).ok_or(V2ClauseRefusal::Render)?.clone(),
                declared_name: input.name.clone(),
                state_field: input.declaring_node_id.as_ref().map(|declaring_node_id| {
                    ClauseOracleStateField {
                        declaring_node_id: declaring_node_id.clone(),
                        field_name: input.name.clone(),
                    }
                }),
                boolean: input.boolean,
                decimal_type: decimal_types
                    .get(input)
                    .map(clause_decimal_type)
                    .transpose()?,
                lower: input.lower,
                upper: input.upper,
            })
        })
        .collect::<Result<Vec<_>, V2ClauseRefusal>>()?;
    let descriptor = V2ClauseDescriptor {
        node_id: node_id.clone(),
        condition_node_id: condition.condition_node_id,
        inputs,
        operation_identities,
        expected_consequents: consequent_count(&plan)?,
    };
    Ok(PreparedClause {
        descriptor,
        names,
        plan,
        root,
    })
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn decimal_input_types(term: &ClauseTerm) -> BTreeMap<ClauseInput, filament_exact::DecimalType> {
    fn visit(term: &ClauseTerm, result: &mut BTreeMap<ClauseInput, filament_exact::DecimalType>) {
        match term {
            ClauseTerm::DecimalInput { input, value_type } => {
                result.insert(input.clone(), value_type.clone());
            }
            ClauseTerm::Operation { arguments, .. }
            | ClauseTerm::DecimalOperation { arguments, .. } => {
                for argument in arguments {
                    visit(argument, result);
                }
            }
            ClauseTerm::IntegerDivision {
                dividend, divisor, ..
            } => {
                visit(dividend, result);
                visit(divisor, result);
            }
            ClauseTerm::FunctionCall { arguments, .. } => {
                for argument in arguments {
                    visit(argument, result);
                }
            }
            ClauseTerm::Let { value, body, .. } => {
                visit(value, result);
                visit(body, result);
            }
            ClauseTerm::If {
                condition,
                then,
                other,
            } => {
                visit(condition, result);
                visit(then, result);
                visit(other, result);
            }
            ClauseTerm::Case { arms, .. } => {
                for arm in arms {
                    visit(arm, result);
                }
            }
            ClauseTerm::Boolean(_)
            | ClauseTerm::Integer(_)
            | ClauseTerm::Input(_)
            | ClauseTerm::Enum { .. }
            | ClauseTerm::OptionValue { .. }
            | ClauseTerm::Binder { .. } => {}
        }
    }

    let mut result = BTreeMap::new();
    visit(term, &mut result);
    result
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn clause_decimal_type(
    value_type: &filament_exact::DecimalType,
) -> Result<ClauseOracleDecimalType, V2ClauseRefusal> {
    Ok(ClauseOracleDecimalType {
        coefficient_min: value_type
            .lower()
            .to_string()
            .parse()
            .map_err(|_| V2ClauseRefusal::Render)?,
        coefficient_max: value_type
            .upper()
            .to_string()
            .parse()
            .map_err(|_| V2ClauseRefusal::Render)?,
        min_scale: value_type.min_scale(),
        max_scale: value_type.max_scale(),
        rounding: value_type.rounding().as_str().to_owned(),
    })
}

#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
fn decimal_clause_operator(identity: &str) -> Option<DecimalOperator> {
    Some(match identity {
        "filament.op.decimal.add" => DecimalOperator::Add,
        "filament.op.decimal.sub" => DecimalOperator::Subtract,
        "filament.op.decimal.mul" => DecimalOperator::Multiply,
        "filament.op.decimal.div" => DecimalOperator::Divide,
        "filament.op.decimal.negate" => DecimalOperator::Negate,
        "filament.op.numeric.convert_rounding" => DecimalOperator::Round,
        _ => return None,
    })
}

fn is_decimal_value(kind: ValueKind) -> bool {
    matches!(kind, ValueKind::Decimal | ValueKind::DecimalResult)
}

fn joined_value_kind(kinds: &[ValueKind]) -> Result<ValueKind, V2ClauseRefusal> {
    let first = *kinds.first().ok_or(V2ClauseRefusal::Render)?;
    if kinds.iter().all(|kind| is_decimal_value(*kind)) {
        Ok(ValueKind::Decimal)
    } else if kinds.iter().all(|kind| *kind == first) {
        Ok(first)
    } else {
        Err(V2ClauseRefusal::UnsupportedCondition)
    }
}

/// Generate a checked V2 clause's Boolean condition oracle.
pub fn generate_v2_clause_oracle(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    let nodes = ClauseGraphView::new(package);
    generate_v2_clause_oracle_with_view(node_id, &nodes)
}

/// Select kernel-admitted native integers for every supported intermediate.
///
/// The authentic checked clause and its original parameter domains are retained;
/// an ineligible operation returns a source-associated capability refusal.
pub fn generate_v2_clause_native_oracle(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    let nodes = ClauseGraphView::new(package);
    generate_v2_clause_native_oracle_with_view(node_id, &nodes)
}

pub fn generate_v2_clause_native_oracle_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    generate_clause_oracle_with_view(node_id, nodes, IntegerRenderPolicy::Native)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum IntegerRenderPolicy {
    General,
    /// Native integers; the stop is a payload-free Copy kind (the proof path).
    Native,
}

impl IntegerRenderPolicy {
    fn is_native(self) -> bool {
        self == Self::Native
    }
}

pub fn generate_v2_clause_oracle_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    generate_clause_oracle_with_view(node_id, nodes, IntegerRenderPolicy::General)
}

fn generate_clause_oracle_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    policy: IntegerRenderPolicy,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    let prepared = plan_clause(node_id, nodes)?;
    render_condition(node_id, prepared, policy, false).map(|(oracle, _)| oracle)
}

/// Lower and render a value clause using the same checked plan and native kernel as state clauses.
/// The second result records whether the oracle takes the evaluation meter and returns a stop.
#[implements("FR-019-AC-55")]
pub fn generate_native_value_clause_oracle(
    node_id: &CheckedNodeId,
    condition: ClauseCondition,
) -> Result<(V2ClauseOracle, bool), V2ClauseRefusal> {
    render_condition(
        node_id,
        plan_condition(node_id, condition)?,
        IntegerRenderPolicy::Native,
        true,
    )
}

/// Lower and render a value clause through Exact's general scalar evaluators.
#[implements("FR-019-AC-55", "FSpec-FR-484-AC-1")]
pub fn generate_exact_value_clause_oracle(
    node_id: &CheckedNodeId,
    condition: ClauseCondition,
) -> Result<(V2ClauseOracle, bool), V2ClauseRefusal> {
    render_condition(
        node_id,
        plan_condition(node_id, condition)?,
        IntegerRenderPolicy::General,
        true,
    )
}

fn render_condition(
    node_id: &CheckedNodeId,
    prepared: PreparedClause,
    policy: IntegerRenderPolicy,
    allow_control_only: bool,
) -> Result<(V2ClauseOracle, bool), V2ClauseRefusal> {
    let PreparedClause {
        descriptor,
        names,
        plan,
        root,
    } = prepared;
    let metered = if allow_control_only {
        !matches!(
            plan.get(root).ok_or(V2ClauseRefusal::Render)?.term,
            StepTerm::Boolean(_) | StepTerm::Input(_)
        )
    } else {
        !descriptor.operation_identities.is_empty()
    };
    let operations = plan
        .iter()
        .enumerate()
        .filter_map(|(index, step)| match &step.term {
            StepTerm::Operation {
                identity,
                operation,
                ..
            } => Some((
                format!("scalar_{index}"),
                identity.clone(),
                operation.clone(),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    let (mut source, native_integer_selection) = if policy.is_native() {
        let (source, selected) = native::helpers(&plan, node_id, allow_control_only)?;
        (source, Some(selected))
    } else {
        (
            render_clause_operation_helpers(&operations).map_err(|_| V2ClauseRefusal::Render)?,
            None,
        )
    };
    source.push_str(if policy.is_native() {
        THIN_STOP_TYPE
    } else {
        STOP_TYPE
    });
    if metered {
        source.push_str(if policy.is_native() {
            THIN_MEASURED_HELPER
        } else {
            MEASURED_HELPER
        });
    }
    let integer_type = if policy.is_native() {
        "nx::NativeInteger"
    } else {
        "rt::Integer"
    };
    let parameters = descriptor
        .inputs
        .iter()
        .map(|input| {
            let name = &input.name;
            if input.boolean {
                format!("{name}: bool, ")
            } else if input.decimal_type.is_some() {
                format!("{name}: &rt::Decimal, ")
            } else {
                format!("{name}: &{integer_type}, ")
            }
        })
        .collect::<String>();
    let arguments = descriptor
        .inputs
        .iter()
        .map(|input| format!("{}, ", input.name))
        .collect::<String>();
    if !metered {
        // A literal or Boolean read has no accounted operation. Keep this one entry
        // free of a meter allocation; no owner operation or charge is skipped.
        let value = match &plan.get(root).ok_or(V2ClauseRefusal::Render)?.term {
            StepTerm::Boolean(value) => value.to_string(),
            StepTerm::Input(input) if input.boolean => {
                names.get(input).ok_or(V2ClauseRefusal::Render)?.clone()
            }
            _ => return Err(V2ClauseRefusal::UnsupportedCondition),
        };
        source.push_str(&format!("\n/// The admitted V2 clause condition, without accounted operations.\npub fn oracle_clause({parameters}) -> bool {{\n    {value}\n}}\n"));
    } else {
        for (index, step) in plan.iter().enumerate() {
            render_step(
                &mut source,
                &plan,
                index,
                step,
                &names,
                &parameters,
                &arguments,
                policy,
            )?;
        }
        if policy.is_native() {
            source.push_str(&format!("\n/// The admitted V2 clause condition; a stop is a payload-free kind.\npub fn oracle_clause({parameters}meter: &mut rt::Meter) -> Result<bool, ClauseStop> {{\n    value_{root}({arguments}meter)\n}}\n"));
        } else {
            source.push_str(&format!("\n/// The admitted V2 clause condition.\npub fn oracle_clause({parameters}meter: &mut rt::Meter) -> Result<rt::Outcome<bool>, ClauseStop> {{\n    match value_{root}({arguments}meter) {{\n        Ok(value) => Ok(rt::Outcome::Completed(value)),\n        Err(ClauseStop::Runtime(outcome)) => Ok(outcome),\n        Err(other) => Err(other),\n    }}\n}}\n"));
        }
    }
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(V2ClauseRefusal::Render);
    }
    let source_map = coverage_regions(&source, node_id, &plan)?;
    Ok((
        V2ClauseOracle {
            native_integer_selection,
            provenance: OperationProvenance::IrConfirmed,
            source,
            descriptor,
            source_map,
        },
        metered,
    ))
}

fn coverage_regions(
    source: &str,
    node_id: &CheckedNodeId,
    plan: &[Step],
) -> Result<Vec<V2ClauseCoverageRegion>, V2ClauseRefusal> {
    let lines = source.lines().collect::<Vec<_>>();
    let entry = lines
        .iter()
        .position(|line| line.starts_with("pub fn oracle_clause("))
        .ok_or(V2ClauseRefusal::Render)?;
    let census = consequent_count(plan)?;
    let mut regions = vec![coverage_region(
        node_id,
        "oracle_evaluation",
        entry,
        0,
        3,
        Some(census),
    )?];
    for (index, step) in plan.iter().enumerate() {
        let StepTerm::Operation {
            operation:
                ExactScalarOperation::Boolean {
                    operator: BooleanOperator::Implies,
                    ..
                },
            arguments,
            ..
        } = &step.term
        else {
            continue;
        };
        let consequent = arguments.get(1).ok_or(V2ClauseRefusal::Render)?;
        let declaration = format!("fn value_{index}(");
        let start = lines
            .iter()
            .position(|line| line.starts_with(&declaration))
            .ok_or(V2ClauseRefusal::Render)?;
        let token = format!("value_{consequent}(");
        let (line, column) = lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .take_while(|(_, line)| !line.starts_with('}'))
            .find_map(|(line, text)| text.find(&token).map(|column| (line, column)))
            .ok_or(V2ClauseRefusal::Render)?;
        regions.push(coverage_region(
            node_id,
            "implication_consequent",
            line,
            column,
            // LLVM can split the call after its `value_` prefix when the right side is
            // skipped. Keep the probe inside that first count-bearing span.
            "value_".len(),
            None,
        )?);
    }
    Ok(regions)
}

fn consequent_count(plan: &[Step]) -> Result<u32, V2ClauseRefusal> {
    u32::try_from(
        plan.iter()
            .filter(|step| {
                matches!(
                    &step.term,
                    StepTerm::Operation {
                        operation: ExactScalarOperation::Boolean {
                            operator: BooleanOperator::Implies,
                            ..
                        },
                        ..
                    }
                )
            })
            .count(),
    )
    .map_err(|_| V2ClauseRefusal::Render)
}

fn coverage_region(
    node_id: &CheckedNodeId,
    role: &str,
    line: usize,
    column: usize,
    width: usize,
    expected_consequents: Option<u32>,
) -> Result<V2ClauseCoverageRegion, V2ClauseRefusal> {
    let line = u32::try_from(line + 1).map_err(|_| V2ClauseRefusal::Render)?;
    let start_column = u32::try_from(column + 1).map_err(|_| V2ClauseRefusal::Render)?;
    let end_column = start_column
        .checked_add(u32::try_from(width).map_err(|_| V2ClauseRefusal::Render)?)
        .ok_or(V2ClauseRefusal::Render)?;
    Ok(V2ClauseCoverageRegion {
        artifact_path: "src/lib.rs".to_owned(),
        node_id: node_id.clone(),
        role: role.to_owned(),
        start_line: line,
        end_line: line,
        probe: SourceProbe {
            line,
            start_column,
            end_column,
        },
        expected_consequents,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ValueKind {
    Boolean,
    Integer,
    Decimal,
    DecimalResult,
}

enum StepTerm {
    IntegerConversion {
        operand: usize,
        target: Option<Interval>,
    },
    Boolean(bool),
    Integer(String),
    Input(ClauseInput),
    DecimalInput {
        input: ClauseInput,
    },
    Operation {
        identity: String,
        operation: ExactScalarOperation,
        arguments: Vec<usize>,
    },
    /// `filament.op.option.value`: the payload leaf where the presence input is true, else the
    /// undefined stop.
    OptionValue {
        presence: ClauseInput,
        payload: ClauseInput,
    },
    /// A read of an enclosing `let` binder; `source` is the step that computed its value.
    Binder {
        binder: usize,
        source: usize,
    },
    Let {
        binder: usize,
        value: usize,
        body: usize,
    },
    If {
        condition: usize,
        then: usize,
        other: usize,
    },
    /// The arms are in declaration order of the union's members; `scrutinee` reads the member index.
    Case {
        scrutinee: ClauseInput,
        arms: Vec<usize>,
    },
}

/// Integer values that a completed conversion can pass to its continuation.
pub fn conversion_range((lower, upper): Interval, target: Option<Interval>) -> Interval {
    let Some((minimum, maximum)) = target else {
        return (lower, upper);
    };
    let intersection = (lower.max(minimum), upper.min(maximum));
    if intersection.0 <= intersection.1 {
        intersection
    } else {
        // The conversion always stops. The continuation can only receive a target member.
        (minimum, maximum)
    }
}

/// One `let` binder in force at a step: its number, its value kind and the step that computed it.
#[derive(Clone, Copy)]
struct ScopedBinder {
    binder: usize,
    kind: ValueKind,
    source: usize,
}

/// A checked literal narrowing keeps its integer value when the target admits it.
/// This is shared by the oracle plan and the independent harness expectation.
pub fn admitted_literal_narrow(term: &ClauseTerm) -> Option<&ClauseTerm> {
    let ClauseTerm::Operation {
        identity,
        arguments,
        result_bound: Some((minimum, maximum)),
    } = term
    else {
        return None;
    };
    if identity != "filament.op.numeric.narrow" {
        return None;
    }
    let [literal @ ClauseTerm::Integer(value)] = arguments.as_slice() else {
        return None;
    };
    let integer = value.parse::<i128>().ok()?;
    (*minimum..=*maximum).contains(&integer).then_some(literal)
}

struct Step {
    kind: ValueKind,
    term: StepTerm,
    /// The binders in force where this step evaluates, outermost first.
    scope: Vec<ScopedBinder>,
}

fn lower(
    term: &ClauseTerm,
    names: &BTreeMap<ClauseInput, String>,
    plan: &mut Vec<Step>,
) -> Result<usize, V2ClauseRefusal> {
    lower_in(term, names, plan, &[])
}

#[implements("FR-015-AC-182", "FSpec-FR-484-AC-1")]
fn lower_in(
    term: &ClauseTerm,
    names: &BTreeMap<ClauseInput, String>,
    plan: &mut Vec<Step>,
    scope: &[ScopedBinder],
) -> Result<usize, V2ClauseRefusal> {
    if plan.len() >= 4096 {
        return Err(V2ClauseRefusal::UnsupportedCondition);
    }
    let kind_of = |plan: &[Step], index: usize| {
        plan.get(index)
            .map(|step| step.kind)
            .ok_or(V2ClauseRefusal::Render)
    };
    let step = match term {
        ClauseTerm::Enum { .. } => return Err(V2ClauseRefusal::UnsupportedCondition),
        ClauseTerm::DecimalInput { input, .. } if names.contains_key(input) => Step {
            kind: ValueKind::Decimal,
            term: StepTerm::DecimalInput {
                input: input.clone(),
            },
            scope: scope.to_vec(),
        },
        ClauseTerm::DecimalInput { .. } => return Err(V2ClauseRefusal::UnsupportedCondition),
        ClauseTerm::Boolean(value) => Step {
            kind: ValueKind::Boolean,
            term: StepTerm::Boolean(*value),
            scope: scope.to_vec(),
        },
        ClauseTerm::Integer(value) => Step {
            kind: ValueKind::Integer,
            term: StepTerm::Integer(value.clone()),
            scope: scope.to_vec(),
        },
        ClauseTerm::Binder { binder } => {
            let bound = scope
                .iter()
                .find(|bound| bound.binder == *binder)
                .ok_or(V2ClauseRefusal::UnsupportedCondition)?;
            Step {
                kind: bound.kind,
                term: StepTerm::Binder {
                    binder: *binder,
                    source: bound.source,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::Let {
            binder,
            value,
            body,
        } => {
            let value = lower_in(value, names, plan, scope)?;
            let mut inner = scope.to_vec();
            inner.push(ScopedBinder {
                binder: *binder,
                kind: kind_of(plan, value)?,
                source: value,
            });
            let body = lower_in(body, names, plan, &inner)?;
            Step {
                kind: kind_of(plan, body)?,
                term: StepTerm::Let {
                    binder: *binder,
                    value,
                    body,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::If {
            condition,
            then,
            other,
        } => {
            let condition = lower_in(condition, names, plan, scope)?;
            let then = lower_in(then, names, plan, scope)?;
            let other = lower_in(other, names, plan, scope)?;
            if kind_of(plan, condition)? != ValueKind::Boolean {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            let kind = joined_value_kind(&[kind_of(plan, then)?, kind_of(plan, other)?])?;
            Step {
                kind,
                term: StepTerm::If {
                    condition,
                    then,
                    other,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::Case { scrutinee, arms } => {
            if !names.contains_key(scrutinee) || arms.is_empty() {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            let arms = arms
                .iter()
                .map(|arm| lower_in(arm, names, plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            let arm_kinds = arms
                .iter()
                .map(|arm| kind_of(plan, *arm))
                .collect::<Result<Vec<_>, _>>()?;
            let kind = joined_value_kind(&arm_kinds)?;
            Step {
                kind,
                term: StepTerm::Case {
                    scrutinee: scrutinee.clone(),
                    arms,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::OptionValue { presence, payload }
            if names.contains_key(presence) && names.contains_key(payload) =>
        {
            Step {
                kind: if payload.boolean {
                    ValueKind::Boolean
                } else {
                    ValueKind::Integer
                },
                term: StepTerm::OptionValue {
                    presence: presence.clone(),
                    payload: payload.clone(),
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::OptionValue { .. } => return Err(V2ClauseRefusal::UnsupportedCondition),
        ClauseTerm::Input(input) if names.contains_key(input) => Step {
            kind: if input.boolean {
                ValueKind::Boolean
            } else {
                ValueKind::Integer
            },
            term: StepTerm::Input(input.clone()),
            scope: scope.to_vec(),
        },
        ClauseTerm::Input(_) => return Err(V2ClauseRefusal::UnsupportedCondition),
        ClauseTerm::FunctionCall {
            parameters,
            body,
            arguments,
            ..
        } => {
            if parameters.len() != arguments.len() {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            // Calls admitted here are pure and acyclic. Inline the checked body into the exact
            // step plan after substituting actuals in declaration order; this keeps the oracle
            // evaluator and the native helper on the same checked call route.
            let substitutions = parameters
                .iter()
                .zip(arguments)
                .map(|((name, _, _, _), argument)| (name.as_str(), argument))
                .collect::<BTreeMap<_, _>>();
            let expanded = substitute_function_parameters(body, &substitutions);
            return lower_in(&expanded, names, plan, scope);
        }
        ClauseTerm::IntegerDivision {
            profile,
            dividend,
            divisor,
            result_bound,
        } => {
            let arguments = [dividend, divisor]
                .into_iter()
                .map(|operand| lower_in(operand, names, plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            for child in &arguments {
                if kind_of(plan, *child)? != ValueKind::Integer {
                    return Err(V2ClauseRefusal::UnsupportedCondition);
                }
            }
            let domain = match result_bound {
                Some((lower, upper)) => {
                    filament_exact::IntegerInterval::new((*lower).into(), (*upper).into())
                        .map(IntegerDomain::Bounded)
                        .map_err(|_| V2ClauseRefusal::UnsupportedCondition)?
                }
                None => IntegerDomain::Mathematical,
            };
            Step {
                kind: ValueKind::Integer,
                term: StepTerm::Operation {
                    identity: "filament.op.integer.div".to_owned(),
                    operation: ExactScalarOperation::IntegerDivision {
                        profile: *profile,
                        domain,
                    },
                    arguments,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::Operation {
            identity,
            arguments,
            result_bound,
        } => {
            if let Some(literal) = admitted_literal_narrow(term) {
                return lower_in(literal, names, plan, scope);
            }
            if matches!(
                identity.as_str(),
                "filament.op.numeric.convert" | "filament.op.numeric.narrow"
            ) {
                let refused = || V2ClauseRefusal::OperatorNotSupported {
                    operation_identity: identity.clone(),
                };
                let [argument] = arguments.as_slice() else {
                    return Err(refused());
                };
                if identity == "filament.op.numeric.narrow"
                    && matches!(argument, ClauseTerm::Integer(_))
                {
                    return Err(refused());
                }
                let target = if identity == "filament.op.numeric.narrow" {
                    Some(result_bound.ok_or_else(refused)?)
                } else {
                    None
                };
                let begin = plan.len();
                let operand = lower_in(argument, names, plan, scope)?;
                if kind_of(plan, operand)? != ValueKind::Integer {
                    plan.truncate(begin);
                    return Err(refused());
                }
                let index = plan.len();
                plan.push(Step {
                    kind: ValueKind::Integer,
                    term: StepTerm::IntegerConversion { operand, target },
                    scope: scope.to_vec(),
                });
                return Ok(index);
            }
            let operation = clause_scalar_operation(identity, *result_bound)
                .ok_or(V2ClauseRefusal::UnsupportedCondition)?;
            let children = arguments
                .iter()
                .map(|child| lower_in(child, names, plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            let actual = children
                .iter()
                .map(|index| {
                    plan.get(*index)
                        .map(|step| step.kind)
                        .ok_or(V2ClauseRefusal::Render)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let (kind, expected) = match &operation {
                ExactScalarOperation::Boolean {
                    operator: BooleanOperator::Not,
                    ..
                } => (ValueKind::Boolean, vec![ValueKind::Boolean]),
                ExactScalarOperation::Boolean { .. } => {
                    (ValueKind::Boolean, vec![ValueKind::Boolean; 2])
                }
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Boolean,
                    ..
                } => (ValueKind::Boolean, vec![ValueKind::Boolean; 2]),
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Integer,
                    ..
                }
                | ExactScalarOperation::Ordering {
                    operands: OrderingOperandKind::Integer,
                    ..
                } => (ValueKind::Boolean, vec![ValueKind::Integer; 2]),
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Decimal,
                    ..
                } => (ValueKind::Boolean, vec![ValueKind::Decimal; 2]),
                ExactScalarOperation::Ordering {
                    operands: OrderingOperandKind::Decimal,
                    ..
                } => (ValueKind::Boolean, vec![ValueKind::Decimal; 2]),
                ExactScalarOperation::IntegerArithmetic {
                    operator: crate::oracle::operator_catalog::IntegerOperator::Negate,
                    ..
                } => (ValueKind::Integer, vec![ValueKind::Integer]),
                ExactScalarOperation::IntegerArithmetic { .. }
                | ExactScalarOperation::IntegerModulo { .. } => {
                    (ValueKind::Integer, vec![ValueKind::Integer; 2])
                }
                _ => return Err(V2ClauseRefusal::UnsupportedCondition),
            };
            if actual.len() != expected.len()
                || actual.iter().zip(&expected).any(|(actual, expected)| {
                    if *expected == ValueKind::Decimal {
                        !is_decimal_value(*actual)
                    } else {
                        actual != expected
                    }
                })
            {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            Step {
                kind,
                term: StepTerm::Operation {
                    identity: identity.clone(),
                    operation,
                    arguments: children,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::DecimalOperation {
            identity,
            arguments,
            target,
        } => {
            let operator =
                decimal_clause_operator(identity).ok_or(V2ClauseRefusal::UnsupportedCondition)?;
            let children = arguments
                .iter()
                .map(|child| lower_in(child, names, plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            let expected = match operator {
                DecimalOperator::Negate | DecimalOperator::Round => vec![ValueKind::Decimal],
                DecimalOperator::Add
                | DecimalOperator::Subtract
                | DecimalOperator::Multiply
                | DecimalOperator::Divide => vec![ValueKind::Decimal; 2],
            };
            if children.len() != expected.len()
                || children
                    .iter()
                    .any(|child| kind_of(plan, *child).map_or(true, |kind| !is_decimal_value(kind)))
            {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            Step {
                kind: ValueKind::DecimalResult,
                term: StepTerm::Operation {
                    identity: identity.clone(),
                    operation: ExactScalarOperation::DecimalArithmetic {
                        operator,
                        target: target.clone(),
                    },
                    arguments: children,
                },
                scope: scope.to_vec(),
            }
        }
    };
    let index = plan.len();
    plan.push(step);
    Ok(index)
}

fn substitute_function_parameters(
    term: &ClauseTerm,
    substitutions: &BTreeMap<&str, &ClauseTerm>,
) -> ClauseTerm {
    match term {
        ClauseTerm::Input(input)
            if input.side == ClauseInputSide::Parameter
                && substitutions.contains_key(input.name.as_str()) =>
        {
            (*substitutions[input.name.as_str()]).clone()
        }
        ClauseTerm::DecimalInput { input, .. }
            if input.side == ClauseInputSide::Parameter
                && substitutions.contains_key(input.name.as_str()) =>
        {
            (*substitutions[input.name.as_str()]).clone()
        }
        ClauseTerm::Operation {
            identity,
            arguments,
            result_bound,
        } => ClauseTerm::Operation {
            identity: identity.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substitute_function_parameters(argument, substitutions))
                .collect(),
            result_bound: *result_bound,
        },
        ClauseTerm::DecimalOperation {
            identity,
            arguments,
            target,
        } => ClauseTerm::DecimalOperation {
            identity: identity.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substitute_function_parameters(argument, substitutions))
                .collect(),
            target: target.clone(),
        },
        ClauseTerm::IntegerDivision {
            profile,
            dividend,
            divisor,
            result_bound,
        } => ClauseTerm::IntegerDivision {
            profile: *profile,
            dividend: Box::new(substitute_function_parameters(dividend, substitutions)),
            divisor: Box::new(substitute_function_parameters(divisor, substitutions)),
            result_bound: *result_bound,
        },
        ClauseTerm::Let {
            binder,
            value,
            body,
        } => ClauseTerm::Let {
            binder: *binder,
            value: Box::new(substitute_function_parameters(value, substitutions)),
            body: Box::new(substitute_function_parameters(body, substitutions)),
        },
        ClauseTerm::If {
            condition,
            then,
            other,
        } => ClauseTerm::If {
            condition: Box::new(substitute_function_parameters(condition, substitutions)),
            then: Box::new(substitute_function_parameters(then, substitutions)),
            other: Box::new(substitute_function_parameters(other, substitutions)),
        },
        ClauseTerm::FunctionCall {
            call_node_id,
            function_node_id,
            function_name,
            helper_name,
            parameters,
            result_boolean,
            body,
            arguments,
        } => ClauseTerm::FunctionCall {
            call_node_id: call_node_id.clone(),
            function_node_id: function_node_id.clone(),
            function_name: function_name.clone(),
            helper_name: helper_name.clone(),
            parameters: parameters.clone(),
            result_boolean: *result_boolean,
            // Preserve the nested declaration's own parameter scope. Its actuals inherit this
            // call's scope and are substituted now; its body is substituted at the nested call.
            body: body.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substitute_function_parameters(argument, substitutions))
                .collect(),
        },
        ClauseTerm::Boolean(_)
        | ClauseTerm::Integer(_)
        | ClauseTerm::Input(_)
        | ClauseTerm::DecimalInput { .. }
        | ClauseTerm::Enum { .. } => term.clone(),
        ClauseTerm::Binder { .. } | ClauseTerm::OptionValue { .. } | ClauseTerm::Case { .. } => {
            term.clone()
        }
    }
}

const STOP_TYPE: &str = r#"
/// A generated condition stopped.
#[derive(Debug)]
pub enum ClauseStop {
    /// A typed runtime evaluation stop.
    Runtime(rt::Outcome<bool>),
    /// A scalar oracle construction stop.
    Oracle(OracleStop),
    /// An admitted integer literal could not be represented.
    InvalidConstant,
}
"#;

const THIN_STOP_TYPE: &str = r#"
/// A generated condition stopped. The kind carries no runtime payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClauseStop {
    /// A typed runtime evaluation was undefined.
    Undefined,
    /// A typed runtime evaluation refused with an integer out of its semantic domain.
    IntegerOutOfDomain,
    /// A typed runtime evaluation refused for another reason.
    Refused,
    /// A typed runtime evaluation did not complete within its meter.
    Incomplete,
    /// A scalar oracle construction stopped.
    Oracle,
    /// An admitted integer literal could not be represented.
    InvalidConstant,
}
"#;

const THIN_MEASURED_HELPER: &str = r#"
fn measured<T>(outcome: rt::Outcome<T>) -> Result<T, ClauseStop> {
    match outcome {
        rt::Outcome::Completed(value) => Ok(value),
        rt::Outcome::Undefined(reason) => {
            core::mem::forget(reason);
            Err(ClauseStop::Undefined)
        }
        rt::Outcome::Refused(reason) => {
            let kind = if matches!(&reason, rt::Refusal::IntegerOutOfDomain { .. }) {
                ClauseStop::IntegerOutOfDomain
            } else {
                ClauseStop::Refused
            };
            core::mem::forget(reason);
            Err(kind)
        }
        rt::Outcome::Incomplete(record) => {
            core::mem::forget(record);
            Err(ClauseStop::Incomplete)
        }
    }
}
"#;

const MEASURED_HELPER: &str = r#"
fn measured<T>(outcome: rt::Outcome<T>) -> Result<T, ClauseStop> {
    match outcome {
        rt::Outcome::Completed(value) => Ok(value),
        rt::Outcome::Undefined(reason) => Err(ClauseStop::Runtime(rt::Outcome::Undefined(reason))),
        rt::Outcome::Refused(reason) => Err(ClauseStop::Runtime(rt::Outcome::Refused(reason))),
        rt::Outcome::Incomplete(record) => Err(ClauseStop::Runtime(rt::Outcome::Incomplete(record))),
    }
}
"#;

/// The call of step `child` from a step that evaluates in the child's own scope, or, for the body of
/// a `let`, in that scope less the binder the `let` just bound (`local`, held as an owned value).
fn child_call(
    plan: &[Step],
    child: usize,
    arguments: &str,
    local: Option<usize>,
) -> Result<String, V2ClauseRefusal> {
    let step = plan.get(child).ok_or(V2ClauseRefusal::Render)?;
    let binders = step
        .scope
        .iter()
        .map(|bound| {
            if Some(bound.binder) == local
                && matches!(
                    bound.kind,
                    ValueKind::Integer | ValueKind::Decimal | ValueKind::DecimalResult
                )
            {
                format!("&bound_{}, ", bound.binder)
            } else {
                format!("bound_{}, ", bound.binder)
            }
        })
        .collect::<String>();
    Ok(format!("value_{child}({arguments}{binders}meter)"))
}

fn decimal_child(
    plan: &[Step],
    child: usize,
    arguments: &str,
    local_name: &str,
) -> Result<(String, String), V2ClauseRefusal> {
    let call = child_call(plan, child, arguments, None)?;
    match plan
        .get(child)
        .map(|step| step.kind)
        .ok_or(V2ClauseRefusal::Render)?
    {
        ValueKind::Decimal => Ok((
            format!("let {local_name} = {call}?;"),
            format!("&{local_name}"),
        )),
        ValueKind::DecimalResult => Ok((
            format!(
                "let {local_name}_result = {call}?;\n    let {local_name} = {local_name}_result.value().clone();"
            ),
            format!("&{local_name}"),
        )),
        _ => Err(V2ClauseRefusal::UnsupportedCondition),
    }
}

#[implements("FR-015-AC-182", "FSpec-FR-484-AC-1")]
fn render_step(
    source: &mut String,
    plan: &[Step],
    index: usize,
    step: &Step,
    names: &BTreeMap<ClauseInput, String>,
    parameters: &str,
    arguments: &str,
    policy: IntegerRenderPolicy,
) -> Result<(), V2ClauseRefusal> {
    let result = match step.kind {
        ValueKind::Boolean => "bool",
        ValueKind::Integer if policy.is_native() => "nx::NativeInteger",
        ValueKind::Integer => "rt::Integer",
        ValueKind::Decimal => "rt::Decimal",
        ValueKind::DecimalResult => "rt::DecimalResult",
    };
    let integer_type = if policy.is_native() {
        "nx::NativeInteger"
    } else {
        "rt::Integer"
    };
    let binder_parameters = step
        .scope
        .iter()
        .map(|bound| match bound.kind {
            ValueKind::Boolean => format!("bound_{}: bool, ", bound.binder),
            ValueKind::Integer if policy.is_native() => {
                format!("bound_{}: &{integer_type}, ", bound.binder)
            }
            ValueKind::Integer => format!("bound_{}: &{integer_type}, ", bound.binder),
            ValueKind::Decimal => format!("bound_{}: &rt::Decimal, ", bound.binder),
            ValueKind::DecimalResult => {
                format!("bound_{}: &rt::DecimalResult, ", bound.binder)
            }
        })
        .collect::<String>();
    source.push_str(&format!("\nfn value_{index}({parameters}{binder_parameters}meter: &mut rt::Meter) -> Result<{result}, ClauseStop> {{\n"));
    source.push_str("    let _ = (&meter, ");
    for name in names.values() {
        source.push_str(name);
        source.push_str(", ");
    }
    for bound in &step.scope {
        source.push_str(&format!("bound_{}, ", bound.binder));
    }
    source.push_str(");\n");
    match &step.term {
        StepTerm::Boolean(value) => source.push_str(&format!("    Ok({value})\n")),
        StepTerm::Integer(value) if policy.is_native() => {
            let value = value.parse::<i128>().map_err(|_| V2ClauseRefusal::Render)?;
            source.push_str(&format!(
                "    Ok(nx::NativeInteger::new({}))\n",
                crate::core::rust_literal::i128_literal(value)
            ));
        }
        StepTerm::Integer(value) => {
            if let Some(integer) = value
                .parse::<i64>()
                .ok()
                .filter(|integer| integer.to_string() == *value)
            {
                let expression = if integer == i64::MIN {
                    "i64::MIN".to_owned()
                } else {
                    format!("{integer}_i64")
                };
                source.push_str(&format!("    Ok(rt::Integer::from({expression}))\n"));
            } else {
                source.push_str(&format!(
                    "    \"{value}\".parse().map_err(|_| ClauseStop::InvalidConstant)\n"
                ));
            }
        }
        StepTerm::Input(input) => source.push_str(&format!(
            "    Ok({}.clone())\n",
            names.get(input).ok_or(V2ClauseRefusal::Render)?
        )),
        StepTerm::IntegerConversion { operand, target } => {
            let call = child_call(plan, *operand, arguments, None)?;
            source.push_str(&format!("    let value = {call}?;\n"));
            if let Some((lower, upper)) = target {
                let lower = crate::core::rust_literal::i128_literal(*lower);
                let upper = crate::core::rust_literal::i128_literal(*upper);
                if policy.is_native() {
                    source.push_str(&format!(
                        "    let target = rt::IntegerInterval::new(rt::Integer::from({lower}), rt::Integer::from({upper})).map_err(|_| ClauseStop::InvalidConstant)?;\n    if !target.contains(&rt::Integer::from(value.value())) {{\n        return Err(ClauseStop::IntegerOutOfDomain);\n    }}\n"
                    ));
                } else {
                    source.push_str(&format!(
                        "    let target = rt::IntegerInterval::new(rt::Integer::from({lower}), rt::Integer::from({upper})).map_err(|_| ClauseStop::InvalidConstant)?;\n    if !target.contains(&value) {{\n        return Err(ClauseStop::Runtime(rt::Outcome::Refused(rt::Refusal::IntegerOutOfDomain {{ target: Box::new(target) }})));\n    }}\n"
                    ));
                }
            }
            source.push_str("    Ok(value)\n");
        }
        StepTerm::DecimalInput { input, .. } => source.push_str(&format!(
            "    Ok({}.clone())\n",
            names.get(input).ok_or(V2ClauseRefusal::Render)?
        )),
        StepTerm::OptionValue { presence, payload } => {
            let presence = names.get(presence).ok_or(V2ClauseRefusal::Render)?;
            let payload = names.get(payload).ok_or(V2ClauseRefusal::Render)?;
            let stop = if policy.is_native() {
                "ClauseStop::Undefined"
            } else {
                "ClauseStop::Runtime(rt::Outcome::Undefined(rt::Undefined::NoneValue))"
            };
            source.push_str(&format!(
                "    if !{presence} {{\n        return Err({stop});\n    }}\n    Ok({payload}.clone())\n"
            ));
        }
        StepTerm::Binder { binder, .. } => {
            source.push_str(&format!("    Ok(bound_{binder}.clone())\n"));
        }
        StepTerm::Let {
            binder,
            value,
            body,
        } => {
            source.push_str(&format!(
                "    let bound_{binder} = {}?;\n    {}\n",
                child_call(plan, *value, arguments, None)?,
                child_call(plan, *body, arguments, Some(*binder))?
            ));
        }
        StepTerm::If {
            condition,
            then,
            other,
        } => {
            let condition = child_call(plan, *condition, arguments, None)?;
            if step.kind == ValueKind::Decimal {
                let (then_declaration, then_value) =
                    decimal_child(plan, *then, arguments, &format!("decimal_then_{index}"))?;
                let (other_declaration, other_value) =
                    decimal_child(plan, *other, arguments, &format!("decimal_other_{index}"))?;
                source.push_str(&format!(
                    "    if {condition}? {{\n        {then_declaration}\n        Ok({then_value}.clone())\n    }} else {{\n        {other_declaration}\n        Ok({other_value}.clone())\n    }}\n"
                ));
            } else {
                source.push_str(&format!(
                    "    if {condition}? {{\n        {}\n    }} else {{\n        {}\n    }}\n",
                    child_call(plan, *then, arguments, None)?,
                    child_call(plan, *other, arguments, None)?
                ));
            }
        }
        StepTerm::Case { scrutinee, arms } => {
            let selector = names.get(scrutinee).ok_or(V2ClauseRefusal::Render)?;
            let (last, leading) = arms.split_last().ok_or(V2ClauseRefusal::Render)?;
            if step.kind == ValueKind::Decimal {
                if policy.is_native() {
                    source.push_str(&format!("    match {selector}.value() {{\n"));
                    for (member, arm) in leading.iter().enumerate() {
                        let (declaration, value) = decimal_child(
                            plan,
                            *arm,
                            arguments,
                            &format!("decimal_case_{index}_{member}"),
                        )?;
                        source.push_str(&format!(
                            "        {member} => {{\n            {declaration}\n            Ok({value}.clone())\n        }},\n"
                        ));
                    }
                    let (declaration, value) = decimal_child(
                        plan,
                        *last,
                        arguments,
                        &format!("decimal_case_{index}_last"),
                    )?;
                    source.push_str(&format!(
                        "        _ => {{\n            {declaration}\n            Ok({value}.clone())\n        }},\n    }}\n"
                    ));
                } else {
                    for (member, arm) in leading.iter().enumerate() {
                        let (declaration, value) = decimal_child(
                            plan,
                            *arm,
                            arguments,
                            &format!("decimal_case_{index}_{member}"),
                        )?;
                        source.push_str(&format!(
                            "    if *{selector} == rt::Integer::from({member}_i64) {{\n        {declaration}\n        return Ok({value}.clone());\n    }}\n"
                        ));
                    }
                    let (declaration, value) = decimal_child(
                        plan,
                        *last,
                        arguments,
                        &format!("decimal_case_{index}_last"),
                    )?;
                    source.push_str(&format!("    {declaration}\n    Ok({value}.clone())\n"));
                }
            } else if policy.is_native() {
                source.push_str(&format!("    match {selector}.value() {{\n"));
                for (member, arm) in leading.iter().enumerate() {
                    source.push_str(&format!(
                        "        {member} => {},\n",
                        child_call(plan, *arm, arguments, None)?
                    ));
                }
                // The index is an `i128` value: the last member's arm is the exhaustive pattern, and
                // no arm exists for a value outside the declared members.
                source.push_str(&format!(
                    "        _ => {},\n    }}\n",
                    child_call(plan, *last, arguments, None)?
                ));
            } else {
                for (member, arm) in leading.iter().enumerate() {
                    source.push_str(&format!(
                        "    if *{selector} == rt::Integer::from({member}_i64) {{\n        return {};\n    }}\n",
                        child_call(plan, *arm, arguments, None)?
                    ));
                }
                source.push_str(&format!(
                    "    {}\n",
                    child_call(plan, *last, arguments, None)?
                ));
            }
        }
        StepTerm::Operation {
            operation,
            arguments: children,
            ..
        } => {
            let oracle_stop = if policy.is_native() {
                "|_| ClauseStop::Oracle"
            } else {
                "ClauseStop::Oracle"
            };
            let arg = |position| -> Result<String, V2ClauseRefusal> {
                let child = children.get(position).ok_or(V2ClauseRefusal::Render)?;
                Ok(format!("{}?", child_call(plan, *child, arguments, None)?))
            };
            let call = match operation {
                ExactScalarOperation::Boolean {
                    operator: BooleanOperator::Not,
                    ..
                } => {
                    format!(
                        "let operand = {};\n    let outcome = scalar_{index}(operand, meter).map_err({oracle_stop})?;",
                        arg(0)?
                    )
                }
                ExactScalarOperation::Boolean { operator, .. } => {
                    let decided = match operator {
                        BooleanOperator::And => "!left",
                        BooleanOperator::Or => "left",
                        BooleanOperator::Implies => "!left",
                        BooleanOperator::Not => return Err(V2ClauseRefusal::Render),
                    };
                    format!(
                        "let left = {};\n    let right = if {decided} {{ false }} else {{ {} }};\n    let outcome = scalar_{index}(left, |_| rt::Outcome::Completed(right), meter).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                ExactScalarOperation::IntegerArithmetic {
                    operator: crate::oracle::operator_catalog::IntegerOperator::Negate,
                    ..
                } => {
                    format!(
                        "let operand = {};\n    let outcome = scalar_{index}(&operand, meter).map_err({oracle_stop})?;",
                        arg(0)?
                    )
                }
                ExactScalarOperation::IntegerArithmetic { .. }
                | ExactScalarOperation::IntegerModulo { .. }
                | ExactScalarOperation::IntegerDivision { .. }
                | ExactScalarOperation::Ordering {
                    operands: OrderingOperandKind::Integer,
                    ..
                }
                | ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Integer,
                    ..
                } => {
                    format!(
                        "let left = {};\n    let right = {};\n    let outcome = scalar_{index}(&left, &right, meter).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                ExactScalarOperation::DecimalArithmetic { operator, .. } => match operator {
                    DecimalOperator::Negate | DecimalOperator::Round => {
                        let child = *children.first().ok_or(V2ClauseRefusal::Render)?;
                        let (declaration, operand) = decimal_child(
                            plan,
                            child,
                            arguments,
                            &format!("decimal_operand_{index}"),
                        )?;
                        format!(
                            "{declaration}\n    let outcome = scalar_{index}({operand}, meter).map_err({oracle_stop})?;"
                        )
                    }
                    DecimalOperator::Add
                    | DecimalOperator::Subtract
                    | DecimalOperator::Multiply
                    | DecimalOperator::Divide => {
                        let left_child = *children.first().ok_or(V2ClauseRefusal::Render)?;
                        let right_child = *children.get(1).ok_or(V2ClauseRefusal::Render)?;
                        let (left_declaration, left) = decimal_child(
                            plan,
                            left_child,
                            arguments,
                            &format!("decimal_left_{index}"),
                        )?;
                        let (right_declaration, right) = decimal_child(
                            plan,
                            right_child,
                            arguments,
                            &format!("decimal_right_{index}"),
                        )?;
                        format!(
                            "{left_declaration}\n    {right_declaration}\n    let outcome = scalar_{index}({left}, {right}, meter).map_err({oracle_stop})?;"
                        )
                    }
                },
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Decimal,
                    ..
                }
                | ExactScalarOperation::Ordering {
                    operands: OrderingOperandKind::Decimal,
                    ..
                } => {
                    let left_child = *children.first().ok_or(V2ClauseRefusal::Render)?;
                    let right_child = *children.get(1).ok_or(V2ClauseRefusal::Render)?;
                    let (left_declaration, left) = decimal_child(
                        plan,
                        left_child,
                        arguments,
                        &format!("decimal_left_{index}"),
                    )?;
                    let (right_declaration, right) = decimal_child(
                        plan,
                        right_child,
                        arguments,
                        &format!("decimal_right_{index}"),
                    )?;
                    format!(
                        "{left_declaration}\n    {right_declaration}\n    let outcome = scalar_{index}({left}, {right}, meter).map_err({oracle_stop})?;"
                    )
                }
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Boolean,
                    ..
                } => {
                    format!(
                        "let left = {};\n    let right = {};\n    let outcome = scalar_{index}(left, right, meter).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                _ => return Err(V2ClauseRefusal::Render),
            };
            source.push_str("    ");
            source.push_str(&call);
            source.push_str("\n    measured(outcome)\n");
        }
    }
    source.push_str("}\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;

    #[trace("FR-056-AC-2", "TC-070")]
    #[test]
    fn division_shape_is_a_singleton_test_of_the_lowered_divisor_interval() {
        let division = ExactScalarOperation::IntegerDivision {
            profile: filament_exact::DivisionProfile::Floor,
            domain: filament_exact::IntegerDomain::Mathematical,
        };
        let remainder = ExactScalarOperation::IntegerRemainder {
            profile: filament_exact::DivisionProfile::Floor,
            domain: filament_exact::IntegerDomain::Mathematical,
        };
        let modulo = ExactScalarOperation::IntegerModulo {
            domain: filament_exact::IntegerDomain::Mathematical,
        };
        for operation in [&division, &remainder, &modulo] {
            assert_eq!(
                divisor_constant_feature(operation, &[Some((0, 10)), Some((8, 8))]),
                Some(true)
            );
            assert_eq!(
                divisor_constant_feature(operation, &[Some((0, 10)), Some((-2, 2))]),
                Some(false)
            );
            assert_eq!(
                divisor_constant_feature(operation, &[Some((0, 10)), None]),
                None,
                "an unknown lowered divisor interval carries no shape"
            );
        }
        assert_eq!(division_profile_feature(&division), Some("floor"));
        assert_eq!(division_profile_feature(&remainder), Some("floor"));
        assert_eq!(division_profile_feature(&modulo), Some("euclidean"));
        let addition = ExactScalarOperation::IntegerArithmetic {
            operator: IntegerOperator::Add,
            domain: filament_exact::IntegerDomain::Mathematical,
        };
        assert_eq!(
            divisor_constant_feature(&addition, &[Some((0, 1)), Some((1, 1))]),
            None,
            "non-division operations carry no divisor feature"
        );
        assert_eq!(
            division_profile_feature(&addition),
            None,
            "non-division operations carry no division profile"
        );
    }

    #[trace("FR-019-AC-55", "FSpec-FR-484-AC-1")]
    #[test]
    fn decimal_value_clause_keeps_checked_inputs_and_uses_exact_evaluator() {
        let id: CheckedNodeId = serde_json::from_value(serde_json::json!({
            "package": "decimal-value-clause-test", "path": ["root"], "ordinal": 0,
        }))
        .expect("checked test identity");
        let input = |name: &str| ClauseInput {
            name: name.to_owned(),
            leaf: ClauseLeaf::Whole,
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: false,
            lower: -99,
            upper: 99,
        };
        let left_input = input("left");
        let right_input = input("right");
        let operand_type = filament_exact::DecimalType::new(
            (-99_i64).into(),
            99_i64.into(),
            2,
            2,
            filament_exact::RoundingMode::NearestEven,
        )
        .expect("checked operand type");
        let sum_type = filament_exact::DecimalType::new(
            (-198_i64).into(),
            198_i64.into(),
            2,
            2,
            filament_exact::RoundingMode::NearestEven,
        )
        .expect("checked sum type");
        let decimal_input = |input: ClauseInput| ClauseTerm::DecimalInput {
            input,
            value_type: operand_type.clone(),
        };
        let add = |first: ClauseInput, second: ClauseInput| ClauseTerm::DecimalOperation {
            identity: "filament.op.decimal.add".to_owned(),
            arguments: vec![decimal_input(first), decimal_input(second)],
            target: sum_type.clone(),
        };
        let condition = ClauseCondition {
            term: ClauseTerm::Operation {
                identity: "filament.op.decimal.eq".to_owned(),
                arguments: vec![
                    add(left_input.clone(), right_input.clone()),
                    add(right_input.clone(), left_input.clone()),
                ],
                result_bound: None,
            },
            inputs: vec![left_input, right_input],
            condition_node_id: None,
        };

        let (oracle, metered) = generate_exact_value_clause_oracle(&id, condition)
            .expect("bounded Decimal equality and addition lower through Exact");
        assert!(metered);
        assert_eq!(oracle.descriptor.inputs.len(), 2);
        assert!(oracle.descriptor.inputs.iter().all(|input| {
            input.decimal_type.as_ref().is_some_and(|ty| {
                ty.min_scale == 2 && ty.max_scale == 2 && ty.rounding == "nearest-even"
            })
        }));
        assert!(oracle.source.contains("rt::evaluate_decimal"));
        assert!(oracle.source.contains("left: &rt::Decimal"));
        syn::parse_file(&oracle.source).expect("Exact Decimal oracle source parses");
    }

    #[trace("FR-019-AC-55", "FSpec-FR-484-AC-1")]
    #[test]
    fn decimal_if_and_case_join_checked_values_with_arithmetic_results() {
        let id: CheckedNodeId = serde_json::from_value(serde_json::json!({
            "package": "decimal-control-join-test", "path": ["root"], "ordinal": 0,
        }))
        .expect("checked test identity");
        let input = |name: &str, boolean: bool, upper: i128| ClauseInput {
            name: name.to_owned(),
            leaf: ClauseLeaf::Whole,
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean,
            lower: 0,
            upper,
        };
        let left = input("left", false, 99);
        let right = input("right", false, 99);
        let flag = input("flag", true, 1);
        let tag = input("tag", false, 1);
        let value_type = filament_exact::DecimalType::new(
            (-99_i64).into(),
            99_i64.into(),
            2,
            2,
            filament_exact::RoundingMode::NearestEven,
        )
        .expect("checked Decimal input type");
        let result_type = filament_exact::DecimalType::new(
            (-198_i64).into(),
            198_i64.into(),
            2,
            2,
            filament_exact::RoundingMode::NearestEven,
        )
        .expect("checked Decimal result type");
        let decimal_input = |input: ClauseInput| ClauseTerm::DecimalInput {
            input,
            value_type: value_type.clone(),
        };
        let sum = || ClauseTerm::DecimalOperation {
            identity: "filament.op.decimal.add".to_owned(),
            arguments: vec![decimal_input(left.clone()), decimal_input(right.clone())],
            target: result_type.clone(),
        };
        let cases = [
            (
                "if",
                ClauseTerm::If {
                    condition: Box::new(ClauseTerm::Input(flag.clone())),
                    then: Box::new(sum()),
                    other: Box::new(decimal_input(left.clone())),
                },
                vec![left.clone(), right.clone(), flag],
            ),
            (
                "case",
                ClauseTerm::Case {
                    scrutinee: tag.clone(),
                    arms: vec![sum(), decimal_input(left.clone())],
                },
                vec![left.clone(), right.clone(), tag],
            ),
        ];
        for (name, branch, inputs) in cases {
            let condition = ClauseCondition {
                term: ClauseTerm::Operation {
                    identity: "filament.op.decimal.lt".to_owned(),
                    arguments: vec![decimal_input(left.clone()), branch],
                    result_bound: None,
                },
                inputs,
                condition_node_id: None,
            };
            let (oracle, metered) = generate_exact_value_clause_oracle(&id, condition)
                .expect("mixed Decimal and DecimalResult branches lower through Exact");
            assert!(metered, "{name}");
            assert!(
                oracle.source.contains("rt::evaluate_decimal"),
                "{name}: {}",
                oracle.source
            );
            syn::parse_file(&oracle.source).expect("the joined Exact source parses");
        }
    }

    #[trace("FR-014-AC-54", "TC-024")]
    #[test]
    fn a_literal_narrow_is_elided_only_when_its_value_is_inside_the_target() {
        let narrow = |value: &str, bound| ClauseTerm::Operation {
            identity: "filament.op.numeric.narrow".to_owned(),
            arguments: vec![ClauseTerm::Integer(value.to_owned())],
            result_bound: bound,
        };
        let mut plan = Vec::new();
        let index = lower(&narrow("0", Some((0, 1000))), &BTreeMap::new(), &mut plan)
            .expect("admitted literal keeps its exact value");
        assert_eq!(index, 0);
        assert_eq!(plan.len(), 1);
        assert!(matches!(&plan[0].term, StepTerm::Integer(value) if value == "0"));
        let sibling = lower(&ClauseTerm::Boolean(true), &BTreeMap::new(), &mut plan)
            .expect("an independent sibling remains lowerable");
        assert_eq!(sibling, 1);
        assert_eq!(plan.len(), 2);

        for (value, low, high) in [
            ("-5", -10_i128, 10_i128),
            ("-9223372036854775808", i128::from(i64::MIN), 0),
            ("9223372036854775807", 0, i128::from(i64::MAX)),
            ("9223372036854775808", 0, i128::from(i64::MAX) + 10),
            ("-9223372036854775809", i128::from(i64::MIN) - 10, 0),
        ] {
            let mut edge = Vec::new();
            lower(
                &narrow(value, Some((low, high))),
                &BTreeMap::new(),
                &mut edge,
            )
            .unwrap_or_else(|_| panic!("{value} is inside [{low}, {high}]"));
            assert!(matches!(&edge[0].term, StepTerm::Integer(kept) if kept == value));
        }
        assert!(
            lower(
                &narrow("9223372036854775808", Some((0, i128::from(i64::MAX)))),
                &BTreeMap::new(),
                &mut Vec::new()
            )
            .is_err()
        );

        for refused in [
            narrow("-1", Some((0, 1000))),
            narrow("1001", Some((0, 1000))),
            narrow("0", None),
            narrow("outside-i128", Some((0, 1000))),
            ClauseTerm::Operation {
                identity: "filament.op.numeric.narrow".to_owned(),
                arguments: Vec::new(),
                result_bound: Some((0, 1000)),
            },
            ClauseTerm::Operation {
                identity: "filament.op.numeric.narrow".to_owned(),
                arguments: vec![ClauseTerm::Boolean(true)],
                result_bound: Some((0, 1000)),
            },
            ClauseTerm::Operation {
                identity: "filament.op.quantity.convert".to_owned(),
                arguments: vec![ClauseTerm::Integer("0".to_owned())],
                result_bound: Some((0, 1000)),
            },
        ] {
            let expected = match &refused {
                ClauseTerm::Operation { identity, .. }
                    if identity == "filament.op.numeric.narrow" =>
                {
                    V2ClauseRefusal::OperatorNotSupported {
                        operation_identity: identity.clone(),
                    }
                }
                _ => V2ClauseRefusal::UnsupportedCondition,
            };
            assert_eq!(lower(&refused, &BTreeMap::new(), &mut plan), Err(expected));
            assert_eq!(plan.len(), 2, "a refused term must not disturb a sibling");
            assert!(matches!(&plan[0].term, StepTerm::Integer(value) if value == "0"));
            assert!(matches!(&plan[1].term, StepTerm::Boolean(true)));
        }
    }

    #[trace("FR-015-AC-182", "TC-025")]
    #[test]
    fn a_nonliteral_narrow_keeps_the_operand_and_uses_exact_target_membership() {
        let input = ClauseInput {
            leaf: ClauseLeaf::Whole,
            name: "n".to_owned(),
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: false,
            lower: -1,
            upper: 10,
        };
        let names = BTreeMap::from([(input.clone(), "n".to_owned())]);
        let mut plan = Vec::new();
        let root = lower(
            &ClauseTerm::Operation {
                identity: "filament.op.numeric.narrow".to_owned(),
                arguments: vec![ClauseTerm::Input(input)],
                result_bound: Some((0, 9)),
            },
            &names,
            &mut plan,
        )
        .unwrap();
        assert!(matches!(
            plan[root].term,
            StepTerm::IntegerConversion {
                operand: 0,
                target: Some((0, 9))
            },
        ));
        assert_eq!(conversion_range((-1, 10), Some((0, 9))), (0, 9));
        let mut rust = String::new();
        render_step(
            &mut rust,
            &plan,
            root,
            &plan[root],
            &names,
            "n: &nx::NativeInteger, ",
            "n, ",
            IntegerRenderPolicy::Native,
        )
        .unwrap();
        assert_eq!(rust.matches("value_0(n, meter)?").count(), 1);
        assert!(rust.contains("rt::IntegerInterval::new"), "{rust}");
        assert!(
            rust.contains("target.contains(&rt::Integer::from(value.value()))"),
            "{rust}"
        );
        assert!(rust.contains("return Err(ClauseStop::IntegerOutOfDomain)"));
        assert!(rust.contains("Ok(value)"));
    }

    fn kind_input() -> ClauseInput {
        ClauseInput {
            leaf: ClauseLeaf::Whole,
            name: "kind".to_owned(),
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean: false,
            lower: 0,
            upper: 2,
        }
    }

    /// FR-015-AC-154: a `case` over an arity-0 union index renders one arm per member in declaration
    /// order, the last arm holding the exhaustive pattern, and calls only the selected arm.
    #[trace("FR-015-AC-154", "TC-025")]
    #[test]
    fn a_case_over_a_union_index_renders_a_match_with_one_arm_per_member() {
        let input = kind_input();
        let names = BTreeMap::from([(input.clone(), "parameter_kind".to_owned())]);
        let term = ClauseTerm::Case {
            scrutinee: input,
            arms: vec![
                ClauseTerm::Integer("1".to_owned()),
                ClauseTerm::Integer("2".to_owned()),
                ClauseTerm::Integer("0".to_owned()),
            ],
        };
        let mut plan = Vec::new();
        let root = lower(&term, &names, &mut plan).expect("the case lowers");
        assert_eq!(plan.len(), 4, "three arm values and the case");
        let mut source = String::new();
        render_step(
            &mut source,
            &plan,
            root,
            &plan[root],
            &names,
            "parameter_kind: &nx::NativeInteger, ",
            "parameter_kind, ",
            IntegerRenderPolicy::Native,
        )
        .expect("render the case step");
        syn::parse_file(&source).expect("valid Rust");
        assert!(
            source.contains("match parameter_kind.value() {"),
            "{source}"
        );
        assert!(source.contains("0 => value_0(") && source.contains("1 => value_1("));
        assert!(
            source.contains("_ => value_2("),
            "the last member is the exhaustive arm"
        );
        assert_eq!(source.matches(" => ").count(), 3, "one arm per member");
    }

    /// FR-015-AC-168 and FR-015-AC-172: the `if` calls only the selected branch; the `let` calls
    /// its initializer once, before its body, and the body receives the binder.
    #[trace("FR-015-AC-168", "FR-015-AC-172", "TC-025")]
    #[test]
    fn an_if_calls_one_branch_and_a_let_calls_its_value_once_before_its_body() {
        let term = ClauseTerm::Let {
            binder: 0,
            value: Box::new(ClauseTerm::Integer("7".to_owned())),
            body: Box::new(ClauseTerm::If {
                condition: Box::new(ClauseTerm::Boolean(true)),
                then: Box::new(ClauseTerm::Binder { binder: 0 }),
                other: Box::new(ClauseTerm::Integer("9".to_owned())),
            }),
        };
        let mut plan = Vec::new();
        let root = lower(&term, &BTreeMap::new(), &mut plan).expect("the let lowers");
        let render = |index: usize| {
            let mut source = String::new();
            render_step(
                &mut source,
                &plan,
                index,
                &plan[index],
                &BTreeMap::new(),
                "",
                "",
                IntegerRenderPolicy::Native,
            )
            .expect("render");
            syn::parse_file(&source).expect("valid Rust");
            source
        };
        let rendered_let = render(root);
        assert_eq!(rendered_let.matches("let bound_0 = value_").count(), 1);
        assert!(rendered_let.contains("&bound_0, meter)"), "{rendered_let}");
        let rendered_if = render(root - 1);
        assert_eq!(
            rendered_if.matches("value_").count(),
            4,
            "one condition and two branch calls"
        );
        assert!(rendered_if.contains("if value_") && rendered_if.contains("} else {"));
    }

    fn integer_leaf(spelling: &str) -> String {
        let step = Step {
            kind: ValueKind::Integer,
            term: StepTerm::Integer(spelling.to_owned()),
            scope: Vec::new(),
        };
        let mut source = String::new();
        render_step(
            &mut source,
            &[],
            0,
            &step,
            &BTreeMap::new(),
            "",
            "",
            IntegerRenderPolicy::General,
        )
        .expect("render a standalone integer step");
        syn::parse_file(&source).expect("valid Rust leaf");
        source
    }

    #[trace("TC-024", "FR-014-AC-53")]
    #[test]
    fn canonical_i64_leaves_use_the_public_primitive_constructor() {
        let mut failures = Vec::new();
        for (spelling, value) in [
            ("-9223372036854775808", "i64::MIN"),
            ("-9223372036854775807", "-9223372036854775807_i64"),
            ("-17", "-17_i64"),
            ("-1", "-1_i64"),
            ("0", "0_i64"),
            ("1", "1_i64"),
            ("42", "42_i64"),
            ("1000", "1000_i64"),
            ("9223372036854775807", "9223372036854775807_i64"),
        ] {
            let source = integer_leaf(spelling);
            if !source.contains(&format!("Ok(rt::Integer::from({value}))")) {
                failures.push(spelling);
            }
            assert!(!source.contains("meter.charge"));
        }
        assert!(
            failures.is_empty(),
            "primitive constructor missing: {failures:?}"
        );
    }

    #[trace("TC-024", "FR-014-AC-53")]
    #[test]
    fn every_ineligible_leaf_keeps_the_original_parse_and_typed_failure() {
        for spelling in [
            "-9223372036854775809",
            "9223372036854775808",
            "-170141183460469231731687303715884105728",
            "170141183460469231731687303715884105727",
            "-170141183460469231731687303715884105729",
            "170141183460469231731687303715884105728",
            "+1",
            "01",
            "-0",
            " 1",
            "1 ",
            "1a",
            "",
            "--1",
        ] {
            let source = integer_leaf(spelling);
            assert!(
                source.contains(&format!(
                    "\"{spelling}\".parse().map_err(|_| ClauseStop::InvalidConstant)"
                )),
                "original fallback changed for {spelling:?}: {source}"
            );
            assert!(!source.contains("Integer::from("));
            assert!(!source.contains("meter.charge"));
        }
    }
}
