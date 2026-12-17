//! Operation-contract and frame-effect Kani obligations for one admitted `state_clause`
//! postcondition (IR-412, FR-015).
//!
//! A `postcondition` `state`/`state_clause` node of an admitted `filament.checked-package/v2`
//! package names an operation through its `operation_anchor`, and that anchor names the
//! operation's `frame`. One request yields two separate obligations over the same operation:
//!
//! - **Operation contract.** The clause's condition is read back from the graph -- never taken
//!   from a caller descriptor -- as one integer comparison between the post-state value of a
//!   field and its `pre(...)` value, both read through the clause's first parameter, `self`. The
//!   harness builds a symbolic state inside the integer range the framed object's member of that
//!   name declares, snapshots it, runs the operation subject on a copy, and asserts the comparison
//!   between the snapshot (before) and the copy (after).
//! - **Frame effects.** The frame's `modifies` field entries are the *allowed* effects. Every
//!   other caller-named state field is a *forbidden* effect: the harness asserts the operation
//!   left it unchanged. The obligation's identity is scoped to the operation, its anchor, its
//!   frame and the framed object, so a frame of another operation or another package revision is
//!   another obligation, and a subject that writes a granted field verifies while one that writes
//!   an ungranted field is falsified.
//!
//! No other value family is lowered: a condition that is not one integer comparison of pre and
//! post reads of a single field through `self`, a frame that creates, deletes or grants a
//! relationship, and a clause field whose admitted model type declares no integer range are each
//! refused with a typed reason and produce no harness.
//!
//! The subject ABI is fixed and documented on [`StateFrameRequest`]. Nothing in this module runs
//! the prover; `execute_kani_obligation` does.

use std::collections::BTreeSet;
use std::{num::NonZeroU64, time::Duration};

use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{
    ApplicationOperator, CheckedFrameModification, CheckedMemberType, CheckedNodeId,
    CheckedNodeKind, CheckedNodeTag, CheckedPackageV2, CheckedTerm, CompleteLoweringProfileV2,
    CompleteLoweringRecordV2, LiteralKind, StateForm, ValueForm,
};
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use serde::Serialize;

use crate::oracle::operator_catalog::{FrameSymbol, Operator as CatalogOperator};
use crate::{
    core::artifact::Artifact,
    core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol, SymbolError},
    core::ir::checked_term::{aggregate_members, application, bound_members, literal},
    core::ir::clause::ClauseGraphView,
    core::ir::frame::{
        application_identity, clause_kind, parameter_references, projected_field, Located,
    },
    kani::abi::KaniSolver,
    kani::generate::outcome::{
        BoundNotResolvedCause, StateFrameLoweringRefusal, StateFrameRefusal, StateFrameRole,
        UnsupportedFrameEffect, MAX_OBLIGATION_UNWIND,
    },
    kani::generate::render::render as render_spec,
    kani::generate::rule_function::{
        check_receiver_object, crate_path, fits_width, link_error, RuleFunctionLink,
    },
    kani::generate::spec::{FrameAssertion, FrameField, FrameSpec, HarnessSpec},
    kani::identity::{
        StateComparison, StateFieldDomain, StateFrameHarness, StateFrameIdentity,
        StateFrameProperty, StateFrameScope, StateUnrangedField, StateUnrangedReason,
    },
};

/// Work budget for lowering one clause and its closure.
const LOWERING_WORK_LIMIT: u64 = 65_536;

/// Every tag a postcondition clause's dependency closure holds: the clause, its anchor and frame
/// (`state`), the framed object (`model`), its reference type (`composite_type`), the field and
/// integer types (`scalar_type`, `bounded_domain`), a relationship a frame grants (`relation`), the `self` parameter (`value`) and the
/// condition (`expression`).
const STATE_FRAME_LOWERING_TAGS: [CheckedNodeTag; 8] = [
    CheckedNodeTag::State,
    CheckedNodeTag::Model,
    CheckedNodeTag::Relation,
    CheckedNodeTag::CompositeType,
    CheckedNodeTag::ScalarType,
    CheckedNodeTag::BoundedDomain,
    CheckedNodeTag::Value,
    CheckedNodeTag::Expression,
];

/// What a caller supplies to generate the obligations of one postcondition clause.
///
/// The FSL link selects the Rust receiver, field names, integer widths and method.
/// The admitted model determines the complete set and order of symbolic fields.
#[derive(Clone, Copy, Debug)]
pub struct StateFrameRequest<'a> {
    /// Resource ceilings recorded by every generated harness.
    pub ceilings: crate::kani::identity::ProofCeilings,
    /// The admitted package.
    pub package: &'a CheckedPackageV2,
    /// The `state`/`state_clause` node of a `postcondition` clause.
    pub clause: &'a CheckedNodeId,
    /// FSL binding export and directory of the user crate.
    pub link: RuleFunctionLink<'a>,
    /// Loop unwind bound, `1..=MAX_OBLIGATION_UNWIND`.
    pub unwind: u32,
}

/// A ceiling value for artifact-free state-form classification, which never renders a harness.
pub const fn default_settlement_ceilings() -> crate::kani::identity::ProofCeilings {
    crate::kani::identity::ProofCeilings {
        memory_bytes: NonZeroU64::MIN,
        wall_clock: Duration::ZERO,
    }
}

/// The FSL obligation identity of each role of one postcondition clause, for
/// [`generate_state_frame_obligations`] (FR-015-AC-137, FR-015-AC-142).
///
/// Each is FSL's producer-issued identity, supplied by the caller from FSL's claim and carried
/// unchanged into its harness; CG never fabricates one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateFrameRoleIdentities {
    contract: ObligationIdentity,
    frame: ObligationIdentity,
}

/// Why two role identities do not make a [`StateFrameRoleIdentities`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateFrameRoleIdentitiesError {
    /// The `contract` and `frame` identities are equal in every member, so one pair of
    /// harnesses would carry one identity.
    SharedIdentity,
}

impl std::fmt::Display for StateFrameRoleIdentitiesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SharedIdentity => {
                f.write_str("the contract and frame roles carry one obligation identity")
            }
        }
    }
}

impl std::error::Error for StateFrameRoleIdentitiesError {}

impl StateFrameRoleIdentities {
    /// The identities of the `contract` and the `frame` role of one clause.
    ///
    /// # Errors
    ///
    /// [`StateFrameRoleIdentitiesError::SharedIdentity`] when the two are equal in every member.
    pub fn new(
        contract: ObligationIdentity,
        frame: ObligationIdentity,
    ) -> Result<Self, StateFrameRoleIdentitiesError> {
        if contract == frame {
            return Err(StateFrameRoleIdentitiesError::SharedIdentity);
        }
        Ok(Self { contract, frame })
    }

    /// The `contract` (postcondition) role's identity.
    #[must_use]
    pub fn contract(&self) -> &ObligationIdentity {
        &self.contract
    }

    /// The `frame` role's identity.
    #[must_use]
    pub fn frame(&self) -> &ObligationIdentity {
        &self.frame
    }
}

/// The two obligations one postcondition clause yields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateFrameObligations {
    /// The clause's operation-contract harness.
    pub postcondition: StateFrameHarness,
    /// The frame-effect harness of the clause's operation.
    pub frame: StateFrameHarness,
}

impl StateComparison {
    fn from_operation(identity: &str) -> Option<Self> {
        Some(match CatalogOperator::from_identity(identity)? {
            CatalogOperator::Less => Self::Lt,
            CatalogOperator::LessOrEqual => Self::Le,
            CatalogOperator::Greater => Self::Gt,
            CatalogOperator::GreaterOrEqual => Self::Ge,
            CatalogOperator::Equal => Self::Eq,
            CatalogOperator::NotEqual => Self::Ne,
            CatalogOperator::Add
            | CatalogOperator::Subtract
            | CatalogOperator::Multiply
            | CatalogOperator::Negate
            | CatalogOperator::Divide
            | CatalogOperator::Remainder
            | CatalogOperator::Modulo => return None,
        })
    }

    fn rust(self) -> &'static str {
        let symbol = match self {
            Self::Lt => FrameSymbol::Less,
            Self::Le => FrameSymbol::LessOrEqual,
            Self::Gt => FrameSymbol::Greater,
            Self::Ge => FrameSymbol::GreaterOrEqual,
            Self::Eq => FrameSymbol::Equal,
            Self::Ne => FrameSymbol::NotEqual,
        };
        symbol.rust()
    }
}

/// Which side of the operation a clause operand observes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Side {
    Pre,
    Post,
}

/// Generates the operation-contract and frame-effect harnesses of one postcondition clause.
///
/// # Errors
///
/// A [`StateFrameRefusal`] naming why no harness can be produced; nothing is partially returned.
#[implements("FR-015-AC-26")]
pub fn generate_state_frame_obligations(
    request: &StateFrameRequest<'_>,
    identities: StateFrameRoleIdentities,
) -> Result<StateFrameObligations, StateFrameRefusal> {
    let prepared = prepare(request)?;
    first_refusal(request, &prepared)?;
    let implementation = frame_implementation(request, &prepared)?;
    let StateFrameRoleIdentities { contract, frame } = identities;
    let frame = frame_harness(request, &prepared, &implementation, &frame)?;
    let postcondition = contract_harness(request, &prepared, &implementation, &contract)?;
    Ok(StateFrameObligations {
        postcondition,
        frame,
    })
}

/// The refusal this entry has always reported first for a clause that both roles refuse, so that
/// splitting the engine into roles does not change which one it names: the frame's effects, the
/// condition's shape, a field missing from the state (the frame's grants, then the clause's),
/// a frame granting every field, and the clause field's bound. Each role makes its own checks
/// again; this only fixes the order of the first refusal of the pair. One case differs from the
/// old entry: a malformed clause is common to both roles, so `prepare` returns a condition's
/// `MalformedClause` before this reads the frame (a frame that creates an object beside a
/// condition whose graph field name is a keyword used to report `FrameEffectUnsupported`).
fn first_refusal(
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
) -> Result<(), StateFrameRefusal> {
    let granted = prepared.grants.as_ref().map_err(Clone::clone)?;
    let condition = prepared.condition.as_ref().map_err(Clone::clone)?;
    for field in granted
        .iter()
        .map(String::as_str)
        .chain([condition.field.as_str()])
    {
        require_state_field(request, &prepared.shape.scope.object, field)?;
    }
    checked_fields(request, prepared, granted)?;
    require_bound(prepared, condition)
}

/// The state fields the frame does not grant, or why there are none.
fn checked_fields(
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
    granted: &BTreeSet<String>,
) -> Result<Vec<String>, StateFrameRefusal> {
    let fields = model_state_fields(request, &prepared.shape.scope.object)?;
    let checked = fields
        .iter()
        .filter(|field| !granted.contains(field.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if checked.is_empty() {
        return Err(StateFrameRefusal::NothingForbidden {
            frame: prepared.shape.scope.frame.clone(),
        });
    }
    Ok(checked)
}

/// The framed object must declare an `i64` integer range for the clause's field.
fn require_bound(prepared: &Prepared<'_>, condition: &Condition) -> Result<(), StateFrameRefusal> {
    field_range(
        &prepared.graph,
        &prepared.shape.scope.object,
        &condition.field,
    )
    .map(drop)
    .map_err(|cause| StateFrameRefusal::BoundNotResolved {
        field: condition.field.clone(),
        cause,
    })
}

/// Generates the harness of one role of one `postcondition` clause, or that role's first refusal.
///
/// The roles are independent (FR-015-AC-68): a ground common to both refuses both, a ground of
/// the operation-contract harness refuses [`StateFrameRole::Contract`] only, and a ground of the
/// frame-effect harness refuses [`StateFrameRole::Frame`] only. Crate-internal: the `StateFrame`
/// arm of negotiation calls it once per item, and
/// [`generate_state_frame_obligations`] is both roles of one clause.
///
/// # Errors
///
/// The role's first [`StateFrameRefusal`]; nothing is partially returned.
pub fn generate_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let plan = plan_state_frame_role(request, role)?;
    render_role(request, obligation, plan)
}

pub(super) fn generate_state_frame_role_with_context(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    obligation: &ObligationIdentity,
    context: &mut super::context::GenerationContext<'_>,
    index: usize,
) -> Result<Result<StateFrameHarness, StateFrameRefusal>, super::outcome::KaniObligationError> {
    use super::outcome::KaniObligationError;
    use filament_contract_model::CheckedTraversalFootprint;

    let graph = ClauseGraphView::try_new(request.package, || {
        context.index_entry(
            index,
            "index Kani state frame node",
            CheckedTraversalFootprint {
                logical_units: 2,
                owned_bytes: (std::mem::size_of::<(
                    &CheckedNodeId,
                    &filament_contract_model::CheckedSemanticNodeV2,
                )>() + std::mem::size_of::<(
                    &CheckedNodeId,
                    filament_contract_model::CheckedNodeKind,
                )>()) as u128,
            },
        )
    })
    .map_err(KaniObligationError::Stopped)?;
    let plan = prepare_with_graph(request, graph)
        .and_then(|prepared| plan_prepared_state_frame_role(request, role, prepared));
    let plan = match plan {
        Ok(plan) => plan,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let form = "render Kani state frame";
    for _ in &plan.implementation.fields {
        context
            .charge(index, form)
            .map_err(KaniObligationError::Stopped)?;
    }
    let outcome = render_role(request, obligation, plan);
    context
        .work(index, form, 0)
        .map_err(KaniObligationError::Stopped)?;
    Ok(outcome)
}

fn render_role(
    request: &StateFrameRequest<'_>,
    obligation: &ObligationIdentity,
    plan: StateFramePlan,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    render(
        request,
        obligation,
        &plan.scope,
        &plan.domains,
        &plan.unranged,
        plan.property,
        &plan.module,
        &plan.implementation,
    )
}

/// Classify one state-frame form without constructing generated harness source.
pub fn classify_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
) -> Result<(), StateFrameRefusal> {
    plan_state_frame_role(request, role).map(drop)
}

struct StateFramePlan {
    scope: StateFrameScope,
    domains: Vec<StateFieldDomain>,
    unranged: Vec<StateUnrangedField>,
    property: StateFrameProperty,
    module: String,
    implementation: FrameImplementation,
}

fn plan_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
) -> Result<StateFramePlan, StateFrameRefusal> {
    plan_prepared_state_frame_role(request, role, prepare(request)?)
}

fn plan_prepared_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    prepared: Prepared<'_>,
) -> Result<StateFramePlan, StateFrameRefusal> {
    match role {
        StateFrameRole::Contract => {
            let condition = prepared.condition.as_ref().map_err(Clone::clone)?;
            require_state_field(request, &prepared.shape.scope.object, &condition.field)?;
            require_bound(&prepared, condition)?;
            let (domains, unranged) =
                state_domains(&prepared.graph, &prepared.shape.scope.object, request)?;
            Ok(StateFramePlan {
                scope: prepared.shape.scope.clone(),
                domains,
                unranged,
                property: StateFrameProperty::Postcondition {
                    field: condition.field.clone(),
                    comparison: condition.comparison,
                    left_is_pre: condition.left == Side::Pre,
                },
                module: format!("post_{}", short(request.package, request.clause)?),
                implementation: frame_implementation(request, &prepared)?,
            })
        }
        StateFrameRole::Frame => {
            let granted = prepared.grants.as_ref().map_err(Clone::clone)?;
            for field in granted {
                require_state_field(request, &prepared.shape.scope.object, field)?;
            }
            let checked = checked_fields(request, &prepared, granted)?;
            let (domains, unranged) =
                state_domains(&prepared.graph, &prepared.shape.scope.object, request)?;
            Ok(StateFramePlan {
                scope: prepared.shape.scope.clone(),
                domains,
                unranged,
                property: StateFrameProperty::Frame {
                    granted: granted.iter().cloned().collect(),
                    checked,
                },
                module: format!(
                    "frame_{}_{}",
                    short(request.package, &prepared.shape.scope.anchor)?,
                    short(request.package, request.clause)?
                ),
                implementation: frame_implementation(request, &prepared)?,
            })
        }
    }
}

/// What both roles start from: the request validated, its clause lowered and its shape read, with
/// the frame and the condition each decoded once. A refusal of `prepare` is a ground common to
/// both roles; a refusal a role finds in `grants` or `condition` is that role's own.
struct Prepared<'g> {
    graph: ClauseGraphView<'g>,
    shape: ClauseShape,
    /// The frame's granted field names, or why the frame has no encoding.
    grants: Result<BTreeSet<String>, StateFrameRefusal>,
    /// The condition as one comparison, or why it is not one.
    condition: Result<Condition, StateFrameRefusal>,
}

fn prepare<'g>(request: &StateFrameRequest<'g>) -> Result<Prepared<'g>, StateFrameRefusal> {
    prepare_with_graph(request, ClauseGraphView::new(request.package))
}

fn prepare_with_graph<'g>(
    request: &StateFrameRequest<'g>,
    graph: ClauseGraphView<'g>,
) -> Result<Prepared<'g>, StateFrameRefusal> {
    validate_request(request)?;
    if crate::core::ir::frame::is_imported_operation_clause(request.package, request.clause) {
        return Err(StateFrameRefusal::ConditionNotSupported {
            at: request.clause.clone(),
        });
    }
    lower_clause(request)?;
    let shape = ClauseShape::read(&graph, request.clause)?;
    let grants = shape.frame_grants(&graph);
    let condition = shape.condition(&graph, request.clause);
    // A node that does not decode is a ground of the clause itself, not of one harness, so it
    // refuses both roles. The frame is read first, as it always has been.
    for refusal in [grants.as_ref().err(), condition.as_ref().err()]
        .into_iter()
        .flatten()
    {
        if matches!(refusal, StateFrameRefusal::MalformedClause { .. }) {
            return Err(refusal.clone());
        }
    }
    Ok(Prepared {
        graph,
        shape,
        grants,
        condition,
    })
}

/// `field` must be a field of the bound model object.
fn require_state_field(
    request: &StateFrameRequest<'_>,
    object: &CheckedNodeId,
    field: &str,
) -> Result<(), StateFrameRefusal> {
    if model_state_fields(request, object)?
        .iter()
        .any(|name| name == field)
    {
        Ok(())
    } else {
        Err(StateFrameRefusal::UnknownStateField {
            field: field.to_owned(),
        })
    }
}

/// The operation-contract harness. Its own grounds are the condition shapes, the clause field
/// missing from the state and the clause field's bound. A condition node that does not decode
/// is a malformed clause, which `prepare` already refused for both roles.
fn contract_harness(
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
    implementation: &FrameImplementation,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let Prepared {
        graph,
        shape,
        condition,
        ..
    } = prepared;
    let condition = condition.as_ref().map_err(Clone::clone)?;
    require_state_field(request, &shape.scope.object, &condition.field)?;
    require_bound(prepared, condition)?;
    let (domains, unranged) = state_domains(graph, &shape.scope.object, request)?;
    render(
        request,
        obligation,
        &shape.scope,
        &domains,
        &unranged,
        condition.property(),
        &format!("post_{}", short(request.package, request.clause)?),
        implementation,
    )
}

/// The frame-effect harness. Its own grounds are a frame effect outside the encoding, a granted
/// field missing from the state and a frame that grants every field. A frame node that does not
/// decode is a malformed clause, which `prepare` already refused for both roles.
fn frame_harness(
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
    implementation: &FrameImplementation,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let Prepared {
        graph,
        shape,
        grants,
        ..
    } = prepared;
    let granted = grants.as_ref().map_err(Clone::clone)?;
    for field in granted {
        require_state_field(request, &shape.scope.object, field)?;
    }
    let checked = checked_fields(request, prepared, granted)?;
    let (domains, unranged) = state_domains(graph, &shape.scope.object, request)?;
    render(
        request,
        obligation,
        &shape.scope,
        &domains,
        &unranged,
        StateFrameProperty::Frame {
            granted: granted.iter().cloned().collect(),
            checked,
        },
        &format!(
            "frame_{}_{}",
            short(request.package, &shape.scope.anchor)?,
            short(request.package, request.clause)?
        ),
        implementation,
    )
}

fn validate_request(request: &StateFrameRequest<'_>) -> Result<(), StateFrameRefusal> {
    if !(1..=MAX_OBLIGATION_UNWIND).contains(&request.unwind) {
        return Err(StateFrameRefusal::UnwindOutOfRange {
            unwind: request.unwind,
        });
    }
    Ok(())
}

fn is_identifier(name: &str) -> bool {
    syn::parse_str::<syn::Ident>(name).is_ok()
}

fn short(package: &CheckedPackageV2, node: &CheckedNodeId) -> Result<String, StateFrameRefusal> {
    let source = filament_contract_model::ContractSourceV1 {
        name: package.name().into(),
        lock: package.lock().clone(),
    };
    let node_key = filament_contract_model::ContractSourceKeyV1::from_v2_request(package, node)
        .ok_or(StateFrameRefusal::RecordSerialization)?;
    let preimage = crate::core::canonical::preimage_value(&(&source, node_key.structural_key()))
        .map_err(|_| StateFrameRefusal::RecordSerialization)?;
    let digest = crate::core::canonical::content_digest(&preimage)
        .map_err(|_| StateFrameRefusal::RecordSerialization)?;
    Ok(digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn lower_clause(request: &StateFrameRequest<'_>) -> Result<(), StateFrameRefusal> {
    let profile = CompleteLoweringProfileV2 {
        reference: filament_contract_model::LoweringProfileRef {
            authority: "agent-ix".into(),
            identity: "filament.codegen.state-frame/v1".into(),
        },
        required_source_selections: Vec::new(),
        supported_tags: BTreeSet::from(STATE_FRAME_LOWERING_TAGS),
        require_bounds: true,
        work_limit: LOWERING_WORK_LIMIT,
    };
    let result = request
        .package
        .lower(std::slice::from_ref(request.clause), &profile);
    match result.records.into_iter().next() {
        Some(record) => match lowering_refusal(record) {
            None => Ok(()),
            Some(refusal) => Err(StateFrameRefusal::NotLowered {
                refusal: Box::new(refusal),
            }),
        },
        None => Err(StateFrameRefusal::MalformedClause {
            at: request.clause.clone(),
        }),
    }
}

/// `None` for a lowered record, else the refusal arm it is. An exhaustive `match` with no
/// wildcard arm, so an arm Contract IR adds fails to compile here until it is classed.
fn lowering_refusal(record: CompleteLoweringRecordV2) -> Option<StateFrameLoweringRefusal> {
    match record {
        CompleteLoweringRecordV2::Lowered { .. } => None,
        CompleteLoweringRecordV2::Unsupported {
            node_id,
            unsupported_node_id,
            node_tag,
        } => Some(StateFrameLoweringRefusal::Unsupported {
            node_id,
            unsupported_node_id,
            node_tag,
        }),
        CompleteLoweringRecordV2::RequiresBound {
            node_id,
            unbounded_type,
        } => Some(StateFrameLoweringRefusal::RequiresBound {
            node_id,
            unbounded_type,
        }),
        CompleteLoweringRecordV2::InvalidInput { node_id } => {
            Some(StateFrameLoweringRefusal::InvalidInput { node_id })
        }
        CompleteLoweringRecordV2::InvalidBody {
            node_id,
            body_node_id,
            refusal,
        } => Some(StateFrameLoweringRefusal::InvalidBody {
            node_id,
            body_node_id,
            refusal: Box::new(refusal),
        }),
        CompleteLoweringRecordV2::BodyIncomplete {
            node_id,
            body_node_id,
            incomplete,
        } => Some(StateFrameLoweringRefusal::BodyIncomplete {
            node_id,
            body_node_id,
            incomplete,
        }),
        CompleteLoweringRecordV2::Failed {
            node_id,
            limit_kind,
            limit,
            consumed,
        } => Some(StateFrameLoweringRefusal::Failed {
            node_id,
            limit_kind,
            limit,
            consumed,
        }),
    }
}

pub struct ClauseShape {
    /// The clause's parameters: `self` first, then the result and every operation parameter.
    /// Only `self` is a read of the framed state.
    pub parameters: Vec<CheckedNodeId>,
    pub scope: StateFrameScope,
    condition: CheckedTerm,
}

struct Condition {
    field: String,
    comparison: StateComparison,
    left: Side,
}

impl Condition {
    fn property(&self) -> StateFrameProperty {
        StateFrameProperty::Postcondition {
            field: self.field.clone(),
            comparison: self.comparison,
            left_is_pre: self.left == Side::Pre,
        }
    }
}

impl ClauseShape {
    /// The selected clause's postcondition, decoded by the same reader as generation.
    pub fn postcondition_property(
        &self,
        graph: &ClauseGraphView<'_>,
        clause: &CheckedNodeId,
    ) -> Result<StateFrameProperty, StateFrameRefusal> {
        self.condition(graph, clause)
            .map(|condition| condition.property())
    }

    /// The `name` and `level` of each parameter the clause binds after `self` (FR-341: `result`
    /// when the operation has one, then its parameters in declared order), read from each
    /// parameter node's body. The state-clause replay classifies them; the generator owns the
    /// decode so the replay needs no graph-term reader of its own.
    ///
    /// # Errors
    ///
    /// The parameter node that is not a `name` and `level` aggregate, or is not in the graph.
    pub fn declared_parameters(
        &self,
        graph: &ClauseGraphView<'_>,
    ) -> Result<Vec<(String, String)>, CheckedNodeId> {
        self.parameters
            .iter()
            .skip(1)
            .map(|parameter| {
                let decoded = || {
                    let members = aggregate_members(graph.term(parameter))?;
                    let [name, level] = bound_members(members, ["name", "level"])?;
                    Some((
                        literal(name, LiteralKind::Text)?.to_owned(),
                        literal(level, LiteralKind::Integer)?.to_owned(),
                    ))
                };
                decoded().ok_or_else(|| parameter.clone())
            })
            .collect()
    }

    /// Decodes the clause, its anchor and its frame by FSpec FR-341 and FR-342.
    pub fn read<'g>(
        graph: &ClauseGraphView<'g>,
        clause: &'g CheckedNodeId,
    ) -> Result<Self, StateFrameRefusal> {
        let malformed = || StateFrameRefusal::MalformedClause { at: clause.clone() };
        let shape = graph.shape(clause).ok_or_else(malformed)?;
        if shape.kind != CheckedNodeKind::State(StateForm::StateClause) {
            return Err(StateFrameRefusal::NotAStateClause {
                node: clause.clone(),
                node_tag: shape.tag.to_owned(),
                semantic_form: shape.form.to_owned(),
            });
        }
        let body = graph.term(clause).ok_or_else(malformed)?;
        let [parameters, anchor, condition] = application(
            body,
            ApplicationOperator::StateClause,
            "filament.op.state.clause",
        )
        .and_then(|arguments| <&[CheckedTerm; 3]>::try_from(arguments).ok())
        .ok_or_else(malformed)?;
        let kind = clause_kind(body).ok_or_else(malformed)?;
        if kind != "postcondition" {
            return Err(StateFrameRefusal::NotAPostcondition {
                clause: kind.to_owned(),
            });
        }
        let parameters = parameter_references(parameters).ok_or_else(malformed)?;
        let anchor = graph
            .follow(anchor, clause)
            .and_then(|anchor| anchor.referenced_node)
            .ok_or_else(malformed)?;
        let condition = graph.follow(condition, clause).ok_or_else(malformed)?;
        Ok(Self {
            parameters,
            scope: graph
                .scope(anchor)
                .map(|scope| StateFrameScope {
                    operation: scope.operation,
                    object: scope.object,
                    anchor: scope.anchor,
                    frame: scope.frame,
                })
                .ok_or_else(malformed)?,
            condition: condition.body.clone(),
        })
    }

    /// The frame's granted field names; refuses every effect with no finite encoding.
    fn frame_grants(
        &self,
        graph: &ClauseGraphView<'_>,
    ) -> Result<BTreeSet<String>, StateFrameRefusal> {
        let frame = &self.scope.frame;
        let malformed = || StateFrameRefusal::MalformedClause { at: frame.clone() };
        let body = graph.term(frame).ok_or_else(malformed)?;
        let CheckedTerm::Frame {
            modifies,
            creates,
            deletes,
            deletes_scoped,
        } = body
        else {
            return Err(malformed());
        };
        let unsupported = |effect| StateFrameRefusal::FrameEffectUnsupported {
            frame: frame.clone(),
            effect,
        };
        if !creates.is_empty() {
            return Err(unsupported(UnsupportedFrameEffect::Creates));
        }
        // A scoped delete (the receiver or a reference parameter) is a delete.
        if !deletes.is_empty() || !deletes_scoped.is_empty() {
            return Err(unsupported(UnsupportedFrameEffect::Deletes));
        }
        let mut granted = BTreeSet::new();
        for entry in modifies {
            // The reader admits only receiver and every-object field scopes (FR-040-AC-18).
            // The single-object harness renders both the same way.
            let CheckedFrameModification::Field {
                declaration, name, ..
            } = entry
            else {
                return Err(unsupported(UnsupportedFrameEffect::Relationship));
            };
            if declaration != &self.scope.object {
                return Err(unsupported(UnsupportedFrameEffect::ForeignField));
            }
            // A name read from the graph, not one the caller supplied.
            if !is_identifier(name) {
                return Err(malformed());
            }
            granted.insert(name.to_string());
        }
        Ok(granted)
    }

    /// The condition as one integer comparison of the pre and post reads of one field.
    fn condition<'g>(
        &'g self,
        graph: &ClauseGraphView<'g>,
        clause: &'g CheckedNodeId,
    ) -> Result<Condition, StateFrameRefusal> {
        let unsupported = || StateFrameRefusal::ConditionNotSupported { at: clause.clone() };
        let identity = application_identity(&self.condition).ok_or_else(unsupported)?;
        let comparison = StateComparison::from_operation(identity).ok_or_else(unsupported)?;
        let [left, right] = application(&self.condition, ApplicationOperator::Binary, identity)
            .and_then(|arguments| <&[CheckedTerm; 2]>::try_from(arguments).ok())
            .ok_or_else(unsupported)?;
        let left = self.observation(graph, clause, left)?;
        let right = self.observation(graph, clause, right)?;
        if left.field != right.field {
            return Err(StateFrameRefusal::ObservationsDiffer {
                left: left.field,
                right: right.field,
            });
        }
        if left.side == right.side {
            return Err(StateFrameRefusal::ObservationsSameSide);
        }
        Ok(Condition {
            field: left.field,
            comparison,
            left: left.side,
        })
    }

    /// `pre(<read>)` or `<read>`, where a read is `project(deref(self), field)`.
    fn observation<'g>(
        &self,
        graph: &ClauseGraphView<'g>,
        clause: &'g CheckedNodeId,
        term: &'g CheckedTerm,
    ) -> Result<Observation, StateFrameRefusal> {
        // An operand the graph cannot follow is a malformed clause, not an unsupported shape.
        let dangling = |at: &CheckedNodeId| StateFrameRefusal::MalformedClause { at: at.clone() };
        let operand = graph.follow(term, clause).ok_or_else(|| dangling(clause))?;
        if let Some([inner]) = application(
            operand.body,
            ApplicationOperator::Pre,
            "filament.op.state.pre",
        )
        .and_then(|arguments| <&[CheckedTerm; 1]>::try_from(arguments).ok())
        {
            let read = graph
                .follow(inner, operand.id)
                .ok_or_else(|| dangling(operand.id))?;
            let field = self.field_read(graph, &read)?;
            return Ok(Observation {
                field,
                side: Side::Pre,
            });
        }
        Ok(Observation {
            field: self.field_read(graph, &operand)?,
            side: Side::Post,
        })
    }

    /// The field a `record.project` of `deref(self)` reads.
    fn field_read<'g>(
        &self,
        graph: &ClauseGraphView<'g>,
        read: &Located<'g>,
    ) -> Result<String, StateFrameRefusal> {
        let unsupported = || StateFrameRefusal::ConditionNotSupported {
            at: read.id.clone(),
        };
        let [dereference] = application(
            read.body,
            ApplicationOperator::Query,
            "filament.op.record.project",
        )
        .and_then(|arguments| <&[CheckedTerm; 1]>::try_from(arguments).ok())
        .ok_or_else(unsupported)?;
        let (object, name) = projected_field(read.body).ok_or_else(unsupported)?;
        if object != self.scope.object {
            return Err(unsupported());
        }
        // A name read from the graph, not one the caller supplied.
        if !is_identifier(name) {
            return Err(StateFrameRefusal::MalformedClause {
                at: read.id.clone(),
            });
        }
        let dereference = graph.follow(dereference, read.id).ok_or_else(|| {
            StateFrameRefusal::MalformedClause {
                at: read.id.clone(),
            }
        })?;
        let [subject] = application(
            dereference.body,
            ApplicationOperator::Deref,
            "filament.op.model.deref",
        )
        .and_then(|arguments| <&[CheckedTerm; 1]>::try_from(arguments).ok())
        .ok_or_else(unsupported)?;
        let subject = graph
            .follow(subject, dereference.id)
            .ok_or_else(|| StateFrameRefusal::MalformedClause {
                at: dereference.id.clone(),
            })?
            .referenced_node
            .ok_or_else(unsupported)?;
        let is_self = graph
            .shape(subject)
            .is_some_and(|shape| shape.kind == CheckedNodeKind::Value(ValueForm::Parameter))
            && self.parameters.first() == Some(subject);
        if !is_self {
            return Err(unsupported());
        }
        Ok(name.to_owned())
    }
}

struct Observation {
    field: String,
    side: Side,
}

/// The `i64` range admitted for one selected model state field. The harness generator and
/// state-clause replay both use this checked reader, so their bounds agree.
pub fn field_range(
    graph: &ClauseGraphView<'_>,
    object: &CheckedNodeId,
    field: &str,
) -> Result<(i64, i64), BoundNotResolvedCause> {
    let fields = graph
        .package()
        .model_object_fields(object)
        .map_err(|error| BoundNotResolvedCause::ModelFieldsUnavailable {
            object: object.clone(),
            error,
        })?;
    let member = fields
        .field(field)
        .ok_or_else(|| BoundNotResolvedCause::MemberAbsent {
            object: object.clone(),
        })?;
    match member.member_type() {
        Some(CheckedMemberType::IntRange { lower, upper }) => {
            match (i64::try_from(*lower), i64::try_from(*upper)) {
                (Ok(minimum), Ok(maximum)) => Ok((minimum, maximum)),
                _ => Err(BoundNotResolvedCause::ModelMemberNotI64Range {
                    object: object.clone(),
                    field: field.to_owned(),
                    reason: Box::new(
                        crate::kani::generate::outcome::ModelMemberRangeReason::EndpointOutsideI64 {
                            lower: *lower,
                            upper: *upper,
                        },
                    ),
                }),
            }
        }
        Some(
            CheckedMemberType::Boolean
            | CheckedMemberType::Integer
            | CheckedMemberType::Float32
            | CheckedMemberType::Float64
            | CheckedMemberType::String
            | CheckedMemberType::Bytes
            | CheckedMemberType::JsonObject
            | CheckedMemberType::TextBounds { .. }
            | CheckedMemberType::Uuid
            | CheckedMemberType::Timestamp
            | CheckedMemberType::Clock
            | CheckedMemberType::ClockReference
            | CheckedMemberType::Quantity(_)
            | CheckedMemberType::RationalRange { .. }
            | CheckedMemberType::DecimalRange { .. }
            | CheckedMemberType::CarriedRational { .. }
            | CheckedMemberType::Reference(_)
            | CheckedMemberType::Record(_)
            | CheckedMemberType::Tuple(_)
            | CheckedMemberType::Variant(_)
            | CheckedMemberType::Option(_)
            | CheckedMemberType::Collection { .. },
        ) => Err(BoundNotResolvedCause::ModelMemberNotI64Range {
            object: object.clone(),
            field: field.to_owned(),
            reason: Box::new(crate::kani::generate::outcome::ModelMemberRangeReason::NonRangeType),
        }),
        None => Err(BoundNotResolvedCause::ModelMemberNotI64Range {
            object: object.clone(),
            field: field.to_owned(),
            reason: Box::new(crate::kani::generate::outcome::ModelMemberRangeReason::NoMemberType),
        }),
    }
}

/// The range of each state field whose member of the framed object declares one.
fn state_domains(
    graph: &ClauseGraphView<'_>,
    object: &CheckedNodeId,
    request: &StateFrameRequest<'_>,
) -> Result<(Vec<StateFieldDomain>, Vec<StateUnrangedField>), StateFrameRefusal> {
    let fields = model_state_fields(request, object)?;
    let mut domains = Vec::new();
    let mut unranged = Vec::new();
    for field in &fields {
        match field_range(graph, object, field) {
            Ok((minimum, maximum)) => domains.push(StateFieldDomain {
                field: field.clone(),
                minimum,
                maximum,
            }),
            Err(
                cause @ (BoundNotResolvedCause::MemberAbsent { .. }
                | BoundNotResolvedCause::ModelFieldsUnavailable { .. }),
            ) => {
                return Err(StateFrameRefusal::BoundNotResolved {
                    field: field.clone(),
                    cause,
                });
            }
            Err(BoundNotResolvedCause::ModelMemberNotI64Range { .. }) => {
                unranged.push(StateUnrangedField {
                    field: field.clone(),
                    reason: StateUnrangedReason::TypeNotRange,
                })
            }
        }
    }
    Ok((domains, unranged))
}

/// The bound model object is the authority for which fields the frame obligation must cover.
fn model_state_fields(
    request: &StateFrameRequest<'_>,
    object: &CheckedNodeId,
) -> Result<Vec<String>, StateFrameRefusal> {
    let fields = request
        .package
        .model_object_fields(object)
        .map_err(|error| StateFrameRefusal::BoundNotResolved {
            field: "<bound-state>".to_owned(),
            cause: BoundNotResolvedCause::ModelFieldsUnavailable {
                object: object.clone(),
                error,
            },
        })?;
    let names = fields
        .fields()
        .iter()
        .map(|field| field.name().to_owned())
        .collect::<Vec<_>>();
    for name in &names {
        if !is_identifier(name) {
            return Err(StateFrameRefusal::InvalidField { name: name.clone() });
        }
    }
    Ok(names)
}

struct FrameImplementation {
    state_path: String,
    subject_path: String,
    fields: Vec<(String, FrameField)>,
}

#[implements("FR-015-AC-174")]
fn frame_implementation(
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
) -> Result<FrameImplementation, StateFrameRefusal> {
    let object = &prepared.shape.scope.object;
    let fields = model_state_fields(request, object)?;
    let mut facts = RangeFacts::default();
    for name in &fields {
        if let Ok((lower, upper)) = field_range(&prepared.graph, object, name) {
            facts
                .fields
                .insert(name.clone(), IntegerRange { lower, upper });
        }
    }
    let resolved = request
        .link
        .resolve_for_clause(request.package, request.clause, &facts)
        .map_err(|source| StateFrameRefusal::RuleFunction { source })?;
    check_receiver_object(request.package, object, &resolved)
        .map_err(|source| StateFrameRefusal::RuleFunction { source })?;
    let refuse = |code, name| StateFrameRefusal::RuleFunction {
        source: link_error(code, name),
    };
    let subject_path = crate_path(&resolved.function);
    let state_path = crate_path(&resolved.receiver);
    if resolved.model_operation != prepared.shape.scope.operation {
        return Err(refuse(
            ResolveCode::WrongSelection,
            resolved.model_operation,
        ));
    }
    if let Some(parameter) = resolved.parameters.first() {
        return Err(refuse(
            ResolveCode::InvalidFunction,
            parameter.model_name.clone(),
        ));
    }
    let linked = fields
        .into_iter()
        .map(|name| {
            let field = resolved
                .fields
                .iter()
                .find(|field| field.model_name == name)
                .ok_or_else(|| refuse(ResolveCode::InvalidField, name.clone()))?;
            let width = field
                .rust_width
                .ok_or_else(|| refuse(ResolveCode::InvalidField, name.clone()))?;
            // Existing state playback stores i64 draws. Narrow draws cover the whole
            // Rust field range, and a wider Rust field must have an admitted i64 range.
            if field
                .model_range
                .map_or(width > 64, |range| !fits_width(range, width))
            {
                return Err(refuse(ResolveCode::InvalidDomain, name));
            }
            Ok((
                name,
                FrameField {
                    name: field.rust_name.clone(),
                    width,
                },
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if linked.len() != resolved.receiver_field_count {
        return Err(refuse(ResolveCode::InvalidReceiver, state_path));
    }
    Ok(FrameImplementation {
        state_path,
        subject_path,
        fields: linked,
    })
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn render(
    request: &StateFrameRequest<'_>,
    obligation: &ObligationIdentity,
    scope: &StateFrameScope,
    domains: &[StateFieldDomain],
    unranged: &[StateUnrangedField],
    property: StateFrameProperty,
    module: &str,
    implementation: &FrameImplementation,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let invalid_symbol = |error: SymbolError| StateFrameRefusal::InvalidGeneratedSyntax {
        error: error.to_string(),
    };
    let path = HarnessPath {
        module: ModuleSymbol::try_from(module).map_err(invalid_symbol)?,
        harness: HarnessSymbol::try_from(HARNESS).map_err(invalid_symbol)?,
    };
    let rust_field = |name: &str| {
        implementation
            .fields
            .iter()
            .find_map(|(model, rust)| (model == name).then(|| rust.name.clone()))
            .ok_or_else(|| StateFrameRefusal::UnknownStateField {
                field: name.to_owned(),
            })
    };
    let assertion = match &property {
        StateFrameProperty::Postcondition {
            field,
            comparison,
            left_is_pre,
        } => FrameAssertion::Postcondition {
            field: rust_field(field)?,
            operator: comparison.rust(),
            left_is_pre: *left_is_pre,
            message: postcondition_check_text(&scope.operation, field, *comparison, *left_is_pre),
        },
        StateFrameProperty::Frame { checked, .. } => FrameAssertion::Effects(
            checked
                .iter()
                .map(|field| {
                    Ok((
                        rust_field(field)?,
                        format!(
                            "operation `{}` changed `{field}`, which its frame does not modify",
                            scope.operation
                        ),
                    ))
                })
                .collect::<Result<Vec<_>, StateFrameRefusal>>()?,
        ),
    };
    let subjects = [
        crate::core::provenance::node_subject(request.clause),
        scope.operation.to_owned(),
        crate::core::provenance::node_subject(&scope.object),
        crate::core::provenance::node_subject(&scope.anchor),
        crate::core::provenance::node_subject(&scope.frame),
    ];
    let prefix = crate::core::provenance::with_rust_header(
        format!(
            "// Obligation: state-clause {} of operation {:?}\n\n",
            match &property {
                StateFrameProperty::Postcondition { .. } => "postcondition",
                StateFrameProperty::Frame { .. } => "frame",
            },
            scope.operation,
        ),
        subjects.iter().map(String::as_str),
    );
    let spec = HarnessSpec::new_frame(
        path,
        FrameSpec {
            prefix,
            state_path: implementation.state_path.clone(),
            subject_path: implementation.subject_path.clone(),
            state_fields: implementation
                .fields
                .iter()
                .map(|(_, rust)| rust.clone())
                .collect(),
            domains: domains
                .iter()
                .map(|domain| {
                    Ok(StateFieldDomain {
                        field: rust_field(&domain.field)?,
                        ..domain.clone()
                    })
                })
                .collect::<Result<Vec<_>, StateFrameRefusal>>()?,
            assertion,
        },
        match &property {
            StateFrameProperty::Postcondition { .. } => {
                "state bounds hold and the operation returns".to_owned()
            }
            StateFrameProperty::Frame { .. } => "the operation returns".to_owned(),
        },
        request.unwind,
        KaniSolver::Cadical,
    )
    .map_err(|error| StateFrameRefusal::InvalidGeneratedSyntax {
        error: error.to_string(),
    })?;
    let rust = render_spec(&spec).map_err(|error| match error {
        crate::kani::generate::outcome::UnsupportedObligation::ResourceLimitExceeded { bytes } => {
            StateFrameRefusal::ResourceLimitExceeded { bytes }
        }
        crate::kani::generate::outcome::UnsupportedObligation::InvalidGeneratedSyntax { error } => {
            StateFrameRefusal::InvalidGeneratedSyntax { error }
        }
        other => StateFrameRefusal::InvalidGeneratedSyntax {
            error: format!("frame renderer refused a validated spec: {other:?}"),
        },
    })?;
    let identity = StateFrameIdentity {
        ceilings: request.ceilings,
        package: filament_contract_model::ContractSourceV1 {
            name: request.package.name().into(),
            lock: request.package.lock().clone(),
        },
        clause: request.clause.clone(),
        scope: scope.clone(),
        property,
        obligation: obligation.clone(),
        state_fields: implementation
            .fields
            .iter()
            .map(|(model, _)| model.clone())
            .collect(),
        domains: domains.to_vec(),
        unranged: unranged.to_vec(),
        state_path: implementation.state_path.clone(),
        subject_path: implementation.subject_path.clone(),
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let mut record = serde_json::to_string(&RecordView {
        identity: &identity,
        rust_path: &format!("src/generated/{module}.rs"),
    })
    .map_err(|_| StateFrameRefusal::RecordSerialization)?;
    record.push('\n');
    Ok(StateFrameHarness {
        rust,
        record: Artifact::new(format!("kani-obligations/{module}.json"), record),
        identity,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordView<'a> {
    identity: &'a StateFrameIdentity,
    rust_path: &'a str,
}

/// The proof function every generated frame module holds.
const HARNESS: &str = "check";

/// The assertion named by an operation-contract harness and its Kani playback.
pub fn postcondition_check_text(
    operation: &str,
    field: &str,
    comparison: StateComparison,
    left_is_pre: bool,
) -> String {
    let (left, right) = if left_is_pre {
        ("pre", "post")
    } else {
        ("post", "pre")
    };
    format!(
        "operation `{operation}`: postcondition `{left}.{field} {} {right}.{field}` failed",
        comparison.rust()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    /// A quantity conversion is not a state comparison, so the frame reader declines it and the
    /// clause is refused as unsupported.
    #[trace("FR-014-AC-2", "TC-024")]
    #[test]
    fn a_quantity_conversion_is_not_a_state_comparison() {
        assert_eq!(
            StateComparison::from_operation("filament.op.quantity.convert"),
            None
        );
    }

    /// Frame rendering keeps each comparison identity and its authored operand direction.
    #[trace("FR-038-AC-1", "FR-038-AC-3", "FR-038-AC-6", "TC-025")]
    #[test]
    fn state_projection_uses_catalogued_comparison_symbols() {
        let cases = [
            ("filament.op.integer.lt", StateComparison::Lt, "<"),
            ("filament.op.integer.le", StateComparison::Le, "<="),
            ("filament.op.integer.gt", StateComparison::Gt, ">"),
            ("filament.op.integer.ge", StateComparison::Ge, ">="),
            ("filament.op.integer.eq", StateComparison::Eq, "=="),
            ("filament.op.integer.ne", StateComparison::Ne, "!="),
        ];
        for (identity, expected, symbol) in cases {
            assert_eq!(StateComparison::from_operation(identity), Some(expected));
            assert_eq!(expected.rust(), symbol);
        }
        assert_eq!(
            StateComparison::from_operation("filament.op.integer.add"),
            None
        );

        assert_eq!(
            StateComparison::from_operation("filament.op.integer.unknown"),
            None
        );

        let pre_on_left = render_test(
            "withdraw",
            FrameAssertion::Postcondition {
                field: "balance".to_owned(),
                operator: "<",
                left_is_pre: true,
                message: postcondition_check_text("withdraw", "balance", StateComparison::Lt, true),
            },
        );
        assert!(pre_on_left.contains("pre.balance < post.balance"));
        assert!(!pre_on_left.contains("post.balance < pre.balance"));
        let post_on_left = render_test(
            "withdraw",
            FrameAssertion::Postcondition {
                field: "balance".to_owned(),
                operator: "<",
                left_is_pre: false,
                message: postcondition_check_text(
                    "withdraw",
                    "balance",
                    StateComparison::Lt,
                    false,
                ),
            },
        );
        assert!(post_on_left.contains("post.balance < pre.balance"));
        assert!(!post_on_left.contains("pre.balance < post.balance"));
    }

    fn render_test(operation: &str, assertion: FrameAssertion) -> String {
        let path = HarnessPath {
            module: ModuleSymbol::try_from("frame_test").unwrap(),
            harness: HarnessSymbol::try_from(HARNESS).unwrap(),
        };
        let spec = HarnessSpec::new_frame(
            path,
            FrameSpec {
                prefix: format!("// Operation: {operation:?}\n"),
                state_path: "crate::State".to_owned(),
                subject_path: "crate::operate".to_owned(),
                state_fields: ["balance", "audit"]
                    .map(|name| FrameField {
                        name: name.to_owned(),
                        width: 64,
                    })
                    .into(),
                domains: Vec::new(),
                assertion,
            },
            "the operation returns".to_owned(),
            1,
            KaniSolver::Cadical,
        )
        .unwrap();
        render_spec(&spec).unwrap().contents
    }

    /// An operation name that would break a format string reaches the generated assertions as a
    /// format argument, never as the format string, in both generators.
    #[trace("FR-015-AC-26", "TC-025")]
    #[test]
    fn tc_025_an_operation_name_with_braces_cannot_break_an_assertion() {
        let operation = "dep{osit}{}";
        let frame = render_test(
            operation,
            FrameAssertion::Effects(vec![(
                "audit".to_owned(),
                format!("operation `{operation}` changed `audit`, which its frame does not modify"),
            )]),
        );
        let postcondition = render_test(
            operation,
            FrameAssertion::Postcondition {
                field: "balance".to_owned(),
                operator: ">=",
                left_is_pre: false,
                message: postcondition_check_text(operation, "balance", StateComparison::Ge, false),
            },
        );
        syn::parse_file(&frame).expect("the frame harness parses");
        syn::parse_file(&postcondition).expect("the postcondition harness parses");
        // `"{}"` is the format string and the operation-bearing literal its argument.
        assert!(frame.contains("pre.audit, \"{}\", \"operation `dep{osit}{}` changed"));
        assert!(postcondition.contains("\"{}\",\n            \"operation `dep{osit}{}`:"));
    }
}
