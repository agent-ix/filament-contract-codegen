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
use std::convert::Infallible;
use std::{num::NonZeroU64, time::Duration};

use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{
    ApplicationOperator, CheckedBorrowedModelObjectFields, CheckedFrameModification,
    CheckedMemberType, CheckedMemberTypeView, CheckedModelFieldReadError, CheckedModelFieldsError,
    CheckedNodeComparisonError, CheckedNodeId, CheckedNodeKind, CheckedNodeTag, CheckedPackageV2,
    CheckedTerm, CheckedTraversalFootprint, CompleteLoweringProfileV2, CompleteLoweringRecordV2,
    CompositeTypeForm, LiteralKind, ModelForm, NativeJoinLocus, NativeJoinLocusSource, StateForm,
    ValueForm, compare_checked_node_ids,
};
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use serde::Serialize;

use super::{context::GenerationContext, outcome::KaniObligationError};
use crate::oracle::operator_catalog::{FrameSymbol, Operator as CatalogOperator};
use crate::{
    core::artifact::Artifact,
    core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol, SymbolError},
    core::ir::checked_term::{aggregate_members, application, bound_members, literal, reference},
    core::ir::clause::ClauseGraphView,
    core::ir::frame::{
        Located, application_identity, clause_kind, parameter_references, projected_field,
    },
    kani::abi::KaniSolver,
    kani::generate::clause::invariant::{self, InvariantFacts},
    kani::generate::outcome::{
        BoundNotResolvedCause, MAX_OBLIGATION_UNWIND, StateFrameLoweringRefusal, StateFrameRefusal,
        StateFrameRole, TypeInvariantRefusal, TypeInvariantSlot, UnsupportedFrameEffect,
    },
    kani::generate::render::render as render_spec,
    kani::generate::rule_function::{
        RuleFunctionLink, check_receiver_object, crate_path, link_error,
    },
    kani::generate::spec::{FrameAssertion, FrameField, FrameSpec, HarnessSpec},
    kani::identity::{
        KaniAssumption, KaniAssumptionList, StateComparison, StateFieldDomain, StateFrameHarness,
        StateFrameIdentity, StateFrameProperty, StateFrameScope, StateUnrangedField,
        StateUnrangedReason,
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
    pub unwind: crate::kani::abi::KaniUnwind,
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

    fn proof_key(self) -> &'static str {
        match self {
            Self::Lt => "integer.lt",
            Self::Le => "integer.le",
            Self::Gt => "integer.gt",
            Self::Ge => "integer.ge",
            Self::Eq => "integer.eq",
            Self::Ne => "integer.ne",
        }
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
    context: &mut GenerationContext<'_>,
    request: &StateFrameRequest<'_>,
    identities: StateFrameRoleIdentities,
) -> Result<StateFrameObligations, StateFrameRefusal> {
    let prepared = prepare(request)?;
    prepared.grants.as_ref().map_err(Clone::clone)?;
    prepared.condition.as_ref().map_err(Clone::clone)?;
    let fields = model_state_fields(request, &prepared.shape.scope.object)?;
    first_refusal(&prepared, &fields)?;
    let implementation = frame_implementation(request, &prepared, &fields)?;
    require_renderable_invariants(context, request, &prepared)?;
    let StateFrameRoleIdentities { contract, frame } = identities;
    let frame = frame_harness(request, &prepared, &fields, &implementation, &frame)?;
    let postcondition = contract_harness(request, &prepared, &fields, &implementation, &contract)?;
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
    prepared: &Prepared<'_>,
    fields: &[ModelStateField],
) -> Result<(), StateFrameRefusal> {
    let granted = prepared.grants.as_ref().map_err(Clone::clone)?;
    let condition = prepared.condition.as_ref().map_err(Clone::clone)?;
    for field in granted
        .iter()
        .map(String::as_str)
        .chain([condition.field.as_str()])
    {
        require_state_field(fields, field)?;
    }
    checked_fields(prepared, fields, granted)?;
    require_bound(prepared, fields, condition)
}

/// The state fields the frame does not grant, or why there are none.
fn checked_fields(
    prepared: &Prepared<'_>,
    fields: &[ModelStateField],
    granted: &BTreeSet<String>,
) -> Result<Vec<String>, StateFrameRefusal> {
    let checked = fields
        .iter()
        .filter(|field| !granted.contains(field.name.as_str()))
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    if checked.is_empty() {
        return Err(StateFrameRefusal::NothingForbidden {
            frame: prepared.shape.scope.frame.clone(),
        });
    }
    Ok(checked)
}

/// The framed object must declare an `i64` integer range for the clause's field.
fn require_bound(
    prepared: &Prepared<'_>,
    fields: &[ModelStateField],
    condition: &Condition,
) -> Result<(), StateFrameRefusal> {
    let object = &prepared.shape.scope.object;
    let result = fields
        .iter()
        .find(|field| field.name == condition.field)
        .ok_or_else(|| BoundNotResolvedCause::MemberAbsent {
            object: object.clone(),
        })
        .and_then(|field| field.range.bounds(object, &field.name));
    result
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
    context: &mut GenerationContext<'_>,
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let prepared = prepare(request)?;
    let plan = plan_state_frame_role(request, role, &prepared)?;
    require_renderable_invariants(context, request, &prepared)?;
    render_role(request, obligation, plan)
}

pub(super) fn generate_state_frame_role_with_context(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    obligation: &ObligationIdentity,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Result<StateFrameHarness, StateFrameRefusal>, KaniObligationError> {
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
    let mut fields = None;
    let prepared = match prepare_with_graph(request, graph, |object, declaration, name| {
        let stored = match &mut fields {
            Some(stored) => stored,
            None => fields.insert(read_model_fields(
                request.package,
                object,
                context,
                index,
                FRAME_OWNER,
            )?),
        };
        let table = match stored {
            Ok(table) => table,
            // Without an authenticated owner this is still a foreign grant. A role that
            // needs the state table reports its retained model-field refusal below.
            Err(_) => return Ok(false),
        };
        inherited_frame_owner(table, name, declaration, context, index)
    })? {
        Ok(prepared) => prepared,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if let Err(refusal) = prepared.validate_role(role) {
        return Ok(Err(refusal));
    }
    let fields = match fields.map_or_else(
        || {
            read_model_fields(
                request.package,
                &prepared.shape.scope.object,
                context,
                index,
                FRAME_MODEL_FIELDS,
            )
        },
        Ok,
    )? {
        Ok(fields) => fields,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let fields = match model_state_fields_with_context(&fields, context, index)? {
        Ok(fields) => fields,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let plan = plan_prepared_state_frame_role(request, role, &prepared, &fields);
    context
        .work(index, "plan Kani state frame", 0)
        .map_err(KaniObligationError::Stopped)?;
    let plan = match plan {
        Ok(plan) => plan,
        Err(refusal) => return Ok(Err(refusal)),
    };
    match require_renderable_invariants(context, request, &prepared) {
        Ok(()) => {}
        Err(StateFrameRefusal::TypeInvariant {
            reason: TypeInvariantRefusal::Budget { source },
            ..
        }) => return Err(KaniObligationError::Stopped(*source)),
        Err(refusal) => return Ok(Err(refusal)),
    }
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

#[implements("FR-015-AC-178")]
fn require_renderable_invariants(
    context: &mut GenerationContext<'_>,
    request: &StateFrameRequest<'_>,
    prepared: &Prepared<'_>,
) -> Result<(), StateFrameRefusal> {
    let scope = &prepared.shape.scope;
    let budget = &mut context.traversal();
    let refused = |reason| StateFrameRefusal::TypeInvariant {
        operation: scope.operation.clone(),
        reason,
    };
    let invariants = InvariantFacts::read(request.package, budget).map_err(refused)?;
    if invariants.is_empty() {
        return Ok(());
    }
    let wrong_selection = || StateFrameRefusal::RuleFunction {
        source: link_error(ResolveCode::WrongSelection, &scope.operation),
    };
    invariants
        .for_slot(&scope.object, TypeInvariantSlot::Receiver, None, budget)
        .map_err(refused)?;
    let locus = NativeJoinLocus {
        source: NativeJoinLocusSource::Package,
        form: "kani_frame_invariant_slots",
    };
    for binder in prepared.shape.parameters.iter().skip(1) {
        invariant::work(budget, locus, 1 + binder.path.len() as u128).map_err(refused)?;
        let ty = &prepared
            .graph
            .node(binder)
            .ok_or_else(wrong_selection)?
            .semantic_type;
        let target = match request.package.node_kind(ty) {
            Some(CheckedNodeKind::Model(ModelForm::RecordValueType | ModelForm::EventType)) => ty,
            Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Reference)) => {
                let members =
                    aggregate_members(request.package.term(ty)).ok_or_else(wrong_selection)?;
                let [member] = members else {
                    return Err(wrong_selection());
                };
                reference(member).ok_or_else(wrong_selection)?
            }
            _ => continue,
        };
        let parameter = request
            .package
            .parameter_declaration(binder)
            .map_err(|_| wrong_selection())?;
        let slot = if parameter.name.as_ref() == "result" {
            TypeInvariantSlot::Result
        } else {
            TypeInvariantSlot::Argument(parameter.name.to_string())
        };
        invariants
            .for_slot(target, slot, None, budget)
            .map_err(refused)?;
    }
    Ok(())
}

/// Classify one state-frame form without constructing generated harness source.
pub fn classify_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
) -> Result<(), StateFrameRefusal> {
    let prepared = prepare(request)?;
    plan_state_frame_role(request, role, &prepared).map(drop)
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
    prepared: &Prepared<'_>,
) -> Result<StateFramePlan, StateFrameRefusal> {
    prepared.validate_role(role)?;
    let fields = model_state_fields(request, &prepared.shape.scope.object)?;
    plan_prepared_state_frame_role(request, role, prepared, &fields)
}

fn plan_prepared_state_frame_role(
    request: &StateFrameRequest<'_>,
    role: StateFrameRole,
    prepared: &Prepared<'_>,
    fields: &[ModelStateField],
) -> Result<StateFramePlan, StateFrameRefusal> {
    match role {
        StateFrameRole::Contract => {
            let condition = prepared.condition.as_ref().map_err(Clone::clone)?;
            require_state_field(fields, &condition.field)?;
            require_bound(prepared, fields, condition)?;
            let (domains, unranged) = state_domains(fields);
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
                implementation: frame_implementation(request, prepared, fields)?,
            })
        }
        StateFrameRole::Frame => {
            let granted = prepared.grants.as_ref().map_err(Clone::clone)?;
            for field in granted {
                require_state_field(fields, field)?;
            }
            let checked = checked_fields(prepared, fields, granted)?;
            let (domains, unranged) = state_domains(fields);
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
                implementation: frame_implementation(request, prepared, fields)?,
            })
        }
    }
}

/// What both roles start from: the request validated, its clause lowered and its shape read, with
/// the frame and the condition each decoded once. A refusal of `prepare` is a ground common to
/// both roles; a refusal a role finds in `grants` or `condition` is that role's own.
struct Prepared<'a> {
    graph: ClauseGraphView<'a>,
    shape: ClauseShape,
    /// The frame's granted field names, or why the frame has no encoding.
    grants: Result<BTreeSet<String>, StateFrameRefusal>,
    /// The condition as one comparison, or why it is not one.
    condition: Result<Condition, StateFrameRefusal>,
}

impl Prepared<'_> {
    fn validate_role(&self, role: StateFrameRole) -> Result<(), StateFrameRefusal> {
        match role {
            StateFrameRole::Contract => self.condition.as_ref().map(|_| ()).map_err(Clone::clone),
            StateFrameRole::Frame => self.grants.as_ref().map(|_| ()).map_err(Clone::clone),
        }
    }
}

fn prepare<'g>(request: &StateFrameRequest<'g>) -> Result<Prepared<'g>, StateFrameRefusal> {
    let mut fields = None;
    match prepare_with_graph(
        request,
        ClauseGraphView::new(request.package),
        |object, owner, name| {
            let table = fields.get_or_insert_with(|| request.package.model_object_fields(object));
            Ok::<_, Infallible>(
                table
                    .as_ref()
                    .ok()
                    .and_then(|table| table.field(name))
                    .is_some_and(|field| field.declaring_node_id() == owner),
            )
        },
    ) {
        Ok(prepared) => prepared,
        Err(never) => match never {},
    }
}

fn prepare_with_graph<'g, E>(
    request: &StateFrameRequest<'g>,
    graph: ClauseGraphView<'g>,
    inherited_owner: impl FnMut(&CheckedNodeId, &CheckedNodeId, &str) -> Result<bool, E>,
) -> Result<Result<Prepared<'g>, StateFrameRefusal>, E> {
    if let Err(refusal) = validate_request(request) {
        return Ok(Err(refusal));
    }
    if crate::core::ir::frame::is_imported_operation_clause(request.package, request.clause) {
        return Ok(Err(StateFrameRefusal::ConditionNotSupported {
            at: request.clause.clone(),
        }));
    }
    let shape = match lower_clause(request).and_then(|_| ClauseShape::read(&graph, request.clause))
    {
        Ok(shape) => shape,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let grants = frame_grants(
        &shape.scope,
        graph.term(&shape.scope.frame),
        inherited_owner,
    )?;
    let condition = shape.condition(&graph, request.clause);
    // A node that does not decode is a ground of the clause itself, not of one harness, so it
    // refuses both roles. The frame is read first, as it always has been.
    for refusal in [grants.as_ref().err(), condition.as_ref().err()]
        .into_iter()
        .flatten()
    {
        if matches!(refusal, StateFrameRefusal::MalformedClause { .. }) {
            return Ok(Err(refusal.clone()));
        }
    }
    Ok(Ok(Prepared {
        graph,
        shape,
        grants,
        condition,
    }))
}

/// `field` must be a field of the bound model object.
fn require_state_field(fields: &[ModelStateField], field: &str) -> Result<(), StateFrameRefusal> {
    if fields.iter().any(|member| member.name == field) {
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
    fields: &[ModelStateField],
    implementation: &FrameImplementation,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let Prepared {
        shape, condition, ..
    } = prepared;
    let condition = condition.as_ref().map_err(Clone::clone)?;
    require_state_field(fields, &condition.field)?;
    require_bound(prepared, fields, condition)?;
    let (domains, unranged) = state_domains(fields);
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
    fields: &[ModelStateField],
    implementation: &FrameImplementation,
    obligation: &ObligationIdentity,
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let Prepared { shape, grants, .. } = prepared;
    let granted = grants.as_ref().map_err(Clone::clone)?;
    for field in granted {
        require_state_field(fields, field)?;
    }
    let checked = checked_fields(prepared, fields, granted)?;
    let (domains, unranged) = state_domains(fields);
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
    if !request.unwind.is_valid(MAX_OBLIGATION_UNWIND) {
        return Err(StateFrameRefusal::UnwindOutOfRange {
            unwind: request.unwind.explicit_bound().unwrap_or(0),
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
    FieldRange::from(member.member_type()).bounds(object, field)
}

#[derive(Clone, Copy)]
enum FieldRange {
    Integer(i128, i128),
    Other,
    Missing,
}

impl From<Option<&CheckedMemberType>> for FieldRange {
    fn from(member: Option<&CheckedMemberType>) -> Self {
        match member {
            Some(CheckedMemberType::IntRange { lower, upper }) => Self::Integer(*lower, *upper),
            Some(_) => Self::Other,
            None => Self::Missing,
        }
    }
}

impl From<Option<CheckedMemberTypeView<'_>>> for FieldRange {
    fn from(member: Option<CheckedMemberTypeView<'_>>) -> Self {
        match member {
            Some(CheckedMemberTypeView::IntRange { lower, upper }) => Self::Integer(lower, upper),
            Some(_) => Self::Other,
            None => Self::Missing,
        }
    }
}

impl FieldRange {
    fn bounds(
        self,
        object: &CheckedNodeId,
        field: &str,
    ) -> Result<(i64, i64), BoundNotResolvedCause> {
        use super::outcome::ModelMemberRangeReason;
        let reason = match self {
            Self::Integer(lower, upper) => match (i64::try_from(lower), i64::try_from(upper)) {
                (Ok(minimum), Ok(maximum)) => return Ok((minimum, maximum)),
                _ => ModelMemberRangeReason::EndpointOutsideI64 { lower, upper },
            },
            Self::Other => ModelMemberRangeReason::NonRangeType,
            Self::Missing => ModelMemberRangeReason::NoMemberType,
        };
        Err(BoundNotResolvedCause::ModelMemberNotI64Range {
            object: object.clone(),
            field: field.to_owned(),
            reason: Box::new(reason),
        })
    }

    fn i64_bounds(self) -> Option<(i64, i64)> {
        match self {
            Self::Integer(lower, upper) => {
                Some((i64::try_from(lower).ok()?, i64::try_from(upper).ok()?))
            }
            Self::Other | Self::Missing => None,
        }
    }
}

struct ModelStateField {
    name: String,
    declaring_node_id: CheckedNodeId,
    range: FieldRange,
}

fn signed_width_bounds(width: u32) -> (i64, i64) {
    if width >= 64 {
        (i64::MIN, i64::MAX)
    } else {
        let high_bit = 1_i64 << (width - 1);
        (-high_bit, high_bit - 1)
    }
}

fn effective_width_range(minimum: i64, maximum: i64, width: u32) -> Option<(i64, i64)> {
    let (cast_minimum, cast_maximum) = signed_width_bounds(width);
    let minimum = minimum.max(cast_minimum);
    let maximum = maximum.min(cast_maximum);
    (minimum <= maximum).then_some((minimum, maximum))
}

impl ModelStateField {
    fn new(
        name: &str,
        declaring_node_id: CheckedNodeId,
        range: FieldRange,
    ) -> Result<Self, StateFrameRefusal> {
        if !is_identifier(name) {
            return Err(StateFrameRefusal::InvalidField {
                name: name.to_owned(),
            });
        }
        Ok(Self {
            name: name.to_owned(),
            declaring_node_id,
            range,
        })
    }
}

fn state_domains(fields: &[ModelStateField]) -> (Vec<StateFieldDomain>, Vec<StateUnrangedField>) {
    let mut domains = Vec::new();
    let mut unranged = Vec::new();
    for field in fields {
        if let Some((minimum, maximum)) = field.range.i64_bounds() {
            domains.push(StateFieldDomain {
                field: field.name.clone(),
                minimum,
                maximum,
            });
        } else {
            unranged.push(StateUnrangedField {
                field: field.name.clone(),
                reason: StateUnrangedReason::TypeNotRange,
            });
        }
    }
    (domains, unranged)
}

fn model_fields_refusal(
    object: &CheckedNodeId,
    error: CheckedModelFieldsError,
) -> StateFrameRefusal {
    StateFrameRefusal::BoundNotResolved {
        field: "<bound-state>".to_owned(),
        cause: BoundNotResolvedCause::ModelFieldsUnavailable {
            object: object.clone(),
            error,
        },
    }
}

/// Read effects in frame order. Owner reads can stop the whole request on its caller's budget.
#[implements("FR-015-AC-80")]
fn frame_grants<E>(
    scope: &StateFrameScope,
    body: Option<&CheckedTerm>,
    mut inherited_owner: impl FnMut(&CheckedNodeId, &CheckedNodeId, &str) -> Result<bool, E>,
) -> Result<Result<BTreeSet<String>, StateFrameRefusal>, E> {
    let malformed = || StateFrameRefusal::MalformedClause {
        at: scope.frame.clone(),
    };
    let Some(CheckedTerm::Frame {
        modifies,
        creates,
        deletes,
        deletes_scoped,
    }) = body
    else {
        return Ok(Err(malformed()));
    };
    let unsupported = |effect| {
        Ok(Err(StateFrameRefusal::FrameEffectUnsupported {
            frame: scope.frame.clone(),
            effect,
        }))
    };
    if !creates.is_empty() {
        return unsupported(UnsupportedFrameEffect::Creates);
    }
    if !deletes.is_empty() || !deletes_scoped.is_empty() {
        return unsupported(UnsupportedFrameEffect::Deletes);
    }
    let mut granted = BTreeSet::new();
    for entry in modifies {
        // The single-object harness treats receiver and every-object field scopes alike.
        let CheckedFrameModification::Field {
            declaration, name, ..
        } = entry
        else {
            return unsupported(UnsupportedFrameEffect::Relationship);
        };
        // Same-view names follow the original path and are checked by require_state_field.
        if declaration != &scope.object && !inherited_owner(&scope.object, declaration, name)? {
            return unsupported(UnsupportedFrameEffect::ForeignField);
        }
        if !is_identifier(name) {
            return Ok(Err(malformed()));
        }
        granted.insert(name.to_string());
    }
    Ok(Ok(granted))
}

const FRAME_MODEL_FIELDS: &str = "read Kani state frame model fields";
const FRAME_OWNER: &str = "resolve Kani inherited frame owner";

/// Compare against the actual declaring node on the same ledger as the effective table read.
fn inherited_frame_owner(
    fields: &CheckedBorrowedModelObjectFields<'_>,
    name: &str,
    declaration: &CheckedNodeId,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<bool, KaniObligationError> {
    for field in fields.fields() {
        context
            .work(
                index,
                FRAME_OWNER,
                1 + name.len().min(field.name().len()) as u128,
            )
            .map_err(KaniObligationError::Stopped)?;
        if field.name() == name {
            return compare_checked_node_ids(
                declaration,
                field.declaring_node_id(),
                &mut context.traversal(),
                GenerationContext::locus(index, FRAME_OWNER),
            )
            .map(|order| order.is_eq())
            .map_err(|error| match error {
                CheckedNodeComparisonError::Budget(stop) => KaniObligationError::Stopped(stop),
                CheckedNodeComparisonError::Allocation { requested, .. } => {
                    KaniObligationError::CheckedSelectionAllocation { requested }
                }
            });
        }
    }
    Ok(false)
}

/// Read the bound model's state once, in its declared field order.
fn model_state_fields(
    request: &StateFrameRequest<'_>,
    object: &CheckedNodeId,
) -> Result<Vec<ModelStateField>, StateFrameRefusal> {
    let fields = request
        .package
        .model_object_fields(object)
        .map_err(|error| model_fields_refusal(object, error))?;
    fields
        .fields()
        .iter()
        .map(|field| {
            ModelStateField::new(
                field.name(),
                field.declaring_node_id().clone(),
                FieldRange::from(field.member_type()),
            )
        })
        .collect()
}

#[implements("FR-015-AC-177")]
fn read_model_fields<'p>(
    package: &'p CheckedPackageV2,
    object: &CheckedNodeId,
    context: &mut GenerationContext<'_>,
    index: usize,
    form: &'static str,
) -> Result<Result<CheckedBorrowedModelObjectFields<'p>, StateFrameRefusal>, KaniObligationError> {
    let locus = GenerationContext::locus(index, form);
    match package.model_object_fields_with_budget(object, &mut context.traversal(), locus) {
        Ok(fields) => Ok(Ok(fields)),
        Err(
            CheckedModelFieldReadError::Budget(stop)
            | CheckedModelFieldReadError::Compare(CheckedNodeComparisonError::Budget(stop)),
        ) => return Err(KaniObligationError::Stopped(stop)),
        Err(
            CheckedModelFieldReadError::Allocation { requested }
            | CheckedModelFieldReadError::Compare(CheckedNodeComparisonError::Allocation {
                requested,
                ..
            }),
        ) => return Err(KaniObligationError::CheckedSelectionAllocation { requested }),
        Err(CheckedModelFieldReadError::Object(error)) => {
            return Ok(Err(model_fields_refusal(object, error)));
        }
        Err(CheckedModelFieldReadError::Record(_)) => {
            return Ok(Err(model_fields_refusal(
                object,
                CheckedModelFieldsError::NotModelObjectType,
            )));
        }
    }
}

fn model_state_fields_with_context(
    fields: &CheckedBorrowedModelObjectFields<'_>,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Result<Vec<ModelStateField>, StateFrameRefusal>, KaniObligationError> {
    let form = FRAME_MODEL_FIELDS;
    let locus = GenerationContext::locus(index, form);
    let mut state = Vec::new();
    for field in fields.fields() {
        context
            .index_entry(
                index,
                form,
                CheckedTraversalFootprint {
                    logical_units: 1,
                    owned_bytes: (std::mem::size_of::<ModelStateField>() + field.name().len())
                        as u128,
                },
            )
            .map_err(KaniObligationError::Stopped)?;
        let member = field
            .member_type()
            .map(|member| member.read(&mut context.traversal(), locus))
            .transpose()
            .map_err(KaniObligationError::Stopped)?;
        match ModelStateField::new(
            field.name(),
            field.declaring_node_id().clone(),
            FieldRange::from(member),
        ) {
            Ok(field) => state.push(field),
            Err(refusal) => return Ok(Err(refusal)),
        }
    }
    Ok(Ok(state))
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
    fields: &[ModelStateField],
) -> Result<FrameImplementation, StateFrameRefusal> {
    let object = &prepared.shape.scope.object;
    let mut facts = RangeFacts::default();
    for field in fields {
        if let Some((lower, upper)) = field.range.i64_bounds() {
            facts
                .fields
                .insert(field.name.clone(), IntegerRange { lower, upper });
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
        .iter()
        .map(|member| {
            let name = &member.name;
            let field = resolved
                .fields
                .iter()
                .find(|field| &field.model_name == name)
                .ok_or_else(|| refuse(ResolveCode::InvalidField, name.clone()))?;
            let width = field
                .rust_width
                .ok_or_else(|| refuse(ResolveCode::InvalidField, name.clone()))?;
            // Existing state playback stores i64 draws. Narrow draws cover the whole
            // Rust field range, and a wider Rust field must have an admitted i64 range.
            if field.model_range.map_or(width > 64, |range| {
                let (minimum, maximum) = signed_width_bounds(width);
                range.upper < minimum || range.lower > maximum
            }) {
                return Err(refuse(ResolveCode::InvalidDomain, name.clone()));
            }
            Ok((
                name.clone(),
                FrameField {
                    model_name: name.clone(),
                    declaring_node_id: member.declaring_node_id.clone(),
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
    let effective_domains = domains
        .iter()
        .map(|domain| {
            let width = implementation
                .fields
                .iter()
                .find(|(model, _)| model == &domain.field)
                .map(|(_, rust)| rust.width)
                .ok_or_else(|| StateFrameRefusal::UnknownStateField {
                    field: domain.field.clone(),
                })?;
            let (minimum, maximum) = effective_width_range(domain.minimum, domain.maximum, width)
                .ok_or_else(|| StateFrameRefusal::RuleFunction {
                source: link_error(ResolveCode::InvalidDomain, &domain.field),
            })?;
            Ok(StateFieldDomain {
                field: domain.field.clone(),
                minimum,
                maximum,
            })
        })
        .collect::<Result<Vec<_>, StateFrameRefusal>>()?;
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
            operator: comparison.proof_key(),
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
    let frame_assumptions = effective_domains
        .iter()
        .map(|domain| {
            let field = implementation
                .fields
                .iter()
                .find(|(name, _)| name == &domain.field)
                .map(|(_, field)| field)
                .ok_or_else(|| StateFrameRefusal::UnknownStateField {
                    field: domain.field.clone(),
                })?;
            Ok(KaniAssumption::EffectiveRange {
                operation_identity: scope.operation.clone(),
                parameter_ordinal: None,
                declaring_node_id: Some(field.declaring_node_id.clone()),
                member_path: vec![domain.field.clone()],
                lower: domain.minimum,
                upper: domain.maximum,
            })
        })
        .collect::<Result<Vec<_>, StateFrameRefusal>>()?;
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
            assumptions: frame_assumptions.clone(),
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
        domains: effective_domains.clone(),
        assumption_list: KaniAssumptionList::Entries(frame_assumptions),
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

    fn checked_node_id(name: &str) -> CheckedNodeId {
        CheckedNodeId {
            package: "frame-test".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                name.into(),
            )],
            ordinal: 0,
        }
    }

    #[test]
    fn state_range_is_intersected_with_the_rust_cast_width() {
        assert_eq!(effective_width_range(-300, 300, 8), Some((-128, 127)));
        assert_eq!(effective_width_range(-100, 100, 8), Some((-100, 100)));
        assert_eq!(effective_width_range(200, 300, 8), None);
    }

    fn test_scope() -> StateFrameScope {
        let node = |name: &str| CheckedNodeId {
            package: "frame-test".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                name.into(),
            )],
            ordinal: 0,
        };
        StateFrameScope {
            operation: "deposit".into(),
            object: node("Account"),
            anchor: node("anchor"),
            frame: node("frame"),
        }
    }

    #[trace("TC-025")]
    #[test]
    fn selected_frame_field_owner_defers_absent_name_to_state_field_check() {
        let scope = test_scope();
        let body = CheckedTerm::Frame {
            modifies: vec![CheckedFrameModification::Field {
                declaration: scope.object.clone(),
                name: "ghost".into(),
                scope: filament_contract_model::CheckedFieldScope::Receiver,
            }],
            creates: vec![],
            deletes: vec![],
            deletes_scoped: vec![],
        };
        let grants = frame_grants::<Infallible>(&scope, Some(&body), |_, _, _| {
            panic!("selected-owner entries skip ancestor lookup")
        })
        .unwrap()
        .unwrap();
        assert_eq!(grants.len(), 1);
        assert_eq!(
            require_state_field(&[], grants.first().unwrap()),
            Err(StateFrameRefusal::UnknownStateField {
                field: "ghost".into()
            })
        );
    }

    #[trace("FR-015-AC-29", "TC-025")]
    #[test]
    fn frame_effect_refusal_follows_production_grant_order() {
        let scope = test_scope();
        let field = CheckedFrameModification::Field {
            declaration: scope.anchor.clone(),
            name: "balance".into(),
            scope: filament_contract_model::CheckedFieldScope::Receiver,
        };
        let relationship = CheckedFrameModification::Relationship {
            declaration: scope.anchor.clone(),
        };
        let cases = [
            (
                vec![field.clone(), relationship.clone()],
                vec![],
                vec![],
                UnsupportedFrameEffect::ForeignField,
                1,
            ),
            (
                vec![relationship.clone(), field.clone()],
                vec![],
                vec![],
                UnsupportedFrameEffect::Relationship,
                0,
            ),
            (
                vec![field.clone(), relationship.clone()],
                vec![scope.object.clone()],
                vec![scope.object.clone()],
                UnsupportedFrameEffect::Creates,
                0,
            ),
            (
                vec![field, relationship],
                vec![],
                vec![scope.object.clone()],
                UnsupportedFrameEffect::Deletes,
                0,
            ),
        ];
        for (modifies, creates, deletes, effect, expected_lookups) in cases {
            let body = CheckedTerm::Frame {
                modifies,
                creates,
                deletes,
                deletes_scoped: vec![],
            };
            let mut lookups = 0;
            let result = frame_grants::<Infallible>(&scope, Some(&body), |object, owner, name| {
                assert_eq!(
                    (object, owner, name),
                    (&scope.object, &scope.anchor, "balance")
                );
                lookups += 1;
                Ok(false)
            })
            .unwrap();
            assert_eq!(lookups, expected_lookups);
            assert_eq!(
                result,
                Err(StateFrameRefusal::FrameEffectUnsupported {
                    frame: scope.frame.clone(),
                    effect
                })
            );
        }
    }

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
                operator: "integer.lt",
                left_is_pre: true,
                message: postcondition_check_text("withdraw", "balance", StateComparison::Lt, true),
            },
        );
        assert!(pre_on_left.contains("i128::from(pre.balance) < i128::from(post.balance)"));
        assert!(!pre_on_left.contains("i128::from(post.balance) < i128::from(pre.balance)"));
        let post_on_left = render_test(
            "withdraw",
            FrameAssertion::Postcondition {
                field: "balance".to_owned(),
                operator: "integer.lt",
                left_is_pre: false,
                message: postcondition_check_text(
                    "withdraw",
                    "balance",
                    StateComparison::Lt,
                    false,
                ),
            },
        );
        assert!(post_on_left.contains("i128::from(post.balance) < i128::from(pre.balance)"));
        assert!(!post_on_left.contains("i128::from(pre.balance) < i128::from(post.balance)"));
    }

    fn render_test(operation: &str, assertion: FrameAssertion) -> String {
        try_render_test(operation, assertion).unwrap()
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn frame_declines_a_comparison_without_a_row() {
        assert!(
            try_render_test(
                "withdraw",
                FrameAssertion::Postcondition {
                    field: "balance".to_owned(),
                    operator: "integer.unproved",
                    left_is_pre: true,
                    message: "comparison".to_owned(),
                }
            )
            .is_err()
        );
    }

    fn try_render_test(
        operation: &str,
        assertion: FrameAssertion,
    ) -> Result<String, crate::kani::generate::outcome::UnsupportedObligation> {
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
                        model_name: name.to_owned(),
                        declaring_node_id: checked_node_id(name),
                        name: name.to_owned(),
                        width: 64,
                    })
                    .into(),
                assumptions: Vec::new(),
                assertion,
            },
            "the operation returns".to_owned(),
            1,
            KaniSolver::Cadical,
        )
        .unwrap();
        render_spec(&spec).map(|artifact| artifact.contents)
    }

    #[test]
    fn typed_frame_range_uses_checked_slot_and_the_draw_type_for_cast_bounds() {
        let declaring_node_id: CheckedNodeId = serde_json::from_value(serde_json::json!({
            "package": "frame-test",
            "path": ["model"],
            "ordinal": 1
        }))
        .expect("checked declaring node");
        let path = HarnessPath {
            module: ModuleSymbol::try_from("frame_test").unwrap(),
            harness: HarnessSymbol::try_from(HARNESS).unwrap(),
        };
        let spec = HarnessSpec::new_frame(
            path,
            FrameSpec {
                prefix: String::new(),
                state_path: "crate::State".to_owned(),
                subject_path: "crate::operate".to_owned(),
                state_fields: vec![FrameField {
                    model_name: "balance".to_owned(),
                    declaring_node_id: declaring_node_id.clone(),
                    name: "balance".to_owned(),
                    width: 8,
                }],
                assumptions: vec![KaniAssumption::EffectiveRange {
                    operation_identity: "deposit".to_owned(),
                    parameter_ordinal: None,
                    declaring_node_id: Some(declaring_node_id.clone()),
                    member_path: vec!["balance".to_owned()],
                    lower: -10,
                    upper: 10,
                }],
                assertion: FrameAssertion::Effects(vec![(
                    "balance".to_owned(),
                    "the operation left balance unchanged".to_owned(),
                )]),
            },
            "the operation returns".to_owned(),
            1,
            KaniSolver::Cadical,
        )
        .unwrap();
        let source = render_spec(&spec).unwrap().contents;
        assert!(source.contains("balance: kani::any::<i8>()"));
        assert!(source.contains(
            "i128::from(pre.balance) >= -10_i128 && i128::from(pre.balance) <= 10_i128"
        ));
        assert!(!source.contains("draw >= i64::from(i8::MIN)"));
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
                operator: "integer.ge",
                left_is_pre: false,
                message: postcondition_check_text(operation, "balance", StateComparison::Ge, false),
            },
        );
        syn::parse_file(&frame).expect("the frame harness parses");
        syn::parse_file(&postcondition).expect("the postcondition harness parses");
        // `"{}"` is the format string and the operation-bearing literal its argument.
        assert!(frame.contains("pre.audit)), \"{}\", \"operation `dep{osit}{}` changed"));
        assert!(postcondition.contains("\"{}\",\n            \"operation `dep{osit}{}`:"));
    }
}
