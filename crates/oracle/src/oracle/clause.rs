//! V2 state-clause condition oracles over admitted checked packages.

mod native;

use std::collections::BTreeMap;

use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use filament_exact::IntegerDomain;
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use crate::core::ir::clause::{
    read_clause, ClauseCondition, ClauseDecimalDomain, ClauseGraphView, ClauseInput,
    ClauseInputSide, ClauseLeaf, ClauseTerm, DecimalClauseArithmetic,
};
use crate::core::source_map::SourceProbe;

use super::claim::{ClaimDisposition, ClaimMap};
use super::operator_catalog::IntegerOperator;
use super::scalar::render::{clause_scalar_operation, render_clause_operation_helpers};
use super::scalar::{
    BooleanOperator, EqualityOperandKind, ExactScalarOperation, OperationProvenance,
    OrderingOperandKind,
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
    /// Inclusive lower bound from the admitted model member or parameter type.
    pub lower: i128,
    /// Inclusive upper bound from the admitted model member or parameter type.
    pub upper: i128,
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

/// A clause generation failure, retaining owner stops outside per-item refusals.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum V2ClauseError {
    /// The checked clause is outside the generator's supported vocabulary.
    Refused(V2ClauseRefusal),
    /// The caller-owned execution bounds stopped checked callable resolution.
    Stopped(filament_exact::Stop),
}

pub(crate) struct BoundedClauseGraphView<'a> {
    view: ClauseGraphView<'a>,
    _storage: filament_exact::StorageLease,
}

impl<'a> BoundedClauseGraphView<'a> {
    pub(crate) fn view(&self) -> &ClauseGraphView<'a> {
        &self.view
    }
}

pub(crate) fn bounded_clause_graph_view<'a>(
    package: &'a CheckedPackageV2,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<BoundedClauseGraphView<'a>, filament_exact::Stop> {
    bounds.poll()?;
    let entry_bytes =
        std::mem::size_of::<(&CheckedNodeId, filament_contract_model::CheckedNodeKind)>() as u128
            + std::mem::size_of::<usize>() as u128 * 4;
    let bytes = (package.resolved_graph().nodes.len() as u128).saturating_mul(entry_bytes);
    let storage_lease = storage.reserve(u64::try_from(bytes).unwrap_or(u64::MAX))?;
    let view = ClauseGraphView::try_new(package, || bounds.poll())?;
    Ok(BoundedClauseGraphView {
        view,
        _storage: storage_lease,
    })
}

impl From<V2ClauseRefusal> for V2ClauseError {
    fn from(value: V2ClauseRefusal) -> Self {
        Self::Refused(value)
    }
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseDescriptor, V2ClauseError> {
    let nodes =
        bounded_clause_graph_view(package, bounds, storage).map_err(V2ClauseError::Stopped)?;
    derive_v2_clause_descriptor_with_view(node_id, nodes.view(), bounds, storage)
}

pub fn derive_v2_clause_descriptor_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseDescriptor, V2ClauseError> {
    Ok(plan_clause(node_id, nodes, bounds, storage)?.descriptor)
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Vec<(String, Option<u32>)>, V2ClauseError> {
    let nodes =
        bounded_clause_graph_view(package, bounds, storage).map_err(V2ClauseError::Stopped)?;
    clause_operation_widths(node_id, nodes.view(), bounds, storage)
}

/// The propagated width and divisor shape of each clause operation, in descriptor order.
/// Division-family operations carry `Some(true)` exactly when the lowered divisor range is a
/// singleton; non-division operations carry `None`.
pub fn derive_v2_clause_operation_features(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Vec<(String, Option<u32>, Option<bool>, Option<&'static str>)>, V2ClauseError> {
    let nodes =
        bounded_clause_graph_view(package, bounds, storage).map_err(V2ClauseError::Stopped)?;
    clause_operation_features(node_id, nodes.view(), bounds, storage)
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Vec<(String, Option<u32>)>, V2ClauseError> {
    Ok(clause_operation_features(node_id, nodes, bounds, storage)?
        .into_iter()
        .map(|(identity, width, _, _)| (identity, width))
        .collect())
}

pub fn clause_operation_features(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Vec<(String, Option<u32>, Option<bool>, Option<&'static str>)>, V2ClauseError> {
    let prepared = plan_clause(node_id, nodes, bounds, storage)?;
    let mut ranges: Vec<Option<Interval>> = Vec::with_capacity(prepared.plan.len());
    let mut widths = Vec::new();
    for step in &prepared.plan {
        let range = match &step.term {
            StepTerm::Boolean(_)
            | StepTerm::RecursionBound { .. }
            | StepTerm::DecimalLiteral { .. }
            | StepTerm::DecimalInput { .. }
            | StepTerm::DecimalArithmetic { .. }
            | StepTerm::DecimalEquality { .. } => None,
            StepTerm::Integer(value) => value.parse::<i128>().ok().map(|value| (value, value)),
            StepTerm::Input(input) if input.boolean => None,
            StepTerm::Input(input) => Some((input.lower, input.upper)),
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ClaimMap<V2ClauseClaim>, V2ClauseError> {
    let result = match generate_v2_clause_oracle(package, node_id, bounds, storage) {
        Ok(generated) => ClaimDisposition::Generated(Box::new(generated)),
        Err(V2ClauseError::Refused(refusal)) => ClaimDisposition::Refused { refusal },
        Err(V2ClauseError::Stopped(stop)) => return Err(V2ClauseError::Stopped(stop)),
    };
    Ok(ClaimMap {
        source: filament_contract_model::ContractSourceV1 {
            name: package.name().into(),
            lock: package.lock().clone(),
        },
        blocked: Vec::new(),
        items: vec![V2ClauseClaim {
            node_id: node_id.clone(),
            result,
        }],
    })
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<PreparedClause, V2ClauseError> {
    let clause = nodes.node(node_id).ok_or(V2ClauseRefusal::NotClause)?;
    if &*clause.node_tag != "state" || &*clause.semantic_form != "state_clause" {
        return Err(V2ClauseRefusal::NotClause.into());
    }
    let condition = read_clause(node_id, nodes, bounds, storage)
        .map_err(V2ClauseError::Stopped)?
        .ok_or(V2ClauseRefusal::UnsupportedCondition)?;
    plan_condition(node_id, condition).map_err(|refusal| match refusal {
        V2ClauseRefusal::OperatorNotSupported { .. } => {
            V2ClauseError::Refused(V2ClauseRefusal::UnsupportedCondition)
        }
        other => V2ClauseError::Refused(other),
    })
}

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
                ClauseLeaf::DecimalLow => "_coefficient_low".to_owned(),
                ClauseLeaf::DecimalHigh => "_coefficient_high".to_owned(),
                ClauseLeaf::Presence => "_present".to_owned(),
                ClauseLeaf::Payload(path) if path.is_empty() => "_value".to_owned(),
                ClauseLeaf::Payload(path) => format!("_value_{path}"),
                ClauseLeaf::TuplePosition { position, .. } => format!("_position_{position}"),
                ClauseLeaf::UnionPayload {
                    member, component, ..
                } => {
                    format!("_member_{member}_component_{component}")
                }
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
            StepTerm::DecimalArithmetic { operation, .. } => Some(
                match operation {
                    DecimalClauseArithmetic::Multiply => "filament.op.decimal.mul",
                    DecimalClauseArithmetic::Round => "filament.op.numeric.convert",
                }
                .to_owned(),
            ),
            StepTerm::DecimalEquality { .. } => Some("filament.op.decimal.eq".to_owned()),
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

/// Generate a checked V2 clause's Boolean condition oracle.
pub fn generate_v2_clause_oracle(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseOracle, V2ClauseError> {
    let nodes =
        bounded_clause_graph_view(package, bounds, storage).map_err(V2ClauseError::Stopped)?;
    generate_v2_clause_oracle_with_view(node_id, nodes.view(), bounds, storage)
}

/// Select kernel-admitted native integers for every supported intermediate.
///
/// The authentic checked clause and its original parameter domains are retained;
/// an ineligible operation returns a source-associated capability refusal.
pub fn generate_v2_clause_native_oracle(
    package: &CheckedPackageV2,
    node_id: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseOracle, V2ClauseError> {
    let nodes =
        bounded_clause_graph_view(package, bounds, storage).map_err(V2ClauseError::Stopped)?;
    generate_v2_clause_native_oracle_with_view(node_id, nodes.view(), bounds, storage)
}

pub fn generate_v2_clause_native_oracle_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseOracle, V2ClauseError> {
    generate_clause_oracle_with_view(node_id, nodes, IntegerRenderPolicy::Native, bounds, storage)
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseOracle, V2ClauseError> {
    generate_clause_oracle_with_view(
        node_id,
        nodes,
        IntegerRenderPolicy::General,
        bounds,
        storage,
    )
}

fn generate_clause_oracle_with_view(
    node_id: &CheckedNodeId,
    nodes: &ClauseGraphView<'_>,
    policy: IntegerRenderPolicy,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<V2ClauseOracle, V2ClauseError> {
    let prepared = plan_clause(node_id, nodes, bounds, storage)?;
    render_condition(node_id, prepared, policy, false).map_err(V2ClauseError::Refused)
}

/// Lower and render a value clause using the same checked plan and native kernel as state clauses.
/// Returns an oracle that polls the caller's bounds and preserves typed stops.
#[implements("FR-019-AC-55")]
pub fn generate_native_value_clause_oracle(
    node_id: &CheckedNodeId,
    condition: ClauseCondition,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    render_condition(
        node_id,
        plan_condition(node_id, condition)?,
        IntegerRenderPolicy::Native,
        true,
    )
}

fn render_condition(
    node_id: &CheckedNodeId,
    prepared: PreparedClause,
    policy: IntegerRenderPolicy,
    value_clause: bool,
) -> Result<V2ClauseOracle, V2ClauseRefusal> {
    let PreparedClause {
        descriptor,
        names,
        plan,
        root,
    } = prepared;
    let operations = plan
        .iter()
        .enumerate()
        .filter_map(|(index, step)| match &step.term {
            StepTerm::Operation {
                identity,
                operation,
                ..
            } => Some((format!("scalar_{index}"), identity.clone(), operation)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let (mut source, native_integer_selection) = if policy.is_native() {
        let (source, selected) = native::helpers(&plan, node_id, value_clause)?;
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
    // Only an operation step calls `propagate_stop`, and an unused helper fails the generated
    // crate under `-D warnings`.
    if !operations.is_empty()
        || plan.iter().any(|step| {
            matches!(
                step.term,
                StepTerm::DecimalArithmetic { .. } | StepTerm::DecimalEquality { .. }
            )
        })
    {
        source.push_str(if policy.is_native() {
            THIN_STOP_OUTCOME_HELPER
        } else {
            STOP_OUTCOME_HELPER
        });
    }
    if policy.is_native() {
        source.push_str(THIN_STOP_CLASSIFIER);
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
        source.push_str(&format!("\n/// The admitted V2 clause condition; a stop retains its typed cause.\npub fn oracle_clause({parameters}bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<bool, ClauseStop> {{\n    value_{root}({arguments}bounds, storage)\n}}\n"));
    } else {
        source.push_str(&format!("\n/// The admitted V2 clause condition.\npub fn oracle_clause({parameters}bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<rt::Outcome<bool>, ClauseStop> {{\n    match value_{root}({arguments}bounds, storage) {{\n        Ok(value) => Ok(rt::Outcome::Completed(value)),\n        Err(ClauseStop::Runtime(stop)) => Ok(rt::Outcome::Stopped(stop)),\n        Err(other) => Err(other),\n    }}\n}}\n"));
    }
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(V2ClauseRefusal::Render);
    }
    let source_map = coverage_regions(&source, node_id, &plan)?;
    Ok(V2ClauseOracle {
        native_integer_selection,
        provenance: OperationProvenance::IrConfirmed,
        source,
        descriptor,
        source_map,
    })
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
}

enum StepTerm {
    IntegerConversion {
        operand: usize,
        target: Option<Interval>,
    },
    Boolean(bool),
    Integer(String),
    Input(ClauseInput),
    DecimalLiteral {
        coefficient: String,
        scale: u32,
    },
    DecimalInput {
        words: Box<[ClauseInput; 2]>,
        scale: u32,
    },
    DecimalArithmetic {
        operation: DecimalClauseArithmetic,
        arguments: Vec<usize>,
        target: ClauseDecimalDomain,
    },
    DecimalEquality {
        left: usize,
        right: usize,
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
    /// The checked structural recursion exceeded its statically-derived expansion depth.
    RecursionBound {
        function_package_id: String,
        function_node_id: CheckedNodeId,
        function_name: String,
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

const MAX_CLAUSE_PLAN_STEPS: usize = 4096;

fn lower(
    term: &ClauseTerm,
    names: &BTreeMap<ClauseInput, String>,
    plan: &mut Vec<Step>,
) -> Result<usize, V2ClauseRefusal> {
    let expanded = expand_bounded_functions(term)?;
    lower_in(&expanded, names, plan, &[])
}

#[derive(Clone)]
struct FunctionDefinition {
    parameters: Vec<(String, bool, i128, i128)>,
    body: Box<ClauseTerm>,
    recursion: crate::core::ir::clause::FunctionRecursion,
    result_boolean: bool,
    return_bound: Option<(i128, i128)>,
    function_package_id: String,
    function_node_id: CheckedNodeId,
    function_name: String,
}

#[implements("FR-015-AC-190")]
fn expand_bounded_functions(term: &ClauseTerm) -> Result<ClauseTerm, V2ClauseRefusal> {
    fn visit(
        term: &ClauseTerm,
        definitions: &mut BTreeMap<(String, CheckedNodeId), FunctionDefinition>,
        depth: u32,
        expanded_nodes: &mut usize,
    ) -> Result<ClauseTerm, V2ClauseRefusal> {
        *expanded_nodes = (*expanded_nodes).saturating_add(1);
        if *expanded_nodes > MAX_CLAUSE_PLAN_STEPS {
            return Err(V2ClauseRefusal::UnsupportedCondition);
        }
        Ok(match term {
            ClauseTerm::FunctionCall {
                function_node_id,
                function_package_id,
                function_name,
                parameters,
                result_boolean,
                return_bound,
                body,
                recursion: Some(recursion),
                arguments,
                ..
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| visit(argument, definitions, depth, expanded_nodes))
                    .collect::<Result<Vec<_>, _>>()?;
                let key = (function_package_id.clone(), function_node_id.clone());
                if let Some(body) = body {
                    definitions.insert(
                        key,
                        FunctionDefinition {
                            parameters: parameters.clone(),
                            body: body.clone(),
                            recursion: *recursion,
                            result_boolean: *result_boolean,
                            return_bound: *return_bound,
                            function_package_id: function_package_id.clone(),
                            function_node_id: function_node_id.clone(),
                            function_name: function_name.clone(),
                        },
                    );
                    ClauseTerm::FunctionCall {
                        call_node_id: None,
                        function_node_id: function_node_id.clone(),
                        function_package_id: function_package_id.clone(),
                        function_name: String::new(),
                        helper_name: String::new(),
                        parameters: parameters.clone(),
                        result_boolean: *result_boolean,
                        return_bound: *return_bound,
                        body: Some(Box::new(visit(body, definitions, 0, expanded_nodes)?)),
                        recursion: Some(*recursion),
                        arguments,
                    }
                } else {
                    let definition = definitions
                        .get(&key)
                        .cloned()
                        .ok_or(V2ClauseRefusal::UnsupportedCondition)?;
                    if depth >= definition.recursion.maximum {
                        ClauseTerm::RecursionBound {
                            function_package_id: definition.function_package_id,
                            function_node_id: definition.function_node_id,
                            function_name: definition.function_name,
                            result_boolean: definition.result_boolean,
                            return_bound: definition.return_bound,
                        }
                    } else {
                        if definition.parameters.len() != arguments.len() {
                            return Err(V2ClauseRefusal::UnsupportedCondition);
                        }
                        let substitutions = definition
                            .parameters
                            .iter()
                            .zip(&arguments)
                            .map(|((name, _, _, _), argument)| (name.as_str(), argument))
                            .collect::<BTreeMap<_, _>>();
                        let body = substitute_function_parameters(&definition.body, &substitutions);
                        visit(&body, definitions, depth + 1, expanded_nodes)?
                    }
                }
            }
            ClauseTerm::FunctionCall {
                call_node_id,
                function_node_id,
                function_package_id,
                function_name,
                helper_name,
                parameters,
                result_boolean,
                return_bound,
                body,
                recursion,
                arguments,
            } => ClauseTerm::FunctionCall {
                call_node_id: call_node_id.clone(),
                function_node_id: function_node_id.clone(),
                function_package_id: function_package_id.clone(),
                function_name: function_name.clone(),
                helper_name: helper_name.clone(),
                parameters: parameters.clone(),
                result_boolean: *result_boolean,
                return_bound: *return_bound,
                body: body
                    .as_ref()
                    .map(|body| visit(body, definitions, depth, expanded_nodes).map(Box::new))
                    .transpose()?,
                recursion: *recursion,
                arguments: arguments
                    .iter()
                    .map(|argument| visit(argument, definitions, depth, expanded_nodes))
                    .collect::<Result<Vec<_>, _>>()?,
            },
            ClauseTerm::Operation {
                identity,
                arguments,
                result_bound,
            } => ClauseTerm::Operation {
                identity: identity.clone(),
                arguments: arguments
                    .iter()
                    .map(|child| visit(child, definitions, depth, expanded_nodes))
                    .collect::<Result<_, _>>()?,
                result_bound: *result_bound,
            },
            ClauseTerm::DecimalArithmetic {
                operation,
                arguments,
                target,
            } => ClauseTerm::DecimalArithmetic {
                operation: *operation,
                arguments: arguments
                    .iter()
                    .map(|child| visit(child, definitions, depth, expanded_nodes))
                    .collect::<Result<_, _>>()?,
                target: target.clone(),
            },
            ClauseTerm::DecimalEquality { left, right } => ClauseTerm::DecimalEquality {
                left: Box::new(visit(left, definitions, depth, expanded_nodes)?),
                right: Box::new(visit(right, definitions, depth, expanded_nodes)?),
            },
            ClauseTerm::IntegerDivision {
                profile,
                dividend,
                divisor,
                result_bound,
            } => ClauseTerm::IntegerDivision {
                profile: *profile,
                dividend: Box::new(visit(dividend, definitions, depth, expanded_nodes)?),
                divisor: Box::new(visit(divisor, definitions, depth, expanded_nodes)?),
                result_bound: *result_bound,
            },
            ClauseTerm::Let {
                binder,
                value,
                body,
            } => ClauseTerm::Let {
                binder: *binder,
                value: Box::new(visit(value, definitions, depth, expanded_nodes)?),
                body: Box::new(visit(body, definitions, depth, expanded_nodes)?),
            },
            ClauseTerm::If {
                condition,
                then,
                other,
            } => ClauseTerm::If {
                condition: Box::new(visit(condition, definitions, depth, expanded_nodes)?),
                then: Box::new(visit(then, definitions, depth, expanded_nodes)?),
                other: Box::new(visit(other, definitions, depth, expanded_nodes)?),
            },
            ClauseTerm::Case {
                scrutinee,
                payloads,
                arms,
            } => ClauseTerm::Case {
                scrutinee: scrutinee.clone(),
                payloads: payloads.clone(),
                arms: arms
                    .iter()
                    .map(|arm| {
                        Ok(crate::core::ir::clause::ClauseCaseArm {
                            binders: arm.binders.clone(),
                            body: visit(&arm.body, definitions, depth, expanded_nodes)?,
                        })
                    })
                    .collect::<Result<_, _>>()?,
            },
            ClauseTerm::Boolean(_)
            | ClauseTerm::Integer(_)
            | ClauseTerm::DecimalLiteral { .. }
            | ClauseTerm::DecimalInput { .. }
            | ClauseTerm::Input(_)
            | ClauseTerm::Binder { .. }
            | ClauseTerm::OptionValue { .. } => term.clone(),
            ClauseTerm::RecursionBound { .. } => term.clone(),
        })
    }
    let mut expanded_nodes = 0;
    visit(term, &mut BTreeMap::new(), 0, &mut expanded_nodes)
}

#[implements("FR-015-AC-182")]
fn lower_in(
    term: &ClauseTerm,
    names: &BTreeMap<ClauseInput, String>,
    plan: &mut Vec<Step>,
    scope: &[ScopedBinder],
) -> Result<usize, V2ClauseRefusal> {
    if plan.len() >= MAX_CLAUSE_PLAN_STEPS {
        return Err(V2ClauseRefusal::UnsupportedCondition);
    }
    let kind_of = |plan: &[Step], index: usize| {
        plan.get(index)
            .map(|step| step.kind)
            .ok_or(V2ClauseRefusal::Render)
    };
    let step = match term {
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
        ClauseTerm::DecimalLiteral { coefficient, scale } => Step {
            kind: ValueKind::Decimal,
            term: StepTerm::DecimalLiteral {
                coefficient: coefficient.clone(),
                scale: *scale,
            },
            scope: scope.to_vec(),
        },
        ClauseTerm::DecimalInput { words, scale } => {
            if words.iter().any(|word| !names.contains_key(word)) {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            Step {
                kind: ValueKind::Decimal,
                term: StepTerm::DecimalInput {
                    words: words.clone(),
                    scale: *scale,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::DecimalArithmetic {
            operation,
            arguments,
            target,
        } => {
            let arguments = arguments
                .iter()
                .map(|child| lower_in(child, names, plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            for child in &arguments {
                if kind_of(plan, *child)? != ValueKind::Decimal {
                    return Err(V2ClauseRefusal::UnsupportedCondition);
                }
            }
            Step {
                kind: ValueKind::Decimal,
                term: StepTerm::DecimalArithmetic {
                    operation: *operation,
                    arguments,
                    target: target.clone(),
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::DecimalEquality { left, right } => {
            let left = lower_in(left, names, plan, scope)?;
            let right = lower_in(right, names, plan, scope)?;
            if kind_of(plan, left)? != ValueKind::Decimal
                || kind_of(plan, right)? != ValueKind::Decimal
            {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            Step {
                kind: ValueKind::Boolean,
                term: StepTerm::DecimalEquality { left, right },
                scope: scope.to_vec(),
            }
        }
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
            let kind = kind_of(plan, then)?;
            if kind_of(plan, condition)? != ValueKind::Boolean || kind_of(plan, other)? != kind {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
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
        ClauseTerm::Case {
            scrutinee,
            payloads,
            arms,
        } => {
            if !names.contains_key(scrutinee) || arms.is_empty() {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            let mut lowered_arms = Vec::with_capacity(arms.len());
            for (member, arm) in arms.iter().enumerate() {
                let mut inner = scope.to_vec();
                for (binder, input) in arm.binders.iter().zip(&payloads[member]) {
                    let source = lower_in(&ClauseTerm::Input(input.clone()), names, plan, scope)?;
                    inner.push(ScopedBinder {
                        binder: *binder,
                        kind: kind_of(plan, source)?,
                        source,
                    });
                }
                lowered_arms.push(lower_in(&arm.body, names, plan, &inner)?);
            }
            let arms = lowered_arms;
            let kind = kind_of(plan, arms[0])?;
            for arm in &arms {
                if kind_of(plan, *arm)? != kind {
                    return Err(V2ClauseRefusal::UnsupportedCondition);
                }
            }
            Step {
                kind,
                term: StepTerm::Case {
                    scrutinee: scrutinee.clone(),
                    arms,
                },
                scope: scope.to_vec(),
            }
        }
        ClauseTerm::RecursionBound {
            function_package_id,
            function_node_id,
            function_name,
            result_boolean,
            return_bound: _,
        } => Step {
            kind: if *result_boolean {
                ValueKind::Boolean
            } else {
                ValueKind::Integer
            },
            term: StepTerm::RecursionBound {
                function_package_id: function_package_id.clone(),
                function_node_id: function_node_id.clone(),
                function_name: function_name.clone(),
            },
            scope: scope.to_vec(),
        },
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
            let body = body
                .as_deref()
                .ok_or(V2ClauseRefusal::UnsupportedCondition)?;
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
                    crate::core::ir::checked_term::with_reader_bounds(|bounds, storage| {
                        filament_exact::IntegerInterval::construct(
                            (*lower).into(),
                            (*upper).into(),
                            bounds,
                            storage,
                        )
                    })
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
            if actual != expected {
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
        ClauseTerm::DecimalArithmetic {
            operation,
            arguments,
            target,
        } => ClauseTerm::DecimalArithmetic {
            operation: *operation,
            arguments: arguments
                .iter()
                .map(|argument| substitute_function_parameters(argument, substitutions))
                .collect(),
            target: target.clone(),
        },
        ClauseTerm::DecimalEquality { left, right } => ClauseTerm::DecimalEquality {
            left: Box::new(substitute_function_parameters(left, substitutions)),
            right: Box::new(substitute_function_parameters(right, substitutions)),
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
            function_package_id,
            function_name,
            helper_name,
            parameters,
            result_boolean,
            return_bound,
            body,
            recursion,
            arguments,
        } => ClauseTerm::FunctionCall {
            call_node_id: call_node_id.clone(),
            function_node_id: function_node_id.clone(),
            function_package_id: function_package_id.clone(),
            function_name: function_name.clone(),
            helper_name: helper_name.clone(),
            parameters: parameters.clone(),
            result_boolean: *result_boolean,
            return_bound: *return_bound,
            // Preserve the nested declaration's own parameter scope. Its actuals inherit this
            // call's scope and are substituted now; its body is substituted at the nested call.
            body: body.as_ref().map(|body| body.clone()),
            recursion: *recursion,
            arguments: arguments
                .iter()
                .map(|argument| substitute_function_parameters(argument, substitutions))
                .collect(),
        },
        ClauseTerm::Boolean(_)
        | ClauseTerm::Integer(_)
        | ClauseTerm::DecimalLiteral { .. }
        | ClauseTerm::DecimalInput { .. }
        | ClauseTerm::Input(_) => term.clone(),
        ClauseTerm::Binder { .. }
        | ClauseTerm::OptionValue { .. }
        | ClauseTerm::Case { .. }
        | ClauseTerm::RecursionBound { .. } => term.clone(),
    }
}

const STOP_TYPE: &str = r#"
/// A generated condition stopped.
#[derive(Debug)]
pub enum ClauseStop {
    /// A typed runtime evaluation stop.
    Runtime(rt::Stop),
    /// A scalar oracle construction stop.
    Oracle(OracleStop),
    /// An admitted integer literal could not be represented.
    InvalidConstant,
    /// Structural recursion reached its checked maximum depth, retaining the checked owner.
    RecursionBound {
        function_package_id: &'static str,
        function_node_id: &'static str,
        function_name: &'static str,
    },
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
    /// A typed runtime evaluation did not complete within its bounds or storage.
    Incomplete,
    /// A scalar oracle construction stopped.
    Oracle,
    /// An admitted integer literal could not be represented.
    InvalidConstant,
    /// Structural recursion reached its checked maximum depth, retaining the checked owner.
    RecursionBound {
        function_package_id: &'static str,
        function_node_id: &'static str,
        function_name: &'static str,
    },
}
"#;

const THIN_STOP_OUTCOME_HELPER: &str = r#"
fn propagate_stop<T>(outcome: rt::Outcome<T>) -> Result<T, ClauseStop> {
    match outcome {
        rt::Outcome::Completed(value) => Ok(value),
        rt::Outcome::Stopped(stop) => Err(classify_stop(stop)),
    }
}
"#;

const THIN_STOP_CLASSIFIER: &str = r#"
fn classify_stop(stop: rt::Stop) -> ClauseStop {
    let kind = match &stop {
        rt::Stop::Semantic(rt::SemanticStop::Undefined(_)) => ClauseStop::Undefined,
        rt::Stop::Semantic(rt::SemanticStop::Refused(rt::Refusal::IntegerOutOfDomain { .. })) => {
            ClauseStop::IntegerOutOfDomain
        }
        rt::Stop::Semantic(rt::SemanticStop::Refused(_)) => ClauseStop::Refused,
        rt::Stop::Semantic(rt::SemanticStop::IntegerSpelling) => ClauseStop::InvalidConstant,
        rt::Stop::Semantic(_) => ClauseStop::Refused,
        rt::Stop::ValueLimit { .. } | rt::Stop::Cancelled { .. } | rt::Stop::Physical(_) => {
            ClauseStop::Incomplete
        }
    };
    core::mem::forget(stop);
    kind
}
"#;

const STOP_OUTCOME_HELPER: &str = r#"
fn propagate_stop<T>(outcome: rt::Outcome<T>) -> Result<T, ClauseStop> {
    match outcome {
        rt::Outcome::Completed(value) => Ok(value),
        rt::Outcome::Stopped(stop) => Err(ClauseStop::Runtime(stop)),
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
            if Some(bound.binder) == local && bound.kind != ValueKind::Boolean {
                format!("&bound_{}, ", bound.binder)
            } else {
                format!("bound_{}, ", bound.binder)
            }
        })
        .collect::<String>();
    Ok(format!(
        "value_{child}({arguments}{binders}bounds, storage)"
    ))
}

#[implements("FR-015-AC-182", "FR-014-AC-9", "FR-014-AC-57")]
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
    let stop_mapper = if policy.is_native() {
        "classify_stop"
    } else {
        "ClauseStop::Runtime"
    };
    let result = match step.kind {
        ValueKind::Boolean => "bool",
        ValueKind::Integer if policy.is_native() => "nx::NativeInteger",
        ValueKind::Integer => "rt::Integer",
        ValueKind::Decimal => "rt::Decimal",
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
            ValueKind::Integer => format!("bound_{}: &{integer_type}, ", bound.binder),
            ValueKind::Decimal => format!("bound_{}: &rt::Decimal, ", bound.binder),
        })
        .collect::<String>();
    source.push_str(&format!("\nfn value_{index}({parameters}{binder_parameters}bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<{result}, ClauseStop> {{\n"));
    source.push_str("    let _ = (bounds, storage, ");
    for name in names.values() {
        source.push_str(name);
        source.push_str(", ");
    }
    for bound in &step.scope {
        source.push_str(&format!("bound_{}, ", bound.binder));
    }
    source.push_str(&format!(");\n    bounds.poll().map_err({stop_mapper})?;\n"));
    match &step.term {
        StepTerm::DecimalLiteral { coefficient, scale } => source.push_str(&format!(
            "    let coefficient = rt::Integer::parse_canonical({coefficient:?}, bounds, storage).map_err({stop_mapper})?;\n    rt::Decimal::from_coefficient(coefficient, {scale}, bounds, storage).map_err({stop_mapper})\n",
        )),
        StepTerm::DecimalInput { words, scale } => {
            use crate::core::physical_layout::Signed128;
            if !policy.is_native() {
                return Err(V2ClauseRefusal::UnsupportedCondition);
            }
            let [low, high] = words.as_ref();
            let read = |word| names.get(word).ok_or(V2ClauseRefusal::Render)
                .map(|name| format!("{name}.value()"));
            let coefficient = Signed128::rust_join(&read(low)?, &read(high)?);
            source.push_str(&format!(
                "    rt::Decimal::from_coefficient(rt::Integer::from({coefficient}), {scale}, bounds, storage).map_err({stop_mapper})\n"
            ));
        }
        StepTerm::DecimalArithmetic { operation, arguments: children, target } => {
            let operation = match (operation, children.as_slice()) {
                (DecimalClauseArithmetic::Multiply, [left, right]) => {
                    let left = child_call(plan, *left, arguments, None)?;
                    let right = child_call(plan, *right, arguments, None)?;
                    source.push_str(&format!("    let left = {left}?;\n    let right = {right}?;\n"));
                    "Multiply(&left, &right)"
                }
                (DecimalClauseArithmetic::Round, [operand]) => {
                    let operand = child_call(plan, *operand, arguments, None)?;
                    source.push_str(&format!("    let operand = {operand}?;\n"));
                    "Round(&operand)"
                }
                _ => return Err(V2ClauseRefusal::Render),
            };
            let ClauseDecimalDomain { coefficient_min, coefficient_max, scale_min, scale_max, rounding } = target;
            source.push_str(&format!(
                "    let lower = rt::Integer::parse_canonical({coefficient_min:?}, bounds, storage).map_err({stop_mapper})?;\n    let upper = rt::Integer::parse_canonical({coefficient_max:?}, bounds, storage).map_err({stop_mapper})?;\n    let target = rt::DecimalType::from_bounds(lower, upper, {scale_min}, {scale_max}, rt::RoundingMode::{rounding:?}, bounds, storage).map_err({stop_mapper})?.map_err(|_| ClauseStop::InvalidConstant)?;\n    let outcome = propagate_stop(rt::evaluate_decimal(rt::DecimalOperation::{operation}, &target, bounds, storage))?;\n    outcome.value().checked_copy(bounds, storage).map_err({stop_mapper})\n"
            ));
        }
        StepTerm::DecimalEquality { left, right } => {
            let left = child_call(plan, *left, arguments, None)?;
            let right = child_call(plan, *right, arguments, None)?;
            source.push_str(&format!(
                "    let left = rt::Value::Decimal({left}?);\n    let right = rt::Value::Decimal({right}?);\n    propagate_stop(rt::planned_equality(&left, &right, bounds, storage))\n"
            ));
        }
        StepTerm::Boolean(value) => source.push_str(&format!("    Ok({value})\n")),
        StepTerm::RecursionBound {
            function_package_id,
            function_node_id,
            function_name,
        } => source.push_str(&format!(
            "    Err(ClauseStop::RecursionBound {{ function_package_id: {function_package_id:?}, function_node_id: {function_node_id:?}, function_name: {function_name:?} }})\n"
        )),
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
                // A spelling the kernel refuses is a defective constant; a resource stop from
                // the bounded parse is a runtime stop.
                source.push_str(&format!(
                    "    rt::Integer::parse_canonical(\"{value}\", bounds, storage).map_err(|stop| match stop {{\n        rt::Stop::Semantic(rt::SemanticStop::IntegerSpelling) => ClauseStop::InvalidConstant,\n        stop => ClauseStop::Runtime(stop),\n    }})\n"
                ));
            }
        }
        StepTerm::Input(input) => {
            let name = names.get(input).ok_or(V2ClauseRefusal::Render)?;
            if step.kind == ValueKind::Integer && !policy.is_native() {
                source.push_str(&format!(
                    "    {name}.checked_copy(bounds, storage).map_err({stop_mapper})\n"
                ));
            } else {
                source.push_str(&format!("    Ok({name}.clone())\n"));
            }
        }
        StepTerm::IntegerConversion { operand, target } => {
            let call = child_call(plan, *operand, arguments, None)?;
            source.push_str(&format!("    let value = {call}?;\n"));
            if let Some((lower, upper)) = target {
                let lower = crate::core::rust_literal::i128_literal(*lower);
                let upper = crate::core::rust_literal::i128_literal(*upper);
                let numeric = if policy.is_native() {
                    "rt::Integer::from(value.value())".to_owned()
                } else {
                    format!("value.checked_copy(bounds, storage).map_err({stop_mapper})?")
                };
                // The native stop is a payload-free kind (FR-015-AC-145), so only the general
                // oracle retains the refused interval.
                let refuse = if policy.is_native() {
                    "        return Err(ClauseStop::IntegerOutOfDomain);\n".to_owned()
                } else {
                    format!(
                        "        let rt::ValueType::Int(target) = ty else {{ unreachable!() }};\n        let target = rt::StorageBox::admitted(target, bounds, storage).map_err({stop_mapper})?;\n        return Err({stop_mapper}(rt::Stop::Semantic(rt::SemanticStop::Refused(rt::Refusal::IntegerOutOfDomain {{ target }}))));\n"
                    )
                };
                source.push_str(&format!(
                    "    let target = rt::IntegerInterval::construct(rt::Integer::from({lower}), rt::Integer::from({upper}), bounds, storage).map_err({stop_mapper})?;\n    let numeric = {numeric};\n    let ty = rt::ValueType::Int(target);\n    if !ty.admits(&rt::Value::Integer(numeric), bounds, storage).map_err({stop_mapper})? {{\n{refuse}    }}\n"
                ));
            }
            source.push_str("    Ok(value)\n");
        }
        StepTerm::OptionValue { presence, payload } => {
            let presence = names.get(presence).ok_or(V2ClauseRefusal::Render)?;
            let payload = names.get(payload).ok_or(V2ClauseRefusal::Render)?;
            let stop = if policy.is_native() {
                "ClauseStop::Undefined"
            } else {
                "ClauseStop::Runtime(rt::Stop::Semantic(rt::SemanticStop::Undefined(rt::Undefined::NoneValue)))"
            };
            let value = if step.kind == ValueKind::Integer && !policy.is_native() {
                format!("{payload}.checked_copy(bounds, storage).map_err({stop_mapper})")
            } else {
                format!("Ok({payload}.clone())")
            };
            source.push_str(&format!(
                "    if !{presence} {{\n        return Err({stop});\n    }}\n    {value}\n"
            ));
        }
        StepTerm::Binder { binder, .. } => {
            if step.kind == ValueKind::Decimal
                || (step.kind == ValueKind::Integer && !policy.is_native())
            {
                source.push_str(&format!(
                    "    bound_{binder}.checked_copy(bounds, storage).map_err({stop_mapper})\n"
                ));
            } else {
                source.push_str(&format!("    Ok(bound_{binder}.clone())\n"));
            }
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
            source.push_str(&format!(
                "    if {}? {{\n        {}\n    }} else {{\n        {}\n    }}\n",
                child_call(plan, *condition, arguments, None)?,
                child_call(plan, *then, arguments, None)?,
                child_call(plan, *other, arguments, None)?
            ));
        }
        StepTerm::Case { scrutinee, arms } => {
            let selector = names.get(scrutinee).ok_or(V2ClauseRefusal::Render)?;
            let (last, leading) = arms.split_last().ok_or(V2ClauseRefusal::Render)?;
            if policy.is_native() {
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
                        "let operand = {};\n    let outcome = scalar_{index}(operand, bounds, storage).map_err({oracle_stop})?;",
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
                        "let left = {};\n    let right = if {decided} {{ false }} else {{ {} }};\n    let outcome = scalar_{index}(left, |_, _| rt::Outcome::Completed(right), bounds, storage).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                ExactScalarOperation::IntegerArithmetic {
                    operator: crate::oracle::operator_catalog::IntegerOperator::Negate,
                    ..
                } => {
                    format!(
                        "let operand = {};\n    let outcome = scalar_{index}(&operand, bounds, storage).map_err({oracle_stop})?;",
                        arg(0)?
                    )
                }
                ExactScalarOperation::IntegerArithmetic { .. }
                | ExactScalarOperation::IntegerModulo { .. }
                | ExactScalarOperation::IntegerDivision { .. }
                | ExactScalarOperation::Ordering { .. }
                | ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Integer,
                    ..
                } => {
                    format!(
                        "let left = {};\n    let right = {};\n    let outcome = scalar_{index}(&left, &right, bounds, storage).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                ExactScalarOperation::Equality {
                    operands: EqualityOperandKind::Boolean,
                    ..
                } => {
                    format!(
                        "let left = {};\n    let right = {};\n    let outcome = scalar_{index}(left, right, bounds, storage).map_err({oracle_stop})?;",
                        arg(0)?,
                        arg(1)?
                    )
                }
                _ => return Err(V2ClauseRefusal::Render),
            };
            source.push_str("    ");
            source.push_str(&call);
            source.push_str("\n    propagate_stop(outcome)\n");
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
        assert!(lower(
            &narrow("9223372036854775808", Some((0, i128::from(i64::MAX)))),
            &BTreeMap::new(),
            &mut Vec::new()
        )
        .is_err());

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
        assert_eq!(rust.matches("value_0(n, bounds, storage)?").count(), 1);
        assert!(rust.contains("rt::IntegerInterval::construct"), "{rust}");
        assert!(
            rust.contains("let numeric = rt::Integer::from(value.value());")
                && rust.contains("ty.admits(&rt::Value::Integer(numeric), bounds, storage)"),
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
            payloads: vec![Vec::new(), Vec::new(), Vec::new()],
            arms: vec![
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: ClauseTerm::Integer("1".to_owned()),
                },
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: ClauseTerm::Integer("2".to_owned()),
                },
                crate::core::ir::clause::ClauseCaseArm {
                    binders: Vec::new(),
                    body: ClauseTerm::Integer("0".to_owned()),
                },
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
        assert!(
            rendered_let.contains("&bound_0, bounds, storage)"),
            "{rendered_let}"
        );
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
            for part in [
                format!("rt::Integer::parse_canonical(\"{spelling}\", bounds, storage)"),
                "rt::Stop::Semantic(rt::SemanticStop::IntegerSpelling) => ClauseStop::InvalidConstant,"
                    .to_owned(),
                "stop => ClauseStop::Runtime(stop),".to_owned(),
            ] {
                assert!(
                    source.contains(&part),
                    "kernel parse fallback changed for {spelling:?}: {source}"
                );
            }
            assert!(!source.contains("Integer::from("));
            assert!(!source.contains("meter.charge"));
        }
    }
}
