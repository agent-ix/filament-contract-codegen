//! Separate bounded Kani obligations with per-item backend negotiation (FR-015).
//!
//! Every requested item is accounted for before any harness bytes are exposed: each receives
//! exactly one [`ObligationRecord`] whose disposition is `supported`, `requires_bound`,
//! `unsupported` or `invalid_request` (Contract IR FR-036). One `invalid_request` rejects the
//! whole request and no harness is returned. Otherwise one harness is returned per supported
//! item and never one for any other disposition.
//!
//! Each supported item is one admitted claim lowered to one obligation. Symbolic inputs are
//! `kani::any()` values constrained by the IR domain. A CheckedPackage V2 scalar claim whose node this generator
//! successfully lowered and checked, and whose node's own catalogued `operation.identity`,
//! `operation.mode` and (for the one family with more than one catalogued law definition)
//! `operation.laws` all confirm the request item's own descriptor, is [`OperationProvenance::IrConfirmed`]
//! and -- for the `IntegerArithmetic` families this generator has a Kani renderer for
//! (`filament.op.integer.{add,sub,mul,negate}`) -- reaches a real Kani harness via
//! [`Outcome::LoweredScalar`]/`render_scalar`. Every other confirmed family is honestly refused as
//! [`UnsupportedObligation::OperationNotRendered`], never silently mis-rendered. A claim that
//! codegen generated but whose operation it did not confirm reports the request item's own
//! descriptor-derived identity as `CallerDeclared` and, unless a ground that does not depend on
//! the operation displaces that refusal -- an unsatisfiable bound it names or a mismatched
//! package, each of which precedes it, or a duplicate item, which overwrites it afterwards --
//! is refused here as
//! [`UnsupportedObligation::CallerDeclaredOperation`] with the domains the IR does carry. That is
//! the only case of [`OperationProvenance::CallerDeclared`] this generator refuses under
//! that name: `CallerDeclaredOperation` is constructed once, inside the `Generated` arm of
//! `classify_claim`, so a claim codegen refused outright is classified through the `Refused` arm
//! instead and never reaches it. A [`ObligationItem::StateFrame`] item is the arm that
//! does: one role of one `postcondition` `state_clause`, whose harness comes from
//! `generate_state_frame_role` and whose refusal becomes its record by
//! `state_frame_disposition`, each item settling on its own. A V2 scalar claim's graph node that is present but is neither the one
//! recognized `state`/`frame` pair nor `expression`-tagged (the only family this generator ever
//! lowers to a `Generated` claim) is refused as [`UnsupportedObligation::UnknownNodeKind`] rather
//! than accounted with a null contract role and no typed reason; a claim naming a `node_id`
//! absent from the graph entirely is refused the same way as [`InvalidObligationItem::UnknownNode`]
//! (see `refuse_unknown_node_kind`).
//!

// These admitted FSL fixtures exercise request-level lookup reuse in this Kani layer.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../tests/state_frame_support/model.rs"]
mod model;
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../tests/clause_admission_support/mod.rs"]
mod native_twin;

mod guard;

use super::clause::value;
use crate::kani::generate::graph::{
    graph_kind, lower_graph, refusal as graph_refusal, render_graph_with_context, GraphRefusal,
    LoweredGraph,
};
use filament_codegen_core::core::ir::traversal;
use filament_exact::Stop;
use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;

use filament_contract_model::{
    compare_checked_node_ids, ApplicationOperator, CheckedNodeComparisonError, CheckedNodeId,
    CheckedNodeTag, CheckedOccurrence, CheckedPackageV2, CheckedReferenceTraversalError,
    CheckedSemanticNodeV2, CheckedSourceMapEntry, CheckedTerm, ContractPackageV1, ContractSourceV1,
    StateClauseKind,
};

use fsl_package::ObligationIdentity;

use super::{
    checked_rule::{
        CheckedClauseInputs, CheckedInvariantInputs, CheckedRuleHarnessIndex, CheckedRuleInputs,
        CheckedRuleKind, CheckedRuleRecord, SelectedCheckedRule,
    },
    context::GenerationContext,
};

use crate::{
    core::contract_package::ContractDriverResultSelection,
    core::identity::HarnessSymbol,
    core::ir::clause::ClauseGraphView,
    core::naming::unique_names,
    core::requirement::{RequirementGuard, RequirementOccurrence},
    kani::census::{
        normalize_dependencies, ProofDependencyEdge, ProofDependencyKind, ProofDependencyRequest,
        ProofDependencyState,
    },
    kani::generate::clause::{
        lower as lower_v2_clause, render_clause_with_context as render_v2_clause_with_context,
        ClauseLoweringError, LoweredV2Clause,
    },
    kani::generate::collection::{
        collection_symbols_conflict, lower_collection_claim, lower_collection_operation,
        preconditions_by_anchor, render_collection_operation_with_context,
        render_collection_with_context, CollectionDomainRefusal, CollectionGraph,
        CollectionOperationLoweringError, LoweredCollectionClaim,
    },
    kani::generate::frame::{generate_state_frame_role_with_context, StateFrameRequest},
    kani::generate::outcome::{
        state_frame_disposition, CollectionUnsupportedReason, InvalidObligationItem,
        InvariantConstraintSelectionReason, InvariantOperationLinkReason, KaniObligationError,
        KaniObligationOutcome, KaniObligationRequest, ObligationDisposition, ObligationItem,
        ObligationRecord, ObligationSubject, StateFrameRefusal, StateFrameRole,
        UnsupportedObligation, MAX_OBLIGATION_ITEMS, MAX_OBLIGATION_UNWIND,
    },
    kani::generate::scalar::{
        derive_domain, lower_scalar_claim, render_scalar, scalar_stem, unsatisfiable,
        LoweredScalarClaim, ScalarLoweringRefusal,
    },
    kani::identity::{
        ObligationKind, ProofDependencySnapshot, StateFrameHarness, V2ClauseClaimField,
    },
    kani::tractability::{GenerationOptions, IntegerRoute, TractabilityDecider, TractabilityTable},
    oracle::checked_graph::CheckedGraph,
    oracle::claim::{ClaimDisposition, ClaimMap, UpstreamBlocker},
    oracle::scalar::{
        lower::operand_ranges, ExactScalarClaim, ExactScalarRefusal, OperationProvenance,
    },
};

/// One admitted scalar package's node and source lookups, shared by its request items.
/// A node's first graph entry and all source entries retain their original wire order.
struct ContractLookup<'a> {
    source: &'a CheckedPackageV2,
    package: &'a ContractPackageV1,
    graph: CheckedGraph<'a>,
    sources: BTreeMap<&'a CheckedNodeId, Vec<&'a CheckedSourceMapEntry>>,
    represented_nodes: BTreeMap<&'a CheckedNodeId, &'a CheckedNodeId>,
    original_nodes: BTreeMap<CheckedNodeId, Option<&'a CheckedNodeId>>,
}

impl<'a> ContractLookup<'a> {
    fn new(
        source: &'a CheckedPackageV2,
        package: &'a ContractPackageV1,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<Self, crate::oracle::checked_graph::CheckedGraphError> {
        let graph = CheckedGraph::new(package, bounds, storage)?;
        let mut sources = BTreeMap::<_, Vec<_>>::new();
        for entry in source.source_map() {
            sources.entry(&entry.node_id).or_default().push(entry);
        }
        let source_frame = fsl_package::wire_id::WireGraph::new(
            source
                .resolved_graph()
                .nodes
                .iter()
                .map(|node| &node.node_id),
            bounds,
            storage,
        )
        .map_err(|error| match error {
            fsl_package::wire_id::WireIdError::Stopped(stop) => {
                crate::oracle::checked_graph::CheckedGraphError::Stopped(stop)
            }
            _ => crate::oracle::checked_graph::CheckedGraphError::Refused,
        })?;
        let source_by_key = source_frame
            .keys()
            .iter()
            .cloned()
            .zip(
                source
                    .resolved_graph()
                    .nodes
                    .iter()
                    .map(|node| &node.node_id),
            )
            .collect::<BTreeMap<_, _>>();
        let output_keys = graph.node_keys();
        let mut represented_nodes = BTreeMap::new();
        let mut original_nodes = BTreeMap::new();
        for node in &package.wire().semantic_graph.nodes {
            if let Some(original) = output_keys
                .get(&node.node_id)
                .and_then(|key| source_by_key.get(key))
                .copied()
            {
                represented_nodes.insert(original, &node.node_id);
                original_nodes.insert(node.node_id.clone(), Some(original));
            }
        }
        Ok(Self {
            source,
            package,
            graph,
            sources,
            represented_nodes,
            original_nodes,
        })
    }

    fn admitted_node(&self, id: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        self.represented_nodes.get(id).copied()
    }

    fn original_node(&self, id: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        self.original_nodes.get(id).copied().flatten()
    }

    fn source_node(
        &self,
        id: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2<filament_contract_model::CheckedJson>> {
        self.node(self.admitted_node(id)?)
    }

    fn node(
        &self,
        id: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2<filament_contract_model::CheckedJson>> {
        self.graph.node(id)
    }

    fn occurrences(&self, id: &CheckedNodeId) -> Vec<CheckedSourceMapEntry> {
        self.sources.get(id).map_or_else(Vec::new, |entries| {
            entries.iter().map(|entry| (*entry).clone()).collect()
        })
    }

    fn source_occurrences(&self, id: &CheckedNodeId) -> Vec<CheckedSourceMapEntry> {
        self.occurrences(id)
    }
}

/// Request-local source occurrences and lazy package-bound clause and collection views.
/// Each borrowed package keeps its own retained graph and original source occurrence order.
struct CheckedLookup<'a> {
    package: &'a CheckedPackageV2,
    sources: BTreeMap<&'a CheckedNodeId, Vec<&'a CheckedSourceMapEntry>>,
    clause: Option<ClauseGraphView<'a>>,
    value_clause: Option<value::PackageLookup<'a>>,
    collection: Option<CollectionGraph<'a>>,
}

impl<'a> CheckedLookup<'a> {
    fn new(
        package: &'a CheckedPackageV2,
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<Self, KaniObligationError> {
        let mut sources = BTreeMap::<_, Vec<_>>::new();
        for entry in package.source_map() {
            index_entry(context, index, "index Kani source occurrence", 2)?;
            sources.entry(&entry.node_id).or_default().push(entry);
        }
        Ok(Self {
            package,
            sources,
            clause: None,
            value_clause: None,
            collection: None,
        })
    }

    fn clause(
        &mut self,
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<&ClauseGraphView<'a>, KaniObligationError> {
        let package = self.package;
        cached(&mut self.clause, || {
            ClauseGraphView::try_new(package, || {
                index_entry(context, index, "index Kani clause node", 2)
            })
        })
        .map(|view| &*view)
    }

    fn collection(
        &mut self,
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<&CollectionGraph<'a>, KaniObligationError> {
        let package = self.package;
        cached(&mut self.collection, || {
            CollectionGraph::try_new(package, |form| index_entry(context, index, form, 1))
        })
        .map(|graph| &*graph)
    }

    fn value_clause(
        &mut self,
        context: &mut GenerationContext,
        index: usize,
    ) -> Result<&value::PackageLookup<'a>, KaniObligationError> {
        let package = self.package;
        cached(&mut self.value_clause, || {
            value::PackageLookup::new(package, context, index).map_err(KaniObligationError::Stopped)
        })
        .map(|lookup| &*lookup)
    }

    fn occurrences(&self, id: &CheckedNodeId) -> Vec<CheckedSourceMapEntry> {
        self.sources.get(id).map_or_else(Vec::new, |entries| {
            entries.iter().map(|entry| (*entry).clone()).collect()
        })
    }
}

type CheckedLookups<'a> = BTreeMap<*const CheckedPackageV2, CheckedLookup<'a>>;

fn checked_lookup<'a, 'lookup>(
    lookups: &'lookup mut CheckedLookups<'a>,
    package: &'a CheckedPackageV2,
    context: &mut GenerationContext,
    index: usize,
) -> Result<&'lookup mut CheckedLookup<'a>, KaniObligationError> {
    use std::collections::btree_map::Entry;
    Ok(match lookups.entry(std::ptr::from_ref(package)) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(CheckedLookup::new(package, context, index)?),
    })
}

fn index_entry(
    context: &mut GenerationContext,
    index: usize,
    form: &'static str,
    logical_units: u128,
) -> Result<(), KaniObligationError> {
    context
        .index_entry(
            index,
            form,
            logical_units * std::mem::size_of::<(&CheckedNodeId, &CheckedTerm)>() as u128,
        )
        .map_err(KaniObligationError::Stopped)
}

// Admit the checked terms the family will read, including references owned by the
// package. The IR walker enforces the caller's bounds and admits retained storage.
fn admit_rule_terms(
    context: &mut GenerationContext,
    index: usize,
    form: &'static str,
    package: &CheckedPackageV2,
    root: &CheckedNodeId,
) -> Result<(), KaniObligationError> {
    let locus = GenerationContext::locus(index, form);
    let requested = std::mem::size_of::<&CheckedNodeId>();
    let reference_bytes = u64::try_from(requested)
        .map_err(|_| KaniObligationError::CheckedSelectionAllocation { requested })?;
    let mut pending = vec![(
        root,
        context
            .storage()
            .reserve(reference_bytes)
            .map_err(KaniObligationError::Stopped)?,
    )];
    let mut seen = BTreeSet::new();
    let mut seen_storage = Vec::new();
    while let Some((node, _pending_storage)) = pending.pop() {
        context
            .poll_cancellation(index, form)
            .map_err(KaniObligationError::Stopped)?;
        if !seen.insert(node) {
            continue;
        }
        seen_storage.push(
            context
                .storage()
                .reserve(reference_bytes)
                .map_err(KaniObligationError::Stopped)?,
        );
        let Some(term) = package.term(node) else {
            continue;
        };
        term.visit_reference_targets_bounded(context.bounds(), context.storage(), |target| {
            context.bounds().poll()?;
            let storage = context.storage().reserve(reference_bytes)?;
            pending.push((target, storage));
            Ok(())
        })
        .map_err(|error| match error {
            CheckedReferenceTraversalError::Budget(stop) => KaniObligationError::Stopped(stop),
            CheckedReferenceTraversalError::Allocation { requested } => {
                KaniObligationError::CheckedSelectionAllocation { requested }
            }
        })?;
    }
    Ok(())
}

fn structural_node_key(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    context: &GenerationContext,
) -> Result<Option<filament_exact::NodeKey>, KaniObligationError> {
    let Some(structural) = package.structural_key(node) else {
        return Ok(None);
    };
    match fsl_package::wire_id::structural_key(structural, context.bounds(), context.storage()) {
        Ok(key) => Ok(Some(key)),
        Err(fsl_package::wire_id::WireIdError::Stopped(stop)) => {
            Err(KaniObligationError::Stopped(stop))
        }
        Err(_) => Ok(None),
    }
}

/// Reuse admitted scalar graph lookups within one borrowed package instance. The cache key
/// keeps same-name packages with different locks or graphs separate.
#[derive(Default)]
pub struct ScalarFormLookups<'a> {
    checked:
        BTreeMap<*const CheckedPackageV2, BTreeMap<&'a CheckedNodeId, &'a CheckedSemanticNodeV2>>,
    contract: BTreeMap<(*const CheckedPackageV2, *const ContractPackageV1), ContractLookup<'a>>,
    value: BTreeMap<*const CheckedPackageV2, value::PackageLookup<'a>>,
}

impl<'a> ScalarFormLookups<'a> {
    /// Start with no checked graph or contract entries.
    pub fn new() -> Self {
        Self::default()
    }

    fn checked_node(
        &mut self,
        package: &'a CheckedPackageV2,
        node_id: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2> {
        self.checked
            .entry(std::ptr::from_ref(package))
            .or_insert_with(|| {
                let mut graph = BTreeMap::new();
                for node in &package.resolved_graph().nodes {
                    graph.entry(&node.node_id).or_insert(node);
                }
                graph
            })
            .get(node_id)
            .copied()
    }

    fn contract(
        &mut self,
        source: &'a CheckedPackageV2,
        package: &'a ContractPackageV1,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<&ContractLookup<'a>, crate::oracle::checked_graph::CheckedGraphError> {
        let key = (std::ptr::from_ref(source), std::ptr::from_ref(package));
        use std::collections::btree_map::Entry;
        Ok(match self.contract.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                entry.insert(ContractLookup::new(source, package, bounds, storage)?)
            }
        })
    }
}

/// The value in `slot`, built and stored first when the slot is empty. A failed build leaves the
/// slot empty.
fn cached<T, E>(slot: &mut Option<T>, build: impl FnOnce() -> Result<T, E>) -> Result<&mut T, E> {
    let value = match slot.take() {
        Some(value) => value,
        None => build()?,
    };
    Ok(slot.insert(value))
}

/// Negotiates every item and, when no item is invalid, emits one harness per supported item.
// Implements: FR-015
pub fn negotiate_kani_obligations(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    negotiate_integer_policy(
        context,
        request,
        IntegerRoute::General,
        &TractabilityTable::empty(),
    )
}

/// [`negotiate_kani_obligations`] or [`negotiate_kani_native_obligations`] (per `route`) with the generation request's options: the measured table
/// named by `tractability_table` decides which V2 clauses are refused as not tractable
/// (FR-056). A named table that does not load fails the request and generates nothing.
// Implements: FR-056
pub fn negotiate_kani_obligations_with_options(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
    options: &GenerationOptions,
    route: IntegerRoute,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    let table = options
        .load_table()
        .map_err(KaniObligationError::TractabilityTable)?;
    negotiate_kani_obligations_with_decider(context, request, &table, route)
}

/// [`negotiate_kani_obligations_with_options`] with the decider given directly (FR-056-AC-1): any
/// implementation of the one [`TractabilityDecider`] interface decides which V2 clauses are
/// refused on `route`, and receives that route in its clause features (FR-056-AC-2).
// Implements: FR-056
pub fn negotiate_kani_obligations_with_decider(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
    decider: &dyn TractabilityDecider,
    route: IntegerRoute,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    negotiate_integer_policy(context, request, route, decider)
}

/// Negotiate checked integer claims through the exact kernel's admitted native route.
///
/// A capacity failure stays a typed unsupported disposition with the source
/// identity and complete operand intervals; it never narrows symbolic inputs.
pub fn negotiate_kani_native_obligations(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    negotiate_integer_policy(
        context,
        request,
        IntegerRoute::Native,
        &TractabilityTable::empty(),
    )
}

fn negotiate_integer_policy(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    validate_request(request)?;
    let native = route == IntegerRoute::Native;
    let mut scalar_lookups = BTreeMap::new();
    let mut checked_lookups = BTreeMap::new();
    let mut states = request
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            context
                .poll_cancellation(index, "classify Kani obligation")
                .map_err(KaniObligationError::Stopped)?;
            classify(
                item,
                request,
                &mut scalar_lookups,
                &mut checked_lookups,
                route,
                decider,
                context,
                index,
            )
        })
        .collect::<Result<Vec<_>, KaniObligationError>>()?;
    if native {
        for (index, (item, state)) in request.items.iter().zip(&mut states).enumerate() {
            if let Outcome::LoweredScalar(lowered) = &mut state.outcome {
                if let Err(reason) = lowered.select_native_integer() {
                    state.outcome = Outcome::Unsupported(reason);
                }
            }
            if let (Some((package, _)), Outcome::LoweredV2Clause(lowered)) =
                (clause_selection(item), &mut state.outcome)
            {
                let view = checked_lookup(&mut checked_lookups, package, context, index)?
                    .clause(context, index)?;
                if let Err(reason) =
                    lowered.select_native_integer(view, context.bounds(), context.storage())
                {
                    state.outcome = match reason {
                        ClauseLoweringError::Refused(reason) => Outcome::Unsupported(reason),
                        ClauseLoweringError::RequiresBound(bound) => Outcome::RequiresBound(bound),
                        ClauseLoweringError::Stopped(stop) => {
                            return Err(KaniObligationError::Stopped(stop));
                        }
                    };
                }
            }
        }
    }
    reject_duplicates_and_mixtures(&mut states);
    reject_v2_clause_module_symbol_collisions(&mut states);
    refuse_unrendered_postcondition_siblings(context, request, &mut states)?;
    assign_names(request.items, &mut states);
    let rejected = states.iter().any(|state| state.outcome.is_invalid());
    let mut records = Vec::with_capacity(states.len());
    let mut scalar_harnesses = Vec::new();
    let mut state_frame_harnesses = Vec::new();
    let mut collection_harnesses: Vec<crate::kani::identity::KaniCollectionObligationHarness> =
        Vec::new();
    let mut graph_harnesses: Vec<crate::kani::identity::KaniGraphObligationHarness> = Vec::new();
    let mut v2_clause_harnesses = Vec::new();
    let mut constrained_harnesses = Vec::new();
    let mut scalar_source_authorities = BTreeMap::new();
    for (index, state) in states.into_iter().enumerate() {
        context
            .poll_cancellation(index, "settle Kani obligation")
            .map_err(KaniObligationError::Stopped)?;
        let mut checked_harness = None;
        let disposition = if rejected {
            state
                .outcome
                .disposition_without_harness(context, index, request)?
        } else {
            match state.outcome {
                Outcome::LoweredConstrained(lowered) => {
                    match super::constrained::render(&lowered) {
                        Ok(harness) => {
                            constrained_harnesses.push(harness);
                            supported_without_harness("search")
                        }
                        Err(reason) => ObligationDisposition::Unsupported { reason },
                    }
                }
                Outcome::LoweredScalar(lowered) => match render_scalar(request, &lowered) {
                    Ok(mut harness) => {
                        if let ObligationItem::ScalarClaim { source, .. } = request.items[index] {
                            let authority = scalar_source_authorities
                                .entry(std::ptr::from_ref(source))
                                .or_insert_with(|| std::sync::Arc::new(source.clone()));
                            harness.bind_scalar_replay_body(
                                lowered.replay_body(source),
                                std::sync::Arc::clone(authority),
                            );
                        }
                        let symbol = harness.identity.harness_symbol.clone();
                        scalar_harnesses.push(harness);
                        ObligationDisposition::Supported {
                            harness_symbol: symbol,
                        }
                    }
                    Err(reason) => ObligationDisposition::Unsupported { reason },
                },
                outcome @ (Outcome::LoweredV2Clause(_)
                | Outcome::LoweredValueClause(_)
                | Outcome::CheckedValueProgram) => {
                    match outcome.render_clause(context, index, request)? {
                        Ok(harness) => {
                            let symbol = harness.identity.harness_symbol.clone();
                            checked_harness =
                                Some(CheckedRuleHarnessIndex::Clause(v2_clause_harnesses.len()));
                            v2_clause_harnesses.push(harness);
                            ObligationDisposition::Supported {
                                harness_symbol: symbol,
                            }
                        }
                        Err(reason) => ObligationDisposition::Unsupported { reason },
                    }
                }
                Outcome::LoweredInvariant(lowered) => {
                    let start = v2_clause_harnesses.len();
                    let mut rendered = Vec::with_capacity(lowered.len());
                    let mut refusal = None;
                    for clause in &lowered {
                        match render_v2_clause_with_context(context, index, request, clause)? {
                            Ok(harness) => rendered.push(harness),
                            Err(reason) => {
                                refusal = Some(reason);
                                break;
                            }
                        }
                    }
                    if let Some(reason) = refusal {
                        ObligationDisposition::Unsupported { reason }
                    } else if rendered.is_empty() {
                        ObligationDisposition::Unsupported {
                            reason: UnsupportedObligation::RenderFailed,
                        }
                    } else {
                        let harness_symbols = rendered
                            .iter()
                            .map(|harness| harness.identity.harness_symbol.clone())
                            .collect();
                        let end = start + rendered.len();
                        v2_clause_harnesses.extend(rendered);
                        checked_harness =
                            Some(CheckedRuleHarnessIndex::InvariantClauses { start, end });
                        ObligationDisposition::SupportedInvariant { harness_symbols }
                    }
                }
                Outcome::LoweredGraph(lowered) => {
                    match render_graph_with_context(context, index, request, &lowered)? {
                        Ok(harness) => {
                            let collides = graph_harnesses.iter().any(|existing| {
                                existing.identity.module_symbol == harness.identity.module_symbol
                                    && existing.identity.harness_symbol
                                        == harness.identity.harness_symbol
                            });
                            if collides {
                                ObligationDisposition::Unsupported {
                                reason: graph_refusal(
                                    &harness.identity.clause_id,
                                    &harness.identity.occurrence,
                                    &harness.identity.argument_path,
                                    crate::kani::generate::outcome::GraphUnsupportedReason::HarnessSymbolCollision,
                                ),
                            }
                            } else {
                                let symbol = harness.identity.harness_symbol.clone();
                                checked_harness =
                                    Some(CheckedRuleHarnessIndex::Graph(graph_harnesses.len()));
                                graph_harnesses.push(harness);
                                ObligationDisposition::Supported {
                                    harness_symbol: symbol,
                                }
                            }
                        }
                        Err(reason) => ObligationDisposition::Unsupported { reason },
                    }
                }
                Outcome::LoweredCollectionOperation(lowered) => {
                    match render_collection_operation_with_context(
                        context, index, request, &lowered,
                    )? {
                        Ok(harness) => {
                            let collides = v2_clause_harnesses.iter().any(|existing| {
                                collection_symbols_conflict(
                                    existing.identity.module_symbol.as_str(),
                                    existing.identity.harness_symbol.as_str(),
                                    &existing.identity,
                                    harness.identity.module_symbol.as_str(),
                                    harness.identity.harness_symbol.as_str(),
                                    &harness.identity,
                                )
                            }) || collection_harnesses.iter().any(|existing| {
                                existing.identity.module_symbol == harness.identity.module_symbol
                                    && existing.identity.harness_symbol
                                        == harness.identity.harness_symbol
                            });
                            if collides {
                                ObligationDisposition::Unsupported {
                                    reason: UnsupportedObligation::CollectionClaimNotRendered {
                                        node_id: harness.identity.clause.clone(),
                                        reason: CollectionUnsupportedReason::HarnessSymbolCollision,
                                    },
                                }
                            } else {
                                let symbol = harness.identity.harness_symbol.clone();
                                checked_harness =
                                    Some(CheckedRuleHarnessIndex::CollectionOperation(
                                        v2_clause_harnesses.len(),
                                    ));
                                v2_clause_harnesses.push(harness);
                                ObligationDisposition::Supported {
                                    harness_symbol: symbol,
                                }
                            }
                        }
                        Err(reason) => ObligationDisposition::Unsupported { reason },
                    }
                }
                Outcome::LoweredCollection(lowered) => {
                    match render_collection_with_context(context, index, request, &lowered)? {
                        Ok(harness) => {
                            let collides = collection_harnesses.iter().any(|existing| {
                                collection_symbols_conflict(
                                    existing.identity.module_symbol.as_str(),
                                    existing.identity.harness_symbol.as_str(),
                                    &existing.identity,
                                    harness.identity.module_symbol.as_str(),
                                    harness.identity.harness_symbol.as_str(),
                                    &harness.identity,
                                )
                            }) || v2_clause_harnesses.iter().any(|existing| {
                                existing.identity.module_symbol == harness.identity.module_symbol
                                    && existing.identity.harness_symbol
                                        == harness.identity.harness_symbol
                            });
                            if collides {
                                ObligationDisposition::Unsupported {
                                    reason: UnsupportedObligation::CollectionClaimNotRendered {
                                        node_id: harness.identity.quantifier_id.clone(),
                                        reason: CollectionUnsupportedReason::HarnessSymbolCollision,
                                    },
                                }
                            } else {
                                let symbol = harness.identity.harness_symbol.clone();
                                checked_harness = Some(CheckedRuleHarnessIndex::Collection(
                                    collection_harnesses.len(),
                                ));
                                collection_harnesses.push(harness);
                                ObligationDisposition::Supported {
                                    harness_symbol: symbol,
                                }
                            }
                        }
                        Err(reason) => ObligationDisposition::Unsupported { reason },
                    }
                }
                Outcome::StateFrame(harness) => {
                    let symbol = harness.identity.harness_symbol.clone();
                    checked_harness =
                        Some(CheckedRuleHarnessIndex::Frame(state_frame_harnesses.len()));
                    state_frame_harnesses.push(*harness);
                    ObligationDisposition::Supported {
                        harness_symbol: symbol,
                    }
                }
                other => other.disposition_without_harness(context, index, request)?,
            }
        };
        records.push(ObligationRecord {
            request_index: index,
            kind: state.kind,
            subject: state.subject,
            checked_rule: checked_rule_record(request.items[index], checked_harness),
            disposition,
        });
    }
    context
        .poll_cancellation(request.items.len() - 1, "finish Kani generation")
        .map_err(KaniObligationError::Stopped)?;
    Ok(if rejected {
        KaniObligationOutcome::Rejected { records }
    } else {
        KaniObligationOutcome::Emitted {
            records,
            scalar_harnesses,
            state_frame_harnesses,
            collection_harnesses,
            graph_harnesses,
            v2_clause_harnesses,
            constrained_harnesses,
        }
    })
}

fn checked_rule_record(
    item: ObligationItem<'_>,
    harness: Option<CheckedRuleHarnessIndex>,
) -> Option<CheckedRuleRecord> {
    let rule = match item {
        ObligationItem::CheckedRule(rule) | ObligationItem::BoundCheckedRule { rule, .. } => rule,
        _ => return None,
    };
    Some(CheckedRuleRecord {
        package: ContractSourceV1 {
            name: rule.package.name().into(),
            lock: rule.package.lock().clone(),
        },
        name: rule.name.to_owned(),
        occurrence: rule.occurrence.clone(),
        kind: rule.kind,
        harness,
    })
}

fn clause_selection<'a>(
    item: &ObligationItem<'a>,
) -> Option<(&'a CheckedPackageV2, &'a CheckedNodeId)> {
    match *item {
        ObligationItem::V2Clause {
            package, clause, ..
        } => Some((package, clause)),
        ObligationItem::BoundCheckedRule {
            rule,
            inputs:
                CheckedRuleInputs::Condition(_)
                | CheckedRuleInputs::Invariant(_)
                | CheckedRuleInputs::Record(_)
                | CheckedRuleInputs::CollectionOperation(_),
        } => Some((rule.package, &rule.occurrence.node_id)),
        _ => None,
    }
}

pub(in crate::kani::generate) fn same_anchor_preconditions(
    package: &CheckedPackageV2,
    postcondition: &CheckedNodeId,
) -> Vec<CheckedNodeId> {
    let Some(CheckedTerm::Application { arguments, .. }) = package.term(postcondition) else {
        return Vec::new();
    };
    let Some(CheckedTerm::Reference { target: anchor }) = arguments.get(1) else {
        return Vec::new();
    };
    preconditions_by_anchor(package)
        .get(anchor)
        .into_iter()
        .flatten()
        .map(|node| node.node_id.clone())
        .collect()
}

fn refuse_unrendered_postcondition_siblings(
    context: &mut GenerationContext,
    request: &KaniObligationRequest<'_>,
    states: &mut [ItemState],
) -> Result<(), KaniObligationError> {
    let mut refusals = Vec::new();
    for (index, (item, state)) in request.items.iter().zip(states.iter()).enumerate() {
        let Some((package, clause)) = clause_selection(item) else {
            continue;
        };
        if state.kind != Some(ObligationKind::Postcondition) {
            continue;
        }
        let (scalar, renders_requires) = match &state.outcome {
            Outcome::LoweredV2Clause(lowered) => (true, lowered.renders_requires()),
            Outcome::LoweredCollectionOperation(_) => (false, false),
            _ => continue,
        };
        context
            .poll_cancellation(index, "read Kani sibling preconditions")
            .map_err(KaniObligationError::Stopped)?;
        let mut missing = None;
        let mut unsupported = None;
        let mut requires_not_rendered = None;
        for sibling in same_anchor_preconditions(package, clause) {
            let sibling_index = request.items.iter().position(|candidate| {
                clause_selection(candidate)
                    .is_some_and(|(other, node)| std::ptr::eq(package, other) && node == &sibling)
            });
            match sibling_index {
                None => {
                    missing.get_or_insert(sibling);
                }
                Some(sibling_index) => {
                    let supported = match &states[sibling_index].outcome {
                        Outcome::LoweredV2Clause(lowered) => {
                            render_v2_clause_with_context(context, sibling_index, request, lowered)?
                                .is_ok()
                        }
                        Outcome::LoweredCollectionOperation(lowered) => {
                            render_collection_operation_with_context(
                                context,
                                sibling_index,
                                request,
                                lowered,
                            )?
                            .is_ok()
                        }
                        _ => false,
                    };
                    if !supported {
                        unsupported.get_or_insert(sibling);
                    } else if scalar && !renders_requires {
                        requires_not_rendered.get_or_insert(sibling);
                    }
                }
            }
        }
        let reason = if let Some(precondition) = missing {
            if scalar {
                UnsupportedObligation::V2ClauseMissingSiblingPrecondition {
                    node_id: (*clause).clone(),
                    precondition,
                }
            } else {
                UnsupportedObligation::CollectionClaimNotRendered {
                    node_id: (*clause).clone(),
                    reason: CollectionUnsupportedReason::MissingSiblingPrecondition {
                        precondition,
                    },
                }
            }
        } else if let Some(precondition) = unsupported {
            if scalar {
                UnsupportedObligation::V2ClauseUnsupportedSiblingPrecondition {
                    node_id: (*clause).clone(),
                    precondition,
                }
            } else {
                UnsupportedObligation::CollectionClaimNotRendered {
                    node_id: (*clause).clone(),
                    reason: CollectionUnsupportedReason::UnsupportedSiblingPrecondition {
                        precondition,
                    },
                }
            }
        } else if let Some(precondition) = requires_not_rendered {
            UnsupportedObligation::V2ClauseSiblingRequiresNotRendered {
                node_id: (*clause).clone(),
                precondition,
            }
        } else {
            continue;
        };
        refusals.push((index, reason));
    }
    for (index, reason) in refusals {
        states[index].outcome = Outcome::Unsupported(reason);
    }
    Ok(())
}

fn validate_request(request: &KaniObligationRequest<'_>) -> Result<(), KaniObligationError> {
    if request.items.is_empty() {
        return Err(KaniObligationError::EmptyRequest);
    }
    if request.items.len() > MAX_OBLIGATION_ITEMS {
        return Err(KaniObligationError::TooManyItems {
            count: request.items.len(),
        });
    }
    if !request.unwind.is_valid(MAX_OBLIGATION_UNWIND) {
        return Err(KaniObligationError::InvalidUnwind {
            unwind: request.unwind.explicit_bound().unwrap_or(0),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Negotiation
// ---------------------------------------------------------------------------

struct ItemState {
    kind: Option<ObligationKind>,
    subject: ObligationSubject,
    identity: Option<ItemIdentity>,
    outcome: Outcome,
}

/// Refuse every item in a request whose shortened clause module symbol aliases a distinct full
/// identity. This census runs after lowering and before any V2 clause is rendered or returned.
fn reject_v2_clause_module_symbol_collisions(states: &mut [ItemState]) {
    let candidates: Vec<_> = states
        .iter()
        .enumerate()
        .flat_map(|(state_index, state)| {
            let clauses: &[LoweredV2Clause] = match &state.outcome {
                Outcome::LoweredV2Clause(clause) => std::slice::from_ref(clause.as_ref()),
                Outcome::LoweredInvariant(clauses) => clauses,
                _ => &[],
            };
            clauses.iter().map(move |clause| {
                (
                    state_index,
                    clause.module_symbol.clone(),
                    clause.module_identity.clone(),
                    clause.node_id.clone(),
                )
            })
        })
        .collect();
    let mut refused = BTreeMap::<usize, CheckedNodeId>::new();
    for right in 0..candidates.len() {
        for left in 0..right {
            let (left_index, left_symbol, left_identity, left_node) = &candidates[left];
            let (right_index, right_symbol, right_identity, right_node) = &candidates[right];
            if super::clause::v2_clause_module_symbol_collision(
                left_symbol,
                left_identity,
                right_symbol,
                right_identity,
            ) {
                refused
                    .entry(*left_index)
                    .or_insert_with(|| left_node.clone());
                refused
                    .entry(*right_index)
                    .or_insert_with(|| right_node.clone());
            }
        }
    }
    for (index, node_id) in refused {
        states[index].outcome =
            Outcome::Unsupported(UnsupportedObligation::V2ClauseHarnessSymbolCollision { node_id });
    }
}

#[derive(Clone, Eq, PartialEq)]
enum ItemIdentity {
    ConstrainedMethod {
        module_symbol: String,
    },
    Node {
        package: ContractSourceV1,
        node: CheckedNodeId,
        result_selection: ContractDriverResultSelection,
    },
    /// One role of one state clause. `DuplicateItem` spans this arm and one role only.
    StateFrame {
        package: ContractSourceV1,
        clause: CheckedNodeId,
        role: StateFrameRole,
    },
    Collection {
        package: ContractSourceV1,
        function: CheckedNodeId,
        quantifier: CheckedNodeId,
    },
    Graph {
        package: ContractSourceV1,
        clause: CheckedNodeId,
        occurrence: CheckedOccurrence,
        path: Vec<usize>,
    },
    V2Clause {
        package: ContractSourceV1,
        occurrence: RequirementOccurrence,
        selected_constraint: Option<(CheckedNodeId, CheckedOccurrence)>,
    },
}

enum Outcome {
    LoweredConstrained(Box<super::constrained::LoweredConstrainedMethod>),
    LoweredScalar(Box<LoweredScalarClaim>),
    LoweredCollection(Box<LoweredCollectionClaim>),
    LoweredCollectionOperation(Box<LoweredCollectionClaim>),
    LoweredGraph(Box<LoweredGraph>),
    LoweredV2Clause(Box<LoweredV2Clause>),
    /// One retained invariant item that fans out to one harness per checked operation.
    LoweredInvariant(Vec<LoweredV2Clause>),
    LoweredValueClause(Box<value::LoweredValueClause>),
    /// The same value-clause member will be rendered from its original checked program.
    CheckedValueProgram,
    /// A `StateFrame` item that yielded its harness.
    StateFrame(Box<StateFrameHarness>),
    /// A `StateFrame` item the engine refused. The refusal is held, not its record, so the item
    /// cannot be `supported`; `state_frame_disposition` maps it where the record is built.
    StateFrameRefused(StateFrameRefusal),
    RequiresBound(CheckedNodeId),
    Unsupported(UnsupportedObligation),
    Invalid(InvalidObligationItem),
}

impl Outcome {
    fn render_clause(
        self,
        context: &mut GenerationContext,
        index: usize,
        request: &KaniObligationRequest<'_>,
    ) -> Result<
        Result<crate::kani::identity::KaniV2ClauseObligationHarness, UnsupportedObligation>,
        KaniObligationError,
    > {
        match self {
            Self::LoweredV2Clause(lowered) => {
                render_v2_clause_with_context(context, index, request, &lowered)
            }
            Self::LoweredValueClause(lowered) => {
                value::render_with_context(context, index, request, &lowered)
            }
            Self::CheckedValueProgram => value::render_checked_program(context, index, request),
            _ => Ok(Err(UnsupportedObligation::RenderFailed)),
        }
    }

    /// Whether this item rejects the whole request.
    fn is_invalid(&self) -> bool {
        match self {
            Self::Invalid(_) => true,
            Self::StateFrameRefused(refusal) => matches!(
                state_frame_disposition(refusal.clone()),
                ObligationDisposition::InvalidRequest { .. }
            ),
            Self::LoweredConstrained(_)
            | Self::LoweredScalar(_)
            | Self::LoweredCollection(_)
            | Self::LoweredCollectionOperation(_)
            | Self::LoweredGraph(_)
            | Self::LoweredV2Clause(_)
            | Self::LoweredInvariant(_)
            | Self::LoweredValueClause(_)
            | Self::CheckedValueProgram
            | Self::StateFrame(_)
            | Self::RequiresBound(_)
            | Self::Unsupported(_) => false,
        }
    }

    fn disposition_without_harness(
        self,
        context: &mut GenerationContext,
        index: usize,
        request: &KaniObligationRequest<'_>,
    ) -> Result<ObligationDisposition, KaniObligationError> {
        Ok(match self {
            Self::LoweredConstrained(_) => supported_without_harness("search"),
            // A lowered item in a rejected request is accounted but not emitted.
            Self::LoweredScalar(lowered) => supported_without_harness(&lowered.harness_symbol),
            Self::LoweredCollection(lowered) => {
                match render_collection_with_context(context, index, request, &lowered)? {
                    Ok(harness) => {
                        supported_without_harness(harness.identity.harness_symbol.as_str())
                    }
                    Err(reason) => ObligationDisposition::Unsupported { reason },
                }
            }
            Self::LoweredCollectionOperation(lowered) => {
                match render_collection_operation_with_context(context, index, request, &lowered)? {
                    Ok(harness) => {
                        supported_without_harness(harness.identity.harness_symbol.as_str())
                    }
                    Err(reason) => ObligationDisposition::Unsupported { reason },
                }
            }
            Self::LoweredGraph(lowered) => {
                match render_graph_with_context(context, index, request, &lowered)? {
                    Ok(harness) => {
                        supported_without_harness(harness.identity.harness_symbol.as_str())
                    }
                    Err(reason) => ObligationDisposition::Unsupported { reason },
                }
            }
            outcome @ (Self::LoweredV2Clause(_)
            | Self::LoweredValueClause(_)
            | Self::CheckedValueProgram) => {
                match outcome.render_clause(context, index, request)? {
                    Ok(harness) => {
                        supported_without_harness(harness.identity.harness_symbol.as_str())
                    }
                    Err(reason) => ObligationDisposition::Unsupported { reason },
                }
            }
            Self::LoweredInvariant(lowered) => {
                if lowered.is_empty() {
                    return Ok(ObligationDisposition::Unsupported {
                        reason: UnsupportedObligation::RenderFailed,
                    });
                }
                let mut symbols = Vec::new();
                for clause in lowered {
                    match render_v2_clause_with_context(context, index, request, &clause)? {
                        Ok(harness) => symbols.push(harness.identity.harness_symbol),
                        Err(reason) => return Ok(ObligationDisposition::Unsupported { reason }),
                    }
                }
                ObligationDisposition::SupportedInvariant {
                    harness_symbols: symbols,
                }
            }
            Self::StateFrame(harness) => ObligationDisposition::Supported {
                harness_symbol: harness.identity.harness_symbol,
            },
            Self::StateFrameRefused(refusal) => state_frame_disposition(refusal),
            Self::RequiresBound(unbounded_type) => {
                ObligationDisposition::RequiresBound { unbounded_type }
            }
            Self::Unsupported(reason) => ObligationDisposition::Unsupported { reason },
            Self::Invalid(reason) => ObligationDisposition::InvalidRequest { reason },
        })
    }
}

/// The disposition of a lowered item whose request was rejected: accounted, not emitted.
fn supported_without_harness(harness: &str) -> ObligationDisposition {
    match HarnessSymbol::try_from(harness) {
        Ok(harness_symbol) => ObligationDisposition::Supported { harness_symbol },
        Err(error) => ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::InvalidGeneratedSyntax {
                error: error.to_string(),
            },
        },
    }
}

/// Classifies one request item. Its generated names are its readable stems until
/// [`assign_names`] settles them across the request.
fn classify<'a>(
    item: &ObligationItem<'a>,
    request: &KaniObligationRequest<'_>,
    scalar_lookups: &mut BTreeMap<
        (*const CheckedPackageV2, *const ContractPackageV1),
        ContractLookup<'a>,
    >,
    checked_lookups: &mut CheckedLookups<'a>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let native = route == IntegerRoute::Native;
    let KaniObligationRequest {
        ceilings, unwind, ..
    } = *request;
    Ok(match *item {
        ObligationItem::CheckedRule(rule) => return Ok(refuse_checked_rule(rule)),
        ObligationItem::BoundCheckedRule { rule, inputs } => {
            return dispatch_checked_rule(
                rule,
                inputs,
                request,
                checked_lookups,
                route,
                decider,
                context,
                index,
            );
        }
        ObligationItem::ConstrainedMethod { request: method } => {
            let lookup = checked_lookup(checked_lookups, method.safety.package, context, index)?;
            let source_map = lookup.occurrences(method.safety.clause);
            let (identity, outcome) = match super::constrained::lower_with_budget(
                method,
                ceilings,
                unwind,
                native,
                lookup.clause(context, index)?,
                context.bounds(),
                context.storage(),
            ) {
                Ok(lowered) => (
                    Some(ItemIdentity::ConstrainedMethod {
                        module_symbol: lowered.identity.module_symbol.clone(),
                    }),
                    Outcome::LoweredConstrained(Box::new(lowered)),
                ),
                Err(super::constrained::ConstrainedLoweringError::Stopped(stop)) => {
                    return Err(KaniObligationError::Stopped(stop));
                }
                Err(super::constrained::ConstrainedLoweringError::Refused(reason)) => {
                    use super::outcome::constrained::ConstrainedMethodRefusal as R;
                    let outcome = match reason {
                        R::UnsupportedDomain
                        | R::Census { .. }
                        | R::RuleFunction { .. }
                        | R::Condition
                        | R::TypeInvariant { .. }
                        | R::Render => {
                            Outcome::Unsupported(UnsupportedObligation::ConstrainedMethod {
                                reason,
                            })
                        }
                        R::WrongPackage
                        | R::MissingConstraint
                        | R::AmbiguousConstraint
                        | R::NotConstraint
                        | R::WrongContext
                        | R::UnsupportedSafety
                        | R::OperationBindings
                        | R::InitialState
                        | R::Provision => {
                            Outcome::Invalid(InvalidObligationItem::ConstrainedMethod { reason })
                        }
                    };
                    (None, outcome)
                }
            };
            ItemState {
                kind: Some(ObligationKind::Invariant),
                subject: ObligationSubject::CheckedNode {
                    node_id: method.safety.clause.clone(),
                    source_map,
                },
                identity,
                outcome,
            }
        }
        ObligationItem::V2Clause {
            package,
            clause,
            claim,
            link,
            dependencies,
        } => classify_v2_clause(
            checked_lookup(checked_lookups, package, context, index)?,
            clause,
            CheckedClauseInputs {
                claim,
                link,
                dependencies,
            },
            route,
            decider,
            ClauseGenerator::Existing,
            context,
            index,
        )?,
        ObligationItem::ScalarClaim {
            source,
            package,
            claim_map,
            node_id,
            claim_index,
            result_selection,
            path_condition,
            requirement_occurrence,
        } => {
            let key = (std::ptr::from_ref(source), std::ptr::from_ref(package));
            let lookup = match scalar_lookups.entry(key) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                    ContractLookup::new(source, package, context.bounds(), context.storage())
                        .map_err(|error| match error {
                            crate::oracle::checked_graph::CheckedGraphError::Stopped(stop) => {
                                KaniObligationError::Stopped(stop)
                            }
                            crate::oracle::checked_graph::CheckedGraphError::Refused => {
                                KaniObligationError::CheckedGraphRefused
                            }
                        })?,
                ),
            };
            classify_node(
                package,
                lookup,
                claim_map,
                node_id,
                claim_index,
                result_selection,
                path_condition,
                requirement_occurrence,
                context.bounds(),
                context.storage(),
            )?
        }
        ObligationItem::CollectionClaim {
            package,
            function_id,
            node_id,
        } => classify_collection(
            function_id,
            node_id,
            checked_lookup(checked_lookups, package, context, index)?,
            context,
            index,
        )?,
        ObligationItem::GraphClaim {
            package,
            node_id,
            occurrence,
            argument_path,
        } => classify_graph(
            node_id,
            occurrence,
            argument_path,
            checked_lookup(checked_lookups, package, context, index)?,
            context,
            index,
        )?,
        ObligationItem::StateFrame {
            package,
            clause,
            role,
            obligation,
            link,
        } => classify_state_frame(
            &StateFrameRequest {
                ceilings,
                package,
                clause,
                link,
                unwind,
            },
            role,
            obligation,
            checked_lookup(checked_lookups, package, context, index)?,
            context,
            index,
        )?,
    })
}

#[implements("FR-015-AC-175", "FR-015-AC-176", "FR-015-AC-177")]
fn dispatch_checked_rule<'a>(
    rule: SelectedCheckedRule<'a>,
    inputs: CheckedRuleInputs<'a>,
    request: &KaniObligationRequest<'_>,
    checked_lookups: &mut CheckedLookups<'a>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let state = match (rule.kind, inputs) {
        (
            CheckedRuleKind::ValueClause,
            CheckedRuleInputs::ValueClause {
                declaration,
                obligation,
                proof,
            },
        ) => {
            return classify_checked_value_clause(
                rule,
                declaration,
                obligation,
                proof.is_some(),
                checked_lookups,
                decider,
                context,
                index,
            );
        }
        (CheckedRuleKind::Unsupported, _) => {
            return Ok(refuse_checked_rule(rule));
        }
        (CheckedRuleKind::Invariant, CheckedRuleInputs::Invariant(_))
        | (CheckedRuleKind::Condition, CheckedRuleInputs::Condition(_))
        | (CheckedRuleKind::Frame, CheckedRuleInputs::Frame { .. })
        | (CheckedRuleKind::Record, CheckedRuleInputs::Record(_))
        | (
            CheckedRuleKind::Collection,
            CheckedRuleInputs::Collection { .. } | CheckedRuleInputs::CollectionOperation(_),
        )
        | (CheckedRuleKind::Graph, CheckedRuleInputs::Graph { .. }) => {
            let Some(source) = checked_rule_source(rule, context, index)? else {
                return Ok(refuse_checked_rule(rule));
            };
            let lookup = checked_lookup(checked_lookups, rule.package, context, index)?;
            let mut state = lower_checked_rule(
                rule, inputs, request, lookup, route, decider, context, index,
            )?;
            let mut source_map = vec![source.clone()];
            if rule.kind == CheckedRuleKind::Invariant {
                let ObligationSubject::CheckedNode {
                    source_map: additional,
                    ..
                } = &state.subject;
                source_map.extend(additional.iter().cloned());
            }
            state.subject = ObligationSubject::CheckedNode {
                node_id: rule.occurrence.node_id.clone(),
                source_map,
            };
            state
        }
        (
            CheckedRuleKind::Condition
            | CheckedRuleKind::ValueClause
            | CheckedRuleKind::Frame
            | CheckedRuleKind::Record
            | CheckedRuleKind::Collection
            | CheckedRuleKind::Graph
            | CheckedRuleKind::Invariant,
            _,
        ) => return Ok(refuse_checked_rule(rule)),
    };
    Ok(state)
}

fn checked_rule_source<'a>(
    rule: SelectedCheckedRule<'a>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<Option<&'a CheckedSourceMapEntry>, KaniObligationError> {
    let occurrence = CheckedOccurrence {
        role: rule.occurrence.role.clone(),
        ordinal: rule.occurrence.ordinal,
    };
    checked_occurrence_source(
        rule.package,
        &rule.occurrence.node_id,
        &occurrence,
        context,
        index,
    )
}

fn classify_checked_value_clause<'a>(
    rule: SelectedCheckedRule<'a>,
    declaration: &CheckedNodeId,
    obligation: &ObligationIdentity,
    has_original_proof: bool,
    lookups: &mut CheckedLookups<'a>,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let root = &rule.occurrence.node_id;
    let mut state = ItemState {
        kind: Some(ObligationKind::ValueClause),
        subject: ObligationSubject::CheckedNode {
            node_id: root.clone(),
            source_map: Vec::new(),
        },
        identity: None,
        outcome: Outcome::Invalid(InvalidObligationItem::ValueClauseOccurrenceMismatch),
    };
    let occurrence = CheckedOccurrence {
        role: rule.occurrence.role.clone(),
        ordinal: rule.occurrence.ordinal,
    };
    let lookup =
        checked_lookup(lookups, rule.package, context, index)?.value_clause(context, index)?;
    let source = match lookup
        .select(root, &occurrence, context, index)
        .map_err(KaniObligationError::Stopped)?
    {
        Ok(source) => source,
        Err(refusal) => {
            state.outcome = Outcome::Invalid(refusal);
            return Ok(state);
        }
    };
    state.subject = ObligationSubject::CheckedNode {
        node_id: root.clone(),
        source_map: vec![source.clone()],
    };
    let node = structural_node_key(rule.package, root, context)?;
    if node.as_ref() != Some(obligation.node()) || obligation.model().is_some() {
        state.outcome = Outcome::Unsupported(UnsupportedObligation::V2ClauseNodeKeyMismatch {
            node_id: root.clone(),
        });
        return Ok(state);
    }
    let package = ContractSourceV1 {
        name: rule.package.name().into(),
        lock: rule.package.lock().clone(),
    };
    state.outcome = if has_original_proof {
        Outcome::CheckedValueProgram
    } else {
        match value::lower(lookup, source, declaration, decider, context, index)? {
            Ok(plan) => match plan.bind(rule.occurrence, package.clone(), obligation) {
                Ok(lowered) => Outcome::LoweredValueClause(Box::new(lowered)),
                Err(refusal) => Outcome::Unsupported(refusal),
            },
            Err(value::ValueClauseRefusal::Invalid(refusal)) => Outcome::Invalid(refusal),
            Err(value::ValueClauseRefusal::Unsupported(refusal)) => Outcome::Unsupported(refusal),
        }
    };
    state.identity = Some(ItemIdentity::V2Clause {
        package,
        occurrence: rule.occurrence.clone(),
        selected_constraint: None,
    });
    Ok(state)
}

fn lower_checked_rule<'a>(
    rule: SelectedCheckedRule<'a>,
    inputs: CheckedRuleInputs<'a>,
    request: &KaniObligationRequest<'_>,
    lookup: &mut CheckedLookup<'a>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let clause = &rule.occurrence.node_id;
    let operation = match inputs {
        CheckedRuleInputs::ValueClause { .. } => return Ok(refuse_checked_rule(rule)),
        CheckedRuleInputs::Condition(_) => "lower checked Kani condition",
        CheckedRuleInputs::Invariant(_) => "lower checked Kani invariant",
        CheckedRuleInputs::Frame { .. } => "lower checked Kani frame",
        CheckedRuleInputs::Record(_) => "lower checked Kani record",
        CheckedRuleInputs::Collection { .. } | CheckedRuleInputs::CollectionOperation(_) => {
            "lower checked Kani collection"
        }
        CheckedRuleInputs::Graph { .. } => "lower checked Kani graph",
    };
    context
        .poll_cancellation(index, operation)
        .map_err(KaniObligationError::Stopped)?;
    let mut lower_clause =
        |lookup: &mut CheckedLookup<'a>, inputs: CheckedClauseInputs<'a>, generator| {
            if &inputs.claim.record.occurrence != rule.occurrence {
                return Ok(refuse_checked_rule(rule));
            }
            classify_v2_clause(
                lookup, clause, inputs, route, decider, generator, context, index,
            )
        };
    match inputs {
        CheckedRuleInputs::Invariant(inputs) => {
            lower_invariant_checked_rule(rule, inputs, lookup, route, decider, context, index)
        }
        CheckedRuleInputs::ValueClause { .. } => Ok(refuse_checked_rule(rule)),
        CheckedRuleInputs::Condition(inputs) => {
            lower_clause(lookup, inputs, ClauseGenerator::Condition)
        }
        CheckedRuleInputs::Record(inputs) => lower_clause(lookup, inputs, ClauseGenerator::Record),
        CheckedRuleInputs::CollectionOperation(inputs) => {
            lower_clause(lookup, inputs, ClauseGenerator::Collection)
        }
        CheckedRuleInputs::Collection { quantifier } => {
            classify_collection(clause, quantifier, lookup, context, index)
        }
        CheckedRuleInputs::Graph { argument_path } => classify_graph(
            clause,
            &CheckedOccurrence {
                role: rule.occurrence.role.clone(),
                ordinal: rule.occurrence.ordinal,
            },
            argument_path,
            lookup,
            context,
            index,
        ),
        CheckedRuleInputs::Frame { obligation, link } => {
            let origin = link.bound.item.origin();
            let node = structural_node_key(rule.package, clause, context)?;
            if node.as_ref() != Some(obligation.node())
                || node.as_ref() != Some(link.bound.item.node())
                || origin.role().as_str() != rule.occurrence.role.as_wire()
                || origin.ordinal() != rule.occurrence.ordinal
            {
                let mut state = refuse_checked_rule(rule);
                state.outcome = Outcome::Unsupported(UnsupportedObligation::RuleFunction {
                    source: super::rule_function::link_error(
                        filament_codegen_rule_function::ResolveCode::WrongSelection,
                        rule.name,
                    ),
                });
                return Ok(state);
            }
            classify_state_frame(
                &StateFrameRequest {
                    ceilings: request.ceilings,
                    package: rule.package,
                    clause,
                    link,
                    unwind: request.unwind,
                },
                StateFrameRole::Frame,
                obligation,
                lookup,
                context,
                index,
            )
        }
    }
}

#[implements("FR-015-AC-179", "FR-196-AC-8")]
fn lower_invariant_checked_rule<'a>(
    rule: SelectedCheckedRule<'a>,
    inputs: CheckedInvariantInputs<'a>,
    lookup: &mut CheckedLookup<'a>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let clause = &rule.occurrence.node_id;
    let selected_identity = inputs
        .constraint
        .map(|selected| (selected.node.clone(), selected.occurrence.clone()));
    if inputs.claim.record.occurrence != *rule.occurrence {
        return Ok(refuse_checked_rule(rule));
    }
    let Some(state_clause) = rule.package.term(clause) else {
        return Ok(refuse_checked_rule(rule));
    };
    let Some([_, anchor, _]) = crate::core::ir::checked_term::application(
        state_clause,
        ApplicationOperator::StateClause,
        "filament.op.state.clause",
    ) else {
        return Ok(refuse_checked_rule(rule));
    };
    let Some(context_node) = crate::core::ir::checked_term::reference(anchor) else {
        return Ok(refuse_checked_rule(rule));
    };
    let constraint_source = if let Some(selected) = inputs.constraint {
        let Some(CheckedTerm::Application {
            operation: constraint_operation,
            arguments,
            ..
        }) = rule.package.term(selected.node)
        else {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::MissingNode,
            ));
        };
        let anchor_matches = arguments
            .get(1)
            .and_then(crate::core::ir::checked_term::reference)
            == Some(context_node);
        if constraint_operation.state_clause_kind().ok().flatten()
            != Some(StateClauseKind::Constraint)
        {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::WrongKind,
            ));
        }
        if !anchor_matches {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::WrongContext,
            ));
        }
        if selected.occurrence.role != filament_contract_model::CheckedOccurrenceRole::Claim {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::WrongRole,
            ));
        }
        if constraint_operation.execution_point().is_some() {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::WrongExecutionPoint,
            ));
        }
        let Some(source) = checked_occurrence_source(
            rule.package,
            selected.node,
            selected.occurrence,
            context,
            index,
        )?
        else {
            return Ok(refuse_invariant_constraint(
                rule,
                selected.node,
                Some(selected),
                InvariantConstraintSelectionReason::MissingOccurrence,
            ));
        };
        Some(source.clone())
    } else {
        None
    };
    let census = match context.model_operations(index, rule.package, context_node) {
        Ok(census) => census,
        Err(filament_contract_model::CheckedOperationReadBoundedError::Stopped(stop)) => {
            return Err(KaniObligationError::Stopped(stop));
        }
        Err(filament_contract_model::CheckedOperationReadBoundedError::Refused { .. }) => {
            return Ok(refuse_checked_rule(rule));
        }
    };
    let mut by_name = BTreeMap::new();
    for entry in inputs.operations {
        context
            .poll_cancellation(index, "join Kani invariant operation link")
            .map_err(KaniObligationError::Stopped)?;
        let Some(name) = super::rule_function::operation_name(entry.link) else {
            return Ok(refuse_invariant_operation_link(
                rule,
                "operation frame".to_owned(),
                selected_identity.clone(),
                InvariantOperationLinkReason::WrongFrame,
            ));
        };
        if by_name.insert(name.clone(), entry).is_some() {
            return Ok(refuse_invariant_operation_link(
                rule,
                name,
                selected_identity.clone(),
                InvariantOperationLinkReason::Duplicate,
            ));
        }
        if !census
            .operations()
            .iter()
            .any(|operation| operation.name() == name)
        {
            return Ok(refuse_invariant_operation_link(
                rule,
                name,
                selected_identity.clone(),
                InvariantOperationLinkReason::Foreign,
            ));
        }
        if rule.package.structural_key(entry.operation).is_none()
            || !rule_function_match(entry.link.operation_package_matches(
                rule.package,
                entry.operation,
                context.bounds(),
                context.storage(),
            ))?
            || !rule_function_match(entry.link.operation_context_matches(
                rule.package,
                context_node,
                context.bounds(),
                context.storage(),
            ))?
        {
            return Ok(refuse_invariant_operation_link(
                rule,
                name,
                selected_identity.clone(),
                InvariantOperationLinkReason::Foreign,
            ));
        }
        if !rule_function_match(entry.link.operation_frame_matches(
            rule.package,
            entry.operation,
            context.bounds(),
            context.storage(),
        ))? {
            return Ok(refuse_invariant_operation_link(
                rule,
                name,
                selected_identity.clone(),
                InvariantOperationLinkReason::WrongFrame,
            ));
        }
    }
    for operation in census.operations() {
        if !by_name.contains_key(operation.name()) {
            return Ok(refuse_invariant_operation_link(
                rule,
                operation.name().to_owned(),
                selected_identity.clone(),
                InvariantOperationLinkReason::Missing,
            ));
        }
    }
    let mut state = classify_v2_clause(
        lookup,
        clause,
        CheckedClauseInputs {
            claim: inputs.claim,
            link: None,
            dependencies: inputs.dependencies,
        },
        route,
        decider,
        ClauseGenerator::Condition,
        context,
        index,
    )?;
    if let Some(ItemIdentity::V2Clause {
        selected_constraint,
        ..
    }) = &mut state.identity
    {
        *selected_constraint = selected_identity.clone();
    }
    let Outcome::LoweredV2Clause(base) = &mut state.outcome else {
        return Ok(state);
    };
    if state.kind != Some(ObligationKind::Invariant) {
        return Ok(refuse_checked_rule(rule));
    }
    let view = lookup.clause(context, index)?;
    if route == IntegerRoute::Native {
        if let Err(reason) = base.select_native_integer(view, context.bounds(), context.storage()) {
            state.outcome = match reason {
                ClauseLoweringError::Refused(reason) => Outcome::Unsupported(reason),
                ClauseLoweringError::RequiresBound(bound) => Outcome::RequiresBound(bound),
                ClauseLoweringError::Stopped(stop) => {
                    return Err(KaniObligationError::Stopped(stop));
                }
            };
            return Ok(state);
        }
    }
    let mut lowered = Vec::new();
    for (position, operation) in census.operations().iter().enumerate() {
        let entry = *by_name[operation.name()];
        let selected = preservation_clauses(
            view,
            context_node,
            entry.operation,
            operation.name(),
            inputs.constraint,
            context,
            index,
        )?;
        match base.preserve_operation(view, operation, entry, selected, context, index)? {
            Ok(mut proof) => {
                let selected_suffix = selected_identity
                    .as_ref()
                    .map(|(node, occurrence)| {
                        constraint_identity_suffix(rule.package, node, occurrence)
                    })
                    .transpose();
                let selected_suffix = match selected_suffix {
                    Ok(suffix) => suffix,
                    Err(reason) => {
                        state.outcome = Outcome::Unsupported(reason);
                        return Ok(state);
                    }
                };
                let module_base = selected_suffix
                    .as_ref()
                    .map(|suffix| format!("{}_constraint_{suffix}", base.module_symbol))
                    .unwrap_or_else(|| base.module_symbol.clone());
                let module_identity = match crate::core::canonical::preimage_value(&(
                    &base.module_identity,
                    operation.name(),
                    entry.operation,
                    &selected_identity,
                )) {
                    Ok(identity) => identity,
                    Err(_) => {
                        state.outcome = Outcome::Unsupported(UnsupportedObligation::RenderFailed);
                        return Ok(state);
                    }
                };
                let operation_suffix = match v2_clause_operation_symbol_suffix(&module_identity) {
                    Ok(suffix) => suffix,
                    Err(reason) => {
                        state.outcome = Outcome::Unsupported(reason);
                        return Ok(state);
                    }
                };
                proof.module_symbol = format!("{module_base}_op_{operation_suffix}");
                proof.module_identity = module_identity;
                // The selected constraint digest is already part of the module identity. Keep
                // the inner harness name short so Kani's generated function-contract filenames
                // remain within filesystem component limits.
                proof.harness_symbol = format!("preserve_{operation_suffix}");
                if position == 0 {
                    if let Some(source) = &constraint_source {
                        let ObligationSubject::CheckedNode { source_map, .. } = &mut state.subject;
                        source_map.push(source.clone());
                    }
                }
                lowered.push(proof);
            }
            Err(reason) => {
                state.outcome = Outcome::Unsupported(reason);
                return Ok(state);
            }
        }
    }
    state.outcome = Outcome::LoweredInvariant(lowered);
    Ok(state)
}

fn preservation_clauses<'a>(
    view: &ClauseGraphView<'a>,
    object: &CheckedNodeId,
    operation_frame: &CheckedNodeId,
    operation_name: &str,
    constraint: Option<super::checked_rule::CheckedStateConstraint<'a>>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<super::clause::preservation::PreservationClauses<'a>, KaniObligationError> {
    let package = view.package();
    let form = "select checked invariant operation clauses";
    let mut clauses = super::clause::preservation::PreservationClauses {
        invariants: Vec::new(),
        preconditions: Vec::new(),
        constraint: constraint.map(|selected| (selected.node, selected.occurrence)),
    };
    use crate::core::ir::checked_term::{bound_members, literal, reference};
    for node in &package.resolved_graph().nodes {
        context
            .poll_cancellation(index, form)
            .map_err(KaniObligationError::Stopped)?;
        let Some(CheckedTerm::Application {
            operation,
            arguments,
            ..
        }) = package.term(&node.node_id)
        else {
            continue;
        };
        let Some(kind) = operation.state_clause_kind().ok().flatten() else {
            continue;
        };
        let Some(anchor) = arguments.get(1).and_then(reference) else {
            continue;
        };
        if kind == StateClauseKind::Invariant {
            if anchor == object {
                admit_rule_terms(context, index, form, package, &node.node_id)?;
                clauses.invariants.push(&node.node_id);
            }
            continue;
        }
        let Some(CheckedTerm::OperationAnchorBody(body)) = package.term(anchor) else {
            continue;
        };
        let Some([owner, name, frame]) =
            bound_members(&body.members, ["context", "operation", "frame"])
        else {
            continue;
        };
        if reference(owner) != Some(object) || body.execution_point.is_some() {
            continue;
        }
        if kind == StateClauseKind::Precondition
            && reference(frame) == Some(operation_frame)
            && literal(name, filament_contract_model::LiteralKind::Text) == Some(operation_name)
        {
            admit_rule_terms(context, index, form, package, &node.node_id)?;
            clauses.preconditions.push(&node.node_id);
        }
    }
    Ok(clauses)
}

fn refuse_invariant_operation_link(
    rule: SelectedCheckedRule<'_>,
    operation: String,
    selected_constraint: Option<(CheckedNodeId, CheckedOccurrence)>,
    reason: InvariantOperationLinkReason,
) -> ItemState {
    let package = ContractSourceV1 {
        name: rule.package.name().into(),
        lock: rule.package.lock().clone(),
    };
    ItemState {
        kind: Some(ObligationKind::Invariant),
        subject: ObligationSubject::CheckedNode {
            node_id: rule.occurrence.node_id.clone(),
            source_map: Vec::new(),
        },
        identity: Some(ItemIdentity::V2Clause {
            package,
            occurrence: rule.occurrence.clone(),
            selected_constraint,
        }),
        outcome: Outcome::Unsupported(UnsupportedObligation::InvariantOperationLink {
            invariant: rule.name.to_owned(),
            operation,
            reason,
        }),
    }
}

fn rule_function_match(
    result: Result<bool, filament_codegen_rule_function::ResolveError>,
) -> Result<bool, KaniObligationError> {
    match result {
        Ok(matches) => Ok(matches),
        Err(error) => match error.stop {
            Some(stop) => Err(KaniObligationError::Stopped(stop)),
            None => Ok(false),
        },
    }
}

fn refuse_invariant_constraint(
    rule: SelectedCheckedRule<'_>,
    node_id: &CheckedNodeId,
    selected: Option<super::checked_rule::CheckedStateConstraint<'_>>,
    reason: InvariantConstraintSelectionReason,
) -> ItemState {
    let package = ContractSourceV1 {
        name: rule.package.name().into(),
        lock: rule.package.lock().clone(),
    };
    ItemState {
        kind: Some(ObligationKind::Invariant),
        subject: ObligationSubject::CheckedNode {
            node_id: rule.occurrence.node_id.clone(),
            source_map: Vec::new(),
        },
        identity: Some(ItemIdentity::V2Clause {
            package,
            occurrence: rule.occurrence.clone(),
            selected_constraint: selected
                .map(|selected| (selected.node.clone(), selected.occurrence.clone())),
        }),
        outcome: Outcome::Unsupported(UnsupportedObligation::InvariantConstraintSelection {
            invariant: rule.name.to_owned(),
            node_id: node_id.clone(),
            reason,
        }),
    }
}

#[implements("FR-196-AC-8")]
fn constraint_identity_suffix(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Result<String, UnsupportedObligation> {
    let owner = ContractSourceV1 {
        name: package.name().into(),
        lock: package.lock().clone(),
    };
    let preimage = crate::core::canonical::preimage_value(&(
        owner,
        node,
        occurrence.role.as_wire(),
        occurrence.ordinal,
    ))
    .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let digest = crate::core::canonical::content_digest(&preimage)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    // Keep a bounded digest in the generated symbol. Kani appends the Rust-mangled harness path
    // to its output filename, so the full constraint identity remains in the obligation record
    // and collisions are refused against that full identity before rendering.
    Ok(digest
        .iter()
        .take(5)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

const V2_CLAUSE_OPERATION_SYMBOL_DIGEST_HEX_LEN: usize = 10;

/// Stable, bounded suffix for an invariant operation's module and harness symbols.
fn v2_clause_operation_symbol_suffix(
    full_identity: &serde_json::Value,
) -> Result<String, UnsupportedObligation> {
    let digest = crate::core::canonical::content_digest(full_identity)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    Ok(digest
        .iter()
        .take(V2_CLAUSE_OPERATION_SYMBOL_DIGEST_HEX_LEN / 2)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod v2_clause_operation_symbol_tests {
    use super::*;

    #[test]
    fn operation_symbol_suffix_is_bounded_and_stable_for_full_identity() {
        let identity = serde_json::json!({
            "package": "orders",
            "operation": "deposit",
            "position": 7,
        });
        let suffix = v2_clause_operation_symbol_suffix(&identity).unwrap();
        assert_eq!(suffix.len(), V2_CLAUSE_OPERATION_SYMBOL_DIGEST_HEX_LEN);
        assert_eq!(
            suffix,
            v2_clause_operation_symbol_suffix(&identity).unwrap()
        );
        assert_ne!(
            suffix,
            v2_clause_operation_symbol_suffix(&serde_json::json!({
                "package": "orders",
                "operation": "withdraw",
                "position": 7,
            }))
            .unwrap()
        );
    }
}

fn checked_occurrence_source<'a>(
    package: &'a CheckedPackageV2,
    node_id: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    context: &mut GenerationContext,
    index: usize,
) -> Result<Option<&'a CheckedSourceMapEntry>, KaniObligationError> {
    let form = "select checked source occurrence";
    let locus = GenerationContext::locus(index, form);
    for source in package.source_map() {
        context
            .poll_cancellation(index, form)
            .map_err(KaniObligationError::Stopped)?;
        if source.role != occurrence.role || source.ordinal != occurrence.ordinal {
            continue;
        }
        let compared =
            compare_checked_node_ids(&source.node_id, node_id, &mut context.traversal(), locus)
                .map_err(|error| match error {
                    CheckedNodeComparisonError::Budget(stop) => KaniObligationError::Stopped(stop),
                    CheckedNodeComparisonError::Allocation { requested, .. } => {
                        KaniObligationError::CheckedSelectionAllocation { requested }
                    }
                })?;
        if compared.is_eq() {
            return Ok(Some(source));
        }
    }
    Ok(None)
}

fn refuse_checked_rule(rule: SelectedCheckedRule<'_>) -> ItemState {
    let name = rule.name.to_owned();
    let occurrence = Box::new(rule.occurrence.clone());
    let (kind, reason) = match rule.kind {
        CheckedRuleKind::Invariant => (
            Some(ObligationKind::Invariant),
            UnsupportedObligation::InvariantTransition { name, occurrence },
        ),
        CheckedRuleKind::Condition
        | CheckedRuleKind::ValueClause
        | CheckedRuleKind::Frame
        | CheckedRuleKind::Record
        | CheckedRuleKind::Collection
        | CheckedRuleKind::Graph
        | CheckedRuleKind::Unsupported => (
            None,
            UnsupportedObligation::CheckedRule {
                kind: rule.kind,
                name,
                occurrence,
            },
        ),
    };
    ItemState {
        kind,
        subject: ObligationSubject::CheckedNode {
            node_id: rule.occurrence.node_id.clone(),
            source_map: Vec::new(),
        },
        identity: None,
        outcome: Outcome::Unsupported(reason),
    }
}

#[derive(Clone, Copy)]
enum ClauseGenerator {
    Existing,
    Condition,
    Record,
    Collection,
}

#[implements("FR-015-AC-135", "FR-015-AC-136", "FR-039-AC-13")]
fn classify_v2_clause<'a>(
    lookup: &mut CheckedLookup<'a>,
    clause: &'a CheckedNodeId,
    inputs: CheckedClauseInputs<'_>,
    route: IntegerRoute,
    decider: &dyn TractabilityDecider,
    generator: ClauseGenerator,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let native = route == IntegerRoute::Native;
    // Keep the clause view borrowed independently from the lazily-built collection
    // view. Tuple shapes are populated by lowering and must be snapshotted after
    // that funded preparation pass, while collection fallback and occurrence
    // checks still need access to their separate lookup caches.
    let CheckedLookup {
        package,
        sources,
        clause: clause_slot,
        collection,
        ..
    } = lookup;
    let package = *package;
    let CheckedClauseInputs {
        claim,
        link,
        dependencies,
    } = inputs;
    let view: &ClauseGraphView<'_> = cached(clause_slot, || {
        ClauseGraphView::try_new(package, || {
            index_entry(context, index, "index Kani clause node", 2)
        })
    })?;
    admit_rule_terms(context, index, "traverse Kani clause", package, clause)?;
    let graph_node = view.node(clause);
    let kind = package
        .term(clause)
        .and_then(|term| match term {
            CheckedTerm::Application { operation, .. } => {
                operation.state_clause_kind().ok().flatten()
            }
            _ => None,
        })
        .and_then(|kind| match kind {
            StateClauseKind::Precondition => Some(ObligationKind::Precondition),
            StateClauseKind::Postcondition => Some(ObligationKind::Postcondition),
            StateClauseKind::Invariant => Some(ObligationKind::Invariant),
            _ => None,
        });
    let clause_node_key = if kind.is_some() {
        structural_node_key(package, clause, context)?
    } else {
        None
    };
    let mut outcome = match graph_node {
        None => Outcome::Invalid(InvalidObligationItem::UnknownNode),
        Some(node) if &*node.node_tag != "state" || &*node.semantic_form != "state_clause" => {
            Outcome::Unsupported(UnsupportedObligation::UnknownNodeKind {
                node_id: clause.clone(),
                node_tag: node.node_tag.to_string(),
                semantic_form: node.semantic_form.to_string(),
            })
        }
        Some(_) => match kind {
            // The binding of the claim's NodeKey to the clause node (FR-015-AC-135) precedes
            // lowering and every record comparison (FR-015-AC-136). The spec fixes only that
            // order; running before a lowering or collection-domain refusal is also pinned by
            // `a_key_mismatch_precedes_a_lowering_refusal`. The record holds no NodeKey, so it
            // cannot bind the identity.
            Some(_) if clause_node_key.as_ref() != Some(claim.obligation.node()) => {
                Outcome::Unsupported(UnsupportedObligation::V2ClauseNodeKeyMismatch {
                    node_id: clause.clone(),
                })
            }
            Some(_) if crate::core::ir::frame::is_imported_operation_clause(package, clause) => {
                Outcome::Unsupported(UnsupportedObligation::V2ClauseConditionNotRendered {
                    node_id: clause.clone(),
                })
            }
            Some(kind) => match generator {
                ClauseGenerator::Collection => {
                    let graph = cached(collection, || {
                        CollectionGraph::try_new(package, |form| {
                            index_entry(context, index, form, 1)
                        })
                    })?;
                    match lower_collection_operation(
                        graph,
                        clause,
                        claim,
                        context.bounds(),
                        context.storage(),
                    ) {
                        Ok(lowered) => Outcome::LoweredCollectionOperation(Box::new(lowered)),
                        Err(CollectionOperationLoweringError::Refused(refusal)) => {
                            collection_domain_refusal(clause, refusal, None)
                        }
                        Err(CollectionOperationLoweringError::Stopped(stop)) => {
                            return Err(KaniObligationError::Stopped(stop));
                        }
                    }
                }
                ClauseGenerator::Record if claim.record.state_reads.is_empty() => {
                    Outcome::Unsupported(UnsupportedObligation::V2ClauseClaimMismatch {
                        node_id: clause.clone(),
                        field: V2ClauseClaimField::StateReads,
                        selected: None,
                    })
                }
                ClauseGenerator::Existing
                | ClauseGenerator::Condition
                | ClauseGenerator::Record => {
                    let lowered =
                        lower_v2_clause(view, clause, kind, claim, route, decider, context, index);
                    let lowered = match lowered {
                        Err(ClauseLoweringError::Stopped(stop)) => {
                            return Err(KaniObligationError::Stopped(stop));
                        }
                        result => result,
                    };
                    context
                        .poll_cancellation(index, "lower Kani clause")
                        .map_err(KaniObligationError::Stopped)?;
                    match lowered {
                        Ok(lowered) => Outcome::LoweredV2Clause(Box::new(lowered)),
                        Err(ClauseLoweringError::RequiresBound(unbounded_type)) => {
                            Outcome::RequiresBound(unbounded_type)
                        }
                        Err(ClauseLoweringError::Refused(reason))
                            if matches!(generator, ClauseGenerator::Existing) && !native =>
                        {
                            match lower_collection_operation(
                                cached(collection, || {
                                    CollectionGraph::try_new(package, |form| {
                                        index_entry(context, index, form, 1)
                                    })
                                })?,
                                clause,
                                claim,
                                context.bounds(),
                                context.storage(),
                            ) {
                                Ok(lowered) => {
                                    Outcome::LoweredCollectionOperation(Box::new(lowered))
                                }
                                Err(CollectionOperationLoweringError::Refused(refusal)) => {
                                    collection_domain_refusal(clause, refusal, Some(reason))
                                }
                                Err(CollectionOperationLoweringError::Stopped(stop)) => {
                                    return Err(KaniObligationError::Stopped(stop));
                                }
                            }
                        }
                        Err(ClauseLoweringError::Refused(reason)) => Outcome::Unsupported(reason),
                        Err(ClauseLoweringError::Stopped(stop)) => {
                            return Err(KaniObligationError::Stopped(stop));
                        }
                    }
                }
            },
            // Not a precondition, postcondition or invariant.
            None => Outcome::Unsupported(UnsupportedObligation::V2ClauseConditionNotRendered {
                node_id: clause.clone(),
            }),
        },
    };
    let selection = match &outcome {
        Outcome::LoweredV2Clause(lowered) => Some(lowered.selection()),
        Outcome::LoweredInvariant(lowered) => lowered.first().map(LoweredV2Clause::selection),
        Outcome::LoweredCollectionOperation(lowered) => lowered
            .operation_selection()
            .map(Ok)
            .or(Some(Err(UnsupportedObligation::RenderFailed))),
        _ => None,
    };
    if let Some(selection) = selection {
        // Every record field is compared here, before any harness source is rendered.
        outcome = match selection {
            Err(reason) => Outcome::Unsupported(reason),
            Ok(selection) => {
                let occurrence_selected = sources.get(clause).into_iter().flatten().any(|entry| {
                    let entry = *entry;
                    entry.node_id == claim.record.occurrence.node_id
                        && entry.role == claim.record.occurrence.role
                        && entry.ordinal == claim.record.occurrence.ordinal
                });
                let mismatch = if !occurrence_selected {
                    Some(V2ClauseClaimField::Occurrence)
                } else {
                    kind.and_then(|kind| claim.mismatch(kind, &selection))
                        .or_else(|| {
                            (kind != Some(claim.record.kind)).then_some(V2ClauseClaimField::Kind)
                        })
                };
                match mismatch {
                    None => outcome,
                    Some(field) => {
                        Outcome::Unsupported(UnsupportedObligation::V2ClauseClaimMismatch {
                            node_id: clause.clone(),
                            field,
                            selected: matches!(
                                field,
                                V2ClauseClaimField::Parameters | V2ClauseClaimField::StateReads
                            )
                            .then_some(selection),
                        })
                    }
                }
            }
        };
    }
    if let Some(dependencies) = dependencies {
        match validate_v2_dependencies(dependencies) {
            Ok(edges) => {
                if let Outcome::LoweredV2Clause(lowered) = &mut outcome {
                    lowered.set_dependencies(edges);
                } else if let Outcome::LoweredCollectionOperation(lowered) = &mut outcome {
                    lowered.set_dependencies(ProofDependencySnapshot::not_run(edges));
                }
            }
            Err(reason) => outcome = Outcome::Invalid(reason),
        }
    }
    // Resolve once per item and retain the result until rendering. Unsupported
    // links still participate in the normal sibling precondition accounting.
    let (tuple_shapes, tuple_shape_snapshot_refusal) =
        if link.is_some() && matches!(&outcome, Outcome::LoweredV2Clause(_)) {
            let mut traversal = context.traversal();
            match view.prepared_tuple_shapes_with_budget(&mut traversal) {
                Ok(Some(shapes)) => (shapes, None),
                Ok(None) => (Vec::new(), Some(UnsupportedObligation::RenderFailed)),
                Err(stop) => return Err(KaniObligationError::Stopped(stop)),
            }
        } else {
            (Vec::new(), None)
        };
    let mut requires_bound = None;
    // A binding refusal that the lowered item does not retain settles the item directly.
    let mut unretained_refusal = None;
    match &mut outcome {
        Outcome::LoweredV2Clause(lowered) => {
            if let Some(refusal) = tuple_shape_snapshot_refusal {
                match super::clause::LinkedClauseRefusal::from_binding(refusal) {
                    Ok(retained) => lowered.link_refusal = Some(retained),
                    Err(refusal) => unretained_refusal = Some(refusal),
                }
            } else {
                match lowered.bind_link_with_budget(
                    package,
                    &tuple_shapes,
                    claim,
                    link,
                    context.bounds(),
                    context.storage(),
                ) {
                    Ok(()) => lowered.link_refusal = None,
                    Err(ClauseLoweringError::Stopped(stop)) => {
                        return Err(KaniObligationError::Stopped(stop));
                    }
                    Err(ClauseLoweringError::RequiresBound(bound)) => {
                        requires_bound = Some(bound);
                    }
                    Err(ClauseLoweringError::Refused(refusal)) => {
                        match super::clause::LinkedClauseRefusal::from_binding(refusal) {
                            Ok(retained) => lowered.link_refusal = Some(retained),
                            Err(refusal) => unretained_refusal = Some(refusal),
                        }
                    }
                }
            }
        }
        Outcome::LoweredCollectionOperation(lowered) => {
            match lowered.bind_link(package, claim, link, context.bounds(), context.storage()) {
                Ok(()) => {}
                Err(super::collection::CollectionLinkError::Stopped(stop)) => {
                    return Err(KaniObligationError::Stopped(stop));
                }
                Err(super::collection::CollectionLinkError::Refused(refusal)) => {
                    unretained_refusal = lowered.retain_link_refusal(refusal).err();
                }
            }
        }
        _ => {}
    }
    if let Some(refusal) = unretained_refusal {
        outcome = Outcome::Unsupported(refusal);
    }
    if let Some(bound) = requires_bound {
        outcome = Outcome::RequiresBound(bound);
    }
    Ok(ItemState {
        kind,
        subject: ObligationSubject::CheckedNode {
            node_id: clause.clone(),
            source_map: lookup.occurrences(clause),
        },
        identity: Some(ItemIdentity::V2Clause {
            package: ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: claim.record.occurrence.clone(),
            selected_constraint: None,
        }),
        outcome,
    })
}

fn validate_v2_dependencies(
    dependencies: &[ProofDependencyRequest<'_>],
) -> Result<Vec<ProofDependencyEdge>, InvalidObligationItem> {
    let mut identities = BTreeMap::new();
    for (index, dependency) in dependencies.iter().enumerate() {
        if dependency.proof_id.is_empty() || dependency.proof_id.chars().any(char::is_control) {
            return Err(InvalidObligationItem::EmptyProofDependencyIdentity { index });
        }
        if let Some(first_index) = identities.insert(dependency.proof_id, index) {
            return Err(InvalidObligationItem::DuplicateProofDependencyIdentity {
                index,
                first_index,
            });
        }
        if dependency.kind != ProofDependencyKind::Required {
            return Err(InvalidObligationItem::NonRequiredProofDependency { index });
        }
        if !matches!(
            dependency.state,
            ProofDependencyState::Passed
                | ProofDependencyState::Missing
                | ProofDependencyState::Failed
        ) || dependency.original_path.is_some()
            || dependency.replacement_path.is_some()
        {
            return Err(InvalidObligationItem::InconsistentProofDependency { index });
        }
    }
    Ok(normalize_dependencies(dependencies))
}

fn classify_collection<'a>(
    function_id: &'a CheckedNodeId,
    node_id: &'a CheckedNodeId,
    lookup: &mut CheckedLookup<'a>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let package = lookup.package;
    let graph = lookup.collection(context, index)?;
    admit_rule_terms(context, index, "traverse Kani collection", package, node_id)?;
    let outcome = match lower_collection_claim(
        graph,
        function_id,
        node_id,
        context.bounds(),
        context.storage(),
    ) {
        Ok(lowered) => Outcome::LoweredCollection(Box::new(lowered)),
        Err(CollectionOperationLoweringError::Refused(refusal)) => {
            collection_domain_refusal(node_id, refusal, None)
        }
        Err(CollectionOperationLoweringError::Stopped(stop)) => {
            return Err(KaniObligationError::Stopped(stop));
        }
    };
    Ok(ItemState {
        kind: None,
        subject: ObligationSubject::CheckedNode {
            node_id: node_id.clone(),
            source_map: lookup.occurrences(node_id),
        },
        identity: Some(ItemIdentity::Collection {
            package: ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            function: function_id.clone(),
            quantifier: node_id.clone(),
        }),
        outcome,
    })
}

fn classify_graph(
    clause: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    path: &[usize],
    lookup: &mut CheckedLookup<'_>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let package = lookup.package;
    admit_rule_terms(context, index, "traverse Kani graph", package, clause)?;
    let outcome = match lower_graph(package, clause, occurrence, path, |form| {
        context.poll_cancellation(index, form)
    }) {
        Ok(lowered) => Outcome::LoweredGraph(Box::new(lowered)),
        Err(GraphRefusal::RequiresBound(bound)) => Outcome::RequiresBound(bound),
        Err(GraphRefusal::Unsupported(reason)) => {
            Outcome::Unsupported(graph_refusal(clause, occurrence, path, reason))
        }
        Err(GraphRefusal::Stopped(stop)) => return Err(KaniObligationError::Stopped(stop)),
    };
    Ok(ItemState {
        kind: graph_kind(package, clause),
        subject: ObligationSubject::CheckedNode {
            node_id: clause.clone(),
            source_map: lookup
                .occurrences(clause)
                .into_iter()
                .filter(|entry| {
                    entry.role == occurrence.role && entry.ordinal == occurrence.ordinal
                })
                .collect(),
        },
        identity: Some(ItemIdentity::Graph {
            package: ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            clause: clause.clone(),
            occurrence: occurrence.clone(),
            path: path.to_vec(),
        }),
        outcome,
    })
}

fn collection_domain_refusal(
    node_id: &CheckedNodeId,
    refusal: CollectionDomainRefusal,
    original_clause_refusal: Option<UnsupportedObligation>,
) -> Outcome {
    match refusal {
        CollectionDomainRefusal::RequiresBound { unbounded_type } => {
            Outcome::RequiresBound(unbounded_type)
        }
        CollectionDomainRefusal::UnsupportedShape => original_clause_refusal
            .map(Outcome::Unsupported)
            .unwrap_or_else(|| {
                collection_refusal(node_id, CollectionUnsupportedReason::UnsupportedClaimShape)
            }),
        CollectionDomainRefusal::OperationContext(reason) => collection_refusal(node_id, reason),
        CollectionDomainRefusal::FieldNotAdmitted => {
            collection_refusal(node_id, CollectionUnsupportedReason::FieldNotAdmitted)
        }
        CollectionDomainRefusal::UnsupportedFieldType => {
            collection_refusal(node_id, CollectionUnsupportedReason::UnsupportedFieldType)
        }
        CollectionDomainRefusal::UnsatisfiableElementDomain => collection_refusal(
            node_id,
            CollectionUnsupportedReason::UnsatisfiableElementDomain,
        ),
    }
}

fn collection_refusal(node_id: &CheckedNodeId, reason: CollectionUnsupportedReason) -> Outcome {
    Outcome::Unsupported(UnsupportedObligation::CollectionClaimNotRendered {
        node_id: node_id.clone(),
        reason,
    })
}

/// One `StateFrame` item: its harness, or the record its engine refusal maps to.
fn classify_state_frame<'a>(
    request: &StateFrameRequest<'a>,
    role: StateFrameRole,
    obligation: &ObligationIdentity,
    lookup: &CheckedLookup<'a>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    admit_rule_terms(
        context,
        index,
        "traverse Kani state frame",
        request.package,
        request.clause,
    )?;
    let outcome =
        match generate_state_frame_role_with_context(request, role, obligation, context, index)? {
            Ok(harness) => Outcome::StateFrame(Box::new(harness)),
            Err(refusal) => Outcome::StateFrameRefused(refusal),
        };
    Ok(ItemState {
        kind: Some(role.obligation_kind()),
        subject: ObligationSubject::CheckedNode {
            node_id: request.clause.clone(),
            source_map: lookup.occurrences(request.clause),
        },
        identity: Some(ItemIdentity::StateFrame {
            package: ContractSourceV1 {
                name: request.package.name().into(),
                lock: request.package.lock().clone(),
            },
            clause: request.clause.clone(),
            role,
        }),
        outcome,
    })
}

/// The full identity a generated name is ordered by when several items share its readable stem.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
enum NameKey {
    Node(CheckedNodeId, usize),
}

/// Settles generated scalar module and harness names across the request with [`unique_names`].
/// A name depends on its item and on siblings sharing its readable stem, never on request order.
fn assign_names(items: &[ObligationItem<'_>], states: &mut [ItemState]) {
    let module_slots = states
        .iter()
        .enumerate()
        .filter_map(|(index, state)| match &state.outcome {
            Outcome::LoweredScalar(lowered) => {
                let Some(ObligationItem::ScalarClaim { claim_index, .. }) = items.get(index) else {
                    return None;
                };
                Some((
                    index,
                    (
                        scalar_stem(&lowered.operation_identity),
                        NameKey::Node(lowered.node_id.clone(), *claim_index),
                    ),
                ))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let module_names = unique_names(module_slots.iter().map(|(_, slot)| slot.clone()).collect());
    for ((index, _), name) in module_slots.into_iter().zip(module_names) {
        if let Outcome::LoweredScalar(lowered) = &mut states[index].outcome {
            lowered.module_symbol = format!("{name}_module");
            lowered.harness_symbol = format!("{name}_proof");
        }
    }
}

fn classify_node(
    package: &ContractPackageV1,
    lookup: &ContractLookup<'_>,
    claim_map: &ClaimMap<ExactScalarClaim>,
    node_id: &CheckedNodeId,
    claim_index: usize,
    result_selection: &ContractDriverResultSelection,
    path_condition: &[RequirementGuard],
    requirement_occurrence: Option<&RequirementOccurrence>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ItemState, KaniObligationError> {
    let graph_node = lookup.source_node(node_id);
    let kind = graph_node.and_then(|node| {
        (&*node.node_tag == "state" && &*node.semantic_form == "frame")
            .then_some(ObligationKind::Frame)
    });
    let subject = ObligationSubject::CheckedNode {
        node_id: node_id.clone(),
        source_map: lookup.source_occurrences(node_id),
    };
    let identity = Some(ItemIdentity::Node {
        package: package.wire().package.source.clone(),
        node: node_id.clone(),
        result_selection: result_selection.clone(),
    });
    let outcome = if package.wire().package.source.name.as_ref() != lookup.source.name()
        || package.wire().package.source.lock != *lookup.source.lock()
    {
        Outcome::Invalid(InvalidObligationItem::ScalarSourceMismatch)
    } else if claim_map.source != package.wire().package.source {
        Outcome::Invalid(InvalidObligationItem::PackageMismatch)
    } else {
        match claim_map
            .items
            .get(claim_index)
            .filter(|claim| &claim.node_id == node_id)
        {
            None => Outcome::Invalid(InvalidObligationItem::UnknownNode),
            Some(claim) => match classify_claim(lookup, claim, path_condition, bounds, storage)
                .map_err(KaniObligationError::Stopped)?
            {
                Outcome::LoweredScalar(lowered) => Outcome::LoweredScalar(Box::new(
                    lowered.with_requirement_occurrence(requirement_occurrence),
                )),
                other => other,
            },
        }
    };
    let outcome = refuse_unknown_node_kind(graph_node, kind, outcome);
    Ok(ItemState {
        kind,
        subject,
        identity,
        outcome,
    })
}

/// Artifact-free scalar-form classification shared with capability settlement.
///
/// This deliberately runs the same typed lowering classifier that the Kani
/// obligation engine uses, so settlement cannot accept an operation or domain
/// that its generator refuses.
#[implements("FR-039-AC-12")]
pub fn classify_scalar_form<'a>(
    package: &'a CheckedPackageV2,
    contract: &'a ContractPackageV1,
    positions: &[crate::core::contract_package::ContractRequestPosition],
    request_index: usize,
    node_id: &CheckedNodeId,
    lookups: &mut ScalarFormLookups<'a>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> ScalarFormAssessment {
    if contract.wire().package.source.name.as_ref() != package.name()
        || contract.wire().package.source.lock != *package.lock()
    {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarSourceMismatch);
    }
    let items = match crate::core::contract_package::PackageItems::new(
        package, contract, positions, bounds, storage,
    ) {
        Ok(items) => items,
        Err(_) => {
            return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarPositionMismatch);
        }
    };
    if items.driver_node(request_index) != Some(node_id) {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarPositionMismatch);
    }
    // FR-039-AC-12: a requested temporal root is a valid item whose node family has no finite
    // encoding in the scalar arm. After the position checks it settles `unsupported`, not as an
    // invalid scalar form.
    if lookups
        .checked_node(package, node_id)
        .is_some_and(|node| &*node.node_tag == CheckedNodeTag::Temporal.as_wire())
    {
        return ScalarFormAssessment::Unsupported(UnsupportedObligation::NoFiniteEncoding {
            node_id: node_id.clone(),
            node_tag: CheckedNodeTag::Temporal.as_wire(),
        });
    }
    let Some(selection) = items.result_selection(request_index) else {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarPositionMismatch);
    };
    if !matches!(selection, ContractDriverResultSelection::OwnResult { .. }) {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarResultMissing);
    }
    if !crate::oracle::scalar::valid_selected_scalar_result(
        contract,
        &items,
        request_index,
        node_id,
        selection,
    ) {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarContextMismatch);
    }
    let outcome = match crate::oracle::scalar::preflight_contract_scalar_claim(
        package,
        contract,
        positions,
        request_index,
        bounds,
        storage,
    ) {
        Ok(claim) => match lookups.contract(package, contract, bounds, storage) {
            Ok(lookup) => match classify_claim(lookup, &claim, &[], bounds, storage) {
                Ok(outcome) => outcome,
                Err(stop) => return ScalarFormAssessment::Stopped(stop),
            },
            Err(crate::oracle::checked_graph::CheckedGraphError::Stopped(stop)) => {
                return ScalarFormAssessment::Stopped(stop);
            }
            Err(crate::oracle::checked_graph::CheckedGraphError::Refused) => {
                Outcome::Invalid(InvalidObligationItem::ScalarDerivationFailed)
            }
        },
        Err(crate::oracle::scalar::ContractScalarError::Request(
            crate::core::contract_package::PackageRequestError::Stopped(stop),
        )) => return ScalarFormAssessment::Stopped(stop),
        Err(_) => Outcome::Invalid(InvalidObligationItem::ScalarDerivationFailed),
    };
    let graph_node = lookups.checked_node(package, node_id);
    let kind = graph_node.and_then(|node| {
        (&*node.node_tag == "state" && &*node.semantic_form == "frame")
            .then_some(ObligationKind::Frame)
    });
    match refuse_unknown_node_kind(graph_node, kind, outcome) {
        Outcome::LoweredScalar(_) => ScalarFormAssessment::Supported,
        Outcome::Unsupported(refusal) => ScalarFormAssessment::Unsupported(refusal),
        Outcome::RequiresBound(_) => ScalarFormAssessment::RequiresBound,
        Outcome::Invalid(refusal) => ScalarFormAssessment::Invalid(refusal),
        Outcome::LoweredConstrained(_)
        | Outcome::LoweredCollection(_)
        | Outcome::LoweredCollectionOperation(_)
        | Outcome::LoweredV2Clause(_)
        | Outcome::LoweredInvariant(_)
        | Outcome::LoweredValueClause(_)
        | Outcome::CheckedValueProgram
        | Outcome::LoweredGraph(_)
        | Outcome::StateFrame(_)
        | Outcome::StateFrameRefused(_) => {
            ScalarFormAssessment::Invalid(InvalidObligationItem::UnknownNode)
        }
    }
}

/// Classify a checked Boolean expression at its exact claim or declaration occurrence.
#[implements("FR-019-AC-55")]
pub fn classify_value_clause_form<'a>(
    package: &'a CheckedPackageV2,
    node_id: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    lookups: &mut ScalarFormLookups<'a>,
    context: &mut GenerationContext,
    index: usize,
) -> Result<ScalarFormAssessment, Stop> {
    use std::collections::btree_map::Entry;
    context.poll_cancellation(index, "classify Kani value-clause form")?;
    let lookup = match lookups.value.entry(std::ptr::from_ref(package)) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(value::PackageLookup::new(package, context, index)?),
    };
    let source = match lookup.select(node_id, occurrence, context, index)? {
        Ok(source) => source,
        Err(refusal) => return Ok(ScalarFormAssessment::Invalid(refusal)),
    };
    Ok(match value::preflight(lookup, source, context, index)? {
        Ok(()) => ScalarFormAssessment::Supported,
        Err(refusal) => ScalarFormAssessment::Unsupported(refusal),
    })
}

pub enum ScalarFormAssessment {
    Supported,
    RequiresBound,
    Unsupported(UnsupportedObligation),
    Invalid(InvalidObligationItem),
    Stopped(filament_exact::Stop),
}

/// Guards [`Outcome::LoweredScalar`] against a node whose graph entry does not match the one
/// recognized `state`/`frame` role pair, and against a node absent from the graph entirely.
/// [`ClaimMap`]/[`ExactScalarClaim`] are fully `pub`, so nothing enforces that a claim
/// map assembled by another caller names only node ids the admitted FR-330 graph also carries --
/// that invariant holds only for a claim map this crate's own
/// [`crate::oracle::scalar::generate_exact_scalar_oracles`] produced. A hand-assembled claim map
/// whose [`GeneratedScalarClaim`](crate::oracle::scalar::GeneratedScalarClaim) bounds still resolve can therefore reach
/// [`Outcome::LoweredScalar`] for a `node_id` this crate never checked is in the graph at all, so
/// that case is refused here too, as [`InvalidObligationItem::UnknownNode`] -- the same code
/// [`ExactScalarRefusal::InvalidInput`] ("the node is not in the admitted graph") already reports
/// through `classify_claim`'s `Refused` arm, so a node absent from the graph is refused under one
/// code regardless of which path notices it first. `expression` is excluded from the tag/form
/// check because it is the one family [`crate::oracle::scalar::generate_exact_scalar_oracles`] ever
/// lowers to a [`ClaimDisposition::Generated`] claim at all -- every real, golden-path
/// scalar claim this generator supports is an `expression` node, and none of those carry a
/// contract role, so a null `kind` there is correct, not unmodeled. Scoped to the success arm
/// rather than every arm: `classify_claim` already refuses every other `state`-tagged node with
/// its own typed reason (for every fixture reaching it today, always
/// [`UnsupportedObligation::NoFiniteEncoding`], since `generate_exact_scalar_oracles` accepts only
/// `expression`-tagged nodes), and that reason is more specific than this one -- this ground
/// exists for the gap those checks do not cover: a node this generator would otherwise have
/// accounted as `Supported` with a null `kind`.
fn refuse_unknown_node_kind<Body>(
    graph_node: Option<&CheckedSemanticNodeV2<Body>>,
    kind: Option<ObligationKind>,
    outcome: Outcome,
) -> Outcome {
    if kind.is_some() {
        return outcome;
    }
    let Outcome::LoweredScalar(_) = &outcome else {
        return outcome;
    };
    let Some(node) = graph_node else {
        return Outcome::Invalid(InvalidObligationItem::UnknownNode);
    };
    if &*node.node_tag == CheckedNodeTag::Expression.as_wire() {
        return outcome;
    }
    Outcome::Unsupported(UnsupportedObligation::UnknownNodeKind {
        node_id: node.node_id.clone(),
        node_tag: node.node_tag.to_string(),
        semantic_form: node.semantic_form.to_string(),
    })
}

/// Classifies one claim under the occurrence's path condition. A claim FR-014 refuses, or that has
/// no renderer, keeps that refusal whatever its guards (FR-022 "Per-item precedence").
fn classify_claim(
    lookup: &ContractLookup<'_>,
    claim: &ExactScalarClaim,
    path_condition: &[RequirementGuard],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<Outcome, Stop> {
    let graph = |id: &CheckedNodeId| lookup.source_node(id);
    Ok(match &claim.result {
        ClaimDisposition::Generated(generated) => {
            let mut derived = Vec::new();
            let bound_ids = generated
                .checked_bounds
                .iter()
                .chain(&generated.bounds)
                .collect::<BTreeSet<_>>();
            for bound in bound_ids.into_iter().filter_map(graph) {
                let term = lookup.graph.term(&bound.node_id);
                let mut domain = derive_domain(bound, term, bounds, storage)?;
                let Some(original_bound) = lookup.original_node(&bound.node_id) else {
                    return Ok(Outcome::Invalid(InvalidObligationItem::UnknownNode));
                };
                match &mut domain {
                    super::outcome::DerivedDomain::IntegerRange { bound, .. }
                    | super::outcome::DerivedDomain::NotSymbolic { bound, .. } => {
                        *bound = original_bound.clone()
                    }
                }
                if let Some((lower, upper)) = unsatisfiable(bound, term, bounds, storage)? {
                    return Ok(Outcome::Unsupported(
                        UnsupportedObligation::UnsatisfiableBound {
                            bound: original_bound.clone(),
                            form: bound.semantic_form.to_string(),
                            lower,
                            upper,
                        },
                    ));
                }
                derived.push(domain);
            }
            match claim.operation.provenance {
                OperationProvenance::CallerDeclared { blocked_on } => {
                    Outcome::Unsupported(UnsupportedObligation::CallerDeclaredOperation {
                        operation_identity: claim.operation.identity.clone(),
                        blocked_on,
                        derived_domains: derived,
                    })
                }
                // `generate_exact_scalar_oracles` never generates an underived claim (only the
                // routed arm builds them, always refused); a hand-assembled claim map that
                // pairs the two is as unchecked as a caller-declared one.
                OperationProvenance::Underived => {
                    Outcome::Unsupported(UnsupportedObligation::CallerDeclaredOperation {
                        operation_identity: claim.operation.identity.clone(),
                        blocked_on: UpstreamBlocker::OperationIdentityNotConsumed,
                        derived_domains: derived,
                    })
                }
                OperationProvenance::IrConfirmed => {
                    let Some(admitted_node) = lookup.admitted_node(&claim.node_id) else {
                        return Ok(Outcome::Invalid(InvalidObligationItem::UnknownNode));
                    };
                    let mut operand_ranges = operand_ranges(&lookup.graph, admitted_node);
                    for range in &mut operand_ranges {
                        match range {
                            crate::oracle::scalar::lower::OperandRange::Bound(id)
                            | crate::oracle::scalar::lower::OperandRange::Inferred {
                                source: id,
                                ..
                            } => {
                                let Some(original) = lookup.original_node(id) else {
                                    return Ok(Outcome::Invalid(
                                        InvalidObligationItem::UnknownNode,
                                    ));
                                };
                                *id = original.clone();
                            }
                            crate::oracle::scalar::lower::OperandRange::Literal(_)
                            | crate::oracle::scalar::lower::OperandRange::Result => {}
                        }
                    }
                    let operand_targets = if path_condition.is_empty() {
                        Vec::new()
                    } else {
                        operand_parameters(lookup, admitted_node, &operand_ranges)
                    };
                    let guards = guard::resolve_guards(
                        lookup,
                        path_condition,
                        &operand_targets,
                        bounds,
                        storage,
                    );
                    let lowering =
                        lower_scalar_claim(claim, generated, &derived, &operand_ranges, guards);
                    match lowering {
                        Ok(lowered) => Outcome::LoweredScalar(Box::new(lowered)),
                        Err(ScalarLoweringRefusal::Stopped(stop)) => return Err(stop),
                        Err(ScalarLoweringRefusal::NoRenderer) => {
                            Outcome::Unsupported(UnsupportedObligation::OperationNotRendered {
                                operation_identity: claim.operation.identity.clone(),
                                derived_domains: derived,
                            })
                        }
                        Err(ScalarLoweringRefusal::ResultUnreachable {
                            lower,
                            upper,
                            reachable_lower,
                            reachable_upper,
                        }) => Outcome::Unsupported(UnsupportedObligation::ResultBoundUnreachable {
                            operation_identity: claim.operation.identity.clone(),
                            lower,
                            upper,
                            reachable_lower,
                            reachable_upper,
                        }),
                        Err(ScalarLoweringRefusal::GuardNotLowered(refusal)) => {
                            let (guard, reason) = *refusal;
                            Outcome::Unsupported(UnsupportedObligation::PathGuardNotLowered {
                                guard,
                                reason,
                            })
                        }
                        Err(ScalarLoweringRefusal::PathConditionUnsatisfiable(path)) => {
                            let path = *path;
                            Outcome::Unsupported(
                                UnsupportedObligation::PathConditionUnsatisfiable {
                                    guard: Box::new(path.guard),
                                    parameter: Box::new(path.parameter),
                                    declared: path.declared,
                                },
                            )
                        }
                        Err(ScalarLoweringRefusal::BoundNotI64 { lower, upper }) => {
                            Outcome::Unsupported(
                                UnsupportedObligation::DomainNotRepresentableInI64 {
                                    operation_identity: claim.operation.identity.clone(),
                                    lower,
                                    upper,
                                },
                            )
                        }
                    }
                }
            }
        }
        ClaimDisposition::Refused { refusal } => match refusal {
            ExactScalarRefusal::InvalidInput => {
                Outcome::Invalid(InvalidObligationItem::UnknownNode)
            }
            ExactScalarRefusal::RequiresBound { unbounded_type } => {
                Outcome::RequiresBound(unbounded_type.clone())
            }
            ExactScalarRefusal::MissingBound { bounded_type, .. } => {
                Outcome::RequiresBound(bounded_type.clone())
            }
            ExactScalarRefusal::Unsupported {
                unsupported_node_id,
                node_tag,
            } => Outcome::Unsupported(UnsupportedObligation::NoFiniteEncoding {
                node_id: unsupported_node_id.clone(),
                node_tag,
            }),
            ExactScalarRefusal::BlockedOnUpstream {
                unsupported_node_id,
                node_tag,
                issue,
            } => Outcome::Unsupported(UnsupportedObligation::BlockedOnUpstream {
                node_id: unsupported_node_id.clone(),
                node_tag,
                issue: *issue,
            }),
            ExactScalarRefusal::UnreadableBound { bound } => {
                let (node, pair) = if let Some(node) = graph(bound) {
                    (
                        Some(node),
                        unsatisfiable(node, lookup.graph.term(&node.node_id), bounds, storage)?,
                    )
                } else {
                    (None, None)
                };
                match (node, pair) {
                    (Some(node), Some((lower, upper))) => {
                        Outcome::Unsupported(UnsupportedObligation::UnsatisfiableBound {
                            bound: bound.clone(),
                            form: node.semantic_form.to_string(),
                            lower,
                            upper,
                        })
                    }
                    _ => Outcome::Unsupported(UnsupportedObligation::OracleRefused {
                        refusal: refusal.clone(),
                    }),
                }
            }
            ExactScalarRefusal::NoDerivableClaim { reason } => {
                Outcome::Unsupported(UnsupportedObligation::NoDerivableClaim {
                    node_id: claim.node_id.clone(),
                    reason: reason.clone(),
                })
            }
            ExactScalarRefusal::DuplicateRequest
            | ExactScalarRefusal::IncompleteContext
            | ExactScalarRefusal::PackageAccounting { .. }
            | ExactScalarRefusal::SelectedDependencyUnsupported { .. }
            | ExactScalarRefusal::AmbiguousBound { .. }
            | ExactScalarRefusal::BoundMismatch { .. }
            | ExactScalarRefusal::DerivedBoundMismatch { .. }
            | ExactScalarRefusal::OperandUnsupported { .. }
            | ExactScalarRefusal::OperandRangeLimitExceeded { .. }
            | ExactScalarRefusal::UnitlessLiteralOperand { .. }
            | ExactScalarRefusal::InvalidBody { .. }
            | ExactScalarRefusal::BodyIncomplete { .. }
            | ExactScalarRefusal::LoweringByteLimitExceeded { .. }
            | ExactScalarRefusal::LoweringLimitUnrecognised { .. }
            | ExactScalarRefusal::NotExpression { .. }
            | ExactScalarRefusal::FormMismatch { .. }
            | ExactScalarRefusal::BodyMismatch { .. }
            | ExactScalarRefusal::ResultTypeMismatch { .. }
            | ExactScalarRefusal::OperandTypeMismatch { .. }
            | ExactScalarRefusal::BooleanRightOperandMismatch { .. }
            | ExactScalarRefusal::MissingOperationIdentity { .. } => {
                Outcome::Unsupported(UnsupportedObligation::OracleRefused {
                    refusal: refusal.clone(),
                })
            }
        },
    })
}

/// The V2 parameter each operand position of the claimed application directly references, for the
/// positions ranged over their own bound.
fn operand_parameters(
    lookup: &ContractLookup<'_>,
    admitted_node: &CheckedNodeId,
    ranges: &[crate::oracle::scalar::lower::OperandRange],
) -> Vec<Option<CheckedNodeId>> {
    use crate::oracle::scalar::lower::OperandRange;
    let arguments = lookup.graph.arguments(admitted_node).unwrap_or_default();
    ranges
        .iter()
        .zip(arguments)
        .map(|(range, argument)| match (range, argument) {
            (OperandRange::Bound(_), CheckedTerm::Reference { target }) => {
                lookup.original_node(target).cloned()
            }
            _ => None,
        })
        .collect()
}

fn reject_duplicates_and_mixtures(states: &mut [ItemState]) {
    let mut first_state_package: Option<ContractSourceV1> = None;
    for index in 0..states.len() {
        let Some(identity) = states[index].identity.clone() else {
            continue;
        };
        if let Some(first_index) = states[..index]
            .iter()
            .position(|earlier| earlier.identity.as_ref() == Some(&identity))
        {
            states[index].outcome =
                Outcome::Invalid(InvalidObligationItem::DuplicateItem { first_index });
            continue;
        }
        if let ItemIdentity::StateFrame { package, .. } = &identity {
            match &first_state_package {
                None => first_state_package = Some(package.clone()),
                Some(first) if first != package => {
                    states[index].outcome =
                        Outcome::Invalid(InvalidObligationItem::MixedStatePackages);
                }
                Some(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::kani::generate::role_parity_tests::{bound_link, native_twin as linked_twin};
    use crate::kani::identity::V2ClauseObligationClaim;
    use fsl_foundation::QualifiedName;
    use fsl_replay_spine::spine::call_site::call_site;
    use fsl_semantics::check::AbstractionKey;

    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    fn assert_record_matches_at(
        actual: &crate::kani::generate::outcome::ObligationRecord,
        expected: &crate::kani::generate::outcome::ObligationRecord,
        index: usize,
    ) {
        assert_eq!(actual.request_index, index);
        assert_eq!(actual.kind, expected.kind);
        assert_eq!(actual.subject, expected.subject);
        assert_eq!(actual.checked_rule, expected.checked_rule);
        assert_eq!(actual.disposition, expected.disposition);
    }

    #[trace("FR-015-AC-77", "FR-015-AC-174", "FR-038-AC-4")]
    #[test]
    fn linked_withdraw_uses_narrow_receiver_field_and_parameter() {
        let twin = linked_twin::Twin::with_withdraw_profile(
            (0, 100),
            "amount <= self.balance",
            "self.balance <= pre(self.balance) - amount and self.balance >= pre(self.balance) - amount",
            "self.balance >= 0",
        );
        let user = tempfile::tempdir().unwrap();
        std::fs::create_dir(user.path().join("src")).unwrap();
        std::fs::write(
            user.path().join("Cargo.toml"),
            "[package]\nname = \"linked-bank\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        let path = user.path().join("src/lib.rs");
        let implementation = "pub struct Ledger { pub cents: i16 }\nimpl Ledger { pub fn debit(&mut self, debit: i8) { self.cents -= i16::from(debit); } }";
        std::fs::write(&path, implementation).unwrap();
        let link = bound_link::link_for(
            &twin,
            "Debited",
            r#"
profile link = "filament.model.complete/v1";
abstraction Bindings using link {
    type Bank::Account to "Ledger" { balance to "cents" means Int[0, 100]; };
    population Bank::accounts to "accounts";
    operation Bank::Account::withdraw to "Ledger::debit" receiver "self" (amount to "debit" means Int[0, 100]);
}
"#,
            user.path(),
        );
        let (package, post) = twin.emitted_package("Debited");
        let (_, pre) = twin.emitted_package("CanAfford");
        let pre_claim = claim_for(&package, &pre);
        let post_claim = claim_for(&package, &post);
        let generate = |link| {
            let items = [
                ObligationItem::V2Clause {
                    package: &package,
                    clause: &pre,
                    claim: &pre_claim,
                    link: None,
                    dependencies: None,
                },
                ObligationItem::V2Clause {
                    package: &package,
                    clause: &post,
                    claim: &post_claim,
                    link,
                    dependencies: None,
                },
            ];
            negotiate_kani_native_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                    items: &items,
                    unwind: crate::kani::abi::KaniUnwind::Explicit(4),
                },
            )
            .unwrap()
        };
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = generate(Some(link.as_link()))
        else {
            panic!("linked method emits a harness");
        };
        let harness = v2_clause_harnesses
            .iter()
            .find(|harness| harness.identity.clause == post)
            .unwrap();
        assert!(harness
            .rust
            .contents
            .contains("::filament_user_crate::Ledger { cents:"));
        assert!(harness.rust.contents.contains(" as i16"));
        assert!(
            harness.rust.contents.contains(
                "::filament_user_crate::Ledger::debit(&mut linked_state, parameter_amount_current as i8)"
            ),
            "{}",
            harness.rust.contents
        );
        assert!(harness
            .rust
            .contents
            .contains("i128::from(linked_state.cents)"));
        let missing = generate(None);
        assert!(matches!(
            &missing.records()[1].disposition,
            ObligationDisposition::Unsupported { reason: UnsupportedObligation::RuleFunction { source } }
                if source.code == filament_codegen_rule_function::ResolveCode::MissingBinding
                    && source.element == "withdraw"
        ));
        std::fs::write(&path, implementation.replace("cents", "unbound")).unwrap();
        let wrong = generate(Some(link.as_link()));
        assert!(matches!(
            &wrong.records()[1].disposition,
            ObligationDisposition::Unsupported { reason: UnsupportedObligation::RuleFunction { source } }
                if source.code == filament_codegen_rule_function::ResolveCode::InvalidField
                    && source.element == "cents"
        ));
    }

    #[trace("FR-015-AC-174", "FR-025-AC-12", "FR-025-AC-13")]
    #[test]
    fn result_link_uses_the_exported_receiver_and_refuses_its_absence() {
        let user = tempfile::tempdir().unwrap();
        std::fs::create_dir(user.path().join("src")).unwrap();
        std::fs::write(
            user.path().join("Cargo.toml"),
            "[package]\nname = \"linked-bank-result\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        std::fs::write(
            user.path().join("src/lib.rs"),
            "pub struct Ledger { pub cents: i16, pub audit: i16 }\nimpl Ledger { pub fn result(&mut self) -> i16 { 0 } }",
        ).unwrap();
        let relation = r#"
profile link = "filament.model.complete/v1";
abstraction Bindings using link {
    type Bank::Account to "Ledger" { balance to "cents" means Int[0, 1000]; audit to "audit" means Int[0, 1000]; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Ledger::result" receiver "self" () result means Int[0, 1000];
}
"#;
        let generate = |twin: linked_twin::Twin, export_receiver: bool| {
            let mut link = bound_link::link_for(&twin, "DepositResult", relation, user.path());
            if !export_receiver {
                link.bound
                    .bindings
                    .retain(|(key, _)| !matches!(key, AbstractionKey::Object(_)));
            }
            let (package, clause) = twin.emitted_package("DepositResult");
            let claim = claim_for(&package, &clause);
            let item = ObligationItem::V2Clause {
                package: &package,
                clause: &clause,
                claim: &claim,
                link: Some(link.as_link()),
                dependencies: None,
            };
            negotiate_kani_native_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                    items: std::slice::from_ref(&item),
                    unwind: crate::kani::abi::KaniUnwind::Explicit(4),
                },
            )
            .unwrap()
        };
        let outcome = generate(
            linked_twin::Twin::with_bounded_result_postcondition(),
            false,
        );
        assert!(
            matches!(
                &outcome.records()[0].disposition,
                ObligationDisposition::Unsupported { reason: UnsupportedObligation::RuleFunction { source } }
                    if source.code == filament_codegen_rule_function::ResolveCode::MissingBinding
                        && source.element.starts_with("object type for ")
            ),
            "{:?}",
            outcome.records()[0].disposition
        );
        // A clause that reads no state still gets the exported receiver.
        let outcome = generate(linked_twin::Twin::with_bounded_result_postcondition(), true);
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = &outcome
        else {
            panic!("the result-only clause generates: {:?}", outcome.records());
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("expected one result-only harness");
        };
        assert!(
            harness
                .rust
                .contents
                .contains("::filament_user_crate::Ledger::result(&mut linked_state)"),
            "{}",
            harness.rust.contents
        );
        let outcome = generate(
            linked_twin::Twin::with_bounded_result_postcondition_condition(
                "result >= 0 and self.balance >= 0",
            ),
            true,
        );
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            records,
            ..
        } = outcome
        else {
            panic!(
                "the selected result with a receiver generates: {:?}",
                outcome.records()
            );
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("expected one linked result harness: {records:?}");
        };
        let source = &harness.rust.contents;
        assert!(
            source.contains("i128::from(::filament_user_crate::Ledger::result(&mut linked_state))"),
            "{source}"
        );
        assert!(source.contains("subject >= 0_i128"), "{source}");
        assert!(source.contains("subject <= 1000_i128"), "{source}");
        assert!(
            source.contains("subject_result") && source.contains("post_balance_current"),
            "{source}"
        );
        assert!(source.contains("subject <= 1000_i128"), "{source}");
    }

    /// A claim that matches `clause`: its true occurrence and kind, with the selected clause's own
    /// parameters and state reads read back from the generator's refusal when it names them.
    fn claim_for(
        package: &filament_contract_model::CheckedPackageV2,
        clause: &filament_contract_model::CheckedNodeId,
    ) -> V2ClauseObligationClaim {
        use crate::kani::identity::V2ClauseObligationRecord;
        let bounds = filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 4096,
                decimal_digits: 4096,
                scale_expansion: 4096,
                text_input_bytes: 1 << 20,
                text_scalars: 1 << 20,
                normalized_scalars: 1 << 20,
                unit_edges: 1 << 20,
                value_occurrences: 1 << 20,
            },
            filament_exact::Cancel::default(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let occurrence = package
            .source_map()
            .iter()
            .find(|entry| &entry.node_id == clause)
            .map_or_else(
                || crate::core::requirement::RequirementOccurrence {
                    node_id: clause.clone(),
                    role: filament_contract_model::CheckedOccurrenceRole::Expression,
                    ordinal: 0,
                },
                |entry| crate::core::requirement::RequirementOccurrence {
                    node_id: entry.node_id.clone(),
                    role: entry.role.clone(),
                    ordinal: entry.ordinal,
                },
            );
        let kind = match package.term(clause) {
            Some(CheckedTerm::Application { operation, .. }) => {
                match operation.state_clause_kind().ok().flatten() {
                    Some(StateClauseKind::Postcondition) => ObligationKind::Postcondition,
                    Some(StateClauseKind::Invariant) => ObligationKind::Invariant,
                    _ => ObligationKind::Precondition,
                }
            }
            _ => ObligationKind::Precondition,
        };
        let mut claim = V2ClauseObligationClaim {
            obligation: crate::kani::test_support::clause_obligation(
                package, clause, &bounds, &storage,
            ),
            record: V2ClauseObligationRecord {
                occurrence,
                kind,
                parameters: Vec::new(),
                state_reads: Vec::new(),
            },
        };
        let probe = ObligationItem::V2Clause {
            package,
            clause,
            claim: &claim,
            link: None,
            dependencies: None,
        };
        let outcome = negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                items: std::slice::from_ref(&probe),
                unwind: crate::kani::abi::KaniUnwind::Explicit(8),
            },
        );
        if let Ok(outcome) = outcome {
            if let ObligationDisposition::Unsupported {
                reason:
                    UnsupportedObligation::V2ClauseClaimMismatch {
                        selected: Some(selected),
                        ..
                    },
            } = &outcome.records()[0].disposition
            {
                let selected = selected.clone();
                claim.record.parameters = selected.parameters;
                claim.record.state_reads = selected.state_reads;
            }
        }
        claim
    }

    /// A postcondition cannot produce a harness when the request omits an admitted
    /// precondition of the same operation, even when the post body itself lowers.
    #[trace("FR-015-AC-43", "TC-025")]
    #[test]
    fn scalar_postcondition_refuses_a_missing_same_anchor_precondition() {
        let twin = native_twin::Twin::with_scalar_postcondition_siblings(false);
        let (package, postcondition) = twin.emitted_package("DepositBound");
        let (_, first) = twin.emitted_package("DepositPositive");
        let (_, second) = twin.emitted_package("DepositSecond");
        let items = [
            ObligationItem::V2Clause {
                package: &package,
                clause: &postcondition,
                claim: &claim_for(&package, &postcondition),
                link: None,
                dependencies: None,
            },
            ObligationItem::V2Clause {
                package: &package,
                clause: &first,
                claim: &claim_for(&package, &first),
                link: None,
                dependencies: None,
            },
        ];
        let outcome = negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                items: &items,
                unwind: crate::kani::abi::KaniUnwind::Explicit(8),
            },
        )
        .expect("admitted request");
        assert!(
            matches!(
                &outcome.records()[0].disposition,
                ObligationDisposition::Unsupported { reason: UnsupportedObligation::V2ClauseMissingSiblingPrecondition { precondition, .. } }
                    if *precondition == second
            ),
            "{:?}",
            outcome.records()[0].disposition
        );
        assert!(
            matches!(outcome, KaniObligationOutcome::Emitted { v2_clause_harnesses, .. }
            if v2_clause_harnesses.iter().all(|harness| harness.identity.clause != postcondition))
        );
    }

    /// Until the scalar renderer can embed `requires`, a present supported sibling
    /// still cannot make its postcondition sound. An unsupported sibling has its own reason.
    #[trace("FR-015-AC-43", "TC-025")]
    #[test]
    fn scalar_postcondition_distinguishes_unsupported_from_unrendered_siblings() {
        for unsupported_second in [false, true] {
            let twin = native_twin::Twin::with_scalar_postcondition_siblings(unsupported_second);
            let (package, postcondition) = twin.emitted_package("DepositBound");
            let (_, first) = twin.emitted_package("DepositPositive");
            let (_, second) = twin.emitted_package("DepositSecond");
            let (_, unrelated) = twin.emitted_package("TransferOnly");
            let items = [
                ObligationItem::V2Clause {
                    package: &package,
                    clause: &postcondition,
                    claim: &claim_for(&package, &postcondition),
                    link: None,
                    dependencies: None,
                },
                ObligationItem::V2Clause {
                    package: &package,
                    clause: &first,
                    claim: &claim_for(&package, &first),
                    link: None,
                    dependencies: None,
                },
                ObligationItem::V2Clause {
                    package: &package,
                    clause: &second,
                    claim: &claim_for(&package, &second),
                    link: None,
                    dependencies: None,
                },
            ];
            for order in [[0, 1, 2], [2, 0, 1]] {
                let ordered = order.map(|index| items[index]);
                let post_index = order.iter().position(|index| *index == 0).unwrap();
                let outcome = negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &KaniObligationRequest {
                        ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                        items: &ordered,
                        unwind: crate::kani::abi::KaniUnwind::Explicit(8),
                    },
                )
                .expect("admitted request");
                let disposition = &outcome.records()[post_index].disposition;
                let second_index = order.iter().position(|index| *index == 2).unwrap();
                let second_disposition = &outcome.records()[second_index].disposition;
                assert!(
                    if unsupported_second {
                        matches!(
                            second_disposition,
                            ObligationDisposition::Unsupported { .. }
                        )
                    } else {
                        matches!(second_disposition, ObligationDisposition::Supported { .. })
                    },
                    "the selected second sibling must exercise the intended renderer arm: {second_disposition:?}"
                );
                if unsupported_second {
                    assert!(
                        matches!(
                            disposition,
                            ObligationDisposition::Unsupported { reason: UnsupportedObligation::V2ClauseUnsupportedSiblingPrecondition { precondition, .. } }
                                if *precondition == second
                        ),
                        "{disposition:?}"
                    );
                } else {
                    assert!(
                        matches!(
                            disposition,
                            ObligationDisposition::Unsupported { reason: UnsupportedObligation::V2ClauseSiblingRequiresNotRendered { precondition, .. } }
                                if *precondition == first || *precondition == second
                        ),
                        "{disposition:?}"
                    );
                }
                assert!(!matches!(
                    disposition,
                    ObligationDisposition::Unsupported { reason: UnsupportedObligation::V2ClauseMissingSiblingPrecondition { precondition, .. } }
                        if *precondition == unrelated
                ));
                assert!(
                    matches!(outcome, KaniObligationOutcome::Emitted { v2_clause_harnesses, .. }
                    if v2_clause_harnesses.iter().all(|harness| harness.identity.clause != postcondition))
                );
            }
        }
    }

    #[test]
    fn request_views_keep_every_original_source_occurrence_and_package_separate() {
        let declarations = [
            ("First", "deposit", "balance"),
            ("Second", "deposit", "balance"),
            ("Third", "deposit", "balance"),
        ];
        let (left, clause) =
            native_twin::Twin::build(&model::GRANTED, &declarations, 0).emitted_package("First");
        let (right, _) =
            native_twin::Twin::build(&model::GRANTED, &declarations, 7).emitted_package("First");
        let expected = |package: &CheckedPackageV2| {
            package
                .source_map()
                .iter()
                .filter(|entry| entry.node_id == clause)
                .cloned()
                .collect::<Vec<_>>()
        };
        let left_expected = expected(&left);
        let right_expected = expected(&right);
        assert!(
            left_expected.len() > 1,
            "deduplicated semantic body retains all authored source occurrences"
        );
        assert_ne!(
            left_expected, right_expected,
            "genuine source line shift distinguishes package source authority"
        );
        let mut lookups = CheckedLookups::new();
        let cancel = filament_exact::Cancel::new();
        let context = &mut crate::kani::generate::context::test_context(cancel.clone(), 1_000_000);
        for _ in 0..4 {
            let left_view = checked_lookup(&mut lookups, &left, context, 0).unwrap();
            assert_eq!(left_view.occurrences(&clause), left_expected);
            assert!(std::ptr::eq(
                left_view.clause(context, 0).unwrap().package(),
                &left
            ));
            let right_view = checked_lookup(&mut lookups, &right, context, 1).unwrap();
            assert_eq!(right_view.occurrences(&clause), right_expected);
            assert!(std::ptr::eq(
                right_view.clause(context, 1).unwrap().package(),
                &right
            ));
        }
        assert_eq!(lookups.len(), 2);
    }

    #[trace("TC-025")]
    #[test]
    fn request_clause_view_preserves_supported_bytes_and_typed_refusals() {
        let (package, clause) =
            native_twin::Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
        let non_clause = &package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &*node.node_tag != "state")
            .expect("real admitted non-clause")
            .node_id;
        let good = ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &claim_for(&package, &clause),
            link: None,
            dependencies: None,
        };
        let refused = ObligationItem::V2Clause {
            package: &package,
            clause: non_clause,
            claim: &claim_for(&package, non_clause),
            link: None,
            dependencies: None,
        };
        let evaluate = |items: &[ObligationItem<'_>]| {
            negotiate_kani_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                    items,
                    unwind: crate::kani::abi::KaniUnwind::Explicit(8),
                },
            )
            .unwrap()
        };
        let supported = evaluate(&[good]);
        let refusal = evaluate(&[refused]);
        assert!(matches!(
            supported.records()[0].disposition,
            ObligationDisposition::Supported { .. }
        ));
        assert!(matches!(
            refusal.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::UnknownNodeKind { .. }
            }
        ));
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses: expected,
            ..
        } = &supported
        else {
            panic!("supported precondition")
        };
        let generation = crate::generation_context::generation_context!();
        let oracle = crate::oracle::clause::generate_v2_clause_oracle(
            &package,
            &clause,
            generation.bounds(),
            generation.storage(),
        )
        .unwrap();
        assert_eq!(expected.len(), 1);
        assert!(expected[0].rust.contents.contains(&oracle.source));
        for items in [[good, refused], [refused, good]] {
            let actual = evaluate(&items);
            for (index, item) in items.iter().enumerate() {
                let expected = evaluate(&[*item]);
                assert_record_matches_at(&actual.records()[index], &expected.records()[0], index);
            }
            let KaniObligationOutcome::Emitted {
                v2_clause_harnesses,
                ..
            } = actual
            else {
                panic!("unsupported item does not reject supported sibling")
            };
            assert_eq!(
                &v2_clause_harnesses, expected,
                "identity, complete Rust and record bytes"
            );
        }
        let duplicates = evaluate(&[good, good]);
        assert!(matches!(duplicates, KaniObligationOutcome::Rejected { .. }));
        assert!(matches!(
            duplicates.records()[1].disposition,
            ObligationDisposition::InvalidRequest {
                reason: InvalidObligationItem::DuplicateItem { first_index: 0 }
            }
        ));
    }

    // Fixture dependencies are upstream FSL, strict IR reader and canonical encoding only.
    fn admitted_collection_request_fixture(
        quantifiers: usize,
    ) -> (CheckedPackageV2, CheckedNodeId, Vec<CheckedNodeId>) {
        let authored = native_twin::Twin::build(&model::GRANTED, &[], 0);
        let mut document: serde_json::Value = serde_json::from_slice(&authored.domain).unwrap();
        let account = document["types"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["identity"] == "ix://test/bank/Account")
            .unwrap();
        let balance = account["fields"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["name"] == "balance")
            .unwrap();
        // Author a finite ordered collection over the original [0,1000] integer field type.
        balance["multiplicity"] = json!({"lower": 0, "upper": 3, "ordered": true, "unique": false});
        let domain =
            filament_canonical::to_vec(&document, filament_canonical::Limits::new(1 << 20))
                .unwrap();
        let body = (0..quantifiers)
            .map(|index| format!("forall(item in deref(input).balance: item >= {index})"))
            .collect::<Vec<_>>()
            .join(" and ");
        let source = format!(
            "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.model.complete/v1\";\n\
         model Bank = \"test/bank\";\n\
         predicate inspect using v (input: Bank::Account): Boolean {{ {body} }}\n"
        );
        let bounds = filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28);
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(
                storage.clone(),
                "test.negotiate.collection_request",
            ),
        );
        let selection = QualifiedName::new(vec![filament_exact::Identifier::construct(
            "inspect".to_owned(),
            &bounds,
            &storage,
        )
        .expect("predicate identifier fits test owner")])
        .unwrap();
        let package_name = format!("ir276-collection-request-{quantifiers}");
        let packages = fsl_model_intake::package_input([domain.as_slice()], &bounds, &storage)
            .expect("the authored domain package is valid");
        let dependencies = fsl_replay_spine::spine::DependencyInput::default();
        let clocks = filament_codegen_replay::replay::function::ReplayClocks::default()
            .request(("agent-ix".to_owned(), package_name.clone()))
            .expect("empty clock rows are well formed");
        let located = call_site::<fsl_package::UseEmissionBudget, _>(
            &fsl_cst::ParserContext::new(),
            fsl_foundation::SourceIdentity::new("agent-ix", package_name.as_str()),
            fsl_replay_spine::spine::call_site::CallSiteUnit::new(
                package_name.clone(),
                package_name.as_str(),
                source.as_bytes(),
            ),
            fsl_replay_spine::spine::call_site::CallSiteInputs {
                packages: &packages,
                dependencies: &dependencies,
                clocks: &clocks,
            },
            &selection,
            &exec,
        )
        .expect("public FSL admission of authored finite collection predicate");
        let mut evidence = filament_contract_model::CheckedPackageEvidence::new();
        evidence
            .insert_domain_package_document("test/bank", domain)
            .unwrap();
        evidence.support_feature("filament.value.complete/v1");
        let package = match CheckedPackageV2::read(
            &located.package,
            filament_contract_model::CheckedPackageReadLimits {
                // The controlled 32-quantifier FSL output is about 6.2 MiB.
                bytes: 8 << 20,
                ..filament_contract_model::CheckedPackageReadLimits::bounded()
            },
            &evidence,
        ) {
            filament_contract_model::CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("owner-emitted graph admits unchanged: {other:?}"),
        };
        let function = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                fsl_package::wire_id::structural_key(&node.node_id, &bounds, &storage)
                    .ok()
                    .as_ref()
                    == Some(&located.site.function)
            })
            .unwrap()
            .node_id
            .clone();
        let nodes = package
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    &node.body,
                    CheckedTerm::Application { operation, .. }
                        if operation.identity() == Some("filament.op.collection.forall")
                )
            })
            .map(|node| node.node_id.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            nodes.len(),
            quantifiers,
            "all distinct authored quantifiers admitted"
        );
        (package, function, nodes)
    }

    // IR-276 AC-5 work control: no unrelated requirement trace is invented.
    #[test]
    #[trace("TC-025", "FR-015-AC-177")]
    fn checked_rule_collection_stops_while_building_its_index() {
        use filament_exact::Cancel;
        use filament_exact::Stop;
        let (package, function, quantifiers) = admitted_collection_request_fixture(1);
        let source = package
            .source_map()
            .iter()
            .find(|source| source.node_id == function)
            .unwrap();
        let occurrence = RequirementOccurrence {
            node_id: function,
            role: source.role.clone(),
            ordinal: source.ordinal,
        };
        let rule = SelectedCheckedRule {
            package: &package,
            occurrence: &occurrence,
            name: "inspect",
            kind: CheckedRuleKind::Collection,
        };
        let items = [rule.with_inputs(CheckedRuleInputs::Collection {
            quantifier: &quantifiers[0],
        })];
        let cancel = Cancel::new();
        let request = KaniObligationRequest {
            ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
            items: &items,
            unwind: crate::kani::abi::KaniUnwind::Explicit(8),
        };

        let complete = negotiate_kani_obligations(
            &mut crate::kani::generate::context::test_context(cancel.clone(), 1_000_000),
            &request,
        )
        .unwrap();
        assert!(complete.checked_rule_harness(0).is_some());
        let cancelled = Cancel::new();
        cancelled.cancel(filament_exact::CancelCause::Requested);
        let result = negotiate_kani_obligations(
            &mut crate::kani::generate::context::test_context(cancelled.clone(), 1_000_000),
            &request,
        );
        assert!(
            matches!(
                result,
                Err(KaniObligationError::Stopped(Stop::Cancelled {
                    cause: filament_exact::CancelCause::Requested
                }))
            ),
            "{result:?}"
        );
    }

    #[test]
    fn collection_request_builds_one_real_graph_and_preserves_ordered_results() {
        use crate::kani::generate::collection::take_collection_graph_builds;

        let mut excessive_constructions = Vec::new();
        for quantifiers in [8, 16, 32] {
            let (package, function, nodes) = admitted_collection_request_fixture(quantifiers);
            let evaluate = |items: &[ObligationItem<'_>]| {
                negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &KaniObligationRequest {
                        ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                        items,
                        unwind: crate::kani::abi::KaniUnwind::Explicit(8),
                    },
                )
                .expect("valid request receives supported and typed-refused records")
            };
            for k in [2, 4, 8] {
                let good = nodes
                    .iter()
                    .take(k - 1)
                    .map(|node_id| ObligationItem::CollectionClaim {
                        package: &package,
                        function_id: &function,
                        node_id,
                    })
                    .collect::<Vec<_>>();
                // Real admitted function id is intentionally selected in the quantifier role;
                // the request is owned but not a collection claim. No package/key is fabricated.
                let refused = ObligationItem::CollectionClaim {
                    package: &package,
                    function_id: &function,
                    node_id: &function,
                };
                let mut items = good;
                items.push(refused);
                for reverse in [false, true] {
                    if reverse {
                        items.reverse();
                    }
                    take_collection_graph_builds();
                    let baselines = items
                        .iter()
                        .map(|item| evaluate(std::slice::from_ref(item)))
                        .collect::<Vec<_>>();
                    assert_eq!(take_collection_graph_builds(), k, "K independent requests");
                    let actual = evaluate(&items);
                    let constructions = take_collection_graph_builds();
                    let mut expected_harnesses = Vec::new();
                    for (index, baseline) in baselines.into_iter().enumerate() {
                        assert_record_matches_at(
                            &actual.records()[index],
                            &baseline.records()[0],
                            index,
                        );
                        let KaniObligationOutcome::Emitted {
                            collection_harnesses,
                            ..
                        } = baseline
                        else {
                            panic!("typed unsupported does not reject a healthy request");
                        };
                        expected_harnesses.extend(collection_harnesses);
                    }
                    let KaniObligationOutcome::Emitted {
                        collection_harnesses,
                        records,
                        ..
                    } = actual
                    else {
                        panic!("typed unsupported does not reject supported siblings");
                    };
                    assert_eq!(
                        collection_harnesses.len(),
                        k - 1,
                        "healthy claims really generate"
                    );
                    assert_eq!(
                        collection_harnesses, expected_harnesses,
                        "full identity/source/record bytes"
                    );
                    let refusal_index = if reverse { 0 } else { k - 1 };
                    assert!(matches!(
                        records[refusal_index].disposition,
                        ObligationDisposition::Unsupported {
                            reason: UnsupportedObligation::CollectionClaimNotRendered {
                                reason: CollectionUnsupportedReason::UnsupportedClaimShape,
                                ..
                            }
                        }
                    ));
                    println!(
                        "IR276_COLLECTION_WORK K={k} R={} constructors={constructions} reversed={reverse}",
                        package.resolved_graph().nodes.len()
                    );
                    if constructions != 1 {
                        excessive_constructions.push((
                            k,
                            package.resolved_graph().nodes.len(),
                            reverse,
                            constructions,
                        ));
                    }
                }
            }
        }
        assert!(
            excessive_constructions.is_empty(),
            "one actual CollectionGraph::new for K lower calls; observed {excessive_constructions:?}"
        );
    }
    #[test]
    fn collection_request_keeps_actual_packages_separate() {
        use crate::kani::generate::collection::take_collection_graph_builds;
        let (left, left_function, left_nodes) = admitted_collection_request_fixture(8);
        let (right, right_function, right_nodes) = admitted_collection_request_fixture(16);
        assert!(left.name() != right.name() || left.lock() != right.lock());
        let items = [
            ObligationItem::CollectionClaim {
                package: &left,
                function_id: &left_function,
                node_id: &left_nodes[0],
            },
            ObligationItem::CollectionClaim {
                package: &right,
                function_id: &right_function,
                node_id: &right_nodes[0],
            },
            ObligationItem::CollectionClaim {
                package: &left,
                function_id: &left_function,
                node_id: &left_nodes[1],
            },
            ObligationItem::CollectionClaim {
                package: &right,
                function_id: &right_function,
                node_id: &right_nodes[1],
            },
        ];
        let evaluate = |items: &[ObligationItem<'_>]| {
            negotiate_kani_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                    items,
                    unwind: crate::kani::abi::KaniUnwind::Explicit(8),
                },
            )
            .unwrap()
        };
        take_collection_graph_builds();
        let expected = items
            .iter()
            .map(|item| evaluate(std::slice::from_ref(item)))
            .collect::<Vec<_>>();
        assert_eq!(take_collection_graph_builds(), items.len());
        let actual = evaluate(&items);
        let constructions = take_collection_graph_builds();
        let mut expected_harnesses = Vec::new();
        for (index, baseline) in expected.into_iter().enumerate() {
            assert_record_matches_at(&actual.records()[index], &baseline.records()[0], index);
            let KaniObligationOutcome::Emitted {
                collection_harnesses,
                ..
            } = baseline
            else {
                panic!("healthy source collection generates");
            };
            assert_eq!(collection_harnesses.len(), 1);
            expected_harnesses.extend(collection_harnesses);
        }
        let KaniObligationOutcome::Emitted {
            collection_harnesses,
            ..
        } = actual
        else {
            panic!("independent packages generate");
        };
        assert_eq!(collection_harnesses, expected_harnesses);
        assert_eq!(
            constructions, 2,
            "one actual graph per package, not per item or one shared graph"
        );
    }
}
